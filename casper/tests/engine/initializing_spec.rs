// See casper/src/test/scala/coop/rchain/casper/engine/InitializingSpec.scala

use std::collections::HashSet;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use block_storage::rust::dag::block_dag_key_value_storage::BlockDagKeyValueStorage;
use casper::rust::engine::block_approver_protocol::GenesisInputs;
use casper::rust::engine::engine::transition_to_initializing;
use casper::rust::engine::engine_cell::EngineCell;
use casper::rust::engine::initializing::Initializing;
use casper::rust::engine::lfs_tuple_space_requester;
use casper::rust::errors::CasperError;
use casper::rust::signing_record::SigningRecord;
use comm::rust::peer_node::PeerNode;
use comm::rust::rp::protocol_helper::packet_with_content;
use comm::rust::test_instances::TransportLayerStub;
use crypto::rust::hash::blake2b256::Blake2b256;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use models::casper::Signature;
use models::routing::protocol::Message as ProtocolMessage;
use models::rust::casper::protocol::casper_message::{
    ApprovedBlock, ApprovedBlockRequest, BlockMessage, BlockRequest, CasperMessage,
    StoreItemsMessage, StoreItemsMessageRequest,
};
use prost::bytes::Bytes;
use prost::Message;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::state::exporters::rspace_exporter_items::RSpaceExporterItems;
use rspace_plus_plus::rspace::state::instances::rspace_exporter_store::RSpaceExporterStore;
use rspace_plus_plus::rspace::state::rspace_exporter::RSpaceExporter;
use shared::rust::ByteVector;
use tokio::sync::mpsc;

use crate::engine::setup::TestFixture;

struct InitializingSpec;

impl InitializingSpec {
    fn before_each(fixture: &TestFixture) {
        fixture
            .transport_layer
            .set_responses(|_peer, _protocol| Ok(()));
    }

    fn after_each(fixture: &TestFixture) { fixture.transport_layer.reset(); }
    async fn make_transition_to_running_once_approved_block_received() -> (
        Arc<Initializing<TransportLayerStub>>,
        BlockMessage,
        PeerNode,
    ) {
        let _event_bus = shared::rust::shared::f1r3fly_events::F1r3flyEvents::new();

        let fixture = TestFixture::new().await;

        Self::before_each(&fixture);

        let the_init = Arc::new(|| {
            Box::pin(async { Ok(()) })
                as Pin<Box<dyn Future<Output = Result<(), CasperError>> + Send>>
        });

        let engine_cell = Arc::new(EngineCell::init());

        // interval and duration don't really matter since we don't require and signs from validators
        let initializing_engine =
            create_initializing_engine(&fixture, the_init, engine_cell.clone())
                .await
                .expect("Failed to create Initializing engine");

        let genesis = &fixture.genesis;
        let approved_block_candidate = fixture.approved_block_candidate.clone();
        let validator_sk = &fixture.validator_sk;
        let validator_pk = &fixture.validator_pk;

        let approved_block = {
            let candidate_proto = approved_block_candidate.clone().to_proto();
            let candidate_bytes = {
                let mut buf = Vec::new();
                Message::encode(&candidate_proto, &mut buf).expect("Failed to encode candidate");
                buf
            };
            let candidate_hash = Blake2b256::hash(candidate_bytes);
            let signature_bytes = Secp256k1.sign(&candidate_hash, &validator_sk.bytes);

            ApprovedBlock {
                candidate: approved_block_candidate,
                sigs: vec![Signature {
                    public_key: validator_pk.bytes.clone(),
                    algorithm: "secp256k1".to_string(),
                    sig: signature_bytes.into(),
                }],
                anchor_proof: None,
            }
        };

        // Get exporter for genesis block
        // Note: Instead of default exported, we should use RSpaceExporterItems::get_history_and_data
        //let _genesis_exporter = &fixture.exporter;

        let chunk_size = lfs_tuple_space_requester::PAGE_SIZE;

        #[allow(clippy::type_complexity)]
        fn genesis_export(
            genesis_exporter: Arc<dyn RSpaceExporter>,
            start_path: Vec<(Blake2b256Hash, Option<u8>)>,
            exporter_params: &crate::engine::setup::ExporterParams,
        ) -> Result<
            (
                Vec<(Blake2b256Hash, ByteVector)>,
                Vec<(Blake2b256Hash, ByteVector)>,
                Vec<(Blake2b256Hash, Option<u8>)>,
            ),
            String,
        > {
            let (history_store_items, data_store_items) =
                RSpaceExporterItems::get_history_and_data(
                    genesis_exporter,
                    start_path,
                    exporter_params.skip,
                    exporter_params.take,
                )
                .map_err(|e| e.to_string())?;
            Ok((
                history_store_items.items,
                data_store_items.items,
                history_store_items.last_path,
            ))
        }

        let post_state_hash_bs = &approved_block.candidate.block.body.state.post_state_hash;
        let post_state_hash = Blake2b256Hash::from_bytes_prost(post_state_hash_bs);
        let start_path1 = vec![(post_state_hash, None::<u8>)];

        let rspace_store = &fixture.rspace_store;
        let genesis_exporter_impl =
            RSpaceExporterStore::create(rspace_store.history.clone(), rspace_store.cold.clone());
        let genesis_exporter_arc = Arc::new(genesis_exporter_impl);

        // Build all StoreItems requests/responses dynamically until exporter indicates completion.
        // The number of chunks can change when genesis tuplespace shape changes.
        let mut store_request_messages = Vec::new();
        let mut store_response_messages = Vec::new();
        let mut next_start_path = start_path1.clone();
        let mut seen_paths = HashSet::new();

        loop {
            if !seen_paths.insert(next_start_path.clone()) {
                break;
            }

            let request = StoreItemsMessageRequest {
                start_path: next_start_path.clone(),
                skip: 0,
                take: chunk_size,
                max_bytes: 0,
                accepts_deferred: true,
                ..Default::default()
            };

            let (history_items, data_items, last_path) = genesis_export(
                genesis_exporter_arc.clone(),
                next_start_path.clone(),
                &fixture.exporter_params,
            )
            .expect("Failed to export history and data items");

            let response = StoreItemsMessage {
                start_path: next_start_path.clone(),
                last_path: last_path.clone(),
                history_items: history_items
                    .into_iter()
                    .map(|(hash, bytes)| (hash, Bytes::from(bytes)))
                    .collect(),
                data_items: data_items
                    .into_iter()
                    .map(|(hash, bytes)| (hash, Bytes::from(bytes)))
                    .collect(),
                page_take: 0,
                ..Default::default()
            };

            store_request_messages.push(request);
            store_response_messages.push(response);

            if last_path.len() <= 1 || last_path == next_start_path {
                break;
            }
            next_start_path = last_path;

            assert!(
                store_request_messages.len() < 1024,
                "Too many tuple-space chunks while preparing initializing_spec test"
            );
        }

        // Block request message
        let block_request_message = BlockRequest {
            hash: genesis.block_hash.clone(),
        };

        // Send two response messages to signal the end
        // Scala equivalent: stateResponseQueue.enqueue1(storeResponseMessage1) *>
        //                   stateResponseQueue.enqueue1(storeResponseMessage2) *>
        //                   blockResponseQueue.enqueue1(genesis)
        // IMPORTANT: Write directly to channels (NOT through handle()) like Scala test does
        let tuple_space_tx = initializing_engine
            .tuple_space_tx
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .clone();
        let block_message_tx = initializing_engine
            .block_message_tx
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .clone();
        let store_msgs_clone = store_response_messages.clone();
        let genesis_clone = genesis.clone();

        let enqueue_responses = async move {
            // Write directly to tuple space channel (equivalent to stateResponseQueue.enqueue1)
            for store_msg in store_msgs_clone {
                tuple_space_tx
                    .send(store_msg)
                    .await
                    .expect("Failed to enqueue tuple space response");
            }
            // Write directly to block message channel (equivalent to blockResponseQueue.enqueue1)
            block_message_tx
                .send(genesis_clone)
                .await
                .expect("Failed to enqueue block response");
        };

        let local_for_expected = fixture.local.clone();
        let mut expected_requests: Vec<_> = store_request_messages
            .iter()
            .map(|request| {
                packet_with_content(
                    &local_for_expected,
                    &fixture.network_id,
                    Bytes::new(),
                    request.clone().to_proto(),
                )
            })
            .collect();
        expected_requests.push(packet_with_content(
            &local_for_expected,
            &fixture.network_id,
            Bytes::new(),
            block_request_message.to_proto(),
        ));
        expected_requests.push(packet_with_content(
            &local_for_expected,
            &fixture.network_id,
            Bytes::new(),
            models::casper::ForkChoiceTipRequestProto::default(),
        ));
        let test = async {
            engine_cell.set(initializing_engine.clone()).await;

            let enqueue_responses_with_delay = async move {
                tokio::time::sleep(tokio::time::Duration::from_secs(5)).await;
                enqueue_responses.await;
            };

            let approved_block_clone = approved_block.clone();
            let local_for_handle = fixture.local.clone();
            // Handle approved block (it's blocking until responses are received)
            let handle_fut = async {
                let engine = engine_cell.get().await;
                engine
                    .handle(
                        local_for_handle,
                        CasperMessage::ApprovedBlock(approved_block_clone),
                    )
                    .await
                    .expect("Failed to handle approved block");
            };
            let _ = tokio::join!(enqueue_responses_with_delay, handle_fut);

            let engine = engine_cell.get().await;

            let casper_defined = engine.with_casper().is_some();
            assert!(
                casper_defined,
                "Casper should be defined after handling approved block"
            );

            let block_option = fixture
                .block_store
                .get(&genesis.block_hash)
                .expect("Failed to get block from store");
            assert!(block_option.is_some(), "Block should be defined in store");
            assert_eq!(block_option.as_ref(), Some(genesis));

            let handler_internal = engine_cell.get().await;

            // We use with_casper().is_some() as a proxy: Running engines have casper, Initializing engines return None.
            // This is functionally equivalent since after transition_to_running(), only Running engines should be in the cell.
            assert!(
                handler_internal.with_casper().is_some(),
                "Engine should be Running (checked via casper presence)"
            );

            let requests = fixture.transport_layer.get_all_requests();
            // Assert requested messages for the state and fork choice tip
            assert_eq!(
                requests.len(),
                expected_requests.len(),
                "Transport layer should have received expected number of requests"
            );

            // Note: Since Protocol doesn't implement Hash/Eq, we compare packet contents like in original Scala code
            // which compares `_.msg.message.packet.get.content`, not the entire Protocol objects
            let request_packet_contents: HashSet<_> = requests
                .iter()
                .filter_map(|r| match &r.msg.message {
                    Some(ProtocolMessage::Packet(packet)) => Some(&packet.content),
                    _ => None,
                })
                .collect();
            let expected_packet_contents: HashSet<_> = expected_requests
                .iter()
                .filter_map(|protocol| match &protocol.message {
                    Some(ProtocolMessage::Packet(packet)) => Some(&packet.content),
                    _ => None,
                })
                .collect();
            assert_eq!(
                request_packet_contents, expected_packet_contents,
                "Request packet contents should match expected packet contents (order doesn't matter)"
            );

            fixture.transport_layer.reset();

            let last_approved_block_o = fixture.last_approved_block.lock().unwrap().clone();
            assert!(last_approved_block_o.is_some());

            {
                let engine = engine_cell.get().await;
                engine
                    .handle(
                        fixture.local.clone(),
                        CasperMessage::ApprovedBlockRequest(ApprovedBlockRequest {
                            identifier: "test".to_string(),
                            trim_state: false,
                        }),
                    )
                    .await
                    .expect("Failed to handle approved block request");
            };

            let requests_after = fixture.transport_layer.get_all_requests();
            let approved_block_bytes =
                prost::bytes::Bytes::from(approved_block.clone().to_proto().encode_to_vec());
            let found_approved_block = requests_after.iter().any(|r| match &r.msg.message {
                Some(ProtocolMessage::Packet(packet)) => packet.content == approved_block_bytes,
                _ => false,
            });
            assert!(
                found_approved_block,
                "Expected to find approved block in transport layer requests"
            );
        };

        test.await;

        Self::after_each(&fixture);
        (
            initializing_engine,
            fixture.genesis.clone(),
            fixture.local.clone(),
        )
    }
}

