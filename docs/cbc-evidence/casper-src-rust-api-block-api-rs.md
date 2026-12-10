# CbC Evidence: casper/src/rust/api/block_api.rs

## Claim CLAIM-DEPLOY-RECONCILIATION-001

- **Status:** pending
- **Adapter:** rust-regression
- **Commit:** 3adb6942037fa14ef624c97791770db3cea4cf43
- **Verified:** 2026-11-27T10:24:57Z

Claim:

> The reconciliation API checks the query identity and uses the adopted floor. Signature-only requests use the register.

```json
{
  "artifact": {
    "path": "casper/src/rust/api/block_api.rs",
    "commit": "827c848418824b6e28b94d83befb299a48eb7e7b",
    "commit_is_base": true,
    "working_tree": true
  },
  "claim": "Signed reconciliation checks identity and reads the adopted floor. Signature-only requests use the register.",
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
  "verified_at": "2026-12-03T15:56:00Z",
  "claim_id": "CLAIM-DEPLOY-RECONCILIATION-001",
  "schema": "cbc-claim/v1",
  "verification_id": "1e38c1e9-4f95-4a41-afaa-6fdcf9eb65fc",
  "inputs": {
    "artifact": "casper/src/rust/api/block_api.rs",
    "source_sha256": "0ba994c6540d006eb16104ec6d7f7d99c446a6f895ded68a5cb23f5499929537",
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


## Claim CLAIM-PROTOCOL-7-STATE-READ-001

```json
{
  "artifact": {
    "path": "casper/src/rust/api/block_api.rs",
    "commit": "827c848418824b6e28b94d83befb299a48eb7e7b",
    "commit_is_base": true,
    "working_tree": true
  },
  "claim": "Protocol 7 data and continuation reads use the validated attested root.",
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
  "verified_at": "2026-12-03T15:55:59Z",
  "claim_id": "CLAIM-PROTOCOL-7-STATE-READ-001",
  "schema": "cbc-claim/v1",
  "verification_id": "e81c0f38-44ce-4f45-8d5a-91a1ed5d6f78",
  "inputs": {
    "artifact": "casper/src/rust/api/block_api.rs",
    "source_sha256": "0ba994c6540d006eb16104ec6d7f7d99c446a6f895ded68a5cb23f5499929537",
    "claim": {
      "path": "docs/claims/protocol-7-state-read.md",
      "sha256": "6bec83f946654add531a1ba8948875a2e57f6871aaa889dd24fd21fa5f469694"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/protocol-7-pr-1118.md": "7ebddb6e79af66bd6e0ddcbc680d32fa43f5cf5ba241f5c6bc8ecc5bec709788"
  }
}
```
