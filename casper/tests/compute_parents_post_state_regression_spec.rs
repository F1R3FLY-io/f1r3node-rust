use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use block_storage::rust::dag::block_dag_key_value_storage::{
    BlockDagKeyValueStorage, KeyValueDagRepresentation,
};
// Added by DR-134 (DR-66 item 1): the offered checkpoint takes pending
// envelopes.
use block_storage::rust::deploy::key_value_deploy_storage::PendingDeployCandidate;
use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use casper::rust::casper::{CasperShardConf, CasperSnapshot, OnChainCasperState};
use casper::rust::errors::CasperError;
use casper::rust::genesis::contracts::proof_of_stake::ProofOfStake;
use casper::rust::genesis::contracts::validator::Validator as GenesisValidator;
use casper::rust::genesis::genesis::Genesis;
// Added by DR-134 (DR-66 item 1): the side block runs under the adopted
// genesis resource policy.
use casper::rust::util::rholang::costacc::genesis_resource_policy::AdoptedResourcePolicy;
// Changed by DR-134 (DR-66 item 1): the side block runs the offered checkpoint.
// use casper::rust::util::rholang::interpreter_util::{
//     compute_deploys_checkpoint, compute_parents_post_state,
// };
use casper::rust::util::rholang::interpreter_util::{
    compute_deploys_checkpoint, compute_deploys_checkpoint_envelopes, compute_parents_post_state,
};
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use casper::rust::util::rholang::system_deploy_enum::SystemDeployEnum;
use casper::rust::util::{construct_deploy, proto_util};
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use dashmap::DashSet;
use models::rust::block::state_hash::StateHash;
use models::rust::block_hash::BlockHash;
use models::rust::block_implicits;
// Changed by DR-134 (DR-66 item 1): the side block carries an offered deploy,
// so no block of this file names a body-only processed deploy.
// use models::rust::casper::protocol::casper_message::{BlockMessage, Bond, ProcessedDeploy};
use models::rust::casper::protocol::casper_message::{BlockMessage, Bond};
use models::rust::validator::Validator;
use prost::bytes::Bytes;
use rholang::rust::interpreter::external_services::ExternalServices;
use rholang::rust::interpreter::system_processes::BlockData;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use shared::rust::token_amount::TokenAmount;

// Added by DR-134 (DR-66 item 1): this file is also its own test target, which
// has no `crate::helper`, so it includes the offered-deploy seam by its path.
// The side-block test uses only part of the seam. In the `mod` target the seam
// is also `crate::helper::offered_deploy`, so the file loads twice there.
#[allow(dead_code, unused_imports, clippy::duplicate_mod)]
#[path = "helper/offered_deploy.rs"]
mod offered_deploy;

/// Added by DR-134 (DR-66 item 1): the balance of a funded offered test vault,
/// as `OFFERED_TEST_VAULT_BALANCE` of `util/genesis_builder.rs` sets it (step
/// F0 of gap G1). It covers the hold of an offer at its signed limit.
const OFFERED_VAULT_BALANCE: u64 = 1_000_000_000_000;

/// Added by DR-134 (DR-66 item 1): the protocol version and the minimum phlo
/// price that the offered genesis policy of the seam requires, as
/// `GenesisBuilder::offered_v6` sets them.
const OFFERED_PROTOCOL_VERSION: i64 = 6;
// Changed by the dev merge of 2026-11-18 (DR-138, P-PRICE): the minimum price is
// dev's `TokenAmount`, which a const cannot hold.
// const OFFERED_MIN_PHLO_PRICE: i64 = 1;
fn offered_min_phlo_price() -> TokenAmount { TokenAmount::from(1) }

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn mk_snapshot(
    dag: KeyValueDagRepresentation,
    validator: Validator,
    shard_name: String,
    last_finalized_block: BlockHash,
) -> CasperSnapshot {
    let mut snapshot = CasperSnapshot::new(dag, BlockHash::new());
    snapshot.last_finalized_block = last_finalized_block;

    let mut max_seq_nums: HashMap<Validator, u64> = HashMap::new();
    max_seq_nums.insert(validator.clone(), 0);
    snapshot.max_seq_nums = max_seq_nums;

    let mut shard_conf = CasperShardConf::new();
    shard_conf.shard_name = shard_name;
    shard_conf.max_parent_depth = 0;
    shard_conf.deploy_lifespan = 50;
    shard_conf.disable_validator_progress_check = false;

    let mut bonds_map = HashMap::new();
    bonds_map.insert(validator.clone(), 100.into());
    snapshot.on_chain_state = OnChainCasperState {
        shard_conf,
        bonds_map,
        active_validators: vec![validator],
    };
    snapshot.deploys_in_scope = std::sync::Arc::new(DashSet::new());
    snapshot
}

fn build_empty_block(
    block_number: i64,
    seq_num: i32,
    creator: Validator,
    parent_hashes: Vec<BlockHash>,
    pre_state_hash: StateHash,
    bonds: Vec<Bond>,
    shard_id: String,
) -> BlockMessage {
    block_implicits::get_random_block(
        Some(block_number),
        Some(seq_num),
        Some(pre_state_hash),
        Some(StateHash::default()),
        Some(creator),
        Some(1),
        Some(now_millis()),
        Some(parent_hashes),
        Some(Vec::new()),
        Some(Vec::new()),
        Some(Vec::new()),
        Some(bonds),
        Some(shard_id),
        None,
    )
}

async fn step_block(
    block_store: &mut KeyValueBlockStore,
    dag_storage: &BlockDagKeyValueStorage,
    runtime_manager: &mut RuntimeManager,
    block: &BlockMessage,
    validator: Validator,
    shard_name: String,
    last_finalized_block: BlockHash,
) -> Result<BlockMessage, CasperError> {
    let snapshot = mk_snapshot(
        dag_storage
            .get_representation()
            .expect("dag representation"),
        validator,
        shard_name,
        last_finalized_block,
    );

    let parents = proto_util::get_parents(block_store, block);
    let deploys = proto_util::deploys(block)
        .into_iter()
        .map(|d| d.as_legacy().expect("legacy fixture").deploy.clone())
        .collect::<Vec<_>>();

    let checkpoint = Box::pin(compute_deploys_checkpoint(
        block_store,
        parents,
        deploys,
        Vec::<SystemDeployEnum>::new(),
        &snapshot,
        runtime_manager,
        BlockData::from_block(block),
        HashMap::new(),
        None,
        None,
        None,
    ))
    .await?;

    let mut updated = block.clone();
    updated.body.state.post_state_hash = checkpoint.post_state_hash;
    updated.body.deploys = checkpoint.deploys.into_iter().map(Into::into).collect();
    updated.body.system_deploys = checkpoint.system_deploys;
    updated.body.state.bonds = checkpoint.bonds;

    block_store
        .put_block_message(&updated)
        .map_err(|e| CasperError::RuntimeError(e.to_string()))?;
    dag_storage
        .insert(
            &updated,
            block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal,
        )
        .map_err(|e| CasperError::RuntimeError(e.to_string()))?;

    Ok(updated)
}

/// Added by DR-134 (DR-66 item 1): `step_block` for a block whose user deploys
/// are offered envelopes. The offered checkpoint runs them under the adopted
/// genesis resource policy, so the snapshot carries the protocol version and
/// the minimum price of that policy.
#[allow(clippy::too_many_arguments)]
async fn step_offered_block(
    block_store: &mut KeyValueBlockStore,
    dag_storage: &BlockDagKeyValueStorage,
    runtime_manager: &mut RuntimeManager,
    block: &BlockMessage,
    deploys: Vec<offered_deploy::OfferedDeploy>,
    adopted: &AdoptedResourcePolicy,
    validator: Validator,
    shard_name: String,
    last_finalized_block: BlockHash,
) -> Result<BlockMessage, CasperError> {
    let mut snapshot = mk_snapshot(
        dag_storage
            .get_representation()
            .expect("dag representation"),
        validator,
        shard_name,
        last_finalized_block,
    );
    snapshot.on_chain_state.shard_conf.casper_version = OFFERED_PROTOCOL_VERSION;
    // Changed by the dev merge of 2026-11-18 (DR-138, P-PRICE): dev's `TokenAmount`.
    // snapshot.on_chain_state.shard_conf.min_phlo_price = OFFERED_MIN_PHLO_PRICE;
    snapshot.on_chain_state.shard_conf.min_phlo_price = offered_min_phlo_price();

    let parents = proto_util::get_parents(block_store, block);
    let candidates = deploys
        .into_iter()
        .map(|deploy| PendingDeployCandidate::Envelope(deploy.envelope))
        .collect::<Vec<_>>();

    let checkpoint = Box::pin(compute_deploys_checkpoint_envelopes(
        block_store,
        parents,
        candidates,
        Vec::<SystemDeployEnum>::new(),
        &snapshot,
        runtime_manager,
        Some(adopted),
        BlockData::from_block(block),
        HashMap::new(),
        None,
        None,
        None,
    ))
    .await?;

    let mut updated = block.clone();
    updated.body.state.post_state_hash = checkpoint.post_state_hash;
    updated.body.deploys = checkpoint.deploys;
    updated.body.system_deploys = checkpoint.system_deploys;
    updated.body.state.bonds = checkpoint.bonds;

    block_store
        .put_block_message(&updated)
        .map_err(|e| CasperError::RuntimeError(e.to_string()))?;
    dag_storage
        .insert(
            &updated,
            block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal,
        )
        .map_err(|e| CasperError::RuntimeError(e.to_string()))?;

    Ok(updated)
}

