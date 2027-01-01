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


## Claim PR1516-HTTP-BLOCK-AVAILABILITY

```json
{
  "artifact": {
    "path": "casper/src/rust/api/block_api.rs",
    "commit": "3e4f2fca170b53d2f77fa1db93b6f0b9974ed9d8",
    "commit_is_base": true,
    "working_tree": true
  },
  "claim": "In the HTTP block availability fixtures, a full hash succeeds only for a readable matching body in the DAG. Independent of finality, the probe skips block information, transfer enrichment and reports. Only the public router lists and serves it. Responses include no-store even on path rejection.",
  "adapter": "rust-regression",
  "status": "discharged",
  "evidence": {
    "kind": "rust-binding-tests",
    "ref": "docs/cbc-evidence/http-block-availability.md",
    "detail": "All four block_availability tests passed. Both router regressions failed before the fix. This record covers the Rust fixtures only. It does not record maintainer acceptance."
  },
  "waiver": null,
  "verified_at": "2026-12-25T14:08:18Z",
  "claim_id": "PR1516-HTTP-BLOCK-AVAILABILITY",
  "schema": "cbc-claim/v1",
  "verification_id": "00a638b2-3a3c-48b4-82c6-e56b49fafdd0",
  "inputs": {
    "artifact": "casper/src/rust/api/block_api.rs",
    "source_sha256": "9837723e90f40baa168ee8176aba0a51abe05b8a26ca028cf5d6bcfecaf3c21c",
    "claim": {
      "path": "docs/claims/http-block-availability.md",
      "sha256": "8161547f49d92ac405e09900d888f0e35d7224bd9547c2c5d196e0823f4e2238"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/http-block-availability.md": "4dc37ec5b5851c0b829d206fae05750f997e70b14a7a513628b8d37ddb95e3cf"
  }
}
```
