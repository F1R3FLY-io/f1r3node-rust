---
task: combined-credits
branch: issue-1419
base_commit: e61977b43
claim: CLAIM-REV-CREDIT-COMBINED-001
handoff_status: pending-maintainer-acceptance
next_steps:
  - The maintainer reviews the credit rules and the two records, and accepts or rejects each record in the pull request for issue 1419.
  - A testbed disk-growth run on an image of this branch confirms the growth of the cold store.
---

# One cell for the credits of a wallet

## Problem

Issue #1419: on protocol 7, the cold store grew from 66 KB to 849 KB for each deploy during the testbed disk-growth series. The same series on `dev` stayed at 12 KB to 13 KB.

Settlement paid the proposer and the compute wallet with a new cell for each paid block, and nothing combined these cells. Each block wrote the whole leaf of each wallet again. The [decision record](../rev-stacks/decisions/issue-1419.md) gives the cause and the choices.

## Change

- `RevStacks::deposit` in `rholang/src/rust/interpreter/accounting/rev_stack/ops.rs` adds the credit to the cell of the wallet when the shard has the combined credit rules.
- `rev_stack/rules.rs` reads and installs the credit rules. `rho:rev:genesis` has the new command `credits`.
- `rev_credits_generator` in `standard_deploys.rs` writes the genesis deploy. Genesis runs it after the amount rules and before the wallets.

## Mutation checks

| Mutant | Result |
| --- | --- |
| A deposit combines cells also without the rules. | Detected by `a_block_recorded_before_the_wide_amounts_keeps_its_results_and_its_root` and `a_wallet_holds_one_cell_for_all_its_credits_only_under_the_combined_rules`. |
| A deposit never combines cells. | Detected by `the_fee_wallets_keep_one_cell_over_many_blocks` and `a_wallet_holds_one_cell_for_all_its_credits_only_under_the_combined_rules`. |
| Genesis does not install the credit rules. | Detected by `the_fee_wallets_keep_one_cell_over_many_blocks` and `only_pos_v6_binds_the_bond_admin_name_and_only_the_rev_genesis_deploys_bind_the_mint`. |

## Commands and results

The source is commit `e61977b43` plus the change. The builds used the debug profile.

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | Clean |
| `cargo clippy --workspace --all-targets -- -D warnings` | Clean |
| All tests of `casper/tests/mod.rs`, in parallel parts | 1491 passed, 1 failed, 25 ignored |
| `cargo test -p casper --lib` | 1054 passed, 1 ignored |
| All test binaries of `rholang` and `node`, in parallel parts | 3240 passed, 17 failed, 71 ignored |

The table counts the last run of each test. In the first parallel run of `casper/tests/mod.rs`, 5 other tests failed under load and passed in the second run. That run also stopped at its time limit before 225 tests ended, and the second run includes them.

The failures:

- `multi_node::v6_order_then_execute::validators_agree_on_racing_blocks_without_merging_or_replaying_on_the_consensus_path` fails with "the executors did not fix canonical records". It fails with the same message on `fbf833ecf`, before this change.
- 17 tests of `node/tests/soak_observer.rs` refuse the debug test binary because it is larger than their 512 MB limit. With a stripped binary, all 23 tests pass.

## Evidence limits

- The tests measure the number of cells, not the size of the cold store of a running shard.

## Review of 2026-12-21

The review on `e52267fb0` asked for two changes.

1. A missing cold-store leaf must not select separate credits. A new checked read (`HistoryReaderBase::get_data_checked`, `HotStore::get_data_checked`, `CellStore::get_data_checked`) fails when the trie refers to a missing leaf, in each configuration. `read_single` and the rules installer use it. `transfer_keeping` reads the credit rules before it debits the payer.
2. The credit rules deploy shared the name seed of the amount rules deploy and the first wallet batch. The native genesis deploys now get consecutive timestamps.

### Mutation checks

| Mutation | Result |
| --- | --- |
| `read_single` reads with `get_data` | Detected by both new tests in `rev_stack/tests.rs` |
| `transfer_keeping` reads the rules after the debit | Detected by `a_lost_credit_rules_leaf_stops_a_credit_before_a_wallet_changes` |
| The credit rules deploy uses the timestamp of the amount rules deploy | Detected by `every_genesis_deploy_has_its_own_name_seed` (18 seeds for 19 deploys) |

### Commands and results

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | Clean |
| `cargo clippy -p rspace_plus_plus -p rholang -p casper --all-targets -- -D warnings` | Clean |
| All tests of `casper/tests/mod.rs`, in parallel parts | 1492 passed, 1 failed, 25 ignored |
| All other test binaries of `rspace_plus_plus`, `rholang`, `casper`, and `node` | All passed, except 17 tests of `node/tests/soak_observer.rs` |

The failures are the same as in the first change: `validators_agree_on_racing_blocks_without_merging_or_replaying_on_the_consensus_path`, and `soak_observer.rs`, which refuses a debug test binary larger than 512 MB. The first parallel run stopped at its time limit before 238 tests of `casper/tests/mod.rs` ended. Two genesis contract tests failed under load. The second run includes these tests, and all passed.
