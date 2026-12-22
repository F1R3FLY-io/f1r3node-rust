use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use block_storage::rust::dag::block_dag_key_value_storage::BlockDagKeyValueStorage;
use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use casper::rust::block_status::ValidBlock;
use casper::rust::blocks::ingest::block_ingest::IngestHandle;
use casper::rust::blocks::proposer::propose_result::BlockCreatorResult;
use casper::rust::blocks::proposer::proposer::DeploySelection;
use casper::rust::casper::{Casper, MultiParentCasper};
use casper::rust::engine::engine::Engine;
use casper::rust::engine::engine_cell::EngineCell;
use casper::rust::engine::initializing::Initializing;
use casper::rust::engine::running::Running;
use casper::rust::heartbeat_signal::new_heartbeat_signal_ref;
use casper::rust::protocol::{
    casper_message_from_proto, extract_packet_from_protocol, to_casper_message_proto,
};
use casper::rust::util::construct_deploy::source_deploy;
use casper::rust::util::mergeable_channels_gc::{collect_garbage, GcProgress, GcSweep};
use casper::rust::v6::V6Engine;
use comm::rust::rp::connect::{Connections, ConnectionsCell};
use comm::rust::test_instances::{create_rp_conf_ask, TransportLayerStub};
use models::rust::casper::protocol::casper_message::{
    ApprovedBlock, ApprovedBlockCandidate, BlockMessage, CasperMessage,
};
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::history::Either;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use rspace_plus_plus::rspace::state::rspace_state_manager::RSpaceStateManager;
use shared::rust::shared::f1r3fly_events::F1r3flyEvents;
use shared::rust::store::key_value_store::KeyValueStore;
use tokio::sync::mpsc;

use super::setup::peer_node;
use crate::helper::test_node::{ShardOverrides, TestNode, V6TestConfig};
use crate::helper::v6_network::{
    broadcast, engine, propose_and_broadcast, v6_genesis_with, wake_until,
};
use crate::util::rholang::resources::{
    key_value_deploy_storage_from_dyn, key_value_rejected_deploy_buffer_from_dyn,
    mk_runtime_manager_with_history_at,
};

const LIFESPAN: i64 = 8;
const PARENT_DEPTH: i32 = 2;
const DEPTH_BUFFER: i32 = 16;
const LARGEST_GAP: i64 = (PARENT_DEPTH + DEPTH_BUFFER) as i64;
const WINDOW: i64 = LARGEST_GAP + LIFESPAN;

struct JoinerStores {
    manager: InMemoryStoreManager,
    opened: BTreeMap<String, Arc<dyn KeyValueStore>>,
}

#[async_trait]
impl KeyValueStoreManager for JoinerStores {
    async fn store(&mut self, name: String) -> Result<Arc<dyn KeyValueStore>, heed::Error> {
        let store = self.manager.store(name.clone()).await?;
        self.opened.insert(name, store.clone());
        Ok(store)
    }

    async fn shutdown(&mut self) -> Result<(), heed::Error> { self.manager.shutdown().await }
}

impl JoinerStores {
    fn new() -> Self {
        JoinerStores {
            manager: InMemoryStoreManager::new(),
            opened: BTreeMap::new(),
        }
    }

    async fn copied(&self) -> Self {
        let mut copy = JoinerStores::new();
        for (name, store) in &self.opened {
            let rows = store.to_map().unwrap().into_iter().collect();
            copy.store(name.clone()).await.unwrap().put(rows).unwrap();
        }
        copy
    }
}

struct Joined {
    casper: Arc<dyn MultiParentCasper + Send + Sync>,
    engine: Arc<V6Engine>,
    dag: BlockDagKeyValueStorage,
    block_requests: usize,
}

struct Network {
    nodes: Vec<TestNode>,
    blocks: Vec<BlockMessage>,
    sent: i64,
}

impl Network {
    async fn new() -> Self {
        let genesis = v6_genesis_with(Some(3)).await;
        let nodes = TestNode::create_network_with_overrides(genesis, 3, ShardOverrides {
            deploy_lifespan: Some(LIFESPAN),
            max_parent_depth: Some(PARENT_DEPTH),
            mergeable_channels_gc_depth_buffer: Some(DEPTH_BUFFER),
            v6: Some(V6TestConfig::default()),
            ..Default::default()
        })
        .await
        .unwrap();
        Network {
            nodes,
            blocks: Vec::new(),
            sent: 0,
        }
    }

    fn height(&self) -> i64 {
        self.blocks
            .last()
            .map_or(0, |block| block.body.state.block_number)
    }

