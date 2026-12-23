# CbC Evidence: casper/src/rust/rholang/replay_runtime.rs


## Claim CLAIM-REPORT-CAPTURE-001

```json
{
  "artifact": {
    "path": "casper/src/rust/rholang/replay_runtime.rs",
    "commit": "a1067ed47",
    "id": "casper-src-rust-rholang-replay-runtime-rs"
  },
  "claim": "CLAIM-REPORT-CAPTURE-001 (docs/claims/report-capture-replay-equivalence.md): with report capture on, the validation replay gives the same post-state, mergeable channel data, block hash leaves, errors, and verdict as with report capture off. The capture only reads and clears the reporting logger buffer after each deploy and system deploy.",
  "adapter": "embedded",
  "status": "pending",
  "evidence": {
    "kind": "bisimilarity-and-regression-tests",
    "ref": "docs/work-logs/task-report-capture-cbc-evidence-2026-12-15.md",
    "counterexample": null,
    "detail": "Binding tier only. validation_replay_gives_the_same_result_with_and_without_report_capture replays blocks with the capture off (the oracle) and on, and compares the post-state, the stored mergeable data, the replay error for a changed deploy cost, and the validate_block_checkpoint verdict for a valid block and for a block with a wrong post-state. A mutant without mergeable tags on the capturing runtime fails the test on the mergeable data. Three regression tests in report_capture_spec.rs, runtime_manager_test (48), and replay_rspace_tests (24) pass. Pull request #1340 records five testbed runs with about 23,500 compared blocks and the same post-state. No TLA+ model or Rocq theorem covers the claim. Tests do not discharge unrestricted semantic equivalence."
  },
  "waiver": null,
  "verified_at": null,
  "claim_id": "CLAIM-REPORT-CAPTURE-001",
  "schema": "cbc-claim/v1",
  "verification_id": "cc50a37d-8d99-4333-bb71-88b249850e2d",
  "inputs": {
    "artifact": "casper/src/rust/rholang/replay_runtime.rs",
    "source_sha256": "e617b740201b4e99ed6d8e6d2f4ea97b3957ccdec8076e6dc59f58d6f3f1071a",
    "claim": {
      "path": "docs/claims/report-capture-replay-equivalence.md",
      "sha256": "61b087a3c39e0ee04336b587e4f4c2746fb06ae86bb6b481ba67eaafcfaeb892"
    }
  },
  "evidence_files": {
    "docs/work-logs/task-report-capture-cbc-evidence-2026-12-15.md": "13dfe2f24b396e51f1aff8311cc8cb7339889a39a84ee967611ac786bf6d7cc4"
  }
}
```
