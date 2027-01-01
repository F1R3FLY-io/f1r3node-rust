# CbC Evidence: casper/src/rust/genesis/contracts/standard_deploys.rs

## Genesis binding review for PR #1487

On 2026-12-29 UTC, `jeffrey-l-turner` recorded [binding acceptance](../Glossary.md#binding-acceptance)
for both genesis records in the [PR decision](https://github.com/F1R3FLY-io/f1r3node-rust/pull/1487#issuecomment-8172276288).
The reviewed revision is `89021ba8f2f689cd77bcdc27460cd53db3eff8a6`.
Each [discharge](../Glossary.md#discharge) covers only the Rust fixtures for
[`standard_deploys.rs`](../../casper/src/rust/genesis/contracts/standard_deploys.rs).

The general [credit property](../claims/rev-credit-combined-cell.md) and
[amount property](../claims/rev-amount-uint256.md) remain pending.
The decision excludes `reduce.rs` and grants no exception to the
[verification tiers](../cbc-verification-tiers.md#applicability-per-property).

| Test group | Passed | Ignored |
| --- | ---: | ---: |
| Genesis wallets, gated execution and replay | 41 | 8 |
| PoS bond administration | 16 | 0 |
| REV genesis | 19 | 0 |
| REV stacks and system processes | 56 | 0 |
| Hot store and history reader | 13 | 0 |

All 145 distinct tests that ran passed. Both RSpace filters select
`the_hot_store_reports_a_missing_cold_leaf_on_a_checked_read`.
The combined run counts it once.

```sh
bash scripts/ci/run-tests.sh cargo test --locked -p casper --test mod -- genesis::v6_genesis_wallets_spec v6::gated_executor_spec v6::exit_spec
bash scripts/ci/run-tests.sh cargo test --locked -p rholang --test rev_genesis_spec
bash scripts/ci/run-tests.sh cargo test --locked -p rholang --lib -- accounting::rev_stack system_processes
bash scripts/ci/run-tests.sh cargo test --locked -p rspace_plus_plus --lib -- hot_store rspace_history_reader_impl
bash scripts/ci/run-tests.sh cargo test --locked -p casper --test mod v6::pos_bond_admin_spec
```

## Claim CLAIM-REV-AMOUNT-256-001

```json
{
  "artifact": {
    "path": "casper/src/rust/genesis/contracts/standard_deploys.rs",
    "commit": "89021ba8f2f689cd77bcdc27460cd53db3eff8a6",
    "id": "casper-src-rust-genesis-contracts-standard-deploys-rs"
  },
  "claim": "CLAIM-REV-AMOUNT-256-001, genesis binding only. In the Rust fixtures, genesis installs the amount rules first, preserves the tested wallet and bond amounts and rejects excess supply. The legacy fixture retains its recorded result and root.",
  "adapter": "rust-regression",
  "status": "discharged",
  "evidence": {
    "kind": "property-and-regression-tests",
    "ref": "docs/work-logs/task-rev-amount-review-2026-12-21.md",
    "counterexample": null,
    "detail": "The boundary and property tests checked canonical amount literals and overflow. The genesis and PoS fixtures covered wallets and bonds above i64::MAX, excess supply, restart and legacy replay. This decision excludes reduce.rs and exhaustive coverage of the 256-bit domain.",
    "prior_verification_id": "b850ad1d-ef62-4c33-b1e5-9bdd0a8de619"
  },
  "waiver": null,
  "verified_at": "2026-12-29T02:53:51Z",
  "claim_id": "CLAIM-REV-AMOUNT-256-001",
  "schema": "cbc-claim/v1",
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
  },
  "binding_acceptance": {
    "accepted_by": "jeffrey-l-turner",
    "approved_at": "2026-12-29T02:53:51Z",
    "approval_ref": "https://github.com/F1R3FLY-io/f1r3node-rust/pull/1487#issuecomment-8172276288",
    "scope": "Genesis Rust fixtures at the recorded source revision only."
  },
  "tiers": {
    "refutation": "not-reached",
    "construction": "pending",
    "binding": "accepted"
  },
  "verification_id": "77d39854-0991-4c44-a115-f63a97db7f58"
}
```


## Claim CLAIM-REV-CREDIT-COMBINED-001

```json
{
  "artifact": {
    "path": "casper/src/rust/genesis/contracts/standard_deploys.rs",
    "commit": "89021ba8f2f689cd77bcdc27460cd53db3eff8a6",
    "id": "casper-src-rust-genesis-contracts-standard-deploys-rs"
  },
  "claim": "CLAIM-REV-CREDIT-COMBINED-001, genesis binding only. In the Rust fixtures, genesis installs the credit rules before minting. The tested credits yield one cell with the exact sum under combined rules and separate cells under legacy rules. The legacy replay retains its recorded root.",
  "adapter": "rust-regression",
  "status": "discharged",
  "evidence": {
    "kind": "regression-tests",
    "ref": "docs/work-logs/task-1419-combined-credits-2026-12-21.md",
    "counterexample": null,
    "detail": "The wallet fixture credited 5, 7 and 11 and read 23 in both modes. Fee wallets retained one cell across the tested blocks. The tests also covered missing and recovered history and legacy replay. This decision excludes arbitrary wallet histories.",
    "prior_verification_id": "7e81dd5e-9f0c-4389-8eaf-08756abcc3fd"
  },
  "waiver": null,
  "verified_at": "2026-12-29T02:53:51Z",
  "claim_id": "CLAIM-REV-CREDIT-COMBINED-001",
  "schema": "cbc-claim/v1",
  "inputs": {
    "artifact": "casper/src/rust/genesis/contracts/standard_deploys.rs",
    "source_sha256": "748f2071e10b934323010f37ab50ed6091ce770c771e6466ab100de73b387651",
    "claim": {
      "path": "docs/claims/rev-credit-combined-cell.md",
      "sha256": "f4e30e31ceec206254f8b2843c219ea7eeb398dd879b5fa48d5c37acfaf3422e"
    }
  },
  "evidence_files": {
    "docs/work-logs/task-1419-combined-credits-2026-12-21.md": "f20262f1db4e2027efeb462e732048a278c5d2be3df7bd4f637b2909ad9edbf1"
  },
  "binding_acceptance": {
    "accepted_by": "jeffrey-l-turner",
    "approved_at": "2026-12-29T02:53:51Z",
    "approval_ref": "https://github.com/F1R3FLY-io/f1r3node-rust/pull/1487#issuecomment-8172276288",
    "scope": "Genesis Rust fixtures at the recorded source revision only."
  },
  "tiers": {
    "refutation": "not-reached",
    "construction": "pending",
    "binding": "accepted"
  },
  "verification_id": "aabdfeeb-6673-47ce-91d5-693345cc041f"
}
```
