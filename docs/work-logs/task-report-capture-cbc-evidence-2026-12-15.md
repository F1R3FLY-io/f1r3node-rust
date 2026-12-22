---
task: report-capture-cbc-evidence
branch: feat/report-capture-in-validation
base_commit: a1067ed47c0b0832e676aca29114f204399d82b6
claim: CLAIM-REPORT-CAPTURE-001
handoff_status: pending-maintainer-acceptance
next_steps:
  - The maintainer reviews the four records and the ledger changes, and accepts or rejects each record in PR #1340.
  - After acceptance, record the acceptance in each record and set its status to discharged.
---

# Report capture: CbC evidence

## Scope

Pull request #1340 changes four files that carry `cbc=mandatory`:

- `casper/src/rust/rholang/replay_runtime.rs`
- `casper/src/rust/util/rholang/runtime_manager.rs`
- `casper/src/rust/util/rholang/interpreter_util.rs`
- `rspace++/src/rspace/replay_rspace.rs`

Each file gets a named record for `CLAIM-REPORT-CAPTURE-001` in [the claim document](../claims/report-capture-replay-equivalence.md). The records have the status `discharged` after the second cycle below. The maintainer acceptance in the pull request is still necessary.

## Tier reached

| Tier | Result |
| --- | --- |
| Refutation | Reached in the second cycle. `formal/tlaplus/report_capture` has one clean configuration and five defect controls. |
| Construction | Reached in the second cycle. `formal/rocq/report_capture` has five theorems with closed assumptions. The claim is unbounded, so `not-applicable` does not apply. |
| Binding | Bisimilarity tests in casper and rspace, regression tests, mutation checks, RED controls, and testbed comparison. |

The [area README](../../formal/tlaplus/report_capture/README.md) records the commands and results of the second cycle.

## Binding evidence

The oracle is the production replay with the capture off. The capture-on path must give the same results.

`casper/tests/batch1/report_capture_spec.rs::validation_replay_gives_the_same_result_with_and_without_report_capture` does these checks:

1. Create a block of three transfers and a block with a failed deploy (division by zero) and a transfer.
2. For each block, replay from the same pre-state with the capture off and on. Delete the stored mergeable entry before each run.
3. Compare the post-state with the block and between the two modes.
4. Compare the stored mergeable channel data between the two modes.
5. Increase the cost of the first deploy by one, replay in both modes, and compare the results.
6. Run `validate_block_checkpoint` for the valid block and for a copy with a wrong post-state, with the capture off and then on. Compare the verdicts.
7. Make sure that the valid block leaves a captured report in the buffer.

The test passes. These regression tests also pass:

- `report_captured_during_validation_equals_report_replay`
- `contract_installed_after_its_call_reports_a_repeated_consume`
- `capture_buffer_evicts_the_oldest_blocks_beyond_its_capacity`

## Mutation check

A mutant must fail the bisimilarity test when it breaks the claim.

| Mutant in `runtime_manager.rs` | Result |
| --- | --- |
| The capturing runtime starts from the empty root. | Not detected. The replay resets the space to the block pre-state before it runs, so this mutant is equivalent. |
| The capturing runtime has no mergeable tags. | Detected. The post-state agrees, but the mergeable data differs at step 4. |

The source was restored after each mutant. The second mutant shows that the test checks more than the post-state.

## Commands and results

The source is commit `a1067ed47` plus the new test. The build used a separate target directory, release profile, and `CARGO_BUILD_JOBS=64`.

| Command | Result |
| --- | --- |
| `cargo test --release --test mod batch1::report_capture_spec` (in `casper`) | 4 passed |
| `cargo test --release --test mod util::rholang::runtime_manager_test` (in `casper`) | 48 passed |
| `cargo test --release --test replay_rspace_tests` (in `rspace++`) | 24 passed |

Testbed evidence is in pull request #1340: five `report-prewarm` runs with `report-capture-verify-every = 1` compared about 23,500 blocks. Each block had the same post-state with the capture on.

## Ledger changes

The tooling is the pinned CbC runtime of this branch, revision `e65d5a4206e388d071e086aacb0eadd06a63151b`. Status was also checked with the runtime that `dev` pins, revision `2cfd9faff91e021e1ac3c754278c3ead15973468`.

### runtime_manager.rs and replay_rspace.rs

Each ledger held one legacy record without a claim identifier. The tooling cannot add a named claim to such a ledger. The migration follows the method of commit `72f404519`:

