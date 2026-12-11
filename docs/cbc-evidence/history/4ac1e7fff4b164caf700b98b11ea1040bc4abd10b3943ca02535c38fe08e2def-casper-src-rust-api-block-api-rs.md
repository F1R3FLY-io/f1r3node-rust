# CbC Evidence: casper/src/rust/api/block_api.rs

- **Status:** discharged
- **Adapter:** rust-regression
- **Commit:** b645e8c012333f514a93a76b65f0a0b8e168a2f6
- **Verified:** 2026-12-11T15:29:57.719336+00:00

Claim:

> A balance query reads and decodes the target block body one time. It keeps deploy-signature verification, the state-retention checks, the execution limits, the validator restrictions, and the order of target errors and busy errors.

```json
{
  "artifact": {
    "path": "casper/src/rust/api/block_api.rs",
    "commit": "b645e8c012333f514a93a76b65f0a0b8e168a2f6"
  },
  "claim": "A balance query reads and decodes the target block body one time. It keeps deploy-signature verification, the state-retention checks, the execution limits, the validator restrictions, and the order of target errors and busy errors.",
  "adapter": "rust-regression",
  "status": "discharged",
  "evidence": {
    "kind": "rust-binding-tests",
    "ref": "docs/cbc-evidence/balance-query-block-reuse.md"
  },
  "verified_at": "2026-12-11T15:29:57.719336+00:00",
  "verification_id": "947f1d64-918c-41ba-b99d-2e6d62fb79b8",
  "inputs": {
    "artifact": "casper/src/rust/api/block_api.rs",
    "source_sha256": "5bb38487b023c7b262a06631a0bdd5d01a039d537dc6479e64d19842a6e4017f",
    "claim": {
      "path": "docs/claims/balance-query-block-reuse.md",
      "sha256": "8b05b485711ff1fa4abb283ca7a9d984b1ff6ebdaa1a89183c3dba66b2acd6b7"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/balance-query-block-reuse.md": "540ae15922943685b1815d3b932e560185b5a195205c640236a4bd84275933e8"
  }
}
```
