# Report capture evidence

The [report capture claim](../../../docs/claims/report-capture-replay-equivalence.md) states that a validation replay with report capture gives the same result as a replay without it. It also states that the node uses a captured report only for the post-state of its block.

This README records the applicability review, the three tiers, and the Rust binding for `CLAIM-REPORT-CAPTURE-001`.

## Applicability

| Item | Value |
| --- | --- |
| Claim | `CLAIM-REPORT-CAPTURE-001` |
| Inputs | Every block, every pre-state, every number of deploys and operations per deploy, every validation retry, and every report read result |
| Universal scope | "Every logger" includes each logger that writes only to its own buffer. "Every retry" includes the transient and persistent failures of each attempt. |
| Specification bounds | None. The Rust code puts no limit on the block size or the number of attempts that the claim depends on. |
| Model-checking bounds | Two channels, two data values, at most two deploys, at most two operations per deploy, and two attempts |
| Classification | Unbounded. The construction tier applies. |
| Trusted assumptions | A1 to A4 in the [claim](../../../docs/claims/report-capture-replay-equivalence.md#scope-and-assumptions) |
| Maintainer review | Pending |

The TLC instance is refutation evidence only. The Rocq theorems state the unbounded claim.

## Refutation

`ReportCapture.tla` runs the replay twice in lockstep, once with the capture and once without it. Each step applies the same operation to both runs. The capture run also logs each event, drains its buffer after each deploy, and can lose its report at any deploy.

The model has one knob for each defect class. Each knob changes the capture run as the defect would change the Rust code.

| Configuration | Defect | Expected and observed result |
| --- | --- | --- |
| `ReportCapture.cfg` | None | Exit 0, 1,032,687 distinct states, all invariants hold |
| `LoggerFeedback.cfg` | The logger changes the data that the replay stores | Exit 12, `CoreEquivalent` fails |
| `DrainTouchesCore.cfg` | Draining the report clears the replay event log | Exit 12, `CoreEquivalent` fails |
| `CaptureErrorAborts.cfg` | A failed report read stops the replay | Exit 12, `CoreEquivalent` fails |
| `SubmitWithoutCheck.cfg` | The node keeps a report for a block with a different post-state | Exit 12, `UsedReportMatchesBlock` fails |
| `CaptureSurvivesRetry.cfg` | A retry keeps the report of a failed attempt | Exit 12, `ReportFromAcceptedRun` fails |

Each expected violation has a trace from an initial state. The [TLA+ gate](../../../scripts/ci/check-tla-invariants.sh) runs all six configurations in both tiers. The PR tier with all registrations passed 21 clean configurations and 112 negative controls. The [gate fixture](../../../scripts/ci/test-check-tla-invariants.sh) passed and checks that both tiers include all six configurations.

Run TLC from this directory. Replace `ReportCapture.cfg` with each control configuration to reproduce its verdict.

```bash
java -jar "$TLA_TOOLS_JAR" -workers 1 -config ReportCapture.cfg ReportCapture.tla
```

## Construction

Rocq 9.3.0 compiled [Capture](../../rocq/report_capture/theories/Capture.v) and [MainTheorem](../../rocq/report_capture/theories/MainTheorem.v). `coqchk` passed. Each of the five theorems reported a closed global context.

The proofs quantify over every core state type, operation type, event type, error type, and step function. The step function takes the attempt number, so one attempt can fail and the next can succeed. The logger is any record of a log function and a drain function, and the drain can fail.

| Theorem | Statement |
| --- | --- |
| `replay_outcome_independent_of_logger` | For every logger, the replay with capture gives the same outcome as the replay without it. The outcome is the core state and the leaves, or the error. |
| `verdict_independent_of_capture` | For every retry budget, validation with capture gives the same verdict as validation without it. |
| `captured_report_is_replay_trace` | With the reporting logger, a kept report is the event trace of the replay, deploy by deploy. |
| `used_report_post_state_is_block_post_state` | A submitted report has the post-state that the block claims. |
| `used_report_comes_from_accepted_attempt` | A submitted report is the event trace of the attempt that validation accepted. |

The [Rocq gate](../../../scripts/ci/check-formal-invariants.sh) builds the project, checks its kernel proof, and counts the closed assumptions of all five theorems. The full Rocq gate passed with this project.

Run these commands from `formal/rocq/report_capture`.

```bash
rocq compile -q -Q theories ReportCapture theories/Capture.v
rocq compile -q -Q theories ReportCapture theories/MainTheorem.v
rocq check -silent -Q theories ReportCapture ReportCapture.MainTheorem
```

## Correspondence

| Model invariant | Theorem | Rust source | Rust test |
| --- | --- | --- | --- |
| `CoreEquivalent` | `replay_outcome_independent_of_logger` | `ReplayRSpace::log_comm`, `log_consume`, and `log_produce` discard the logger result. `ReportingRspace` delegates each space operation to its `ReplayRSpace`. | `capture_replay_is_bisimilar_to_plain_replay`, `capture_replay_keeps_the_post_state_of_plain_replay`, `a_replay_that_skips_a_recorded_comm_fails_the_same_way_with_capture`, `validation_replay_gives_the_same_result_with_and_without_report_capture` |
| `VerdictEquivalent` | `verdict_independent_of_capture` | `interpreter_util::replay_block` compares the same computed post-state with and without the capture. | `validation_replay_gives_the_same_result_with_and_without_report_capture`, `saturated_slots_and_an_oversized_trace_keep_the_validation_verdict`, `validation_keeps_a_captured_report_only_for_the_post_state_of_the_block` |
| `UsedReportMatchesBlock` | `used_report_post_state_is_block_post_state` | `replay_block` calls `submit_captured_report` only after the computed post-state equals the block post-state. `submit_captured_report` and `ReportCaptureBuffer::insert` can skip a report, which leaves no report to use. | `validation_keeps_a_captured_report_only_for_the_post_state_of_the_block`, `capture_buffer_evicts_the_oldest_blocks_beyond_its_byte_limit`, `capture_buffer_refuses_a_capture_beyond_its_slots` |
| `ReportFromAcceptedRun` | `captured_report_is_replay_trace`, `used_report_comes_from_accepted_attempt` | `replay_compute_state_inner` makes a new `ReplayRuntimeOps` and a new reporting space for each attempt. `ReportCaptureBuffer` removes a report by its latest insertion. | `capture_replay_is_bisimilar_to_plain_replay`, `report_captured_during_validation_is_equivalent_to_report_replay`, `capture_buffer_evicts_by_the_latest_insertion_of_a_taken_block` |

| Model knob | Rust guard | Binding |
| --- | --- | --- |
| `LoggerFeedback` | The logger methods that `ReplayRSpace` calls return no value that the replay uses. | Source inspection. A change needs a different logger interface. |
| `DrainTouchesCore` | `ReportingRspace::get_report` reads and clears only its report buffers. | RED control |
| `CaptureErrorAborts` | `capture_deploy_report` and `capture_system_deploy_report` return no error. A failed read, for example of a report beyond its byte limit, stops only the capture. | RED control |
| `SubmitWithoutCheck` | The post-state comparison in `replay_block` comes before `submit_captured_report`. | RED control |
| `CaptureSurvivesRetry` | Each call of `replay_compute_state_inner` makes a new capture. | Source inspection |

## Rust binding

The rspace tests run the production spawn paths. `ReplayRSpace::spawn` gives the replay without capture. `ReportingRspace::spawn_from` gives the replay with capture. A third replay uses `ReportingRspace::apply`, the path of the on-demand report. A fourth replay uses `ReportingRspace::spawn_from` with a generated byte limit from 0 to 4095, so its report stops at a different event in each case.

Each generated case plays a block on `RSpace` above a non-empty pre-state. It then replays the recorded log on all four spaces. Some cases drop an operation or add one, so the replay fails.

- When every event has its own hash, the tests require equal results for each operation, equal replay data checks, equal post-states and event logs, and equal reports.
- For other blocks without a dropped or added operation, the tests require equal replay data checks, equal post-states, equal event multisets, and equal `COMM` counts in the reports.
- For other blocks with a dropped or added operation, two replays without capture can end differently. The tests require that the end of each replay with capture is also the end of a replay without capture, in at most 200 repeats. The end is the replay data check, the post-state, and the event multiset. The `COMM` count of the report must also occur in an on-demand report.

The replay data check compares the error type and the leftover count. It compares the leftover list only when the error lists every leftover event.

| Run | Result |
| --- | --- |
| `PROPTEST_CASES=2000 cargo test -p rspace_plus_plus --test report_capture_bisim_spec`, first version | 3 passed |
| RED: `get_report` also takes the replay event log, first version | Both properties fail on the replay data check |
| RED: `spawn_with_logger` resets to the root of the source history, first version | All three tests fail on the post-state |

`a_replay_that_skips_a_recorded_comm_fails_the_same_way_with_capture` drops the recorded consume of a matched pair. Both modes must fail with `UnusedCommEvent` and `leftover_count = 1`. In the first version of the test, the dropped operation was the unmatched produce, and both replays succeeded.

The second RED control is equivalent in a node. The casper replay resets the space to the block pre-state before it runs. The [work log](../../../docs/work-logs/task-report-capture-cbc-evidence-2026-12-15.md#mutation-check) records this result for the same change in `runtime_manager.rs`. The rspace test still checks that `spawn_from` gives the same space as `spawn`.

The casper tests run the validation of real blocks with Rholang deploys. `validation_replay_gives_the_same_result_with_and_without_report_capture` compares the post-state, the stored mergeable channel data, the replay error, and the validation verdict with the capture off and on. A mutant without mergeable tags in the capturing runtime fails this test on the mergeable data.

| Run | Result |
| --- | --- |
| `cargo test -p casper --test mod report_capture_spec`, first version | 5 passed |
| RED: `replay_block` submits the report before it compares the post-state | `validation_keeps_a_captured_report_only_for_the_post_state_of_the_block` fails because the forged block has a report |

Strict Clippy passed for both test targets. The RED controls ran on a scratch copy of the production source at `a1067ed47`. The source was restored after each control.

### Review changes

The review of 2026-12-15 changed the capture buffer, the encode step, the node setup, and the verification replay. These changes add the tests below. The pull request CI ran them.

| Test | Requirement |
| --- | --- |
| `capture_buffer_evicts_the_oldest_blocks_beyond_its_byte_limit` | The buffer keeps its byte limit and refuses a report larger than the limit. |
| `capture_buffer_evicts_by_the_latest_insertion_of_a_taken_block` | A stale queue entry does not remove a block that was inserted again. |
| `capture_buffer_refuses_a_capture_beyond_its_slots` | At most four captures are in progress. The first version of this test limited only the encodes. |
| `a_captured_report_below_the_floor_is_served_without_a_verification_replay` | A captured report below the retention floor is served without a verification replay. |
| `report_capture_needs_a_read_only_node_with_reporting_enabled` | The node installs the capture only when `api-server.enable-reporting` is on. |
| `report_capture_verify_every_outside_its_range_is_rejected` | A negative or overflowing `report-capture-verify-every` is rejected. |

The model and the proof did not change. A skipped capture is a capture that stops, which the model already contains.

The review of 2026-12-21 moved the memory limit from the encode step to the collection of the events. The [review changes](#review-changes) table and the results below apply to the current tests. The model and the proof did not change: a replay without a slot is the replay without capture, and a trace beyond its limit is a failed report read.

| Local run | Result |
| --- | --- |
| `report_capture_bisim_spec`, eight processes with `PROPTEST_CASES=500` | 4 passed in each process |
| `reporting_rspace_tests` | 10 passed |
| `cargo test -p casper --test mod -- report_capture_spec block_report_api_test` | 29 passed |
| `scripts/ci/test-check-formal-gate.sh` | Passed, 59 refusal controls |
| Strict Clippy for the tests of `casper` and `rspace_plus_plus` | Passed |
| RED: the logger ignores the byte limit | `saturated_slots_and_an_oversized_trace_keep_the_validation_verdict` and `a_report_beyond_its_limit_is_discarded_and_stays_stopped` fail |
| RED: a capture starts without a free slot | `saturated_slots_and_an_oversized_trace_keep_the_validation_verdict` and `capture_buffer_refuses_a_capture_beyond_its_slots` fail |
| RED: a stopped capture stops the replay (`CaptureErrorAborts`) | `saturated_slots_and_an_oversized_trace_keep_the_validation_verdict` fails on the replay result |
| RED: the verification predicate uses the count before the current report | `every_nth_captured_report_is_verified` fails with reports 1, 4, and 7 |
| RED: the gate inventory does not contain the manifest | `test-check-formal-gate.sh` fails |
| RED: `get_report` also takes the replay event log | Both rspace properties fail |
| RED: `spawn_with_logger` resets to the root of the source history | Both rspace properties fail on the post-state |

The source was restored after each RED control.

## Source digests

[`sources.sha256`](../../../docs/cbc-evidence/runs/report-capture-20261217-01/sources.sha256) lists the SHA-256 digests of the Rocq project, the TLA+ model and its configurations, and this README. The CbC records name it as their evidence. `scripts/ci/check-formal-invariants.sh --rocq` checks it before it builds the proof.
