# CbC Evidence: block-storage/src/rust/dag/carrier_index.rs


## Claim CLAIM-DAG-INSERT-BATCH-001

```json
{
  "artifact": {
    "path": "block-storage/src/rust/dag/carrier_index.rs",
    "commit": "75886902ee5865a140422d8f0ccf8d6a67432ca6",
    "id": "block-storage-src-rust-dag-carrier-index-rs"
  },
  "claim": "docs/claims/dag-insert-batched-writes.md",
  "adapter": "manual",
  "status": "discharged",
  "scope": "dag-insert-construction",
  "evidence": {
    "kind": "kernel-and-production-binding",
    "ref": "docs/cbc-evidence/runs/dag-insert-construction-20261128-01/report.json",
    "counterexample": null,
    "detail": "Closed Rocq proofs cover write counts, ordered row equivalence, and publication over unbounded insert histories. The Rust tests bind the per-item reference, committed rows, and LMDB rollback. The atomic-path TLC evidence still applies."
  },
  "waiver": null,
  "verified_at": "2026-11-28T20:23:16Z",
  "claim_id": "CLAIM-DAG-INSERT-BATCH-001",
  "schema": "cbc-claim/v1",
  "verification_id": "8b0574d1-91bf-4923-bf9c-d77181236810",
  "inputs": {
    "artifact": "block-storage/src/rust/dag/carrier_index.rs",
    "source_sha256": "faefc69cdb646d47caf8e578cb0147cdad56941184501111aa70c5d7112f23c4",
    "claim": {
      "path": "docs/claims/dag-insert-batched-writes.md",
      "sha256": "705a21403d0e6837d104c706eec77c61a4fc8583507a29a48b2f9a69341607c5"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/runs/dag-insert-construction-20261128-01/report.json": "279eb404ff72cce7e4a1f063d6a145f22cdeb360e64949994742f5f644463e86"
  }
}
```


## Claim CLAIM-FINALITY-002

```json
{
  "artifact": {
    "path": "block-storage/src/rust/dag/carrier_index.rs",
    "commit": "75886902ee5865a140422d8f0ccf8d6a67432ca6",
    "id": "block-storage-src-rust-dag-carrier-index-rs"
  },
  "claim": "docs/claims/repeat-deploy-carrier-index-equivalence.md",
  "adapter": "manual",
  "status": "pending",
  "scope": "dag-insert-construction",
  "evidence": {
    "kind": "kernel-and-production-binding",
    "ref": "docs/cbc-evidence/runs/dag-insert-construction-20261128-01/report.json",
    "counterexample": null,
    "detail": "Closed Rocq proofs cover insert-side carrier completeness and uniqueness from states that satisfy those properties. The full claim requires typed verdict equivalence over unavailable history and qualifying soak evidence."
  },
  "waiver": null,
  "verified_at": "2026-11-28T20:23:16Z",
  "claim_id": "CLAIM-FINALITY-002",
  "schema": "cbc-claim/v1",
  "verification_id": "c255b8d6-82a8-4456-ab01-c06e9f310c82",
  "inputs": {
    "artifact": "block-storage/src/rust/dag/carrier_index.rs",
    "source_sha256": "faefc69cdb646d47caf8e578cb0147cdad56941184501111aa70c5d7112f23c4",
    "claim": {
      "path": "docs/claims/repeat-deploy-carrier-index-equivalence.md",
      "sha256": "e00ffbfe2950a31eeb8b41daff1727a2d9c2dba166071ed3a7aec6b820d2f189"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/runs/dag-insert-construction-20261128-01/report.json": "279eb404ff72cce7e4a1f063d6a145f22cdeb360e64949994742f5f644463e86"
  }
}
```
