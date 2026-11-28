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
  "adapter": "embedded",
  "status": "pending",
  "scope": "bounded-refutation-and-binding",
  "evidence": {
    "kind": "model-check-and-lmdb-regression",
    "ref": "docs/cbc-evidence/runs/dag-insert-atomic-20261128-01/report.json",
    "counterexample": null,
    "detail": "Source review checks the single publication transaction. The LMDB regression detects a leaked carrier row on the parent revision and passes on the atomic path. TLC and the Rust tests provide bounded evidence. The construction tier remains pending."
  },
  "waiver": null,
  "verified_at": "2026-11-28T19:42:01Z",
  "claim_id": "CLAIM-DAG-INSERT-BATCH-001",
  "schema": "cbc-claim/v1",
  "verification_id": "b13bdc99-bf8c-42c7-aebf-815872d17331",
  "inputs": {
    "artifact": "block-storage/src/rust/dag/carrier_index.rs",
    "source_sha256": "faefc69cdb646d47caf8e578cb0147cdad56941184501111aa70c5d7112f23c4",
    "claim": {
      "path": "docs/claims/dag-insert-batched-writes.md",
      "sha256": "5ed03eaa836d8b99e0e0993078315bbd43219d7833213050c75736a8c08ab601"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/runs/dag-insert-atomic-20261128-01/report.json": "b72375bc84adce490d783e346e87586a69c147f16d93b9bdc758ad25690d9161"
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
  "adapter": "agentic",
  "status": "pending",
  "scope": "bounded-refutation-and-binding",
  "evidence": {
    "kind": "model-check-and-lmdb-regression",
    "ref": "docs/cbc-evidence/runs/dag-insert-atomic-20261128-01/report.json",
    "counterexample": null,
    "detail": "The updated carrier model and the LMDB rollback and redelivery regression support C1. Full verdict equivalence, construction evidence, and the qualifying soak remain pending."
  },
  "waiver": null,
  "verified_at": "2026-11-28T19:42:01Z",
  "claim_id": "CLAIM-FINALITY-002",
  "schema": "cbc-claim/v1",
  "verification_id": "10ce5847-d38b-4d67-b62d-ef3e62a939e9",
  "inputs": {
    "artifact": "block-storage/src/rust/dag/carrier_index.rs",
    "source_sha256": "faefc69cdb646d47caf8e578cb0147cdad56941184501111aa70c5d7112f23c4",
    "claim": {
      "path": "docs/claims/repeat-deploy-carrier-index-equivalence.md",
      "sha256": "bccc1ed4055f867bb6db46f64fa1a36de740d25231154f36f1fd08efa7b2c60e"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/runs/dag-insert-atomic-20261128-01/report.json": "b72375bc84adce490d783e346e87586a69c147f16d93b9bdc758ad25690d9161"
  }
}
```
