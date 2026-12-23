use std::sync::{Arc, Mutex};
use std::time::Duration;

use block_storage::rust::dag::block_dag_key_value_storage::BlockDagKeyValueStorage;
use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use casper::rust::blocks::ingest::block_ingest::IngestHandle;
use casper::rust::engine::engine::Engine;
use casper::rust::engine::engine_cell::EngineCell;
use casper::rust::engine::initializing::Initializing;
use casper::rust::engine::running::Running;
use casper::rust::heartbeat_signal::new_heartbeat_signal_ref;
use casper::rust::util::construct_deploy::source_deploy_now;
use casper::rust::util::rspace_history_gc::prune_history_once;
use comm::rust::rp::connect::{Connections, ConnectionsCell};
use comm::rust::test_instances::{create_rp_conf_ask, TransportLayerStub};
use models::rust::casper::protocol::casper_message::{
    ApprovedBlock, ApprovedBlockCandidate, CasperMessage,
};
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::state::rspace_state_manager::RSpaceStateManager;
use shared::rust::shared::f1r3fly_events::F1r3flyEvents;
use tokio::sync::mpsc;

use super::setup::peer_node;
use super::state_sync_pruned_root_spec::{next_message, wait_for_message};
use crate::helper::test_node::{ShardOverrides, TestNode};
use crate::util::genesis_builder::GenesisBuilder;
use crate::util::rholang::resources::{
    key_value_deploy_storage_from_dyn, key_value_rejected_deploy_buffer_from_dyn,
    mk_runtime_manager_with_history_at,
};

#[tokio::test]
async fn joiner_recovers_after_three_advancing_checkpoints_are_pruned() {
    check_pruning_retries(false).await;
}

#[tokio::test]
async fn joiner_stops_retrying_the_same_pruned_checkpoint() { check_pruning_retries(true).await; }

