// Added by the dev merge of 2026-11-18 (DR-138 item 22): the counterexamples
// of the uint256 widening. The user ruled on 2026-11-23 to widen the cost
// settlement to the token range of `dev`, [0, 2^256 - 1]. Each test takes a
// magnitude that `dev` accepts and that the settlement range [0, 2^63 - 1]
// refuses. `U256Settlement.v` states the same counterexamples (CE-1, CE-2 and
// CE-3).

use casper::rust::casper::CasperShardConf;
// Retired by the ca-canary merge of 2026-11-28 (D.1, review F5): the payer key of the retired
// supply read. Restore:
// git show 14b867d52:casper/tests/util/rholang/uint256_settlement_test.rs | sed -n '9,9p'
use casper::rust::util::rholang::costacc::genesis_resource_policy::{
    AdoptedResourcePolicy, GenesisResourcePolicy,
};
// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5):
// the supply reader, which the change deletes. Restore:
// git show 14b867d52:casper/tests/util/rholang/uint256_settlement_test.rs | sed -n '13,15p'
// Retired by the ca-canary merge of 2026-11-28 (D.1, review F5): the payer types of the retired
// supply read. Restore:
// git show 14b867d52:casper/tests/util/rholang/uint256_settlement_test.rs | sed -n '16,17p'
use models::rust::casper::protocol::casper_message::BlockMessage;
use num_bigint::BigInt;
use shared::rust::token_amount::TokenAmount;

use crate::util::genesis_builder::{GenesisBuilder, GenesisContext, GenesisParameters};
use crate::util::rholang::resources::with_runtime_manager_on;

fn power_of_two(exponent: u32) -> BigInt { BigInt::from(1) << exponent }

fn token_amount(value: &BigInt) -> TokenAmount {
    TokenAmount::new(value.clone()).expect("the value is a token amount")
}

async fn offered_genesis(parameters: GenesisParameters) -> GenesisContext {
    GenesisBuilder::offered_v6()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .expect("the offered genesis builds")
}

fn shard_conf(genesis_block: &BlockMessage, minimum: &BigInt) -> CasperShardConf {
    CasperShardConf {
        shard_name: genesis_block.shard_id.clone(),
        casper_version: genesis_block.header.version,
        min_phlo_price: token_amount(minimum),
        ..CasperShardConf::new()
    }
}

// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
// plan section 7): CE-1, `the_supply_read_accepts_a_vault_balance_of_2_pow_63`, which reads a
// SystemVault balance through the supply reader of offered admission (`supply_reader.rs`), which
// the change deletes. The protocol-6 wallets keep amounts of 2^63 and above as U256 (rev_stack
// close_tests.rs `close_channel_bytes_are_paid_after_a_deposit_then_spend`; phlo_execution funding
// tests.rs `native_amount_lowering_preserves_boundaries_and_rejects_invalid_arithmetic`). Restore:
// git show 14b867d52:casper/tests/util/rholang/uint256_settlement_test.rs | sed -n '47,75p'

/// CE-2: a dry run at the genesis minimum price 2^41. The test runtime manager
/// runs a dry run with the phlo limit 5,000,000
/// (`ExploratoryDeployConfig::for_tests`), so the charge ceiling of the dry
/// run is 5,000,000 * 2^41 + 1, above `i64::MAX`. `dev` accepts this limit and
/// price, because the price and the product are token amounts. Before the
/// widening, the dry run refuses the controls, because the machine maximum is
/// `i64::MAX`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_dry_run_admits_a_charge_ceiling_above_i64_max() {
    let minimum = power_of_two(41);
    let mut parameters = GenesisBuilder::build_genesis_parameters_with_defaults(None, None);
    parameters.2.proof_of_stake.min_phlo_price = token_amount(&minimum);
    let genesis = offered_genesis(parameters).await;
    let outcome =
        with_runtime_manager_on(genesis, |runtime_manager, _, genesis_block| async move {
            let adopted = AdoptedResourcePolicy::load(
                &runtime_manager,
                &genesis_block,
                &shard_conf(&genesis_block, &minimum),
            )
            .await
            .expect("the genesis policy adopts the minimum price 2^41");
            // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29):
            // the exploratory dry run, which the retired wrapper `play_exploratory_deploy` called
            // with the same arguments. The line was `.play_exploratory_deploy(`.
            runtime_manager
                .play_exploratory_dry_run(
                    "new return in { return!(1) }".to_string(),
                    &genesis_block.body.state.post_state_hash,
                    None,
                    &adopted,
                    Vec::new(),
                )
                .await
        })
        .await
        .expect("the runtime manager starts on the genesis");
    let (data, _) = outcome.expect("the dry run admits a charge ceiling above i64::MAX");
    assert_eq!(data.len(), 1, "the dry run returns one value: {data:?}");
}

/// CE-3: the genesis policy read of the minimum price 2^65. The peer-replay
/// test of `dev` configures this minimum
/// (`multi_parent_casper_deploy_spec.rs`, `dev` 0380cbbd4). Before the
/// widening, the read refuses it with "genesis phlo minimum must be an offered
/// phlo price".
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_genesis_policy_reads_a_minimum_price_of_2_pow_65() {
    let minimum = power_of_two(65);
    let mut parameters = GenesisBuilder::build_genesis_parameters_with_defaults(None, None);
    parameters.2.proof_of_stake.min_phlo_price = token_amount(&minimum);
    let genesis = offered_genesis(parameters).await;
    let loaded = with_runtime_manager_on(genesis, |runtime_manager, _, genesis_block| async move {
        GenesisResourcePolicy::load(&runtime_manager, &genesis_block)
            .await
            .map(|policy| policy.minimum_price().to_string())
    })
    .await
    .expect("the runtime manager starts on the genesis");
    assert_eq!(
        loaded.expect("the genesis policy reads the minimum price 2^65"),
        minimum.to_string()
    );
}
