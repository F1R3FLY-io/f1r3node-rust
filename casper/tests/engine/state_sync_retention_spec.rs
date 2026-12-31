use std::sync::{Arc, Mutex};
use std::time::Duration;

use block_storage::rust::dag::block_dag_key_value_storage::{BlockDagKeyValueStorage, InsertMode};
use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use casper::rust::blocks::ingest::block_ingest::IngestHandle;
use casper::rust::engine::engine::Engine;
use casper::rust::engine::engine_cell::EngineCell;
use casper::rust::engine::initializing::Initializing;
use casper::rust::engine::running::Running;
use casper::rust::heartbeat_signal::new_heartbeat_signal_ref;
use casper::rust::protocol::extract_packet_from_protocol;
use casper::rust::util::construct_deploy::source_deploy_now;
use casper::rust::util::rspace_history_gc::prune_history_once;
use comm::rust::rp::connect::{Connections, ConnectionsCell};
use comm::rust::test_instances::{create_rp_conf_ask, TransportLayerStub};
use models::rust::casper::protocol::casper_message::{
    ApprovedBlock, ApprovedBlockCandidate, ApprovedBlockRequest, CasperMessage,
    StoreItemsMessageRequest,
};
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::history::instances::radix_history::RadixHistory;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::state::rspace_state_manager::RSpaceStateManager;
use shared::rust::shared::f1r3fly_events::F1r3flyEvents;
use tokio::sync::mpsc;

use super::setup::{peer_node, TestFixture};
use super::state_sync_pruned_root_spec::{next_message, wait_for_message};
use crate::helper::test_node::{ShardOverrides, TestNode};
use crate::util::genesis_builder::GenesisBuilder;
use crate::util::rholang::resources::{
    key_value_deploy_storage_from_dyn, key_value_rejected_deploy_buffer_from_dyn,
    mk_runtime_manager_with_history_at,
};

#[tokio::test]
async fn advertised_checkpoint_survives_history_pruning_while_chunks_are_served() {
    check_checkpoint_retention(false).await;
}

#[tokio::test]
async fn advertised_checkpoint_survives_history_pruning_while_descendant_chunks_are_served() {
    check_checkpoint_retention(true).await;
}

async fn check_checkpoint_retention(serve_descendants: bool) {
    let fixture = TestFixture::with_own_rspace().await;
    let peer = peer_node("joiner", 40401);
    let genesis = &fixture.genesis;
    fixture.block_store.put_block_message(genesis).unwrap();
    let root = Blake2b256Hash::from_bytes_prost(&genesis.body.state.post_state_hash);
    let mut casper = fixture.casper.clone();
    casper.shard_conf.enable_history_pruning = true;
    casper.chain.max_parent_depth = 1;
    casper.shard_conf.mergeable_channels_gc_depth_buffer = 0;
    let conf = casper.shard_conf.clone();
    let bootstrap = Running::new(
        fixture.ingest.clone(),
        Arc::new(casper),
        ApprovedBlock {
            candidate: fixture.approved_block_candidate.clone(),
            sigs: Vec::new(),
            anchor_proof: None,
        },
        Arc::new(|| Box::pin(async { Ok(()) })),
        false,
        fixture.transport_layer.clone(),
        fixture.rp_conf_ask.clone(),
        None,
    );
    tokio::time::pause();

    let approved_request = || {
        CasperMessage::ApprovedBlockRequest(ApprovedBlockRequest {
            identifier: String::new(),
            trim_state: true,
        })
    };
    let chunk_request = |start: &Blake2b256Hash| {
        CasperMessage::StoreItemsMessageRequest(StoreItemsMessageRequest {
            start_path: vec![(start.clone(), None)],
            skip: 0,
            take: 750,
            max_bytes: 0,
            ..Default::default()
        })
    };
    let sent_packet_type = || {
        let response = fixture.transport_layer.pop_request().unwrap();
        assert_eq!(response.peer, peer);
        extract_packet_from_protocol(&response.msg).unwrap().type_id
    };

    bootstrap
        .handle(peer.clone(), approved_request())
        .await
        .unwrap();
    assert_eq!(sent_packet_type(), "ApprovedBlock");

    let start = if serve_descendants {
        bootstrap
            .handle(peer.clone(), chunk_request(&root))
            .await
            .unwrap();
        let response = fixture.transport_layer.pop_request().unwrap();
        assert_eq!(response.peer, peer);
        let packet = extract_packet_from_protocol(&response.msg).unwrap();
        let message = casper::rust::protocol::casper_message_from_proto(
            casper::rust::protocol::to_casper_message_proto(&packet)
                .get()
                .unwrap(),
        )
        .unwrap();
        let CasperMessage::StoreItemsMessage(chunk) = message else {
            panic!("expected a state chunk, got {message:?}");
        };
        chunk
            .history_items
            .into_iter()
            .map(|(hash, _)| hash)
            .find(|hash| hash != &root)
            .expect("the checkpoint page must contain a descendant")
    } else {
        root.clone()
    };

    let mut current = genesis.clone();
    current.body.state.block_number = 100;
    let empty_root = RadixHistory::empty_root_node_hash().bytes();
    current.body.state.pre_state_hash = empty_root.clone().into();
    current.body.state.post_state_hash = empty_root.into();
    current.header.parents_hash_list = vec![genesis.block_hash.clone()];
    let current = fixture.validator_id.sign_block(&current);
    fixture.block_store.put_block_message(&current).unwrap();
    let dag = fixture
        .block_dag_storage
        .insert(&current, InsertMode::Approved)
        .unwrap();
    assert_eq!(dag.last_finalized_block(), current.block_hash);
    let prune = || {
        prune_history_once(
            &dag,
            &fixture.block_store,
            &fixture.runtime_manager,
            &conf,
            1,
        )
        .unwrap()
    };

    tokio::time::advance(Duration::from_secs(9 * 60)).await;
    for _ in 0..3 {
        prune();
    }
    bootstrap
        .handle(peer.clone(), chunk_request(&start))
        .await
        .unwrap();
    assert_eq!(sent_packet_type(), "StoreItemsMessage");

    tokio::time::advance(Duration::from_secs(9 * 60)).await;
    prune();
    bootstrap
        .handle(peer.clone(), chunk_request(&start))
        .await
        .unwrap();
    assert_eq!(sent_packet_type(), "StoreItemsMessage");

    for _ in 0..11 {
        tokio::time::advance(Duration::from_secs(9 * 60)).await;
        bootstrap
            .handle(peer.clone(), chunk_request(&start))
            .await
            .unwrap();
        assert_eq!(sent_packet_type(), "StoreItemsMessage");
    }
    tokio::time::advance(Duration::from_secs(4 * 60)).await;
    assert!(prune().swept > 0);
    bootstrap
        .handle(peer.clone(), chunk_request(&start))
        .await
        .unwrap();
    assert_eq!(sent_packet_type(), "StoreItemsPrunedResponse");
    bootstrap
        .handle(peer.clone(), approved_request())
        .await
        .unwrap();
    assert_eq!(sent_packet_type(), "NoApprovedBlockAvailable");
}

