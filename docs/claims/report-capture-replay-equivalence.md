# Report Capture Replay Equivalence Claim

```yaml
claim_id: CLAIM-REPORT-CAPTURE-001
status: discharged-pending-acceptance
scope: casper-replay
artifacts:
  - casper/src/rust/rholang/replay_runtime.rs
  - casper/src/rust/util/rholang/runtime_manager.rs
  - casper/src/rust/util/rholang/interpreter_util.rs
  - rspace++/src/rspace/replay_rspace.rs
refutation: formal/tlaplus/report_capture/ReportCapture.tla
construction: formal/rocq/report_capture/theories/MainTheorem.v
construction_assumptions: 0
binding: capture-on-off-bisimilarity-and-regression-tests
proof_sources: docs/cbc-evidence/runs/report-capture-20261217-01/sources.sha256
soak: not-required-pending-maintainer-decision
```

## Status

All three tiers ran. The [area README](../../formal/tlaplus/report_capture/README.md) records the commands, the results, and the Rust binding. The named maintainer must still review the applicability classification and accept the records.

The [source digest manifest](../cbc-evidence/runs/report-capture-20261217-01/sources.sha256) lists the SHA-256 digests of the Rocq project, the TLA+ model and its configurations, and the area README. The four `CLAIM-REPORT-CAPTURE-001` records name this manifest as their evidence, so `evidence_files` binds its digest. The Rocq gate (`scripts/ci/check-formal-invariants.sh`) checks the manifest before it builds the proof. A changed proof or model fails the gate until the manifest is refreshed, and a refreshed manifest makes the recorded evidence digest stale.

## Claim

With `api-server.report-capture-in-validation` on, the validation replay of a block on a read-only node gives the same result as with the setting off:

- the same post-state hash,
- the same mergeable channel data,
- the same block hash leaves,
- the same replay errors and the same validation verdict.

With the setting off, the validation replay uses the same code path as before this change.

The capture only attaches a reporting logger to a replay space that is spawned from the node's replay space. After each deploy and each system deploy, the capture reads and clears the logger buffer. It does not change the rig, the replay data, the event log, the matcher, or the checkpoint.

A captured report is used only when its post-state hash is equal to the post-state hash of the block. Otherwise the node replays the block for its report.

The node can skip the capture of a block: when two encodes are in progress, or when the encoded report is larger than the byte limit of the buffer. The buffer also removes the oldest reports when it holds more than its block limit or its byte limit. For these blocks the node replays the block for its report, as it does after a restart. A skip happens after the validation verdict, so it does not change the replay result. The node installs the capture only when `api-server.enable-reporting` is on.

## Formal statement

```text
for each block b, pre-state s:
  replay_capture_on(b, s).post_state      = replay_capture_off(b, s).post_state
  replay_capture_on(b, s).mergeable       = replay_capture_off(b, s).mergeable
  replay_capture_on(b, s).leaves          = replay_capture_off(b, s).leaves
  replay_capture_on(b, s).verdict         = replay_capture_off(b, s).verdict
used(report(b)) => report(b).post_state = post_state_hash(b)
```

## Report equivalence

The number of `consume` and `produce` events in a block report is not a function of the block. The reducer issues a persistent consume again when it fires at once (`rholang/src/rust/interpreter/reduce.rs::reissue_consume`), and the order of parallel branches depends on scheduling. This claim does not state equality of reports. It states the equivalence that the verification uses:

- the same post-state, deploy data, and system deploy data,
- for each batch, the same phase and the same multiset of `COMM` events,
- other events differ at most in repeats of events that both reports contain.

## Scope and assumptions

The claim covers every block, every pre-state, every number of deploys and operations, and every logger that writes only to its own buffer. It also covers validation retries and a failed report read. The claim is not bounded by design, so the construction tier applies.

The claim relies on these trusted assumptions:

- **A1 replay determinism.** The post-state and the error type of a replay are a function of the block and the pre-state. Consensus already relies on this property. This claim does not prove it.
- **A2 logger isolation.** `ReplayRSpace` discards every value that the logger returns. The reporting logger writes only to its own buffers.
- **A3 same spawn.** `spawn_with_logger` builds the replay space from the same history root and installs as `spawn`.
- **A4 derived outputs.** The mergeable channel data comes from the replay state. The block hash leaves come from the processed deploys.

