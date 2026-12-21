# CbC Evidence: casper/src/rust/merging/deploy_chain_index.rs

- **Status:** discharged
- **Adapter:** rust-regression
- **Commit:** ba53cb11346f8ca6e152faa01a09141158a162e3
- **Verified:** 2026-12-21T14:40:50.987007+00:00

Claim:

> A surviving chain exposes only successful user deploy signatures as applied, while retaining the accounting effects of failed user deploys.

```json
{
  "artifact": {
    "path": "casper/src/rust/merging/deploy_chain_index.rs",
    "commit": "ba53cb11346f8ca6e152faa01a09141158a162e3"
  },
  "claim": "A surviving chain exposes only successful user deploy signatures as applied, while retaining the accounting effects of failed user deploys.",
  "adapter": "rust-regression",
  "status": "discharged",
  "evidence": {
    "kind": "rust-binding-tests",
    "ref": "docs/cbc-evidence/failed-deploy-merge-accounting.md"
  },
  "verified_at": "2026-12-21T14:40:50.987007+00:00",
  "verification_id": "5b9d1b01-7f1c-4d65-9c1d-28f0bbb85bcd",
  "inputs": {
    "artifact": "casper/src/rust/merging/deploy_chain_index.rs",
    "source_sha256": "d8c6f6593607214b2f9a60ab5190467034748fc2297a7006b33e6f04519d2f1b",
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
