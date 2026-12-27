# CbC Evidence: casper/src/rust/api/block_api.rs

- **Status:** discharged
- **Adapter:** rust-regression
- **Commit:** 5920aceb8147e563e1e558638cb777317e8de0b2
- **Verified:** 2026-12-14T13:41:28.532993+00:00

Claim:

> Successful balance queries and other exploratory-deploy callers resolve, read, and decode the selected block body once per request. Deploy-signature verification, state-retention checks, execution limits, and validator restrictions remain in place. Block-hash syntax and block-body availability errors are classified before the exploratory capacity check.

```json
{
  "artifact": {
    "path": "casper/src/rust/api/block_api.rs",
    "commit": "5920aceb8147e563e1e558638cb777317e8de0b2"
  },
  "claim": "Successful balance queries and other exploratory-deploy callers resolve, read, and decode the selected block body once per request. Deploy-signature verification, state-retention checks, execution limits, and validator restrictions remain in place. Block-hash syntax and block-body availability errors are classified before the exploratory capacity check.",
  "adapter": "rust-regression",
  "status": "discharged",
  "evidence": {
    "kind": "rust-binding-tests",
    "ref": "docs/cbc-evidence/balance-query-block-reuse.md"
  },
  "verified_at": "2026-12-14T13:41:28.532993+00:00",
  "verification_id": "e52e686d-6e75-4c78-bb63-bb71217c6920",
  "inputs": {
    "artifact": "casper/src/rust/api/block_api.rs",
    "source_sha256": "fc15efddb3aa53e13707d1d90c69834edbbeeedf256dbee09a1c003f841a33d3",
    "claim": {
      "path": "docs/claims/balance-query-block-reuse.md",
      "sha256": "4a3b5f3e4e5140de6424f212089dc9d3638cd248a3816504792761c2516fc595"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/balance-query-block-reuse.md": "545c8c8cea38fd95c8bcb12de4dcf484426b8aa6df59473861c393a6dcad9a0a"
  }
}
```
