# T-2-serial-stage: where a deploy is serial

Base: `f1r3lang-ca/T-1-throughput` at `2b23a5f32`. Session B. Nothing is
fixed. This file cites no Glossary anchors. The STE Check and the reference
checker were not run. No time was taken or kept in the session workspace:
every number below is a count, or one of the iMac medians given in the
order.

Changed files: `rholang/src/bin/bench_par_scaling.rs`,
`scripts/bench/scaling/run-t2-serial-imac.sh`, this file.

## What was built

- `--stages`: the harness runs the evaluation as its stages and times each
  apart, wall and CPU (CPU is the process's, from `getrusage`).
  - `setup`: replay only, `rig` and `create_soft_checkpoint`.
  - `compile`: parse, sort check, elaboration, normalize, theory check.
  - `reduce`: `reducer.inj`.
  - `after`: play, the net cost; replay, also `search_work` and its charge.
- The stage path is `inj_attempt` written out in the harness, because the
  stages are not reachable from outside `evaluate`. It takes the elaboration
  that `set_deploy_data` requests, as `evaluate` does. Checked by counts at
  64 COMMs, 1 thread, on the three cells: COMMs, events, phlo, ledger cells
  and work phlo are equal with and without `--stages`.
- `--csv` has 23 new columns after `note`: the 8 stage columns, and
  `acq`, `contended`, `wait_s` for each of the 5 probed sites. Play rows
  carry play's locks, replay rows replay's. The stage columns are filled
  only under `--stages`, the lock columns only in a build with
  `scaling-probes`.
- `--counts` in a build with `scaling-probes` prints one row for each mode
  and site: acquisitions, contended, acquisitions for each COMM.
- `scripts/bench/scaling/run-t2-serial-imac.sh`: the three cells, 1 and 10
  threads, `WARMUP=1`, `REPETITIONS=5`, release build with
  `"f1r3lang-ddl scaling-probes"`, one CSV. Widths as in T-1: 1024 distinct,
  256 shared.

## Decisions

1. The probes are on in the timed build. One acquisition costs one
   `try_lock` and one thread-local counter more. A second build without
   them was judged not worth its build time on the iMac.
2. `wall_s` under `--stages` is still the whole region, so the stage
   columns can be summed against it.
3. Only the five sites the node already probes are counted. The locks
   named below as "not probed" have no counter and none was added: that
   would be a change outside the harness.

## 1. Lock counts

Debug build with `scaling-probes`, 1024 COMMs, `--counts`. Acquisitions are
equal at 1 and 10 threads in the distinct cells. The workspace has 2 cores,
so "contended" at 10 threads is 10 workers on 2 cores and is a weak number;
wait is a time and is not reported here.

Acquisitions for each COMM (total / 1024):

| cell | mode | cost_state | cost_log | comm_ledger | event_log | replay_data |
|---|---|---|---|---|---|---|
| number, distinct | play | 17 | 17 | 19 | 3 | 0 |
| number, distinct | replay | 15 | 15 | 17 | 0 | 1 |
| monoid3, distinct | play | 24 | 24 | 26 | 3 | 0 |
| monoid3, distinct | replay | 22 | 22 | 24 | 0 | 1 |
| number, shared | play | 15 | 15 | 17 | 3 | 0 |
| number, shared | replay | 14 | 14 | 16 | 0 | 1 |

Contended acquisitions of the 1024-COMM run, 1 thread / 10 threads:

| cell | mode | cost_state | cost_log | comm_ledger | event_log | replay_data |
|---|---|---|---|---|---|---|
| number, distinct | play | 0 / 448 | 0 / 12 | 0 / 625 | 0 / 142 | 0 / 0 |
| number, distinct | replay | 0 / 269 | 0 / 23 | 0 / 390 | 0 / 0 | 0 / 30 |
| monoid3, distinct | play | 0 / 457 | 0 / 22 | 0 / 649 | 0 / 139 | 0 / 0 |
| monoid3, distinct | replay | 0 / 222 | 0 / 17 | 0 / 369 | 0 / 0 | 0 / 19 |
| number, shared | play | 0 / 33 | 0 / 6 | 0 / 80 | 0 / 0 | 0 / 0 |
| number, shared | replay | 0 / 42 | 0 / 36 | 0 / 91 | 0 / 0 | 0 / 0 |

So one COMM of `number` on play takes three process-wide mutexes 56 times
(53 without the event log), `monoid3` 77 times. On one channel the
contention is a tenth of the distinct cell's: the tasks are already in a
queue for the channel's lock.

`replay_data` shows 1 for each COMM because only one of its lock sites is
probed (`replay_rspace.rs:1215`). The others are plain `.lock()`.

## 2. How a 1,024-wide par reaches the workers (read)

- `eval_inner` (`reduce.rs`) makes one boxed future for each term of the
  par and spawns each as its own tokio task (`spawn_in_dispatch_scope`),
  then awaits the handles in order. The spawning task does, for each term,
  one `rand.split_short` (a Blake2b step), one `Env` clone and one reducer
  clone before the spawn. That loop is serial.
- A term of a distinct cell is `new s in { send | receive }`: its task
  evaluates the `new` and spawns two more tasks. The COMM's continuation is
  a fourth task (`spawn_deferred_dispatch`), awaited by `inj` after the
  root returns. So one COMM is 4 tasks, and a 1,024-wide cell is 4,096
  tasks plus the root.
- In the shared cell the root spawns 1 task (`new`), which spawns 2,048,
  and 1,024 dispatch tasks follow.
- Before any of this, the whole source is compiled on the calling task:
  one parse, sort check, elaboration and normalize of the 1,024-wide
  source (46,077 bytes for `number`, distinct). No part of compile is
  spawned.
- The compile recursion is as deep as the par is wide: in a debug build
  64 COMMs run with an 8 MiB stack and 1,024 abort with a stack overflow;
  1,024 run with 512 MiB. (Release at 8 MiB ran on the iMac.)

## 3. Locks and single-owner structures of one COMM (read)

Play:

| structure | kind | where | scope | probed |
|---|---|---|---|---|
| meter state | `std::sync::Mutex<Cost>` | `CostManager.state`, every `charge` | whole runtime | `cost_state` |
| meter log | `Mutex<VecDeque<Cost>>`, 1,024 entries | `push_log`, every `charge` | whole runtime | `cost_log` |
| COMM ledger | `Mutex<LedgerState>` | `on_work_of` on every charge, `on_comm_between` on every COMM | whole runtime | `comm_ledger` |
| meter credits | `Mutex<i64>` | a charge of a negative amount | whole runtime | no |
| storage rule | `Mutex<Option<LeftInSpace>>` | `ChargingRSpace`, each produce and consume | whole runtime | no |
| event log | `Mutex<Log>` | `log_produce`, `log_consume`, `log_comm` | whole space | `event_log` |
| produce counter | 4,096 `Mutex<BTreeMap>` shards | `log_produce` | by produce hash | no |
| channel locks | 4,096 + 4,096 `tokio::sync::Mutex` stripes, phase A and B | `produce_lock`, `consume_lock`, held for the whole operation | by channel hash | no |
| hot store maps | `RwLock<imbl::HashMap>` shards | every get and put | by key | no |
| hot store handle | `ArcSwap` | `get_store` | lock-free | no |
| history caches | three `DashMap`s; radix tree `cache_r` `DashMap` | first touch of a channel (joins, data, continuations) | by key | no |
| in-memory store | `RwLock<MemoryState>` | a history read that misses the caches | whole store | no |
| seal caches | three `RwLock<HashMap>` (`decoded`, `facts`, `entered`) | seal lookups | whole runtime | no |
| mergeable channels | `tokio::sync::RwLock` | written only for a mergeable channel; none in these cells | whole runtime | no |
| deferred dispatches | `Mutex<VecDeque<handle>>` | one push for each COMM, popped by `inj` | whole deploy | no |

Replay has the same meter, ledger, channel stripes and hot store maps, and:

| structure | kind | where | scope |
|---|---|---|---|
| replay data | `Mutex<MultisetMultiMap<IOEvent, Arc<COMM>>>` | each produce and consume looks its COMMs up; each COMM removes its bindings | whole space |
| consume index | `Mutex<HashMap<..>>` | each consume that finds data | whole space |
| produce counter | one `Mutex<BTreeMap>`, not striped | each produce | whole space |
| hot store handle | `std::sync::RwLock<Arc<..>>`, not `ArcSwap` | every `get_store`, several for each operation | whole space |
| `channels`, `receives`, `data_sizes`, `receive_content`, `data_content` | `DashMap`s | one entry for each produce and consume | by key |
| rigged log | `Mutex<Log>` | `rig`, `search_work` | whole space |

Replay's timed region also holds three single-task steps: `rig` (one pass
over the log), `create_soft_checkpoint`, and `search_work` (one walk of the
whole log against a store built from the checkpoint).

