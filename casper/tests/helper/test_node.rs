// See casper/src/test/scala/coop/rchain/casper/helper/TestNode.scala

use std::sync::{Arc, Mutex};

use block_storage::rust::dag::block_dag_key_value_storage::{BlockDagKeyValueStorage, DeployId};
use block_storage::rust::deploy::key_value_deploy_storage::KeyValueDeployStorage;
use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use casper::rust::blocks::ingest::ingest_view::IngestView;
use casper::rust::blocks::proposer::block_creator;
use casper::rust::blocks::proposer::propose_result::BlockCreatorResult;
use casper::rust::blocks::proposer::proposer::new_proposer;
use casper::rust::casper::{Casper, CasperShardConf, DeployError, MultiParentCasper};
use casper::rust::engine::engine_cell::EngineCell;
use casper::rust::engine::multi_parent_casper::MultiParentCasperImpl;
use casper::rust::engine::running::Running;
use casper::rust::errors::CasperError;
use casper::rust::estimator::Estimator;
use casper::rust::genesis::genesis::Genesis;
use casper::rust::safety_oracle::CliqueOracleImpl;
use casper::rust::storage::rnode_key_value_store_manager::rnode_db_mapping;
use casper::rust::util::comm::casper_packet_handler::CasperPacketHandler;
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use casper::rust::validator_identity::ValidatorIdentity;
use casper::rust::ValidBlockProcessing;
use comm::rust::errors::CommError;
use comm::rust::p2p::packet_handler::{NOPPacketHandler, PacketHandler};
use comm::rust::peer_node::{Endpoint, NodeIdentifier, PeerNode};
use comm::rust::rp::connect::ConnectionsCell;
use comm::rust::rp::handle_messages;
use comm::rust::rp::rp_conf::RPConf;
use comm::rust::test_instances::create_rp_conf_ask;
use comm::rust::transport::communication_response::CommunicationResponse;
use comm::rust::transport::grpc_transport_server::TransportLayerServer;
use comm::rust::transport::transport_layer::Blob;
use crypto::rust::private_key::PrivateKey;
use crypto::rust::signatures::signed::Signed;
use models::routing::Protocol;
use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::{
    ApprovedBlock, ApprovedBlockCandidate, BlockMessage, DeployData,
};
use models::rust::deploy_envelope::DeployEnvelope;
use rspace_plus_plus::rspace::history::Either;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use shared::rust::shared::f1r3fly_events::F1r3flyEvents;

use crate::helper::inline_ingest::InlineIngest;
use crate::helper::offered_deploy::OfferedDeploy;
use crate::util::comm::transport_layer_test_impl::test_network::TestNetwork;
use crate::util::comm::transport_layer_test_impl::{
    TransportLayerServerTestImpl, TransportLayerTestImpl,
};
use crate::util::genesis_builder::GenesisContext;
use crate::util::rholang::resources;

/// What shard a node is being built into: the genesis it starts from and the
/// conf overrides applied to it.
struct ShardSetup<'a> {
    genesis: &'a GenesisContext,
    overrides: &'a ShardOverrides,
    /// Fixed by the constructor, not by a per-spec override: only
    /// `standalone_with_state_exporter` wants the exporter running.
    disable_state_exporter: bool,
    // Added by the ca-canary merge of 2026-11-28 (D.1 scope B; window step 5, fix F11): the network
    // has one node, so the node has no peer, as a production node started without a bootstrap.
    standalone: bool,
}

/// Shard-conf overrides for a test network; `None` takes the shipped default.
#[derive(Default, Clone)]
pub struct ShardOverrides {
    pub synchrony_constraint_threshold: Option<f64>,
    pub max_number_of_parents: Option<i32>,
    pub max_parent_depth: Option<i32>,
    pub with_read_only_size: Option<usize>,
    pub deploy_lifespan: Option<i64>,
    pub finalization_rate: Option<i32>,
    pub deploy_admission:
        Option<block_storage::rust::deploy::key_value_deploy_storage::DeployPoolLimits>,
    pub v6: Option<V6TestConfig>,
    /// Each node keeps its own RSpace, seeded with the genesis state, so it
    /// holds only the state roots it computed itself. Otherwise the nodes
    /// share one RSpace.
    pub own_rspace: bool,
}

#[derive(Clone, Debug)]
pub struct V6TestConfig {
    pub start_engine: bool,
    pub max_user_deploys_per_block: Option<u32>,
    pub retained_records: usize,
    pub lag_threshold: Option<u64>,
    pub audit_interval: Option<u64>,
}

impl Default for V6TestConfig {
    fn default() -> Self {
        V6TestConfig {
            start_engine: true,
            max_user_deploys_per_block: None,
            retained_records: casper::rust::casper::V6_RETAINED_RECORDS_DEFAULT,
            lag_threshold: None,
            audit_interval: None,
        }
    }
}

fn v6_engine_for_test(
    config: &V6TestConfig,
    genesis: &BlockMessage,
    runtime_manager: Arc<RuntimeManager>,
    block_store: KeyValueBlockStore,
    block_dag_storage: BlockDagKeyValueStorage,
    deploy_storage: Arc<KeyValueDeployStorage>,
) -> Arc<casper::rust::v6::V6Engine> {
    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, P2-03): as casper.rs does when it
    // starts the engine, the shard runs protocol 6, so each later runtime registers
    // `rho:rev:wallet`.
    runtime_manager.set_protocol_v6(true);
    let engine = casper::rust::v6::V6Engine::new(
        genesis,
        runtime_manager,
        block_store,
        block_dag_storage,
        deploy_storage,
        config
            .lag_threshold
            .unwrap_or_else(casper::rust::casper_conf::default_v6_execution_lag_threshold),
        casper::rust::casper_conf::default_v6_fallback_distance(),
        casper::rust::v6::resource_policy::ShardResourcePolicy::default(),
        config.retained_records,
        config
            .audit_interval
            .unwrap_or(casper::rust::v6::conservation::CONSERVATION_AUDIT_INTERVAL_DEFAULT),
        casper::rust::casper::DEPLOY_LIFESPAN_DEFAULT,
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the executor and the
        // screen read the meter policy at their first root.
        None,
    )
    .expect("the v6 engine opens its executor state");
    if config.start_engine {
        engine.start();
    }
    engine
}

/// Copies every RSpace store of `from_scope` into `to_scope`.
async fn seed_rspace(from_scope: &str, to_scope: &str) {
    let mut from = resources::mk_test_rnode_store_manager_with_dual_scope(
        resources::generate_scope_id(),
        from_scope.to_string(),
    );
    let mut to = resources::mk_test_rnode_store_manager_with_dual_scope(
        resources::generate_scope_id(),
        to_scope.to_string(),
    );
    for (db, _) in rnode_db_mapping(None) {
        if !db.id().starts_with("rspace-") {
            continue;
        }
        let entries = from
            .store(db.id().to_string())
            .await
            .expect("genesis RSpace store")
            .to_map()
            .expect("genesis RSpace entries");
        to.store(db.id().to_string())
            .await
            .expect("node RSpace store")
            .put(entries.into_iter().collect())
            .expect("seed node RSpace");
    }
}

