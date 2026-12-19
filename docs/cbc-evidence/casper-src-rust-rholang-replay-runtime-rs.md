# CbC Evidence: casper/src/rust/rholang/replay_runtime.rs


## Claim CLAIM-REPORT-CAPTURE-001

```json
{
  "artifact": {
    "path": "casper/src/rust/rholang/replay_runtime.rs",
    "commit": "5f8d8dc22",
    "id": "casper-src-rust-rholang-replay-runtime-rs"
  },
  "claim": "CLAIM-REPORT-CAPTURE-001 (docs/claims/report-capture-replay-equivalence.md): with report capture on, the validation replay gives the same post-state, mergeable channel data, block hash leaves, error type, and verdict as with report capture off, and a used captured report has the post-state of its block.",
  "adapter": "embedded",
  "status": "discharged",
  "evidence": {
    "kind": "tla+rocq+bisimilarity",
    "ref": "docs/cbc-evidence/runs/report-capture-20261217-01/sources.sha256",
    "counterexample": null,
    "detail": "Evidence is the source digest manifest of the Rocq project, the TLA+ model and configurations, and the area README; the Rocq gate checks it. Refutation: TLC 1.7.4 checks ReportCapture.cfg clean (1,032,687 distinct states) and each of five defect configurations fails on its named invariant with exit 12. Construction: Rocq 9.3.0 and coqchk; five MainTheorem theorems are closed under the global context. Binding: rspace++/tests/report_capture_bisim_spec.rs and casper/tests/batch1/report_capture_spec.rs, with three RED controls on production code. The review round of 2026-12-15 bounds the capture buffer by bytes, bounds pending encodes, requires enabled reporting, skips verification without a pre-state, and removes reports by generation; a skipped capture leaves no report, which the model contains. The new tests of that round and the changed skipped-COMM test run in the pull request CI; they were not run locally. The model and the proof did not change. Trusted assumptions A1 to A4 are in the claim. Maintainer acceptance is pending."
  },
  "waiver": null,
  "verified_at": "2026-12-17T10:12:19Z",
  "claim_id": "CLAIM-REPORT-CAPTURE-001",
  "schema": "cbc-claim/v1",
  "verification_id": "467e204c-b422-467d-82c6-4f78f41779e4",
  "inputs": {
    "artifact": "casper/src/rust/rholang/replay_runtime.rs",
    "source_sha256": "e617b740201b4e99ed6d8e6d2f4ea97b3957ccdec8076e6dc59f58d6f3f1071a",
    "claim": {
      "path": "docs/claims/report-capture-replay-equivalence.md",
      "sha256": "6d615e7d375e26b071f9d8f4709176d5c8abdc61dffaa2b5cd5bff576af773a6"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/runs/report-capture-20261217-01/sources.sha256": "e1c557b0383baf60a9fb5fd60b0d18cdd2f3ad356ab91cc55dab991ae72b4fc3"
  }
}
```
