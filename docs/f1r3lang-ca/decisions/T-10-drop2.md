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
So on a guarded distinct cell the event-log hash can change from run to run when threads are many, on base also.

### Which event varies

Found on `M-base` with a scratch dump of the play event log, not committed: each event's `Debug` text, sorted, so that order is removed.
true x number x distinct, 4 threads, 128 COMMs; 14 runs gave four hashes. Each log has 384 events.

Two logs with different hashes differ in 2 events for each COMM whose order of arrival differed (2 or 4 events in the pairs compared).
The events are the `IoEvent` of a produce and of a consume on one channel. The field is `guard_charges`. One pair:

| Run | `Consume` (hash `7fb946a6a3..`) | `Produce` (hash `ea294fe1d8..`) |
| --- | --- | --- |
| A | `guard_charges: []` | `guard_charges: [GuardCharge { receive: 7fb946a6a3.., phlo: 0, starved: false }]` |
| B | `guard_charges: [GuardCharge { receive: 7fb946a6a3.., phlo: 0, starved: false }]` | `guard_charges: []` |

The guard charge is the same in both runs. It is carried by the one of the two that arrives second and so runs the guard.
Every other field of the two events is equal, and the `COMM` events are equal. The counts and the ledger hash do not see this.
With no guard there is no guard charge, and the hash does not vary.

### The shared-channel variation at 1 thread

It is a different thing. none x number x shared, 1 thread, 16 COMMs: six runs gave six hashes.
In two of them the produce and consume events are the same sets; 14 of the 16 `COMM` events differ.
Each differing `COMM` has the same consume in both runs and a different produce: which datum a receive takes changes.
By reading, the space shuffles the candidates with a random generator (`shuffle_with_index` in `rspace++/src/rspace/rspace/ops_produce.rs`), so the pairing is not fixed even at 1 thread.

### The wrapper's rule, as ruled

At 1 thread a row must be equal in full. At more than 1 thread the counts and the ledger hash must be equal;
a row that differs in the event-log hash only is printed with that label and counted, and does not stop the run. Overlapping sets of hashes are not accepted as equal.
The counts pass runs at 1 and 2 threads by default.

Not run: the wrapper's build step, any release build, any timing, the harness unit tests, the pre-push gate, rustfmt.
