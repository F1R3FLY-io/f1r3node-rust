use std::sync::{Arc, Mutex};
use std::time::Duration;

use block_storage::rust::dag::block_dag_key_value_storage::BlockDagKeyValueStorage;
use casper::rust::blocks::ingest::block_ingest::IngestHandle;
use casper::rust::engine::engine::Engine;
use casper::rust::engine::engine_cell::EngineCell;
use casper::rust::engine::initializing::Initializing;
use casper::rust::heartbeat_signal::new_heartbeat_signal_ref;
use casper::rust::protocol::{
    casper_message_from_proto, extract_packet_from_protocol, to_casper_message_proto,
};
use casper::rust::signing_record::SigningRecord;
use comm::rust::peer_node::PeerNode;
use comm::rust::rp::connect::{Connections, ConnectionsCell};
use comm::rust::test_instances::TransportLayerStub;
use models::rust::casper::protocol::casper_message::{
    ApprovedBlock, CasperMessage, FinalizedFloor,
};
use prost::bytes::Bytes;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::state::rspace_state_manager::RSpaceStateManager;
use tokio::sync::mpsc;

use super::setup::{peer_node, witnessed, TestFixture};
use crate::util::rholang::resources::mk_runtime_manager_with_history_at;

pub(super) async fn next_message(
    transport: &TransportLayerStub,
    cursor: &mut usize,
    recipient: &PeerNode,
) -> CasperMessage {
    tokio::time::timeout(
        Duration::from_secs(10),
        wait_for_message(transport, cursor, recipient),
    )
    .await
    .expect("peer did not send the next sync message")
}