pub struct TestNode {
    pub name: String,
    pub local: PeerNode,
    pub tle: Arc<TransportLayerTestImpl>,
    pub tls: TransportLayerServerTestImpl,
    pub genesis: BlockMessage,
    pub validator_id_opt: Option<ValidatorIdentity>,
    pub ingest: Arc<tokio::sync::Mutex<InlineIngest>>,
    pub ingest_view: IngestView,
    pub block_store: KeyValueBlockStore,
    pub block_dag_storage: BlockDagKeyValueStorage,
    pub deploy_storage: Arc<KeyValueDeployStorage>,
    pub rejected_deploy_buffer: Arc<
        Mutex<block_storage::rust::deploy::key_value_deploy_storage::KeyValueRejectedDeployBuffer>,
    >,
    pub runtime_manager: RuntimeManager,
    pub connections_cell: ConnectionsCell,
    pub rp_conf: RPConf,
    pub casper: Arc<MultiParentCasperImpl>,
    // Engine cell for packet handling (matches Scala line 177)
    pub engine_cell: EngineCell,
    // Packet handler for receiving messages (matches Scala line 178)
    pub packet_handler: CasperPacketHandler,
    /// Heartbeat / liveness mode. When true, `create_block` emits an empty
    /// (CloseBlock-only) block instead of returning `NoNewDeploys` when the
    /// proposer has no user deploys — matching a production heartbeat-enabled
    /// shard, where a validator always proposes to keep the chain advancing.
    /// Defaults to false (the historic manual-propose test behavior).
    pub allow_empty_blocks: bool,
}

/// Added by DR-116 (gap G6): one test deploy, in either deploy format.
#[derive(Clone, Debug)]
pub enum TestDeploy {
    Legacy(Signed<DeployData>),
    Offered(DeployEnvelope),
}

impl From<Signed<DeployData>> for TestDeploy {
    fn from(deploy: Signed<DeployData>) -> Self { Self::Legacy(deploy) }
}

impl From<OfferedDeploy> for TestDeploy {
    fn from(deploy: OfferedDeploy) -> Self { Self::Offered(deploy.envelope) }
}

/// Added by DR-116 (gap G6): the deploy list of a `TestNode` block. An empty
/// list `&[]` is a legacy array, so it needs no type annotation.
pub trait TestDeploys {
    fn test_deploys(self) -> Vec<TestDeploy>;
}

impl TestDeploys for &[Signed<DeployData>] {
    fn test_deploys(self) -> Vec<TestDeploy> { self.iter().cloned().map(Into::into).collect() }
}

impl<const N: usize> TestDeploys for &[Signed<DeployData>; N] {
    fn test_deploys(self) -> Vec<TestDeploy> { self.as_slice().test_deploys() }
}

impl TestDeploys for &Vec<Signed<DeployData>> {
    fn test_deploys(self) -> Vec<TestDeploy> { self.as_slice().test_deploys() }
}

impl TestDeploys for &[OfferedDeploy] {
    fn test_deploys(self) -> Vec<TestDeploy> { self.iter().cloned().map(Into::into).collect() }
}

impl TestDeploys for &[OfferedDeploy; 1] {
    fn test_deploys(self) -> Vec<TestDeploy> { self.as_slice().test_deploys() }
}

impl TestDeploys for &Vec<OfferedDeploy> {
    fn test_deploys(self) -> Vec<TestDeploy> { self.as_slice().test_deploys() }
}

impl TestNode {
    /// Added by DR-116 (gap G6): submits one deploy to this node's Casper, as
    /// `create_block` does. An offered envelope needs an offered genesis.
    pub fn deploy(
        &self,
        deploy: impl Into<TestDeploy>,
    ) -> Result<Either<DeployError, DeployId>, CasperError> {
        match deploy.into() {
            TestDeploy::Legacy(deploy) => self.casper.deploy(deploy),
            TestDeploy::Offered(envelope) => {
                let policy = self
                    .casper
                    .adopted_resource_policy
                    .as_ref()
                    .ok_or_else(|| {
                        CasperError::RuntimeError(
                            "an offered test deploy needs an offered genesis".to_string(),
                        )
                    })?;
                self.casper.deploy_envelope(envelope, policy)
            }
        }
    }

    /// Creates a block with the given deploys (equivalent to Scala createBlock, line 233-239).
    ///
    /// This method:
    /// 1. Deploys each datum to casper
    /// 2. Gets a snapshot from casper
    /// 3. Gets validator identity
    /// 4. Calls BlockCreator.create to produce the block
    ///
    /// Returns BlockCreatorResult which may be Created, NoNewDeploys, or ReadOnlyMode.
    pub async fn create_block(
        &mut self,
        deploy_datums: impl TestDeploys,
    ) -> Result<BlockCreatorResult, CasperError> {
        // Deploy all datums
        // Changed by DR-116 (gap G6): a test deploy is a legacy deploy or an
        // offered envelope.
        // for deploy_datum in deploy_datums {
        //     self.casper.deploy(deploy_datum.clone())?;
        // }
        for deploy_datum in deploy_datums.test_deploys() {
            self.deploy(deploy_datum)?;
        }

        // Get snapshot
        let snapshot = self.casper.get_snapshot().await?;

        // Get validator
        let validator = self.casper.get_validator().ok_or_else(|| {
            CasperError::RuntimeError("No validator identity available".to_string())
        })?;

        // Create block using block_creator
        // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B, deletion-manifest.md section
        // 1; keystone ruling; review F3 (a)): a node with the v6 engine builds its block with the
        // engine, as proposer.rs does, and another node with dev's creator, as dev and 3c5d4fe4c
        // do. The branch's creator of offered blocks retires. It was:
        // git show 14b867d52:casper/tests/helper/test_node.rs | sed -n '243,262p'
        let selection = if self.allow_empty_blocks {
            casper::rust::blocks::proposer::proposer::DeploySelection::StandardAllowEmpty
        } else {
            casper::rust::blocks::proposer::proposer::DeploySelection::Standard
        };
        match self.casper.v6.clone() {
            Some(engine) => engine.create_block(&snapshot, &validator, selection).await,
            None => {
                block_creator::create(
                    &snapshot,
                    &validator,
                    None, // dummy_deploy_opt
                    self.deploy_storage.clone(),
                    self.rejected_deploy_buffer.clone(),
                    &self.runtime_manager.clone(),
                    &mut self.block_store.clone(),
                    selection,
                )
                .await
            }
        }
    }

    /// Creates a block with the given deploys, assuming success (equivalent to Scala createBlockUnsafe, line 242-255).
    ///
    /// Unlike create_block, this method:
    /// - Returns the BlockMessage directly (not BlockCreatorResult)
    /// - Errors if block creation fails for any reason
    ///
    /// This is useful for tests that expect block creation to succeed.
    pub async fn create_block_unsafe(
        &mut self,
        deploy_datums: impl TestDeploys,
    ) -> Result<BlockMessage, CasperError> {
        let result = self.create_block(deploy_datums).await?;

        match result {
            BlockCreatorResult::Created(block, ..) => Ok(block),
            _ => Err(CasperError::RuntimeError(format!(
                "Failed creating block: {:?}",
                result
            ))),
        }
    }

