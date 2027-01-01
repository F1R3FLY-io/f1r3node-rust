// See casper/src/test/scala/coop/rchain/casper/engine/Setup.scala

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex};

use block_storage::rust::dag::block_dag_key_value_storage::BlockDagKeyValueStorage;
use block_storage::rust::dag::block_metadata_store::BlockMetadataStore;
use block_storage::rust::deploy::key_value_deploy_storage::{
    KeyValueDeployStorage, KeyValueRejectedDeployBuffer,
};
use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use casper::rust::blocks::ingest::block_ingest::{IngestHandle, IngestPorts};
use casper::rust::casper::{CasperShardConf, MultiParentCasper};
use casper::rust::engine::block_approver_protocol::{BlockApproverProtocol, GenesisInputs};
use casper::rust::engine::casper_launch::CasperLaunchImpl;
use casper::rust::engine::engine_cell::EngineCell;
use casper::rust::engine::running::Running;
use casper::rust::errors::CasperError;
use casper::rust::estimator::Estimator;
use casper::rust::genesis::genesis::Genesis;
use casper::rust::heartbeat_signal::{new_heartbeat_signal_ref, HeartbeatSignalRef};
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use casper::rust::validator_identity::ValidatorIdentity;
use comm::rust::peer_node::{Endpoint, NodeIdentifier, PeerNode};
use comm::rust::rp::connect::{Connections, ConnectionsCell};
use comm::rust::rp::rp_conf::RPConf;
use comm::rust::test_instances::{create_rp_conf_ask, TransportLayerStub};
use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
use models::routing::Protocol;
use models::rust::block_hash::{BlockHash, BlockHashSerde};
use models::rust::block_metadata::BlockMetadata;
use models::rust::casper::protocol::casper_message::{
    ApprovedBlock, ApprovedBlockCandidate, BlockMessage, CasperMessage, HasBlock,
};
use models::rust::validator::ValidatorSerde;
use prost::bytes::Bytes;
use prost::Message;
use rspace_plus_plus::rspace::state::rspace_state_manager::RSpaceStateManager;
use shared::rust::shared::f1r3fly_events::F1r3flyEvents;
use shared::rust::store::key_value_typed_store_impl::KeyValueTypedStoreImpl;

use crate::helper::no_ops_casper_effect::NoOpsCasperEffect;
use crate::util::genesis_builder::GenesisBuilder;
use crate::util::rholang::resources::mk_test_rnode_store_manager_from_genesis;
use crate::util::test_mocks::MockKeyValueStore;