#[test]
fn compute_parents_post_state_should_not_depend_on_local_finalized_set() {
    let stack_bytes = std::env::var("F1R3_COMPUTE_PARENTS_REGRESSION_STACK_BYTES")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(64 * 1024 * 1024);

    let handle = std::thread::Builder::new()
        .name("compute-parents-post-state-regression".to_string())
        .stack_size(stack_bytes)
        .spawn(|| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("Failed to build Tokio runtime");
            runtime.block_on(run_compute_parents_post_state_finalized_skew_regression());
        })
        .expect("Failed to spawn regression test thread");

    handle
        .join()
        .expect("Regression test thread panicked before completing");
}

async fn run_compute_parents_post_state_finalized_skew_regression() {
    let secp = Secp256k1;
    let (_validator_sk, validator_pk) = secp.new_key_pair();
    let validator: Bytes = validator_pk.bytes.clone();
    // Changed by DR-134 (DR-66 item 5): the offered genesis policy of the seam
    // names the test shard, and a genesis requires its policy to bind the shard.
    // let shard_name = "test-shard".to_string();
    let shard_name = offered_deploy::TEST_SHARD.to_string();

    let mut kvm = InMemoryStoreManager::new();
    let mut block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
        .await
        .expect("Failed to create block store");
    let dag_storage = BlockDagKeyValueStorage::new(&mut kvm)
        .await
        .expect("Failed to create DAG storage");

    let rspace_store = kvm
        .r_space_stores()
        .await
        .expect("Failed to get rspace stores");
    let mergeable_store = RuntimeManager::mergeable_store(&mut kvm)
        .await
        .expect("Failed to create mergeable store");
    let (mut runtime_manager, _) = RuntimeManager::create_with_history(
        rspace_store,
        mergeable_store,
        Genesis::default_mergeable_tags_arc(),
        ExternalServices::noop(),
    );

    let genesis = Genesis {
        shard_id: shard_name.clone(),
        timestamp: 0,
        block_number: 0,
        proof_of_stake: ProofOfStake {
            minimum_bond: 1.into(),
            maximum_bond: (i64::MAX as u64).into(),
            validators: vec![GenesisValidator {
                pk: validator_pk.clone(),
                stake: 100.into(),
            }],
            epoch_length: 1000,
            quarantine_length: 50000,
            number_of_active_validators: 1,
            fault_tolerance_threshold_ppm: 0,
            max_parent_depth: 15,
            deploy_lifespan: 50,
            // Changed by DR-134 (DR-66 item 5): test genesis uses protocol 6.
            // min_phlo_price: 0,
            // Changed by the dev merge of 2026-11-18 (DR-138, P-PRICE): dev's `TokenAmount`.
            // min_phlo_price: OFFERED_MIN_PHLO_PRICE,
            min_phlo_price: offered_min_phlo_price(),
            pos_multi_sig_public_keys: vec![
                "04db91a53a2b72fcdcb201031772da86edad1e4979eb6742928d27731b1771e0bc40c9e9c9fa6554bdec041a87cee423d6f2e09e9dfb408b78e85a4aa611aad20c".to_string(),
                "042a736b30fffcc7d5a58bb9416f7e46180818c82b15542d0a7819d1a437aa7f4b6940c50db73a67bfc5f5ec5b5fa555d24ef8339b03edaa09c096de4ded6eae14".to_string(),
                "047f0f0f5bbe1d6d1a8dac4d88a3957851940f39a57cd89d55fe25b536ab67e6d76fd3f365c83e5bfe11fe7117e549b1ae3dd39bfc867d1c725a4177692c4e7754".to_string(),
            ],
            pos_multi_sig_quorum: 2,
        },
        vaults: Vec::new(),
        supply: (i64::MAX as u64).into(),
        // Changed by DR-134 (DR-66 item 5): test genesis uses protocol 6.
        // version: 1,
        version: OFFERED_PROTOCOL_VERSION,
        native_token_name: "F1R3CAP".to_string(),
        native_token_symbol: "F1R3".to_string(),
        native_token_decimals: 8,
        fs_bundle: Vec::new(),
        consensus_fs_snapshot_cadence: None,
    };

    // Changed by DR-134 (DR-66 item 5): test genesis uses protocol 6 with the
    // offered-funded resource policy.
    // let genesis_block = Genesis::create_genesis_block(&runtime_manager, &genesis)
    //     .await
    //     .expect("Failed to create genesis block");
    let genesis_block = Genesis::create_genesis_block_with_policy(
        &runtime_manager,
        &genesis,
        Some(&offered_deploy::offered_v6_policy()),
    )
    .await
    .expect("Failed to create genesis block");
    block_store
        .put_block_message(&genesis_block)
        .expect("Failed to store genesis block");
    dag_storage
        .insert(
            &genesis_block,
            block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Approved,
        )
        .expect("Failed to insert genesis in DAG");

    let b1_raw = build_empty_block(
        1,
        1,
        validator.clone(),
        vec![genesis_block.block_hash.clone()],
        proto_util::post_state_hash(&genesis_block),
        genesis_block.body.state.bonds.clone(),
        shard_name.clone(),
    );
    let b1 = step_block(
        &mut block_store,
        &dag_storage,
        &mut runtime_manager,
        &b1_raw,
        validator.clone(),
        shard_name.clone(),
        genesis_block.block_hash.clone(),
    )
    .await
    .expect("Failed to step b1");

    let b2_raw = build_empty_block(
        2,
        2,
        validator.clone(),
        vec![b1.block_hash.clone()],
        proto_util::post_state_hash(&b1),
        b1.body.state.bonds.clone(),
        shard_name.clone(),
    );
    let b2 = step_block(
        &mut block_store,
        &dag_storage,
        &mut runtime_manager,
        &b2_raw,
        validator.clone(),
        shard_name.clone(),
        genesis_block.block_hash.clone(),
    )
    .await
    .expect("Failed to step b2");

    let b3_raw = build_empty_block(
        2,
        3,
        validator.clone(),
        vec![b1.block_hash.clone()],
        proto_util::post_state_hash(&b1),
        b1.body.state.bonds.clone(),
        shard_name.clone(),
    );
    let b3 = step_block(
        &mut block_store,
        &dag_storage,
        &mut runtime_manager,
        &b3_raw,
        validator.clone(),
        shard_name.clone(),
        genesis_block.block_hash.clone(),
    )
    .await
    .expect("Failed to step b3");

    let parents = vec![b2.clone(), b3.clone()];

    let mut snapshot_without_skew = mk_snapshot(
        dag_storage
            .get_representation()
            .expect("dag representation"),
        validator.clone(),
        shard_name.clone(),
        genesis_block.block_hash.clone(),
    );
    snapshot_without_skew.dag.last_finalized_block_hash = genesis_block.block_hash.clone();

    let latest_messages_without_skew: std::collections::BTreeMap<_, _> = snapshot_without_skew
        .justifications
        .iter()
        .map(|j| (j.validator.clone(), j.latest_block_hash.clone()))
        .collect();
    let merged_without_skew = compute_parents_post_state(
        &block_store,
        parents.clone(),
        &snapshot_without_skew,
        &runtime_manager,
        &latest_messages_without_skew,
        None,
        None,
        None,
        // Added by DR-134 (DR-66): no adopted policy, the behavior before this parameter.
        None,
    )
    .await
    .expect("Failed to compute parents post-state without finalized skew");

    runtime_manager.parents_post_state_cache.clear();
    runtime_manager.block_index_cache.clear();

    let mut snapshot_with_skew = mk_snapshot(
        dag_storage
            .get_representation()
            .expect("dag representation"),
        validator,
        shard_name,
        genesis_block.block_hash.clone(),
    );
    snapshot_with_skew.dag.last_finalized_block_hash = genesis_block.block_hash.clone();
    snapshot_with_skew.dag = snapshot_with_skew.dag.detached_fixture().unwrap().build();
    snapshot_with_skew
        .dag
        .fixture_mut()
        .finalized_blocks_set
        .insert(b1.block_hash.clone());

    let latest_messages_with_skew: std::collections::BTreeMap<_, _> = snapshot_with_skew
        .justifications
        .iter()
        .map(|j| (j.validator.clone(), j.latest_block_hash.clone()))
        .collect();
    let merged_with_skew = compute_parents_post_state(
        &block_store,
        parents,
        &snapshot_with_skew,
        &runtime_manager,
        &latest_messages_with_skew,
        None,
        None,
        None,
        // Added by DR-134 (DR-66): no adopted policy, the behavior before this parameter.
        None,
    )
    .await
    .expect("Failed to compute parents post-state with finalized skew");

    assert_eq!(
        merged_without_skew.state, merged_with_skew.state,
        "Parents post-state should be invariant to finalized-set skew for the same parent set."
    );
    assert_eq!(
        merged_without_skew.rejected_user, merged_with_skew.rejected_user,
        "Rejected deploy set should be invariant to finalized-set skew for the same parent set."
    );
}