// Creates an Initializing engine using TestFixture's shared stores and managers.
// This matches Scala's approach where InitializingSpec extends Setup and uses
// implicit vals from the Setup trait (blockStore, blockDagStorage, runtimeManager, etc.).
//
// CRITICAL: Using fixture's stores ensures genesis data exported from fixture.rspace_store
// is imported into the SAME rspace_store instance, preventing storage isolation bugs.
#[allow(clippy::type_complexity)]
async fn create_initializing_engine(
    fixture: &TestFixture,
    the_init: Arc<
        dyn Fn() -> Pin<Box<dyn Future<Output = Result<(), CasperError>> + Send>> + Send + Sync,
    >,
    engine_cell: Arc<EngineCell>,
) -> Result<Arc<Initializing<TransportLayerStub>>, String> {
    create_initializing_engine_with_dag(
        fixture,
        the_init,
        engine_cell,
        fixture.block_dag_storage.clone(),
        None,
        None,
    )
    .await
}

/// An Initializing engine over an empty DAG: a node holding no chain of its
/// own, and the genesis inputs `genesis_inputs` if any.
async fn engine_on_an_empty_dag(
    fixture: &TestFixture,
    genesis_inputs: Option<GenesisInputs>,
) -> Arc<Initializing<TransportLayerStub>> {
    use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;

    let dag_storage = BlockDagKeyValueStorage::new(&mut InMemoryStoreManager::new())
        .await
        .expect("empty DAG storage");
    let the_init = Arc::new(|| {
        Box::pin(async { Ok(()) }) as Pin<Box<dyn Future<Output = Result<(), CasperError>> + Send>>
    });
    create_initializing_engine_with_dag(
        fixture,
        the_init,
        Arc::new(EngineCell::init()),
        dag_storage,
        None,
        genesis_inputs,
    )
    .await
    .expect("Failed to create Initializing engine")
}

#[allow(clippy::type_complexity)]
async fn create_initializing_engine_with_dag(
    fixture: &TestFixture,
    the_init: Arc<
        dyn Fn() -> Pin<Box<dyn Future<Output = Result<(), CasperError>> + Send>> + Send + Sync,
    >,
    engine_cell: Arc<EngineCell>,
    block_dag_storage: BlockDagKeyValueStorage,
    signing_record: Option<Arc<SigningRecord>>,
    genesis_inputs: Option<GenesisInputs>,
) -> Result<Arc<Initializing<TransportLayerStub>>, String> {
    // Create engine-specific channels (each Initializing instance needs its own)
    let (block_tx, block_rx) = mpsc::channel::<BlockMessage>(50);
    let (tuple_tx, tuple_rx) = mpsc::channel::<StoreItemsMessage>(50);

    // Use all stores and managers from fixture (matching Scala's Setup pattern)
    Ok(Arc::new(Initializing::new(
        fixture.transport_layer.as_ref().clone(),
        fixture.rp_conf_ask.clone(),
        fixture.connections_cell.clone(),
        fixture.last_approved_block.clone(),
        fixture.block_store.clone(),
        block_dag_storage,
        fixture.deploy_storage.clone(),
        fixture.rejected_deploy_buffer.clone(),
        fixture.rspace_state_manager.clone(),
        fixture.ingest.clone(),
        fixture.casper_shard_conf.clone(),
        Some(fixture.validator_id.clone()),
        signing_record,
        the_init,
        block_tx,
        block_rx,
        tuple_tx,
        tuple_rx,
        true,
        false,
        fixture.event_publisher.clone(),
        engine_cell.clone(),
        fixture.runtime_manager.clone(),
        fixture.estimator.clone(),
        casper::rust::heartbeat_signal::new_heartbeat_signal_ref(),
        None,
        None,
        genesis_inputs,
    )))
}

#[tokio::test]
async fn make_transition_to_running_once_approved_block_received() {
    InitializingSpec::make_transition_to_running_once_approved_block_received().await;
}

#[tokio::test]
async fn a_genesis_restore_and_a_late_block_response_log_no_warnings() {
    use casper::rust::engine::engine::Engine;
    use shared::rust::tracing_init::EventCapture;
    use tracing::Level;

    let capture = EventCapture::new();
    let _guard = capture.install();

    let (initializing_engine, genesis, peer) =
        InitializingSpec::make_transition_to_running_once_approved_block_received().await;
    initializing_engine
        .handle(peer, CasperMessage::BlockMessage(genesis))
        .await
        .expect("a late block response is accepted");

    assert!(capture
        .with_message("the LFS block requester is no longer running")
        .iter()
        .any(|event| event.level == Level::DEBUG));
    assert_eq!(
        capture.with_message("Failed to enqueue BlockMessage"),
        vec![]
    );
}

