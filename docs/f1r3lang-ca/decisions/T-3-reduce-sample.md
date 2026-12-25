# T-3-reduce-sample: what the workers share in reduce

Base: `f1r3lang-ca/T-2-serial-stage` at `06bebc379`. Session B. Nothing is
fixed. This file cites no Glossary anchors. The STE Check and the reference
checker were not run. No time was taken or kept in the session workspace.

Changed files: `rholang/src/bin/bench_par_scaling.rs`,
`scripts/bench/scaling/run-t3-sample-imac.sh`, this file.

## What was built

- `--reduce-seconds N`: the source is compiled once. Then, until N seconds
  have passed, each pass makes a fresh store and runtimes, arms play as the
  timed runs do, and runs `reducer.inj` on a clone of the compiled term.
  Each pass is checked for its COMMs from the event log; a pass that does
  not fire ends the run with `not measurable:` and exit status 1. The only
  output is one line on stderr.
- Two functions are kept out of line so a sample can be split by them:
  `sampled_reduce` (the `inj` of a pass) and `sampled_setup` (store,
  runtimes, any theory install, arming). The spawned tasks of a pass do not
  have `sampled_reduce` on their stacks; they are the stacks under the
  tokio workers that are not under `sampled_setup`.
- `scripts/bench/scaling/run-t3-sample-imac.sh`: release build with
  `f1r3lang-ddl` and no probes; none x number x distinct, 1,024 COMMs, at 1
  and at 10 threads; 4 seconds of lead, then
  `sample <pid> 10 -file target/scaling/t3-<threads>.sample.txt`. Two files,
  nothing else.

## Decisions

1. The probes are off in the sampled build, so the five locks appear as
   they are in the node.
2. Each pass drops the previous runtime and builds a new one. That work is
   in the sample, under `sampled_setup` and under the drop at the end of
   the loop body. Its size against reduce was not measured here.
3. From the second pass the meter is set and the elaboration request is
   taken, but the parse charge is not made again. Phlo is not reported in
   this mode.

## What every worker writes that is shared (read)

"For each COMM" is for none x number x distinct. A mark of **B** means I
expect the cache line to move between cores at 10 threads: it is one line,
or a few, written by every worker many times for each COMM. These are
expectations from reading; the two sample files are the test.

### Reference counts

| what | where | writes for each COMM | |
|---|---|---|---|
| The reducer's handles. `DebruijnInterpreter` holds 28 `Arc`s (the space, dispatcher, maps, 6 in the meter, 6 more in `substitute`'s copy of the meter, 3 counters, 7 flags and cells). `self.clone()` adds one to each and the drop takes one from each. | `eval_inner` spawn loop (1 for each term), the `new` task's own par (2), `spawn_deferred_dispatch` (1) | at least 4 clones: 112 increments and 112 decrements, on 28 lines shared by all tasks | **B** |
| The hot store handle. `RSpace::get_store` is `ArcSwap::load_full`, which adds one to the store's count and the drop takes it away. | 7 call sites in `ops_produce.rs`, 3 in `ops_consume.rs`, 1 in `locks.rs`, 9 in `ispace_impl.rs` | about 10 to 20 pairs on one line | **B** |
| The seal record and the membrane meter. `seal::current()` clones a `SealRecord` (an `Arc`) and `seal::meter()` clones the `Arc<MembraneMeter>`. | every `charge` (17 for each COMM), `continuation_seal`, `produce_inner`, `consume_inner` | at least 17 pairs on the meter's line; the same on the record's line if the terms share one record. `entered` caches the entered record by (origin, signers, kind, limit), which is the same for every term, so I expect one record. Not confirmed. | **B** |
| The deferred-dispatch scope, the seal table, the firing. Task-locals holding an `Arc`, cloned into each spawned task. | `spawn_in_dispatch_scope`, `seal::inherit`, `keep_table` | 2 to 3 pairs for each task, 4 tasks | **B**, small |
| The environment. `Env` is an `imbl::Vector`; a clone adds one to its root node. | spawn loop, 1 for each term | 1 pair on the parent's root, then each task has its own | no |
| The compiled term. Each term's `Par` is moved into its task; the nodes were allocated on the compiling thread and are freed on the workers. | spawn loop | see the allocator | see below |

### Atomics

| what | where | |
|---|---|---|
| `single_term_evaluations`, `yielded_single_term_evaluations` | `eval_inner`, one add for each single-term evaluation, on every worker | **B** |
| `spawned_eval_tasks` | one add for each par, by the spawning task | no |
| `history_cache_{cont,data,joins}_items` | one add for each history fill | **B**, small |
| `LAST_EMIT_AT_MS` (two statics) | loaded on each history fill and each state-metrics call, written once each 250 ms | read-mostly |
| `LOCK_SEQUENCE` | only when the trace target is enabled | no |
| `metrics::counter!`, `histogram!`, `tracing` spans | many for each operation; with no recorder and no subscriber they are a load of a global and a branch | read-only |

### Locks without a probe

