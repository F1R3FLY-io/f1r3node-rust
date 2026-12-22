# CbC Evidence: block-storage/src/rust/dag/carrier_index.rs


## Claim CLAIM-DAG-INSERT-BATCH-001

```json
{
  "artifact": {
    "path": "block-storage/src/rust/dag/carrier_index.rs",
    "commit": "53177da44a9000c466ce75380daf5ea531a385e3",
    "id": "block-storage-src-rust-dag-carrier-index-rs"
  },
  "claim": "docs/claims/dag-insert-batched-writes.md",
  "adapter": "manual",
  "status": "discharged",
  "scope": "dag-insert-lock-scope",
  "evidence": {
    "kind": "production-binding",
    "ref": "docs/cbc-evidence/runs/dag-insert-lock-scope-20261130-01/report.json",
    "counterexample": null,
    "detail": "The insert now takes the carrier guard only for blocks with deploys, and releases the guards before the timing warnings and, without persistence, before the in-memory publication. The Rocq model, TLA+ model, and test sources are unchanged, so the prior construction run still applies to them. The full block-storage release suite passed on the changed source, including the per-item history trace and the LMDB rollback regression."
  },
  "waiver": null,
  "verified_at": "2026-11-30T18:29:45Z",
  "claim_id": "CLAIM-DAG-INSERT-BATCH-001",
  "schema": "cbc-claim/v1",
  "verification_id": "469c2f49-063f-4d18-b426-4ac950accf77",
  "inputs": {
    "artifact": "block-storage/src/rust/dag/carrier_index.rs",
    "source_sha256": "faefc69cdb646d47caf8e578cb0147cdad56941184501111aa70c5d7112f23c4",
    "claim": {
      "path": "docs/claims/dag-insert-batched-writes.md",
      "sha256": "37c31fcb06eb770f16decdbbea04f97b8bf81540281f25b8093a0cca83ab9e0d"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/runs/dag-insert-lock-scope-20261130-01/report.json": "808a1194493193a0c628c5991082250050b961f317481532bed401838b33c75a"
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
