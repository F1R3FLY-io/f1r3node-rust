use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
// Added by DR-134 (DR-70): the offered report tests.
use casper::rust::api::block_api::BlockAPI;
use casper::rust::api::block_report_api::{BlockReportAPI, BlockReportError};
use casper::rust::casper::MultiParentCasper;
use casper::rust::engine::engine::Engine;
use casper::rust::engine::engine_cell::EngineCell;
use casper::rust::errors::CasperError;
use casper::rust::report_store::CompressedBlockEventInfoStore;
// Changed by DR-134 (DR-70): the offered report tests.
// use casper::rust::reporting_casper::{NoopReportingCasper, ReplayResult, ReportingCasper};
use casper::rust::reporting_casper::{
    self, NoopReportingCasper, OfferedDeployReport, ReplayResult, ReportingCasper,
};
use casper::rust::safety_oracle::CliqueOracleImpl;
use casper::rust::util::construct_deploy;
// Added by DR-134 (DR-70): the offered report tests.
use casper::rust::util::rholang::costacc::offered_only::BODY_ONLY_DEPLOYS_UNSUPPORTED;
// Added by the ca-canary merge of 2026-11-28 (D.1, scope D; d1-reporting-design.md section 8): the
// record of a protocol-6 block and the receipt route.
use casper::rust::v6::block_record::EnvelopeOutcome;
use casper::rust::v6::receipt::OfferedStatus;
use casper::rust::v6::record::ExecutionRecord;
use comm::rust::peer_node::PeerNode;
use models::casper::BlockEventInfo;
use models::rust::block_implicits::{get_random_block, get_random_block_default};
use models::rust::block_metadata::BlockMetadata;
// Changed by DR-134 (DR-70): the offered report tests.
// use models::rust::casper::protocol::casper_message::BlockMessage;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, CasperMessage, ProcessedDeploy, ProcessedUserDeploy,
};
use prost::bytes::Bytes;
// Added by DR-134 (DR-70): the offered report tests.
use rholang::rust::interpreter::external_services::ExternalServices;
use rspace_plus_plus::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore;
use shared::rust::store::key_value_typed_store::KeyValueTypedStore;
use tokio::sync::Notify;
use tokio::time::timeout;

use crate::engine::setup::TestFixture;
use crate::helper::no_ops_casper_effect::NoOpsCasperEffect;
// Added by DR-134 (DR-70): the offered report tests.
use crate::helper::offered_deploy;
use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::GenesisBuilder;
use crate::util::rholang::resources::mk_test_rnode_store_manager_shared;

fn report_store() -> CompressedBlockEventInfoStore {
    CompressedBlockEventInfoStore::new(Arc::new(InMemoryKeyValueStore::new()))
}

#[tokio::test]
async fn block_report_requires_a_casper_instance() {
    let fixture = TestFixture::new().await;
    let engine_cell = EngineCell::init();
    let api = BlockReportAPI::new(
        Arc::new(NoopReportingCasper),
        report_store(),
        engine_cell,
        fixture.block_store.clone(),
        CliqueOracleImpl,
        false,
    );

    let result = api
        .block_report(Bytes::from_static(b"any-hash"), false)
        .await;
    assert!(matches!(
        result,
        Err(BlockReportError::CasperNotInitialized)
    ));
}

#[tokio::test]
async fn block_report_reports_a_missing_block() {
    let fixture = TestFixture::new().await;
    let TestFixture {
        engine,
        block_store,
        ..
    } = fixture;
    let engine_cell = EngineCell::init();
    engine_cell.set(Arc::new(engine)).await;

    let api = BlockReportAPI::new(
        Arc::new(NoopReportingCasper),
        report_store(),
        engine_cell,
        block_store,
        CliqueOracleImpl,
        false,
    );

    let missing = Bytes::from_static(b"missing-report-block-hash");
    let result = api.block_report(missing.clone(), false).await;
    assert!(matches!(
        result,
        Err(BlockReportError::BlockNotFound(hash)) if hash == missing
    ));

    let prewarm = api
        .prewarm_block_report(Bytes::from_static(b"missing-report-block-hash"))
        .await;
    assert!(matches!(prewarm, Err(BlockReportError::BlockNotFound(_))));
}

