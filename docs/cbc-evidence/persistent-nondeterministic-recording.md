# Persistent sends to non-deterministic processes: verification report

These Rust regressions provide binding evidence for the [claim](../claims/persistent-nondeterministic-recording.md). The source is the working tree on base `3b4c5fd8ba3fdd2a5f1aeebacb0b72783ca572b4`.

## Review basis

`git check-attr cbc` reports `mandatory` for `reduce.rs`, `replay_rspace.rs`, `ispace_impl.rs`, `ops_produce.rs` and `trace_log.rs`. This record uses the rust-regression adapter. It does not claim formal-model or kernel-proof results.

## Completed verification

- `cargo test -p rholang --release --test mod -- accounting::non_deterministic_processes_spec`: 14 passed.
- `cargo test -p casper --release --test mod -- a_persistent_send_to_a_non_deterministic_process_replays_identically terms_whose_persistent_sends_and_receives_are_issued_again_replay_identically`: 2 passed.
- `cargo test -p rspace_plus_plus --release`: all passed.
- `cargo test -p rholang --release --test mod`: 442 passed. This includes `cost_should_be_repeatable_when_generated`.
- `cargo test -p rholang --release --test system_reply_peek_spec`: 6 passed.
- `cargo fmt --all -- --check` passed.

| Regression | Assertion |
| --- | --- |
| `replay_a_persistent_gpt4_send_until_out_of_phlo_is_consistent` | A persistent send to a mock GPT-4 that answers each call differently replays with play's cost and failure status. Replay calls the service zero times. The case runs 20 times. |
| `a_persistent_send_to_a_non_deterministic_process_replays_identically` | `replay_compute_state` of the deploy returns the post-state of `compute_state`, ten times. |
| `a_linear_produce_matches_a_comm_only_at_its_recorded_count` | The replay matcher still counts only linear produces. |

## Falsification

- On the base source, `replay_a_persistent_gpt4_send_until_out_of_phlo_is_consistent` fails with `SearchMismatch("the log names datum … which replay never sent …")`, and `a_persistent_send_to_a_non_deterministic_process_replays_identically` fails with `ReplayFailure(SearchMismatch)`. Repeated linear calls do not fail on the base source: each send carries its own random state, so each call has its own produce hash. Only the reissue of a persistent send repeats a hash.
- If the linear branch of `continue_produce_process` stops recording outcomes, the existing single-call replay regressions for GPT-4, DALL-E and text-to-audio fail.
- If replay reads the outcome from the matched COMM in `replay_data` instead of the removed index entry, the persistent-send regression fails with `SearchMismatch`. `replay_data` keeps equal COMMs as one entry with a count.
- If persistent produces are counted, `cost_should_be_repeatable_when_generated` fails on `for (_ <<- @3) { 0 } | for (_ <- @3) { 0 } | @0!!(0) | @3!!(0)` with an unused COMM. A persistent produce is reissued only when it fires from the send side, so its count depends on scheduling.
- In 80 runs each of the persistent send and the linear loop at 50,000 and 200,000 phlo, cost and failure status agree every time. These are the properties that casper compares.

## Source correspondence and limits

- `ReplayRuntimeOps::check_replay_data_with_fix` lets a failed deploy leave recorded COMMs unused. Casper compares only failure status and cost for a replayed deploy. The test helper applies the same rule.
- Replay can report `CanNotReplayFailedNonDeterministicProcess` where play reported out-of-phlo. This happens when play recorded a call as failed because the deploy ran out of phlo during that call. Failure status and cost still agree. The linear loop shows the same behavior.
- `update_produce` panics when a logged position does not hold the fired send. System-process dispatches are never deferred, so the positions stay valid until the deploy's log is taken.
- Play time of a linear loop of calls at 3,200,000 phlo falls from 4,774 ms to 602 ms, because `update_produce` no longer scans the event log.
- The tests exercise mock services and recorded stand-ins. They do not prove every interleaving. No new formal model or kernel proof is claimed.

## Ledger coverage

The named claim is recorded for `reduce.rs` and `replay_rspace.rs`. The ledgers of `ispace_impl.rs`, `ops_produce.rs` and `trace_log.rs` hold single unnamed waivers. The runtime cannot add a named claim to them without a maintainer decision to convert them to claim sets.

## Input identity

| File | SHA-256 |
| --- | --- |
| `rholang/src/rust/interpreter/reduce.rs` | `4c6a28e5d54b837630c0aade25ec40c2a1caffe48cdd9a1256351bb018e96e5c` |
| `rspace++/src/rspace/replay_rspace.rs` | `ea038e249352e960e89b113e16c5a1949a852b706f7fc2d1c3eae21959d8b02f` |
| `rspace++/src/rspace/rspace/ispace_impl.rs` | `578dd431985cd40a21c7de0a4fa1fc165b4029c6544acf0df425b76aef4b0cda` |
| `rspace++/src/rspace/rspace/ops_produce.rs` | `23051c530d1d07fd7cf8ae1bd41338a6652af5f3572c6bc02232ddc929364662` |
| `rspace++/src/rspace/rspace/trace_log.rs` | `d80cbfcadac88d4208308ff9dc0465fbbe664297d2be5a600b29cc6790c86179` |
| `rspace++/src/rspace/rspace_interface.rs` | `afab2f40c58d0d573e8769c629472faa3dc573dde4740d956f829fc812f4f7ef` |
| `rholang/tests/accounting/non_deterministic_processes_spec.rs` | `9f5302c2f0c52343d9b94d57b0f909b733ffb1c351d1d6987cc322a0fc22a56e` |
| `casper/tests/util/rholang/runtime_manager_test.rs` | `9f332194904f1a1283a0fb22c878107b415f4c4e7d81529f88cc57d4bd881d9e` |
