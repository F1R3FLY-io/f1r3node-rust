use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use casper::rust::casper::{hash_set_casper, MultiParentCasper};
use casper::rust::engine::casper_launch::{CasperLaunch, CasperLaunchImpl};
use casper::rust::engine::engine_cell::EngineCell;
use casper::rust::estimator::Estimator;
use casper::rust::heartbeat_signal::{
    install_heartbeat_signal, new_heartbeat_signal_ref, HeartbeatSignal,
};
use casper::rust::util::construct_deploy::basic_deploy_data;
use casper::rust::util::rspace_history_gc::prune_history_once;
use casper::rust::util::token_metadata_check::read_on_chain_fault_tolerance_threshold_ppm;
use comm::rust::errors::CommError;
use comm::rust::peer_node::{Endpoint, NodeIdentifier, PeerNode};
use models::casper::ApprovedBlockRequestProto;
use models::routing::protocol::Message as ProtocolMessage;
use prost::bytes::Bytes;
use prost::Message;
use rspace_plus_plus::rspace::history::Either;
use shared::rust::shared::f1r3fly_events::F1r3flyEvents;

use crate::engine::setup::{
    launcher, launcher_with_conf, launcher_with_heartbeat, minimal_casper_conf,
    stored_approved_block, TestFixture,
};
use crate::helper::test_node::{ShardOverrides, TestNode};
use crate::util::genesis_builder::GenesisBuilder;

#[tokio::test]
async fn only_a_new_admitted_deploy_wakes_an_enabled_heartbeat() {
    #[derive(Default)]
    struct WakeCounter(AtomicUsize);

    impl HeartbeatSignal for WakeCounter {
        fn trigger_wake(&self) { self.0.fetch_add(1, Ordering::Relaxed); }
    }

    for enabled in [false, true] {
        let fixture = TestFixture::new().await;
        stored_approved_block(&fixture);
        let engine_cell = Arc::new(EngineCell::init());
        let signal = new_heartbeat_signal_ref();
        let wakes = Arc::new(WakeCounter::default());
        assert!(install_heartbeat_signal(&signal, wakes.clone()));
        let launch = launcher_with_heartbeat(
            &fixture,
            fixture.rp_conf_ask.clone(),
            engine_cell.clone(),
            signal,
            enabled,
        );

        tokio::time::timeout(Duration::from_secs(60), launch.launch())
            .await
            .expect("launch returns")
            .expect("launch succeeds");
        let casper = engine_cell
            .get()
            .await
            .with_casper()
            .expect("node is Running");
        let deploy = basic_deploy_data(24, None, Some(fixture.genesis.shard_id.clone())).unwrap();
        assert!(matches!(
            casper.deploy(deploy.clone(), None).unwrap(),
            Either::Right(_)
        ));
        assert_eq!(wakes.0.load(Ordering::Relaxed), usize::from(enabled));
        assert!(matches!(
            casper.deploy(deploy, None).unwrap(),
            Either::Left(_)
        ));
        assert_eq!(wakes.0.load(Ordering::Relaxed), usize::from(enabled));
    }
}

fn approved_block_requests(fixture: &TestFixture) -> Vec<PeerNode> {
    let expected = Bytes::from(
        ApprovedBlockRequestProto {
            identifier: "".to_string(),
            trim_state: true,
        }
        .encode_to_vec(),
    );
    fixture
        .transport_layer
        .get_all_requests()
        .into_iter()
        .filter(|request| {
            matches!(&request.msg.message, Some(ProtocolMessage::Packet(packet)) if packet.content == expected)
        })
        .map(|request| request.peer)
        .collect()
}