/// Test fixture struct to hold all test dependencies
#[allow(clippy::type_complexity)]
pub struct TestFixture {
    // Scala: implicit val transportLayer = new TransportLayerStub[Task]
    pub transport_layer: Arc<TransportLayerStub>,
    // Scala: val local: PeerNode = peerNode("src", 40400)
    pub local: PeerNode,
    // Scala: val networkId = "test"
    pub network_id: String,
    // TODO NOT in Scala Setup - created locally in each Scala test as: implicit val casper = NoOpsCasperEffect[Task]().unsafeRunSync
    // In Rust TestFixture for convenience to avoid recreating in each test
    pub casper: NoOpsCasperEffect,
    // TODO NOT in Scala Setup - created locally in each test as: new Running(..., casper, approvedBlock, ...)
    // In Rust TestFixture for convenience to avoid recreating in each test
    // NOTE: Running now uses Arc<dyn MultiParentCasper> instead of generic M parameter
    pub engine: Running<TransportLayerStub>,
    pub ingest: IngestHandle,
    /// What the engine handed to block ingest, for inspection.
    pub ingest_ports: Arc<tokio::sync::Mutex<IngestPorts>>,
    delivered_to_ingest: Arc<Mutex<HashSet<BlockHash>>>,
    // Scala Step 4: implicit val rspaceStateManager = RSpacePlusPlusStateManagerImpl(exporter, importer)
    pub rspace_state_manager: RSpaceStateManager,
    // Scala: implicit val runtimeManager = RuntimeManager[Task](rspace, replay, historyRepo, mStore, Genesis.NonNegativeMergeableTagName)
    pub runtime_manager: Arc<RuntimeManager>,
    // Scala: implicit val estimator = Estimator[Task](Estimator.UnlimitedParents, None)
    pub estimator: Estimator,
    pub rspace_store: rspace_plus_plus::rspace::rspace::RSpaceStore,
    // Scala: implicit val blockStore = KeyValueBlockStore[Task](kvm).unsafeRunSync(...)
    pub block_store: KeyValueBlockStore,
    // Scala: implicit val lab = LastApprovedBlock.of[Task].unsafeRunSync(...)
    pub last_approved_block: Arc<Mutex<Option<ApprovedBlock>>>,
    // Scala: implicit val casperShardConf = CasperShardConf(-1, shardId, "", finalizationRate, ...)
    pub casper_shard_conf: CasperShardConf,
    // Scala: val genesis: BlockMessage = context.genesisBlock
    pub genesis: BlockMessage,
    // Scala: val (validatorSk, validatorPk) = context.validatorKeyPairs.head
    pub validator_sk: PrivateKey,
    // Scala: val (validatorSk, validatorPk) = context.validatorKeyPairs.head
    pub validator_pk: PublicKey,
    // TODO NOT in Scala Setup - created locally in each test as: ApprovedBlockCandidate(block = genesis, requiredSigs = 0)
    // In Rust TestFixture for convenience (used in initializing_spec.rs)
    pub approved_block_candidate: ApprovedBlockCandidate,
    // TODO NOT in Scala Setup - Scala passes inline: getHistoryAndData(startPath, skip = 0, take = chunkSize)
    // Rust extracts to struct for reusability (used multiple times in initializing_spec.rs)
    pub exporter_params: ExporterParams,
    // Scala: val requiredSigs = 1
    pub required_sigs: i32,
    // Scala: val validatorId = ValidatorIdentity(validatorPk, validatorSk, "secp256k1")
    pub validator_id: ValidatorIdentity,
    // Scala: val bap = BlockApproverProtocol.of[Task](validatorId, deployTimestamp, ...)
    pub bap: BlockApproverProtocol<TransportLayerStub>,
    // Scala: implicit val rpConf = createRPConfAsk[Task](local)
    pub rp_conf_ask: RPConf,
    // Scala: implicit val connectionsCell: ConnectionsCell[Task] = Cell.unsafe[Task, Connections](List(local))
    pub connections_cell: ConnectionsCell,
    // TODO NOT in Scala Setup - created locally in each test as: implicit val eventBus = EventPublisher.noop[Task]
    // In Rust TestFixture for convenience to avoid recreating in each test
    pub event_publisher: F1r3flyEvents,
    // TODO NOT in Scala Setup - created locally in each test as: implicit val engineCell = Cell.unsafe[Task, Engine[Task]](Engine.noop)
    // In Rust TestFixture for convenience to avoid recreating in each test
    pub engine_cell: Arc<EngineCell>,
    // Scala: implicit val blockDagStorage = BlockDagKeyValueStorage.create(kvm).unsafeRunSync(...)
    pub block_dag_storage: BlockDagKeyValueStorage,
    // Scala: implicit val deployStorage = KeyValueDeployStorage[Task](kvm).unsafeRunSync(...)
    pub deploy_storage: KeyValueDeployStorage,
    pub rejected_deploy_buffer: Arc<std::sync::Mutex<KeyValueRejectedDeployBuffer>>,
}

impl TestFixture {
    pub async fn new() -> Self { Self::build(false, None).await }

    /// A fixture whose genesis state lives in an RSpace scope no other test
    /// shares, for tests that prune history.
    pub async fn with_own_rspace() -> Self { Self::build(true, None).await }

    pub async fn at_protocol(protocol_version: Option<i64>) -> Self {
        Self::build(false, protocol_version).await
    }

