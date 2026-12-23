# CbC Evidence: casper/src/rust/finality/deploy_lifecycle.rs

## Claim DEPLOY-RECONCILIATION

```json
{
  "artifact": {
    "path": "casper/src/rust/finality/deploy_lifecycle.rs",
    "commit": "3adb6942037fa14ef624c97791770db3cea4cf43",
    "commit_is_base": true,
    "working_tree": true
  },
  "claim": "The expiry bound saturates on overflow. The reconciliation horizon adds the merge floor-distance allowance.",
  "adapter": "rust-regression",
  "status": "pending",
  "evidence": {
    "kind": "rust-binding-tests",
    "ref": "docs/cbc-evidence/deploy-reconciliation-pr-1180.md"
  },
  "tiers": {
    "refutation": "pending",
    "construction": "pending",
    "binding": "recorded"
  },
  "verified_at": "2026-11-27T10:24:57Z",
  "verification_id": "b05c5d86-9cf4-4630-99cb-540d6b3b3f8f",
  "inputs": {
    "artifact": "casper/src/rust/finality/deploy_lifecycle.rs",
    "source_sha256": "97b8a6c0709b4570843d3e8c36ad5637f051e456f6724ef3b56f3b0becb39d6b",
    "claim": {
      "path": "docs/claims/deploy-reconciliation.md",
      "sha256": "aaade0deafda4545fce67f39e78ef49f6faea6aeeb4012de3035ebdce9b949d6"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/deploy-reconciliation-pr-1180.md": "82412589ad822423bbcfea8cd3e5eb81c5712d830dd8bbb843a8118661634482"
  },
  "schema": "cbc-claim/v1",
  "claim_id": "DEPLOY-RECONCILIATION"
}
```


## Claim FAILED-DEPLOY-ACCOUNTING

```json
{
  "artifact": {
    "path": "casper/src/rust/finality/deploy_lifecycle.rs",
    "commit": "557be439ff9ccdb5a4dd0750c849c49547d029e6",
    "commit_is_base": true,
    "working_tree": true
  },
  "claim": "Fee and vault effects from failed executions do not settle the executions as Finalized.",
  "adapter": "rust-regression",
  "status": "pending",
  "evidence": {
    "kind": "rust-binding-tests",
    "ref": "docs/cbc-evidence/failed-deploy-merge-accounting.md"
  },
  "verified_at": "2026-12-23T09:02:03Z",
  "tiers": {
    "refutation": "pending",
    "construction": "pending",
    "binding": "recorded"
  },
  "claim_id": "FAILED-DEPLOY-ACCOUNTING",
  "schema": "cbc-claim/v1",
  "verification_id": "75680e0c-b630-4515-b3a6-0dffda9a2282",
  "inputs": {
    "artifact": "casper/src/rust/finality/deploy_lifecycle.rs",
    "source_sha256": "0b6c20794d0da4612455088e018f107be717691a209e9e18014c718e657a2428",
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