pub(super) async fn wait_for_message(
    transport: &TransportLayerStub,
    cursor: &mut usize,
    recipient: &PeerNode,
) -> CasperMessage {
    let (peer, protocol) = loop {
        if let Some(request) = transport.get_request(*cursor) {
            break request;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    };
    *cursor += 1;
    assert_eq!(&peer, recipient);
    let packet = extract_packet_from_protocol(&protocol).unwrap();
    casper_message_from_proto(to_casper_message_proto(&packet).get().unwrap()).unwrap()
}

#[tokio::test]
async fn joiner_retries_a_pruned_checkpoint_and_completes_state_sync() {
    let bootstrap = TestFixture::new().await;
    let joiner = TestFixture::new().await;
    let _tracing = tracing::subscriber::set_default(
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::INFO)
            .with_test_writer()
            .finish(),
    );
    let joiner_peer = peer_node("joiner", 40401);
    let mut joiner_conf = joiner.rp_conf_ask.clone();
    joiner_conf.local = joiner_peer.clone();
    joiner_conf.bootstrap = Some(bootstrap.local.clone());

    bootstrap
        .block_store
        .put_block_message(&bootstrap.genesis)
        .unwrap();
    // The joiner holds the genesis it pins, from which it reads the shard's
    // rules before it judges an anchor.
    joiner
        .block_store
        .put_block_message(&bootstrap.genesis)
        .unwrap();
    let retained_root =
        Blake2b256Hash::from_bytes_prost(&bootstrap.genesis.body.state.post_state_hash);
    let mut stale_checkpoint = bootstrap.approved_block_candidate.clone();
    stale_checkpoint.block.body.state.block_number = 1;
    stale_checkpoint.block.body.state.post_state_hash = Bytes::from_static(&[0xA7; 32]);
    stale_checkpoint.block.header.parents_hash_list = vec![bootstrap.genesis.block_hash.clone()];
    stale_checkpoint.block.header.chain_id = bootstrap.genesis.block_hash.clone();
    stale_checkpoint.block.body.state.floor = Some(FinalizedFloor {
        floor_hash: bootstrap.genesis.block_hash.clone(),
        floor_number: 0,
        frontier_hash: bootstrap.genesis.block_hash.clone(),
        frontier_number: 0,
    });
    stale_checkpoint.block = bootstrap.validator_id.sign_block(&stale_checkpoint.block);
    let stale_proof = witnessed(&bootstrap.genesis, &stale_checkpoint.block);
    let stale_root =
        Blake2b256Hash::from_bytes_prost(&stale_checkpoint.block.body.state.post_state_hash);

    let mut empty_store = InMemoryStoreManager::new();
    let (runtime_manager, history) = mk_runtime_manager_with_history_at(&mut empty_store).await;
    let runtime_manager = Arc::new(runtime_manager);
    let state_manager = RSpaceStateManager::new(history.exporter(), history.importer());
    let dag = BlockDagKeyValueStorage::new(&mut empty_store)
        .await
        .unwrap();
    dag.record_genesis_hash(bootstrap.genesis.block_hash.clone())
        .unwrap();
    let (ingest, _ingest_ports) =
        IngestHandle::open(joiner.block_store.clone(), dag.clone()).unwrap();
    assert!(!runtime_manager.has_root(&retained_root).unwrap());

    let (blocks, block_rx) = mpsc::channel(50);
    let (state_chunks, state_rx) = mpsc::channel(50);
    let engine_cell = Arc::new(EngineCell::init());
    let initializing = Arc::new(Initializing::new(
        joiner.transport_layer.as_ref().clone(),
        joiner_conf,
        ConnectionsCell {
            peers: Arc::new(Mutex::new(Connections::from_vec(vec![bootstrap
                .local
                .clone()]))),
        },
        joiner.last_approved_block.clone(),
        joiner.block_store.clone(),
        dag,
        joiner.deploy_storage.clone(),
        joiner.rejected_deploy_buffer.clone(),
        state_manager,
        ingest,
        joiner.casper_shard_conf.clone(),
        None,
        None,
        Arc::new(|| Box::pin(async { Ok(()) })),
        blocks,
        block_rx,
        state_chunks,
        state_rx,
        true,
        false,
        joiner.event_publisher.clone(),
        engine_cell.clone(),
        runtime_manager.clone(),
        joiner.estimator.clone(),
        new_heartbeat_signal_ref(),
        None,
        None,
        None,
    ));

    let mut from_joiner = 0;
    let mut from_bootstrap = 0;
    initializing.init().await.unwrap();
    assert!(matches!(
        next_message(&joiner.transport_layer, &mut from_joiner, &bootstrap.local).await,
        CasperMessage::ApprovedBlockRequest(_)
    ));
    bootstrap
        .engine
        .handle_approved_block_request(joiner_peer.clone(), ApprovedBlock {
            candidate: stale_checkpoint,
            sigs: Vec::new(),
            anchor_proof: Some(stale_proof),
        })
        .await
        .unwrap();
    let first_approved = next_message(
        &bootstrap.transport_layer,
        &mut from_bootstrap,
        &joiner_peer,
    )
    .await;
    let first_restore = tokio::spawn({
        let initializing = initializing.clone();
        let peer = bootstrap.local.clone();
        async move { initializing.handle(peer, first_approved).await }
    });

    let stale_request = loop {
        let message =
            next_message(&joiner.transport_layer, &mut from_joiner, &bootstrap.local).await;
        match message {
            CasperMessage::StoreItemsMessageRequest(ref request) => {
                assert_eq!(request.start_path, vec![(stale_root.clone(), None)]);
                break message;
            }
            CasperMessage::BlockRequest(_) => {}
            other => panic!("expected an initial sync request, got {other:?}"),
        }
    };
    bootstrap
        .engine
        .handle(joiner_peer.clone(), stale_request)
        .await
        .unwrap();
    let pruned = next_message(
        &bootstrap.transport_layer,
        &mut from_bootstrap,
        &joiner_peer,
    )
    .await;
    assert!(matches!(
        &pruned,
        CasperMessage::StoreItemsPrunedResponse(reply)
            if reply.start_path == vec![(stale_root.clone(), None)]
    ));
    initializing
        .handle(bootstrap.local.clone(), pruned)
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(10), first_restore)
        .await
        .expect("pruned reply did not end the first restore")
        .unwrap()
        .unwrap();
    assert!(!runtime_manager.has_root(&stale_root).unwrap());

    let retry = loop {
        let message =
            next_message(&joiner.transport_layer, &mut from_joiner, &bootstrap.local).await;
        match message {
            CasperMessage::ApprovedBlockRequest(ref request) if request.trim_state => {
                break message
            }
            CasperMessage::BlockRequest(_) => {}
            other => panic!("expected the approved checkpoint retry, got {other:?}"),
        }
    };
    bootstrap
        .engine
        .handle(joiner_peer.clone(), retry)
        .await
        .unwrap();
    let fresh_approved = next_message(
        &bootstrap.transport_layer,
        &mut from_bootstrap,
        &joiner_peer,
    )
    .await;
    assert!(matches!(
        &fresh_approved,
        CasperMessage::ApprovedBlock(approved)
            if approved.candidate.block.block_hash == bootstrap.genesis.block_hash
    ));

    let restore = initializing.handle(bootstrap.local.clone(), fresh_approved);
    let relay = async {
        loop {
            let request =
                wait_for_message(&joiner.transport_layer, &mut from_joiner, &bootstrap.local).await;
            assert!(
                matches!(
                    request,
                    CasperMessage::BlockRequest(_) | CasperMessage::StoreItemsMessageRequest(_)
                ),
                "unexpected request during the second restore: {request:?}"
            );
            bootstrap
                .engine
                .handle(joiner_peer.clone(), request)
                .await
                .unwrap();
            let response = wait_for_message(
                &bootstrap.transport_layer,
                &mut from_bootstrap,
                &joiner_peer,
            )
            .await;
            initializing
                .handle(bootstrap.local.clone(), response)
                .await
                .unwrap();
        }
    };
    tokio::time::timeout(Duration::from_secs(90), async {
        tokio::select! {
            result = restore => result.unwrap(),
            () = relay => unreachable!(),
        }
    })
    .await
    .expect("the replacement checkpoint did not finish syncing");

    assert!(
        engine_cell.get().await.with_casper().is_some(),
        "joiner did not reach Running"
    );
    assert!(runtime_manager.has_root(&retained_root).unwrap());
    let saved = joiner.block_store.get_approved_block().unwrap().unwrap();
    assert_eq!(
        saved.candidate.block.block_hash,
        bootstrap.genesis.block_hash
    );
}

