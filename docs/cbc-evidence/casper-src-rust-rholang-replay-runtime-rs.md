# CbC Evidence: casper/src/rust/rholang/replay_runtime.rs

- **Status:** discharged
- **Adapter:** rust-regression
- **Commit:** ba53cb11346f8ca6e152faa01a09141158a162e3
- **Verified:** 2026-12-21T14:40:50.589894+00:00

Claim:

> Cost-accounted replay rejects failed-deploy logs with inconsistent status, cost or user event boundaries before replaying the deploy.

```json
{
  "artifact": {
    "path": "casper/src/rust/rholang/replay_runtime.rs",
    "commit": "ba53cb11346f8ca6e152faa01a09141158a162e3"
  },
  "claim": "Cost-accounted replay rejects failed-deploy logs with inconsistent status, cost or user event boundaries before replaying the deploy.",
  "adapter": "rust-regression",
  "status": "discharged",
  "evidence": {
    "kind": "rust-binding-tests",
    "ref": "docs/cbc-evidence/failed-deploy-merge-accounting.md"
  },
  "verified_at": "2026-12-21T14:40:50.589894+00:00",
  "verification_id": "c4cc8af0-db12-4779-b56e-c34a7655a497",
  "inputs": {
    "artifact": "casper/src/rust/rholang/replay_runtime.rs",
    "source_sha256": "8b9a0078c1880bdc5c41794c2dc7ac51aaeff01bd8d81a3b8bae5cd495ac4a36",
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