    async fn build(own_rspace: bool, protocol_version: Option<i64>) -> Self {
        // Scala: val params @ (_, _, genesisParams) = GenesisBuilder.buildGenesisParameters()
        let mut genesis_builder = GenesisBuilder::new();
        let mut genesis_parameters_tuple =
            GenesisBuilder::build_genesis_parameters_with_defaults(None, None);
        if let Some(version) = protocol_version {
            genesis_parameters_tuple.2.version = version;
        }
        let (_, _, genesis_params) = genesis_parameters_tuple.clone();

        // Scala: val context = GenesisBuilder.buildGenesis(params)
        let context = if own_rspace {
            genesis_builder
                .build_genesis_in_own_scope(genesis_parameters_tuple.clone())
                .await
        } else {
            genesis_builder
                .build_genesis_with_parameters(Some(genesis_parameters_tuple.clone()))
                .await
        }
        .expect("Failed to build genesis context");

        // Scala: val genesis: BlockMessage = context.genesisBlock
        let genesis = context.genesis_block.clone();

        // Scala: val (validatorSk, validatorPk) = context.validatorKeyPairs.head
        let (validator_sk, validator_pk) = context
            .validator_key_pairs
            .first()
            .expect("No validator key pairs available")
            .clone();

        // Scala: val networkId = "test"
        let network_id = "test".to_string();

        // Scala: val spaceKVManager = mkTestRNodeStoreManager[Task](context.storageDirectory).runSyncUnsafe()
        // IMPORTANT: Use shared LMDB environment with scope to ensure test isolation
        // Use genesis scope_id to access genesis RSpace history for tests that need genesis state
        let mut space_kv_manager = mk_test_rnode_store_manager_from_genesis(&context);

        // Scala Step 1-2: val spaces = RSpacePlusPlus_RhoTypes.createWithReplay[Task, ...](context.storageDirectory.toString())
        // Scala's createWithReplay calls Rust RSpace++ code which uses the real Matcher (not DummyMatcher)
        // In Rust, we must use RuntimeManager::create_with_history to match this behavior
        // Use r_space_stores() from the shared LMDB environment instead of directory-based stores
        let rspace_store = (*space_kv_manager)
            .r_space_stores()
            .await
            .expect("Failed to create RSpace store from shared LMDB");

        // Scala: val mStore = RuntimeManager.mergeableStore(spaceKVManager).unsafeRunSync(scheduler)
        let m_store =
            crate::util::rholang::resources::mergeable_store_from_dyn(&mut *space_kv_manager)
                .await
                .expect("Failed to create mergeable store");

        // Scala: implicit val runtimeManager = RuntimeManager[Task](rspace, replay, historyRepo, mStore, ...)
        // Use the SAME rspace_store we just opened (RSpaceStore is Clone, so this is cheap)
        let (runtime_manager, history_repo) = RuntimeManager::create_with_history(
            rspace_store.clone(), // Clone the Arc-wrapped store (cheap operation)
            m_store,
            Genesis::default_mergeable_tags_arc(),
            rholang::rust::interpreter::external_services::ExternalServices::noop(),
        );

        // Scala Step 3: val (exporter, importer) = { (historyRepo.exporter.unsafeRunSync, historyRepo.importer.unsafeRunSync) }
        let exporter_trait = history_repo.exporter();
        let importer_trait = history_repo.importer();
        let rspace_state_manager = RSpaceStateManager::new(exporter_trait, importer_trait);

        // Scala: val kvm = InMemoryStoreManager[Task]()
        // In Scala, InMemoryStoreManager creates separate stores for each name via kvm.store("name")
        // We simulate this by creating separate shared HashMaps for each "database name"
        let kvm_blockstorage = Arc::new(Mutex::new(HashMap::new()));
        let kvm_approved_block = Arc::new(Mutex::new(HashMap::new()));
        let kvm_dagstorage_metadata = Arc::new(Mutex::new(HashMap::new()));
        let kvm_dagstorage_latest_messages = Arc::new(Mutex::new(HashMap::new()));
        let kvm_deploystorage = Arc::new(Mutex::new(HashMap::new()));

        // Scala: implicit val blockStore = KeyValueBlockStore[Task](kvm).unsafeRunSync(...)
        // Each storage gets its own "database" from kvm, equivalent to kvm.store("blockstorage")
        let store = Arc::new(MockKeyValueStore::with_shared_data(
            kvm_blockstorage.clone(),
        ));
        let store_approved_block = Arc::new(MockKeyValueStore::with_shared_data(
            kvm_approved_block.clone(),
        ));
        let block_store = KeyValueBlockStore::new(store, store_approved_block);

        // Scala: implicit val blockDagStorage = BlockDagKeyValueStorage.create(kvm).unsafeRunSync(...)
        // NOTE: Changed from KeyValueDagRepresentation to BlockDagKeyValueStorage because:
        // - Scala uses BlockDagStorage trait with insert() method
        // - In Rust, insert() is only on BlockDagKeyValueStorage (persistent storage)
        // - KeyValueDagRepresentation is just an in-memory snapshot
        // - GenesisValidator and Initializing need insert() to record blocks in DAG
        // - This matches Scala Setup.scala which creates BlockDagKeyValueStorage.create(kvm)
        let metadata_store = Arc::new(MockKeyValueStore::with_shared_data(
            kvm_dagstorage_metadata.clone(),
        ));
        let metadata_typed_store =
            KeyValueTypedStoreImpl::<BlockHashSerde, BlockMetadata>::new(metadata_store);
        let block_metadata_store = BlockMetadataStore::new(metadata_typed_store);

        let latest_messages_store = Arc::new(MockKeyValueStore::with_shared_data(
            kvm_dagstorage_latest_messages.clone(),
        ));
        let latest_messages_typed_store =
            KeyValueTypedStoreImpl::<ValidatorSerde, BlockHashSerde>::new(latest_messages_store);

        let block_dag_storage_unwrapped = BlockDagKeyValueStorage::from_parts(
            Arc::new(parking_lot::RwLock::new(())),
            latest_messages_typed_store,
            Arc::new(parking_lot::RwLock::new(block_metadata_store)),
            KeyValueTypedStoreImpl::new(Arc::new(
                rspace_plus_plus::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore::new(),
            )),
            KeyValueTypedStoreImpl::new(Arc::new(
                rspace_plus_plus::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore::new(),
            )),
            Arc::new(AtomicU64::new(0)),
        );

        // Insert genesis block into DAG storage (approved = true, invalid = false)
        block_dag_storage_unwrapped
            .insert(
                &genesis,
                block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Approved,
            )
            .expect("Failed to insert genesis into BlockDagStorage");

        // OLD CODE (kept for reference, replaced with BlockDagKeyValueStorage):
        // let block_dag_storage = KeyValueDagRepresentation {
        //     dag_set: Default::default(),
        //     latest_messages_map: Default::default(),
        //     child_map: Default::default(),
        //     height_map: Default::default(),
        //     invalid_blocks_set: Default::default(),
        //     last_finalized_block_hash: genesis.block_hash.clone(),
        //     finalized_blocks_set: Default::default(),
        //     block_metadata_index: Arc::new(std::sync::RwLock::new(block_metadata_store)),
        //     deploy_index: Arc::new(std::sync::RwLock::new(deploy_typed_store)),
        // };
        // block_dag_storage.dag_set.insert(genesis.block_hash.clone());
        // block_dag_storage.finalized_blocks_set.insert(genesis.block_hash.clone());

        // Scala: implicit val deployStorage = KeyValueDeployStorage[Task](kvm).unsafeRunSync(...)
        // Equivalent to kvm.store("deploystorage")
        let deploy_storage_store = Arc::new(MockKeyValueStore::with_shared_data(
            kvm_deploystorage.clone(),
        ));
        let deploy_storage = KeyValueDeployStorage::from_stores(
            deploy_storage_store,
            Arc::new(MockKeyValueStore::new()),
            Arc::new(MockKeyValueStore::new()),
        )
        .unwrap();

        // Rejected-deploy buffer: mirrors the deploy storage shape with its own backing store.
        let rejected_buffer_store = Arc::new(MockKeyValueStore::new());
        let rejected_deploy_buffer = Arc::new(std::sync::Mutex::new(
            KeyValueRejectedDeployBuffer::from_stores(
                rejected_buffer_store,
                Arc::new(MockKeyValueStore::new()),
                Arc::new(MockKeyValueStore::new()),
            )
            .unwrap(),
        ));

        // Scala: implicit val estimator = Estimator[Task](Estimator.UnlimitedParents, None)
        let estimator = Estimator::apply();

        // Create NoOpsCasperEffect with comprehensive dependencies from genesis context
        // NoOpsCasperEffect will use the same kvm_blockstorage for its internal block store
        // This ensures consistency with the external block_store
        // NOTE: NoOpsCasperEffect requires KeyValueDagRepresentation, so we get it from BlockDagKeyValueStorage
        let block_dag_representation = block_dag_storage_unwrapped
            .get_representation()
            .expect("dag representation");

        // Wrap RuntimeManager in Arc<Mutex<>> for shared mutable access
        let runtime_manager_shared = Arc::new(runtime_manager);

        let casper = NoOpsCasperEffect::new_with_shared_kvm(
            None, // estimator_func
            runtime_manager_shared.clone(),
            block_store.clone(),
            block_dag_representation,
            kvm_blockstorage.clone(),
        );

        let (ingest, ingest_ports) =
            IngestHandle::open(block_store.clone(), block_dag_storage_unwrapped.clone())
                .expect("block ingest opens on a fresh DAG storage");

        let approved_block = ApprovedBlock {
            candidate: ApprovedBlockCandidate {
                block: genesis.clone(),
                required_sigs: 0,
            },
            sigs: Vec::new(),
            anchor_proof: None,
        };

        let approved_block_candidate = ApprovedBlockCandidate {
            block: genesis.clone(),
            required_sigs: 0,
        };

        let last_approved_block = Arc::new(Mutex::new(None::<ApprovedBlock>));

        // Scala: val shardId = genesisParams.shardId
        // Scala: val finalizationRate = 1
        let shard_id = genesis_params.shard_id.clone();
        let finalization_rate = 1i32;

        // Scala: implicit val casperShardConf = CasperShardConf(-1, shardId, "", finalizationRate, ...)
        let mut casper_shard_conf = CasperShardConf::new();
        casper_shard_conf.fault_tolerance_threshold = -1.0;
        casper_shard_conf.shard_name = shard_id;
        casper_shard_conf.parent_shard_id = "".to_string();
        casper_shard_conf.finalization_rate = finalization_rate;
        casper_shard_conf.max_number_of_parents = i32::MAX;
        casper_shard_conf.max_parent_depth = i32::MAX;
        casper_shard_conf.synchrony_constraint_threshold = 0.0;
        casper_shard_conf.height_constraint_threshold = i64::MAX;
        casper_shard_conf.deploy_lifespan = 50;
        casper_shard_conf.casper_version = 1;
        casper_shard_conf.bond_minimum = genesis_params.proof_of_stake.minimum_bond.clone();
        casper_shard_conf.bond_maximum = genesis_params.proof_of_stake.maximum_bond.clone();
        casper_shard_conf.epoch_length = genesis_params.proof_of_stake.epoch_length;
        casper_shard_conf.quarantine_length = genesis_params.proof_of_stake.quarantine_length;
        casper_shard_conf.min_phlo_price = (1).into();
        casper_shard_conf.max_phlo_limit = genesis_params.proof_of_stake.max_phlo_limit;

        // **Scala equivalent**: exporter params with skip and take
        let exporter_params = ExporterParams {
            skip: 0,
            take: casper::rust::engine::lfs_tuple_space_requester::PAGE_SIZE,
        };

        // Scala: val requiredSigs = 1 from Setup.scala
        let required_sigs = 1i32;

        // Scala: val validatorId = ValidatorIdentity(validatorPk, validatorSk, "secp256k1")
        let validator_id = ValidatorIdentity {
            public_key: validator_pk.clone(),
            private_key: validator_sk.clone(),
            signature_algorithm: "secp256k1".to_string(),
        };

        // Extract bonds from genesis validators for bap
        let bonds: HashMap<PublicKey, shared::rust::token_amount::TokenAmount> = genesis_params
            .proof_of_stake
            .validators
            .iter()
            .map(|v| (v.pk.clone(), v.stake.clone()))
            .collect();

        // Scala: val local: PeerNode = peerNode("src", 40400)
        let local = peer_node("src", 40400);

        // Scala: implicit val transportLayer = new TransportLayerStub[Task]
        let transport_layer = Arc::new(TransportLayerStub::new());

        // Scala: implicit val rpConf = createRPConfAsk[Task](local)
        let rp_conf = create_rp_conf_ask(local.clone(), None, None);

        let genesis_inputs = GenesisInputs::new(
            genesis_params.vaults.clone(),
            bonds,
            genesis_params.proof_of_stake.minimum_bond,
            genesis_params.proof_of_stake.maximum_bond,
            genesis_params.proof_of_stake.epoch_length,
            genesis_params.proof_of_stake.quarantine_length,
            genesis_params.proof_of_stake.number_of_active_validators,
            genesis_params.proof_of_stake.fault_tolerance_threshold_ppm,
            genesis_params.proof_of_stake.max_parent_depth,
            genesis_params.proof_of_stake.deploy_lifespan,
            genesis_params.proof_of_stake.min_phlo_price,
            genesis_params.proof_of_stake.max_phlo_limit,
            required_sigs,
            genesis_params
                .proof_of_stake
                .pos_multi_sig_public_keys
                .clone(),
            genesis_params.proof_of_stake.pos_multi_sig_quorum,
            genesis_params.native_token_name.clone(),
            genesis_params.native_token_symbol.clone(),
            genesis_params.native_token_decimals,
            // Default-no-provisioning posture: matches
            // GenesisBuilder's default genesis params, which build
            // their own genesis block with an empty bundle.
            Vec::new(),
            None,
            genesis_params.version,
        );
        // Scala: val bap = BlockApproverProtocol.of[Task](...)
        let bap = BlockApproverProtocol::new(
            validator_id.clone(),
            genesis_inputs,
            transport_layer.clone(),
            Arc::new(rp_conf.clone()),
        )
        .expect("Failed to create BlockApproverProtocol");

        // Scala: implicit val connectionsCell: ConnectionsCell[Task] = Cell.unsafe[Task, Connections](List(local))
        let connections = Connections::from_vec(vec![local.clone()]);
        let connections_cell = ConnectionsCell {
            peers: Arc::new(Mutex::new(connections)),
        };

        // NOT in Scala Setup - created locally in each test as: implicit val eventBus = EventPublisher.noop[Task]
        // Rust: Create F1r3flyEvents with default capacity (equivalent to noop for tests)
        let event_publisher = F1r3flyEvents::new();

        // TODO NOT in Scala Setup - created locally in each test as: implicit val engineCell = Cell.unsafe[Task, Engine[Task]](Engine.noop)
        // Rust: Create EngineCell with Engine::noop (equivalent to Scala)
        let engine_cell = Arc::new(EngineCell::init());

        // NOTE: Cast Arc<NoOpsCasperEffect> to Arc<dyn MultiParentCasper + Send + Sync>
        let casper_trait_object: Arc<dyn MultiParentCasper + Send + Sync> =
            Arc::new(casper.clone());

        let engine = Running::new(
            ingest.clone(),
            casper_trait_object,
            approved_block,
            Arc::new(|| {
                Box::pin(async { Ok(()) })
                    as Pin<Box<dyn Future<Output = Result<(), CasperError>> + Send>>
            }),
            false,
            transport_layer.clone(),
            rp_conf.clone(),
            None,
        );

        Self {
            transport_layer,
            local,
            network_id,
            casper,
            engine,
            ingest,
            ingest_ports: Arc::new(tokio::sync::Mutex::new(ingest_ports)),
            delivered_to_ingest: Arc::new(Mutex::new(HashSet::new())),
            rspace_state_manager,
            runtime_manager: runtime_manager_shared,
            estimator,
            rspace_store,
            block_store: block_store.clone(),
            last_approved_block,
            casper_shard_conf,
            genesis,
            validator_sk,
            validator_pk,
            approved_block_candidate,
            exporter_params,
            required_sigs,
            validator_id,
            bap,
            rp_conf_ask: rp_conf,
            connections_cell,
            event_publisher,
            engine_cell,
            block_dag_storage: block_dag_storage_unwrapped,
            deploy_storage,
            rejected_deploy_buffer,
        }
    }