#[tokio::test]
async fn a_cached_report_is_served_without_replay() {
    let fixture = TestFixture::new().await;
    let TestFixture {
        engine,
        block_store,
        genesis,
        ..
    } = fixture;
    let engine_cell = EngineCell::init();
    engine_cell.set(Arc::new(engine)).await;

    block_store
        .put(genesis.block_hash.clone(), &genesis)
        .expect("Failed to put genesis block");

    let store = report_store();
    let cached = BlockEventInfo::default();
    store
        .put(vec![(genesis.block_hash.to_vec(), cached.clone())])
        .expect("Failed to seed report cache");

    let api = BlockReportAPI::new(
        Arc::new(NoopReportingCasper),
        store,
        engine_cell,
        block_store,
        CliqueOracleImpl,
        false,
    );

    let report = api
        .block_report(genesis.block_hash.clone(), false)
        .await
        .expect("cached report should be served");
    assert_eq!(report, cached);
}

/// Replays every block successfully, counting the replays and the replays
/// told the block is genesis.
struct CountingReportingCasper {
    replays: Arc<AtomicUsize>,
    genesis_replays: Arc<AtomicUsize>,
}

#[async_trait]
impl ReportingCasper for CountingReportingCasper {
    async fn trace(&self, block: &BlockMessage, is_genesis: bool) -> Result<ReplayResult, String> {
        self.replays.fetch_add(1, Ordering::SeqCst);
        if is_genesis {
            self.genesis_replays.fetch_add(1, Ordering::SeqCst);
        }
        Ok(ReplayResult {
            deploy_report_result: vec![],
            system_deploy_report_result: vec![],
            post_state_hash: block.body.state.post_state_hash.to_vec(),
        })
    }
}

struct CasperEngine {
    casper: Arc<NoOpsCasperEffect>,
}

#[async_trait]
impl Engine for CasperEngine {
    async fn init(&self) -> Result<(), CasperError> { Ok(()) }

    async fn handle(&self, _peer: PeerNode, _msg: CasperMessage) -> Result<(), CasperError> {
        Ok(())
    }

    fn with_casper(&self) -> Option<Arc<dyn MultiParentCasper + Send + Sync>> {
        Some(self.casper.clone())
    }
}

/// A report API with a cache window of `retention` heights over a finalized
/// chain of one block per height up to `top`, the last finalized block at
/// `top`. Returns the API, the chain indexed by height, and the replay count.
async fn api_over_a_finalized_chain(
    top: i64,
    retention: u32,
    store: CompressedBlockEventInfoStore,
) -> (BlockReportAPI, Vec<BlockMessage>, Arc<AtomicUsize>) {
    let fixture = TestFixture::new().await;
    let mut dag = fixture.block_dag_storage.get_representation().unwrap();
    let state = fixture.genesis.body.state.post_state_hash.clone();
    let mut chain = vec![fixture.genesis.clone()];
    for height in 1..=top {
        let block = get_random_block(
            Some(height),
            Some(height as i32),
            Some(state.clone()),
            Some(state.clone()),
            None,
            Some(1),
            None,
            Some(vec![chain.last().unwrap().block_hash.clone()]),
            Some(vec![]),
            Some(vec![]),
            Some(vec![]),
            Some(vec![]),
            Some("root".to_string()),
            None,
        );
        let fixture = dag.fixture_mut();
        fixture.dag_set.insert(block.block_hash.clone());
        fixture
            .finalized_blocks_set
            .insert(block.block_hash.clone());
        fixture
            .block_number_map
            .insert(block.block_hash.clone(), height);
        fixture
            .height_map
            .entry(height)
            .or_default()
            .insert(block.block_hash.clone());
        dag.block_metadata_index
            .write()
            .add(BlockMetadata::from_block(&block, None, None, None))
            .unwrap();
        chain.push(block);
    }
    dag.last_finalized_block_hash = chain.last().unwrap().block_hash.clone();

    let mut casper = NoOpsCasperEffect::new(
        None,
        None,
        fixture.runtime_manager.clone(),
        fixture.block_store.clone(),
        dag,
    );
    casper.genesis_hash = Some(chain[0].block_hash.clone());
    for block in &chain {
        casper.add_block_to_store(block.clone());
    }
    let engine_cell = EngineCell::init();
    engine_cell
        .set(Arc::new(CasperEngine {
            casper: Arc::new(casper),
        }))
        .await;

    let replays = Arc::new(AtomicUsize::new(0));
    let api = BlockReportAPI::new(
        Arc::new(CountingReportingCasper {
            replays: replays.clone(),
            genesis_replays: Arc::new(AtomicUsize::new(0)),
        }),
        store,
        engine_cell,
        fixture.block_store,
        CliqueOracleImpl,
        false,
    )
    .with_report_cache_retention(retention);
    (api, chain, replays)
}