#[test]
fn compute_parents_post_state_should_fast_path_when_parent_dag_covers_secondary_parent() {
    let stack_bytes = std::env::var("F1R3_COMPUTE_PARENTS_REGRESSION_STACK_BYTES")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(64 * 1024 * 1024);

    let handle = std::thread::Builder::new()
        .name("compute-parents-secondary-parent-merge".to_string())
        .stack_size(stack_bytes)
        .spawn(|| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("Failed to build Tokio runtime");
            runtime.block_on(run_compute_parents_dag_cover_fast_path_regression());
        })
        .expect("Failed to spawn regression test thread");

    handle
        .join()
        .expect("Regression test thread panicked before completing");
}

async fn run_compute_parents_dag_cover_fast_path_regression() {
    let secp = Secp256k1;
    let (_validator_sk, validator_pk) = secp.new_key_pair();
    let validator: Bytes = validator_pk.bytes.clone();
    // Changed by DR-134 (DR-66 item 1): the offered genesis policy of the seam
    // names the test shard.
    // let shard_name = "test-shard".to_string();
    let shard_name = offered_deploy::TEST_SHARD.to_string();

    let mut kvm = InMemoryStoreManager::new();
    let mut block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
        .await
        .expect("Failed to create block store");
    let dag_storage = BlockDagKeyValueStorage::new(&mut kvm)
        .await
        .expect("Failed to create DAG storage");

    let rspace_store = kvm
        .r_space_stores()
        .await
        .expect("Failed to get rspace stores");
    let mergeable_store = RuntimeManager::mergeable_store(&mut kvm)
        .await
        .expect("Failed to create mergeable store");
    let (mut runtime_manager, _) = RuntimeManager::create_with_history(
        rspace_store,
        mergeable_store,
        Genesis::default_mergeable_tags_arc(),
        ExternalServices::noop(),
    );

    let genesis = Genesis {
        shard_id: shard_name.clone(),
        timestamp: 0,
        block_number: 0,
        proof_of_stake: ProofOfStake {
            minimum_bond: 1.into(),
            maximum_bond: (i64::MAX as u64).into(),
            validators: vec![GenesisValidator {
                pk: validator_pk.clone(),
                stake: 100.into(),
            }],
            epoch_length: 1000,
            quarantine_length: 50000,
            number_of_active_validators: 1,
            fault_tolerance_threshold_ppm: 0,
            max_parent_depth: 15,
            deploy_lifespan: 50,
            // Changed by DR-134 (DR-66 item 1): the offered genesis minimum.
            // min_phlo_price: 0,
            // Changed by the dev merge of 2026-11-18 (DR-138, P-PRICE): dev's `TokenAmount`.
            // min_phlo_price: OFFERED_MIN_PHLO_PRICE,
            min_phlo_price: offered_min_phlo_price(),
            pos_multi_sig_public_keys: vec![
                "04db91a53a2b72fcdcb201031772da86edad1e4979eb6742928d27731b1771e0bc40c9e9c9fa6554bdec041a87cee423d6f2e09e9dfb408b78e85a4aa611aad20c".to_string(),
                "042a736b30fffcc7d5a58bb9416f7e46180818c82b15542d0a7819d1a437aa7f4b6940c50db73a67bfc5f5ec5b5fa555d24ef8339b03edaa09c096de4ded6eae14".to_string(),
                "047f0f0f5bbe1d6d1a8dac4d88a3957851940f39a57cd89d55fe25b536ab67e6d76fd3f365c83e5bfe11fe7117e549b1ae3dd39bfc867d1c725a4177692c4e7754".to_string(),
            ],
            pos_multi_sig_quorum: 2,
        },
        vaults: vec![casper::rust::genesis::contracts::vault::Vault {
            vault_address:
                rholang::rust::interpreter::util::vault_address::VaultAddress::from_public_key(
                    &construct_deploy::DEFAULT_PUB,
                )
                .expect("Failed to create default deployer vault address"),
            // Changed by DR-134 (DR-66 item 1): the vault funds the hold of
            // an offer at its signed limit.
            // initial_balance: 9_000_000,
            // Changed by the dev merge of 2026-11-18 (DR-138, P-PRICE): dev's `TokenAmount`.
            // initial_balance: u128::from(OFFERED_VAULT_BALANCE),
            initial_balance: OFFERED_VAULT_BALANCE.into(),
        }],
        supply: (i64::MAX as u64).into(),
        // Changed by DR-134 (DR-66 item 1): test genesis uses protocol 6.
        // version: 1,
        version: OFFERED_PROTOCOL_VERSION,
        native_token_name: "F1R3CAP".to_string(),
        native_token_symbol: "F1R3".to_string(),
        native_token_decimals: 8,
        fs_bundle: Vec::new(),
        consensus_fs_snapshot_cadence: None,
    };

    // Changed by DR-134 (DR-66 item 1): test genesis uses protocol 6 with the
    // offered-funded resource policy.
    // let genesis_block = Genesis::create_genesis_block(&runtime_manager, &genesis)
    //     .await
    //     .expect("Failed to create genesis block");
    let genesis_block = Genesis::create_genesis_block_with_policy(
        &runtime_manager,
        &genesis,
        Some(&offered_deploy::offered_v6_policy()),
    )
    .await
    .expect("Failed to create genesis block");
    block_store
        .put_block_message(&genesis_block)
        .expect("Failed to store genesis block");
    dag_storage
        .insert(
            &genesis_block,
            block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Approved,
        )
        .expect("Failed to insert genesis in DAG");

    // Added by DR-134 (DR-66 item 1): the policy that a node adopts from the
    // offered genesis when it starts.
    let mut adopted_conf = CasperShardConf::new();
    adopted_conf.shard_name = shard_name.clone();
    adopted_conf.casper_version = OFFERED_PROTOCOL_VERSION;
    // Changed by the dev merge of 2026-11-18 (DR-138, P-PRICE): dev's `TokenAmount`.
    // adopted_conf.min_phlo_price = OFFERED_MIN_PHLO_PRICE;
    adopted_conf.min_phlo_price = offered_min_phlo_price();
    let adopted = AdoptedResourcePolicy::load(&runtime_manager, &genesis_block, &adopted_conf)
        .await
        .expect("the offered genesis resource policy is adopted");

    let genesis_hash = genesis_block.block_hash.clone();
    let genesis_state = proto_util::post_state_hash(&genesis_block);
    let genesis_bonds = genesis_block.body.state.bonds.clone();

    let main_raw = build_empty_block(
        1,
        1,
        validator.clone(),
        vec![genesis_hash.clone()],
        genesis_state.clone(),
        genesis_bonds.clone(),
        shard_name.clone(),
    );
    let main = step_block(
        &mut block_store,
        &dag_storage,
        &mut runtime_manager,
        &main_raw,
        validator.clone(),
        shard_name.clone(),
        genesis_hash.clone(),
    )
    .await
    .expect("Failed to step main block");

    // Changed by DR-134 (DR-66 item 1): the side deploy is an offered envelope.
    // let side_deploy = construct_deploy::source_deploy_now_full(
    //     r#"@"secondary-parent-fast-path"!!(1)"#.to_string(),
    //     None,
    //     Some(1),
    //     Some(construct_deploy::DEFAULT_SEC.clone()),
    //     None,
    //     Some(shard_name.clone()),
    // )
    // .expect("Failed to build side deploy");
    let side_deploy = offered_deploy::source_deploy_now_full(
        r#"@"secondary-parent-fast-path"!!(1)"#.to_string(),
        None,
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the offered helper takes a U256
        // price, the token amount of dev's builder (it was an integer).
        // Some(1),
        Some(shared::rust::u256::U256::ONE),
        Some(offered_deploy::DEFAULT_SEC.clone()),
        None,
        Some(shard_name.clone()),
    )
    .expect("Failed to build side deploy");
    let side_raw = block_implicits::get_random_block(
        Some(1),
        Some(2),
        Some(genesis_state.clone()),
        Some(StateHash::default()),
        Some(validator.clone()),
        Some(1),
        Some(now_millis()),
        Some(vec![genesis_hash.clone()]),
        Some(Vec::new()),
        // Changed by DR-134 (DR-66 item 1): the offered checkpoint takes the
        // side deploy, and the stepped block carries its processed deploy.
        // Some(vec![ProcessedDeploy::empty(side_deploy)]),
        Some(Vec::new()),
        Some(Vec::new()),
        Some(genesis_bonds.clone()),
        Some(shard_name.clone()),
        None,
    );
    // Changed by DR-134 (DR-66 item 1): the side block runs the offered
    // checkpoint under the adopted policy.
    // let side = step_block(
    //     &mut block_store,
    //     &dag_storage,
    //     &mut runtime_manager,
    //     &side_raw,
    //     validator.clone(),
    //     shard_name.clone(),
    //     genesis_hash.clone(),
    // )
    // .await
    // .expect("Failed to step side block");
    let side = step_offered_block(
        &mut block_store,
        &dag_storage,
        &mut runtime_manager,
        &side_raw,
        vec![side_deploy],
        &adopted,
        validator.clone(),
        shard_name.clone(),
        genesis_hash.clone(),
    )
    .await
    .expect("Failed to step side block");
    assert_eq!(
        side.body.deploys.len(),
        1,
        "side block must process one deploy"
    );
    let side_statuses: Vec<_> = side
        .body
        .deploys
        .iter()
        .map(|pd| {
            (
                pd.is_failed(),
                pd.as_legacy()
                    .and_then(|legacy| legacy.system_deploy_error.clone()),
                pd.cost().cost,
                pd.deploy_log().len(),
            )
        })
        .collect();
    assert!(
        side.body.deploys.iter().all(|pd| !pd.is_failed()),
        "side deploy must execute cleanly: {:?}",
        side_statuses
    );
    assert_ne!(
        proto_util::post_state_hash(&side),
        proto_util::post_state_hash(&main),
        "side deploy must change state"
    );

    let mut cover_raw = build_empty_block(
        2,
        3,
        validator.clone(),
        vec![main.block_hash.clone(), side.block_hash.clone()],
        proto_util::post_state_hash(&main),
        main.body.state.bonds.clone(),
        shard_name.clone(),
    );
    // A multi-parent block records its state parent (E1); the covering
    // parent's post-state is this block's state, so main is its base.
    cover_raw.body.merge_base = main.block_hash.clone();
    let cover = step_block(
        &mut block_store,
        &dag_storage,
        &mut runtime_manager,
        &cover_raw,
        validator.clone(),
        shard_name.clone(),
        genesis_hash.clone(),
    )
    .await
    .expect("Failed to step cover block");

    let mut snapshot = mk_snapshot(
        dag_storage
            .get_representation()
            .expect("dag representation"),
        validator.clone(),
        shard_name,
        genesis_hash.clone(),
    );
    snapshot.dag.last_finalized_block_hash = genesis_hash;
    let mut latest_messages = std::collections::BTreeMap::new();
    latest_messages.insert(validator, cover.block_hash.clone());
    runtime_manager.parents_post_state_cache.clear();
    runtime_manager.block_index_cache.clear();

    let merged = compute_parents_post_state(
        &block_store,
        vec![cover.clone(), side.clone()],
        &snapshot,
        &runtime_manager,
        &latest_messages,
        None,
        None,
        None,
        // Added by DR-134 (DR-66): no adopted policy, the behavior before this parameter.
        None,
    )
    .await
    .expect("Failed to compute parents post-state");

    assert!(
        merged.rejected_user.is_empty(),
        "non-conflicting side deploy should merge cleanly"
    );
    assert_eq!(
        merged.state,
        proto_util::post_state_hash(&cover),
        "a valid DAG-covering parent should already contain the secondary parent's effects"
    );
    assert!(
        runtime_manager.parents_post_state_cache.is_empty(),
        "DAG-covering parent fast path should not populate the merge cache"
    );
}

