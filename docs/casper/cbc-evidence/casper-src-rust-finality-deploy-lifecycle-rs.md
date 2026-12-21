# CbC Evidence: casper/src/rust/finality/deploy_lifecycle.rs

- **Status:** discharged
- **Adapter:** rust-regression
- **Commit:** ba53cb11346f8ca6e152faa01a09141158a162e3
- **Verified:** 2026-12-21T14:40:52.185903+00:00

Claim:

> Fee and vault effects from failed executions do not settle the executions as Finalized. The expiry bound saturates on overflow and the reconciliation horizon includes the merge floor-distance allowance.

```json
{
  "artifact": {
    "path": "casper/src/rust/finality/deploy_lifecycle.rs",
    "commit": "ba53cb11346f8ca6e152faa01a09141158a162e3"
  },
  "claim": "Fee and vault effects from failed executions do not settle the executions as Finalized. The expiry bound saturates on overflow and the reconciliation horizon includes the merge floor-distance allowance.",
  "adapter": "rust-regression",
  "status": "discharged",
  "evidence": {
    "kind": "rust-binding-tests",
    "ref": "docs/cbc-evidence/failed-deploy-merge-accounting.md"
  },
  "verified_at": "2026-12-21T14:40:52.185903+00:00",
  "verification_id": "14cf255f-a5f0-41ea-8a88-c6d430c00cdf",
  "inputs": {
    "artifact": "casper/src/rust/finality/deploy_lifecycle.rs",
    "source_sha256": "0b6c20794d0da4612455088e018f107be717691a209e9e18014c718e657a2428",
    "claim": {
      "path": "docs/claims/failed-deploy-merge-accounting.md",
      "sha256": "8793ab6f267562814065addfed79c783eaeb11151751682a28bc4e990dce5351"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/failed-deploy-merge-accounting.md": "f1045725376ea1b967a67fbdce08f352424494b3c89f0bbe77582e9a77df7b99"
  }
}
```