struct CappedChain {
    api: BlockReportAPI,
    genesis: BlockMessage,
    child: BlockMessage,
    replays: Arc<AtomicUsize>,
    genesis_replays: Arc<AtomicUsize>,
}

/// A report API over genesis and one child carrying a deploy that declares
/// `deploy_phlo_limit`, on a shard whose cap is `max_phlo_limit`. A
/// `parentless` child names no parents, as any block can.
async fn api_over_a_capped_chain(
    max_phlo_limit: i64,
    deploy_phlo_limit: i64,
    parentless: bool,
) -> CappedChain {
    let fixture = TestFixture::new().await;
    let mut dag = fixture.block_dag_storage.get_representation().unwrap();
    let genesis = fixture.genesis.clone();
    let state = genesis.body.state.post_state_hash.clone();
    let parents = if parentless {
        vec![]
    } else {
        vec![genesis.block_hash.clone()]
    };
    let mut child = get_random_block(
        Some(1),
        Some(1),
        Some(state.clone()),
        Some(state),
        None,
        Some(1),
        None,
        Some(parents),
        Some(vec![]),
        Some(vec![]),
        Some(vec![]),
        Some(vec![]),
        Some("root".to_string()),
        None,
    );
    // Changed by the ca-canary merge of 2026-11-25: a block's user deploys are
    // `ProcessedUserDeploy`, and the cap check reads `phlo_limit()` of every
    // deploy format. It was:
    // child.body.deploys = vec![ProcessedDeploy::empty(
    //     construct_deploy::source_deploy_now_full(
    //         "Nil".to_string(),
    //         Some(deploy_phlo_limit),
    //         None,
    //         None,
    //         None,
    //         None,
    //     )
    //     .unwrap(),
    // )];
    child.body.deploys = vec![ProcessedUserDeploy::Legacy(ProcessedDeploy::empty(
        construct_deploy::source_deploy_now_full(
            "Nil".to_string(),
            Some(deploy_phlo_limit),
            None,
            None,
            None,
            None,
        )
        .expect("a body-only deploy for the cap check"),
    ))];
    let dag_fixture = dag.fixture_mut();
    dag_fixture.dag_set.insert(child.block_hash.clone());
    dag_fixture
        .block_number_map
        .insert(child.block_hash.clone(), 1);
    dag.block_metadata_index
        .write()
        .add(BlockMetadata::from_block(&child, None, None, None))
        .unwrap();

    let mut casper = NoOpsCasperEffect::new(
        None,
        None,
        fixture.runtime_manager.clone(),
        fixture.block_store.clone(),
        dag,
    );
    casper.shard_conf.max_phlo_limit = max_phlo_limit;
    casper.genesis_hash = Some(genesis.block_hash.clone());
    casper.add_block_to_store(genesis.clone());
    casper.add_block_to_store(child.clone());
    let engine_cell = EngineCell::init();
    engine_cell
        .set(Arc::new(CasperEngine {
            casper: Arc::new(casper),
        }))
        .await;

    let replays = Arc::new(AtomicUsize::new(0));
    let genesis_replays = Arc::new(AtomicUsize::new(0));
    let api = BlockReportAPI::new(
        Arc::new(CountingReportingCasper {
            replays: replays.clone(),
            genesis_replays: genesis_replays.clone(),
        }),
        report_store(),
        engine_cell,
        fixture.block_store,
        CliqueOracleImpl,
        false,
    );
    CappedChain {
        api,
        genesis,
        child,
        replays,
        genesis_replays,
    }
}