    async fn grow(&mut self, rounds: usize) {
        for _ in 0..rounds {
            self.sent += 1;
            let deploy = source_deploy(
                format!("@\"checkpoint\"!({})", self.sent),
                self.sent,
                Some(500_000),
                None,
                None,
                Some(self.height()),
                Some(self.nodes[0].genesis.shard_id.clone()),
            )
            .unwrap();
            let proposer = self.blocks.len() % self.nodes.len();
            let block = propose_and_broadcast(&mut self.nodes, proposer, &[deploy]).await;
            self.blocks.push(block);
            let before = engine(&self.nodes[0]).canonical_len();
            wake_until(&self.nodes, 10, |node| {
                engine(node).canonical_len() > before
            })
            .await;
        }
    }

    fn lfb_height(&self) -> i64 {
        let dag = self.nodes[0]
            .block_dag_storage
            .get_representation()
            .unwrap();
        dag.block_number(&dag.last_finalized_block())
            .unwrap()
            .unwrap()
    }

    fn checkpoint_gap(&self) -> i64 {
        let node = &self.nodes[0];
        let dag = node.block_dag_storage.get_representation().unwrap();
        let approved = dag.last_finalized_block();
        let block = node.block_store.get(&approved).unwrap().unwrap();
        let attested = block
            .body
            .v6
            .and_then(|body| body.attestation)
            .map_or(approved, |attestation| attestation.block_hash);
        self.lfb_height() - dag.block_number(&attested).unwrap().unwrap()
    }

    async fn grow_past(&mut self, lfb_height: i64) {
        for _ in 0..80 {
            if self.lfb_height() > lfb_height && self.checkpoint_gap() <= LARGEST_GAP {
                return;
            }
            self.grow(1).await;
        }
        panic!(
            "the LFB stopped at {} with a checkpoint gap of {}",
            self.lfb_height(),
            self.checkpoint_gap()
        );
    }

    async fn prune_bodies(&self) -> usize {
        let node = &self.nodes[0];
        let mut conf = node.casper.casper_shard_conf.clone();
        conf.enable_block_store_gc = true;
        let runtime = Arc::new(node.runtime_manager.clone());
        let mut sweep = GcSweep::new();
        for _ in 0..64 {
            let progress = collect_garbage(
                &mut sweep,
                &node.block_dag_storage,
                &node.block_store,
                &runtime,
                &conf,
                &node.casper.effective_anchor_handle(),
            )
            .await
            .unwrap();
            if matches!(progress, GcProgress::Complete { .. }) {
                break;
            }
        }
        self.blocks
            .iter()
            .filter(|block| !node.block_store.contains(&block.block_hash).unwrap())
            .count()
    }

