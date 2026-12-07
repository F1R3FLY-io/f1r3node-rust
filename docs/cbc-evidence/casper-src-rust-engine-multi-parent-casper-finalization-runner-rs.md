# CbC Evidence: casper/src/rust/engine/multi_parent_casper/finalization_runner.rs

## Claim CLAIM-DEPLOY-RECONCILIATION-001

- **Status:** pending
- **Adapter:** rust-regression
- **Commit:** 3adb6942037fa14ef624c97791770db3cea4cf43
- **Verified:** 2026-11-27T10:24:57Z

Claim:

> The finalizer preserves carrier index coverage through the reconciliation cutoff on an LFB advance.

```json
{
  "artifact": {
    "path": "casper/src/rust/engine/multi_parent_casper/finalization_runner.rs",
    "commit": "827c848418824b6e28b94d83befb299a48eb7e7b",
    "commit_is_base": true,
    "working_tree": true
  },
  "claim": "The finalizer retains carrier-index coverage through the reconciliation cutoff.",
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
  "verification_id": "c222121e-9128-4af1-860b-6d3695f71204",
  "inputs": {
    "artifact": "casper/src/rust/engine/multi_parent_casper/finalization_runner.rs",
    "source_sha256": "c8e3ea660e16f7a5817c1a3e4006e3f3873259f07bf2d9486787bb898cfbbd57",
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
    "path": "casper/src/rust/engine/multi_parent_casper/finalization_runner.rs",
    "commit": "827c848418824b6e28b94d83befb299a48eb7e7b",
    "commit_is_base": true,
    "working_tree": true
  },
  "claim": "The finalizer supplies the executor facts at the verdict basis on Protocol 7.",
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
  "verification_id": "7216a002-4140-4f0e-baca-71033c90d475",
  "inputs": {
    "artifact": "casper/src/rust/engine/multi_parent_casper/finalization_runner.rs",
    "source_sha256": "c8e3ea660e16f7a5817c1a3e4006e3f3873259f07bf2d9486787bb898cfbbd57",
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
