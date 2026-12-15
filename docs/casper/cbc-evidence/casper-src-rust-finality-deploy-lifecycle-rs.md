# CbC Evidence: casper/src/rust/finality/deploy_lifecycle.rs

## Claim CLAIM-DEPLOY-RECONCILIATION-001

- **Status:** pending
- **Adapter:** rust-regression
- **Commit:** 3adb6942037fa14ef624c97791770db3cea4cf43
- **Verified:** 2026-11-27T10:24:57Z

Claim:

> The expiry bound saturates on overflow. The reconciliation horizon adds the merge floor-distance allowance.

```json
{
  "artifact": {
    "path": "casper/src/rust/finality/deploy_lifecycle.rs",
    "commit": "827c848418824b6e28b94d83befb299a48eb7e7b",
    "commit_is_base": true,
    "working_tree": true
  },
  "claim": "The expiry bound saturates. Signed reconciliation includes the merge floor-distance allowance.",
  "adapter": "tlc-rocq-rust-binding",
  "status": "pending",
  "evidence": {
    "kind": "verification-report",
    "ref": "docs/cbc-evidence/protocol-7-pr-1118.md"
  },
  "tiers": {
    "refutation": "pending",
    "construction": "pending",
    "binding": "recorded"
  },
  "verified_at": "2026-12-03T15:56:01Z",
  "claim_id": "CLAIM-DEPLOY-RECONCILIATION-001",
  "schema": "cbc-claim/v1",
  "verification_id": "67aaea3c-0a92-459a-a404-846881c60895",
  "inputs": {
    "artifact": "casper/src/rust/finality/deploy_lifecycle.rs",
    "source_sha256": "cf7ebac0555cd8eaef394d36ba3d7f52395ad1dab57ee2f8644e97ebb96555fc",
    "claim": {
      "path": "docs/claims/deploy-reconciliation.md",
      "sha256": "aaade0deafda4545fce67f39e78ef49f6faea6aeeb4012de3035ebdce9b949d6"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/protocol-7-pr-1118.md": "7ebddb6e79af66bd6e0ddcbc680d32fa43f5cf5ba241f5c6bc8ecc5bec709788"
  }
}
```


## Claim CLAIM-PROTOCOL-7-VERDICT-001

```json
{
  "artifact": {
    "path": "casper/src/rust/finality/deploy_lifecycle.rs",
    "commit": "827c848418824b6e28b94d83befb299a48eb7e7b",
    "commit_is_base": true,
    "working_tree": true
  },
  "claim": "Settlement applies the Protocol 7 terminal rules to the persisted execution facts at the basis.",
  "adapter": "tlc-rocq-rust-binding",
  "status": "discharged",
  "evidence": {
    "kind": "verification-report",
    "ref": "docs/cbc-evidence/protocol-7-pr-1118.md"
  },
  "tiers": {
    "refutation": "recorded",
    "construction": "recorded",
    "binding": "recorded"
  },
  "verified_at": "2026-12-03T15:56:00Z",
  "claim_id": "CLAIM-PROTOCOL-7-VERDICT-001",
  "schema": "cbc-claim/v1",
  "verification_id": "5aaf9cc9-1f1e-4a0f-974d-332296ee2f5c",
  "inputs": {
    "artifact": "casper/src/rust/finality/deploy_lifecycle.rs",
    "source_sha256": "cf7ebac0555cd8eaef394d36ba3d7f52395ad1dab57ee2f8644e97ebb96555fc",
    "claim": {
      "path": "docs/claims/protocol-7-verdict.md",
      "sha256": "3728319bf8a2a51c83b9c7ffa2177bf7eeb10d52c6d42541e6751f29236e9c75"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/protocol-7-pr-1118.md": "7ebddb6e79af66bd6e0ddcbc680d32fa43f5cf5ba241f5c6bc8ecc5bec709788"
  }
}
```