/// A validator that restarts on its stored chain resumes it. The restart
/// starts no recovery, whatever its signing record holds: it first asks its
/// peers. A recovery a restore had started is still there after the restart.
#[tokio::test]
async fn a_validator_resuming_its_stored_chain_starts_no_recovery_and_keeps_a_pending_one() {
    use casper::rust::signing_record::SigningRecord;
    use models::rust::casper::protocol::casper_message::RecoveryState;

    for pending in [None, Some(vec![7u8; 32])] {
        let fixture = TestFixture::new().await;
        stored_approved_block(&fixture);
        let pending = pending.map(|recovery_id| RecoveryState {
            recovery_id: recovery_id.into(),
            anchor_hash: fixture.genesis.block_hash.clone(),
        });
        if let Some(state) = &pending {
            fixture
                .block_store
                .put_recovery_state(state)
                .expect("recovery state");
        }
        let directory = tempfile::tempdir().expect("temporary directory");
        let record = Arc::new(
            SigningRecord::open(
                &directory.path().join("record"),
                &fixture.validator_id.public_key.bytes,
            )
            .expect("record"),
        );
        let mut conf = minimal_casper_conf();
        conf.validator_private_key = Some(hex::encode(&fixture.validator_id.private_key.bytes));
        let engine_cell = Arc::new(EngineCell::init());
        let launch = CasperLaunchImpl::new(
            fixture.transport_layer.clone(),
            fixture.rp_conf_ask.clone(),
            fixture.connections_cell.clone(),
            fixture.last_approved_block.clone(),
            fixture.event_publisher.clone(),
            engine_cell.clone(),
            fixture.block_store.clone(),
            fixture.block_dag_storage.clone(),
            fixture.deploy_storage.clone(),
            fixture.rejected_deploy_buffer.clone(),
            fixture.rspace_state_manager.clone(),
            fixture.runtime_manager.clone(),
            fixture.estimator.clone(),
            fixture.ingest.clone(),
            conf,
            Some(record),
            true,
            true,
            new_heartbeat_signal_ref(),
            false,
            false,
            Vec::new(),
            None,
        );

        tokio::time::timeout(Duration::from_secs(60), launch.launch())
            .await
            .expect("launch returns")
            .expect("launch succeeds");
        let casper = engine_cell
            .get()
            .await
            .with_casper()
            .expect("the resumed node is Running");
        assert_eq!(
            fixture.block_store.get_recovery_state().expect("store"),
            pending,
            "a restart neither starts a recovery nor drops one"
        );
        let asked = casper.recovery_intent().expect("intent").expect("it asks");
        assert_eq!(
            asked.anchor_hash,
            pending.map(|state| state.anchor_hash).unwrap_or_default(),
            "it asks peers for the last block they hold, or, recovering, to commit to it"
        );
    }
}

#[tokio::test]
async fn a_node_that_is_its_own_bootstrap_resumes_without_probing_itself() {
    use casper::rust::v6::resource_policy::PROTOCOL_V1;

    let fixture = TestFixture::at_protocol(Some(PROTOCOL_V1)).await;
    stored_approved_block(&fixture);
    let mut rp_conf = fixture.rp_conf_ask.clone();
    rp_conf.bootstrap = Some(PeerNode {
        id: rp_conf.local.id.clone(),
        endpoint: Endpoint::new("rnode.bootstrap".to_string(), 40400, 40404),
    });
    fixture.transport_layer.reset();
    fixture.transport_layer.set_responses(|_peer, _protocol| {
        Err(CommError::PeerUnavailable(
            "TCP connection failed".to_string(),
        ))
    });
    let engine_cell = Arc::new(EngineCell::init());
    let launch = launcher(&fixture, rp_conf, engine_cell.clone());

    tokio::time::pause();
    let outcome = tokio::time::timeout(Duration::from_secs(60), launch.launch()).await;

    assert!(
        matches!(outcome, Ok(Ok(()))),
        "launch did not resume within 60 s: {outcome:?}"
    );
    let casper = engine_cell
        .get()
        .await
        .with_casper()
        .expect("the resumed node is Running");
    assert_eq!(casper.casper_shard_conf().casper_version, PROTOCOL_V1);
    assert!(casper.v6_engine().is_none());
    assert!(
        approved_block_requests(&fixture).is_empty(),
        "the node sent an ApprovedBlockRequest to itself"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_resumes_from_its_stored_approved_block_after_history_pruning_passes_it() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(
            GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1)),
        ))
        .await
        .expect("genesis");
    let approved_block = genesis.genesis_block.clone();
    let shard_id = approved_block.shard_id.clone();
    let mut node = TestNode::create_network_with_overrides(genesis, 1, ShardOverrides {
        own_rspace: true,
        ..Default::default()
    })
    .await
    .expect("standalone node")
    .into_iter()
    .next()
    .expect("one node");
    for seed in 0..4 {
        let deploy = basic_deploy_data(seed, None, Some(shard_id.clone())).expect("deploy");
        node.add_block_from_deploys(&[deploy])
            .await
            .expect("block is added");
    }

    let dag = node
        .block_dag_storage
        .get_representation()
        .expect("dag representation");
    let lfb = node
        .block_store
        .get(&dag.last_finalized_block())
        .expect("block store read")
        .expect("the LFB is held");
    assert!(
        lfb.body.state.block_number >= 2,
        "the LFB must sit at least two blocks above genesis for the retention floor to pass it, \
         got height {}",
        lfb.body.state.block_number
    );

    let runtime_manager = Arc::new(node.runtime_manager.clone());
    read_on_chain_fault_tolerance_threshold_ppm(
        &runtime_manager,
        &approved_block.body.state.post_state_hash,
    )
    .await
    .expect("the approved block's state answers before the pruner runs");
    let shard_conf = node.casper.casper_shard_conf().clone();
    let mut prune_conf = shard_conf.clone();
    prune_conf.enable_history_pruning = true;
    prune_conf.max_parent_depth = 0;
    prune_conf.mergeable_channels_gc_depth_buffer = 0;
    for _ in 0..3 {
        prune_history_once(&dag, &node.block_store, &runtime_manager, &prune_conf)
            .expect("history pruning pass");
    }
    assert!(
        read_on_chain_fault_tolerance_threshold_ppm(
            &runtime_manager,
            &approved_block.body.state.post_state_hash,
        )
        .await
        .is_err(),
        "the pruner swept the approved block's state"
    );

    let ingest = node.ingest.lock().await.handle();
    let resumed = hash_set_casper(
        ingest,
        F1r3flyEvents::new(),
        runtime_manager,
        Estimator::apply(),
        node.block_store.clone(),
        node.block_dag_storage.clone(),
        (*node.deploy_storage).clone(),
        node.rejected_deploy_buffer.clone(),
        None,
        None,
        shard_conf,
        approved_block,
        new_heartbeat_signal_ref(),
    )
    .await;
    if let Err(err) = resumed {
        panic!("the node cannot resume from its stored approved block: {err:?}");
    }
}