/// Test that verifies the fix for the race condition where a slow validator
/// misses the ApprovedBlock during genesis ceremony. The fix is to proactively
/// request the ApprovedBlock when entering Initializing state, rather than
/// waiting for it to arrive (which may never happen if it was already broadcast
/// and dropped while the node was still in GenesisValidator state).
#[tokio::test]
async fn proactively_request_approved_block_on_init() {
    use casper::rust::engine::engine::Engine;
    use models::casper::ApprovedBlockRequestProto;
    use models::routing::protocol::Message as ProtocolMessage;
    use prost::Message;

    let fixture = TestFixture::new().await;

    InitializingSpec::before_each(&fixture);

    let the_init = Arc::new(|| {
        Box::pin(async { Ok(()) }) as Pin<Box<dyn Future<Output = Result<(), CasperError>> + Send>>
    });

    let engine_cell = Arc::new(EngineCell::init());

    let initializing_engine = create_initializing_engine(&fixture, the_init, engine_cell.clone())
        .await
        .expect("Failed to create Initializing engine");

    // Clear any previous transport requests
    fixture.transport_layer.reset();
    fixture
        .transport_layer
        .set_responses(|_peer, _protocol| Ok(()));

    // Call init - this should proactively request ApprovedBlock
    initializing_engine
        .init()
        .await
        .expect("init should succeed");

    // Verify that an ApprovedBlockRequest was sent to bootstrap
    let requests = fixture.transport_layer.get_all_requests();

    // Build expected content for comparison
    let expected_proto = ApprovedBlockRequestProto {
        identifier: "".to_string(),
        trim_state: true,
    };
    let expected_content = prost::bytes::Bytes::from(expected_proto.encode_to_vec());

    assert!(
        !requests.is_empty(),
        "Initializing.init should send a request to bootstrap"
    );

    let found_approved_block_request = requests.iter().any(|req| {
        if let Some(ProtocolMessage::Packet(packet)) = &req.msg.message {
            packet.content == expected_content
        } else {
            false
        }
    });

    assert!(
        found_approved_block_request,
        "Initializing.init should send ApprovedBlockRequest. Requests sent: {:?}",
        requests.iter().map(|r| &r.msg).collect::<Vec<_>>()
    );

    InitializingSpec::after_each(&fixture);
}

/// An LFS restore that fails must ask again, not go quiet.
///
/// The restore runs inside a per-message task the transport layer spawned; when
/// it returns an error, that task logs and drops it. Nothing tells the engine,
/// the ApprovedBlock it was handed is already consumed, and `start_requester` is
/// false, so no later ApprovedBlock is accepted either. The node then sits in
/// Initializing indefinitely, answering heartbeats, looking alive. Observed: a
/// joiner whose replay hit a missing rspace root at 04:55:38 was still idle two
/// hours later, having reported nothing since.
#[tokio::test]
async fn a_failed_restore_requests_the_approved_block_again() {
    use casper::rust::engine::engine::Engine;
    use models::casper::ApprovedBlockRequestProto;
    use models::routing::protocol::Message as ProtocolMessage;
    use prost::Message;

    let fixture = TestFixture::new().await;
    InitializingSpec::before_each(&fixture);

    let the_init = Arc::new(|| {
        Box::pin(async { Ok(()) }) as Pin<Box<dyn Future<Output = Result<(), CasperError>> + Send>>
    });
    let engine_cell = Arc::new(EngineCell::init());
    let initializing_engine = create_initializing_engine(&fixture, the_init, engine_cell.clone())
        .await
        .expect("Failed to create Initializing engine");

    initializing_engine
        .init()
        .await
        .expect("init should succeed");

    // Only the retry should be visible from here on.
    fixture.transport_layer.reset();
    fixture
        .transport_layer
        .set_responses(|_peer, _protocol| Ok(()));

    initializing_engine
        .recover_from_restore_failure(CasperError::RuntimeError(
            "simulated restore failure".to_string(),
        ))
        .await
        .expect("a restore failure must be handled, not propagated into the void");

    let expected_content = prost::bytes::Bytes::from(
        ApprovedBlockRequestProto {
            identifier: "".to_string(),
            trim_state: true,
        }
        .encode_to_vec(),
    );
    let requests = fixture.transport_layer.get_all_requests();
    let asked_again = requests.iter().any(|req| {
        if let Some(ProtocolMessage::Packet(packet)) = &req.msg.message {
            packet.content == expected_content
        } else {
            false
        }
    });

    assert!(
        asked_again,
        "a failed restore must re-request the approved state so the node can try \
         again; staying silent leaves it wedged in Initializing forever. Requests \
         sent: {:?}",
        requests.iter().map(|r| &r.msg).collect::<Vec<_>>()
    );

    InitializingSpec::after_each(&fixture);
}

/// Issue #1299: Initializing keeps re-sending ApprovedBlockRequest while
/// waiting, because a single send can be lost on the responder when a cached
/// channel still points at the validator's previous pod.
#[tokio::test(start_paused = true)]
async fn periodic_retry_re_asks_the_approved_block_while_waiting() {
    use std::time::Duration;

    use casper::rust::engine::engine::Engine;
    use models::casper::ApprovedBlockRequestProto;
    use prost::Message;

    let fixture = TestFixture::new().await;
    InitializingSpec::before_each(&fixture);

    let the_init = Arc::new(|| {
        Box::pin(async { Ok(()) }) as Pin<Box<dyn Future<Output = Result<(), CasperError>> + Send>>
    });

    let engine_cell = Arc::new(EngineCell::init());
    let initializing_engine = create_initializing_engine(&fixture, the_init, engine_cell.clone())
        .await
        .expect("Failed to create Initializing engine");

    initializing_engine
        .init()
        .await
        .expect("init should succeed");

    let expected_content = prost::bytes::Bytes::from(
        ApprovedBlockRequestProto {
            identifier: String::new(),
            trim_state: true,
        }
        .encode_to_vec(),
    );
    let count_approved_requests = || {
        fixture
            .transport_layer
            .get_all_requests()
            .iter()
            .filter(|req| match &req.msg.message {
                Some(ProtocolMessage::Packet(packet)) => packet.content == expected_content,
                _ => false,
            })
            .count()
    };

    let after_init = count_approved_requests();
    assert!(
        after_init >= 1,
        "init() must send at least one ApprovedBlockRequest, got {after_init}"
    );

    tokio::task::yield_now().await;

    tokio::time::advance(Duration::from_secs(11)).await;
    tokio::task::yield_now().await;
    let after_one_tick = count_approved_requests();
    assert!(
        after_one_tick > after_init,
        "the retry loop must re-send ApprovedBlockRequest after one interval: \
         before={after_init}, after={after_one_tick}"
    );

    tokio::time::advance(Duration::from_secs(11)).await;
    tokio::task::yield_now().await;
    assert!(
        count_approved_requests() > after_one_tick,
        "the retry loop must keep re-sending across intervals, not stop after one tick"
    );

    InitializingSpec::after_each(&fixture);
}

/// A restore that failed on this node's chain identity fails the same way on
/// every retry, because the identity is write-once. Recovery gives up at once
/// and does not start another full restore.
#[tokio::test]
async fn a_restore_that_failed_on_the_chain_identity_is_not_retried() {
    use comm::rust::errors::CommError;

    let fixture = TestFixture::new().await;
    InitializingSpec::before_each(&fixture);
    let the_init = Arc::new(|| {
        Box::pin(async { Ok(()) }) as Pin<Box<dyn Future<Output = Result<(), CasperError>> + Send>>
    });
    let engine = create_initializing_engine(&fixture, the_init, Arc::new(EngineCell::init()))
        .await
        .expect("Failed to create Initializing engine");

    let outcome = engine
        .recover_from_restore_failure(CasperError::CommError(CommError::WrongChainId(
            "local".to_string(),
            "the downloaded genesis hash conflicts with the pinned identity".to_string(),
        )))
        .await;

    assert!(outcome.is_err(), "a permanent failure ends the recovery");
    let requests = fixture.transport_layer.get_all_requests();
    assert!(
        requests.is_empty(),
        "no new restore starts after a permanent failure. Requests sent: {:?}",
        requests.iter().map(|r| &r.msg).collect::<Vec<_>>()
    );

    InitializingSpec::after_each(&fixture);
}

#[test]
fn transition_to_initializing_invokes_init_immediately() {
    use models::casper::ApprovedBlockRequestProto;
    use models::routing::protocol::Message as ProtocolMessage;
    use prost::Message;

    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            tokio::runtime::Runtime::new().unwrap().block_on(async {
                let fixture = TestFixture::new().await;

                InitializingSpec::before_each(&fixture);

                let init_called = Arc::new(AtomicBool::new(false));
                let init_called_ref = init_called.clone();
                let the_init = Arc::new(move || {
                    let init_called_ref = init_called_ref.clone();
                    Box::pin(async move {
                        init_called_ref.store(true, Ordering::SeqCst);
                        Ok(())
                    }) as Pin<Box<dyn Future<Output = Result<(), CasperError>> + Send>>
                });

                let engine_cell = Arc::new(EngineCell::init());
                let heartbeat_signal_ref = casper::rust::heartbeat_signal::new_heartbeat_signal_ref();

                fixture.transport_layer.reset();
                fixture
                    .transport_layer
                    .set_responses(|_peer, _protocol| Ok(()));

                transition_to_initializing(
                    &fixture.ingest,
                    &fixture.casper_shard_conf,
                    &Some(fixture.validator_id.clone()),
                    &None,
                    the_init,
                    true,
                    false,
                    &fixture.transport_layer,
                    &fixture.rp_conf_ask,
                    &fixture.connections_cell,
                    &fixture.last_approved_block,
                    &fixture.block_store,
                    &fixture.block_dag_storage,
                    &fixture.deploy_storage,
                    &fixture.rejected_deploy_buffer,
                    &fixture.rspace_state_manager,
                    fixture.event_publisher.clone(),
                    &engine_cell,
                    &fixture.runtime_manager,
                    &fixture.estimator,
                    &heartbeat_signal_ref,
                    None,
                    None,
                    None,
                )
                .await
                .expect("transition_to_initializing should succeed");

                assert!(
                    init_called.load(Ordering::SeqCst),
                    "transition_to_initializing should call init() immediately"
                );

                let requests = fixture.transport_layer.get_all_requests();
                let expected_proto = ApprovedBlockRequestProto {
                    identifier: "".to_string(),
                    trim_state: true,
                };
                let expected_content = prost::bytes::Bytes::from(expected_proto.encode_to_vec());

                let found_approved_block_request = requests.iter().any(|req| {
                    if let Some(ProtocolMessage::Packet(packet)) = &req.msg.message {
                        packet.content == expected_content
                    } else {
                        false
                    }
                });

                assert!(
                    found_approved_block_request,
                    "transition_to_initializing should trigger ApprovedBlockRequest via immediate init; requests: {:?}",
                    requests.iter().map(|r| &r.msg).collect::<Vec<_>>()
                );

                InitializingSpec::after_each(&fixture);
            })
        })
        .unwrap()
        .join()
        .unwrap();
}

