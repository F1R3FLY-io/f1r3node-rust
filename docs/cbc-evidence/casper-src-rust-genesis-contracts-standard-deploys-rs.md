# CbC Evidence: casper/src/rust/genesis/contracts/standard_deploys.rs


## Claim CLAIM-REV-AMOUNT-256-001

```json
{
  "artifact": {
    "path": "casper/src/rust/genesis/contracts/standard_deploys.rs",
    "commit": "e61977b43",
    "id": "casper-src-rust-genesis-contracts-standard-deploys-rs"
  },
  "claim": "CLAIM-REV-AMOUNT-256-001 (docs/claims/rev-amount-uint256.md), genesis part: rev_stacks_generator and rev_bonds_generator write each amount from 0 to 2^256 - 1 with amount_literal, which compiles to the canonical amount Par (Int up to i64::MAX, BigInt above), so the genesis contract reads the same amount. A bond stake outside RevAmount is written as a BigInt literal that the genesis contract refuses. pos_v6_generator writes each initial PoS bond as a BigInt literal, and PoSV6.rhox holds every bond as a BigInt, so a genesis stake above i64::MAX reaches PoS exactly and the block close can add, compare, and subtract the bonds. rev_amounts_generator writes the deploy that installs the 256-bit amount rules, and genesis puts it before each other native genesis deploy. A shard whose genesis does not contain this deploy keeps the signed 64-bit argument rules and supply limit.",
  "adapter": "embedded",
  "status": "pending",
  "evidence": {
    "kind": "property-and-regression-tests",
    "ref": "docs/work-logs/task-rev-amount-review-2026-12-21.md",
    "counterexample": null,
    "detail": "Binding tier only. The earlier evidence for the literals is in docs/work-logs/task-rev-amount-cbc-evidence-2026-12-15.md, and for the PoS bonds in docs/work-logs/task-rev-amount-pos-bigint-2026-12-17.md. For the amount rules: v6_genesis_wallets_spec checks that the first native genesis deploy installs the rules, and a_block_recorded_before_the_wide_amounts_keeps_its_results_and_its_root replays a block recorded on fbf833ecf to the same root. Mutants (genesis installs no rules, BigInt accepted without the rules) fail 7 tests and 1 test. No TLA+ model, Rocq theorem, or Kani harness covers the claim. Sampled tests do not cover the whole amount domain. Issue 1419 adds rev_credits_generator to the source after the amount rules deploy. The amount generators do not change."
  },
  "waiver": null,
  "verified_at": null,
  "claim_id": "CLAIM-REV-AMOUNT-256-001",
  "schema": "cbc-claim/v1",
  "verification_id": "b850ad1d-ef62-4c33-b1e5-9bdd0a8de619",
  "inputs": {
    "artifact": "casper/src/rust/genesis/contracts/standard_deploys.rs",
    "source_sha256": "748f2071e10b934323010f37ab50ed6091ce770c771e6466ab100de73b387651",
    "claim": {
      "path": "docs/claims/rev-amount-uint256.md",
      "sha256": "40588e70cbaed2e777b444d2938d579bc99ef4a9df8ed384d19c5698fc9a08c5"
    }
  },
  "evidence_files": {
    "docs/work-logs/task-rev-amount-review-2026-12-21.md": "09998efa0bb77b0d86e8b5a65180994ebc5ed10f69f23a675f1f0667a140fb26"
  }
}
```


## Claim CLAIM-REV-CREDIT-COMBINED-001

```json
{
  "artifact": {
    "path": "casper/src/rust/genesis/contracts/standard_deploys.rs",
    "commit": "e61977b43",
    "id": "casper-src-rust-genesis-contracts-standard-deploys-rs"
  },
  "claim": "CLAIM-REV-CREDIT-COMBINED-001 (docs/claims/rev-credit-combined-cell.md): genesis installs the combined credit rules before the first mint. With these rules, each credit leaves the wallet with one cell that holds the exact sum. Without them, a credit adds a separate cell, and the recorded blocks replay to their recorded roots.",
  "adapter": "embedded",
  "status": "pending",
  "evidence": {
    "kind": "regression-tests",
    "ref": "docs/work-logs/task-1419-combined-credits-2026-12-21.md",
    "counterexample": null,
    "detail": "Binding tier only. Two tests in rev_genesis_spec.rs, one test in gated_executor_spec.rs, one test in v6_genesis_wallets_spec.rs, and the replay of the recorded fixture in exit_spec.rs pass. Three mutants (combine without the rules, never combine, no genesis deploy) fail two tests each. No TLA+ model or Rocq theorem covers the claim."
  },
  "waiver": null,
  "verified_at": null,
  "claim_id": "CLAIM-REV-CREDIT-COMBINED-001",
  "schema": "cbc-claim/v1",
  "verification_id": "7e81dd5e-9f0c-4389-8eaf-08756abcc3fd",
  "inputs": {
    "artifact": "casper/src/rust/genesis/contracts/standard_deploys.rs",
    "source_sha256": "748f2071e10b934323010f37ab50ed6091ce770c771e6466ab100de73b387651",
    "claim": {
      "path": "docs/claims/rev-credit-combined-cell.md",
      "sha256": "9f6ae8f8624dff0f49c8c85f695d0ad0316092735705dde048ee990f1229d135"
    }
  },
  "evidence_files": {
    "docs/work-logs/task-1419-combined-credits-2026-12-21.md": "9636a80463acd7cc3c24a4aa3f18c7b76161ded48b99ef0177ac40dced40e19b"
  }
}
```