Two replays of the same block can differ in data that the claim does not state:

- A block can contain two events with the same hash. Replay then can match the recorded `COMM` events to them in a different order. The post-state does not change.
- `UnusedCommEvent` lists at most eight leftover events in hash-map order. The list order, and the selection above eight, can change between any two replays.

The claim states the error type and the leftover count. It does not state the leftover list. These differences occur with the capture on and with the capture off.

## Evidence

- Refutation: TLC checks `ReportCapture.cfg` clean. Each of five defect configurations violates its named invariant.
- Construction: Rocq checks five theorems with closed assumptions under `coqchk`.
- Binding: `rspace++/tests/report_capture_bisim_spec.rs` compares generated replays with and without the capture. Two RED controls change the production code and make the tests fail.
- `casper/tests/batch1/report_capture_spec.rs::validation_keeps_a_captured_report_only_for_the_post_state_of_the_block`: a block with a forged post-state gets no captured report. A RED control that submits the report before the post-state check makes this test fail.
- `casper/tests/batch1/report_capture_spec.rs::validation_replay_gives_the_same_result_with_and_without_report_capture`: a bisimilarity test. The oracle is the production replay with the capture off. The test replays a block of three transfers and a block with a failed deploy in both modes from the same pre-state. It compares the post-state, the stored mergeable channel data, and the replay error for a deploy with a changed cost. It then compares the `validate_block_checkpoint` verdicts for the valid block and for a copy with a wrong post-state, first with the capture off and then on. A mutant that builds the capturing runtime without the mergeable tags fails this test on the mergeable data while the post-state still agrees.
- `casper/tests/batch1/report_capture_spec.rs::report_captured_during_validation_equals_report_replay`
- `casper/tests/batch1/report_capture_spec.rs::contract_installed_after_its_call_reports_a_repeated_consume`
- `casper/tests/batch1/report_capture_spec.rs::capture_buffer_evicts_the_oldest_blocks_beyond_its_capacity`
- `casper/tests/batch1/report_capture_spec.rs::capture_buffer_evicts_the_oldest_blocks_beyond_its_byte_limit`: the byte limit removes the oldest reports and refuses a report larger than the limit.
- `casper/tests/batch1/report_capture_spec.rs::capture_buffer_evicts_by_the_latest_insertion_of_a_taken_block`: a block that was taken and inserted again is removed by its latest insertion, not by a stale queue entry.
- `casper/tests/batch1/report_capture_spec.rs::capture_buffer_refuses_an_encode_beyond_its_pending_limit`
- `casper/tests/api/block_report_api_test.rs::a_captured_report_below_the_floor_is_served_without_a_verification_replay`: the node serves a valid captured report below the retention floor and does not start a verification replay for it.
- `rspace++/tests/report_capture_bisim_spec.rs::a_replay_that_skips_a_recorded_comm_fails_the_same_way_with_capture`: the replay drops the recorded consume, and both modes must fail with `UnusedCommEvent` and `leftover_count = 1`.
- Pull request #1340: five testbed `report-prewarm` runs with `report-capture-verify-every = 1` compared about 23,500 blocks on the observer and the bootstrap node. Each block had the same post-state with the capture on. No captured report was rejected, and no block was lost. Three comparisons found a different `CloseBlock` report. The one with detailed diagnostics differed only in a repeated `consume` event. One run restarted the observer during load; the node built reports by replay for the blocks that it validated before the restart, and kept events again after the restart.

## Block hash leaves

`RuntimeManager` discards the block hash leaves at its boundary, so the test cannot compare them. `ReplayRuntimeOps` computes each leaf from the processed deploy after the capture step. The capture step takes a shared reference to the deploy and changes only the capture buffer, so the leaves do not depend on the capture.

## Code bridge

The [correspondence table](../../formal/tlaplus/report_capture/README.md#correspondence) maps each model invariant and theorem to the Rust source and its test. The bridge is a test bridge. It does not extract code from the proof.

## Gate rule

A different post-state, mergeable channel set, leaf set, error type, or verdict with the capture on refutes this claim and blocks completion. A used report with a post-state other than the post-state of the block also refutes this claim.