fn signed_approved_block(fixture: &TestFixture) -> ApprovedBlock {
    let candidate = fixture.approved_block_candidate.clone();
    let mut candidate_bytes = Vec::new();
    Message::encode(&candidate.clone().to_proto(), &mut candidate_bytes)
        .expect("Failed to encode candidate");
    let sig = Secp256k1.sign(
        &Blake2b256::hash(candidate_bytes),
        &fixture.validator_sk.bytes,
    );
    ApprovedBlock {
        candidate,
        sigs: vec![Signature {
            public_key: fixture.validator_pk.bytes.clone(),
            algorithm: "secp256k1".to_string(),
            sig: sig.into(),
        }],
        anchor_proof: None,
    }
}

/// Every chunk of the approved state, built the way the responder builds it.
fn honest_store_items(
    fixture: &TestFixture,
    approved_block: &ApprovedBlock,
) -> Vec<StoreItemsMessage> {
    use rspace_plus_plus::rspace::shared::trie_exporter::TrieExporter;
    use rspace_plus_plus::rspace::state::rspace_exporter::RSpaceExporterInstance;

    let rspace_store = &fixture.rspace_store;
    let exporter =
        RSpaceExporterStore::create(rspace_store.history.clone(), rspace_store.cold.clone());
    let history_store = rspace_store.history.clone();
    let get_from_history =
        Arc::new(move |key: &ByteVector| history_store.get_one(key).ok().flatten());

    let root = Blake2b256Hash::from_bytes_prost(
        &approved_block.candidate.block.body.state.post_state_hash,
    );
    let mut start_path = vec![(root, None::<u8>)];
    let mut chunks = Vec::new();
    loop {
        let nodes = RSpaceExporterInstance::traverse_history(
            start_path.clone(),
            0,
            lfs_tuple_space_requester::PAGE_SIZE,
            get_from_history.clone(),
        );
        let last = nodes.last().expect("honest path has nodes").clone();
        let (leafs, non_leafs): (Vec<_>, Vec<_>) = nodes.into_iter().partition(|node| node.is_leaf);
        let history_items = exporter
            .get_history_items(non_leafs.into_iter().map(|node| node.hash).collect())
            .expect("history items");
        let data_items = exporter
            .get_data_items(leafs.into_iter().map(|node| node.hash).collect())
            .expect("data items");
        let mut last_path = last.path.clone();
        last_path.push((last.hash.clone(), None));

        chunks.push(StoreItemsMessage {
            start_path: start_path.clone(),
            last_path: last_path.clone(),
            history_items: history_items
                .into_iter()
                .map(|(hash, bytes)| (hash, Bytes::from(bytes)))
                .collect(),
            data_items: data_items
                .into_iter()
                .map(|(hash, bytes)| (hash, Bytes::from(bytes)))
                .collect(),
            page_take: 0,
            ..Default::default()
        });

        if last_path.is_empty() || last_path == start_path {
            return chunks;
        }
        start_path = last_path;
        assert!(chunks.len() < 1024, "too many tuple-space chunks");
    }
}

/// The content of each packet of `type_id` the node has sent.
fn sent(fixture: &TestFixture, type_id: &str) -> Vec<Bytes> {
    fixture
        .transport_layer
        .get_all_requests()
        .iter()
        .filter_map(|request| match &request.msg.message {
            Some(ProtocolMessage::Packet(packet)) if packet.type_id == type_id => {
                Some(packet.content.clone())
            }
            _ => None,
        })
        .collect()
}

fn stranger() -> comm::rust::peer_node::PeerNode {
    use comm::rust::peer_node::{Endpoint, NodeIdentifier, PeerNode};
    PeerNode {
        id: NodeIdentifier {
            key: Bytes::from_static(b"issue-713-not-the-bootstrap"),
        },
        endpoint: Endpoint::new("stranger.invalid".to_string(), 40400, 40404),
    }
}

/// A block on the genesis's chain, hashed correctly, that no validator signed
/// for or built on: what a lying peer can make.
fn forged_anchor(fixture: &TestFixture) -> ApprovedBlock {
    use casper::rust::util::proto_util;
    use models::rust::block_implicits::get_random_block_default;
    use models::rust::casper::protocol::casper_message::ApprovedBlockCandidate;

    let genesis = &fixture.approved_block_candidate.block;
    let mut block = get_random_block_default();
    block.header.parents_hash_list = vec![genesis.block_hash.clone()];
    block.header.chain_id = genesis.block_hash.clone();
    block.shard_id = genesis.shard_id.clone();
    block.body.state.block_number = 40;
    block.block_hash = proto_util::hash_block(&block);
    ApprovedBlock {
        candidate: ApprovedBlockCandidate {
            block,
            required_sigs: 0,
        },
        sigs: Vec::new(),
        anchor_proof: None,
    }
}

fn pinned_to_its_chain(approved: &ApprovedBlock) -> Option<Bytes> { Some(chain_of(approved)) }

/// Any peer may serve the approved block; it is judged by what it proves.
/// Genesis with its ceremony's signatures starts a restore from a peer that is
/// not the bootstrap; a block forged on the pinned chain is refused even from
/// the bootstrap.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_approved_block_is_judged_by_its_proof_not_its_sender() {
    assert!(
        starts_a_restore_from(|_| stranger(), signed_approved_block, pinned_to_its_chain).await,
        "genesis from any peer starts a restore"
    );
    assert!(
        !starts_a_restore_from(
            |fixture| fixture.local.clone(),
            forged_anchor,
            pinned_to_its_chain
        )
        .await,
        "a forged anchor from the bootstrap is refused"
    );
}

/// Whether a node holding no chain of its own, pinned to `pin` (or to nothing),
/// starts a restore from the bootstrap's approved block. A refused block
/// returns at once; an accepted one waits for the state it then requests.
async fn starts_a_restore(pin: impl Fn(&ApprovedBlock) -> Option<Bytes>) -> bool {
    starts_a_restore_from(|fixture| fixture.local.clone(), signed_approved_block, pin).await
}

/// Whether a node holding no chain of its own, pinned to `pin` (or to
/// nothing), starts a restore from the approved block `sender` serves.
async fn starts_a_restore_from(
    sender: impl Fn(&TestFixture) -> comm::rust::peer_node::PeerNode,
    approved: impl Fn(&TestFixture) -> ApprovedBlock,
    pin: impl Fn(&ApprovedBlock) -> Option<Bytes>,
) -> bool {
    use casper::rust::engine::engine::Engine;

    let fixture = TestFixture::new().await;
    InitializingSpec::before_each(&fixture);
    let approved = approved(&fixture);
    if let Some(pin) = pin(&approved) {
        fixture.rp_conf_ask.chain_id.set_once(pin).expect("pin");
    }
    let initializing = engine_on_an_empty_dag(&fixture, None).await;
    let returned = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        initializing.handle(sender(&fixture), CasperMessage::ApprovedBlock(approved)),
    )
    .await
    .is_ok();
    InitializingSpec::after_each(&fixture);
    !returned
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_joiner_restores_only_onto_the_chain_its_configuration_pins() {
    assert!(
        starts_a_restore(pinned_to_its_chain).await,
        "the pinned chain's approved block starts a restore"
    );
    assert!(
        !starts_a_restore(|_| Some(Bytes::from(vec![0x02; 32]))).await,
        "another chain's approved block is refused"
    );
    assert!(
        !starts_a_restore(|_| None).await,
        "a node that knows no genesis refuses every approved block"
    );
}