    /// Whether the engine has handed a block with this hash to block ingest.
    pub async fn was_delivered_to_ingest(&self, hash: &BlockHash) -> bool {
        let mut ports = self.ingest_ports.lock().await;
        let mut delivered = self
            .delivered_to_ingest
            .lock()
            .expect("the delivery record is never poisoned");
        while let Ok(delivery) = ports.awaited.try_recv() {
            delivered.insert(delivery.block.block().block_hash.clone());
        }
        while let Ok(delivery) = ports.unsolicited.try_recv() {
            delivered.insert(delivery.block.block().block_hash.clone());
        }
        delivered.contains(hash)
    }
}

pub fn to_casper_message(p: Protocol) -> CasperMessage {
    if let Some(models::routing::protocol::Message::Packet(packet_data)) = p.message {
        // This is a simplified stand-in for the full conversion logic,
        // which would involve looking at the typeId of the packet.
        // For these tests, we can make assumptions about the message type.
        if let Ok(bm) = models::casper::BlockMessageProto::decode(packet_data.content.as_ref()) {
            if let Ok(block_message) = BlockMessage::from_proto(bm) {
                return CasperMessage::BlockMessage(block_message);
            }
        }
        if let Ok(ab) = models::casper::ApprovedBlockProto::decode(packet_data.content.as_ref()) {
            if let Ok(approved_block) = ApprovedBlock::from_proto(ab) {
                return CasperMessage::ApprovedBlock(approved_block);
            }
        }
        if let Ok(hb) = models::casper::HasBlockProto::decode(packet_data.content.as_ref()) {
            let has_block = HasBlock::from_proto(hb);
            return CasperMessage::HasBlock(has_block);
        }
    }
    panic!("Could not convert protocol to casper message");
}