/// `bootstrap`'s block on its genesis carrying no deploys, so its state is
/// genesis's, signed by its validator and served as an anchor with its proof.
fn block_on_genesis(bootstrap: &TestFixture) -> ApprovedBlock {
    let genesis = &bootstrap.genesis;
    let mut candidate = bootstrap.approved_block_candidate.clone();
    candidate.block.body.deploys.clear();
    candidate.block.body.system_deploys.clear();
    candidate.block.body.rejected_deploys.clear();
    candidate.block.body.state.pre_state_hash = genesis.body.state.post_state_hash.clone();
    candidate.block.body.state.block_number = 1;
    candidate.block.header.parents_hash_list = vec![genesis.block_hash.clone()];
    candidate.block.header.chain_id = genesis.block_hash.clone();
    candidate.block.body.state.floor = Some(FinalizedFloor {
        floor_hash: genesis.block_hash.clone(),
        floor_number: 0,
        frontier_hash: genesis.block_hash.clone(),
        frontier_number: 0,
    });
    candidate.block = bootstrap.validator_id.sign_block(&candidate.block);
    let anchor_proof = witnessed(genesis, &candidate.block);
    ApprovedBlock {
        candidate,
        sigs: Vec::new(),
        anchor_proof: Some(anchor_proof),
    }
}

/// Restores `anchor` from `bootstrap` onto `joiner` as its validator with
/// `signing_record`, relaying every request to `bootstrap` until the joiner
/// runs.
async fn restore_as_validator(
    bootstrap: &TestFixture,
    joiner: &TestFixture,
    anchor: ApprovedBlock,
    signing_record: Arc<SigningRecord>,
) {
    let joiner_peer = peer_node("joiner", 40401);
    let mut joiner_conf = joiner.rp_conf_ask.clone();
    joiner_conf.local = joiner_peer.clone();
    joiner_conf.bootstrap = Some(bootstrap.local.clone());
    bootstrap
        .block_store
        .put_block_message(&bootstrap.genesis)
        .unwrap();
    bootstrap
        .block_store
        .put_block_message(&anchor.candidate.block)
        .unwrap();

    let mut empty_store = InMemoryStoreManager::new();
    let (runtime_manager, history) = mk_runtime_manager_with_history_at(&mut empty_store).await;
    let state_manager = RSpaceStateManager::new(history.exporter(), history.importer());
    let dag = BlockDagKeyValueStorage::new(&mut empty_store)
        .await
        .unwrap();
    dag.record_genesis_hash(bootstrap.genesis.block_hash.clone())
        .unwrap();
    let (ingest, _ingest_ports) =
        IngestHandle::open(joiner.block_store.clone(), dag.clone()).unwrap();
    let (blocks, block_rx) = mpsc::channel(50);
    let (state_chunks, state_rx) = mpsc::channel(50);
    let engine_cell = Arc::new(EngineCell::init());
    let initializing = Arc::new(Initializing::new(
        joiner.transport_layer.as_ref().clone(),
        joiner_conf,
        ConnectionsCell {
            peers: Arc::new(Mutex::new(Connections::from_vec(vec![bootstrap
                .local
                .clone()]))),
        },
        joiner.last_approved_block.clone(),
        joiner.block_store.clone(),
        dag,
        joiner.deploy_storage.clone(),
        joiner.rejected_deploy_buffer.clone(),
        state_manager,
        ingest,
        joiner.casper_shard_conf.clone(),
        Some(joiner.validator_id.clone()),
        Some(signing_record),
        Arc::new(|| Box::pin(async { Ok(()) })),
        blocks,
        block_rx,
        state_chunks,
        state_rx,
        true,
        false,
        joiner.event_publisher.clone(),
        engine_cell.clone(),
        Arc::new(runtime_manager),
        joiner.estimator.clone(),
        new_heartbeat_signal_ref(),
        None,
        None,
        None,
    ));

    let mut from_joiner = 0;
    let mut from_bootstrap = 0;
    initializing.init().await.unwrap();
    assert!(matches!(
        next_message(&joiner.transport_layer, &mut from_joiner, &bootstrap.local).await,
        CasperMessage::ApprovedBlockRequest(_)
    ));
    let restore = initializing.handle(
        bootstrap.local.clone(),
        CasperMessage::ApprovedBlock(anchor),
    );
    let relay = async {
        loop {
            let request =
                wait_for_message(&joiner.transport_layer, &mut from_joiner, &bootstrap.local).await;
            bootstrap
                .engine
                .handle(joiner_peer.clone(), request)
                .await
                .unwrap();
            let response = wait_for_message(
                &bootstrap.transport_layer,
                &mut from_bootstrap,
                &joiner_peer,
            )
            .await;
            initializing
                .handle(bootstrap.local.clone(), response)
                .await
                .unwrap();
        }
    };
    tokio::time::timeout(Duration::from_secs(90), async {
        tokio::select! {
            result = restore => result.unwrap(),
            () = relay => unreachable!(),
        }
    })
    .await
    .expect("the restore finishes");
    assert!(
        engine_cell.get().await.with_casper().is_some(),
        "the joiner runs"
    );
}