/// A node holding no chain, with its fixture's genesis inputs as `alter`
/// leaves them, handed the approved block `approved` by a stranger: the
/// genesis hash it then pins, the `trim_state` of each approved-block request
/// it sends, and its fixture's genesis hash.
async fn joins(
    alter: impl FnOnce(&mut GenesisInputs),
    approved: fn(&TestFixture) -> ApprovedBlock,
) -> (Option<Bytes>, Vec<bool>, Bytes) {
    use casper::rust::engine::engine::Engine;

    let fixture = TestFixture::new().await;
    InitializingSpec::before_each(&fixture);
    let mut inputs = fixture.bap.inputs().clone();
    alter(&mut inputs);
    let engine = engine_on_an_empty_dag(&fixture, Some(inputs)).await;
    tokio::time::timeout(
        std::time::Duration::from_secs(30),
        engine.handle(stranger(), CasperMessage::ApprovedBlock(approved(&fixture))),
    )
    .await
    .expect("learning genesis returns without starting a restore")
    .expect("approved block handling");
    let outcome = (
        fixture.rp_conf_ask.chain_id.get().cloned(),
        approved_block_requests(&fixture),
        fixture.genesis.block_hash.clone(),
    );
    InitializingSpec::after_each(&fixture);
    outcome
}

/// The `trim_state` of each approved-block request the node has sent.
fn approved_block_requests(fixture: &TestFixture) -> Vec<bool> {
    use models::casper::ApprovedBlockRequestProto;

    sent(fixture, "ApprovedBlockRequest")
        .iter()
        .map(|content| {
            ApprovedBlockRequestProto::decode(content.as_ref())
                .expect("ApprovedBlockRequest")
                .trim_state
        })
        .collect()
}

/// A node launched with its shard holds no genesis hash but holds the inputs
/// genesis is built from. It pins a genesis those inputs build, whoever sends
/// it, and asks again for the latest finalized block to restore from. A node
/// whose inputs build another genesis pins nothing. A node handed a later
/// block, which does not show its genesis, asks for the block its peer
/// started from.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_launched_with_its_shard_learns_genesis_from_its_genesis_inputs() {
    let (pinned, asked, genesis) = joins(|_| {}, signed_approved_block).await;
    assert_eq!(
        pinned,
        Some(genesis),
        "the genesis its inputs build is pinned"
    );
    assert_eq!(
        asked,
        vec![true],
        "it asks for the latest finalized block next"
    );

    let drop_a_bond = |inputs: &mut GenesisInputs| {
        let dropped = inputs.bonds_bytes.keys().next().cloned().expect("a bond");
        inputs.bonds_bytes.remove(&dropped);
    };
    let (pinned, asked, _) = joins(drop_a_bond, signed_approved_block).await;
    assert_eq!(pinned, None, "a genesis its inputs do not build is refused");
    assert_eq!(asked, Vec::<bool>::new());

    let (pinned, asked, _) = joins(|_| {}, forged_anchor).await;
    assert_eq!(pinned, None);
    assert_eq!(
        asked,
        vec![false],
        "a later block makes it ask for the block its peer started from"
    );
}

/// A genesis whose contents the inputs build but whose hash is not theirs
/// pins nothing, so the genesis that follows it is still pinned, with no
/// restart.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_genesis_carrying_a_hash_not_its_own_pins_nothing() {
    use casper::rust::engine::engine::Engine;

    let fixture = TestFixture::new().await;
    InitializingSpec::before_each(&fixture);
    let engine = engine_on_an_empty_dag(&fixture, Some(fixture.bap.inputs().clone())).await;
    let valid = signed_approved_block(&fixture);
    let mut forged = valid.clone();
    forged.candidate.block.block_hash = Bytes::from(vec![0xab; 32]);

    for (approved, expected) in [
        (forged, None),
        (valid, Some(fixture.genesis.block_hash.clone())),
    ] {
        tokio::time::timeout(
            std::time::Duration::from_secs(30),
            engine.handle(stranger(), CasperMessage::ApprovedBlock(approved)),
        )
        .await
        .expect("learning genesis returns")
        .expect("approved block handling");
        assert_eq!(fixture.rp_conf_ask.chain_id.get().cloned(), expected);
    }
    InitializingSpec::after_each(&fixture);
}

async fn start_restore(
    fixture: &TestFixture,
    engine_cell: &Arc<EngineCell>,
    approved_block: &ApprovedBlock,
    signing_record: Option<Arc<SigningRecord>>,
) -> tokio::task::JoinHandle<Result<(), CasperError>> {
    let the_init = Arc::new(|| {
        Box::pin(async { Ok(()) }) as Pin<Box<dyn Future<Output = Result<(), CasperError>> + Send>>
    });
    let initializing = create_initializing_engine_with_dag(
        fixture,
        the_init,
        engine_cell.clone(),
        fixture.block_dag_storage.clone(),
        signing_record,
        None,
    )
    .await
    .expect("Failed to create Initializing engine");
    engine_cell.set(initializing).await;

    let engine = engine_cell.get().await;
    let (local, approved_block) = (fixture.local.clone(), approved_block.clone());
    tokio::spawn(async move {
        engine
            .handle(local, CasperMessage::ApprovedBlock(approved_block))
            .await
    })
}

async fn deliver(
    engine_cell: &EngineCell,
    from: &comm::rust::peer_node::PeerNode,
    chunks: &[StoreItemsMessage],
) {
    for chunk in chunks {
        engine_cell
            .get()
            .await
            .handle(
                from.clone(),
                CasperMessage::StoreItemsMessage(chunk.clone()),
            )
            .await
            .expect("StoreItemsMessage handling");
    }
}