async fn check_pruning_retries(repeat_checkpoint: bool) {
    let mut params = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
    params.2.proof_of_stake.max_parent_depth = 1;
    params.2.proof_of_stake.epoch_length += if repeat_checkpoint { 2 } else { 1 };
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(params))
        .await
        .unwrap();
    let mut serving_node =
        TestNode::standalone_with_state_exporter_and_overrides(genesis, ShardOverrides {
            enable_history_pruning: true,
            max_parent_depth: Some(1),
            mergeable_channels_gc_depth_buffer: Some(0),
            finalization_rate: Some(0),
            ..Default::default()
        })
        .await
        .unwrap();
    let bootstrap_peer = serving_node.local.clone();
    let joiner_peer = peer_node("joiner", 40401);
    let conf = serving_node.casper.casper_shard_conf.clone();
    let bootstrap_transport = Arc::new(TransportLayerStub::new());
    let bootstrap = Running::new(
        serving_node.casper.ingest.clone(),
        serving_node.casper.clone(),
        ApprovedBlock {
            candidate: ApprovedBlockCandidate {
                block: serving_node.genesis.clone(),
                required_sigs: 0,
            },
            sigs: Vec::new(),
            anchor_proof: None,
        },
        Arc::new(|| Box::pin(async { Ok(()) })),
        false,
        bootstrap_transport.clone(),
        serving_node.rp_conf.clone(),
        None,
    );

    let mut stores = InMemoryStoreManager::new();
    let (runtime, history) = mk_runtime_manager_with_history_at(&mut stores).await;
    let runtime = Arc::new(runtime);
    let block_store = KeyValueBlockStore::create_from_kvm(&mut stores)
        .await
        .unwrap();
    let dag = BlockDagKeyValueStorage::new(&mut stores).await.unwrap();
    dag.record_genesis_hash(serving_node.genesis.block_hash.clone())
        .unwrap();
    // The joiner holds the genesis it pins, from which it reads the shard's
    // rules before it judges an anchor.
    block_store
        .put_block_message(&serving_node.genesis)
        .unwrap();
    let (ingest, _ports) = IngestHandle::open(block_store.clone(), dag.clone()).unwrap();
    let deploy_store = key_value_deploy_storage_from_dyn(&mut stores)
        .await
        .unwrap();
    let rejected = key_value_rejected_deploy_buffer_from_dyn(&mut stores)
        .await
        .unwrap();
    let transport = TransportLayerStub::new();
    let mut joiner_conf = create_rp_conf_ask(joiner_peer.clone(), None, None);
    joiner_conf.bootstrap = Some(bootstrap_peer.clone());
    let (block_tx, block_rx) = mpsc::channel(50);
    let (state_tx, state_rx) = mpsc::channel(50);
    let engine_cell = Arc::new(EngineCell::init());
    let joiner = Arc::new(Initializing::new(
        transport.clone(),
        joiner_conf,
        ConnectionsCell {
            peers: Arc::new(Mutex::new(Connections::from_vec(vec![
                bootstrap_peer.clone()
            ]))),
        },
        Arc::new(Mutex::new(None)),
        block_store.clone(),
        dag,
        deploy_store,
        Arc::new(Mutex::new(rejected)),
        RSpaceStateManager::new(history.exporter(), history.importer()),
        ingest,
        conf.clone(),
        None,
        None,
        Arc::new(|| Box::pin(async { Ok(()) })),
        block_tx,
        block_rx,
        state_tx,
        state_rx,
        true,
        false,
        F1r3flyEvents::new(),
        engine_cell.clone(),
        runtime.clone(),
        serving_node.casper.estimator.clone(),
        new_heartbeat_signal_ref(),
        None,
        None,
        None,
    ));

    let (mut from_joiner, mut from_bootstrap) = (0, 0);
    joiner.init().await.unwrap();
    let request = next_message(&transport, &mut from_joiner, &bootstrap_peer).await;
    bootstrap
        .handle(joiner_peer.clone(), request)
        .await
        .unwrap();
    let mut updated = next_message(&bootstrap_transport, &mut from_bootstrap, &joiner_peer).await;
    let mut newest = serving_node.genesis.clone();

    let attempts = if repeat_checkpoint { 4 } else { 3 };
    for attempt in 0..attempts {
        if !repeat_checkpoint || attempt == 0 {
            assert!(matches!(&updated, CasperMessage::ApprovedBlock(approved)
                if approved.candidate.block.block_hash == newest.block_hash));

            for number in 0..3 {
                let deploy = source_deploy_now(
                    format!("@777!({})", attempt * 3 + number),
                    None,
                    None,
                    Some(conf.shard_name.clone()),
                )
                .unwrap();
                newest = serving_node
                    .add_block_from_deploys(&[deploy])
                    .await
                    .unwrap();
            }
            serving_node
                .block_dag_storage
                .record_directly_finalized(newest.block_hash.clone(), 1.0, |_| async { Ok(()) })
                .await
                .unwrap();
            let dag = serving_node.block_dag_storage.get_representation().unwrap();
            assert_eq!(dag.last_finalized_block(), newest.block_hash);
            tokio::time::pause();
            tokio::time::advance(Duration::from_secs(11 * 60)).await;
            let swept: usize = (0..3)
                .map(|_| {
                    prune_history_once(
                        &dag,
                        &serving_node.block_store,
                        &serving_node.casper.runtime_manager,
                        &conf,
                        serving_node.casper.chain_parameters.max_parent_depth,
                    )
                    .unwrap()
                    .swept
                })
                .sum();
            assert!(swept > 0);
            tokio::time::resume();
        }

        let restore = tokio::spawn({
            let joiner = joiner.clone();
            let peer = bootstrap_peer.clone();
            let approved = updated.clone();
            async move { joiner.handle(peer, approved).await }
        });
        let chunk = loop {
            let request = next_message(&transport, &mut from_joiner, &bootstrap_peer).await;
            if matches!(request, CasperMessage::StoreItemsMessageRequest(_)) {
                break request;
            }
            assert!(matches!(
                request,
                CasperMessage::BlockRequest(_) | CasperMessage::ApprovedBlockRequest(_)
            ));
        };
        bootstrap.handle(joiner_peer.clone(), chunk).await.unwrap();
        let reply = next_message(&bootstrap_transport, &mut from_bootstrap, &joiner_peer).await;
        assert!(matches!(&reply, CasperMessage::StoreItemsPrunedResponse(_)));
        joiner.handle(bootstrap_peer.clone(), reply).await.unwrap();
        let result = tokio::time::timeout(Duration::from_secs(10), restore)
            .await
            .unwrap()
            .unwrap();
        if repeat_checkpoint && attempt == attempts - 1 {
            let error = result.unwrap_err().to_string();
            assert!(error.contains("restore failed 3 times"), "{error}");
            assert!(engine_cell.get().await.with_casper().is_none());
            return;
        }
        result.unwrap();

        let retry = loop {
            let request = next_message(&transport, &mut from_joiner, &bootstrap_peer).await;
            if matches!(request, CasperMessage::ApprovedBlockRequest(_)) {
                break request;
            }
            assert!(matches!(request, CasperMessage::BlockRequest(_)));
        };
        if !repeat_checkpoint {
            bootstrap.handle(joiner_peer.clone(), retry).await.unwrap();
            updated = next_message(&bootstrap_transport, &mut from_bootstrap, &joiner_peer).await;
        }
    }

    let newest_hash = newest.block_hash;
    let newest_root = Blake2b256Hash::from_bytes_prost(&newest.body.state.post_state_hash);
    assert!(matches!(&updated, CasperMessage::ApprovedBlock(approved)
        if approved.candidate.block.block_hash == newest_hash));
    assert!(!runtime.has_root(&newest_root).unwrap());

    let relay = async {
        loop {
            let request = wait_for_message(&transport, &mut from_joiner, &bootstrap_peer).await;
            assert!(
                matches!(
                    request,
                    CasperMessage::BlockRequest(_) | CasperMessage::StoreItemsMessageRequest(_)
                ),
                "unexpected request during restore: {request:?}"
            );
            bootstrap
                .handle(joiner_peer.clone(), request)
                .await
                .unwrap();
            let response =
                wait_for_message(&bootstrap_transport, &mut from_bootstrap, &joiner_peer).await;
            joiner
                .handle(bootstrap_peer.clone(), response)
                .await
                .unwrap();
        }
    };
    tokio::time::timeout(Duration::from_secs(90), async {
        tokio::select! {
            result = joiner.handle(bootstrap_peer.clone(), updated) => result.unwrap(),
            () = relay => unreachable!(),
        }
    })
    .await
    .expect("newer checkpoint restore did not finish");
    assert!(
        engine_cell.get().await.with_casper().is_some(),
        "joiner did not reach Running"
    );
    assert!(runtime.has_root(&newest_root).unwrap());
    assert_eq!(
        block_store
            .get_approved_block()
            .unwrap()
            .unwrap()
            .candidate
            .block
            .block_hash,
        newest_hash
    );
}
