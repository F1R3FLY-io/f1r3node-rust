use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use block_storage::rust::dag::block_dag_key_value_storage::{
    BlockDagKeyValueStorage, KeyValueDagRepresentation,
};
// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
// plan section 8.4): the pending candidates of the offered checkpoint, which no block steps
// through. Restore:
// git show 14b867d52:casper/tests/compute_parents_post_state_regression_spec.rs | sed -n '7,9p'
use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use casper::rust::casper::{CasperShardConf, CasperSnapshot, OnChainCasperState};
use casper::rust::errors::CasperError;
use casper::rust::genesis::contracts::proof_of_stake::ProofOfStake;
use casper::rust::genesis::contracts::validator::Validator as GenesisValidator;
use casper::rust::genesis::genesis::Genesis;
// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
// plan section 8.4): the adopted policy of the offered checkpoint, which no block steps through.
// Restore:
// git show 14b867d52:casper/tests/compute_parents_post_state_regression_spec.rs | sed -n '16,18p'
// Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
// plan section 8.4): dev's import again, since no block steps through the offered checkpoint. It
// was:
// git show 14b867d52:casper/tests/compute_parents_post_state_regression_spec.rs | sed -n '19,25p'
use casper::rust::util::rholang::interpreter_util::{
    compute_deploys_checkpoint, compute_parents_post_state,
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

// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
// plan section 8.4): the step of a block through the offered checkpoint of the runtime manager,
// which refuses offers (compute_state_with_bonds_envelopes: "offered envelopes execute in the v6
// executor"). The fast-path test runs its side offer on the executor, and the test of the restored
// node retires. Restore:
// git show 14b867d52:casper/tests/compute_parents_post_state_regression_spec.rs | sed -n '192,260p'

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
            // Changed by the ca-canary merge of 2026-11-25 (D4): the test cap covers
            // the signed limit of the offered test deploys, OFFER_PHLO_LIMIT. It was:
            // max_phlo_limit: 20_000_000,
            max_phlo_limit: 100_000_000,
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
        Some(&offered_deploy::offered_v6_shard_policy()),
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
        // Retired by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
        // adopted-policy argument; `compute_parents_post_state` takes the arguments of 3c5d4fe4c.
        // Restore:
        // git show 14b867d52:casper/tests/compute_parents_post_state_regression_spec.rs | sed -n '469,470p'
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
        // Retired by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
        // adopted-policy argument; `compute_parents_post_state` takes the arguments of 3c5d4fe4c.
        // Restore:
        // git show 14b867d52:casper/tests/compute_parents_post_state_regression_spec.rs | sed -n '508,509p'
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
            // Changed by the ca-canary merge of 2026-11-25 (D4): the test cap covers
            // the signed limit of the offered test deploys, OFFER_PHLO_LIMIT. It was:
            // max_phlo_limit: 20_000_000,
            max_phlo_limit: 100_000_000,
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
        Some(&offered_deploy::offered_v6_shard_policy()),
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

    // Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
    // plan section 8.4): the adopted policy, which only the offered checkpoint read. The executor
    // reads the shard policy from the pre-state. Restore:
    // git show 14b867d52:casper/tests/compute_parents_post_state_regression_spec.rs | sed -n '654,664p'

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
    // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
    // plan section 8.4): the offered checkpoint of the runtime manager retires, so the side offer
    // runs as one protocol-6 block on the executor (plan section 8.4, the seam), which reads the
    // shard policy from the genesis post-state. The side block records the settled root as its
    // post-state. It was:
    // git show 14b867d52:casper/tests/compute_parents_post_state_regression_spec.rs | sed -n '732,757p'
    let executed_side = casper::rust::v6::executor::EnvelopeExecutor::new(
        std::sync::Arc::new(runtime_manager.clone()),
        2,
    )
    .execute(
        &genesis_state,
        vec![side_deploy.envelope],
        BlockData::from_block(&side_raw),
    )
    .await
    .expect("Failed to step side block");
    let mut side = side_raw;
    side.body.state.post_state_hash = executed_side.settled_root.clone();
    block_store
        .put_block_message(&side)
        .expect("Failed to store side block");
    dag_storage
        .insert(
            &side,
            block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal,
        )
        .expect("Failed to insert side block");
    // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
    // plan section 8.4): the processed entries and the runs of the executed side block. Its run
    // must also merge, so that its effects reach the settled root. It was:
    // git show 14b867d52:casper/tests/compute_parents_post_state_regression_spec.rs | sed -n '758,781p'
    assert_eq!(
        executed_side.processed.len(),
        1,
        "side block must process one deploy"
    );
    let side_statuses: Vec<_> = executed_side
        .processed
        .iter()
        .zip(&executed_side.runs)
        .map(|(processed, run)| {
            (
                processed.is_failed,
                processed.system_deploy_error.clone(),
                run.comm_phlo,
                run.byte_phlo,
                processed.deploy_log.len(),
            )
        })
        .collect();
    assert!(
        executed_side
            .processed
            .iter()
            .zip(&executed_side.merged)
            .all(|(processed, merged)| !processed.is_failed && *merged),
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
    // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
    // plan section 8.4): the executor saves no mergeable channels of the side block, so the merge
    // of the cover's parents cannot index it. The main block has no effects, so the post-state of
    // the side block holds the effects of both parents, and the cover records it. The fast path
    // reads only the DAG and the floor. It was:
    // git show 14b867d52:casper/tests/compute_parents_post_state_regression_spec.rs | sed -n '800,810p'
    cover_raw.body.state.post_state_hash = proto_util::post_state_hash(&side);
    block_store
        .put_block_message(&cover_raw)
        .expect("Failed to store cover block");
    dag_storage
        .insert(
            &cover_raw,
            block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal,
        )
        .expect("Failed to insert cover block");
    let cover = cover_raw;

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
        // Retired by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
        // adopted-policy argument; `compute_parents_post_state` takes the arguments of 3c5d4fe4c.
        // Restore:
        // git show 14b867d52:casper/tests/compute_parents_post_state_regression_spec.rs | sed -n '835,836p'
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
            // Changed by the ca-canary merge of 2026-11-25 (D4): the test cap covers
            // the signed limit of the offered test deploys, OFFER_PHLO_LIMIT. It was:
            // max_phlo_limit: 20_000_000,
            max_phlo_limit: 100_000_000,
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
        Some(&offered_deploy::offered_v6_shard_policy()),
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
        // Retired by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
        // adopted-policy argument; `compute_parents_post_state` takes the arguments of 3c5d4fe4c.
        // Restore:
        // git show 14b867d52:casper/tests/compute_parents_post_state_regression_spec.rs | sed -n '1077,1078p'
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
            // Changed by the ca-canary merge of 2026-11-25 (D4): the test cap covers
            // the signed limit of the offered test deploys, OFFER_PHLO_LIMIT. It was:
            // max_phlo_limit: 20_000_000,
            max_phlo_limit: 100_000_000,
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
        Some(&offered_deploy::offered_v6_shard_policy()),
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
        // Retired by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
        // adopted-policy argument; `compute_parents_post_state` takes the arguments of 3c5d4fe4c.
        // Restore:
        // git show 14b867d52:casper/tests/compute_parents_post_state_regression_spec.rs | sed -n '1248,1250p'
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
            // Changed by the ca-canary merge of 2026-11-25 (D4): the test cap covers
            // the signed limit of the offered test deploys, OFFER_PHLO_LIMIT. It was:
            // max_phlo_limit: 20_000_000,
            max_phlo_limit: 100_000_000,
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
        Some(&offered_deploy::offered_v6_shard_policy()),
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

// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5):
// the merge of a restored node over an orphan that holds a user deploy. The orphan's offer ran
// through the offered checkpoint of the runtime manager, which refuses offers
// (compute_state_with_bonds_envelopes: "offered envelopes execute in the v6 executor"); the
// restored node rebuilt the orphan's mergeable entry through the offered replay, which the runtime
// manager refuses (replay_compute_state_envelopes_with_policy: "offered-funded replay requires
// independent native validation"); and a merge scope that holds an offer merged under the branch's
// merge rule (MergeRule::OfferedV6), which retires. A body-only deploy has been refused since
// DR-134, and a protocol-6 block carries no merge results (validity.rs check_structure). Restore:
// sed -n '1622,2076p' ~/.claude/plans/ca-merge-d123-pre-apply/casper__tests__compute_parents_post_state_regression_spec.rs