#[tokio::test]
async fn the_horizon_probe_measures_the_window_with_the_chains_parameters() {
    use models::rust::casper::protocol::casper_message::{
        ApprovedBlock, ApprovedBlockCandidate, CasperMessage, FinalizedFloor,
    };
    use shared::rust::tracing_init::EventCapture;

    const WITHIN: &str = "Startup horizon probe: stored state is within window";
    const BELOW: &str = "Startup horizon probe: stored state is below peers' GC horizon";

    let capture = EventCapture::new();
    let _guard = capture.install();
    let fixture = TestFixture::new().await;
    stored_approved_block(&fixture);
    let bootstrap = PeerNode {
        id: NodeIdentifier {
            key: Bytes::from_static(b"another-bootstrap"),
        },
        endpoint: Endpoint::new("rnode.bootstrap".to_string(), 40400, 40404),
    };
    let mut rp_conf = fixture.rp_conf_ask.clone();
    rp_conf.bootstrap = Some(bootstrap.clone());
    fixture.transport_layer.reset();
    fixture
        .transport_layer
        .set_responses(|_peer, _protocol| Ok(()));
    let mut conf = minimal_casper_conf();
    conf.enable_block_store_gc = true;
    conf.max_parent_depth = 100;
    let engine_cell = Arc::new(EngineCell::init());
    let launch = launcher_with_conf(&fixture, rp_conf, engine_cell.clone(), conf);
    tokio::time::timeout(Duration::from_secs(60), launch.launch())
        .await
        .expect("launch returns")
        .expect("launch succeeds");

    let genesis = &fixture.genesis;
    let mut anchor = models::rust::block_implicits::get_random_block_default();
    anchor.header.parents_hash_list = vec![Bytes::from(vec![0xcd; 32])];
    anchor.header.chain_id = genesis.block_hash.clone();
    anchor.shard_id = genesis.shard_id.clone();
    anchor.body.state.block_number = 101;
    anchor.body.state.bonds = genesis.body.state.bonds.clone();
    anchor.body.state.floor = Some(FinalizedFloor {
        floor_hash: Bytes::from(vec![0xcd; 32]),
        floor_number: 100,
        frontier_hash: Bytes::from(vec![0xcd; 32]),
        frontier_number: 100,
    });
    let anchor = fixture.validator_id.sign_block(&anchor);
    let approved = CasperMessage::ApprovedBlock(ApprovedBlock {
        candidate: ApprovedBlockCandidate {
            block: anchor.clone(),
            required_sigs: 0,
        },
        sigs: vec![],
        anchor_proof: Some(crate::engine::setup::witnessed(genesis, &anchor)),
    });
    let initializing = engine_cell.get().await;
    let restore = tokio::spawn(async move { initializing.handle(bootstrap, approved).await });
    let decided = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            if !capture.with_message(WITHIN).is_empty() || !capture.with_message(BELOW).is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    restore.abort();

    assert!(decided.is_ok(), "the horizon probe made no decision");
    assert!(
        capture.with_message(WITHIN).is_empty() && !capture.with_message(BELOW).is_empty(),
        "with the chain's max-parent-depth of 15 the peer floor at 100 leaves this node's latest \
         block below the window; a local max-parent-depth of 100 must not decide it"
    );
}

