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

## Review of 2026-12-23 on #1487

The review on `ddd3436ea` asked for four changes.

1. A failed transfer must leave both wallets unchanged. `transfer_keeping` now locks the lock stripes of both wallets in a fixed order. Under these locks, it reads the recipient before it debits the payer. A malformed recipient, or a combined total that overflows, stops the transfer before a wallet changes. A transfer to the same wallet reads the wallet one time.
2. A wallet read must not change a missing leaf into zero. `read_cells` reads with `get_data_checked`. So the balance read, the spend, and the combined credit fail with a store error when the trie refers to a missing leaf of the wallet.
3. A permissive read must not hide a missing leaf from a later checked read. `HotStore::get_data_checked` now does a checked history read one time for each channel, also when the channel is in the cache. The store keeps the set of channels whose history read passed, and `clear` empties it.
4. The evidence binding uses the SHA-256 of this work log after this section. The claim stays pending until the maintainer accepts it.

### Mutation checks

| Mutation | Result |
| --- | --- |
| `transfer_keeping` does not read the recipient before the debit | Detected by `a_transfer_to_a_corrupt_wallet_leaves_both_wallets_unchanged` |
| `read_cells` reads with `get_data` | Detected by `a_lost_wallet_leaf_stops_a_combined_credit_before_the_wallet_is_rewritten` |
| `get_data_checked` returns a cached value without a checked history read | Detected by `the_hot_store_reports_a_missing_cold_leaf_on_a_checked_read` |

### Commands and results

| Command | Result |
| --- | --- |
| `cargo clippy -p rspace_plus_plus -p rholang -p casper --all-targets -- -D warnings` | Clean |
| `rspace_plus_plus` library tests `hot_store` and `rspace_history_reader_impl` | 13 passed |
| `rholang` library tests `accounting::rev_stack` | 54 passed |
| `rholang/tests/rev_genesis_spec.rs` | 18 passed |
| `casper` `mod` tests `genesis::v6_genesis_wallets_spec` and `v6::gated_executor_spec` | 29 passed, 1 ignored |

## Review of 2026-12-24 on #1487

The review on `ded9679ae` asked for three changes.

1. A storage failure of a wallet must stop the execution. Before, the native handlers of `rho:rev:wallet` and `rho:rev:bond` changed a store error into the contract reply `(false, message)`. A validator with a missing leaf could then take another contract branch than a validator with complete state. Now a handler returns a store error separately from a refusal, and the system process fails with `ReduceError` ("the REV state is unavailable"). The contract gets no reply. Refusals, such as insufficient funds, keep their reply.
2. A checked read must use the recovered history when a permissive read cached an empty wallet. The hot store keeps the data of each history fill of `get_data` in a separate map. At the first checked read of a channel, an entry that is still the same fill (the same datum references) gets the checked history value. An entry with local writes or deletions stays. The checked read also replaces the history cache entry of the channel.
3. The claim states the separate-credit rule as a multiset sum, without an order of the cells.

### Mutation checks

| Mutation | Result |
| --- | --- |
| A store failure becomes a contract reply | Detected by `a_balance_call_on_a_wallet_with_a_missing_leaf_stops_without_a_reply` |
| A checked read keeps the cached history fill | Detected by `a_wallet_leaf_that_returns_after_a_permissive_read_is_read_from_history` |

### Commands and results

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | Clean |
| `cargo clippy -p rspace_plus_plus -p rholang -p casper --all-targets -- -D warnings` | Clean |
| `rspace_plus_plus` library tests `hot_store` and `rspace_history_reader_impl` | 14 passed |
| `rholang` library tests `accounting::rev_stack` and `system_processes` | 56 passed |
| `rholang/tests/rev_genesis_spec.rs` | 19 passed |
| `casper` `mod` tests `v6::gated_executor_spec`, `v6::exit_spec` and `genesis::v6_genesis_wallets_spec` | 41 passed, 8 ignored |

The evidence binding uses the SHA-256 of this work log after this section, and of the changed claim document. The claim stays pending until the maintainer accepts it.
