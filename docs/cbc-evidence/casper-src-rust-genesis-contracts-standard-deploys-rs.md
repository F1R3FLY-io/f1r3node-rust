# CbC Evidence: casper/src/rust/genesis/contracts/standard_deploys.rs


## Claim CLAIM-REV-AMOUNT-256-001

```json
{
  "artifact": {
    "path": "casper/src/rust/genesis/contracts/standard_deploys.rs",
    "commit": "8f65d0212",
    "id": "casper-src-rust-genesis-contracts-standard-deploys-rs"
  },
  "claim": "CLAIM-REV-AMOUNT-256-001 (docs/claims/rev-amount-uint256.md), genesis part: rev_stacks_generator and rev_bonds_generator write each amount from 0 to 2^256 - 1 with amount_literal, which compiles to the canonical amount Par (Int up to i64::MAX, BigInt above), so the genesis contract reads the same amount. A bond stake outside RevAmount is written as a BigInt literal that the genesis contract refuses. pos_v6_generator writes each initial PoS bond as a BigInt literal, and PoSV6.rhox holds every bond as a BigInt, so a genesis stake above i64::MAX reaches PoS exactly and the block close can add, compare, and subtract the bonds.",
  "adapter": "embedded",
  "status": "pending",
  "evidence": {
    "kind": "property-and-regression-tests",
    "ref": "docs/work-logs/task-rev-amount-pos-bigint-2026-12-17.md",
    "counterexample": null,
    "detail": "Binding tier only. The earlier evidence for the literals is in docs/work-logs/task-rev-amount-cbc-evidence-2026-12-15.md. For the PoS bonds: three new pos_bond_admin_spec tests (a PoS bond of 2^65+7, a PoS bond of 1000 on a native bond above 2^65, a genesis stake of 2^65+3) and the v6 and v6_genesis_wallets_spec tests pass (156 passed). Mutants (initial PoS bonds without the n suffix, a settlement that compares with the Int native balance) fail 3 and 10 tests. No TLA+ model, Rocq theorem, or Kani harness covers the claim. Sampled tests do not cover the whole amount domain."
  },
  "waiver": null,
  "verified_at": null,
  "claim_id": "CLAIM-REV-AMOUNT-256-001",
  "schema": "cbc-claim/v1",
  "verification_id": "104f773d-f3cb-432e-a55f-554e7cd3c58a",
  "inputs": {
    "artifact": "casper/src/rust/genesis/contracts/standard_deploys.rs",
    "source_sha256": "ccf5b1da0298f2ff073c07487575f56b488c4f3e4b22da3495acec81e0585e4a",
    "claim": {
      "path": "docs/claims/rev-amount-uint256.md",
      "sha256": "3ef54a3ca060316c46e440da74804ea40ad3a8f5c76a7b597fe016ff516bb95f"
    }
  },
  "evidence_files": {
    "docs/work-logs/task-rev-amount-pos-bigint-2026-12-17.md": "1c17266c3c407541eded03f90273487bf07d7f7c5b6ef0782f7c6e87c9ce49a4"
  }
}
```