    /// Added by DR-134 (DR-71): the adopted policy of the node's offered
    /// genesis. Exploratory reads run the native dry run of this policy.
    pub fn adopted_policy(
        &self,
    ) -> &casper::rust::util::rholang::costacc::genesis_resource_policy::AdoptedResourcePolicy {
        self.casper
            .adopted_resource_policy
            .as_ref()
            .expect("an offered genesis has an adopted policy")
    }

    /// Processes a block through the validation pipeline (equivalent to Scala processBlock, line 257-260).
    ///
    /// This is the wrapper method that processes an existing block through the full validation pipeline.
    pub async fn process_block(
        &mut self,
        block: BlockMessage,
    ) -> Result<ValidBlockProcessing, CasperError> {
        self.ingest
            .lock()
            .await
            .process(self.casper.clone(), block, None)
            .await
    }

    /// Processes a block `from` delivered, as a peer's push or reply.
    pub async fn receive_block(
        &mut self,
        block: BlockMessage,
        from: PeerNode,
    ) -> Result<ValidBlockProcessing, CasperError> {
        self.ingest
            .lock()
            .await
            .process(self.casper.clone(), block, Some(from))
            .await
    }

    /// Adds and processes a block (equivalent to Scala addBlock(block), line 198-199).
    ///
    /// Takes an existing block and processes it through the validation pipeline.
    pub async fn add_block(
        &mut self,
        block: BlockMessage,
    ) -> Result<ValidBlockProcessing, CasperError> {
        self.process_block(block).await
    }

    /// Creates and adds a block from deploys (equivalent to Scala addBlock(deploys), line 201-202).
    ///
    /// This is a convenience method that:
    /// 1. Creates a block from the given deploys
    /// 2. Processes it through the validation pipeline
    /// 3. Returns the block (assuming Valid status)
    pub async fn add_block_from_deploys(
        &mut self,
        deploy_datums: impl TestDeploys,
    ) -> Result<BlockMessage, CasperError> {
        self.add_block_status(deploy_datums, |status| matches!(status, Either::Right(_)))
            .await
    }

    /// Creates and adds a block with expected status validation (equivalent to Scala addBlockStatus, line 223-231).
    ///
    /// This method:
    /// 1. Creates a block from deploys
    /// 2. Processes it through the validation pipeline
    /// 3. Validates the status matches the expected predicate
    /// 4. Returns the block on success
    ///
    /// # Parameters
    /// * `deploy_datums` - Deploys to include in the block
    /// * `expected_status` - Predicate to validate the processing status
    pub async fn add_block_status<F>(
        &mut self,
        deploy_datums: impl TestDeploys,
        expected_status: F,
    ) -> Result<BlockMessage, CasperError>
    where
        F: FnOnce(&ValidBlockProcessing) -> bool,
    {
        // Create block
        let result = self.create_block(deploy_datums).await?;

        // Extract block
        let block = match result {
            BlockCreatorResult::Created(b, ..) => b,
            other => {
                return Err(CasperError::RuntimeError(format!(
                    "Expected Created block, got: {:?}",
                    other
                )))
            }
        };

        // Process block
        let status = self.process_block(block.clone()).await?;

        // Validate status
        if !expected_status(&status) {
            return Err(CasperError::RuntimeError(format!(
                "Block status did not match expected: {:?}",
                status
            )));
        }

        Ok(block)
    }

    /// Publishes a block to other nodes (equivalent to Scala publishBlock, line 204-208).
    ///
    /// This method:
    /// 1. Creates a block from deploys
    /// 2. Triggers handleReceive on all other nodes
    /// 3. Returns the created block
    ///
    /// # Parameters
    /// * `deploy_datums` - Deploys to include in the block
    /// * `nodes` - Other nodes to publish to
    pub async fn publish_block(
        &mut self,
        deploy_datums: impl TestDeploys,
        nodes: &mut [&mut TestNode],
    ) -> Result<BlockMessage, CasperError> {
        // Create and add block
        let block = self.add_block_from_deploys(deploy_datums).await?;

        // Trigger handleReceive on all other nodes (excluding self); the hash
        // announce is spawned by the creator, so pump until it has landed.
        for node in nodes.iter_mut() {
            if node.local != self.local {
                node.pump_until_knows(&block.block_hash).await?;
            }
        }

        Ok(block)
    }

    /// Pumps handle_receive until this node knows the block or a bounded
    /// deadline passes — the announce arrives from a detached task, so a
    /// single pump can run before it is enqueued.
    pub async fn pump_until_knows(&mut self, block_hash: &BlockHash) -> Result<(), CasperError> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            self.handle_receive().await?;
            if self.knows_about(block_hash) || std::time::Instant::now() >= deadline {
                return Ok(());
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }

    /// Helper method to propagate a block from a node at a specific index in a nodes array.
    ///
    /// This method works around Rust's borrow checker limitation where we cannot do:
    /// ```ignore
    /// nodes[0].propagate_block(&deploys, &mut nodes)
    /// ```
    /// because it would require borrowing `nodes` mutably twice:
    /// - First borrow: `nodes[0]` (mutable access to call the method)
    /// - Second borrow: `&mut nodes` (mutable parameter to pass all nodes)
    ///
    /// This helper uses `split_at_mut` to split the array into non-overlapping parts,
    /// allowing the borrow checker to verify that we're accessing different memory regions.
    ///
    /// # Scala equivalent
    /// In Scala this is simply: `nodes(index).propagateBlock(deploys)(nodes: _*)`
    ///
    /// # Parameters
    /// * `nodes` - All nodes in the network
    /// * `index` - Index of the node that should create and propagate the block
    /// * `deploy_datums` - Deploys to include in the block
    pub async fn propagate_block_at_index(
        nodes: &mut [TestNode],
        index: usize,
        deploy_datums: impl TestDeploys,
    ) -> Result<BlockMessage, CasperError> {
        let (before, rest) = nodes.split_at_mut(index);
        let (current, after) = rest.split_at_mut(1);
        let mut all_others: Vec<&mut TestNode> =
            before.iter_mut().chain(after.iter_mut()).collect();
        current[0]
            .propagate_block(deploy_datums, &mut all_others)
            .await
    }

    /// Makes every node receive the blocks of every other node. `sync_with_one`
    /// makes its caller the receiver, so each pair is synced in both directions.
    pub async fn sync_all(nodes: &mut [TestNode]) -> Result<(), CasperError> {
        for sender_idx in 0..nodes.len() {
            for receiver_idx in 0..nodes.len() {
                if sender_idx == receiver_idx {
                    continue;
                }
                let [receiver, sender] = nodes
                    .get_disjoint_mut([receiver_idx, sender_idx])
                    .expect("receiver and sender are different nodes");
                receiver.sync_with_one(sender).await?;
            }
        }
        Ok(())
    }