/// Exporter parameters for RSpaceExporterItems
#[derive(Clone, Debug)]
pub struct ExporterParams {
    pub skip: i32,
    pub take: i32,
}

fn endpoint(port: u32) -> Endpoint {
    Endpoint {
        host: "host".to_string(),
        tcp_port: port,
        udp_port: port,
    }
}

/// The proof an honest peer serves with `anchor`: `genesis`, its bonds, and
/// a block of each default genesis validator built on the anchor.
pub fn witnessed(
    genesis: &BlockMessage,
    anchor: &BlockMessage,
) -> models::rust::casper::protocol::casper_message::AnchorProof {
    use casper::rust::util::proto_util;
    use models::rust::block_implicits::get_random_block_default;

    let witnesses = crate::util::genesis_builder::DEFAULT_VALIDATOR_KEY_PAIRS
        .iter()
        .map(|(secret, _)| {
            let mut block = get_random_block_default();
            block.header.parents_hash_list = vec![anchor.block_hash.clone()];
            block.header.chain_id = genesis.block_hash.clone();
            block.body.state.block_number = anchor.body.state.block_number + 1;
            vec![proto_util::block_commitment(
                &ValidatorIdentity::new(secret).sign_block(&block),
            )]
        })
        .collect();
    models::rust::casper::protocol::casper_message::AnchorProof {
        genesis: proto_util::block_commitment(genesis),
        genesis_bonds: genesis.body.state.bonds.clone(),
        witnesses,
        unheard: Vec::new(),
        last_record_epoch: 0,
    }
}

