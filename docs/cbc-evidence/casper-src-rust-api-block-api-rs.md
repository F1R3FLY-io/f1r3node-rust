# CbC Evidence: casper/src/rust/api/block_api.rs

- **Status:** discharged
- **Adapter:** rust-regression
- **Commit:** cd1142111b585aa54f824de01e2a883a51115c71
- **Verified:** 2026-12-14T19:49:43.693706+00:00

Claim:

> Successful balance queries and other exploratory-deploy callers resolve, read, and decode the selected block body once per request. Deploy-signature verification, state-retention checks, execution limits, and validator restrictions remain in place. Block-hash syntax and block-body availability errors are classified before the exploratory capacity check.

```json
{
  "artifact": {
    "path": "casper/src/rust/api/block_api.rs",
    "commit": "cd1142111b585aa54f824de01e2a883a51115c71"
  },
  "claim": "Successful balance queries and other exploratory-deploy callers resolve, read, and decode the selected block body once per request. Deploy-signature verification, state-retention checks, execution limits, and validator restrictions remain in place. Block-hash syntax and block-body availability errors are classified before the exploratory capacity check.",
  "adapter": "rust-regression",
  "status": "discharged",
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
  }
}
```