#[tokio::test]
async fn a_protocol_7_node_takes_its_deploy_limits_from_the_resource_policy() {
    use casper::rust::v6::resource_policy::{
        DEFAULT_DEMAND_CAP, DEFAULT_MAX_ENVELOPES, PROTOCOL_V7,
    };

    let fixture = TestFixture::at_protocol(Some(PROTOCOL_V7)).await;
    stored_approved_block(&fixture);
    let mut rp_conf = fixture.rp_conf_ask.clone();
    rp_conf.bootstrap = Some(PeerNode {
        id: rp_conf.local.id.clone(),
        endpoint: Endpoint::new("rnode.bootstrap".to_string(), 40400, 40404),
    });
    fixture.transport_layer.reset();
    fixture.transport_layer.set_responses(|_peer, _protocol| {
        Err(CommError::PeerUnavailable(
            "TCP connection failed".to_string(),
        ))
    });
    let engine_cell = Arc::new(EngineCell::init());
    let launch = launcher(&fixture, rp_conf, engine_cell.clone());

    tokio::time::pause();
    let outcome = tokio::time::timeout(Duration::from_secs(60), launch.launch()).await;
    assert!(
        matches!(outcome, Ok(Ok(()))),
        "launch did not resume within 60 s: {outcome:?}"
    );
    let engine = engine_cell.get().await;
    let casper = engine.with_casper().expect("the resumed node is Running");
    assert_eq!(casper.casper_shard_conf().casper_version, PROTOCOL_V7);
    assert!(casper.v6_engine().is_some());
    assert_eq!(
        casper.casper_shard_conf().max_phlo_limit,
        DEFAULT_DEMAND_CAP
    );
    assert_ne!(
        fixture.casper_shard_conf.max_user_deploys_per_block as usize,
        DEFAULT_MAX_ENVELOPES
    );
    assert_eq!(
        casper.casper_shard_conf().max_user_deploys_per_block as usize,
        DEFAULT_MAX_ENVELOPES
    );
}

#[tokio::test]
async fn a_node_refuses_a_protocol_6_approved_block() {
    let fixture = TestFixture::at_protocol(Some(6)).await;
    stored_approved_block(&fixture);
    let mut rp_conf = fixture.rp_conf_ask.clone();
    rp_conf.bootstrap = Some(PeerNode {
        id: rp_conf.local.id.clone(),
        endpoint: Endpoint::new("rnode.bootstrap".to_string(), 40400, 40404),
    });
    fixture.transport_layer.reset();
    fixture.transport_layer.set_responses(|_peer, _protocol| {
        Err(CommError::PeerUnavailable(
            "TCP connection failed".to_string(),
        ))
    });
    let engine_cell = Arc::new(EngineCell::init());
    let launch = launcher(&fixture, rp_conf, engine_cell.clone());

    tokio::time::pause();
    let outcome = tokio::time::timeout(Duration::from_secs(60), launch.launch()).await;
    let err = match outcome {
        Ok(Err(err)) => err.to_string(),
        other => panic!("launch must refuse a protocol 6 approved block, got {other:?}"),
    };
    assert!(err.contains("protocol 6 is not supported"), "{err}");
    assert!(err.contains("fresh genesis"), "{err}");
    assert!(engine_cell.get().await.with_casper().is_none());
}

#[tokio::test]
async fn a_node_with_another_bootstrap_still_probes_it_before_resuming() {
    let fixture = TestFixture::new().await;
    stored_approved_block(&fixture);
    let bootstrap = PeerNode {
        id: NodeIdentifier {
            key: Bytes::from_static(b"another-bootstrap"),
        },
        endpoint: Endpoint::new("rnode.bootstrap".to_string(), 40400, 40404),
    };
    let mut rp_conf = fixture.rp_conf_ask.clone();
    rp_conf.bootstrap = Some(bootstrap.clone());
    fixture.transport_layer.reset();
    fixture
        .transport_layer
        .set_responses(|_peer, _protocol| Ok(()));
    let engine_cell = Arc::new(EngineCell::init());
    let launch = launcher(&fixture, rp_conf, engine_cell.clone());

    tokio::time::pause();
    let outcome = tokio::time::timeout(Duration::from_secs(60), launch.launch()).await;

    assert!(matches!(outcome, Ok(Ok(()))), "launch failed: {outcome:?}");
    let probed = approved_block_requests(&fixture);
    assert!(
        !probed.is_empty() && probed.iter().all(|peer| *peer == bootstrap),
        "the horizon probe goes to the bootstrap: {probed:?}"
    );
    assert!(
        engine_cell.get().await.with_casper().is_none(),
        "the node waits in Initializing for the probe answer"
    );
}
