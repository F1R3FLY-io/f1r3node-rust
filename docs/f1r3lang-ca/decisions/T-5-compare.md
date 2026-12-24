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
