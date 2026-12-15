# CbC Evidence: casper/src/rust/genesis/contracts/standard_deploys.rs


## Claim CLAIM-REV-AMOUNT-256-001

```json
{
  "artifact": {
    "path": "casper/src/rust/genesis/contracts/standard_deploys.rs",
    "commit": "e5b7a5ddf",
    "id": "casper-src-rust-genesis-contracts-standard-deploys-rs"
  },
  "claim": "CLAIM-REV-AMOUNT-256-001 (docs/claims/rev-amount-uint256.md), genesis part: rev_stacks_generator and rev_bonds_generator write each amount from 0 to 2^256 - 1 with amount_literal, which compiles to the canonical amount Par (Int up to i64::MAX, BigInt above), so the genesis contract reads the same amount. A bond stake outside RevAmount is written as a BigInt literal that the genesis contract refuses.",
  "adapter": "embedded",
  "status": "pending",
  "evidence": {
    "kind": "property-and-regression-tests",
    "ref": "docs/work-logs/task-rev-amount-cbc-evidence-2026-12-15.md",
    "counterexample": null,
    "detail": "Binding tier only. New rev_stack tests compile amount_literal for 0, 2^256 - 1, 2^k - 1, 2^k, and 2^k + 1 (k = 1, 32, 63, 64, 127, 128, 160, 192, 255) and for random 256-bit amounts, and require amount_par, amount_arg, and stored_amount to give the same amount. Property tests compare checked_sum and saturating_add with BigUint addition. v6_genesis_wallets_spec (5), rev_genesis_spec (14), and signed_region_spec (13) pass. Mutants (a literal without the n suffix, two units for a repeated signature) fail these tests. No TLA+ model, Rocq theorem, or Kani harness covers the claim. Sampled tests do not cover the whole amount domain."
  },
  "waiver": null,
  "verified_at": null,
  "claim_id": "CLAIM-REV-AMOUNT-256-001",
  "schema": "cbc-claim/v1",
  "verification_id": "871e6291-60d5-43d0-8e64-e2b975f46f35",
  "inputs": {
    "artifact": "casper/src/rust/genesis/contracts/standard_deploys.rs",
    "source_sha256": "1bdd624825df2a5d3d73730f94aef71136f5fbdc4ceb7d0e093cfb071bd16086",
    "claim": {
      "path": "docs/claims/rev-amount-uint256.md",
      "sha256": "851fa3056b9b0c7a71d11f4a563b921069834874c4b15187be960bb07ef3d69a"
    }
  },
  "evidence_files": {
    "docs/work-logs/task-rev-amount-cbc-evidence-2026-12-15.md": "d29626729d99fe0f6cfdcd1b0ac061ef936a66b626fe071909d0c1fe6cf6cda6"
  }
}
```