    /// Helper method to propagate a block from one node to another specific node.
    ///
    /// This method works around Rust's borrow checker limitation where we cannot do:
    /// ```ignore
    /// nodes[from_index].propagate_block(&deploys, &mut [&mut nodes[to_index]])
    /// ```
    /// because it would require borrowing from `nodes` mutably twice.
    ///
    /// This helper uses `split_at_mut` to split the array into non-overlapping parts,
    /// allowing the borrow checker to verify that we're accessing different memory regions.
    ///
    /// # Scala equivalent
    /// In Scala this is simply: `nodes(from_index).propagateBlock(deploys)(nodes(to_index))`
    ///
    /// # Parameters
    /// * `nodes` - All nodes in the network
    /// * `from_index` - Index of the node that should create and propagate the block
    /// * `to_index` - Index of the node that should receive the block
    /// * `deploy_datums` - Deploys to include in the block
    pub async fn propagate_block_to_one(
        nodes: &mut [TestNode],
        from_index: usize,
        to_index: usize,
        deploy_datums: impl TestDeploys,
    ) -> Result<BlockMessage, CasperError> {
        assert_ne!(
            from_index, to_index,
            "from_index and to_index must be different"
        );

        // Split to get mutable references to both nodes without overlapping borrows
        if from_index < to_index {
            let (left, right) = nodes.split_at_mut(to_index);
            let from_node = &mut left[from_index];
            let to_node = &mut right[0];
            from_node
                .propagate_block(deploy_datums, &mut [to_node])
                .await
        } else {
            let (left, right) = nodes.split_at_mut(from_index);
            let to_node = &mut left[to_index];
            let from_node = &mut right[0];
            from_node
                .propagate_block(deploy_datums, &mut [to_node])
                .await
        }
    }

    /// Helper method to publish a block from a node at a specific index to all other nodes.
    ///
    /// This method works around Rust's borrow checker limitation similar to `propagate_block_at_index`.
    ///
    /// # Scala equivalent
    /// In Scala this is simply: `nodes(index).publishBlock(deploys)(nodes: _*)`
    ///
    /// # Parameters
    /// * `nodes` - All nodes in the network
    /// * `index` - Index of the node that should create and publish the block
    /// * `deploy_datums` - Deploys to include in the block
    pub async fn publish_block_at_index(
        nodes: &mut [TestNode],
        index: usize,
        deploy_datums: impl TestDeploys,
    ) -> Result<BlockMessage, CasperError> {
        let (before, rest) = nodes.split_at_mut(index);
        let (current, after) = rest.split_at_mut(1);
        let mut all_others: Vec<&mut TestNode> =
            before.iter_mut().chain(after.iter_mut()).collect();
        current[0]
            .publish_block(deploy_datums, &mut all_others)
            .await
    }

    /// Helper method to publish a block from one node to another specific node.
    ///
    /// # Scala equivalent
    /// In Scala this is simply: `nodes(from_index).publishBlock(deploys)(nodes(to_index))`
    ///
    /// # Parameters
    /// * `nodes` - All nodes in the network
    /// * `from_index` - Index of the node that should create and publish the block
    /// * `to_index` - Index of the node that should receive the block
    /// * `deploy_datums` - Deploys to include in the block
    pub async fn publish_block_to_one(
        nodes: &mut [TestNode],
        from_index: usize,
        to_index: usize,
        deploy_datums: impl TestDeploys,
    ) -> Result<BlockMessage, CasperError> {
        assert_ne!(
            from_index, to_index,
            "from_index and to_index must be different"
        );

        if from_index < to_index {
            let (left, right) = nodes.split_at_mut(to_index);
            let from_node = &mut left[from_index];
            let to_node = &mut right[0];
            from_node.publish_block(deploy_datums, &mut [to_node]).await
        } else {
            let (left, right) = nodes.split_at_mut(from_index);
            let to_node = &mut left[to_index];
            let from_node = &mut right[0];
            from_node.publish_block(deploy_datums, &mut [to_node]).await
        }
    }

    /// Propagates a block to target nodes (equivalent to Scala propagateBlock, line 210-221).
    ///
    /// This method:
    /// 1. Logs block creation
    /// 2. Creates a block from deploys
    /// 3. Logs propagation targets
    /// 4. Calls processBlock on each target node
    /// 5. Returns the created block
    ///
    /// # Parameters
    /// * `deploy_datums` - Deploys to include in the block
    /// * `nodes` - Target nodes to propagate to
    pub async fn propagate_block(
        &mut self,
        deploy_datums: impl TestDeploys,
        nodes: &mut [&mut TestNode],
    ) -> Result<BlockMessage, CasperError> {
        // Log block creation
        tracing::debug!("\n{} creating block", self.name);

        // Create and add block
        let block = self.add_block_from_deploys(deploy_datums).await?;

        // Filter targets (exclude self)
        let targets: Vec<&mut &mut TestNode> = nodes
            .iter_mut()
            .filter(|node| node.local != self.local)
            .collect();

        // Log propagation
        let target_names: Vec<String> = targets.iter().map(|node| node.name.clone()).collect();
        tracing::debug!(
            "{} ! [{}] => {}",
            self.name,
            models::rust::casper::pretty_printer::PrettyPrinter::build_string_block_message(
                &block, true
            ),
            target_names.join(" ; ")
        );

        // Process block on each target
        for node in targets {
            node.process_block(block.clone()).await?;
        }

        Ok(block)
    }

    /// Synchronizes this node with other nodes (equivalent to Scala syncWith, line 293-344):
    /// exchanges messages with them until this node needs no block, or a
    /// bounded number of rounds passes.
    pub async fn sync_with(&mut self, nodes: &mut [&mut TestNode]) -> Result<(), CasperError> {
        const MAX_SYNC_ATTEMPTS: usize = 10;

        // A detached announce may still be in flight, so give it a bounded
        // window before reading no needs as already-synced.
        let mut settle_rounds = 0;
        loop {
            self.handle_receive().await?;
            if self.block_needs().await > 0 || settle_rounds >= 5 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            settle_rounds += 1;
        }

        let mut rounds = 0;
        while rounds < MAX_SYNC_ATTEMPTS && self.block_needs().await > 0 {
            for node in nodes.iter() {
                if node.local != self.local {
                    node.handle_receive().await?;
                }
            }
            self.handle_receive().await?;
            rounds += 1;
        }

        let needs = self.block_needs().await;
        if needs > 0 {
            tracing::warn!(
                "Node {} still needs {} blocks after {} rounds",
                self.local,
                needs,
                MAX_SYNC_ATTEMPTS
            );
        } else {
            tracing::info!(
                "Node {} has every block it needs after {} round(s)",
                self.local,
                rounds
            );
        }
        Ok(())
    }

    /// Blocks this node needs and does not hold.
    pub async fn block_needs(&self) -> usize { self.ingest.lock().await.block_needs() }

