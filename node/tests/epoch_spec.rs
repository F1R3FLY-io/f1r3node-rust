#![cfg(feature = "cbc-casper")]

use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

use axum::body::{to_bytes, Body};
use axum::http::{Request, StatusCode};
use axum::Router;
use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use casper::rust::api::block_report_api::BlockReportAPI;
use casper::rust::casper::test_helpers::TestCasperWithSnapshot;
use casper::rust::engine::engine_cell::EngineCell;
use casper::rust::engine::engine_with_casper::EngineWithCasper;
use casper::rust::report_store::ReportStore;
use casper::rust::safety_oracle::CliqueOracleImpl;
use comm::rust::discovery::node_discovery::NodeDiscovery;
use comm::rust::peer_node::{NodeIdentifier, PeerNode};
use comm::rust::rp::connect::ConnectionsCell;
use comm::rust::rp::rp_conf::{RPConf, RPConfCell};
use models::rust::block_metadata::BlockMetadata;
use node::rust::consensus::casper::api::admin_web_api::AdminWebApiImpl;
use node::rust::consensus::casper::api::web_api::WebApiImpl;
use node::rust::consensus::casper::web::shared_handlers::AppState;
use node::rust::consensus::casper::web::web_api_routes::WebApiRoutes;
use rspace_plus_plus::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore;
use serde_json::Value;
use shared::rust::shared::f1r3fly_events::F1r3flyEvents;
use tower::ServiceExt;

struct StubNodeDiscovery;

#[async_trait::async_trait]
impl NodeDiscovery for StubNodeDiscovery {
    async fn discover(&self) -> Result<(), comm::rust::errors::CommError> { Ok(()) }

    fn peers(&self) -> Result<Vec<PeerNode>, comm::rust::errors::CommError> { Ok(vec![]) }

    fn remove_peer(&self, _: &PeerNode) -> Result<(), comm::rust::errors::CommError> { Ok(()) }
}

async fn epoch_router(chain_quarantine: i32, local_quarantine: i32) -> (Router, String) {
    let engine_cell = EngineCell::init();
    let mut block = models::rust::block_implicits::get_random_block_default();
    block.block_hash = vec![0x11; 32].into();
    block.body.state.block_number = 34;
    block.body.deploys.clear();
    block.body.system_deploys.clear();
    block.header.parents_hash_list.clear();
    block.justifications.clear();
    let block_hash = hex::encode(&block.block_hash);
    let mut snapshot = TestCasperWithSnapshot::create_empty_snapshot();
    let mut dag = snapshot.dag.detached_fixture().unwrap();
    dag.dag_set.insert(block.block_hash.clone());
    dag.finalized_blocks_set.insert(block.block_hash.clone());
    dag.block_number_map.insert(block.block_hash.clone(), 34);
    dag.height_map
        .entry(34)
        .or_default()
        .insert(block.block_hash.clone());
    dag.last_finalized_block_hash = block.block_hash.clone();
    dag.block_metadata_index
        .write()
        .add(BlockMetadata::from_block(
            &block,
            None,
            Some(true),
            Some(true),
        ))
        .unwrap();
    snapshot.last_finalized_block = block.block_hash.clone();
    snapshot.dag = dag.build();
    snapshot.on_chain_state.shard_conf.epoch_length = 9;
    snapshot.on_chain_state.shard_conf.quarantine_length = chain_quarantine;
    let casper = Arc::new(TestCasperWithSnapshot::new(snapshot, block));
    engine_cell
        .set(Arc::new(EngineWithCasper::new(casper)))
        .await;

    let local = PeerNode::new(
        NodeIdentifier::new("0a0b0c0d00000000000000000000000000000000").unwrap(),
        "localhost".into(),
        40400,
        40404,
    );
    let block_report_api = BlockReportAPI::new(
        casper::rust::reporting_casper::noop(),
        ReportStore::new(Arc::new(InMemoryKeyValueStore::new())),
        engine_cell.clone(),
        KeyValueBlockStore::new(
            Arc::new(InMemoryKeyValueStore::new()),
            Arc::new(InMemoryKeyValueStore::new()),
        ),
        CliqueOracleImpl,
        false,
    );
    let rp_conf_cell = RPConfCell::new(RPConf::new(
        local,
        "testnet".into(),
        comm::rust::rp::chain_id::ChainIdCell::unknown(),
        None,
        Duration::from_secs(1),
        8,
        2,
    ));
    let connections = ConnectionsCell::new();
    let discovery: Arc<dyn NodeDiscovery + Send + Sync> = Arc::new(StubNodeDiscovery);
    let engine_cell = Arc::new(engine_cell);
    let web_api = WebApiImpl::new(
        10,
        false,
        "testnet".into(),
        "root".into(),
        1.into(),
        "F1R3".into(),
        "F1R3".into(),
        8,
        false,
        false,
        block_report_api.clone(),
        models::rhoapi::Par::default(),
        engine_cell.clone(),
        rp_conf_cell.clone(),
        connections.clone(),
        discovery.clone(),
        None,
        10000,
        local_quarantine,
        Arc::new(AtomicBool::new(true)),
    );
    let events = F1r3flyEvents::new();
    let state = AppState::new(
        Arc::new(AdminWebApiImpl::new(None, None, engine_cell)),
        Arc::new(web_api),
        Arc::new(block_report_api),
        rp_conf_cell,
        Arc::new(connections),
        discovery,
        Arc::new(events.consume()),
        events.startup_buffer(),
    );
    (
        Router::new().nest("/api", WebApiRoutes::create_router().with_state(state)),
        block_hash,
    )
}

async fn epoch_response(router: Router, path: &str) -> Value {
    let response = router
        .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    let body = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

#[tokio::test]
async fn epoch_reports_chain_parameters_for_finalized_and_explicit_blocks() {
    let (router, hash) = epoch_router(23, 10).await;
    for path in [
        "/api/epoch".to_string(),
        format!("/api/epoch?block_hash={hash}"),
    ] {
        let body = epoch_response(router.clone(), &path).await;
        assert_eq!(body["quarantineLength"], 23);
        assert_eq!(body["epochLength"], 9);
        assert_eq!(body["currentEpoch"], 3);
        assert_eq!(body["blocksUntilNextEpoch"], 2);
        assert_eq!(body["lastFinalizedBlockNumber"], 34);
        assert_eq!(body["blockHash"], hash);
    }
}

#[tokio::test]
async fn epoch_is_independent_of_local_quarantine_settings() {
    for local_quarantine in [0, 1, 10000] {
        let (router, _) = epoch_router(23, local_quarantine).await;
        let body = epoch_response(router, "/api/epoch").await;
        assert_eq!(body["quarantineLength"], 23);
    }
}

#[tokio::test]
async fn epoch_preserves_a_zero_chain_quarantine_length() {
    let (router, _) = epoch_router(0, 10).await;
    let body = epoch_response(router, "/api/epoch").await;
    assert_eq!(body["quarantineLength"], 0);
}
