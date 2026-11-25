// Added by the dev merge of 2026-11-18 (DR-138 item 22): the counterexamples
// of the uint256 widening. The user ruled on 2026-11-23 to widen the cost
// settlement to the token range of `dev`, [0, 2^256 - 1]. Each test takes a
// magnitude that `dev` accepts and that the settlement range [0, 2^63 - 1]
// refuses. `U256Settlement.v` states the same counterexamples (CE-1, CE-2 and
// CE-3).

use casper::rust::casper::CasperShardConf;
use casper::rust::util::construct_deploy::DEFAULT_PUB;
use casper::rust::util::rholang::costacc::genesis_resource_policy::{
    AdoptedResourcePolicy, GenesisResourcePolicy,
};
use casper::rust::util::rholang::costacc::supply_reader::{
    RuntimeManagerSupplyReader, SupplyReader,
};
use models::rhoapi::cost_signature::Value;
use models::rhoapi::CostSignature;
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

/// CE-1: the supply read of a SystemVault balance of 2^63, the first balance
/// above `i64::MAX`. Before the widening, the read refuses it with "SystemVault
/// balance exceeds the cost settlement range".
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_supply_read_accepts_a_vault_balance_of_2_pow_63() {
    let balance = power_of_two(63);
    let mut parameters = GenesisBuilder::build_genesis_parameters_with_defaults(None, None);
    parameters.2.vaults[0].initial_balance = token_amount(&balance);
    let genesis = offered_genesis(parameters).await;
    let read = with_runtime_manager_on(genesis, |runtime_manager, _, genesis_block| async move {
        let reader = RuntimeManagerSupplyReader {
            runtime_manager: &runtime_manager,
            pre_state_hash: genesis_block.body.state.post_state_hash.clone(),
        };
        let payer = CostSignature {
            value: Some(Value::Ground(DEFAULT_PUB.bytes.to_vec())),
        };
        reader
            .read_purse(&payer)
            .await
            .map(|inventory| inventory.balance.map(|balance| balance.to_string()))
    })
    .await
    .expect("the runtime manager starts on the genesis");
    assert_eq!(
        read.expect("the supply read accepts a balance of 2^63"),
        Some(balance.to_string())
    );
}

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
            runtime_manager
                .play_exploratory_deploy(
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