    /// Synchronizes with a single node.
    pub async fn sync_with_one(&mut self, node: &mut TestNode) -> Result<(), CasperError> {
        self.sync_with(&mut [node]).await
    }

    /// Checks if this node's DAG holds a block (equivalent to Scala contains, line 346).
    pub fn contains(&self, block_hash: &BlockHash) -> bool {
        self.block_dag_storage
            .contains(block_hash)
            .expect("test node DAG membership read failed")
    }

    /// The block is in the DAG, held by block ingest, or needed (equivalent to Scala knowsAbout, line 347-348).
    pub fn knows_about(&self, block_hash: &BlockHash) -> bool {
        self.contains(block_hash)
            || self.ingest_view.is_held(block_hash)
            || self.ingest_view.is_awaited(block_hash)
    }

    /// Shuts off this node by clearing its transport layer queue (equivalent to Scala shutoff, line 350).
    ///
    /// This is useful for simulating network partitions or node failures in tests.
    pub fn shutoff(&self) -> Result<(), CommError> { self.tle.test_network().clear(&self.local) }

    pub async fn handle_receive(&self) -> Result<(), CasperError> {
        let tle = self.tle.clone();
        let connections_cell = self.connections_cell.clone();
        let rp_conf = self.rp_conf.clone();
        let packet_handler = self.packet_handler.clone();

        let casper = self.casper.clone();
        let ingest = self.ingest.clone();

        let dispatch = Arc::new(
            move |protocol: Protocol| -> std::pin::Pin<
                Box<
                    dyn std::future::Future<Output = Result<CommunicationResponse, CommError>>
                        + Send,
                >,
            > {
                let tle = tle.clone();
                let connections_cell = connections_cell.clone();
                let rp_conf = rp_conf.clone();
                let packet_handler = packet_handler.clone();
                let casper = casper.clone();
                let ingest = ingest.clone();

                Box::pin(async move {
                    match protocol.message {
                        Some(models::routing::protocol::Message::Packet(ref packet)) => {
                            // Extract peer from protocol header
                            let header = protocol.header.as_ref().ok_or_else(|| {
                                CommError::UnexpectedMessage("No header in protocol".to_string())
                            })?;

                            let sender_node = header.sender.as_ref().ok_or_else(|| {
                                CommError::UnexpectedMessage("No sender in header".to_string())
                            })?;

                            // Convert Node to PeerNode
                            let peer = PeerNode {
                                id: NodeIdentifier {
                                    key: sender_node.id.clone(),
                                },
                                endpoint: Endpoint::new(
                                    String::from_utf8_lossy(&sender_node.host).to_string(),
                                    sender_node.tcp_port,
                                    sender_node.udp_port,
                                ),
                            };

                            // Parse CasperMessage to check if it's a BlockMessage
                            use casper::rust::protocol::{
                                casper_message_from_proto, to_casper_message_proto,
                            };
                            use models::rust::casper::protocol::casper_message::CasperMessage;

                            let parse_result = to_casper_message_proto(packet).get();
                            if let Ok(proto) = parse_result {
                                if let Ok(casper_msg) = casper_message_from_proto(proto) {
                                    match casper_msg {
                                        CasperMessage::BlockMessage(block) => {
                                            ingest
                                                .lock()
                                                .await
                                                .process(casper.clone(), block, Some(peer))
                                                .await
                                                .map_err(|e| {
                                                    CommError::CasperError(e.to_string())
                                                })?;

                                            return Ok(
                                                CommunicationResponse::handled_without_message(),
                                            );
                                        }
                                        _ => {
                                            // All other messages: use engine as before
                                            packet_handler.handle_packet(&peer, packet).await?;
                                            return Ok(
                                                CommunicationResponse::handled_without_message(),
                                            );
                                        }
                                    }
                                }
                            }

                            // Fallback: if parsing failed, use packet handler
                            packet_handler.handle_packet(&peer, packet).await?;
                            Ok(CommunicationResponse::handled_without_message())
                        }
                        _ => {
                            handle_messages::handle(
                                &protocol,
                                tle.clone(),
                                Arc::new(NOPPacketHandler::new()),
                                &connections_cell,
                                &rp_conf,
                            )
                            .await
                        }
                    }
                })
            },
        );

        let handle_streamed = Arc::new(
            |_blob: Blob| -> std::pin::Pin<
                Box<dyn std::future::Future<Output = Result<(), CommError>> + Send>,
            > { Box::pin(async move { Ok(()) }) },
        );

        drop(self.tls.handle_receive(dispatch, handle_streamed).await?);

        self.ingest.lock().await.pump(self.casper.clone()).await
    }

    /// Creates a standalone TestNode (single node network)
    pub async fn standalone(genesis: GenesisContext) -> Result<TestNode, CasperError> {
        let nodes = Self::create_network(genesis, 1, None, None, None, None).await?;

        Ok(nodes.into_iter().next().unwrap())
    }

    pub async fn create_v6_network(
        genesis: GenesisContext,
        network_size: usize,
    ) -> Result<Vec<TestNode>, CasperError> {
        Self::create_v6_network_with(genesis, network_size, V6TestConfig::default()).await
    }

    pub async fn create_v6_network_with_block_deploys(
        genesis: GenesisContext,
        network_size: usize,
        max_user_deploys_per_block: u32,
    ) -> Result<Vec<TestNode>, CasperError> {
        Self::create_v6_network_with(genesis, network_size, V6TestConfig {
            max_user_deploys_per_block: Some(max_user_deploys_per_block),
            ..V6TestConfig::default()
        })
        .await
    }

    pub async fn create_v6_network_driven(
        genesis: GenesisContext,
        network_size: usize,
        lag_threshold: Option<u64>,
    ) -> Result<Vec<TestNode>, CasperError> {
        Self::create_v6_network_with(genesis, network_size, V6TestConfig {
            start_engine: false,
            lag_threshold,
            ..V6TestConfig::default()
        })
        .await
    }

    pub async fn create_v6_network_with(
        genesis: GenesisContext,
        network_size: usize,
        config: V6TestConfig,
    ) -> Result<Vec<TestNode>, CasperError> {
        Self::create_network_with_overrides(genesis, network_size, ShardOverrides {
            v6: Some(config),
            ..Default::default()
        })
        .await
    }

    /// Creates a network of TestNodes
    pub async fn create_network(
        genesis: GenesisContext,
        network_size: usize,
        synchrony_constraint_threshold: Option<f64>,
        max_number_of_parents: Option<i32>,
        max_parent_depth: Option<i32>,
        with_read_only_size: Option<usize>,
    ) -> Result<Vec<TestNode>, CasperError> {
        Self::create_network_with_overrides(genesis, network_size, ShardOverrides {
            synchrony_constraint_threshold,
            max_number_of_parents,
            max_parent_depth,
            with_read_only_size,
            ..Default::default()
        })
        .await
    }

