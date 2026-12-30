# CbC Evidence: casper/src/rust/api/block_api.rs

## Claim PR1345-BALANCE-QUERY-BLOCK-REUSE

- **Status:** discharged
- **Adapter:** rust-regression
- **Commit:** cd1142111b585aa54f824de01e2a883a51115c71
- **Verified:** 2026-12-14T19:49:43.693706+00:00

Claim:

> Successful balance queries and other exploratory-deploy callers resolve, read, and decode the selected block body once per request. Deploy-signature verification, state-retention checks, execution limits, and validator restrictions remain in place. Block-hash syntax and block-body availability errors are classified before the exploratory capacity check.

```json
{
  "schema": "cbc-claim/v1",
  "claim_id": "PR1345-BALANCE-QUERY-BLOCK-REUSE",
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


## Claim HTTP-BLOCK-READ-CAPACITY

```json
{
  "artifact": {
    "path": "casper/src/rust/api/block_api.rs",
    "commit": "937a662890f6e08b712d0ee3de0ac4bf84842fbc",
    "commit_is_base": true,
    "working_tree": true
  },
  "claim": "In the HTTP block read fixtures, full and summary requests share two slots for live fault tolerance. Saturation preserves lookup errors and finalized reads. Cancellation stops metered work and the worker holds its slot until exit.",
  "adapter": "rust-regression",
  "status": "discharged",
  "evidence": {
    "kind": "rust-binding-tests",
    "ref": "docs/cbc-evidence/http-block-read-capacity.md",
    "detail": "All four block_read_ tests passed in release mode. The results cover the listed fixtures only."
  },
  "waiver": null,
  "verified_at": "2026-12-30T10:12:58Z",
  "claim_id": "HTTP-BLOCK-READ-CAPACITY",
  "schema": "cbc-claim/v1",
  "verification_id": "0eb1b0e0-ce3c-4042-8a10-a6d8757a1bd3",
  "inputs": {
    "artifact": "casper/src/rust/api/block_api.rs",
    "source_sha256": "3d28a4a6885b09159314be50e5a4499136a64a415485fdc7824144cc67965aab",
    "claim": {
      "path": "docs/claims/http-block-read-capacity.md",
      "sha256": "d17c04916bf9d29ba05dce64d8358547f349b9b4e1879b0cf423097bbae2dedd"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/http-block-read-capacity.md": "f08f20aae8190b8fd2632fa7881765aa64113038d33560701705937dd2af6fa7"
  }
}
```