/// The block requester accepts only a block it asked for, so wait for the ask.
async fn deliver_genesis_once_requested(fixture: &TestFixture, engine_cell: &EngineCell) {
    let block_requested = || {
        fixture
            .transport_layer
            .get_all_requests()
            .iter()
            .any(|request| {
                matches!(&request.msg.message, Some(ProtocolMessage::Packet(packet))
                    if packet.type_id == "BlockRequest")
            })
    };
    tokio::time::timeout(std::time::Duration::from_secs(30), async {
        while !block_requested() {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the restore asks for the genesis block");
    engine_cell
        .get()
        .await
        .handle(
            fixture.local.clone(),
            CasperMessage::BlockMessage(fixture.genesis.clone()),
        )
        .await
        .expect("BlockMessage handling");
}

/// Issue #713: a corrupt chunk is rejected and asked for again. The restore
/// completes from the honest chunk that follows, with no restart.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_corrupt_store_items_chunk_is_rejected_and_the_restore_completes() {
    let fixture = TestFixture::new().await;
    InitializingSpec::before_each(&fixture);
    let engine_cell = Arc::new(EngineCell::init());
    let approved_block = signed_approved_block(&fixture);
    let honest = honest_store_items(&fixture, &approved_block);

    let mut corrupt = honest[0].clone();
    assert!(
        corrupt.data_items.pop().is_some(),
        "first chunk carries data items"
    );

    let restore = start_restore(&fixture, &engine_cell, &approved_block, None).await;
    deliver_genesis_once_requested(&fixture, &engine_cell).await;
    deliver(&engine_cell, &fixture.local, &[corrupt]).await;
    deliver(&engine_cell, &fixture.local, &honest).await;

    let outcome = tokio::time::timeout(std::time::Duration::from_secs(120), restore)
        .await
        .expect("restore finishes");
    assert!(
        matches!(outcome, Ok(Ok(()))),
        "a corrupt chunk must not end the restore: {:?}",
        outcome
    );
    assert!(
        engine_cell.get().await.with_casper().is_some(),
        "the joiner reaches Running from the honest chunks"
    );

    InitializingSpec::after_each(&fixture);
}

/// Restores `fixture`'s signed approved block, its genesis, with
/// `signing_record`, to Running.
async fn restore_with_record(fixture: &TestFixture, signing_record: Arc<SigningRecord>) {
    let approved_block = signed_approved_block(fixture);
    let honest = honest_store_items(fixture, &approved_block);
    let engine_cell = Arc::new(EngineCell::init());
    let restore = start_restore(fixture, &engine_cell, &approved_block, Some(signing_record)).await;
    deliver_genesis_once_requested(fixture, &engine_cell).await;
    deliver(&engine_cell, &fixture.local, &honest).await;
    let outcome = tokio::time::timeout(std::time::Duration::from_secs(120), restore)
        .await
        .expect("restore finishes");
    assert!(matches!(outcome, Ok(Ok(()))), "restore: {outcome:?}");
}

/// An empty signing record of `fixture`'s validator in `directory`.
fn empty_record(fixture: &TestFixture, directory: &tempfile::TempDir) -> Arc<SigningRecord> {
    Arc::new(
        SigningRecord::open(
            &directory.path().join("record"),
            &fixture.validator_id.public_key.bytes,
        )
        .expect("record"),
    )
}

/// The chain the approved block is on: its own hash for genesis.
fn chain_of(approved_block: &ApprovedBlock) -> Bytes {
    let anchor = &approved_block.candidate.block;
    if anchor.header.parents_hash_list.is_empty() {
        anchor.block_hash.clone()
    } else {
        anchor.header.chain_id.clone()
    }
}

/// A validator of a new shard restores genesis with a signing record that
/// names nothing: it starts no recovery, so its first block is not held.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_validator_restoring_genesis_with_an_empty_record_starts_no_recovery() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let fixture = TestFixture::new().await;
    InitializingSpec::before_each(&fixture);

    restore_with_record(&fixture, empty_record(&fixture, &directory)).await;
    assert_eq!(
        fixture.block_store.get_recovery_state().expect("store"),
        None
    );
    InitializingSpec::after_each(&fixture);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stored_body_deleted_during_the_restore_does_not_end_it() {
    use casper::rust::engine::engine::Engine;
    use models::casper::BlockRequestProto;
    use models::rust::block_implicits::get_random_block;
    use models::rust::casper::protocol::casper_message::{
        ApprovedBlockCandidate, FinalizedFloor, Justification,
    };

    let fixture = TestFixture::new().await;
    InitializingSpec::before_each(&fixture);
    let genesis = fixture.genesis.clone();
    fixture
        .rp_conf_ask
        .chain_id
        .set_once(genesis.block_hash.clone())
        .expect("pin the genesis");
    let own = fixture.validator_id.public_key.bytes.clone();
    let other = Bytes::from(vec![0x77; 65]);
    let template = |number: i64, parents: Vec<Bytes>, justifications: Vec<Justification>| {
        // Every block carries genesis's state, so the forward-horizon sync
        // finds each root it needs already held.
        let mut block = get_random_block(
            Some(number),
            None,
            Some(genesis.body.state.post_state_hash.clone()),
            Some(genesis.body.state.post_state_hash.clone()),
            None,
            None,
            None,
            Some(parents),
            Some(justifications),
            Some(vec![]),
            Some(vec![]),
            Some(vec![]),
            Some(fixture.casper_shard_conf.shard_name.clone()),
            None,
        );
        block.header.chain_id = genesis.block_hash.clone();
        block.body.state.bonds = genesis.body.state.bonds.clone();
        block.body.state.floor = Some(FinalizedFloor {
            floor_hash: genesis.block_hash.clone(),
            floor_number: 0,
            frontier_hash: genesis.block_hash.clone(),
            frontier_number: 0,
        });
        fixture.validator_id.sign_block(&block)
    };
    let fetched = template(1, vec![genesis.block_hash.clone()], vec![Justification {
        validator: own.clone(),
        latest_block_hash: genesis.block_hash.clone(),
    }]);
    let held_back = template(1, vec![genesis.block_hash.clone()], vec![Justification {
        validator: Bytes::from(vec![0x78; 65]),
        latest_block_hash: genesis.block_hash.clone(),
    }]);
    let anchor = template(
        2,
        vec![
            fetched.block_hash.clone(),
            held_back.block_hash.clone(),
            genesis.block_hash.clone(),
        ],
        vec![
            Justification {
                validator: own,
                latest_block_hash: fetched.block_hash.clone(),
            },
            Justification {
                validator: other,
                latest_block_hash: genesis.block_hash.clone(),
            },
            Justification {
                validator: Bytes::from(vec![0x78; 65]),
                latest_block_hash: held_back.block_hash.clone(),
            },
        ],
    );
    let approved_block = ApprovedBlock {
        candidate: ApprovedBlockCandidate {
            block: anchor.clone(),
            required_sigs: 0,
        },
        sigs: vec![],
        anchor_proof: Some(super::setup::witnessed(&genesis, &anchor)),
    };
    let honest = honest_store_items(&fixture, &approved_block);
    fixture
        .block_store
        .put_block_message(&genesis)
        .expect("a body another component stored");

    let engine = engine_on_an_empty_dag(&fixture, None).await;

    let restore = tokio::spawn({
        let (engine, local) = (engine.clone(), fixture.local.clone());
        async move {
            engine
                .handle(local, CasperMessage::ApprovedBlock(approved_block))
                .await
        }
    });
    for chunk in &honest {
        engine
            .handle(
                fixture.local.clone(),
                CasperMessage::StoreItemsMessage(chunk.clone()),
            )
            .await
            .expect("StoreItemsMessage handling");
    }

    let mut deleted = false;
    let mut removed = false;
    let mut requested: Vec<Bytes> = Vec::new();
    let mut held_back_requested = false;
    let mut fetched_at: Option<std::time::Instant> = None;
    let mut answered = 0;
    let settled = tokio::time::timeout(std::time::Duration::from_secs(60), async {
        while !restore.is_finished() {
            let requests = fixture.transport_layer.get_all_requests();
            let seen = requests.len();
            for request in requests.iter().skip(answered) {
                let Some(ProtocolMessage::Packet(packet)) = &request.msg.message else {
                    continue;
                };
                if packet.type_id != "BlockRequest" {
                    continue;
                }
                let hash = BlockRequestProto::decode(packet.content.as_ref())
                    .expect("BlockRequest")
                    .hash;
                requested.push(hash.clone());
                if hash == held_back.block_hash {
                    held_back_requested = true;
                    continue;
                }
                if let Some(block) = [&anchor, &fetched]
                    .into_iter()
                    .find(|block| block.block_hash == hash)
                {
                    engine
                        .handle(
                            fixture.local.clone(),
                            CasperMessage::BlockMessage(block.clone()),
                        )
                        .await
                        .expect("BlockMessage handling");
                    if hash == fetched.block_hash {
                        fetched_at = Some(std::time::Instant::now());
                    }
                }
            }
            answered = seen;
            let genesis_processed =
                fetched_at.is_some_and(|at| at.elapsed() > std::time::Duration::from_millis(1500));
            if held_back_requested && genesis_processed && !deleted {
                removed = fixture
                    .block_store
                    .discard_stored(&genesis.block_hash)
                    .expect("the delete runs");
                deleted = true;
                engine
                    .handle(
                        fixture.local.clone(),
                        CasperMessage::BlockMessage(held_back.clone()),
                    )
                    .await
                    .expect("BlockMessage handling");
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    })
    .await
    .is_ok();

    assert!(
        deleted,
        "the restore asked for a block while it relied on the stored body"
    );
    assert!(
        !removed,
        "a body the restore counts as downloaded is not deleted under it"
    );
    let label = |hash: &Bytes| {
        if *hash == genesis.block_hash {
            "genesis"
        } else if *hash == fetched.block_hash {
            "fetched"
        } else if *hash == anchor.block_hash {
            "anchor"
        } else if *hash == held_back.block_hash {
            "held_back"
        } else {
            "other"
        }
    };
    let asked: Vec<&str> = requested.iter().map(label).collect();
    assert!(settled, "the restore finishes; block requests: {:?}", asked);
    let outcome = restore.await;
    assert!(
        matches!(outcome, Ok(Ok(()))),
        "a body deleted under the restore must not end it: {:?}; block requests: {:?}",
        outcome,
        asked
    );

    InitializingSpec::after_each(&fixture);
}

/// Issue #713: state chunks are asked only of the bootstrap, so a chunk from
/// any other peer has no effect on the restore.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn store_items_from_a_peer_that_was_not_asked_are_ignored() {
    let fixture = TestFixture::new().await;
    InitializingSpec::before_each(&fixture);
    let engine_cell = Arc::new(EngineCell::init());
    let approved_block = signed_approved_block(&fixture);
    let honest = honest_store_items(&fixture, &approved_block);

    let mut corrupt = honest[0].clone();
    corrupt.data_items.pop();

    let restore = start_restore(&fixture, &engine_cell, &approved_block, None).await;
    deliver_genesis_once_requested(&fixture, &engine_cell).await;
    deliver(&engine_cell, &stranger(), &[corrupt]).await;
    deliver(&engine_cell, &stranger(), &honest).await;
    tokio::time::sleep(std::time::Duration::from_secs(3)).await;

    let root_request = StoreItemsMessageRequest {
        start_path: honest[0].start_path.clone(),
        skip: 0,
        take: lfs_tuple_space_requester::PAGE_SIZE,
        max_bytes: 0,
        accepts_deferred: true,
        ..Default::default()
    }
    .to_proto()
    .encode_to_vec();
    let followed_up = fixture
        .transport_layer
        .get_all_requests()
        .iter()
        .any(|request| {
            matches!(&request.msg.message, Some(ProtocolMessage::Packet(packet))
            if packet.type_id == "StoreItemsMessageRequest" && packet.content != root_request)
        });
    assert!(
        !followed_up,
        "a chunk from a peer that was not asked must not advance the restore"
    );
    assert!(
        !restore.is_finished(),
        "the restore still waits for the bootstrap"
    );
    assert!(engine_cell.get().await.with_casper().is_none());

    deliver(&engine_cell, &fixture.local, &honest).await;
    let outcome = tokio::time::timeout(std::time::Duration::from_secs(120), restore)
        .await
        .expect("restore finishes");
    assert!(
        matches!(outcome, Ok(Ok(()))),
        "restore outcome: {:?}",
        outcome
    );
    assert!(engine_cell.get().await.with_casper().is_some());

    InitializingSpec::after_each(&fixture);
}

/// A genesis no node holds any more: it bonds the default validators, one
/// stake each.
fn pruned_genesis() -> BlockMessage {
    use casper::rust::util::proto_util;
    use models::rust::block_implicits::get_random_block_default;
    use models::rust::casper::protocol::casper_message::Bond;

    let mut genesis = get_random_block_default();
    genesis.header.parents_hash_list = Vec::new();
    genesis.sig = Bytes::new();
    genesis.body.state.bonds = crate::util::genesis_builder::DEFAULT_VALIDATOR_KEY_PAIRS
        .iter()
        .map(|(_, public_key)| Bond {
            validator: public_key.bytes.clone(),
            stake: 1.into(),
        })
        .collect();
    genesis.block_hash = proto_util::hash_block(&genesis);
    genesis
}

/// A joiner reads the shard's rules from the genesis it pins before it judges
/// a later anchor. When its peer no longer holds that genesis block, it asks
/// for genesis by its pinned hash and nothing else, refuses the anchor, and
/// starts no restore.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_joiner_refuses_an_anchor_whose_genesis_its_peer_cannot_send() {
    use casper::rust::engine::engine::Engine;
    use models::casper::BlockRequestProto;
    use models::rust::casper::protocol::casper_message::{ApprovedBlockCandidate, FinalizedFloor};

    let fixture = TestFixture::new().await;
    InitializingSpec::before_each(&fixture);
    let genesis = pruned_genesis();
    fixture
        .rp_conf_ask
        .chain_id
        .set_once(genesis.block_hash.clone())
        .expect("pin the genesis");
    let mut anchor = models::rust::block_implicits::get_random_block_default();
    anchor.header.parents_hash_list = vec![Bytes::from(vec![0xcd; 32])];
    anchor.header.chain_id = genesis.block_hash.clone();
    anchor.shard_id = fixture.casper_shard_conf.shard_name.clone();
    anchor.body.state.block_number = 10_000;
    anchor.body.state.bonds = genesis.body.state.bonds.clone();
    anchor.body.state.floor = Some(FinalizedFloor {
        floor_hash: Bytes::from(vec![0xcd; 32]),
        floor_number: 9_999,
        frontier_hash: Bytes::from(vec![0xcd; 32]),
        frontier_number: 9_999,
    });
    let anchor = fixture.validator_id.sign_block(&anchor);
    let approved = ApprovedBlock {
        candidate: ApprovedBlockCandidate {
            block: anchor.clone(),
            required_sigs: 0,
        },
        sigs: vec![],
        anchor_proof: Some(super::setup::witnessed(&genesis, &anchor)),
    };
    let engine = engine_on_an_empty_dag(&fixture, None).await;

    tokio::time::timeout(
        std::time::Duration::from_secs(30),
        engine.handle(
            fixture.local.clone(),
            CasperMessage::ApprovedBlock(approved),
        ),
    )
    .await
    .expect("the anchor is refused once no genesis block comes")
    .expect("approved block handling");
    let asked: Vec<Bytes> = sent(&fixture, "BlockRequest")
        .iter()
        .map(|content| {
            BlockRequestProto::decode(content.as_ref())
                .expect("BlockRequest")
                .hash
        })
        .collect();
    assert_eq!(asked, vec![genesis.block_hash.clone()]);
    assert!(
        sent(&fixture, "StoreItemsMessageRequest").is_empty(),
        "no restore starts"
    );
    InitializingSpec::after_each(&fixture);
}

/// The record of `genesis`'s committee handed off to itself at `epoch`,
/// signed by `signers` of the default validators.
fn handoff_record(
    genesis: &BlockMessage,
    epoch: i64,
    signers: usize,
) -> models::rust::casper::protocol::casper_message::HandoffRecord {
    use casper::rust::util::proto_util;
    use casper::rust::validator_identity::ValidatorIdentity;
    use models::rust::block_implicits::get_random_block_default;
    use models::rust::casper::protocol::casper_message::{HandoffRecord, Statement};

    let committee = genesis.body.state.bonds.clone();
    let handoff = Statement::CommitteeHandoff {
        epoch,
        committee_root: Bytes::copy_from_slice(&proto_util::bonds_root(&committee)),
    };
    let (commitments, handoff_proofs) = crate::util::genesis_builder::DEFAULT_VALIDATOR_KEY_PAIRS
        .iter()
        .take(signers)
        .map(|(secret, _)| {
            let mut block = get_random_block_default();
            block.header.chain_id = genesis.block_hash.clone();
            block.body.statements = vec![handoff.clone()];
            let block = ValidatorIdentity::new(secret).sign_block(&block);
            (
                proto_util::block_commitment(&block),
                proto_util::statement_proof(&block.body.statements, &handoff)
                    .expect("the block carries the handoff"),
            )
        })
        .unzip();
    HandoffRecord {
        epoch,
        committee,
        commitments,
        unheard: Vec::new(),
        handoff_proofs,
    }
}

/// A joiner given an anchor whose proof names handoff records up to
/// `last_record_epoch` asks the sender for them; the sender answers each
/// request with the next of `pages`, each after a stranger sends a forged
/// page. Returns the ranges asked for and whether the joiner went on to
/// restore the anchor.
async fn join_with_record_pages(
    fixture: &TestFixture,
    shard_epoch_length: i32,
    last_record_epoch: i64,
    pages: Vec<Vec<models::rust::casper::protocol::casper_message::HandoffRecord>>,
) -> (Vec<(i64, i64)>, bool) {
    use casper::rust::engine::engine::Engine;
    use models::casper::HandoffRecordsRequestProto;
    use models::rust::block_implicits::get_random_block;
    use models::rust::casper::protocol::casper_message::{
        ApprovedBlockCandidate, FinalizedFloor, HandoffRecordsResponse,
    };

    let genesis = fixture.genesis.clone();
    fixture
        .rp_conf_ask
        .chain_id
        .set_once(genesis.block_hash.clone())
        .expect("pin the genesis");
    let floor_number = i64::from(shard_epoch_length) * 4;
    let mut anchor = get_random_block(
        Some(floor_number + 1),
        None,
        None,
        Some(fixture.genesis.body.state.post_state_hash.clone()),
        None,
        None,
        None,
        Some(vec![Bytes::from(vec![0xcd; 32])]),
        Some(vec![]),
        Some(vec![]),
        Some(vec![]),
        Some(vec![]),
        Some(fixture.casper_shard_conf.shard_name.clone()),
        None,
    );
    anchor.header.chain_id = genesis.block_hash.clone();
    anchor.body.state.bonds = genesis.body.state.bonds.clone();
    anchor.body.state.floor = Some(FinalizedFloor {
        floor_hash: Bytes::from(vec![0xcd; 32]),
        floor_number,
        frontier_hash: Bytes::from(vec![0xcd; 32]),
        frontier_number: floor_number,
    });
    let anchor = fixture.validator_id.sign_block(&anchor);
    let mut proof = super::setup::witnessed(&genesis, &anchor);
    proof.last_record_epoch = last_record_epoch;
    let approved_block = ApprovedBlock {
        candidate: ApprovedBlockCandidate {
            block: anchor,
            required_sigs: 0,
        },
        sigs: vec![],
        anchor_proof: Some(proof),
    };

    let engine = engine_on_an_empty_dag(fixture, None).await;
    let joining = tokio::spawn({
        let (engine, sender) = (engine.clone(), fixture.local.clone());
        async move {
            engine
                .handle(sender, CasperMessage::ApprovedBlock(approved_block))
                .await
        }
    });
    // The joiner first asks for the genesis it pins, to read the shard's rules.
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while sent(fixture, "BlockRequest").is_empty() {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the joiner asks for its genesis");
    engine
        .handle(
            fixture.local.clone(),
            CasperMessage::BlockMessage(genesis.clone()),
        )
        .await
        .expect("genesis handling");
    let mut asked = Vec::new();
    for page in pages {
        let request = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            loop {
                if let Some(content) = sent(fixture, "HandoffRecordsRequest").get(asked.len()) {
                    return HandoffRecordsRequestProto::decode(content.as_ref())
                        .expect("HandoffRecordsRequest");
                }
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the joiner asks for the next page");
        asked.push((request.after_epoch, request.up_to_epoch));
        engine
            .handle(
                stranger(),
                CasperMessage::HandoffRecordsResponse(HandoffRecordsResponse {
                    records: vec![handoff_record(&genesis, request.after_epoch + 1, 1)],
                }),
            )
            .await
            .expect("stranger's page handling");
        engine
            .handle(
                fixture.local.clone(),
                CasperMessage::HandoffRecordsResponse(HandoffRecordsResponse { records: page }),
            )
            .await
            .expect("page handling");
    }
    // A restore asks for the anchor's blocks; the genesis asked for first does
    // not count.
    let restoring = || {
        sent(fixture, "BlockRequest").iter().any(|content| {
            models::casper::BlockRequestProto::decode(content.as_ref())
                .expect("BlockRequest")
                .hash
                != genesis.block_hash
        })
    };
    let restored = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while !restoring() && !joining.is_finished() {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await
    .is_ok()
        && restoring();
    joining.abort();
    (asked, restored)
}

/// A joiner follows the handoff records its anchor's proof names a page at a
/// time, asking again after each page until it reaches the named epoch, and
/// then restores the anchor.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_joiner_follows_its_anchors_handoff_records_page_by_page() {
    let fixture = TestFixture::new().await;
    InitializingSpec::before_each(&fixture);
    let genesis = fixture.genesis.clone();
    let epoch_length = genesis_epoch_length(&fixture).await;
    let (asked, restored) = join_with_record_pages(&fixture, epoch_length, 3, vec![
        vec![handoff_record(&genesis, 2, 4)],
        vec![handoff_record(&genesis, 3, 4)],
    ])
    .await;
    assert_eq!(asked, vec![(0, 3), (2, 3)]);
    assert!(
        restored,
        "the anchor is restored once its records are followed"
    );
    InitializingSpec::after_each(&fixture);
}

/// The epoch length the fixture's genesis holds.
async fn genesis_epoch_length(fixture: &TestFixture) -> i32 {
    fixture
        .runtime_manager
        .chain_parameters(&fixture.genesis.body.state.post_state_hash)
        .await
        .expect("genesis holds the chain parameters")
        .epoch_length
}

/// A joiner fetches the history its shard's rules read: a block the retention
/// window its pinned genesis's parameters give still covers, deeper than the
/// parent depth, gc buffer and deploy lifespan reach, has its parent
/// requested.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_joiner_sizes_its_restore_window_by_its_shards_parameters() {
    use casper::rust::engine::engine::Engine;
    use models::rust::block_implicits::get_random_block;
    use models::rust::casper::protocol::casper_message::{ApprovedBlockCandidate, FinalizedFloor};

    let fixture = TestFixture::new().await;
    InitializingSpec::before_each(&fixture);
    let genesis = fixture.genesis.clone();
    fixture
        .rp_conf_ask
        .chain_id
        .set_once(genesis.block_hash.clone())
        .expect("pin the genesis");

    let block_at = |number: i64, parents: Vec<Bytes>| {
        let mut block = get_random_block(
            Some(number),
            None,
            None,
            Some(genesis.body.state.post_state_hash.clone()),
            None,
            None,
            None,
            Some(parents),
            Some(vec![]),
            Some(vec![]),
            Some(vec![]),
            Some(vec![]),
            Some(fixture.casper_shard_conf.shard_name.clone()),
            None,
        );
        block.header.chain_id = genesis.block_hash.clone();
        block.body.state.bonds = genesis.body.state.bonds.clone();
        block
    };
    let chain = fixture
        .runtime_manager
        .chain_parameters(&genesis.body.state.post_state_hash)
        .await
        .expect("genesis holds the chain parameters");
    let buffer = i64::from(fixture.casper_shard_conf.mergeable_channels_gc_depth_buffer);
    let lifespan_reach = i64::from(chain.max_parent_depth) + buffer + chain.deploy_lifespan;
    let window = chain.leaky_bucket.retention_window_blocks + buffer;
    assert!(
        lifespan_reach + 1 < window,
        "the shard's epoch makes its retention window deeper than its deploy lifespan"
    );
    let depth = lifespan_reach + 1;
    let anchor_number = window + 10;
    let below_parent = Bytes::from(vec![0xab; 32]);
    let parent = fixture
        .validator_id
        .sign_block(&block_at(anchor_number - depth, vec![below_parent.clone()]));
    let mut anchor = block_at(anchor_number, vec![parent.block_hash.clone()]);
    anchor.body.state.floor = Some(FinalizedFloor {
        floor_hash: Bytes::from(vec![0xcd; 32]),
        floor_number: anchor_number - 1,
        frontier_hash: Bytes::from(vec![0xcd; 32]),
        frontier_number: anchor_number - 1,
    });
    let anchor = fixture.validator_id.sign_block(&anchor);
    let approved_block = ApprovedBlock {
        candidate: ApprovedBlockCandidate {
            block: anchor.clone(),
            required_sigs: 0,
        },
        sigs: vec![],
        anchor_proof: Some(super::setup::witnessed(&genesis, &anchor)),
    };

    let requested = |hash: &Bytes| {
        sent(&fixture, "BlockRequest").iter().any(|content| {
            models::casper::BlockRequestProto::decode(content.as_ref())
                .expect("BlockRequest")
                .hash
                == *hash
        })
    };
    let wait_for_request = |hash: Bytes| {
        let requested = &requested;
        async move {
            tokio::time::timeout(std::time::Duration::from_secs(10), async {
                while !requested(&hash) {
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                }
            })
            .await
            .is_ok()
        }
    };

    let engine = engine_on_an_empty_dag(&fixture, None).await;
    let joining = tokio::spawn({
        let (engine, sender) = (engine.clone(), fixture.local.clone());
        async move {
            engine
                .handle(sender, CasperMessage::ApprovedBlock(approved_block))
                .await
        }
    });
    assert!(
        wait_for_request(genesis.block_hash.clone()).await,
        "the joiner asks for its genesis"
    );
    engine
        .handle(
            fixture.local.clone(),
            CasperMessage::BlockMessage(genesis.clone()),
        )
        .await
        .expect("genesis handling");
    assert!(
        wait_for_request(anchor.block_hash.clone()).await,
        "the restore asks for the anchor"
    );
    engine
        .handle(
            fixture.local.clone(),
            CasperMessage::BlockMessage(anchor.clone()),
        )
        .await
        .expect("anchor handling");
    let sent_so_far = || {
        fixture
            .transport_layer
            .get_all_requests()
            .iter()
            .filter_map(|request| match &request.msg.message {
                Some(ProtocolMessage::Packet(packet)) if packet.type_id == "BlockRequest" => {
                    Some(hex::encode(
                        models::casper::BlockRequestProto::decode(packet.content.as_ref())
                            .expect("BlockRequest")
                            .hash,
                    ))
                }
                Some(ProtocolMessage::Packet(packet)) => Some(packet.type_id.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert!(
        wait_for_request(parent.block_hash.clone()).await,
        "the restore asks for the anchor's parent {}; sent {:?}, joining finished {}",
        hex::encode(&parent.block_hash),
        sent_so_far(),
        joining.is_finished()
    );
    engine
        .handle(
            fixture.local.clone(),
            CasperMessage::BlockMessage(parent.clone()),
        )
        .await
        .expect("parent handling");
    let fetched_below = wait_for_request(below_parent).await;
    joining.abort();
    InitializingSpec::after_each(&fixture);
    assert!(
        fetched_below,
        "a block {depth} below the anchor is inside the shard's retention window, so its \
         parent is fetched"
    );
}

/// A page whose record is signed by too little of the committee before it
/// proves nothing, and the joiner does not restore the anchor.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_joiner_refuses_an_anchor_whose_handoff_records_do_not_verify() {
    let fixture = TestFixture::new().await;
    InitializingSpec::before_each(&fixture);
    let genesis = fixture.genesis.clone();
    let epoch_length = genesis_epoch_length(&fixture).await;
    let (asked, restored) =
        join_with_record_pages(&fixture, epoch_length, 2, vec![vec![handoff_record(
            &genesis, 2, 1,
        )]])
        .await;
    assert_eq!(asked, vec![(0, 2)]);
    assert!(
        !restored,
        "an anchor whose record does not verify is refused"
    );
    InitializingSpec::after_each(&fixture);
}

#[tokio::test]
async fn init_keeps_requesting_while_the_bootstrap_cannot_be_reached() {
    let fixture = TestFixture::new().await;
    InitializingSpec::before_each(&fixture);
    assert_eq!(
        fixture.rp_conf_ask.bootstrap.as_ref(),
        Some(&fixture.rp_conf_ask.local),
        "the fixture node is its own bootstrap"
    );

    let the_init = Arc::new(|| {
        Box::pin(async { Ok(()) }) as Pin<Box<dyn Future<Output = Result<(), CasperError>> + Send>>
    });
    let engine_cell = Arc::new(EngineCell::init());
    let engine = create_initializing_engine(&fixture, the_init, engine_cell)
        .await
        .expect("Failed to create Initializing engine");

    fixture.transport_layer.reset();
    fixture.transport_layer.set_responses(|_peer, _protocol| {
        Err(comm::rust::errors::CommError::PeerUnavailable(
            "TCP connection failed".to_string(),
        ))
    });

    tokio::time::pause();
    let outcome = tokio::time::timeout(std::time::Duration::from_secs(60), {
        use casper::rust::engine::engine::Engine;
        engine.init()
    })
    .await;

    assert!(
        outcome.is_err(),
        "init returned although the bootstrap never accepted a send: {outcome:?}. The bootstrap request is now bounded; update this test with option (c) of issue #1120"
    );
    assert!(
        fixture.transport_layer.request_count() >= 6,
        "init retried {} times in 60 s",
        fixture.transport_layer.request_count()
    );
    InitializingSpec::after_each(&fixture);
}
