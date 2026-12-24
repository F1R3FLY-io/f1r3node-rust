# CbC Evidence: casper/src/rust/api/block_api.rs

The sync combines changes from `dev` and `ca-canary`. The records retain the source hashes and evidence from their respective branches.
The [balance query](../claims/balance-query-block-reuse.md) and [protocol 7 state reads](../claims/protocol-7-state-read.md) passed verification on their original revisions.
Both claims need verification against the merged source. [Deploy reconciliation](../claims/deploy-reconciliation.md) remains pending.

## Claim CLAIM-BALANCE-QUERY-BLOCK-REUSE-001

```json
{
  "artifact": {
    "path": "casper/src/rust/api/block_api.rs",
    "commit": "cd1142111b585aa54f824de01e2a883a51115c71"
  },
  "claim": "Successful balance queries and other exploratory-deploy callers resolve, read, and decode the selected block body once per request. Deploy-signature verification, state-retention checks, execution limits, and validator restrictions remain in place. Block-hash syntax and block-body availability errors are classified before the exploratory capacity check.",
  "adapter": "rust-regression",
  "status": "pending",
  "evidence": {
    "kind": "rust-binding-tests",
    "ref": "docs/cbc-evidence/balance-query-block-reuse.md"
  },
  "verified_at": "2026-12-14T19:49:43.693706+00:00",
  "verification_id": "3cf61de7-036a-4388-bf23-9db1bfca6854",
  "inputs": {
    "artifact": "casper/src/rust/api/block_api.rs",
    "source_sha256": "fc15efddb3aa53e13707d1d90c69834edbbeeedf256dbee09a1c003f841a33d3",
    "claim": {
      "path": "docs/claims/balance-query-block-reuse.md",
      "sha256": "4a3b5f3e4e5140de6424f212089dc9d3638cd248a3816504792761c2516fc595"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/balance-query-block-reuse.md": "1b3b95e1590e288e09d458854f2149a944a3ff18666a7593ec3bf478eca836d6"
  },
  "claim_id": "CLAIM-BALANCE-QUERY-BLOCK-REUSE-001",
  "schema": "cbc-claim/v1"
}
```

## Claim CLAIM-DEPLOY-RECONCILIATION-001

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
    "commit": "bdfccbfec3d4bb0b7c78f901fb5b0ba9697a55bf",
    "commit_is_base": false,
    "working_tree": false
  },
  "claim": "Protocol 7 data and continuation reads use the validated attested root, with an empty pre-state field.",
  "adapter": "tlc-rocq-rust-binding",
  "status": "pending",
  "evidence": {
    "kind": "verification-report",
    "ref": "docs/cbc-evidence/protocol-7-pr-1376.md"
  },
  "tiers": {
    "refutation": "recorded",
    "construction": "recorded",
    "binding": "recorded"
  },
  "verified_at": "2026-12-14T02:40:52Z",
  "claim_id": "CLAIM-PROTOCOL-7-STATE-READ-001",
  "schema": "cbc-claim/v1",
  "verification_id": "48d60861-39e2-44fe-abe3-ecb23f507e55",
  "inputs": {
    "artifact": "casper/src/rust/api/block_api.rs",
    "source_sha256": "42ea262ac87aa7407f7a8adfe6a63a6ce411e195216f30039f30c53cc7aff61a",
    "claim": {
      "path": "docs/claims/protocol-7-state-read.md",
      "sha256": "71eef62957e9f23c04c286d88dfed327cef17f6ffadbc2649decc25f91edb7e4"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/protocol-7-pr-1376.md": "97808cca84d1375db908cf408fb1cb21a6f6aeffb85bcc2951584eaec5fb1069"
  }
}
```
