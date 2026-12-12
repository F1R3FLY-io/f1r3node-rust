# P4b-0-tests: is the same-channel join defect reachable end to end?

Tranche P4b-0-tests of "f1r3lang on the cost-accounted line". Branch `f1r3lang-ca/P4b-0-tests`, cut from `f1r3lang-ca/integration` at 8c96f718. It adds tests only. It changes no node behaviour and implements no fix.

The question came from open item O-1 of the design note for the replay consume hook, on branch `f1r3lang-ca/P4b-1` (see [External references](#external-references)).

## 1. Answer

**No. A deploy cannot reach the defect.** The interpreter refuses a join with two binds on one channel in two places, before the join reaches RSpace. The defect is real inside RSpace replay, and no path in the node leads to it today.

- A join that names one channel twice is a compile error. A test observed the error.
- A join whose names resolve to one channel at run time is dropped by the reducer and never fires. A test observed this in 64 of 64 runs, with the same post-state hash in play and in replay in 64 of 64 runs.
- No Rholang source in the repository holds such a join.

O-1 is therefore **not a consensus defect of the node as it is**. It is a latent defect of RSpace replay. It becomes reachable if the restriction on same-channel joins is lifted, or if another client calls RSpace directly.

This also corrects the note: its section 3.2 gave `for (@x <- c & @y <- c where x < y)` as a program that an honest block could hold. The compiler refuses that program. Defect 3.2 of the note is unreachable for the same reason. Defect 3.1, a recorded COMM whose guard is false, does not depend on a same-channel join and is not affected by this result.

## 2. What ran

All tests ran on this branch with stable Rust 1.97.0 and no `RUSTC_BOOTSTRAP`. The pinned name `1.97.0` cannot be downloaded in this environment, so the runs used the installed `stable` toolchain, which reports `rustc 1.97.0 (2d8144b78 2026-07-07)`.

### 2.1 RSpace level

File [`replay_guard_tests.rs`](../../../rspace++/tests/replay_guard_tests.rs). Each test asserts the correct behaviour. The tests that fail carry `#[ignore]`.

| Test | Arrival order | Result, three executions |
|---|---|---|
| T-1, false guard | The receive arrives at stored data | **Fails.** Replay returns the COMM. |
| T-2, guarded same-channel join | The receive arrives at stored data | **Fails.** Play bound (1, 2), replay bound (2, 1), for the sends in the order 1, 2. |
| T-2, guarded same-channel join | A send arrives at the stored join | Passes. |
| T-6, unguarded same-channel join, 64 runs | The receive arrives at stored data | **Fails.** 26, 30 and 24 of 64 runs differed. |
| T-6, unguarded same-channel join, two binds, 64 runs | A send arrives at the stored join | Passes. 0 of 64 differed, in every execution. |
| T-6, unguarded same-channel join, three binds, 64 runs | A send arrives at the stored join, with two data already stored | **Fails.** 31 and 38 of 64 runs differed, in two executions. |
| T-3, T-4 | Controls | Pass. |

The send-arrives order with two binds does not show the defect, because only one stored datum exists and the arriving datum has a fixed place. With three binds, two stored data exist and the difference appears. The three-bind test is an addition to the task.

The default run of the same binary with the filter `replay_` gave 28 passed, 0 failed, 4 ignored.

### 2.2 Interpreter level

File [`same_channel_join_replay_spec.rs`](../../../rholang/tests/same_channel_join_replay_spec.rs). Each run makes new stores, plays the sends, takes a checkpoint, plays the deploy, takes a checkpoint, resets the replay runtime to the first root, rigs the log of the deploy, replays the deploy, checks the replay data, and compares the two post-state hashes.

| Test | Deploy | Result, three executions |
|---|---|---|
| Compile check | `for (@x <- @"c" & @y <- @"c") { @"left"!(x) \| @"right"!(y) }` | The evaluation reports "Receiving on the same channels is currently not allowed". Play never starts. |
| Aliased join, 64 runs | A contract `f(a, b)` with `for (@x <- a & @y <- b) { @"left"!(x) \| @"right"!(y) }`, called as `f!("c", "c")`, with 1 and 2 waiting on `@"c"` | The join fired in 0 of 64 runs. Replay raised no error. The post-state hashes were equal in 64 of 64 runs. |
| Control, 64 runs | The same contract, called as `f!("c", "d")`, with 1 on `@"c"` and 2 on `@"d"` | The join fired in 64 of 64 runs. The post-state hashes were equal in 64 of 64 runs. |

The task asked whether replay fails or yields another hash, and how often. The answer for a deploy is: neither, in 0 of 64 runs, because the join cannot be made to fire.

### 2.3 The two checks in the code

| Check | Where | Effect |
|---|---|---|
| Compile time | [`p_input_normalizer.rs`](../../../rholang/src/rust/interpreter/compiler/normalizer/processes/p_input_normalizer.rs) lines 488–503 | A receive whose binds name one channel twice is the error `ReceiveOnSameChannelsError`. |
| Run time | [`reduce.rs`](../../../rholang/src/rust/interpreter/reduce.rs) lines 1425–1430 | After substitution, a join in which two channels are equal returns without a consume. No error is raised. |

The reducer is the only caller of the RSpace consume in the node sources outside tests: [`reduce.rs`](../../../rholang/src/rust/interpreter/reduce.rs) lines 954 and 1441, through [`charging_rspace.rs`](../../../rholang/src/rust/interpreter/storage/charging_rspace.rs) lines 116, 139 and 309. Both checks also exist at `ca-canary` eb8b1e146, the base of the earlier tranches.

### 2.4 The scan of Rholang sources

A script read every `.rho`, `.rhox` and `.rs` file of the repository, took each `for (...)` receipt, split it at `;` and then at `&`, and compared the channel text of the binds.

| Area | Joins found | Joins with one channel twice |
|---|---|---|
| `casper/src/main/resources` (system contracts and genesis, 20 `.rho` files) | 30 | 0 |
| `rholang/src` | 10 | 0 |
| `casper/src/rust` | 1 | 0 |
| `node/src` | 0 | 0 |
| Whole repository | 263 | 0, apart from the test of this tranche |

The script found both same-channel joins in a probe file that held two, so it detects the form. It compares text. It cannot see two different names that hold one channel at run time; section 2.3 shows that such a join does not fire.

## 3. What follows

- **O-1 does not need escalation as a consensus defect.** It needs a note beside the restriction: the two checks of section 2.3 are what keeps RSpace replay correct for joins, and a change that lifts them must first make the assignment of data to binds reproducible in replay.
- **The silent drop is a behaviour that a developer can meet.** `f!("c", "c")` in section 2.2 gives no error and no COMM. This record takes no position on it.
- **T-1 stands.** The gap on the replay consume path for a false guard is reachable in principle by a proposer that writes its own log. This tranche did not test it at the interpreter level.

## 4. Decisions logged

| # | Decision | Alternative | Reason |
|---|---|---|---|
| 1 | Replaced the planned interpreter test, which could not run, with three: the compile check, the aliased join, and a control on two channels. | Report only that the program does not compile | The aliased join is the only way to ask the question of the interpreter, and the control shows that the harness sees a join that fires. |
| 2 | Added a three-bind test for the send-arrives order. | Only the two-bind test that the task names | The two-bind test passes for a structural reason, and the three-bind test shows that the order is not safe in general. |
| 3 | The new failing test carries `#[ignore]` with the same reference as the earlier ones. | Leave it in the default run | The manager's rule for the ignore marks. The reference points to a file on branch `f1r3lang-ca/P4b-1`. |
| 4 | Used the `stable` toolchain name. | The pinned name `1.97.0` | The pinned name needs a download that this environment refuses. The compiler version is the same. |
| 5 | Wrote this record on the test branch, and a correction to the note on `f1r3lang-ca/P4b-1`. | One place | The results belong with the tests. The note must not keep a wrong example. |
| 6 | Did not run the STE Check, the reference checker or `rustfmt`. | — | The first two are outside this repository. The formatter settings of the repository need a nightly compiler. |

## External references

```yaml cross-reference
reference:
  purpose: current
  repository: https://github.com/F1R3FLY-io/f1r3node-rust
  branch: f1r3lang-ca/P4b-1
  path: docs/f1r3lang-ca/design/P4b-1-replay-consume-hook.md
  url: https://github.com/F1R3FLY-io/f1r3node-rust/blob/f1r3lang-ca/P4b-1/docs/f1r3lang-ca/design/P4b-1-replay-consume-hook.md
```