    /// `create_network` with shard-conf overrides. A short `deploy_lifespan`
    /// closes deploy validity windows within a handful of blocks instead of ~50;
    /// `finalization_rate: Some(0)` suppresses the detached finalizer, leaving
    /// `finalize()` as the only thing that moves the LFB.
    pub async fn create_network_with_overrides(
        genesis: GenesisContext,
        network_size: usize,
        overrides: ShardOverrides,
    ) -> Result<Vec<TestNode>, CasperError> {
        // Initialize the shared tracing subscriber once per test process.
        // Without this, tracing calls in production code are silently
        // dropped during tests, defeating diagnostic intent. Tests opt
        // in by going through create_network; RUST_LOG is honored.
        crate::init_logger();

        let test_network = TestNetwork::empty();

        // Take the required number of validator keys
        let sks_to_use: Vec<PrivateKey> = genesis
            .validator_sks()
            .into_iter()
            .take(network_size + overrides.with_read_only_size.unwrap_or(0))
            .collect();

        Self::network(
            sks_to_use,
            genesis.clone(),
            None,
            test_network,
            overrides,
            true,
        )
        .await
    }

    pub async fn create_network_with_bootstrap_index(
        genesis: GenesisContext,
        network_size: usize,
        bootstrap_index: usize,
    ) -> Result<Vec<TestNode>, CasperError> {
        crate::init_logger();

        let test_network = TestNetwork::empty();
        let sks_to_use: Vec<PrivateKey> = genesis
            .validator_sks()
            .into_iter()
            .take(network_size)
            .collect();

        Self::network(
            sks_to_use,
            genesis,
            Some(bootstrap_index),
            test_network,
            ShardOverrides::default(),
            true,
        )
        .await
    }

    /// A standalone node that answers `StoreItemsMessage` requests (state
    /// exporter enabled). Regular `standalone`/`create_network` nodes disable
    /// the exporter, so use this when a test must drive the real export path,
    /// e.g. the issue #666 hostile-request resilience check.
    pub async fn standalone_with_state_exporter(
        genesis: GenesisContext,
    ) -> Result<TestNode, CasperError> {
        crate::init_logger();

        let test_network = TestNetwork::empty();
        let sks_to_use: Vec<PrivateKey> = genesis.validator_sks().into_iter().take(1).collect();

        let nodes = Self::network(
            sks_to_use,
            genesis,
            None,
            test_network,
            ShardOverrides::default(),
            false,
        )
        .await?;

        Ok(nodes.into_iter().next().unwrap())
    }

    /// Creates a network of TestNodes
    async fn network(
        sks: Vec<PrivateKey>,
        genesis_context: GenesisContext,
        bootstrap_index: Option<usize>,
        test_network: TestNetwork,
        overrides: ShardOverrides,
        disable_state_exporter: bool,
    ) -> Result<Vec<TestNode>, CasperError> {
        let n = sks.len();
        let with_read_only_size = overrides.with_read_only_size.unwrap_or(0);

        // Generate node names: "node-1", "node-2", ..., "readOnly-{i}" for read-only nodes
        let names: Vec<String> = (1..=n)
            .map(|i| {
                if i <= (n - with_read_only_size) {
                    format!("node-{}", i)
                } else {
                    format!("readOnly-{}", i)
                }
            })
            .collect();

        // Generate is_read_only flags
        let is_read_only: Vec<bool> = (1..=n).map(|i| i > (n - with_read_only_size)).collect();

        // Generate peers using port 40400
        let peers: Vec<PeerNode> = names
            .iter()
            .map(|name| Self::peer_node(name, 40400))
            .collect();
        let bootstrap_peer = bootstrap_index.and_then(|index| peers.get(index).cloned());

        // Create nodes
        let mut nodes = Vec::new();
        for (((name, peer), sk), is_readonly) in names
            .into_iter()
            .zip(peers.into_iter())
            .zip(sks.into_iter())
            .zip(is_read_only.into_iter())
        {
            let node = Self::create_node(
                name,
                peer,
                sk,
                is_readonly,
                test_network.clone(),
                bootstrap_peer.clone(),
                ShardSetup {
                    genesis: &genesis_context,
                    overrides: &overrides,
                    disable_state_exporter,
                    // Added by the ca-canary merge of 2026-11-28 (D.1 scope B; window step 5, fix
                    // F11).
                    standalone: n == 1,
                },
            )
            .await;
            nodes.push(node);
        }

        // Set up connections between all nodes
        for node_a in &nodes {
            for node_b in &nodes {
                if node_a.local != node_b.local {
                    // Add connection from node_a to node_b
                    node_a
                        .connections_cell
                        .flat_modify(|connections| connections.add_conn(node_b.local.clone()))
                        .map_err(|e| {
                            CasperError::RuntimeError(format!("Connection setup failed: {}", e))
                        })?;
                }
            }
        }

        Ok(nodes)
    }