## 4. Why replay on one channel gains nothing from threads

1. Every send and every receive of the cell takes the same phase-A and
   phase-B stripe, because the stripe is chosen by the channel's hash, and
   holds it for the whole operation. The space's part of every COMM is
   therefore one queue. This is so on play as well.
2. What is left outside that lock on replay is small: substitution and the
   hashes of `Produce::create` and `Consume::create`, each followed by the
   process-wide meter and ledger mutexes (14 to 16 for each COMM).
3. `rig`, the soft checkpoint, compile and `search_work` are each one task,
   inside the timed region.
4. Play's gain on one channel (4,593 to 14,676) is not parallel work
   either. With 1 thread the sends are all stored before the first receive
   runs, and each receive fetches and shuffles the whole list of stored
   data under the lock (`fetch_matching_data`, `shuffle_with_index`): the
   work grows with the square of the width. With 10 threads sends and
   receives interleave and the lists stay short. The phlo counts of T-1
   show the same thing (16 COMMs, no guard: 4,597 at 1 thread, 3,712 at 2).
   Replay matches by the log, has no such search inside `reduce`, and so
   starts fast (19,166) and has nothing to gain.

## 5. Ranking

The share of each finding cannot be measured without a time, and none was
taken here. The ranking below is by reading, by the counts above and by
arithmetic on the iMac medians; the stage columns settle it.

