use std::time::Duration;

pub mod test_util;

pub mod active_validators_cap_spec;
pub mod auth_key_spec;
pub mod block_data_contract_spec;
pub mod deep_recursion_spec;
pub mod either_spec;
pub mod failing_result_collector_spec;
pub mod fileio_consensus_replay_spec;
pub mod fileio_dir_spec;
pub mod fileio_error_matrix_spec;
pub mod fileio_examples_spec;
pub mod fileio_file_spec;
pub mod fileio_fs_spec;
pub mod fileio_stream_argvalidation_spec;
pub mod fileio_stream_genesis_spec;
pub mod fs_generator_spec;
pub mod fs_genesis_spec;
pub mod list_ops_spec;
pub mod make_mint_spec;
// Retired by the ca-canary merge of 2026-11-30 (the user's ruling of 2026-11-30, removals item 2):
// the RhoSpec suite MultiSigSystemVaultTest.rho and its driver are deleted. The suite drives the
// legacy multi-sig vault through the base SystemVault, which exists only on a genesis older than
// protocol 6, and the merged node refuses such a genesis (genesis.rs,
// protocol_6_genesis_required; casper.rs; DR-134). Restore the two files and uncomment the module
// line:
// git show 14b867d52:casper/tests/genesis/contracts/multi_sig_system_vault_spec.rs
// git show 14b867d52:casper/src/test/resources/MultiSigSystemVaultTest.rho
// pub mod multi_sig_system_vault_spec;
pub mod non_negative_number_spec;
// Retired by the ca-canary merge of 2026-11-25 (DR-139 items 5 and 13; PoSV6 port): the RhoSpec
// suite PoSDelegationScalabilityTest.rho and its driver are deleted. Every PoSV6 action that moves
// REV starts at a native of rho:rev:bond, and a native acts only for the owner of the
// cost-authority region around the call. RhoSpec deploys have no cost authority. The 9 assertions
// of the suite are carried by these tests in casper/tests/v6/pos_delegation_spec.rs:
// the_delegator_cap_derives_from_the_active_validator_count,
// a_cap_sized_delegator_set_is_admitted_and_one_more_is_refused, a_capped_delegator_can_top_up,
// an_undelegated_account_leaves_the_delegation_map_and_the_validator_index and
// a_freed_slot_can_be_reused. Restore the two files and uncomment the module line:
// git show 3c5d4fe4c:casper/tests/genesis/contracts/pos_delegation_scalability_spec.rs
// git show 3c5d4fe4c:casper/src/test/resources/PoSDelegationScalabilityTest.rho
// pub mod pos_delegation_scalability_spec;
// Retired by the ca-canary merge of 2026-11-25 (DR-139 items 5 and 13; PoSV6 port): the RhoSpec
// suite PoSDelegationReviewTest.rho and its driver are deleted, for the reason above. The 10
// assertions of the suite are carried by these tests in casper/tests/v6/pos_delegation_spec.rs:
// the_bond_getters_expose_the_genesis_parameters, an_int_delegation_is_refused,
// an_int_undelegation_is_refused, a_delegation_below_the_minimum_is_refused,
// bond_cannot_change_a_bonded_validator_after_delegation,
// a_second_pending_undelegation_for_the_pair_is_refused and
// delegated_totals_and_effective_bonds_reflect_the_active_remainder. Restore the two files and
// uncomment the module line:
// git show 3c5d4fe4c:casper/tests/genesis/contracts/pos_delegation_review_spec.rs
// git show 3c5d4fe4c:casper/src/test/resources/PoSDelegationReviewTest.rho
// pub mod pos_delegation_review_spec;
// Retired by the ca-canary merge of 2026-11-25 (DR-139 items 5 and 13; PoSV6 port): the RhoSpec
// suite PoSTest.rho and its driver are deleted, for the reason above. PoSTest.rho also needs
// getInitialPosVault, dev's bond(deployerId, ...), chargeDeploy and refundDeploy, which P2-11
// removed on protocol 6. Protocol 6 removed three of its features by recorded decision: "payment
// works" and "payment refund works" (P2-11 removed chargeDeploy and refundDeploy; the v6
// settlement pays for deployments), and "payment is not distributed to inactive validators"
// (rewards stay 0). Each test of the suite and the v6 executor test that carries its feature, in
// casper/tests/v6 (pos_delegation_spec.rs, pos_bond_admin_spec.rs and close_charge_spec.rs):
// - "PoS is created with empty rewards": pos_delegation_spec
//   get_rewards_answers_zero_for_each_bonded_key (rewards stay 0, standing decision).
// - "closeBlock finishes successfully": close_charge_spec
//   the_close_cost_is_recorded_and_nobody_is_charged_for_it; pos_bond_admin_spec
//   an_epoch_starts_at_the_first_close_at_or_past_its_boundary.
// - "bonding success": pos_bond_admin_spec a_bond_receipt_is_spent_by_its_first_registration.
// - "delegation success": pos_delegation_spec
//   a_delegation_is_admitted_at_the_close_and_counts_as_weight.
// - "undelegation success": pos_delegation_spec
//   an_undelegation_moves_stake_to_pending_and_out_of_the_weight,
//   a_completed_undelegation_is_paid_at_the_close_to_the_delegator_wallet.
// - "delegator rewards can be claimed": pos_delegation_spec
//   claiming_delegator_rewards_is_refused_while_rewards_are_zero, delegator_rewards_report_zero.
// - "delegator rewards above Int range can be claimed": the same two tests; BigInt stakes:
//   pos_bond_admin_spec a_stake_above_i64_max_bonds_releases_and_slashes.
// - "withdraw succeeds": pos_bond_admin_spec
//   a_withdrawn_bond_is_released_to_its_validator_after_quarantine.
// - "validator is paid after withdraw": the same test; pos_bond_admin_spec
//   an_epoch_close_releases_every_withdrawer_whose_quarantine_has_ended.
// - "withdraw converts active delegations to pending undelegations": pos_delegation_spec
//   a_validator_withdraw_converts_its_delegations_to_pending_undelegations.
// - "bonding fails if deposit fails": pos_delegation_spec
//   a_bond_outside_the_genesis_limits_or_without_a_deposit_is_refused.
// - "multiple bondings work": pos_bond_admin_spec
//   an_epoch_close_releases_every_withdrawer_whose_quarantine_has_ended (three validators bond,
//   each checked).
// - "payment works": none. P2-11 removed chargeDeploy; the v6 settlement pays for deployments.
// - "payment refund works": none. P2-11 removed refundDeploy.
// - "bonding fails if already bonded": pos_delegation_spec
//   bond_cannot_change_a_bonded_validator_after_delegation.
// - "bonding fails if bond is too small": pos_delegation_spec
//   a_bond_outside_the_genesis_limits_or_without_a_deposit_is_refused.
// - "bonding fails if bond is not positive": the same test.
// - "bonding fails if bond is not a BigInt": pos_bond_admin_spec
//   an_int_stake_is_refused_with_devs_message.
// - "bonding fails if bond is too large": pos_delegation_spec
//   a_bond_outside_the_genesis_limits_or_without_a_deposit_is_refused.
// - "payment is not distributed to inactive validators": none. Rewards stay 0, and P2-11 removed
//   the PoS payment.
// - "commited random matches its image": pos_delegation_spec
//   the_random_commit_and_reveal_follow_devs_rules.
// - "Slashing transfers funds appropriately": pos_bond_admin_spec
//   a_slash_moves_the_offenders_bond_to_the_compute_wallet; pos_delegation_spec
//   a_slash_takes_active_and_pending_delegated_stake_to_the_compute_wallet.
// - "pending undelegation is slashed before completion": pos_delegation_spec
//   a_pending_undelegation_is_slashed_before_completion.
// - "slash handles active and pending delegated exposure": pos_delegation_spec
//   a_slash_takes_active_and_pending_delegated_stake_to_the_compute_wallet.
// - "slash only affects target validator across multiple delegators": pos_delegation_spec
//   a_slash_affects_only_its_validator_across_delegators.
// - "slash one validator preserves delegation to another": pos_delegation_spec
//   a_slash_keeps_a_delegation_to_another_validator.
// - "slash removes only target validator delegator rewards": rewards stay 0;
//   pos_delegation_spec delegator_rewards_report_zero,
//   a_slash_affects_only_its_validator_across_delegators.
// - "delegate enforces maximum effective bond cap": pos_delegation_spec
//   a_delegation_above_the_maximum_effective_bond_is_refused_at_the_close.
// - "closeBlock excludes pending undelegations from effective bonds": pos_delegation_spec
//   pending_undelegations_do_not_count_as_weight.
// - "same-epoch slash is not rewarded by closeBlock": rewards stay 0; pos_bond_admin_spec
//   a_slash_moves_the_offenders_bond_to_the_compute_wallet.
// Restore the two files and uncomment the module line:
// git show 3c5d4fe4c:casper/tests/genesis/contracts/pos_spec.rs
// git show 3c5d4fe4c:casper/src/test/resources/PoSTest.rho
// pub mod pos_spec;
pub mod registry_ops_spec;
pub mod registry_spec;
pub mod versioned_registry_spec;
pub mod rho_spec_contract_spec;
pub mod stack_spec;
pub mod standard_deploys_spec;
// Retired by the ca-canary merge of 2026-11-30 (the user's ruling of 2026-11-30, removals item 2):
// the RhoSpec suite SystemVaultTest.rho and its driver are deleted. The suite tests the base
// SystemVault, which exists only on a genesis older than protocol 6, and the merged node refuses
// such a genesis (genesis.rs, protocol_6_genesis_required; casper.rs; DR-134). On protocol 6 the
// vault is the SystemVaultV6 facade, tested in casper/tests/util/rholang/system_vault_v6_test.rs.
// Restore the two files and uncomment the module line:
// git show 14b867d52:casper/tests/genesis/contracts/system_vault_spec.rs
// git show 3c5d4fe4c:casper/src/test/resources/SystemVaultTest.rho
// pub mod system_vault_spec;
pub mod timeout_result_collector_spec;
pub mod token_metadata_spec;
pub mod tree_hash_map_spec;
pub mod vault_address_spec;
pub mod vault_issuance_test;

// See casper/src/test/scala/coop/rchain/casper/genesis/contracts/package.scala
pub const GENESIS_TEST_TIMEOUT: Duration = Duration::from_secs(60);