#[tokio::test]
async fn a_block_above_the_phlo_cap_is_refused_without_replay() {
    let chain = api_over_a_capped_chain(1_000, 1_001, false).await;

    let report = chain
        .api
        .block_report(chain.child.block_hash.clone(), false)
        .await;
    assert!(matches!(
        report,
        Err(BlockReportError::ExcessivePhloLimit { cap: 1_000, .. })
    ));
    let prewarm = chain
        .api
        .prewarm_block_report(chain.child.block_hash.clone())
        .await;
    assert!(matches!(
        prewarm,
        Err(BlockReportError::ExcessivePhloLimit { .. })
    ));
    assert_eq!(chain.replays.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_block_at_the_phlo_cap_is_replayed() {
    let chain = api_over_a_capped_chain(1_000, 1_000, false).await;

    chain
        .api
        .block_report(chain.child.block_hash.clone(), false)
        .await
        .expect("a block within the cap is reported");
    assert_eq!(chain.replays.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn genesis_is_reported_although_its_deploys_exceed_the_phlo_cap() {
    let chain = api_over_a_capped_chain(1_000, 1_000, false).await;
    // Changed by the ca-canary merge of 2026-11-25: a block's user deploys are
    // `ProcessedUserDeploy`. It was:
    // assert!(chain
    //     .genesis
    //     .body
    //     .deploys
    //     .iter()
    //     .any(|deploy| deploy.deploy.data.phlo_limit > 1_000));
    assert!(chain
        .genesis
        .body
        .deploys
        .iter()
        .any(|deploy| deploy.phlo_limit() > 1_000));

    chain
        .api
        .block_report(chain.genesis.block_hash.clone(), false)
        .await
        .expect("genesis is reported");
    assert_eq!(chain.replays.load(Ordering::SeqCst), 1);
    assert_eq!(chain.genesis_replays.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_parentless_block_that_is_not_genesis_is_held_to_the_phlo_cap() {
    let chain = api_over_a_capped_chain(1_000, 1_001, true).await;
    assert!(chain.child.header.parents_hash_list.is_empty());

    let report = chain
        .api
        .block_report(chain.child.block_hash.clone(), false)
        .await;
    assert!(matches!(
        report,
        Err(BlockReportError::ExcessivePhloLimit { cap: 1_000, .. })
    ));
    assert_eq!(chain.replays.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn only_genesis_is_replayed_as_genesis() {
    let chain = api_over_a_capped_chain(1_000, 1_000, true).await;

    chain
        .api
        .block_report(chain.child.block_hash.clone(), false)
        .await
        .expect("a parentless block within the cap is reported");
    assert_eq!(chain.replays.load(Ordering::SeqCst), 1);
    assert_eq!(
        chain.genesis_replays.load(Ordering::SeqCst),
        0,
        "a parentless block is replayed with cost accounting and the FS filter"
    );

    chain
        .api
        .block_report(chain.genesis.block_hash.clone(), false)
        .await
        .expect("genesis is reported");
    assert_eq!(chain.genesis_replays.load(Ordering::SeqCst), 1);
}

fn cache(store: &CompressedBlockEventInfoStore, blocks: &[BlockMessage]) {
    store
        .put(
            blocks
                .iter()
                .map(|block| (block.block_hash.to_vec(), BlockEventInfo::default()))
                .collect(),
        )
        .unwrap();
}

fn cached(store: &CompressedBlockEventInfoStore, blocks: &[BlockMessage]) -> Vec<bool> {
    store
        .contains(
            blocks
                .iter()
                .map(|block| block.block_hash.to_vec())
                .collect(),
        )
        .unwrap()
}

#[tokio::test]
async fn a_prune_step_deletes_reports_below_the_window_and_keeps_those_inside_it() {
    let store = report_store();
    let (api, chain, _) = api_over_a_finalized_chain(200, 50, store.clone()).await;
    let below = &chain[140..150];
    let inside = &chain[150..=160];
    cache(&store, below);
    cache(&store, inside);

    api.prewarm_block_report(chain[170].block_hash.clone())
        .await
        .unwrap();
    assert_eq!(cached(&store, &below[..8]), vec![false; 8]);
    assert_eq!(cached(&store, &below[8..]), vec![true; 2]);

    api.prewarm_block_report(chain[171].block_hash.clone())
        .await
        .unwrap();
    assert_eq!(cached(&store, below), vec![false; below.len()]);
    assert_eq!(cached(&store, inside), vec![true; inside.len()]);
    assert_eq!(cached(&store, &chain[170..=171]), vec![true; 2]);
}

#[tokio::test]
async fn a_report_below_the_window_is_returned_but_not_cached() {
    let store = report_store();
    let (api, chain, replays) = api_over_a_finalized_chain(200, 50, store.clone()).await;

    api.prewarm_block_report(chain[10].block_hash.clone())
        .await
        .expect("a report below the window is still returned");
    assert_eq!(replays.load(Ordering::SeqCst), 1);
    assert_eq!(cached(&store, &chain[10..=10]), vec![false]);
}

#[tokio::test]
async fn after_a_restart_a_prune_step_crosses_already_pruned_heights() {
    let store = report_store();
    let (api, chain, _) = api_over_a_finalized_chain(6_000, 100, store.clone()).await;
    let near = &chain[900..=900];
    let far = &chain[5_000..=5_000];
    cache(&store, near);
    cache(&store, far);

    api.prewarm_block_report(chain[5_950].block_hash.clone())
        .await
        .unwrap();
    assert_eq!(cached(&store, near), vec![false]);
    assert_eq!(
        cached(&store, far),
        vec![true],
        "one step walks a bounded number of heights"
    );

    api.prewarm_block_report(chain[5_951].block_hash.clone())
        .await
        .unwrap();
    assert_eq!(cached(&store, far), vec![false]);
}

#[tokio::test]
async fn an_unavailable_pre_state_refuses_the_replay() {
    let fixture = TestFixture::new().await;
    let TestFixture {
        engine,
        block_store,
        ..
    } = fixture;
    let engine_cell = EngineCell::init();
    engine_cell.set(Arc::new(engine)).await;

    let block = get_random_block_default();
    block_store
        .put(block.block_hash.clone(), &block)
        .expect("Failed to put block");

    let api = BlockReportAPI::new(
        Arc::new(NoopReportingCasper),
        report_store(),
        engine_cell,
        block_store,
        CliqueOracleImpl,
        false,
    );

    let result = api.block_report(block.block_hash.clone(), true).await;
    assert!(matches!(
        result,
        Err(BlockReportError::StateUnavailable(hash)) if hash == block.block_hash
    ));
}

struct GatedReportingCasper {
    started: Arc<Notify>,
    release: Arc<Notify>,
}

#[async_trait]
impl ReportingCasper for GatedReportingCasper {
    async fn trace(
        &self,
        _block: &BlockMessage,
        _is_genesis: bool,
    ) -> Result<ReplayResult, String> {
        self.started.notify_one();
        self.release.notified().await;
        Err("replay released by the test".to_string())
    }
}

#[tokio::test]
async fn an_enrichment_read_does_not_wait_for_a_replay_in_flight() {
    let fixture = TestFixture::new().await;
    let TestFixture {
        engine,
        block_store,
        genesis,
        ..
    } = fixture;
    let engine_cell = EngineCell::init();
    engine_cell.set(Arc::new(engine)).await;

    block_store
        .put(genesis.block_hash.clone(), &genesis)
        .expect("Failed to put genesis block");

    let started = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let api = BlockReportAPI::new(
        Arc::new(GatedReportingCasper {
            started: started.clone(),
            release: release.clone(),
        }),
        report_store(),
        engine_cell,
        block_store,
        CliqueOracleImpl,
        false,
    );

    let replaying_api = api.clone();
    let replay_hash = genesis.block_hash.clone();
    let replay = tokio::spawn(async move { replaying_api.block_report(replay_hash, true).await });
    timeout(Duration::from_secs(30), started.notified())
        .await
        .expect("the explicit report should start replaying");

    let read = timeout(
        Duration::from_secs(5),
        api.block_report_if_idle(genesis.block_hash.clone()),
    )
    .await
    .expect("an enrichment read must not queue behind a replay in flight");
    assert!(matches!(read, Err(BlockReportError::Busy)));

    release.notify_one();
    let replayed = replay.await.expect("replay task should not panic");
    assert!(matches!(replayed, Err(BlockReportError::ReplayFailed(_))));
}

// Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md sections 3.3 and 10;
// d1-reporting-design.md section 8): a protocol-6 block reports through the block report API with
// the real reporter. The report reaches the post-state of the block's record and holds the user-run
// events in a USER batch, the receipt of the record entry, which the receipt route also gives, and
// the phlo of the entry as the deploy cost. A second request is served from the cache, and a forced
// replay gives the same report. The native cost evidence retires, so the name changes. It was:
// git show 14b867d52:casper/tests/api/block_report_api_test.rs | sed -n '438,444p'
#[tokio::test]
async fn a_protocol_6_block_reports_the_receipt_of_its_record() {
    // Changed by the ca-canary merge of 2026-11-28 (D.1, scope D; d1-reporting-design.md section 8;
    // plan section 7, risk R3): the engine fixes the record of a block only after a finalizing
    // stake orders the block, so the standalone node is the only validator of the genesis. It was:
    // git show 14b867d52:casper/tests/api/block_report_api_test.rs | sed -n '445,448p'
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(
            GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1)),
        ))
        .await
        .expect("the protocol-6 genesis builds");
    let mut node = TestNode::standalone(genesis.clone())
        .await
        .expect("a standalone node");
    let deploy = offered_deploy::source_deploy_now(
        r#"new ch in { ch!(1) | for (@x <- ch) { Nil } }"#.to_string(),
        None,
        None,
        Some(genesis.genesis_block.shard_id.clone()),
    )
    .expect("an offered deploy");
    let block = node
        .add_block_from_deploys(&[deploy])
        .await
        .expect("the offered block is added");
    // Changed by the ca-canary merge of 2026-11-28 (D.1, scope D; d1-reporting-design.md section 8;
    // plan section 7, risk R3): the engine executes a protocol-6 block after the linearizer orders
    // it, so the node proposes empty blocks until it holds the record of the block, which the
    // report replays. The native cost evidence of the body entry retires. It was:
    // git show 14b867d52:casper/tests/api/block_report_api_test.rs | sed -n '463,466p'
    let record =
        crate::helper::v6_network::records_of(std::slice::from_mut(&mut node), &block.block_hash)
            .await
            .into_iter()
            .next()
            .expect("the node holds the record of the block");

    let mut rspace_kvm = mk_test_rnode_store_manager_shared(genesis.rspace_scope_id.clone());
    let rspace_store = rspace_kvm
        .r_space_stores()
        .await
        .expect("the shared RSpace stores open");
    let reporter = reporting_casper::rho_reporter(
        &rspace_store,
        // Changed by the dev merge of 2026-11-18 (DR-138): dev's reporter takes no DAG store.
        // &node.block_dag_storage,
        node.runtime_manager.replay_lock(),
        ExternalServices::noop(),
    );
    // The standalone node is a validator, so the report needs dev mode.
    let api = BlockReportAPI::new(
        reporter,
        report_store(),
        node.engine_cell.clone(),
        node.block_store.clone(),
        CliqueOracleImpl,
        true,
    );

    let report = api
        .block_report(block.block_hash.clone(), false)
        .await
        .expect("the offered block reports");
    // Changed by the ca-canary merge of 2026-11-28 (D.1, scope D; d1-reporting-design.md section
    // 4): the post-state of a protocol-6 block is the post-state root of its record. It was
    // `assert_eq!(report.post_state_hash, block.body.state.post_state_hash);`.
    assert_eq!(&report.post_state_hash, record.post_root());
    assert_eq!(report.deploys.len(), 1);
    let deploy_report = &report.deploys[0];
    // Changed by DR-134 (DR-70): the offered deploy reports the events of its
    // user run in a USER batch, as dev reports a user deploy.
    // assert!(
    //     deploy_report.report.is_empty(),
    //     "an offered deploy reports no event batches"
    // );
    assert!(
        deploy_report.report.iter().any(|batch| batch.phase
            == models::casper::ReportPhase::User as i32
            && !batch.events.is_empty()),
        "an offered deploy reports its user-run events in a USER batch"
    );
    // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md sections 3.3 and 10;
    // d1-reporting-design.md sections 6 and 8): the deploy reports the receipt of its record entry,
    // which the receipt route of protocol 6 (`offered_status`) also gives, and its deploy info
    // costs the phlo of the entry for COMMs and stored bytes. The native cost evidence and the
    // wallet settlement receipt retire. It was:
    // git show 14b867d52:casper/tests/api/block_report_api_test.rs | sed -n '509,527p'
    let entry = &record.entries()[0].executed;
    let receipt = match BlockAPI::offered_status(&node.engine_cell, entry.envelope_id.as_ref())
        .await
        .expect("the receipt route answers")
    {
        OfferedStatus::Executed(receipt) => receipt,
        other => panic!("the route reports the executed deploy, found {other:?}"),
    };
    assert_eq!(receipt.outcome, EnvelopeOutcome::Completed);
    let deploy_info = deploy_report
        .deploy_info
        .as_ref()
        .expect("the deploy report holds the deploy info");
    assert_eq!(
        (deploy_info.cost, deploy_info.errored),
        (entry.comm_phlo.saturating_add(entry.byte_phlo), false),
        "the deploy costs the COMM and stored-byte phlo of its record entry"
    );
    let expected = OfferedDeployReport {
        receipt: Some(receipt),
    }
    .to_proto();
    assert_eq!(deploy_report.offered.as_ref(), Some(&expected));

    let cached = api
        .block_report(block.block_hash.clone(), false)
        .await
        .expect("the cached report is served");
    assert_eq!(cached, report);
    let replayed = api
        .block_report(block.block_hash.clone(), true)
        .await
        .expect("a forced replay reports again");
    assert_eq!(replayed, report);
}

// Added by DR-134 (DR-66 item 5, DR-70): a block with a body-only user deploy
// after genesis returns the compatibility error through the block report API,
// although its pre-state exists.
#[tokio::test]
async fn a_body_only_block_returns_the_compatibility_error() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .expect("the protocol-6 genesis builds");
    let node = TestNode::standalone(genesis.clone())
        .await
        .expect("a standalone node");
    let body_only = casper::rust::util::construct_deploy::source_deploy_now(
        "@0!(0)".to_string(),
        None,
        None,
        Some(genesis.genesis_block.shard_id.clone()),
    )
    .expect("a body-only deploy");
    let mut block = genesis.genesis_block.clone();
    block.block_hash = Bytes::from(vec![0xbd; 32]);
    block.header.parents_hash_list = vec![genesis.genesis_block.block_hash.clone()];
    block.body.state.pre_state_hash = genesis.genesis_block.body.state.post_state_hash.clone();
    block.body.deploys = vec![ProcessedUserDeploy::Legacy(ProcessedDeploy::empty(
        body_only,
    ))];
    node.block_store
        .put(block.block_hash.clone(), &block)
        .expect("the crafted block is stored");

    let mut rspace_kvm = mk_test_rnode_store_manager_shared(genesis.rspace_scope_id.clone());
    let rspace_store = rspace_kvm
        .r_space_stores()
        .await
        .expect("the shared RSpace stores open");
    let reporter = reporting_casper::rho_reporter(
        &rspace_store,
        // Changed by the dev merge of 2026-11-18 (DR-138): dev's reporter takes no DAG store.
        // &node.block_dag_storage,
        node.runtime_manager.replay_lock(),
        ExternalServices::noop(),
    );
    let api = BlockReportAPI::new(
        reporter,
        report_store(),
        node.engine_cell.clone(),
        node.block_store.clone(),
        CliqueOracleImpl,
        true,
    );

    let result = api.block_report(block.block_hash.clone(), true).await;
    assert!(
        matches!(
            &result,
            Err(BlockReportError::ReplayFailed(message)) if message == BODY_ONLY_DEPLOYS_UNSUPPORTED
        ),
        "unexpected result: {:?}",
        result
    );
}
