# CbC Evidence: casper/src/rust/util/rholang/runtime_manager.rs

- **Status:** discharged
- **Adapter:** rust-regression
- **Commit:** ba53cb11346f8ca6e152faa01a09141158a162e3
- **Verified:** 2026-12-21T14:40:51.380653+00:00

Claim:

> Equal parent state cache keys preserve the main parent, the multiset of secondary hashes and the snapshot and buffer context. Replay validates failed log boundaries before looking up the cache, whose input identity includes the processed failed deploy.

```json
{
  "artifact": {
    "path": "casper/src/rust/util/rholang/runtime_manager.rs",
    "commit": "ba53cb11346f8ca6e152faa01a09141158a162e3"
  },
  "claim": "Equal parent state cache keys preserve the main parent, the multiset of secondary hashes and the snapshot and buffer context. Replay validates failed log boundaries before looking up the cache, whose input identity includes the processed failed deploy.",
  "adapter": "rust-regression",
  "status": "discharged",
  "evidence": {
    "kind": "rust-binding-tests",
    "ref": "docs/cbc-evidence/failed-deploy-merge-accounting.md"
  },
  "verified_at": "2026-12-21T14:40:51.380653+00:00",
  "claim_id": "CLAIM-CASPER-PARENT-CACHE-001",
  "verification_id": "a42ec4c8-e099-49e0-a048-c25191adee08",
  "inputs": {
    "artifact": "casper/src/rust/util/rholang/runtime_manager.rs",
    "source_sha256": "c6e2b32c1d342ac069b179cf87c04f5bf1ee6594fe47438d7c12bf5ee4d84662",
    "claim": {
      "path": "docs/claims/failed-deploy-merge-accounting.md",
      "sha256": "8793ab6f267562814065addfed79c783eaeb11151751682a28bc4e990dce5351"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/failed-deploy-merge-accounting.md": "f1045725376ea1b967a67fbdce08f352424494b3c89f0bbe77582e9a77df7b99"
  }
}
```
