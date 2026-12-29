# CbC Evidence: casper/src/rust/rholang/replay_runtime.rs


## Claim CLAIM-REPORT-CAPTURE-001

```json
{
  "artifact": {
    "path": "casper/src/rust/rholang/replay_runtime.rs",
    "commit": "a1067ed47",
    "id": "casper-src-rust-rholang-replay-runtime-rs"
  },
  "claim": "CLAIM-REPORT-CAPTURE-001 (docs/claims/report-capture-replay-equivalence.md): with report capture on, the validation replay gives the same post-state, mergeable channel data, block hash leaves, error type, and verdict as with report capture off, and a used captured report has the post-state of its block.",
  "adapter": "embedded",
  "status": "discharged",
  "evidence": {
    "kind": "tla+rocq+bisimilarity",
    "ref": "formal/tlaplus/report_capture/README.md",
    "counterexample": null,
    "detail": "Refutation: TLC 1.7.4 checks ReportCapture.cfg clean (1,032,687 distinct states), and each of five defect configurations fails on its named invariant with exit 12. Construction: Rocq 9.3.0 compiles formal/rocq/report_capture, coqchk passes, and five MainTheorem theorems are closed under the global context. Binding: rspace++/tests/report_capture_bisim_spec.rs passes with 2000 generated cases per property; casper/tests/batch1/report_capture_spec.rs passes 5 tests, including the capture-on and capture-off bisimilarity test of the first cycle; three RED controls on production code make the tests fail. Trusted assumptions A1 to A4 are in the claim. Maintainer acceptance is pending."
  },
  "waiver": null,
  "verified_at": "2026-12-15T09:03:11Z",
  "claim_id": "CLAIM-REPORT-CAPTURE-001",
  "schema": "cbc-claim/v1",
  "verification_id": "aba0977c-710e-462b-bf04-93081347f5a1",
  "inputs": {
    "artifact": "casper/src/rust/rholang/replay_runtime.rs",
    "source_sha256": "e617b740201b4e99ed6d8e6d2f4ea97b3957ccdec8076e6dc59f58d6f3f1071a",
    "claim": {
      "path": "docs/claims/report-capture-replay-equivalence.md",
      "sha256": "84be76348fba03454c956be84e0f9b52241f819f83a8fcc42615688225565ae3"
    }
  },
  "evidence_files": {
    "formal/tlaplus/report_capture/README.md": "da871400080bdc1ddd80e1005a235468cd570448ff9a234fed0be0b6a3fcdeaf"
  }
}
```
