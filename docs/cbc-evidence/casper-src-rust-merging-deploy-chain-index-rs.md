# CbC Evidence: casper/src/rust/merging/deploy_chain_index.rs

- **Status:** discharged
- **Adapter:** rust-regression
- **Commit:** 557be439ff9ccdb5a4dd0750c849c49547d029e6
- **Verified:** 2026-12-23T09:02:03Z

Claim:

> A surviving chain exposes only successful user deploy signatures as applied, while retaining the accounting effects of failed user deploys.

```json
{
  "artifact": {
    "path": "casper/src/rust/merging/deploy_chain_index.rs",
    "commit": "557be439ff9ccdb5a4dd0750c849c49547d029e6",
    "commit_is_base": true,
    "working_tree": true
  },
  "claim": "A surviving chain exposes only successful user deploy signatures as applied, while retaining the accounting effects of failed user deploys.",
  "adapter": "rust-regression",
  "status": "discharged",
  "evidence": {
    "kind": "rust-binding-tests",
    "ref": "docs/cbc-evidence/failed-deploy-merge-accounting.md"
  },
  "verified_at": "2026-12-23T09:02:03Z",
  "verification_id": "48345e1a-dd3c-4404-ae87-07f5656edded",
  "inputs": {
    "artifact": "casper/src/rust/merging/deploy_chain_index.rs",
    "source_sha256": "d8c6f6593607214b2f9a60ab5190467034748fc2297a7006b33e6f04519d2f1b",
    "claim": {
      "path": "docs/claims/failed-deploy-merge-accounting.md",
      "sha256": "661c9c4ecc63e7773da0cb22fa0f5b96ca1ae779c707665c8c4f73b3a52a486e"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/failed-deploy-merge-accounting.md": "42dd5d2d3100885fbfe61fa0a26e86763e448a7308b86d208306d0327af9571e"
  }
}
```