#[test]
fn compute_parents_post_state_should_reconstruct_required_mergeable_when_missing() {
    let stack_bytes = std::env::var("F1R3_COMPUTE_PARENTS_REGRESSION_STACK_BYTES")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(64 * 1024 * 1024);

    let handle = std::thread::Builder::new()
        .name("compute-parents-post-state-missing-mergeable".to_string())
        .stack_size(stack_bytes)
        .spawn(|| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("Failed to build Tokio runtime");
            runtime.block_on(run_compute_parents_post_state_missing_mergeable_regression());
        })
        .expect("Failed to spawn regression test thread");

    handle
        .join()
        .expect("Regression test thread panicked before completing");
}

async fn run_compute_parents_post_state_missing_mergeable_regression() {
    let secp = Secp256k1;
    let (_validator_sk, validator_pk) = secp.new_key_pair();
    let validator: Bytes = validator_pk.bytes.clone();
    // Changed by DR-134 (DR-66 item 5): the offered genesis policy of the seam
    // names the test shard, and a genesis requires its policy to bind the shard.
    // let shard_name = "test-shard".to_string();
    let shard_name = offered_deploy::TEST_SHARD.to_string();

    let mut kvm = InMemoryStoreManager::new();
    let mut block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
        .await
        .expect("Failed to create block store");
    let dag_storage = BlockDagKeyValueStorage::new(&mut kvm)
        .await
        .expect("Failed to create DAG storage");

    let rspace_store = kvm
        .r_space_stores()
        .await
        .expect("Failed to get rspace stores");
    let mergeable_store = RuntimeManager::mergeable_store(&mut kvm)
        .await
        .expect("Failed to create mergeable store");
    let (mut runtime_manager, _) = RuntimeManager::create_with_history(
        rspace_store,
        mergeable_store,
        Genesis::default_mergeable_tags_arc(),
        ExternalServices::noop(),
    );

    let genesis = Genesis {
        shard_id: shard_name.clone(),
        timestamp: 0,
        block_number: 0,
        proof_of_stake: ProofOfStake {
            minimum_bond: 1.into(),
            maximum_bond: (i64::MAX as u64).into(),
            validators: vec![GenesisValidator {
                pk: validator_pk.clone(),
                stake: 100.into(),
            }],
            epoch_length: 1000,
            quarantine_length: 50000,
            number_of_active_validators: 1,
            fault_tolerance_threshold_ppm: 0,
            max_parent_depth: 15,
            deploy_lifespan: 50,
            // Changed by DR-134 (DR-66 item 5): test genesis uses protocol 6.
            // min_phlo_price: 0,
            // Changed by the dev merge of 2026-11-18 (DR-138, P-PRICE): dev's `TokenAmount`.
            // min_phlo_price: OFFERED_MIN_PHLO_PRICE,
            min_phlo_price: offered_min_phlo_price(),
            pos_multi_sig_public_keys: vec![
                "04db91a53a2b72fcdcb201031772da86edad1e4979eb6742928d27731b1771e0bc40c9e9c9fa6554bdec041a87cee423d6f2e09e9dfb408b78e85a4aa611aad20c".to_string(),
                "042a736b30fffcc7d5a58bb9416f7e46180818c82b15542d0a7819d1a437aa7f4b6940c50db73a67bfc5f5ec5b5fa555d24ef8339b03edaa09c096de4ded6eae14".to_string(),
                "047f0f0f5bbe1d6d1a8dac4d88a3957851940f39a57cd89d55fe25b536ab67e6d76fd3f365c83e5bfe11fe7117e549b1ae3dd39bfc867d1c725a4177692c4e7754".to_string(),
            ],
            pos_multi_sig_quorum: 2,
        },
        vaults: Vec::new(),
        supply: (i64::MAX as u64).into(),
        // Changed by DR-134 (DR-66 item 5): test genesis uses protocol 6.
        // version: 1,
        version: OFFERED_PROTOCOL_VERSION,
        native_token_name: "F1R3CAP".to_string(),
        native_token_symbol: "F1R3".to_string(),
        native_token_decimals: 8,
        fs_bundle: Vec::new(),
        consensus_fs_snapshot_cadence: None,
    };

    // Changed by DR-134 (DR-66 item 5): test genesis uses protocol 6 with the
    // offered-funded resource policy.
    // let genesis_block = Genesis::create_genesis_block(&runtime_manager, &genesis)
    //     .await
    //     .expect("Failed to create genesis block");
    let genesis_block = Genesis::create_genesis_block_with_policy(
        &runtime_manager,
        &genesis,
        Some(&offered_deploy::offered_v6_policy()),
    )
    .await
    .expect("Failed to create genesis block");
    block_store
        .put_block_message(&genesis_block)
        .expect("Failed to store genesis block");
    dag_storage
        .insert(
            &genesis_block,
            block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Approved,
        )
        .expect("Failed to insert genesis in DAG");

    let b1_raw = build_empty_block(
        1,
        1,
        validator.clone(),
        vec![genesis_block.block_hash.clone()],
        proto_util::post_state_hash(&genesis_block),
        genesis_block.body.state.bonds.clone(),
        shard_name.clone(),
    );
    let b1 = step_block(
        &mut block_store,
        &dag_storage,
        &mut runtime_manager,
        &b1_raw,
        validator.clone(),
        shard_name.clone(),
        genesis_block.block_hash.clone(),
    )
    .await
    .expect("Failed to step b1");

    let b2_raw = build_empty_block(
        2,
        2,
        validator.clone(),
        vec![b1.block_hash.clone()],
        proto_util::post_state_hash(&b1),
        b1.body.state.bonds.clone(),
        shard_name.clone(),
    );
    let b2 = step_block(
        &mut block_store,
        &dag_storage,
        &mut runtime_manager,
        &b2_raw,
        validator.clone(),
        shard_name.clone(),
        genesis_block.block_hash.clone(),
    )
    .await
    .expect("Failed to step b2");

    let b3_raw = build_empty_block(
        2,
        3,
        validator.clone(),
        vec![b1.block_hash.clone()],
        proto_util::post_state_hash(&b1),
        b1.body.state.bonds.clone(),
        shard_name.clone(),
    );
    let b3 = step_block(
        &mut block_store,
        &dag_storage,
        &mut runtime_manager,
        &b3_raw,
        validator.clone(),
        shard_name.clone(),
        genesis_block.block_hash.clone(),
    )
    .await
    .expect("Failed to step b3");

    // Delete the entry of a parent that is IN SCOPE. parents[0] is the merge
    // base — its state is read directly and its chains are never collected, so
    // its mergeable entry is not consulted and there is nothing to reconstruct.
    // The reconstruction path guards scope blocks, which is b3 here.
    let deleted = runtime_manager
        .delete_mergeable_channels(
            &b3.body.state.post_state_hash,
            b3.sender.clone(),
            b3.seq_num,
        )
        .expect("Failed to delete mergeable entry");
    assert!(
        deleted,
        "Expected the scope parent's mergeable entry to exist before deletion."
    );

    let mut snapshot = mk_snapshot(
        dag_storage
            .get_representation()
            .expect("dag representation"),
        validator,
        shard_name,
        genesis_block.block_hash.clone(),
    );
    snapshot.dag.last_finalized_block_hash = genesis_block.block_hash;

    let latest_messages: std::collections::BTreeMap<_, _> = snapshot
        .justifications
        .iter()
        .map(|j| (j.validator.clone(), j.latest_block_hash.clone()))
        .collect();
    let result = compute_parents_post_state(
        &block_store,
        vec![b2.clone(), b3.clone()],
        &snapshot,
        &runtime_manager,
        &latest_messages,
        None,
        None,
        None,
        // Added by DR-134 (DR-66): no adopted policy, the behavior before this parameter.
        None,
    )
    .await;

    assert!(
        result.is_ok(),
        "compute_parents_post_state should reconstruct a missing mergeable entry; got {result:?}"
    );
    assert!(
        runtime_manager
            .get_mergeable_entry_bytes(&b3)
            .expect("mergeable entry query failed")
            .1
            .is_some(),
        "the missing mergeable entry should be materialized from its source block"
    );
}