    #[allow(clippy::type_complexity)]
    async fn create_node(
        name: String,
        current_peer_node: PeerNode,
        sk: PrivateKey,
        is_read_only: bool,
        test_network: TestNetwork,
        bootstrap_peer: Option<PeerNode>,
        setup: ShardSetup<'_>,
    ) -> TestNode {
        // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; window step 5, fix F11): the
        // setup also says whether the node is alone. The pattern held only the first three fields.
        let ShardSetup {
            genesis: genesis_context,
            overrides,
            disable_state_exporter,
            standalone,
        } = setup;
        let genesis = genesis_context.genesis_block.clone();
        let synchrony_constraint_threshold =
            overrides.synchrony_constraint_threshold.unwrap_or(0.0);
        let max_number_of_parents = overrides
            .max_number_of_parents
            .unwrap_or(Estimator::UNLIMITED_PARENTS);
        let max_parent_depth = overrides.max_parent_depth;
        let deploy_lifespan = overrides.deploy_lifespan;
        let finalization_rate = overrides.finalization_rate;
        let deploy_admission = overrides.deploy_admission.unwrap_or_default();
        // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B, deletion-manifest.md section
        // 1; keystone ruling): a node whose genesis is protocol 6 builds the v6 engine, as
        // casper.rs starts the engine for a protocol-6 approved block; a test passes `v6` for other
        // engine settings. It was `let v6_config = overrides.v6.clone();`.
        let v6_config = overrides.v6.clone().or_else(|| {
            (genesis.header.version == casper::rust::v6::resource_policy::PROTOCOL_V6)
                .then(V6TestConfig::default)
        });

        let tle = Arc::new(TransportLayerTestImpl::new(test_network.clone()));
        let tls =
            TransportLayerServerTestImpl::new(current_peer_node.clone(), test_network.clone());

        // With shared LMDB, we don't need to copy storage directories.
        // Use the shared LMDB path for data_dir (for logging/debugging purposes only).
        let _new_storage_dir = resources::get_shared_lmdb_path();
        // Each TestNode has its own block and DAG scope. The RSpace scope is
        // the genesis one, shared by every node, unless the node keeps its own.
        let rspace_scope = if overrides.own_rspace {
            let scope = resources::generate_scope_id();
            seed_rspace(&genesis_context.rspace_scope_id, &scope).await;
            scope
        } else {
            genesis_context.rspace_scope_id.clone()
        };
        let mut kvm = resources::mk_test_rnode_store_manager_with_shared_rspace(
            genesis_context,
            &rspace_scope,
        )
        .await
        .expect("Failed to create store manager with shared RSpace");

        let block_store_base = KeyValueBlockStore::create_from_kvm(&mut *kvm)
            .await
            .unwrap();
        let block_store = block_store_base;

        // Initialize block store with genesis block
        block_store
            .put(genesis.block_hash.clone(), &genesis)
            .expect("Failed to store genesis block in TestNode");

        let block_dag_storage = resources::block_dag_storage_from_dyn(&mut *kvm)
            .await
            .unwrap();

        // Initialize DAG storage with genesis block metadata
        block_dag_storage
            .insert(
                &genesis,
                block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Approved,
            )
            .expect("Failed to insert genesis into DAG storage in TestNode");
        let deploy_storage = Arc::new(
            resources::key_value_deploy_storage_from_dyn(&mut *kvm)
                .await
                .unwrap(),
        );

        let rejected_deploy_buffer = Arc::new(Mutex::new(
            resources::key_value_rejected_deploy_buffer_from_dyn(&mut *kvm)
                .await
                .unwrap(),
        ));

        let rspace_store = (*kvm).r_space_stores().await.unwrap();
        let mergeable_store = resources::mergeable_store_from_dyn(&mut *kvm)
            .await
            .unwrap();
        // Use create_with_history to ensure tests can reset to genesis state root hash
        let (runtime_manager, _) = RuntimeManager::create_with_history(
            rspace_store,
            mergeable_store,
            Genesis::default_mergeable_tags_arc(),
            rholang::rust::interpreter::external_services::ExternalServices::noop(),
        );
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 30, ruling O3; step 5): a node
        // whose genesis is protocol 6 sets the protocol flag when it is created, as casper.rs does
        // from the approved block, so each runtime registers `rho:rev:wallet`.
        // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B, deletion-manifest.md section
        // 1; keystone ruling): every protocol-6 genesis now builds the engine (`v6_config` above).
        // The text of ruling O3 ended: "The engine is still built only for a v6 configuration."
        if genesis.header.version == casper::rust::v6::resource_policy::PROTOCOL_V6 {
            runtime_manager.set_protocol_v6(true);
        }
        let connections_cell = ConnectionsCell::new();
        let _clique_oracle = CliqueOracleImpl;
        let estimator = Estimator::apply();
        let mut rp_conf = create_rp_conf_ask(current_peer_node.clone(), None, None);
        if let Some(bootstrap_peer) = bootstrap_peer {
            rp_conf.bootstrap = Some(bootstrap_peer);
        }
        let event_publisher = F1r3flyEvents::new();
        let ingest = InlineIngest::new(
            block_store.clone(),
            block_dag_storage.clone(),
            genesis.clone(),
            tle.clone(),
            connections_cell.clone(),
            rp_conf.clone(),
        )
        .expect("block ingest opens on a fresh DAG storage");
        let ingest_handle = ingest.handle();
        let ingest_view = ingest.view().clone();

        let _ = test_network.add_peer(&current_peer_node);

        // Proposer
        let validator_id_opt = if is_read_only {
            None
        } else {
            Some(ValidatorIdentity::new(&sk))
        };

        let _proposer_opt = validator_id_opt.as_ref().map(|vi| {
            new_proposer(
                vi.clone(),
                None,
                runtime_manager.clone(),
                block_store.clone(),
                deploy_storage.clone(),
                rejected_deploy_buffer.clone(),
                tle.clone(),
                connections_cell.clone(),
                rp_conf.clone(),
                event_publisher.clone(),
                false, // allow_empty_blocks - disabled for tests
            )
        });

        let shard_id = "root".to_string();
        let finalization_rate = finalization_rate.unwrap_or(1);

        let _approved_block = ApprovedBlock {
            candidate: ApprovedBlockCandidate {
                block: genesis.clone(),
                required_sigs: 0,
            },
            floor_seed: None,
            sigs: vec![],
        };
        let consensus_parameters = runtime_manager
            .get_consensus_parameters(&genesis.body.state.post_state_hash)
            .await
            .expect("consensus parameters read from the test genesis")
            .expect("test genesis exposes getConsensusParameters");
        let epoch_length = consensus_parameters.epoch_length;
        let shard_conf = CasperShardConf {
            fault_tolerance_threshold: 0.1,
            fault_tolerance_threshold_ppm: 100_000,
            shard_name: shard_id.clone(),
            parent_shard_id: "".to_string(),
            finalization_rate,
            max_number_of_parents,
            // Realistic depth bound by default: i32::MAX disabled the depth
            // check entirely, so fixtures could lean on unbounded parent
            // spread that no configured shard permits. Specs that need the
            // check off pass an explicit override.
            max_parent_depth: max_parent_depth.unwrap_or(30),
            synchrony_constraint_threshold: synchrony_constraint_threshold as f32,
            height_constraint_threshold: i64::MAX,
            // Validators will try to put deploy in a block only for next `deploy_lifespan` blocks.
            // Required to enable protection from re-submitting duplicate deploys
            deploy_lifespan: deploy_lifespan.unwrap_or(50),
            deploy_admission,
            casper_version: genesis.header.version,
            bond_minimum: 0.into(),
            bond_maximum: (i64::MAX as u64).into(),
            epoch_length,
            quarantine_length: 20000,
            min_phlo_price: (1).into(),
            max_phlo_limit: consensus_parameters.max_phlo_limit,
            deploy_heartbeat_wake_enabled: false, // Disabled to prevent deploy loss
            // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; window step 5, fix F11): a
            // node without a peer skips the progress check, as casper_launch.rs sets it for a
            // standalone node (`disable_validator_progress_check: standalone`). A protocol-6 block
            // has no system deploy, so an empty one is never the heartbeat block that validate.rs
            // exempts, and the only validator of a one-node network can make progress only with
            // its own empty blocks (v6_network.rs `records_of`). It was
            // `disable_validator_progress_check: false,`.
            disable_validator_progress_check: standalone,
            enable_mergeable_channel_gc: false, // Keep mergeable data unless GC is explicitly enabled
            mergeable_channels_gc_depth_buffer: 10,
            v6_order_then_execute: v6_config.is_some(),
            max_user_deploys_per_block: v6_config
                .as_ref()
                .and_then(|config| config.max_user_deploys_per_block)
                .unwrap_or(CasperShardConf::new().max_user_deploys_per_block),
            ..CasperShardConf::new()
        };
        let v6_engine = v6_config.as_ref().map(|config| {
            v6_engine_for_test(
                config,
                &genesis,
                Arc::new(runtime_manager.clone()),
                block_store.clone(),
                block_dag_storage.clone(),
                deploy_storage.clone(),
            )
        });