| what | where | writes for each COMM | |
|---|---|---|---|
| History-cache bound check. `enforce_history_cache_bounds` calls `DashMap::len()` on three maps. `len()` takes the read lock of every shard of the map in turn; a read lock is an atomic write to the shard's lock word. `dashmap` 6 sizes a map at 4 shards for each core, rounded up to a power of two: 64 on 10 cores. | each history fill: the first read of a channel's joins, data and continuations. A distinct cell touches 1,024 new channels. | 3 or more fills for each COMM, 3 `len()` each, 64 lock words each: 576 or more atomic writes spread over 192 lines that every worker walks | **B** |
| History-cache bulk clear. The three caches are cleared whole when one holds 512 entries (`MAX_HISTORY_STORE_CACHE_ENTRIES`). `clear()` takes the write lock of every shard. A 1,024-channel cell passes 512. | `enforce_history_cache_bounds` | once or more for each pass, and from then on fills may be repeated for channels whose entry was cleared | **B** when it happens |
| History caches and the radix tree's read cache, `DashMap` entry and insert | each history fill | 1 shard write lock each | by key |
| The in-memory key-value store, one `RwLock<MemoryState>` | a history read that reaches the store | read lock: one atomic write on one line for each read | **B** |
| Hot store maps: 5 maps of 256 `std::sync::RwLock<imbl::HashMap>` shards. A get clones the value under the read lock; a put takes the write lock. The shard is chosen by a SipHash of the whole key. | every get and put of data, continuations and joins | about 10 lock operations, each on its channel's shard | by key; no |
| Channel stripes, 4,096 + 4,096 `tokio::sync::Mutex` | `produce_lock`, `consume_lock` | 2 to 4 acquisitions | by channel; no |
| Produce counter, 4,096 shards | `log_produce` | 1 | by key; no |
| Storage rule, `Mutex<Option<LeftInSpace>>` | `ChargingRSpace`, read 2 or more times for each produce and consume | 4 or more lock and unlock pairs on one line | **B** |
| Meter credits, `Mutex<i64>` | `net_cost`, and a charge of a negative amount | 0 in this cell | no |
| Seal table, three `RwLock<HashMap>` | `from_proto` on each COMM's continuation and data (`decoded`), each term that enters a seal (`entered`), `facts` | about 3 to 5 read locks on three lines | **B** |
| Deferred dispatches, `Mutex<VecDeque>` | one push for each COMM; `inj` pops | 1 pair on one line | **B**, small |
| `funding`, `Mutex<Option<Arc<MembraneMeter>>>` and `deploy_data`, a tokio `RwLock` | where a task reads the deploy's funding or data | not counted | possible |

### The scheduler

Read from the code of this repository only as far as the spawn sites; the
rest is how tokio 1.53's multi-thread scheduler is documented to work.

- The root task spawns 1,024 tasks without yielding. A spawn from a worker
  goes to that worker's own queue, which holds 256; when it is full, half
  of it is moved to the shared injection queue, which is one mutex. So the
  root's loop fills the injection queue several times, and the other nine
  workers take from it and steal from the root's queue. **B**: the
  injection queue's lock and the root worker's queue head.
- Each spawn wakes a parked worker if none is searching: an atomic on the
  shared idle state and, when a worker is parked, a wake-up through the
  kernel. Workers that find no work spin and then park. This is CPU that is
  not reduce, and it grows with the thread count. **B**: the idle state.
- The root awaits the 1,024 handles in order, and `inj` awaits the 1,024
  dispatch handles in order. Each completion writes the task's state word,
  which the awaiting task then reads: one line for each task, moved once.

### The allocator

No global allocator is set for this binary, so it is the system's. Each
task boxes its future, and each produce and consume builds its event, its
hashes and its store values. Memory allocated on one thread and freed on
another goes back through the allocator's shared structures: the compiled
term (allocated by the compiling thread, freed by the workers), every
datum and continuation stored by one task and removed by the task that
completes the COMM, and each spawned future freed by the worker that ran
it. **B**: expected, size unknown.

## What I expect the samples to show, in order

1. Reference counts on the reducer clone, the hot store handle, and the
   seal record and meter: `Arc::clone` and `drop_in_place` under
   `eval_inner`, `get_store`, `seal::current`, `seal::meter`, `charge`.
2. `DashMap::len` under `enforce_history_cache_bounds`.
3. Scheduler frames: stealing, parking and unparking, the injection queue.
4. `malloc` and `free` under the tasks.
5. Mutex slow paths for the five probed locks, about 20 ms of 116 as
   already measured, and for the storage rule.

At 1 thread the same frames should be there with small self time; the
difference between the two files is the answer.

## What was run and what was only read

Run: the debug build with `f1r3lang-ddl`; `--reduce-seconds` on number x
distinct (64 COMMs at 1 and 10 threads, 1,024 at 2), monoid3 x distinct and
number x shared, each ending "each valid"; one cell that does not fire,
ending `not measurable: pass 0: 0 COMMs, expected 4`, status 1; the
`--stages` equality check of T-2 again on monoid3 (equal); the wrapper with
a stand-in for `sample`, to check that it makes the two files. Pass counts
were not kept.

Not run: a release build; the wrapper with the real sampler (the workspace
is Linux); any timed run; unit tests; any other node test; the pre-push
gate; `rustfmt`.

Only read: `reduce.rs` (spawn loop, reducer fields, spawn and deferral
scopes), `accounting/mod.rs`, `rev_stack/seal.rs` (task-locals, table,
`current`, `meter`), `hot_store.rs` (sharded maps, history fill, bound
check, metrics), `rspace.rs` and `ispace_impl.rs` (`get_store`, lock
sequence), `rho-pure-eval/src/env.rs`. Not read: tokio, dashmap and the
system allocator themselves; what is said of them is from their
documentation and my knowledge of them, not from their source.