const BLOCK_INDEX_CACHE_BOUND: usize = RuntimeManager::MAX_BLOCK_INDEX_CACHE_ENTRIES;

#[test]
fn merging_keeps_the_block_index_cache_within_its_bound() {
    let handle = std::thread::Builder::new()
        .name("block-index-cache-bound".to_string())
        .stack_size(64 * 1024 * 1024)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("Failed to build Tokio runtime")
                .block_on(run_block_index_cache_bound_test());
        })
        .expect("Failed to spawn test thread");
    handle.join().expect("Test thread panicked");
}

async fn run_block_index_cache_bound_test() {
    let secp = Secp256k1;
    let (_validator_sk, validator_pk) = secp.new_key_pair();
    let validator: Bytes = validator_pk.bytes.clone();
    // Changed by the dev merge of 2026-11-18 (DR-138, DR-66 item 5): the offered
    // genesis policy of the seam names the test shard, as the DR-134 tests above.
    // let shard_name = "test-shard".to_string();
    let shard_name = offered_deploy::TEST_SHARD.to_string();

    let mut kvm = InMemoryStoreManager::new();
    let mut block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
        .await
        .expect("Failed to create block store");
    let dag_storage = BlockDagKeyValueStorage::new(&mut kvm)
        .await
        .expect("Failed to create DAG storage");
    let rspace_store = kvm
        .r_space_stores()
        .await
        .expect("Failed to get rspace stores");
    let mergeable_store = RuntimeManager::mergeable_store(&mut kvm)
        .await
        .expect("Failed to create mergeable store");
    let (mut runtime_manager, _) = RuntimeManager::create_with_history(
        rspace_store,
        mergeable_store,
        Genesis::default_mergeable_tags_arc(),
        ExternalServices::noop(),
    );

    let genesis = Genesis {
        shard_id: shard_name.clone(),
        timestamp: 0,
        block_number: 0,
        proof_of_stake: ProofOfStake {
            minimum_bond: 1.into(),
            maximum_bond: (i64::MAX as u64).into(),
            validators: vec![GenesisValidator {
                pk: validator_pk.clone(),
                stake: 100.into(),
            }],
            epoch_length: 1000,
            quarantine_length: 50000,
            number_of_active_validators: 1,
            fault_tolerance_threshold_ppm: 0,
            max_parent_depth: 15,
            deploy_lifespan: 50,
            // Changed by the dev merge of 2026-11-18 (DR-138, DR-66 item 5): the
            // offered genesis minimum, as the DR-134 tests above.
            // min_phlo_price: (0).into(),
            min_phlo_price: offered_min_phlo_price(),
            pos_multi_sig_public_keys: vec![
                "04db91a53a2b72fcdcb201031772da86edad1e4979eb6742928d27731b1771e0bc40c9e9c9fa6554bdec041a87cee423d6f2e09e9dfb408b78e85a4aa611aad20c".to_string(),
                "042a736b30fffcc7d5a58bb9416f7e46180818c82b15542d0a7819d1a437aa7f4b6940c50db73a67bfc5f5ec5b5fa555d24ef8339b03edaa09c096de4ded6eae14".to_string(),
                "047f0f0f5bbe1d6d1a8dac4d88a3957851940f39a57cd89d55fe25b536ab67e6d76fd3f365c83e5bfe11fe7117e549b1ae3dd39bfc867d1c725a4177692c4e7754".to_string(),
            ],
            pos_multi_sig_quorum: 2,
        },
        vaults: Vec::new(),
        supply: (i64::MAX as u64).into(),
        // Changed by the dev merge of 2026-11-18 (DR-138, DR-66 item 5): protocol 6.
        // version: 1,
        version: OFFERED_PROTOCOL_VERSION,
        native_token_name: "F1R3CAP".to_string(),
        native_token_symbol: "F1R3".to_string(),
        native_token_decimals: 8,
        fs_bundle: Vec::new(),
        consensus_fs_snapshot_cadence: None,
    };
    // Changed by the dev merge of 2026-11-18 (DR-138, DR-66 item 5): protocol 6
    // with the offered-funded resource policy, as the DR-134 tests above.
    // let genesis_block = Genesis::create_genesis_block(&runtime_manager, &genesis)
    //     .await
    //     .expect("Failed to create genesis block");
    let genesis_block = Genesis::create_genesis_block_with_policy(
        &runtime_manager,
        &genesis,
        Some(&offered_deploy::offered_v6_policy()),
    )
    .await
    .expect("Failed to create genesis block");
    block_store
        .put_block_message(&genesis_block)
        .expect("Failed to store genesis block");
    dag_storage
        .insert(
            &genesis_block,
            block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Approved,
        )
        .expect("Failed to insert genesis in DAG");

    let mut siblings = Vec::new();
    for seq in 1..=(BLOCK_INDEX_CACHE_BOUND as i32 + 12) {
        let raw = build_empty_block(
            1,
            seq,
            validator.clone(),
            vec![genesis_block.block_hash.clone()],
            proto_util::post_state_hash(&genesis_block),
            genesis_block.body.state.bonds.clone(),
            shard_name.clone(),
        );
        siblings.push(
            step_block(
                &mut block_store,
                &dag_storage,
                &mut runtime_manager,
                &raw,
                validator.clone(),
                shard_name.clone(),
                genesis_block.block_hash.clone(),
            )
            .await
            .expect("Failed to step a sibling"),
        );
    }

    let snapshot = mk_snapshot(
        dag_storage
            .get_representation()
            .expect("dag representation"),
        validator,
        shard_name,
        genesis_block.block_hash.clone(),
    );
    compute_parents_post_state(
        &block_store,
        siblings,
        &snapshot,
        &runtime_manager,
        &std::collections::BTreeMap::new(),
        None,
        None,
        None,
        // Added by the dev merge of 2026-11-18 (DR-138): no adopted policy, as at
        // the DR-134 calls above.
        None,
    )
    .await
    .expect("Failed to merge the siblings");

    assert!(
        runtime_manager.block_index_cache.len() <= BLOCK_INDEX_CACHE_BOUND,
        "merging left {} block indexes cached, past the bound of {}",
        runtime_manager.block_index_cache.len(),
        BLOCK_INDEX_CACHE_BOUND
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn concurrent_indexing_keeps_the_block_index_cache_within_its_bound() {
    let mut kvm = InMemoryStoreManager::new();
    let rspace_store = kvm
        .r_space_stores()
        .await
        .expect("Failed to get rspace stores");
    let mergeable_store = RuntimeManager::mergeable_store(&mut kvm)
        .await
        .expect("Failed to create mergeable store");
    let (runtime_manager, _) = RuntimeManager::create_with_history(
        rspace_store,
        mergeable_store,
        Genesis::default_mergeable_tags_arc(),
        ExternalServices::noop(),
    );

    let state = Blake2b256Hash::new(b"state");
    let threads = 16;
    let blocks_per_thread = 2 * BLOCK_INDEX_CACHE_BOUND;
    let start = std::sync::Barrier::new(threads);
    std::thread::scope(|scope| {
        for thread in 0..threads {
            let runtime_manager = &runtime_manager;
            let state = &state;
            let start = &start;
            scope.spawn(move || {
                start.wait();
                for block_number in 0..blocks_per_thread {
                    let block_hash =
                        Bytes::from(format!("block-{thread}-{block_number}").into_bytes());
                    runtime_manager
                        .get_or_compute_block_index(
                            &block_hash,
                            block_number as i64,
                            // Changed by the dev merge of 2026-11-18 (DR-138): the
                            // index takes either deploy format (DR-134).
                            // &Vec::new(),
                            &Vec::<
                                models::rust::casper::protocol::casper_message::ProcessedUserDeploy,
                            >::new(),
                            &Vec::new(),
                            state,
                            state,
                            &Vec::new(),
                        )
                        .expect("Failed to compute a block index");
                }
            });
        }
    });

    assert!(
        runtime_manager.block_index_cache.len() <= BLOCK_INDEX_CACHE_BOUND,
        "concurrent indexing left {} block indexes cached, past the bound of {}",
        runtime_manager.block_index_cache.len(),
        BLOCK_INDEX_CACHE_BOUND
    );
}

// ---------------------------------------------------------------------------
// Merge scope test: visible_blocks should not include blocks below the LCA
// ---------------------------------------------------------------------------
// Builds a multi-parent DAG with 3 validators. The LCA of the latest blocks
// is always the previous round's block (since each validator sees all others).
// The visible_blocks set should only contain blocks ABOVE the LCA, not the
// entire ancestry back to genesis. This test asserts that the visible_blocks
// count stays bounded as the DAG grows — it should be ~3 per round (the 3
// new blocks), not growing linearly with total blocks.
//
// With the current code, visible_blocks includes everything back to
// ancestor_min_block_number (effectively genesis when max_parent_depth is
// large), so this test FAILS — visible_blocks grows to ~60 at round 20.

#[test]
fn visible_blocks_should_not_grow_unbounded_with_dag_depth() {
    let stack_bytes = std::env::var("F1R3_COMPUTE_PARENTS_REGRESSION_STACK_BYTES")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(64 * 1024 * 1024);

    let handle = std::thread::Builder::new()
        .name("merge-scope-test".to_string())
        .stack_size(stack_bytes)
        .spawn(|| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("Failed to build Tokio runtime");
            runtime.block_on(run_visible_blocks_scope_test());
        })
        .expect("Failed to spawn test thread");

    handle.join().expect("Test thread panicked");
}

async fn run_visible_blocks_scope_test() {
    let secp = Secp256k1;
    // Changed by DR-134 (DR-66 item 5): the offered genesis policy of the seam
    // names the test shard, and a genesis requires its policy to bind the shard.
    // let shard_name = "test-shard".to_string();
    let shard_name = offered_deploy::TEST_SHARD.to_string();

    let (_v1_sk, v1_pk) = secp.new_key_pair();
    let (_v2_sk, v2_pk) = secp.new_key_pair();
    let (_v3_sk, v3_pk) = secp.new_key_pair();
    let v1: Bytes = v1_pk.bytes.clone();
    let v2: Bytes = v2_pk.bytes.clone();
    let v3: Bytes = v3_pk.bytes.clone();

    let mut kvm = InMemoryStoreManager::new();
    let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
        .await
        .expect("Failed to create block store");
    let dag_storage = BlockDagKeyValueStorage::new(&mut kvm)
        .await
        .expect("Failed to create DAG storage");

    let rspace_store = kvm
        .r_space_stores()
        .await
        .expect("Failed to get rspace stores");
    let mergeable_store = RuntimeManager::mergeable_store(&mut kvm)
        .await
        .expect("Failed to create mergeable store");
    let (runtime_manager, _) = RuntimeManager::create_with_history(
        rspace_store,
        mergeable_store,
        Genesis::default_mergeable_tags_arc(),
        ExternalServices::noop(),
    );

    let genesis = Genesis {
        shard_id: shard_name.clone(),
        timestamp: 0,
        block_number: 0,
        proof_of_stake: ProofOfStake {
            minimum_bond: 1.into(),
            maximum_bond: (i64::MAX as u64).into(),
            validators: vec![
                GenesisValidator { pk: v1_pk.clone(), stake: 100.into() },
                GenesisValidator { pk: v2_pk.clone(), stake: 100.into() },
                GenesisValidator { pk: v3_pk.clone(), stake: 100.into() },
            ],
            epoch_length: 1000,
            quarantine_length: 50000,
            number_of_active_validators: 3,
            fault_tolerance_threshold_ppm: 0,
            max_parent_depth: 15,
            deploy_lifespan: 50,
            // Changed by DR-134 (DR-66 item 5): test genesis uses protocol 6.
            // min_phlo_price: 0,
            // Changed by the dev merge of 2026-11-18 (DR-138, P-PRICE): dev's `TokenAmount`.
            // min_phlo_price: OFFERED_MIN_PHLO_PRICE,
            min_phlo_price: offered_min_phlo_price(),
            pos_multi_sig_public_keys: vec![
                "04db91a53a2b72fcdcb201031772da86edad1e4979eb6742928d27731b1771e0bc40c9e9c9fa6554bdec041a87cee423d6f2e09e9dfb408b78e85a4aa611aad20c".to_string(),
                "042a736b30fffcc7d5a58bb9416f7e46180818c82b15542d0a7819d1a437aa7f4b6940c50db73a67bfc5f5ec5b5fa555d24ef8339b03edaa09c096de4ded6eae14".to_string(),
                "047f0f0f5bbe1d6d1a8dac4d88a3957851940f39a57cd89d55fe25b536ab67e6d76fd3f365c83e5bfe11fe7117e549b1ae3dd39bfc867d1c725a4177692c4e7754".to_string(),
            ],
            pos_multi_sig_quorum: 2,
        },
        vaults: Vec::new(),
        supply: (i64::MAX as u64).into(),
        // Changed by DR-134 (DR-66 item 5): test genesis uses protocol 6.
        // version: 1,
        version: OFFERED_PROTOCOL_VERSION,
        native_token_name: "F1R3CAP".to_string(),
        native_token_symbol: "F1R3".to_string(),
        native_token_decimals: 8,
        fs_bundle: Vec::new(),
        consensus_fs_snapshot_cadence: None,
    };

    // Changed by DR-134 (DR-66 item 5): test genesis uses protocol 6 with the
    // offered-funded resource policy.
    // let genesis_block = Genesis::create_genesis_block(&runtime_manager, &genesis)
    //     .await
    //     .expect("Failed to create genesis block");
    let genesis_block = Genesis::create_genesis_block_with_policy(
        &runtime_manager,
        &genesis,
        Some(&offered_deploy::offered_v6_policy()),
    )
    .await
    .expect("Failed to create genesis block");
    block_store
        .put_block_message(&genesis_block)
        .expect("Failed to store genesis");
    dag_storage
        .insert(
            &genesis_block,
            block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Approved,
        )
        .expect("Failed to insert genesis");

    let genesis_hash = genesis_block.block_hash.clone();
    let genesis_post_state = proto_util::post_state_hash(&genesis_block);
    let bonds = genesis_block.body.state.bonds.clone();

    let validators = vec![v1.clone(), v2.clone(), v3.clone()];
    let mut latest: HashMap<Bytes, BlockHash> = HashMap::new();
    for v in &validators {
        latest.insert(v.clone(), genesis_hash.clone());
    }
    let mut seq_nums: HashMap<Bytes, i32> = HashMap::new();
    for v in &validators {
        seq_nums.insert(v.clone(), 0);
    }

    let num_rounds = 20;
    let mut block_number: i64 = 0;

    for round in 0..num_rounds {
        for vi in 0..3 {
            let creator = validators[vi].clone();
            block_number += 1;
            let seq = seq_nums.get(&creator).copied().unwrap_or(0) + 1;
            seq_nums.insert(creator.clone(), seq);

            let parent_hashes: Vec<BlockHash> = validators
                .iter()
                .map(|v| latest.get(v).unwrap().clone())
                .collect::<Vec<_>>();

            let parent_hashes: Vec<BlockHash> = {
                let mut seen = std::collections::HashSet::new();
                parent_hashes
                    .into_iter()
                    .filter(|h| seen.insert(h.clone()))
                    .collect()
            };

            let block = build_empty_block(
                block_number,
                seq,
                creator.clone(),
                parent_hashes.clone(),
                genesis_post_state.clone(),
                bonds.clone(),
                shard_name.clone(),
            );

            block_store
                .put_block_message(&block)
                .expect("Failed to store block");
            dag_storage
                .insert(
                    &block,
                    block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal,
                )
                .expect("Failed to insert block");

            latest.insert(creator, block.block_hash.clone());

            // At the end of each round, check the visible_blocks count
            if vi == 2 {
                let parents = proto_util::get_parents(&block_store, &block);

                // Replicate visible_blocks + LCA-scoped filter from compute_parents_post_state
                let dag_repr = dag_storage
                    .get_representation()
                    .expect("dag representation");
                let max_parent_depth: i64 = i32::MAX as i64;
                let max_parent_block_number = parents
                    .iter()
                    .map(|p| p.body.state.block_number)
                    .max()
                    .unwrap_or(0);
                let ancestor_min = max_parent_block_number.saturating_sub(max_parent_depth);

                let mut visible_blocks = std::collections::HashSet::new();
                let mut ancestor_sets: Vec<std::collections::HashSet<BlockHash>> = Vec::new();
                for parent in &parents {
                    let ancestors = dag_repr
                        .with_ancestors(parent.block_hash.clone(), |bh| {
                            match dag_repr.lookup_unsafe(bh) {
                                Ok(meta) => meta.block_number >= ancestor_min,
                                Err(_) => false,
                            }
                        })
                        .expect("Failed to get ancestors");
                    ancestor_sets.push(ancestors.clone());
                    visible_blocks.extend(ancestors);
                }
                let pre_filter = visible_blocks.len();

                // LCA: highest common ancestor of all parent ancestor sets
                let common_ancestors: std::collections::HashSet<BlockHash> =
                    if ancestor_sets.is_empty() {
                        std::collections::HashSet::new()
                    } else {
                        let first = ancestor_sets[0].clone();
                        ancestor_sets
                            .iter()
                            .skip(1)
                            .fold(first, |acc, set| acc.intersection(set).cloned().collect())
                    };
                let lca_block_number = common_ancestors
                    .iter()
                    .filter_map(|h| dag_repr.lookup_unsafe(h).ok())
                    .map(|meta| meta.block_number)
                    .max()
                    .unwrap_or(0);

                // LCA-scoped filter (same as production code in interpreter_util.rs)
                visible_blocks.retain(|bh| match dag_repr.lookup_unsafe(bh) {
                    Ok(meta) => meta.block_number >= lca_block_number,
                    Err(_) => true,
                });

                let visible_count = visible_blocks.len();
                eprintln!(
                    "Round {:>2} | total_blocks={:>3} | pre_filter={:>3} | post_filter={:>3} | lca_block={}",
                    round + 1,
                    block_number,
                    pre_filter,
                    visible_count,
                    lca_block_number,
                );

                // After the LCA-scoped fix, visible_blocks at round 20 should
                // be bounded (roughly 3-6 blocks above the LCA per round).
                // Without the fix, it grows to ~60 (all blocks back to genesis).
                if round >= 10 {
                    assert!(
                        visible_count <= 15,
                        "Round {}: visible_blocks={} but should be <= 15 after LCA scoping. \
                         The merge scope includes {} blocks below the LCA unnecessarily.",
                        round + 1,
                        visible_count,
                        visible_count.saturating_sub(6),
                    );
                }
            }
        }
    }
}

#[test]
fn a_restored_node_merges_a_side_branch_below_its_horizon_like_a_full_node() {
    let stack_bytes = std::env::var("F1R3_COMPUTE_PARENTS_REGRESSION_STACK_BYTES")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(64 * 1024 * 1024);

    let handle = std::thread::Builder::new()
        .name("restored-node-merge-scope".to_string())
        .stack_size(stack_bytes)
        .spawn(|| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("Failed to build Tokio runtime");
            runtime.block_on(run_restored_node_merge_scope_test());
        })
        .expect("Failed to spawn test thread");

    handle.join().expect("Test thread panicked");
}