    async fn restore(
        &self,
        stores: &mut JoinerStores,
        send_executions: bool,
    ) -> Result<Joined, String> {
        let server = &self.nodes[0];
        let bootstrap_peer = server.local.clone();
        let joiner_peer = peer_node("joiner", 40401);
        let bootstrap_transport = Arc::new(TransportLayerStub::new());
        let bootstrap = Running::new(
            server.casper.ingest.clone(),
            server.casper.clone(),
            ApprovedBlock {
                candidate: ApprovedBlockCandidate {
                    block: server.genesis.clone(),
                    required_sigs: 0,
                },
                sigs: Vec::new(),
                floor_seed: None,
            },
            Arc::new(|| Box::pin(async { Ok(()) })),
            false,
            bootstrap_transport.clone(),
            server.rp_conf.clone(),
            None,
        );

        let (runtime, history) = mk_runtime_manager_with_history_at(stores).await;
        let block_store = KeyValueBlockStore::create_from_kvm(stores).await.unwrap();
        let dag = BlockDagKeyValueStorage::new(stores).await.unwrap();
        let (ingest, _ports) = IngestHandle::open(block_store.clone(), dag.clone()).unwrap();
        let deploy_store = key_value_deploy_storage_from_dyn(stores).await.unwrap();
        let rejected = key_value_rejected_deploy_buffer_from_dyn(stores)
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
            block_store,
            dag.clone(),
            deploy_store,
            Arc::new(Mutex::new(rejected)),
            RSpaceStateManager::new(history.exporter(), history.importer()),
            ingest,
            server.casper.casper_shard_conf.clone(),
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
            Arc::new(runtime),
            server.casper.estimator.clone(),
            new_heartbeat_signal_ref(),
            None,
            None,
        ));

        let decode = |protocol| {
            let packet = extract_packet_from_protocol(&protocol).unwrap();
            casper_message_from_proto(to_casper_message_proto(&packet).get().unwrap()).unwrap()
        };
        joiner.init().await.unwrap();
        let block_requests = Mutex::new(0);
        let relay = async {
            let (mut asked, mut answered) = (0, 0);
            let mut restores = tokio::task::JoinSet::new();
            loop {
                while let Some((_, protocol)) = transport.get_request(asked) {
                    asked += 1;
                    let request = decode(protocol);
                    if matches!(request, CasperMessage::BlockRequest(_)) {
                        *block_requests.lock().unwrap() += 1;
                    }
                    bootstrap
                        .handle(joiner_peer.clone(), request)
                        .await
                        .unwrap();
                }
                while let Some((_, protocol)) = bootstrap_transport.get_request(answered) {
                    answered += 1;
                    let mut response = decode(protocol);
                    if let CasperMessage::FloorCacheResponse(floors) = &mut response {
                        if !send_executions {
                            floors.executions.clear();
                        }
                    }
                    let (joiner, peer) = (joiner.clone(), bootstrap_peer.clone());
                    restores.spawn(async move { joiner.handle(peer, response).await });
                }
                while let Some(result) = restores.try_join_next() {
                    if let Err(error) = result.unwrap() {
                        return error.to_string();
                    }
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        let running = async {
            loop {
                if let Some(casper) = engine_cell.get().await.with_casper() {
                    return casper;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        tokio::select! {
            error = relay => Err(error),
            casper = running => Ok(Joined {
                engine: casper.v6_engine().expect("a protocol 7 node has an engine"),
                casper,
                dag,
                block_requests: *block_requests.lock().unwrap(),
            }),
            () = tokio::time::sleep(Duration::from_secs(120)) => Err(format!(
                "the restore did not finish; it sent {} block requests",
                block_requests.lock().unwrap()
            )),
        }
    }

    async fn follow(&self, joined: &Joined) {
        let mut validated = 0;
        let dag = joined.dag.get_representation().unwrap();
        for block in &self.blocks {
            if dag.contains(&block.block_hash).unwrap()
                || block.body.state.block_number + 20 < self.height()
            {
                continue;
            }
            let known = joined.dag.get_representation().unwrap();
            if !block
                .header
                .parents_hash_list
                .iter()
                .all(|parent| known.contains(parent).unwrap())
            {
                continue;
            }
            joined
                .casper
                .block_store()
                .put(block.block_hash.clone(), block)
                .unwrap();
            let root = Blake2b256Hash::from_bytes_prost(&block.body.state.post_state_hash);
            let runtime = joined.casper.runtime_manager();
            for _ in 0..20 {
                if runtime.has_root(&root).unwrap() {
                    break;
                }
                joined.engine.wake();
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            if runtime.has_root(&root).unwrap() {
                let verdict = joined
                    .casper
                    .validate(block)
                    .await
                    .unwrap()
                    .verdict
                    .unwrap();
                assert!(
                    matches!(verdict, Either::Right(ValidBlock::Valid)),
                    "block #{} was refused: {verdict:?}",
                    block.body.state.block_number
                );
                validated += 1;
            }
            joined.casper.handle_valid_block(block).await.unwrap();
        }
        assert!(
            validated > 0,
            "the joiner validated no block: {} positions executed, order pointer {:?}, LFB {}",
            joined.engine.canonical_len(),
            joined
                .dag
                .order_pointer()
                .unwrap()
                .map(|pointer| pointer.height),
            dag.block_number(&dag.last_finalized_block())
                .unwrap()
                .unwrap()
        );
    }

    async fn assert_agrees(&self, joined: &Joined, target: usize) {
        for _ in 0..600 {
            if joined.engine.canonical_len() >= target {
                break;
            }
            joined.engine.wake();
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(
            joined.engine.canonical_len() >= target,
            "the joiner executed {} positions of {target}; order pointer {:?}",
            joined.engine.canonical_len(),
            joined
                .dag
                .order_pointer()
                .unwrap()
                .map(|pointer| pointer.height)
        );
        let server = engine(&self.nodes[0]);
        let mut compared = 0;
        for block in &self.blocks {
            let (mine, theirs) = (
                joined.engine.execution_entry(&block.block_hash),
                server.execution_entry(&block.block_hash),
            );
            if !mine.root.is_empty() && !theirs.root.is_empty() {
                assert_eq!(mine, theirs, "the nodes disagree on an executed block");
                compared += 1;
            }
        }
        assert!(compared > 0);
        assert!(joined.engine.evidence().is_empty());
        joined.dag.check_floor_order().unwrap();
    }
}

impl Network {
    async fn assert_proposes(&mut self, joined: &Joined) {
        let repeated = self
            .blocks
            .iter()
            .rev()
            .filter(|block| joined.engine.executed(&block.block_hash).is_some())
            .flat_map(|block| &block.body.deploys)
            .next()
            .expect("an executed deploy")
            .deploy
            .clone();
        let _ = joined.casper.deploy(repeated.clone(), None);
        let validator = self.nodes[self.blocks.len() % self.nodes.len()]
            .casper
            .get_validator()
            .unwrap();
        let snapshot = joined.casper.get_snapshot().await.unwrap();
        let created = joined
            .engine
            .create_block(&snapshot, &validator, DeploySelection::StandardAllowEmpty)
            .await
            .unwrap();
        let BlockCreatorResult::Created(block, ..) = created else {
            panic!("the rejoined validator created no block: {created:?}");
        };
        assert!(block
            .body
            .deploys
            .iter()
            .all(|deploy| deploy.deploy.sig != repeated.sig));
        broadcast(&mut self.nodes, &block).await;
    }
}

fn executor_rows(store: &Arc<dyn KeyValueStore>) -> BTreeMap<Vec<u8>, Vec<u8>> {
    store
        .to_map()
        .unwrap()
        .into_iter()
        .filter(|(key, _)| key != b"meta" && !key.starts_with(b"conservation/"))
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_node_joins_after_its_peers_pruned_the_early_blocks() {
    let mut network = Network::new().await;
    network.grow_past(WINDOW + 4).await;
    assert!(network.prune_bodies().await > 0, "no body was pruned");

    let error = network
        .restore(&mut JoinerStores::new(), false)
        .await
        .err()
        .expect("a bootstrap without execution entries cannot restore a pruned chain");
    assert!(error.contains("restore failed 3 times"), "{error}");
    assert!(
        error.contains("approved checkpoint"),
        "the error names the cause: {error}"
    );

    let mut stores = JoinerStores::new();
    let joined = network.restore(&mut stores, true).await.unwrap();
    assert!(
        joined.block_requests < 4 * network.blocks.len(),
        "{} block requests for {} blocks",
        joined.block_requests,
        network.blocks.len()
    );
    let restored = joined.engine.canonical_len();
    assert!(restored > 1);
    let server = executor_rows(&network.nodes[0].block_dag_storage.v6_executor_state());
    let imported = executor_rows(&joined.dag.v6_executor_state());
    assert!(imported.len() > 5);
    for (key, value) in &imported {
        assert_eq!(server.get(key), Some(value), "row {}", hex::encode(key));
    }

    network.grow(6).await;
    let target = engine(&network.nodes[0]).canonical_len();
    assert!(target > restored);
    network.follow(&joined).await;
    network
        .assert_agrees(&joined, target.min(restored + 4))
        .await;
    assert_eq!(joined.engine.conservation().unwrap().failures(), 0);
    assert!(joined.engine.conservation().unwrap().last().is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_validator_rejoins_after_its_peers_pruned_the_blocks_it_missed() {
    let mut network = Network::new().await;
    network.grow_past(4).await;
    let mut stores = JoinerStores::new();
    let first = network.restore(&mut stores, true).await.unwrap();
    network.grow(4).await;
    network.follow(&first).await;
    let reached = first.engine.canonical_len();
    network.assert_agrees(&first, reached).await;
    let stopped_at = first.dag.get_representation().unwrap().get_max_height();
    let mut stores = stores.copied().await;
    drop(first);

    network.grow_past(stopped_at + WINDOW).await;
    assert!(network.prune_bodies().await > 0, "no body was pruned");
    let joined = network.restore(&mut stores, true).await.unwrap();
    let restored = joined.engine.canonical_len();
    assert!(restored > reached);
    let restored_dag = joined.dag.get_representation().unwrap();
    let approved = restored_dag.last_finalized_block();
    let approved_height = restored_dag.block_number(&approved).unwrap().unwrap();
    network.grow(6).await;
    network.follow(&joined).await;
    network.assert_agrees(&joined, restored + 4).await;
    network.assert_proposes(&joined).await;
    let ordered = joined.dag.order_pointer().unwrap().unwrap();
    assert!(
        ordered.height >= approved_height,
        "the order pointer stayed at {} below the approved block at {approved_height}",
        ordered.height
    );
}