From the medians: 1,024 COMMs of `number`, distinct, take 64 ms at 1
thread and 40 ms at 10; of `monoid3`, 137 ms and 85 ms. By Amdahl the
serial part is about 37 ms and 78 ms.

| rank | finding | evidence | what in the CSV decides it |
|---|---|---|---|
| 1 | Compile is one task inside the timed region. | Read. The serial part doubles from `number` to `monoid3` (37 to 78 ms) and the two cells differ by 2,048 typed quotes, which are parsed and checked in compile. Work added to `reduce` would have spread over the threads. | `compile_wall_s` at 10 threads against `wall_s`. If it is the first cause, it is equal at 1 and 10 threads and is most of the 37 and 78 ms. |
| 2 | Three process-wide mutexes are taken 53 to 74 times for each COMM by every task: meter state, meter log, COMM ledger. | Counted. Contended at 10 workers even on 2 cores. | `cost_state_wait_s + cost_log_wait_s + comm_ledger_wait_s` at 10 threads, and `reduce_cpu_s` at 10 threads against 1 thread: CPU that grows with threads is time spent on these locks. |
| 3 | The root task spawns the 1,024 terms one at a time, with a hash step each, and 4 tasks are made for each COMM. | Read. | What is left of `reduce_wall_s` at 10 threads after rank 2: `reduce_wall_s(10) - reduce_cpu_s(10) / 10` is the part of reduce that did not use the threads. |
| 4 | The event log is one mutex, 3 pushes for each COMM. | Counted: 3,072 acquisitions, 142 contended. | `event_log_wait_s`. |
| 5 | Locks without a probe: storage rule, seal caches, the in-memory store's `RwLock` on a first touch of each channel. | Read only. A distinct cell touches 1,024 new channels, a shared cell one. | Not in the CSV. If ranks 1 to 4 do not add up to the serial part, these are next. |
| replay only | `rig`, soft checkpoint and `search_work` are single tasks; replay data, the consume index and the produce counter are single mutexes; the store handle is a `RwLock`. | Read; `replay_data` counted at one site. | `setup_wall_s`, `after_wall_s`, `replay_data_wait_s` on the replay rows. |

To read the shares off the CSV for one cell and mode, with `T(p)` the
median `wall_s` at `p` threads: the serial part is
`S = (T(10) - T(1)/10) / 0.9`. The share of compile is
`compile_wall_s / S`; of setup and after, the same; of reduce, what remains.

## What was run and what was only read

Run: the debug build with `f1r3lang-ddl`, and again with
`"f1r3lang-ddl scaling-probes"`; the three cells at 64 COMMs with and
without `--stages` (counts equal); `--counts` with probes on the three
cells at 1,024 COMMs, 1 and 10 threads, play and replay, with
`RUST_MIN_STACK=536870912`; the wrapper on 8 COMMs with the debug binary to
check its rows (13 rows, 37 columns each, no empty stage field), times
discarded.

Not run: a release build; the wrapper as written; any kept timed run; the
unit tests (the workloads file is not changed); any other node test; the
pre-push gate; `rustfmt`.

Only read: `interpreter.rs`, `rho_runtime.rs`, `reduce.rs` (eval, inj,
produce, consume, dispatch), `accounting/mod.rs`, `comm_ledger.rs`,
`rspace/rspace/{ispace_impl,ops_produce,locks,trace_log}.rs`,
`striped_locks.rs`, `hot_store.rs` (maps and the history fill),
`replay_rspace.rs` (consume, produce, rig, search work, locked consume).
Read by `grep` only, not line by line: `membrane.rs`, `seal.rs`,
`charging_rspace.rs`, the history reader and radix tree, the matcher.
