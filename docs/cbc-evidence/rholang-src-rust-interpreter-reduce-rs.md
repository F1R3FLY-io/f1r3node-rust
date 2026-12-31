# CbC Evidence: rholang/src/rust/interpreter/reduce.rs


## Claim REDUCER-TERM-COLLECTION

```json
{
  "artifact": {
    "path": "rholang/src/rust/interpreter/reduce.rs",
    "commit": "efe7471913a4507fb54317ce8fdd8c98cdd6216b",
    "commit_is_base": true,
    "working_tree": true
  },
  "claim": "In the term collection fixtures, the reducer keeps the ordered variants and payloads, counts only active expressions, uses no output buffer for an empty sequence and rejects 32,768 active terms before dispatch.",
  "adapter": "rust-regression",
  "status": "discharged",
  "evidence": {
    "kind": "rust-binding-tests",
    "ref": "docs/cbc-evidence/reducer-term-collection.md"
  },
  "verified_at": "2026-12-31T11:43:46Z",
  "claim_id": "REDUCER-TERM-COLLECTION",
  "schema": "cbc-claim/v1",
  "verification_id": "10c72611-9325-41e6-b649-9c873e8a10e5",
  "inputs": {
    "artifact": "rholang/src/rust/interpreter/reduce.rs",
    "source_sha256": "d65eb881ef1bb728e9508e5718b5284d86434028d6e586e583b9c8450cc02193",
    "claim": {
      "path": "docs/claims/reducer-term-collection.md",
      "sha256": "7e4a0abc30317b39867dea50f66a27c6056ac0eddfa6b597adec799e7c14ccea"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/reducer-term-collection.md": "1ad1a078e8f7e6260f1ae425f7b1e380a1903e780169296b0b53b27fddc04148"
  }
}
```