#[tokio::test]
async fn joiner_reaches_running_on_a_newer_checkpoint_after_history_pruning() {
    let mut params = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
    params.2.proof_of_stake.max_parent_depth = 1;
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
    let max_parent_depth = serving_node.casper.chain_parameters.max_parent_depth;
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
    let joiner_dag = dag.clone();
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
    let old = next_message(&bootstrap_transport, &mut from_bootstrap, &joiner_peer).await;
    assert!(matches!(&old, CasperMessage::ApprovedBlock(approved)
        if approved.candidate.block.block_hash == serving_node.genesis.block_hash));

    let mut newest = serving_node.genesis.clone();
    for number in 0..3 {
        let deploy = source_deploy_now(
            format!("@777!({number})"),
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
    let newest_hash = newest.block_hash.clone();
    let newest_root = Blake2b256Hash::from_bytes_prost(&newest.body.state.post_state_hash);
    serving_node
        .block_dag_storage
        .record_directly_finalized(newest_hash.clone(), 1.0, |_| async { Ok(()) })
        .await
        .unwrap();
    let latest_dag = serving_node.block_dag_storage.get_representation().unwrap();
    assert_eq!(latest_dag.last_finalized_block(), newest_hash);
    assert!(!runtime.has_root(&newest_root).unwrap());

    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(11 * 60)).await;
    let first_attempt = tokio::spawn({
        let joiner = joiner.clone();
        let peer = bootstrap_peer.clone();
        async move { joiner.handle(peer, old).await }
    });
    let old_chunk = loop {
        let request = next_message(&transport, &mut from_joiner, &bootstrap_peer).await;
        if matches!(request, CasperMessage::StoreItemsMessageRequest(_)) {
            break request;
        }
        assert!(matches!(
            request,
            CasperMessage::BlockRequest(_) | CasperMessage::ApprovedBlockRequest(_)
        ));
    };

    let retention_floor =
        conf.state_retention_floor(newest.body.state.block_number, max_parent_depth);
    assert!(retention_floor > 0);
    let mut swept = 0;
    for _ in 0..3 {
        swept += prune_history_once(
            &latest_dag,
            &serving_node.block_store,
            &serving_node.casper.runtime_manager,
            &conf,
            max_parent_depth,
        )
        .unwrap()
        .swept;
    }
    assert!(swept > 0);
    bootstrap
        .handle(joiner_peer.clone(), old_chunk)
        .await
        .unwrap();
    let pruned = next_message(&bootstrap_transport, &mut from_bootstrap, &joiner_peer).await;
    assert!(
        matches!(&pruned, CasperMessage::StoreItemsPrunedResponse(reply)
        if reply.retention_floor == retention_floor)
    );
    joiner.handle(bootstrap_peer.clone(), pruned).await.unwrap();
    tokio::time::timeout(Duration::from_secs(10), first_attempt)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    tokio::time::resume();

    let retry = loop {
        let request = next_message(&transport, &mut from_joiner, &bootstrap_peer).await;
        if matches!(request, CasperMessage::ApprovedBlockRequest(_)) {
            break request;
        }
        assert!(matches!(request, CasperMessage::BlockRequest(_)));
    };
    bootstrap.handle(joiner_peer.clone(), retry).await.unwrap();
    let updated = next_message(&bootstrap_transport, &mut from_bootstrap, &joiner_peer).await;
    assert!(matches!(&updated, CasperMessage::ApprovedBlock(approved)
        if approved.candidate.block.block_hash == newest_hash));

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
    let restored_pass = prune_history_once(
        &joiner_dag.get_representation().unwrap(),
        &block_store,
        &runtime,
        &conf,
        max_parent_depth,
    )
    .unwrap();
    assert!(restored_pass.marked > 0);
    assert_eq!(
        restored_pass.missing_nodes, 0,
        "the restored joiner must hold every trie node its retention roots reach"
    );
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