/// A validator restoring a block past genesis with a signing record that
/// names nothing of the chain cannot know which of its blocks it signed last:
/// it records a recovery from that anchor before the restored chain is
/// visible, under an id no other restore uses.
#[tokio::test]
async fn a_validator_restoring_past_genesis_with_no_record_of_the_chain_starts_a_fresh_recovery() {
    let mut ids = Vec::new();
    for _ in 0..2 {
        let bootstrap = TestFixture::new().await;
        let joiner = TestFixture::new().await;
        let directory = tempfile::tempdir().expect("temporary directory");
        let record = Arc::new(
            SigningRecord::open(
                &directory.path().join("record"),
                &joiner.validator_id.public_key.bytes,
            )
            .expect("record"),
        );
        let anchor = block_on_genesis(&bootstrap);
        let anchor_hash = anchor.candidate.block.block_hash.clone();

        restore_as_validator(&bootstrap, &joiner, anchor, record).await;
        let state = joiner
            .block_store
            .get_recovery_state()
            .expect("store")
            .expect("a restore past genesis with no record of the chain starts a recovery");
        assert_eq!(state.anchor_hash, anchor_hash);
        ids.push(state.recovery_id);
    }
    assert_ne!(ids[0], ids[1], "each restore starts its own recovery");
}

/// A validator that restores past genesis again before its recovery forms
/// keeps that recovery: peers' commitments name its id, and a peer makes no
/// new commitment to a validator while it restates a live one.
#[tokio::test]
async fn a_second_restore_while_recovering_keeps_the_recovery() {
    let bootstrap = TestFixture::new().await;
    let joiner = TestFixture::new().await;
    let directory = tempfile::tempdir().expect("temporary directory");
    let record = Arc::new(
        SigningRecord::open(
            &directory.path().join("record"),
            &joiner.validator_id.public_key.bytes,
        )
        .expect("record"),
    );

    restore_as_validator(
        &bootstrap,
        &joiner,
        block_on_genesis(&bootstrap),
        record.clone(),
    )
    .await;
    let first = joiner
        .block_store
        .get_recovery_state()
        .expect("store")
        .expect("the first restore starts a recovery");

    joiner.transport_layer.reset();
    bootstrap.transport_layer.reset();
    *joiner.last_approved_block.lock().unwrap() = None;
    restore_as_validator(&bootstrap, &joiner, block_on_genesis(&bootstrap), record).await;
    let second = joiner
        .block_store
        .get_recovery_state()
        .expect("store")
        .expect("the second restore leaves a recovery");

    assert_eq!(
        second.recovery_id, first.recovery_id,
        "a restore while recovering keeps the recovery its peers commit to"
    );
}