pub fn peer_node(name: &str, port: u32) -> PeerNode {
    PeerNode {
        id: NodeIdentifier {
            key: Bytes::from(name.as_bytes().to_vec()),
        },
        endpoint: endpoint(port),
    }
}

pub fn minimal_casper_conf() -> casper::rust::casper_conf::CasperConf {
    use std::time::Duration;

    use casper::rust::casper_conf::{
        CasperConf, GenesisBlockData, GenesisCeremony, HeartbeatConf, RoundRobinDispatcher,
    };

    CasperConf {
        fault_tolerance_threshold: 0.1,
        validator_public_key: None,
        validator_private_key: None,
        validator_private_key_path: None,
        signing_record_path: None,
        shard_name: "root".to_string(),
        genesis_block_hash: None,
        parent_shard_id: "".to_string(),
        casper_loop_interval: Duration::from_secs(30),
        finalization_rate: 1,
        max_number_of_parents: 2147483647,
        max_parent_depth: 100,
        dag_hot_window_depth: 1024,
        deploy_lifespan: 50,
        deploy_admission: Default::default(),
        deploy_play_budget: Duration::ZERO,
        fork_choice_stale_threshold: Duration::from_secs(30 * 60),
        fork_choice_check_if_stale_interval: Duration::from_secs(30),
        synchrony_constraint_threshold: 0.0,
        height_constraint_threshold: i64::MAX,
        round_robin_dispatcher: RoundRobinDispatcher {
            max_peer_queue_size: 500,
            give_up_after_skipped: 10,
            drop_peer_after_retries: 5,
        },
        genesis_block_data: GenesisBlockData {
            genesis_data_dir: "/tmp/genesis".to_string(),
            bonds_file: "bonds.txt".to_string(),
            wallets_file: "wallets.txt".to_string(),
            bond_minimum: 1.into(),
            bond_maximum: (i64::MAX as u64).into(),
            epoch_length: 10000,
            quarantine_length: 50000,
            number_of_active_validators: 100,
            deploy_timestamp: None,
            genesis_block_number: 0,
            pos_multi_sig_public_keys: vec![],
            pos_multi_sig_quorum: 0,
            native_token_name: "F1R3CAP".to_string(),
            native_token_symbol: "F1R3".to_string(),
            native_token_decimals: 8,
            protocol_version: casper::rust::casper_conf::default_protocol_version(),
            allow_pending_protocol: false,
        },
        genesis_ceremony: GenesisCeremony {
            required_signatures: 0,
            approve_interval: Duration::from_secs(5),
            approve_duration: Duration::from_secs(5),
            autogen_shard_size: 5,
            genesis_validator_mode: false,
            ceremony_master_mode: false,
        },
        min_phlo_price: (0).into(),
        max_phlo_limit: 20_000_000,
        heartbeat_conf: HeartbeatConf {
            enabled: false,
            check_interval: Duration::from_secs(60),
            max_lfb_age: Duration::from_secs(300),
            self_propose_cooldown: Duration::from_secs(15),
            ..HeartbeatConf::default()
        },
        enable_mergeable_channel_gc: false,
        mergeable_channels_gc_interval: Duration::from_secs(5 * 60),
        mergeable_channels_gc_depth_buffer: 10,
        enable_block_store_gc: false,
        enable_history_pruning: false,
        enable_cold_gc_sweep: false,
        enable_strict_missing_leaf: false,
        rejection_search_cap_from_height: None,
        rejection_search_group_branch_cap:
            casper::rust::casper_conf::default_rejection_search_group_branch_cap(),
        v6_retained_records: casper::rust::casper_conf::default_v6_retained_records(),
        v6_conservation_audit_interval:
            casper::rust::casper_conf::default_v6_conservation_audit_interval(),
        offer_rejection_log_capacity:
            casper::rust::casper_conf::default_offer_rejection_log_capacity(),
        offer_rejection_reason_bytes:
            casper::rust::casper_conf::default_offer_rejection_reason_bytes(),
        synchrony_recovery_stall_window: Duration::from_secs(60),
        synchrony_recovery_cooldown: Duration::from_secs(20),
        synchrony_recovery_max_bypasses: 2,
        synchrony_finalized_baseline_enabled: true,
        synchrony_finalized_baseline_max_distance: 2048,
        max_user_deploys_per_block: 128,
        finalizer_oracle_cache_justifications:
            casper::rust::casper_conf::default_finalizer_oracle_cache_justifications(),
        finalizer_oracle_cache_self_justifications:
            casper::rust::casper_conf::default_finalizer_oracle_cache_self_justifications(),
        finalizer_oracle_cache_ancestors:
            casper::rust::casper_conf::default_finalizer_oracle_cache_ancestors(),
        finalizer_timeout_reruns: casper::rust::casper_conf::default_finalizer_timeout_reruns(),
        finalizer_derivation_budget: casper::rust::casper_conf::default_finalizer_derivation_budget(
        ),
        finalizer_step_backstop: casper::rust::casper_conf::default_finalizer_step_backstop(),
        finalizer_cursor_max_invalidations:
            casper::rust::casper_conf::default_finalizer_cursor_max_invalidations(),
        deploy_pool_blocks_of_backlog:
            casper::rust::casper_conf::default_deploy_pool_blocks_of_backlog(),
        proposal_pacing_floor_distance:
            casper::rust::casper_conf::default_proposal_pacing_floor_distance(),
        v6_execution_lag_threshold: casper::rust::casper_conf::default_v6_execution_lag_threshold(),
        v6_fallback_distance: casper::rust::casper_conf::default_v6_fallback_distance(),
    }
}

