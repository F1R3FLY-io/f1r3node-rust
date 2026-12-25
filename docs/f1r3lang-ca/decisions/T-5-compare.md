# T-5-compare: four measuring builds, compared in one sitting

Base: `f1r3lang-ca/T-4-compile-split` at `6b2a301ca`. Session B. This file
cites no Glossary anchors. The STE Check and the reference checker were not
run. No time was taken or kept in the session workspace.

## The four measuring builds

| build | branch | made from |
|---|---|---|
| M-base | `f1r3lang-ca/M-base` | `4a884af60` with the harness (it is the harness branch's own head: the harness was cut from `4a884af60`) |
| M-O-1 | `f1r3lang-ca/M-O-1` | Q's `O-1-meter-locks` at `23b8c6e22`, harness merged |
| M-O-2 | `f1r3lang-ca/M-O-2` | S's `O-2-compile` at `462d3da97`, harness merged |
| M-O-12 | `f1r3lang-ca/M-O-12` | M-O-1 with M-O-2 merged: both, and the harness |

Q's and S's branches are not touched. The commits are in the report that
came with this file and in `git log`.

## What was changed

In the harness (`f1r3lang-ca/T-5-compare`, in every build):

- `--counts` has two more columns after `note`: `event_log_hash` and
  `ledger_hash`. The JSON rows carry them too.
- `scripts/bench/scaling/run-t5-compare-imac.sh`.

On the measuring branches only:

- **M-O-1, M-O-12.** The merge conflicts in `accounting/mod.rs`: Q removed
  `storage_left_in_space`, the function my storage-rule probe was on. Q's
  side is taken whole (the file is equal to Q's). The probe is put on the
  lock that took its place, the shard lock in `storage_rule.rs`
  (`Shared::with`). That is one changed statement and one `use` in Q's
  file, on the measuring branches only. So `storage_rule_*` is the lock on
  one of Q's shards, and is not the same lock as in M-base and M-O-2.
- **M-O-2, M-O-12.** The harness's staged normalize runs inside
  `theory_check::reading_ahead(&proc, ..)`, as S's compiler does.
- The `cost_state` columns need no change: Q's branch keeps the site in
  `lock_probe` and no longer takes a lock through it, so they read 0.

## Decisions

1. **The event-log hash does not depend on the order of the log.** Each
   event's `Debug` text is hashed (BLAKE2b-256), the hashes are sorted, and
   the list is hashed. Two runs with the same events in another order have
   the same hash. Checked: none x number x distinct at 64 COMMs gives one
   hash at 1 and 2 threads and across runs; on one channel the hash and the
   phlo change from run to run, as the events do. So the comparison is on
   distinct cells, as ordered.
2. **The ledger hash is of the two maps the harness already reads**:
   cells for each surface and work phlo for each surface.
3. **Replay's ledger hash is not compared with play's.** It differs on the
   base: replay's ledger lacks the search charge, which the harness already
   allowed for in `work_phlo`. The hash in the row is play's.
4. **The wrapper builds first and measures after.** The eight binaries
   (four builds, with and without probes) are copied to the output's `bin`
   directory; then, for each cell and thread count, the four builds run one
   after the other. Before and after are seconds apart, not a build apart.
   `--bins DIR` reuses the binaries of an earlier run.
5. **The wrapper runs from a copy of itself**, because it changes the
   checkout under its own file. It needs a clean checkout and puts it back
   where it was, also when a build fails.
6. **A difference in the counts stops the run before timing**, status 1,
   with the differing rows printed. `KEEP_GOING=1` times the builds all the
   same and still ends with status 1.
7. **The counts pass compares whole rows**, the note included, on all 25
   distinct cells (the four that are not measurable must be not measurable
   with the same text).

## Something to know about M-O-2 at 1 thread

S's `reading_ahead` starts as many reader threads as the machine has cores
(`threads::count`, from `available_parallelism`) unless a caller sets a
number with `with_readers`. Neither the compiler nor the harness sets one.
So a row at `--threads 1` on M-O-2 and M-O-12 compiles on all cores: its
`compile_cpu_s` can be above its `compile_wall_s`, and it is not a
one-thread row for the compile stage. The harness measures the node as S
left it. If the 1-thread row should hold compile to one thread, the
harness can call `with_readers(threads, ..)`; say so.

## To run

```
scripts/bench/scaling/run-t5-compare-imac.sh <M-base> <M-O-1> <M-O-2> <M-O-12>
```

with the four commits, from a clean checkout of any commit that holds the
script. Output is in `target/scaling/t5-<UTC time>/`.

## Counts taken in the session workspace

Debug builds of the four measuring builds.

**All 25 distinct cells at 64 COMMs, 1 thread, through the wrapper**
(`--bins`, no sampler): every row of M-O-1, M-O-2 and M-O-12 is equal to
M-base's, the two hashes included. The wrapper wrote "counts equal" three
times and went on to its timed step.

**20 distinct cells at 1,024 COMMs, 1 thread** (payloads `number`,
`builtin-term`, `monoid3`, `wide31`, the five guards each): every row of
the three builds is equal to M-base's. The `regex` payload was not run at
1,024 here: in a debug build it is too slow for the workspace. The iMac
run does it.

| cell | COMMs | events | phlo |
|---|---|---|---|
| none x number | 1,024 | 3,072 | 255,997 |
| none x builtin-term | 1,024 | 3,072 | 630,781 |
| none x monoid3 | 1,024 | 3,072 | 1,980,413 |
| none x wide31 | 1,024 | 3,072 | 1,987,581 |

**Theory lookups in one compile**, none x monoid3 x distinct, 64 COMMs:
320 on M-base and M-O-1; 2 on M-O-2 and M-O-12 (one `theory`, one
`sort_order`). Typed terms 128 and bytes 832 on all four. Parser-table
builds: 1 in the first play, 0 after, on all four. Under `--stages` the
split compile gave the compiler's own term in every row on all four.

**Lock acquisitions for each COMM**, 1,024 COMMs, play, probes build of
M-O-12 against the T-4 numbers for the base:

| cell | build | cost_state | cost_log | comm_ledger | event_log | storage_rule |
|---|---|---|---|---|---|---|
| number, distinct | M-base | 17 | 17 | 19 | 3 | 7 |
| number, distinct | M-O-12 | 0 | 17 | 18 | 3 | 5 |
| monoid3, distinct | M-base | 24 | 24 | 26 | 3 | 7 |
| monoid3, distinct | M-O-12 | 0 | 24 | 25 | 3 | 5 |

On M-O-12 `cost_log`, `comm_ledger` and `storage_rule` are locks on a
shard, by reading of Q's branch, so the count of acquisitions is nearly
the same and the contention is what changes: at 10 workers on this
workspace's 2 cores, number x distinct, play, contended acquisitions were
448 / 12 / 625 / 142 on the base (state, log, ledger, event log) and
0 / 0 / 71 / 126 on M-O-12. A weak number, as before. The event log is
not in Q's change and is unchanged.

## What was run and what was only read

Run: debug builds of the four measuring builds without probes, and of
M-O-12 with probes; the wrapper with `--bins` and `SKIP_SAMPLE=1` at 64
COMMs (25 counts cells on 4 builds, then 48 timed rows of 56 fields, times
discarded); the wrapper against stand-in binaries with one differing row
(it printed the difference and stopped with status 1 before timing); the
1,024-wide counts above; the hash stability check of decision 1.

Not run: the wrapper's build step (it changes the checkout and builds in
release eight times); a release build; the sampler; any kept timed run;
the `regex` payload at 1,024; M-O-1 and M-O-2 with probes (M-O-12 holds
both probe changes and was built); unit tests; Q's and S's own tests; the
pre-push gate; `rustfmt`.

Only read: Q's `accounting/mod.rs`, `storage_rule.rs`, `comm_ledger.rs`
and the diff of `charging_rspace.rs`; S's `compiler.rs` diff,
`reading_ahead` and `threads.rs`.

## Re-cut, 24 Dec: five builds

By the manager's rulings on the three points above. M-O-12 is no longer
used; its branch is left on the remote (deleting it is not mine to do).

| build | branch | holds |
|---|---|---|
| M-base | `f1r3lang-ca/M-base` | `4a884af60` and the harness |
| M-O-1 | `f1r3lang-ca/M-O-1` | Q's `O-1-meter-locks` at `25fd8d32f` |
| M-O-2 | `f1r3lang-ca/M-O-2` | S's `O-2-compile` at `30d84a91a` |
| M-O-3 | `f1r3lang-ca/M-O-3` | Q's `O-3-history-cache` at `fb374aae5` |
| M-all | `f1r3lang-ca/M-all` | all three |

Each holds the harness at `10f5d4c5b`. The new heads of O-1 and O-2
descend from the ones first measured, so M-O-1 and M-O-2 were brought up
by merging the new head into the measuring branch, with no forced push.

**Merges.** No merge of this re-cut had a conflict: not Q's new head into
M-O-1, not S's into M-O-2, not the harness into O-3, not M-O-2 and M-O-3
into M-all. The one conflict of the whole work is the earlier one at the
probe site. Outside the harness's own files, each build differs from the
head it measures only by: `shared/src/rust/lock_probe.rs` (the sixth
site), and the storage-rule probe (one line in `accounting/mod.rs` on
M-base, M-O-2 and M-O-3; three lines in `storage_rule.rs` on M-O-1 and
M-all).

**The storage-rule columns are not one lock across the builds.** On
M-base, M-O-2 and M-O-3 they are the meter's one storage-rule mutex. On
M-O-1 and M-all that mutex is gone and the probe is on the lock of one
shard of the storage rule. The wrapper writes this into `notes.txt` beside
the CSV.

**On M-O-2 and M-all the harness** gives `reading_ahead` the parser, and
calls `threads::set_pool_threads(--threads)` at the start of `main`, before
any compile, stopping if the pool was already made. Checked on M-all in a
debug build by the names of the process's threads: at `--threads 1` there
is no `f1r3lang-compile` thread; at `--threads 4` there are 4.

**The wrapper** takes five commits. Its counts pass runs the `regex`
payload at a width it finds itself: from 64 it doubles the width on M-base
while one `regex` cell takes 6 seconds or less, up to `WIDTH`.
`REGEX_WIDTH` sets it by hand. The width used is in `notes.txt` and in
the rows.

### Counts on the five builds, debug

- **Through the wrapper**, all 25 distinct cells at 64 COMMs (`regex` at
  16), 1 thread: every row of the four changed builds is equal to
  M-base's, hashes included. 60 timed rows of 56 fields followed, times
  discarded.
- **20 distinct cells at 1,024 COMMs**, 1 thread (`number`,
  `builtin-term`, `monoid3`, `wide31`): every row of the four changed
  builds is equal to M-base's, and M-base's rows are those of the first
  run of this file.
- **M-all, none x monoid3 x distinct, 64 COMMs, `--stages`**: 2 theory
  lookups, 128 typed terms, 832 bytes, 1 parser-table build in the first
  play and 0 after; the split compile gave the compiler's term in every
  row.
- **M-all with probes, none x number x distinct, 1,024 COMMs, play**:
  acquisitions for each COMM 0 / 17 / 18 / 3 / 5 (state, log, ledger,
  event log, storage rule). Contended at 10 workers on 2 cores: 0 / 0 / 9
  / 20 / 50. A weak number.

Not run in this re-cut: the wrapper's build step, any release build, the
sampler, any kept timed run, `regex` at more than 16 COMMs, probes builds
of M-O-1, M-O-2 and M-O-3 (M-all holds all of their probe code and was
built), unit tests, Q's and S's own tests.

## After the iMac T-5 run, 24 Dec

### The passes line

The sampled run used to stop a fixed time after its start, and the passes
were counted over the whole time the sampler took. When the sampler took
long to write its file (151 s and 910 s in the T-5 sitting) the run had
ended long before, and the count was over a window with no run in it.

Now, in `run-t3-sample-imac.sh` and `run-t5-compare-imac.sh`:

- The sampled run is kept alive until the sampler returns
  (`SAMPLE_GRACE`, 1,800 seconds by default) and is then stopped.
- `passes` and `reduce_ms` are counted in the first `SAMPLE_SECONDS` after
  the sampler was started. That is `window_ms`. `sampler_ms` is still the
  whole time the sampler took.
- `long=1` when the sampler took more than twice `SAMPLE_SECONDS`.
  `ended_early=1` when the run had stopped before the sampler returned.

This rests on the sampler taking its samples in the first `SAMPLE_SECONDS`
and spending the rest on its report. On a busy machine it may start late
or take fewer samples, so a row with `long=1` is to be read with care and
best taken again. Tested with a stand-in sampler: on time (`long=0`), four
times too long (`long=1`), and too long with the run ended
(`ended_early=1`).

### The rerun of the unstable cell

`scripts/bench/scaling/run-t6-rerun-imac.sh`: none x monoid3 x distinct on
M-O-2 and M-all, 1 and 10 threads, 15 rounds. A round is one repetition of
each build after one warm-up, one build after the other, and the first
changes every round. It takes the binaries of the newest `t5-*` run and
builds only if they are not there. It writes the machine's load before
each round to `load.txt`.

### Can the compile pool and the tokio workers contend after compile?

By reading M-all (`compiler/threads.rs`, `theory_check.rs`,
`compiler/concurrent.rs`); rayon and tokio themselves not read.

- **No compile work is left running when compile returns.** The pool has
  two callers, the read-ahead of typed terms and the concurrent normalize
  of a par, and both go through `threads::share`, which is rayon's
  `in_place_scope`: it returns only when every helper has returned. The
  harness's `reduce` starts after that.
- **Reduce does not use the pool** in this cell: there is no guard, and
  the pool's two callers are in the compiler.
- **So what is left is idle threads.** An idle rayon worker yields a
  bounded number of times and then sleeps until a job is given to the
  pool (rayon-core 1.13, from its documentation). For that short tail
  after compile, up to 10 pool threads are runnable beside the 10 tokio
  workers that reduce has just woken: 20 threads on 10 cores. The same
  happens the other way at the start of compile, when the pool is woken
  while tokio workers that have just finished the last repetition's replay
  are still looking for work.
- **The compiled term is now allocated on up to 10 threads** and freed by
  the tokio workers during reduce. On the base it is allocated by one
  thread. The profile shows malloc and free at about 15%; frees of memory
  another thread allocated are the dear ones. This is in M-O-2 as well, so
  alone it does not explain a difference between M-O-2 and M-all.
- **Q's meter shards do not collide with the pool.** A thread takes the
  next of 64 slots on its first charge; 10 tokio workers, 10 pool threads
  and the main thread are 21.
- **Not from reading, a thing to check on the machine:** if the iMac has
  cores of two speeds, 20 threads on 10 cores means some compile or reduce
  work lands on the slow ones in some repetitions and not in others. That
  would give the two-valued times of the T-5 sitting (compile 30 or 158
  ms) and would show more on M-all only because its reduce is shorter.
  `load.txt` and the 15 rounds are there to tell a busy machine from this.

Nothing in this list is a contention that lasts through reduce. If the
rerun is steady, the T-5 sitting was a busy machine. If M-all is again
two-valued and M-O-2 steady, the next step is to sample M-all on this
cell, which the T-3 mode can do with `--payload monoid3`.

### The allocator experiment

On its own branch, `f1r3lang-ca/X-1-allocator`, with its own log
(`docs/f1r3lang-ca/decisions/X-1-allocator.md`). The dependency is on that
branch only.
