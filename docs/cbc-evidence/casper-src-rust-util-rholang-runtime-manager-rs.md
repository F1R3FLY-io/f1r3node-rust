# CbC Evidence: casper/src/rust/util/rholang/runtime_manager.rs

- **Status:** discharged
- **Adapter:** rocq-tlc-rust
- **Commit:** 2740f2c042fefcc8b8b88e092c79bf82e1517034
- **Verified:** 2026-12-16T03:36:05Z

Claim:

> Equal parent state cache keys preserve the main parent, the multiset of secondary hashes and the snapshot and buffer context.

```json
{
  "artifact": {
    "path": "casper/src/rust/util/rholang/runtime_manager.rs",
    "commit": "2740f2c042fefcc8b8b88e092c79bf82e1517034",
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
    "detail": "The old key returned the previous merge base after a parent swap. Both orders now match fresh computation. The direct merge and floor fallback use distinct entries. TLC checked 36 pairs of orders.",
    "red_exit": 101,
    "formal_red_exit": 12,
    "green_exit": 0,
    "formal_green_exit": 0,
    "invariant": "Inv_CacheMatchesFresh",
    "construction": "parent_state_key_sound",
    "construction_assumptions": 0
  },
  "previous_record": {
    "commit": "2740f2c042fefcc8b8b88e092c79bf82e1517034",
    "sha256": "a2ccaa8804afdf00a65b1703c95d9d61c277a2a19c96eea05c87bbaf657af335"
  },
  "verified_at": "2026-12-16T03:36:05Z",
  "verification_id": "14de425c-48bb-4007-95c9-5d0f25e60051",
  "inputs": {
    "artifact": "casper/src/rust/util/rholang/runtime_manager.rs",
    "source_sha256": "e83d933df14f86a158dbb45c99f57e1edce84ecf6f90b99e247d20780d23dbfc",
    "claim": {
      "path": "docs/claims/casper-parent-state-cache.md",
      "sha256": "58d8e0957aabcf51219e011a7ef9ab63780a3aa188c3074c03264b13bd906587"
    }
  },
  "evidence_files": {
    "casper/tests/merging/floor_fallback_spec.rs": "ca54a09a25dee041e2832d1454e88b8a6c2f91e5d096f3c9660636376447ed09"
  }
}
```
