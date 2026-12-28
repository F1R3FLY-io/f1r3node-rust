# O-5-env-share: decisions

Base: `4a884af60`. Ruling from Meredith, 25 Dec: build change 3 of T-7-copy-sizing.
`Env` holds its terms behind a reference count inside, with no caller change.

This record cites no Glossary anchors. The STE Check and the reference checker were not run.

## What changed

| File | Change |
| --- | --- |
| `rho-pure-eval/src/env.rs` | `bindings` is `Vector<Arc<A>>`. `put` and `extended` wrap each term once. `get` clones the term out, as before. A test module is added. |
| `rho-pure-eval/Cargo.toml` | `proptest` as a dev-dependency, at the workspace version. |
| `Cargo.lock` | One line: `rho-pure-eval` depends on `proptest`. |

No other file changed. No caller changed.

## Decisions

1. The public surface is the same: `new`, `default`, `level`, `put`, `extended`, `get`, `shift`, the public field `shift`,
   `Clone` and `Debug`. The `Debug` text is the same, because `Arc` prints as the value it holds.
2. `get` returns an owned term, as its signature says. The copy that `eval_var` makes of the term it reads stays.
   To stop that copy, `get` must return a shared term, and that changes callers. It is not done here.
3. The old implementation is kept in the test module as `OldEnv`, for the property test.
4. The property test turns off proptest's regression file, so a failure does not write into the source tree.

## Exit test

Run in this workspace, debug builds, counts only.

| Check | Result |
| --- | --- |
| `cargo test -p rho-pure-eval` | 43 passed, 0 failed: the 41 tests that were there and 2 new ones |
| Property test | 512 cases; each case is up to 60 steps of `put`, `extended`, `shift`, clone and return to a kept environment, `default`. After each step `level`, `shift`, `get` at every index in reach and out of reach, and the `Debug` text agree with `OldEnv`, on the current environment and on every kept one |
| The property test with a fault planted in `get` | fails, with a minimal case; the fault was then removed |
| Sharing test | after a push to a clone of an environment of 100 terms, each of the 100 terms is the same allocation in both |
| `cargo check --workspace --all-targets` | passes, with default features and with `f1r3lang-ddl` |
| 25 distinct cells, 1 and 2 threads, 64 COMMs (regex 16), `M-O-5` against `M-base` | all 50 rows equal: counts, event-log hash, ledger hash. 42 rows fire; the other 8 are the 4 cells that do not fire on base, and they are equal too |

## Bytes and allocations for each COMM

Scratch counters of T-7, not committed. Cell none x payload x distinct, 1,024 COMMs, play, mean of 13 passes.
Heap bytes only.

| Payload | Threads | Bytes before | Bytes after | Allocations before | Allocations after |
| --- | --- | --- | --- | --- | --- |
| number | 1 | 245,362 | 207,996 | 691.5 | 691.5 |
| number | 2 | 245,405 | 207,998 | 691.5 | 691.5 |
| monoid3 | 1 | 388,818 | 351,520 | 1,253.5 | 1,253.5 |
| monoid3 | 2 | 388,842 | 351,507 | 1,253.4 | 1,253.4 |

Before is `M-base`, after is `M-O-5`. The change is 37.3 KB for each COMM: 15% of number, 10% of monoid3.

| Site | Bytes before | Bytes after |
| --- | --- | --- |
| `build_env` | 20,160 | 1,496 |
| `eval_new` | 30,444 | 11,780 |

At each of the two sites one allocation of 18,976 bytes for each COMM became one of 312 bytes: the term and its two counts.
No allocation of a chunk of pointers shows at either site. The number of allocations is the same.
The space's consume moved by 38 bytes for each COMM (number) and 30 (monoid3); T-7 saw the same site move with table growth.

T-7 gave 242,900 and 386,400 bytes. Those were on `M-all`; these are on base.

## Measuring branch

`f1r3lang-ca/M-O-5`: this branch with `M-base` (`10f5d4c5b`) merged, and `scripts/bench/scaling/run-o5-env-imac.sh`.
The wrapper builds `M-base` and `M-O-5` in release, checks counts and hashes on the two distinct cells, and stops before timing if a row differs.
It then times the three T-2 cells at 1 and 10 threads, 15 rounds, one repetition of each build a round, the first build changing every round.
The builds have no lock probes.

Run here with debug binaries: the wrapper's flow at 64 COMMs, 2 rounds, and the stop with status 1 on a row that differs.
Not run: its build step, any release build, any timing.

## Not run

The pre-push gate, rustfmt, the tests of crates other than `rho-pure-eval`, a node that serves a shard.
