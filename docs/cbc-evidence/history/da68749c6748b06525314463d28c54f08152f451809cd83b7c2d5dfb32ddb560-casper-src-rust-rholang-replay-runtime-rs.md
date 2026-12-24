# CbC Evidence: casper/src/rust/rholang/replay_runtime.rs


## Claim CLAIM-REPORT-CAPTURE-001

```json
{
  "artifact": {
    "path": "casper/src/rust/rholang/replay_runtime.rs",
    "commit": "6feb7b973",
    "id": "casper-src-rust-rholang-replay-runtime-rs"
  },
  "claim": "CLAIM-REPORT-CAPTURE-001 (docs/claims/report-capture-replay-equivalence.md): with report capture on, the validation replay gives the same post-state, mergeable channel data, block hash leaves, errors, and verdict as with report capture off. The capture only reads and clears the reporting logger buffer after each deploy and system deploy.",
  "adapter": "embedded",
  "status": "pending",
  "evidence": {
    "kind": "bounded-regression-tests",
    "ref": "casper/tests/batch1/report_capture_spec.rs",
    "counterexample": null,
    "detail": "report_captured_during_validation_equals_report_replay asserts the post-state of the capturing validation replay against the block. Pull request #1340 records five testbed report-prewarm runs with report-capture-verify-every = 1, about 23,500 compared blocks, and the same post-state for each block, including a run that restarted the observer. Formal verification was not run. Regression tests do not discharge unrestricted semantic equivalence."
  },
  "waiver": null,
  "verified_at": null,
  "claim_id": "CLAIM-REPORT-CAPTURE-001",
  "schema": "cbc-claim/v1",
  "verification_id": "35fa64d9-e14d-4c32-9547-1c2edde16ec2",
  "inputs": {
    "artifact": "casper/src/rust/rholang/replay_runtime.rs",
    "source_sha256": "e617b740201b4e99ed6d8e6d2f4ea97b3957ccdec8076e6dc59f58d6f3f1071a",
    "claim": {
      "path": "docs/claims/report-capture-replay-equivalence.md",
      "sha256": "b6fab11f1833b6dfbb4a0b9e862d5ec92bb366fb0653d125055ed218993943ca"
    }
  },
  "evidence_files": {
    "casper/tests/batch1/report_capture_spec.rs": "b5844de6b32eee4f1225163b872599362c97a1bfcfa41c56ef312abad55e2b4f"
  }
}
```