pub fn stored_approved_block(fixture: &TestFixture) {
    fixture
        .block_store
        .put(fixture.genesis.block_hash.clone(), &fixture.genesis)
        .expect("the approved block's body is stored");
    fixture
        .block_store
        .put_approved_block(&ApprovedBlock {
            candidate: fixture.approved_block_candidate.clone(),
            sigs: vec![],
            anchor_proof: None,
        })
        .expect("the approved block is stored");
}

pub fn launcher(
    fixture: &TestFixture,
    rp_conf: RPConf,
    engine_cell: Arc<EngineCell>,
) -> CasperLaunchImpl<TransportLayerStub> {
    launcher_with_heartbeat(
        fixture,
        rp_conf,
        engine_cell,
        new_heartbeat_signal_ref(),
        false,
    )
}

pub fn launcher_with_heartbeat(
    fixture: &TestFixture,
    rp_conf: RPConf,
    engine_cell: Arc<EngineCell>,
    heartbeat_signal: HeartbeatSignalRef,
    deploy_wake: bool,
) -> CasperLaunchImpl<TransportLayerStub> {
    build_launcher(
        fixture,
        rp_conf,
        engine_cell,
        heartbeat_signal,
        deploy_wake,
        minimal_casper_conf(),
    )
}

pub fn launcher_with_conf(
    fixture: &TestFixture,
    rp_conf: RPConf,
    engine_cell: Arc<EngineCell>,
    conf: casper::rust::casper_conf::CasperConf,
) -> CasperLaunchImpl<TransportLayerStub> {
    build_launcher(
        fixture,
        rp_conf,
        engine_cell,
        new_heartbeat_signal_ref(),
        false,
        conf,
    )
}

fn build_launcher(
    fixture: &TestFixture,
    rp_conf: RPConf,
    engine_cell: Arc<EngineCell>,
    heartbeat_signal: HeartbeatSignalRef,
    deploy_wake: bool,
    conf: casper::rust::casper_conf::CasperConf,
) -> CasperLaunchImpl<TransportLayerStub> {
    CasperLaunchImpl::new(
        fixture.transport_layer.clone(),
        rp_conf,
        fixture.connections_cell.clone(),
        fixture.last_approved_block.clone(),
        fixture.event_publisher.clone(),
        engine_cell,
        fixture.block_store.clone(),
        fixture.block_dag_storage.clone(),
        fixture.deploy_storage.clone(),
        fixture.rejected_deploy_buffer.clone(),
        fixture.rspace_state_manager.clone(),
        fixture.runtime_manager.clone(),
        fixture.estimator.clone(),
        fixture.ingest.clone(),
        conf,
        None,
        true,
        true,
        heartbeat_signal,
        false,
        deploy_wake,
        Vec::new(),
        None,
    )
}
