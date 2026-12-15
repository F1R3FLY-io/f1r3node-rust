# Report Capture Replay Equivalence Claim

```yaml
claim_id: CLAIM-REPORT-CAPTURE-001
status: pending
scope: casper-replay
artifacts:
  - casper/src/rust/rholang/replay_runtime.rs
  - casper/src/rust/util/rholang/runtime_manager.rs
  - casper/src/rust/util/rholang/interpreter_util.rs
  - rspace++/src/rspace/replay_rspace.rs
refutation: pending
construction: pending-maintainer-decision
binding: capture-on-off-bisimilarity-and-regression-tests
soak: pending
```

## Status

Pending maintainer acceptance. A bisimilarity test, regression tests, and testbed runs give binding-tier evidence. No formal model or proof covers this claim, so the refutation tier and the construction tier are not reached.

## Claim

With `api-server.report-capture-in-validation` on, the validation replay of a block on a read-only node gives the same result as with the setting off:

- the same post-state hash,
- the same mergeable channel data,
- the same block hash leaves,
- the same replay errors and the same validation verdict.

With the setting off, the validation replay uses the same code path as before this change.

The capture only attaches a reporting logger to a replay space that is spawned from the node's replay space. After each deploy and each system deploy, the capture reads and clears the logger buffer. It does not change the rig, the replay data, the event log, the matcher, or the checkpoint.

A captured report is used only when its post-state hash is equal to the post-state hash of the block. Otherwise the node replays the block for its report.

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

## Evidence

- `casper/tests/batch1/report_capture_spec.rs::validation_replay_gives_the_same_result_with_and_without_report_capture`: a bisimilarity test. The oracle is the production replay with the capture off. The test replays a block of three transfers and a block with a failed deploy in both modes from the same pre-state. It compares the post-state, the stored mergeable channel data, and the replay error for a deploy with a changed cost. It then compares the `validate_block_checkpoint` verdicts for the valid block and for a copy with a wrong post-state, first with the capture off and then on. A mutant that builds the capturing runtime without the mergeable tags fails this test on the mergeable data while the post-state still agrees.
- `casper/tests/batch1/report_capture_spec.rs::report_captured_during_validation_equals_report_replay`
- `casper/tests/batch1/report_capture_spec.rs::contract_installed_after_its_call_reports_a_repeated_consume`
- `casper/tests/batch1/report_capture_spec.rs::capture_buffer_evicts_the_oldest_blocks_beyond_its_capacity`
- Pull request #1340: five testbed `report-prewarm` runs with `report-capture-verify-every = 1` compared about 23,500 blocks on the observer and the bootstrap node. Each block had the same post-state with the capture on. No captured report was rejected, and no block was lost. Three comparisons found a different `CloseBlock` report. The one with detailed diagnostics differed only in a repeated `consume` event. One run restarted the observer during load; the node built reports by replay for the blocks that it validated before the restart, and kept events again after the restart.

## Block hash leaves

`RuntimeManager` discards the block hash leaves at its boundary, so the test cannot compare them. `ReplayRuntimeOps` computes each leaf from the processed deploy after the capture step. The capture step takes a shared reference to the deploy and changes only the capture buffer, so the leaves do not depend on the capture.

## Required code bridge

A Rust proof specification that connects the replay with and without a logger remains necessary for a construction-tier discharge.

## Gate rule

A different post-state, mergeable channel set, leaf set, or verdict with the capture on refutes this claim and blocks completion.