        // DR-99: the harness adopts the genesis policy once, as hash_set_casper
        // does. A shard configuration that differs from the genesis policy
        // leaves no adopted policy, so such a test fails only when it uses the
        // offered path, as it did when the policy was loaded at each use.
        let adopted_resource_policy = match runtime_manager
            .find_genesis_resource_policy(&genesis.body.state.post_state_hash)
            .await
            .expect("test genesis resource policy query must succeed")
        {
            Some(_) => casper::rust::util::rholang::costacc::genesis_resource_policy::AdoptedResourcePolicy::load(
                &runtime_manager,
                &genesis,
                &shard_conf,
            )
            .await
            .ok(),
            None => None,
        };

        let finalized_bond_cache =
            casper::rust::engine::multi_parent_casper::FinalizedBondCache::from_storage(
                &block_dag_storage,
                validator_id_opt.as_ref(),
            )
            .unwrap();
        let finalization = casper::rust::engine::multi_parent_casper::FinalizationContext {
            observer: std::sync::Arc::new(std::sync::OnceLock::new()),
            finalized_bond_cache: finalized_bond_cache.clone(),
            block_dag_storage: block_dag_storage.clone(),
            block_store: block_store.clone(),
            runtime_manager: Arc::new(runtime_manager.clone()),
            event_publisher: event_publisher.clone(),
            divergence_monitor: std::sync::Arc::new(
                casper::rust::engine::multi_parent_casper::DivergenceMonitor::default(),
            ),
            deploy_storage: deploy_storage.clone(),
            shard_conf,
            v6: v6_engine.clone(),
        };
        let casper_impl = MultiParentCasperImpl {
            observer: finalization.observer.clone(),
            divergence_monitor: finalization.divergence_monitor.clone(),
            ingest: ingest_handle.clone(),
            event_publisher: event_publisher.clone(),
            runtime_manager: finalization.runtime_manager.clone(),
            estimator: estimator.clone(),
            block_store: block_store.clone(),
            block_dag_storage: block_dag_storage.clone(),
            deploy_storage: deploy_storage.clone(),
            rejected_deploy_buffer: rejected_deploy_buffer.clone(),
            validator_id: validator_id_opt.clone(),
            finalized_bond_cache,
            casper_shard_conf: finalization.shard_conf.clone(),
            approved_block: genesis.clone(),
            offered_funded_active: runtime_manager
                .find_genesis_resource_policy(&genesis.body.state.post_state_hash)
                .await
                .expect("test genesis resource policy query must succeed")
                .is_some_and(|policy| policy.schedule.offered_funded_v6_active()),
            adopted_resource_policy,
            effective_anchor: std::sync::Arc::new(std::sync::atomic::AtomicI64::new(0)),
            finalizer: casper::rust::engine::multi_parent_casper::Finalizer::start(finalization),
            heartbeat_signal_ref: casper::rust::heartbeat_signal::new_heartbeat_signal_ref(),
            deploys_in_scope_cache: std::sync::Arc::new(parking_lot::Mutex::new(None)),
            active_validators_cache: std::sync::Arc::new(tokio::sync::Mutex::new(
                std::collections::HashMap::new(),
            )),
            v6: v6_engine,
            judged_twins: std::sync::Arc::new(
                casper::rust::util::bounded_cache::BoundedCache::new(
                    MultiParentCasperImpl::MAX_JUDGED_TWINS,
                ),
            ),
        };

        let casper = Arc::new(casper_impl);

        // Create Running engine

        // Create the_init as a no-op async function
        let the_init: Arc<
            dyn Fn() -> std::pin::Pin<
                    Box<dyn std::future::Future<Output = Result<(), CasperError>> + Send>,
                > + Send
                + Sync,
        > = Arc::new(|| Box::pin(async { Ok(()) }));

        let engine_cell = EngineCell::init();

        let running_engine = Running::new(
            ingest_handle,
            casper.clone() as Arc<dyn MultiParentCasper + Send + Sync>,
            _approved_block.clone(),
            the_init,
            disable_state_exporter,
            tle.clone(),
            rp_conf.clone(),
            None,
        );
        engine_cell.set(Arc::new(running_engine)).await;

        // Create CasperPacketHandler
        let packet_handler = CasperPacketHandler::new(engine_cell.clone());

        TestNode {
            name,
            local: current_peer_node,
            tle,
            tls,
            genesis,
            validator_id_opt,
            ingest: Arc::new(tokio::sync::Mutex::new(ingest)),
            ingest_view,
            block_store,
            block_dag_storage,
            deploy_storage,
            rejected_deploy_buffer,
            runtime_manager,
            connections_cell,
            rp_conf,
            casper,
            engine_cell,
            packet_handler,
            allow_empty_blocks: false,
        }
    }

    /// Creates a PeerNode with the given name and port
    fn peer_node(name: &str, port: u32) -> PeerNode {
        // Node IDs are a fixed 20 bytes; the name seeds the leading ones.
        let mut key = [0u8; 20];
        let seed = name.as_bytes();
        let taken = seed.len().min(key.len());
        key[..taken].copy_from_slice(&seed[..taken]);
        let node_id = NodeIdentifier::new(&hex::encode(key)).expect("a padded name is a valid ID");
        let endpoint = Self::endpoint(port);

        PeerNode {
            id: node_id,
            endpoint,
        }
    }

    /// Creates an endpoint with the given port for both TCP and UDP
    fn endpoint(port: u32) -> Endpoint { Endpoint::new("host".to_string(), port, port) }

    /// Propagates messages across all nodes until all queues are empty (equivalent to Scala propagate, line 640-649).
    ///
    /// This static method:
    /// 1. Repeatedly calls handleReceive on all nodes
    /// 2. Checks if all message queues are empty after each round
    /// 3. Continues until all queues are empty (heat death) or max iterations
    ///
    /// This is useful for simulating complete message propagation in tests.
    ///
    /// # Parameters
    /// * `nodes` - All nodes in the network to propagate messages between
    pub async fn propagate(nodes: &mut [&mut TestNode]) -> Result<(), CasperError> {
        if nodes.is_empty() {
            return Ok(());
        }

        const MAX_PROPAGATION_ROUNDS: usize = 100;
        let mut rounds = 0;

        // Keep propagating until queues are empty or max rounds
        loop {
            if rounds >= MAX_PROPAGATION_ROUNDS {
                tracing::warn!(
                    "Propagation stopped after {} rounds - queues may not be empty",
                    MAX_PROPAGATION_ROUNDS
                );
                break;
            }

            // Call handleReceive on all nodes (matching Scala's traverse_)
            for node in nodes.iter() {
                node.handle_receive().await?;
            }

            // Check heat death: all queues empty
            let mut any_messages = false;
            for node in nodes.iter() {
                let queue_size = node
                    .tle
                    .test_network()
                    .peer_queue(&node.local)
                    .unwrap_or_else(|_| std::collections::VecDeque::new())
                    .len();
                if queue_size > 0 {
                    any_messages = true;
                    break;
                }
            }

            // If no messages remain, we've reached heat death
            if !any_messages {
                break;
            }

            rounds += 1;
        }

        tracing::debug!("Propagation completed after {} rounds", rounds);
        Ok(())
    }
}