- Add `schema` = `cbc-claim/v1` and an explicit `claim_id` to the legacy record. The status, claim, evidence, waiver, and acceptance do not change.
- Declare the claim set with the legacy claim and `CLAIM-REPORT-CAPTURE-001`.
- Record the new claim as a second named record.

| Ledger | Legacy record | Assigned `claim_id` |
| --- | --- | --- |
| `docs/cbc-evidence/casper-src-rust-util-rholang-runtime-manager-rs.md` | Diagnostic timers preserve replay results (PR #441, discharged) | `PR441-REPLAY-DIAGNOSTICS` |
| `docs/cbc-evidence/rspace-src-rspace-replay-rspace-rs.md` | Waiver that cites the Rocq development of CLAIM-RSPACE-001 | `CLAIM-RSPACE-001` |

Git keeps the original bytes of both ledgers at commit `a1067ed47`.

`PR441-REPLAY-DIAGNOSTICS` follows the naming of `PR299-REJECTION-COUNTS`. The `runtime_manager_test` run above gives fresh evidence for it on the changed bytes, but its record is unchanged.

### interpreter_util.rs

On `dev`, the ledger `docs/casper/cbc-evidence/casper-src-rust-util-rholang-interpreter-util-rs.md` has the status `invalid_record`. It holds three records with the claim identifier `CLAIM-FINALITY-001`. The tooling accepts one record for each claim identifier.

Commits `e3e0eefac` and `da292519d` added two records for later verifications of the same claim. They did not replace the earlier record. The repair does what the tooling does when it records a new verification: the newest record stays, and the earlier records leave the ledger.

- The record of commit `1f1a21eac` (name-seed half, verified 2026-11-25T16:00:19Z) stays. Its detail names the test for the settled-signature half.
- The records of commit `be4b3bec2` (base probe, 2026-11-25) and of the batching change (2026-08-27) leave the ledger. A prose section in the ledger lists them. Git keeps their bytes at commit `a1067ed47`.
- No status, claim, evidence, or waiver text changes.

The maintainer must review this repair.

## Second cycle: refutation and construction

The second cycle adds the refutation tier and the construction tier. It also adds rspace bisimilarity tests and a casper test for the post-state check before a captured report is kept.

```yaml
cycle: 2
claim: CLAIM-REPORT-CAPTURE-001
status: discharged-pending-acceptance
source_revision: a1067ed47c0b0832e676aca29114f204399d82b6
model: formal/tlaplus/report_capture/ReportCapture.tla
red_exit: 101
formal_red_exit: 12
green_exit: 0
formal_green_exit: 0
construction: ReportCapture.MainTheorem
construction_assumptions: 0
expected_violation:
  LoggerFeedback: CoreEquivalent
  DrainTouchesCore: CoreEquivalent
  CaptureErrorAborts: CoreEquivalent
  SubmitWithoutCheck: UsedReportMatchesBlock
  CaptureSurvivesRetry: ReportFromAcceptedRun
observed_violation:
  LoggerFeedback: CoreEquivalent
  DrainTouchesCore: CoreEquivalent
  CaptureErrorAborts: CoreEquivalent
  SubmitWithoutCheck: UsedReportMatchesBlock
  CaptureSurvivesRetry: ReportFromAcceptedRun
tool_versions:
  tlc: 1.7.4
  java: 21.0.13.1
  rocq: 9.3.0
  ocaml: 4.14.2
```

`red_exit` is the exit status of `cargo test` for the RED controls. `formal_red_exit` is the TLC exit status of each defect configuration.

The rspace bisimilarity tests found two differences between any two replays of the same block. They occur with the capture on and with the capture off. The [claim](../claims/report-capture-replay-equivalence.md#scope-and-assumptions) records them.

The second cycle also adds `CLAIM-REPORT-CAPTURE-REGISTRATION-001` for the gate scripts that run the model and the proof.

## Review round of 2026-12-15

The maintainer review of `6ec640b69` requested eight changes. The table gives the change and its test for each finding.

| Finding | Change | Test |
| --- | --- | --- |
| 1. Retained report bytes | `ReportCaptureBuffer` has a byte limit (1 GiB in the node) next to the block limit. It refuses a report larger than the limit. | `capture_buffer_evicts_the_oldest_blocks_beyond_its_byte_limit` |
| 2. Pending encodes | `submit_captured_report` takes one of two encode permits before it starts the encode task. Without a permit, the node skips the capture. | `capture_buffer_refuses_an_encode_beyond_its_pending_limit` |
| 3. Disabled reporting | The node installs the capture only when `api-server.enable-reporting` is on. | `report_capture_needs_a_read_only_node_with_reporting_enabled` |
| 4. Proof digests | The records name `docs/cbc-evidence/runs/report-capture-20261217-01/sources.sha256` as evidence. The Rocq gate checks the manifest. | One added byte in `Capture.v` fails the manifest check. |
| 5. Skipped-COMM regression | The test drops the recorded consume and requires `UnusedCommEvent` with `leftover_count = 1` in both modes. | `a_replay_that_skips_a_recorded_comm_fails_the_same_way_with_capture` |
| 6. Verification below the floor | The verification replay uses the retention floor and pre-state check of the ordinary replay. It is skipped when the pre-state is not available. | `a_captured_report_below_the_floor_is_served_without_a_verification_replay` |
| 7. Stale queue entries | Each insertion has a generation. Eviction skips a queue entry whose generation is not current. | `capture_buffer_evicts_by_the_latest_insertion_of_a_taken_block` |
| 8. Verification interval | `report-capture-verify-every` uses the checked conversion of `report-cache-retention-blocks`. | `report_capture_verify_every_outside_its_range_is_rejected` |

The tests of this round were not run locally. The pull request CI runs them. The model and the proof did not change.

## Review round of 2026-12-21

The second maintainer review, of `71934a68c`, requested four changes.

| Finding | Change | Test |
| --- | --- | --- |
| 1. Memory during the collection | A capture takes one of four slots before the reporting space is spawned, and keeps the slot until the encoded report is in the buffer. The logger reserves the bytes of each event before it copies the event, with a limit of 256 MiB for each block. Without a slot or beyond the limit, the validation continues without the collection. | `saturated_slots_and_an_oversized_trace_keep_the_validation_verdict`, `a_report_beyond_its_limit_is_discarded_and_stays_stopped`, `capture_buffer_refuses_a_capture_beyond_its_slots`, and the bounded replay in both rspace properties |
| 2. Proof manifest in the gate inventory | `check-formal-gate.sh` includes the manifest in its input inventory. | `test-check-formal-gate.sh`: a change to only the manifest invalidates the receipt. |
| 3. Comparison of independent replays | The tests compare independent replays with `equivalent_single_reports` and exact `COMM` counts. The strict encoding round trip uses the same captured report. | `report_captured_during_validation_is_equivalent_to_report_replay` |
| 4. Verification interval | The predicate counts the current report, so an interval of N verifies reports N, 2N, and 3N. | `every_nth_captured_report_is_verified` |

The [area README](../../formal/tlaplus/report_capture/README.md#review-changes) lists the local runs and the RED controls of this round. All five new controls and the two older rspace controls make a test fail. The model and the proof did not change.

### Defect in the rspace property test

The local run of this round found a defect in `capture_replay_keeps_the_post_state_of_plain_replay`. For a block with repeated events and an added operation, the test required the same end from two replays. Repeated replays without capture of the failing block end in two ways: some succeed, and some fail with `UnusedCommEvent`. The replays with capture have the same two ends. The defect is older than this round. The earlier runs did not find it.

The test now accepts, for this class only, each end that a replay without capture also has. All other classes keep the exact comparison. The failing case is in the regression file of the test.

## Merge of dev on 2026-12-22

Pull request #1429 added a record for `casper/src/rust/rholang/replay_runtime.rs` in the single-record format. The merge keeps it in the multi-claim ledger:

- The record gets `schema` = `cbc-claim/v1` and the claim identifier `PR1429-SYSTEM-DEPLOY-MISSING-REPLY`. The status, claim, evidence, and digests do not change.
- The claim set of the ledger declares `CLAIM-REPORT-CAPTURE-001` and `PR1429-SYSTEM-DEPLOY-MISSING-REPLY`.
- `CLAIM-REPORT-CAPTURE-001` is recorded again for the merged bytes.

Pull request #1429 is merged, so this pull request records `PR1429-SYSTEM-DEPLOY-MISSING-REPLY` again for the merged bytes. Its seven regressions passed on the merged source at `1e4097936`. The [verification report](../cbc-evidence/system-deploy-missing-reply.md#merge-with-report-capture) lists the commands and the new digest. The maintainer acceptance is still necessary for both records.
