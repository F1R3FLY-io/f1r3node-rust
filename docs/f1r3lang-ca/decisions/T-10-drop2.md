# T-10-drop2: measuring branches for the second drop

This record cites no Glossary anchors. The STE Check and the reference checker were not run.

## Branches

| Branch | Made of |
| --- | --- |
| `f1r3lang-ca/M-drop2` | `second-drop` at `73f4d7e35`, the harness of `M-base` (`10f5d4c5b`), the wrapper |
| `f1r3lang-ca/M-drop2-opt` | `second-drop-opt` at `03d0bffb5`, `M-drop2`, and the changes below |

Neither is for merge. `second-drop-opt` holds O-1, O-3, O-5, O-4 and O-2, and not O-6.

## Decisions

1. The harness needed no change for the second drop's guards.
2. On `M-drop2-opt` the merge had one conflict, at the storage-rule probe, as on `M-O-1`. Q's side is kept whole and the probe is on the shard lock in `storage_rule.rs`.
3. On `M-drop2-opt` the harness is fitted to the compile pool, as on `M-all`: the staged compile calls `theory_check::reading_ahead` with the parser, and `main` sets the pool to `--threads`.
4. On `M-drop2-opt` the harness binary has the feature `bench-mimalloc`, off by default. The wrapper builds `M-drop2-opt` with it and `M-drop2` without it.
5. The wrapper is `scripts/bench/scaling/run-t10-drop2-imac.sh`. Its usage text says what it does.

## Checks run (debug builds, this workspace)

Through the wrapper, with both debug binaries: 25 distinct cells, 1 and 2 threads, 64 COMMs (regex 16).

- All 50 rows are equal on the two builds: counts, event-log hash, ledger hash.
- 22 of 25 cells fire on each build (44 of 50 rows).
- Refused at compile: behavioral x number. The normalizer refuses a modality outside the where-condition of a receive.
- Not written by the harness: scalar x monoid3 and scalar x wide31. The payload holds no scalar.
- structural x number (`where c matches 7`) fires, with G-8 merged.
- The `M-drop2-opt` binary has mimalloc symbols.

## The event-log hash at 4 threads

Rerun at the heads above, which hold S's carry of compiler state: at 1 and 2 threads and 64 COMMs all 50 rows are equal again.

At 4 threads and 128 COMMs the wrapper stopped on some guarded cells. In each such row the counts and the ledger hash were equal; only the event-log hash differed.
This is not from the optimizations. For true x number at 4 threads and 128 COMMs, 16 runs of each build:

| Build | Event-log hashes seen |
| --- | --- |
| `M-base` (base, `10f5d4c5b`) | one value 12 times, two others 2 times each |
| `M-drop2` | the same value 11 times, the same two others 2 times each, a fourth once |
| `M-drop2-opt` | the same value 9 times, one of the same others 7 times |

The ledger hash was one value in all 48 runs. With no guard the event-log hash was one value in 12 runs at 4 threads.
At 2 threads and 64 COMMs it was one value in 16 runs of each of the two builds, and in 12 runs of base.
So on a guarded distinct cell the event-log hash can change from run to run when threads are many, on base also. I did not find which event changes.
The wrapper keeps its rule, stop on any difference, and now says when a row differs in the event-log hash only.
Its counts pass runs at 1 and 2 threads by default.

Not run: the wrapper's build step, any release build, any timing, the harness unit tests, the pre-push gate, rustfmt.
