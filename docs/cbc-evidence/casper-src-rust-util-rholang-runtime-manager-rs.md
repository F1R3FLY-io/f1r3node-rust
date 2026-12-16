# CbC Evidence: casper/src/rust/util/rholang/runtime_manager.rs

- **Status:** discharged
- **Adapter:** rocq-tlc-rust
- **Commit:** ab431e72c08e09ab6cd42b42844786feb9db4a4b
- **Verified:** 2026-12-16T04:00:35Z

Claim:

> Equal parent state cache keys preserve the main parent, the multiset of secondary hashes and the snapshot and buffer context.

```json
{
  "artifact": {
    "path": "casper/src/rust/util/rholang/runtime_manager.rs",
    "commit": "ab431e72c08e09ab6cd42b42844786feb9db4a4b",
    "commit_is_base": true,
    "working_tree": true
  },
  "claim_id": "CLAIM-CASPER-PARENT-CACHE-001",
  "claim": "Equal parent state cache keys preserve the main parent, the multiset of secondary hashes and the snapshot and buffer context.",
  "adapter": "rocq-tlc-rust",
  "status": "discharged",
  "evidence": {
    "kind": "proof-and-regression",
    "ref": "casper/tests/merging/floor_fallback_spec.rs",
    "counterexample": null,
    "detail": "A main-parent swap uses a separate entry and matches a fresh merge. A secondary swap returns a marker from the cached result. Evicting that entry made the marker assertion fail. TLC checked all 36 order pairs.",
    "red_exit": 101,
    "formal_red_exit": 12,
    "green_exit": 0,
    "formal_green_exit": 0,
    "invariant": "Inv_CacheMatchesFresh",
    "construction": "parent_state_key_sound",
    "construction_assumptions": 0
  },
  "previous_record": {
    "commit": "ab431e72c08e09ab6cd42b42844786feb9db4a4b",
    "sha256": "dd2c2f934de7c1fae19c7debc7e88eac919f862b8b79c0d7dc3a32c8464385bd"
  },
  "verified_at": "2026-12-16T04:00:35Z",
  "verification_id": "1ae37825-0a29-4b86-9c97-9be2933d33cd",
  "inputs": {
    "artifact": "casper/src/rust/util/rholang/runtime_manager.rs",
    "source_sha256": "e83d933df14f86a158dbb45c99f57e1edce84ecf6f90b99e247d20780d23dbfc",
    "claim": {
      "path": "docs/claims/casper-parent-state-cache.md",
      "sha256": "2071abe362639327bf6fdb87795b60b5a9389c1dc968bc266c0b71ac95f07878"
    }
  },
  "evidence_files": {
    "casper/tests/merging/floor_fallback_spec.rs": "1e4bd33e469fa3d1074698628850d7f8f19b13087bf06dc94399c59e3451c9ef"
  }
}
```