/// `orphan` (height 1) carries a deploy and reaches the main chain only as the
/// secondary parent of `side` (height 4), whose main parent is on the main
/// chain. A restored node holds genesis and heights 2 and up, so the floor
/// derivation stays inside what it holds while the merge-scope walk from the
/// side tip reaches `orphan` below the horizon. The node must refuse, fetch
/// what each refusal names, and end on the full node's state.
async fn run_restored_node_merge_scope_test() {
    let secp = Secp256k1;
    let (_validator_sk, validator_pk) = secp.new_key_pair();
    let validator: Bytes = validator_pk.bytes.clone();
    // Changed by the dev merge of 2026-11-18 (DR-138): the orphan's deploy is an
    // offered envelope (DR-134, DR-66 item 1), so the genesis is the offered
    // protocol-6 genesis of the seam, as in the fast-path test above.
    // let shard_name = "test-shard".to_string();
    let shard_name = offered_deploy::TEST_SHARD.to_string();

    let mut kvm = InMemoryStoreManager::new();
    let mut block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
        .await
        .expect("Failed to create block store");
    let dag_storage = BlockDagKeyValueStorage::new(&mut kvm)
        .await
        .expect("Failed to create DAG storage");
    let rspace_store = kvm
        .r_space_stores()
        .await
        .expect("Failed to get rspace stores");
    let mergeable_store = RuntimeManager::mergeable_store(&mut kvm)
        .await
        .expect("Failed to create mergeable store");
    let (mut runtime_manager, _) = RuntimeManager::create_with_history(
        rspace_store,
        mergeable_store,
        Genesis::default_mergeable_tags_arc(),
        ExternalServices::noop(),
    );

    let genesis = Genesis {
        shard_id: shard_name.clone(),
        timestamp: 0,
        block_number: 0,
        proof_of_stake: ProofOfStake {
            minimum_bond: 1.into(),
            maximum_bond: (i64::MAX as u64).into(),
            validators: vec![GenesisValidator {
                pk: validator_pk.clone(),
                stake: 100.into(),
            }],
            epoch_length: 1000,
            quarantine_length: 50000,
            number_of_active_validators: 1,
            fault_tolerance_threshold_ppm: 0,
            max_parent_depth: 15,
            deploy_lifespan: 50,
            // Changed by the dev merge of 2026-11-18 (DR-138): the offered genesis minimum.
            // min_phlo_price: (0).into(),
            min_phlo_price: offered_min_phlo_price(),
            pos_multi_sig_public_keys: vec![
                "04db91a53a2b72fcdcb201031772da86edad1e4979eb6742928d27731b1771e0bc40c9e9c9fa6554bdec041a87cee423d6f2e09e9dfb408b78e85a4aa611aad20c".to_string(),
                "042a736b30fffcc7d5a58bb9416f7e46180818c82b15542d0a7819d1a437aa7f4b6940c50db73a67bfc5f5ec5b5fa555d24ef8339b03edaa09c096de4ded6eae14".to_string(),
                "047f0f0f5bbe1d6d1a8dac4d88a3957851940f39a57cd89d55fe25b536ab67e6d76fd3f365c83e5bfe11fe7117e549b1ae3dd39bfc867d1c725a4177692c4e7754".to_string(),
            ],
            pos_multi_sig_quorum: 2,
        },
        vaults: vec![casper::rust::genesis::contracts::vault::Vault {
            vault_address:
                rholang::rust::interpreter::util::vault_address::VaultAddress::from_public_key(
                    &construct_deploy::DEFAULT_PUB,
                )
                .expect("Failed to create default deployer vault address"),
            // Changed by the dev merge of 2026-11-18 (DR-138): the vault funds the
            // hold of an offer at its signed limit.
            // initial_balance: 9_000_000.into(),
            initial_balance: OFFERED_VAULT_BALANCE.into(),
        }],
        supply: (i64::MAX as u64).into(),
        // Changed by the dev merge of 2026-11-18 (DR-138): test genesis uses protocol 6.
        // version: 1,
        version: OFFERED_PROTOCOL_VERSION,
        native_token_name: "F1R3CAP".to_string(),
        native_token_symbol: "F1R3".to_string(),
        native_token_decimals: 8,
        fs_bundle: Vec::new(),
        consensus_fs_snapshot_cadence: None,
    };

    // Changed by the dev merge of 2026-11-18 (DR-138): test genesis uses protocol 6
    // with the offered-funded resource policy.
    // let genesis_block = Genesis::create_genesis_block(&runtime_manager, &genesis)
    //     .await
    //     .expect("Failed to create genesis block");
    let genesis_block = Genesis::create_genesis_block_with_policy(
        &runtime_manager,
        &genesis,
        Some(&offered_deploy::offered_v6_policy()),
    )
    .await
    .expect("Failed to create genesis block");
    block_store
        .put_block_message(&genesis_block)
        .expect("Failed to store genesis block");
    dag_storage
        .insert(
            &genesis_block,
            block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Approved,
        )
        .expect("Failed to insert genesis in DAG");
    let genesis_hash = genesis_block.block_hash.clone();

    // Added by the dev merge of 2026-11-18 (DR-138): the policy that a node adopts
    // from the offered genesis when it starts. It runs the orphan's offer, and the
    // restored node replays the orphan with it to rebuild its mergeable entry
    // (interpreter_util.rs:1381-1383).
    let mut adopted_conf = CasperShardConf::new();
    adopted_conf.shard_name = shard_name.clone();
    adopted_conf.casper_version = OFFERED_PROTOCOL_VERSION;
    adopted_conf.min_phlo_price = offered_min_phlo_price();
    let adopted = AdoptedResourcePolicy::load(&runtime_manager, &genesis_block, &adopted_conf)
        .await
        .expect("the offered genesis resource policy is adopted");

    let mut seq = 0;
    // Changed by the dev merge of 2026-11-18 (DR-138): a raw block carries no
    // deploys, because the offered checkpoint takes the orphan's deploy.
    // let mut child = |parents: &[&BlockMessage], deploys: Vec<ProcessedDeploy>| {
    let mut child = |parents: &[&BlockMessage]| {
        seq += 1;
        let height = parents
            .iter()
            .map(|parent| parent.body.state.block_number)
            .max()
            .expect("a child has parents")
            + 1;
        let mut block = block_implicits::get_random_block(
            Some(height),
            Some(seq),
            Some(proto_util::post_state_hash(parents[0])),
            Some(StateHash::default()),
            Some(validator.clone()),
            Some(1),
            Some(now_millis()),
            Some(
                parents
                    .iter()
                    .map(|parent| parent.block_hash.clone())
                    .collect(),
            ),
            Some(Vec::new()),
            // Some(deploys),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(parents[0].body.state.bonds.clone()),
            Some(shard_name.clone()),
            None,
        );
        if parents.len() > 1 {
            block.body.merge_base = parents[0].block_hash.clone();
        }
        block
    };

    // Changed by the dev merge of 2026-11-18 (DR-138): the orphan's deploy is an
    // offered envelope.
    // let orphan_deploy = construct_deploy::source_deploy_now_full(
    //     r#"@"below-the-restore-horizon"!!(1)"#.to_string(),
    //     None,
    //     Some((1).into()),
    //     Some(construct_deploy::DEFAULT_SEC.clone()),
    //     None,
    //     Some(shard_name.clone()),
    // )
    // .expect("Failed to build orphan deploy");
    let orphan_deploy = offered_deploy::source_deploy_now_full(
        r#"@"below-the-restore-horizon"!!(1)"#.to_string(),
        None,
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the offered helper takes a U256
        // price, the token amount of dev's builder (it was an integer).
        // Some(1),
        Some(shared::rust::u256::U256::ONE),
        Some(offered_deploy::DEFAULT_SEC.clone()),
        None,
        Some(shard_name.clone()),
    )
    .expect("Failed to build orphan deploy");

    let mut main: Vec<BlockMessage> = vec![genesis_block.clone()];
    let mut orphan: Option<BlockMessage> = None;
    let mut side: Option<BlockMessage> = None;
    let mut side_tip: Option<BlockMessage> = None;
    for height in 1..=6 {
        let mut raws = vec![("main", child(&[&main[height - 1]]))];
        match height {
            // Changed by the dev merge of 2026-11-18 (DR-138): the offered
            // checkpoint takes the orphan's deploy, and the stepped block carries
            // its processed deploy.
            // 1 => raws.push((
            //     "orphan",
            //     child(&[&genesis_block], vec![ProcessedDeploy::empty(
            //         orphan_deploy.clone(),
            //     )]),
            // )),
            1 => raws.push(("orphan", child(&[&genesis_block]))),
            4 => raws.push((
                "side",
                child(&[&main[3], orphan.as_ref().expect("orphan stepped")]),
            )),
            5 => raws.push(("side_tip", child(&[side.as_ref().expect("side stepped")]))),
            _ => {}
        }
        for (role, raw_block) in raws {
            // Changed by the dev merge of 2026-11-18 (DR-138): the orphan runs the
            // offered checkpoint under the adopted policy.
            // let stepped = step_block(
            //     &mut block_store,
            //     &dag_storage,
            //     &mut runtime_manager,
            //     &raw_block,
            //     validator.clone(),
            //     shard_name.clone(),
            //     genesis_hash.clone(),
            // )
            // .await
            // .unwrap_or_else(|error| panic!("Failed to step {role} at height {height}: {error:?}"));
            let stepped = match role {
                "orphan" => {
                    step_offered_block(
                        &mut block_store,
                        &dag_storage,
                        &mut runtime_manager,
                        &raw_block,
                        vec![orphan_deploy.clone()],
                        &adopted,
                        validator.clone(),
                        shard_name.clone(),
                        genesis_hash.clone(),
                    )
                    .await
                }
                _ => {
                    step_block(
                        &mut block_store,
                        &dag_storage,
                        &mut runtime_manager,
                        &raw_block,
                        validator.clone(),
                        shard_name.clone(),
                        genesis_hash.clone(),
                    )
                    .await
                }
            }
            .unwrap_or_else(|error| panic!("Failed to step {role} at height {height}: {error:?}"));
            match role {
                "main" => main.push(stepped),
                "orphan" => orphan = Some(stepped),
                "side" => side = Some(stepped),
                _ => side_tip = Some(stepped),
            }
        }
    }
    let orphan = orphan.expect("orphan stepped");
    let side = side.expect("side stepped");
    let side_tip = side_tip.expect("side tip stepped");
    assert!(
        orphan.body.deploys.iter().all(|pd| !pd.is_failed()),
        "the orphan deploy must execute cleanly"
    );

    let mut restored_kvm = InMemoryStoreManager::new();
    let restored_store = KeyValueBlockStore::create_from_kvm(&mut restored_kvm)
        .await
        .expect("Failed to create restored block store");
    let restored_dag = BlockDagKeyValueStorage::new(&mut restored_kvm)
        .await
        .expect("Failed to create restored DAG storage");
    restored_store
        .put_block_message(&genesis_block)
        .expect("Failed to store restored genesis");
    restored_dag
        .insert(
            &genesis_block,
            block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Approved,
        )
        .expect("Failed to insert restored genesis");
    let band = main[2..=4]
        .iter()
        .chain(std::iter::once(&side))
        .chain(std::iter::once(&main[5]))
        .chain(std::iter::once(&side_tip))
        .chain(std::iter::once(&main[6]));
    for block in band {
        restored_store
            .put_block_message(block)
            .expect("Failed to store restored block");
        restored_dag
            .insert(
                block,
                block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal,
            )
            .expect("Failed to insert restored block");
    }

    // A restored node's floors derive forward from its seeded anchor. Both
    // nodes get the same cached floors, so the held history is the only
    // difference between them.
    for dag in [&dag_storage, &restored_dag] {
        let view = dag.get_representation().expect("dag representation");
        for tip in [&main[6], &side_tip] {
            view.put_cached_floor(tip.block_hash.clone(), main[3].block_hash.clone())
                .expect("Failed to seed cached floor");
        }
    }

    let parents = vec![main[6].clone(), side_tip.clone()];
    let latest_messages: std::collections::BTreeMap<_, _> =
        [(validator.clone(), main[6].block_hash.clone())]
            .into_iter()
            .collect();
    let snapshot_of = |dag: &BlockDagKeyValueStorage| {
        let mut snapshot = mk_snapshot(
            dag.get_representation().expect("dag representation"),
            validator.clone(),
            shard_name.clone(),
            genesis_hash.clone(),
        );
        snapshot.dag.last_finalized_block_hash = genesis_hash.clone();
        snapshot
    };

    let full = compute_parents_post_state(
        &block_store,
        parents.clone(),
        &snapshot_of(&dag_storage),
        &runtime_manager,
        &latest_messages,
        None,
        None,
        None,
        // Added by the dev merge of 2026-11-18 (DR-138): the adopted policy, with
        // which the restored node replays the offered orphan.
        Some(&adopted),
    )
    .await
    .expect("Failed to merge on the full node");

    assert!(
        full.applied_from_scope.contains(&orphan_deploy.sig),
        "the full node merges the orphan's deploy"
    );

    // Settled history arrives without a replay, so its mergeable entry is
    // absent on the restored node.
    assert!(runtime_manager
        .delete_mergeable_channels(
            &orphan.body.state.post_state_hash,
            orphan.sender.clone(),
            orphan.seq_num,
        )
        .expect("Failed to delete mergeable entry"));
    runtime_manager.parents_post_state_cache.clear();
    runtime_manager.block_index_cache.clear();

    let mut fetched: Vec<(BlockHash, &'static str)> = Vec::new();
    let restored = loop {
        match compute_parents_post_state(
            &restored_store,
            parents.clone(),
            &snapshot_of(&restored_dag),
            &runtime_manager,
            &latest_messages,
            None,
            None,
            None,
            // Added by the dev merge of 2026-11-18 (DR-138): the adopted policy, with
            // which the restored node replays the offered orphan.
            Some(&adopted),
        )
        .await
        {
            Ok(merged) => break merged,
            Err(CasperError::BlockNotHeld(missing, site)) => {
                assert!(
                    fetched.len() < 8,
                    "the restored node kept refusing: {fetched:?}"
                );
                let block = block_store
                    .get(&missing)
                    .expect("full node block store")
                    .expect("the full node holds every block a refusal names");
                restored_store
                    .put_block_message(&block)
                    .expect("Failed to store fetched block");
                restored_dag
                    .insert(
                        &block,
                        block_storage::rust::dag::block_dag_key_value_storage::InsertMode::SettledHistory,
                    )
                    .expect("Failed to admit fetched block");
                fetched.push((missing, site.accessor()));
            }
            Err(other) => panic!("the restored node failed instead of refusing: {other:?}"),
        }
    };

    assert_eq!(
        restored.state, full.state,
        "the restored node merged a different scope than the full node; fetched {fetched:?}"
    );
    assert_eq!(restored.applied_from_scope, full.applied_from_scope);
    assert_eq!(
        fetched.first(),
        Some(&(orphan.block_hash.clone(), "lookup_unsafe")),
        "the merge-scope walk refuses first, naming the orphan; fetched {fetched:?}"
    );
    assert!(
        fetched
            .iter()
            .all(|(hash, _)| *hash == orphan.block_hash || *hash == main[1].block_hash),
        "only the two height-1 blocks lie below the horizon; fetched {fetched:?}"
    );
    assert!(
        runtime_manager
            .get_mergeable_entry_bytes(&orphan)
            .expect("mergeable entry query failed")
            .1
            .is_some(),
        "the merge replays the fetched block to rebuild its mergeable entry"
    );
}
