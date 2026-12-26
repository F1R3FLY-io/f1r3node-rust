# T-10-drop2: measuring branches for the second drop

This record cites no Glossary anchors. The STE Check and the reference checker were not run.

## Branches

| Branch | Made of |
| --- | --- |
| `f1r3lang-ca/M-drop2` | `second-drop` at `33d2679d3`, the harness of `M-base` (`10f5d4c5b`), the wrapper |
| `f1r3lang-ca/M-drop2-opt` | `second-drop-opt` at `2ad80a3e6`, `M-drop2`, and the changes below |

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

Not run: the wrapper's build step, any release build, any timing, the harness unit tests, the pre-push gate, rustfmt.
