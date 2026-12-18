// See casper/src/test/scala/coop/rchain/casper/helper/NoOpsCasperEffect.scala

use std::collections::HashMap;
use std::sync::atomic::AtomicI64;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use block_storage::rust::dag::block_dag_key_value_storage::{DeployId, KeyValueDagRepresentation};
use block_storage::rust::deploy::key_value_deploy_storage::MempoolEviction;
use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use casper::rust::block_status::{BlockError, InvalidBlock, ValidBlock};
use casper::rust::casper::{
    Casper, CasperShardConf, CasperSnapshot, DeployError, IncomingValidation, MultiParentCasper,
};
use casper::rust::chain_parameters::ChainParameters;
use casper::rust::errors::CasperError;
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use casper::rust::validator_identity::ValidatorIdentity;
use crypto::rust::signatures::signed::Signed;
use models::rust::block_hash::BlockHash;
use models::rust::block_implicits::get_random_block_default;
use models::rust::block_metadata::BlockMetadata;
use models::rust::casper::protocol::casper_message::{BlockMessage, DeployData};
use models::rust::validator::Validator;
use prost::bytes::Bytes;
use rspace_plus_plus::rspace::history::Either;
use rspace_plus_plus::rspace::state::rspace_exporter::RSpaceExporter;

use crate::util::test_mocks::MockKeyValueStore;

pub struct NoOpsCasperEffect {
    estimator_func: Vec<BlockHash>,
    pub runtime_manager: Arc<RuntimeManager>,
    block_store: KeyValueBlockStore,
    // Shared data for block store to ensure clones can access the same blocks
    shared_block_data: Arc<Mutex<HashMap<Vec<u8>, Vec<u8>>>>,
    shared_approved_block_data: Arc<Mutex<HashMap<Vec<u8>, Vec<u8>>>>,
    block_dag_storage: KeyValueDagRepresentation,
    self_created_should_fail: bool,
    pub shard_conf: CasperShardConf,
    pub chain: ChainParameters,
    pub genesis_hash: Option<BlockHash>,
    pub last_finalized_block: Option<BlockMessage>,
    /// Shared handle used by the pruned/unavailable split in
    /// `BlockAPI::get_block` and `BlockAPI::get_blocks_by_heights`.
    /// Tests that exercise retention-horizon behaviour set this to
    /// position hashes above or below the floor.
    anchor_handle: Arc<AtomicI64>,
}

unsafe impl Send for NoOpsCasperEffect {}
unsafe impl Sync for NoOpsCasperEffect {}

// For testing purposes, we'll implement Clone manually by creating stub instances
impl Clone for NoOpsCasperEffect {
    fn clone(&self) -> Self {
        // Create a clone that shares the same underlying storage so that blocks added to one instance
        // are visible to cloned instances (which is necessary for the engine tests to work)

        // Create new KeyValueBlockStore with shared underlying storage
        // Note: We need to share the underlying data between clones for tests to work
        let cloned_block_store = KeyValueBlockStore::new(
            Arc::new(MockKeyValueStore::with_shared_data(
                self.shared_block_data.clone(),
            )),
            Arc::new(MockKeyValueStore::with_shared_data(
                self.shared_approved_block_data.clone(),
            )),
        );

        Self {
            estimator_func: self.estimator_func.clone(),
            runtime_manager: self.runtime_manager.clone(), // Arc clone is cheap
            block_store: cloned_block_store,
            shared_block_data: self.shared_block_data.clone(),
            shared_approved_block_data: self.shared_approved_block_data.clone(),
            block_dag_storage: self.block_dag_storage.clone(),
            self_created_should_fail: self.self_created_should_fail,
            shard_conf: self.shard_conf.clone(),
            chain: self.chain.clone(),
            genesis_hash: self.genesis_hash.clone(),
            last_finalized_block: self.last_finalized_block.clone(),
            anchor_handle: self.anchor_handle.clone(),
        }
    }
}

// Using shared MockKeyValueStore from test_mocks module

impl NoOpsCasperEffect {
    pub fn new(
        _blocks: Option<HashMap<BlockHash, BlockMessage>>, // No longer used - blocks stored in actual KeyValueBlockStore
        estimator_func: Option<Vec<BlockHash>>,
        runtime_manager: Arc<RuntimeManager>,
        _block_store: KeyValueBlockStore, // We'll ignore this and create our own with shared data
        block_dag_storage: KeyValueDagRepresentation,
    ) -> Self {
        // Create shared storage that will be used by all clones
        let shared_block_data = Arc::new(Mutex::new(HashMap::new()));
        let shared_approved_block_data = Arc::new(Mutex::new(HashMap::new()));

        // Create block store with shared underlying storage
        let block_store = KeyValueBlockStore::new(
            Arc::new(MockKeyValueStore::with_shared_data(
                shared_block_data.clone(),
            )),
            Arc::new(MockKeyValueStore::with_shared_data(
                shared_approved_block_data.clone(),
            )),
        );

        Self {
            estimator_func: estimator_func.unwrap_or_default(),
            runtime_manager,
            block_store,
            shared_block_data,
            shared_approved_block_data,
            block_dag_storage,
            self_created_should_fail: false,
            shard_conf: CasperShardConf::new(),
            chain: ChainParameters::unset(),
            genesis_hash: None,
            last_finalized_block: None,
            anchor_handle: Arc::new(AtomicI64::new(0)),
        }
    }

    /// Create NoOpsCasperEffect with externally provided shared kvm data
    /// This ensures all storages use the SAME kvm (like Scala's InMemoryStoreManager)
    pub fn new_with_shared_kvm(
        estimator_func: Option<Vec<BlockHash>>,
        runtime_manager: Arc<RuntimeManager>,
        _block_store: KeyValueBlockStore, // We'll ignore this and create our own with shared data
        block_dag_storage: KeyValueDagRepresentation,
        shared_kvm_data: Arc<Mutex<HashMap<Vec<u8>, Vec<u8>>>>,
    ) -> Self {
        // Use the provided shared kvm data for BOTH block store and approved block store
        // This matches Scala's behavior where all storages share one kvm
        let block_store = KeyValueBlockStore::new(
            Arc::new(MockKeyValueStore::with_shared_data(shared_kvm_data.clone())),
            Arc::new(MockKeyValueStore::with_shared_data(shared_kvm_data.clone())),
        );

        Self {
            estimator_func: estimator_func.unwrap_or_default(),
            runtime_manager,
            block_store,
            shared_block_data: shared_kvm_data.clone(),
            shared_approved_block_data: shared_kvm_data.clone(),
            block_dag_storage,
            self_created_should_fail: false,
            shard_conf: CasperShardConf::new(),
            chain: ChainParameters::unset(),
            genesis_hash: None,
            last_finalized_block: None,
            anchor_handle: Arc::new(AtomicI64::new(0)),
        }
    }

    /// Shared handle exposed so a test can set the retention-sweep
    /// floor used by the pruned/unavailable split (#1087). The handle
    /// clone travels with [`Clone`] so any subsequent lookup sees the
    /// override.
    pub fn anchor_handle(&self) -> Arc<AtomicI64> { self.anchor_handle.clone() }

    pub fn new_with_self_created_validation_failure(
        _blocks: Option<HashMap<BlockHash, BlockMessage>>,
        estimator_func: Option<Vec<BlockHash>>,
        runtime_manager: Arc<RuntimeManager>,
        _block_store: KeyValueBlockStore,
        block_dag_storage: KeyValueDagRepresentation,
    ) -> Self {
        let mut effect = Self::new(
            None,
            estimator_func,
            runtime_manager,
            _block_store,
            block_dag_storage,
        );
        effect.self_created_should_fail = true;
        effect
    }
}

#[async_trait]
impl MultiParentCasper for NoOpsCasperEffect {
    fn recovery_intent(
        &self,
    ) -> Result<Option<models::rust::casper::protocol::casper_message::RecoveryIntent>, CasperError>
    {
        Ok(None)
    }

    fn note_recovery_intent(
        &self,
        _: models::rust::casper::protocol::casper_message::RecoveryIntent,
    ) -> Result<bool, CasperError> {
        Ok(false)
    }

    async fn recovery_progress(
        &self,
    ) -> Result<
        Option<(
            models::rust::casper::protocol::casper_message::RecoveryState,
            casper::rust::recovery::RecoveryProgress,
        )>,
        CasperError,
    > {
        Ok(None)
    }

    fn normalized_initial_fault(
        &self,
        _weights: HashMap<Validator, num_bigint::BigInt>,
    ) -> Result<f32, CasperError> {
        Ok(0.0)
    }

    async fn last_finalized_block(&self) -> Result<BlockMessage, CasperError> {
        Ok(self
            .last_finalized_block
            .clone()
            .unwrap_or_else(get_random_block_default))
    }

    async fn block_dag(&self) -> Result<KeyValueDagRepresentation, CasperError> {
        Ok(self.block_dag_storage.clone())
    }

    fn block_store(&self) -> &KeyValueBlockStore { &self.block_store }

    fn genesis_block_hash(&self) -> Result<Option<BlockHash>, CasperError> {
        Ok(self.genesis_hash.clone())
    }

    fn casper_shard_conf(&self) -> &CasperShardConf { &self.shard_conf }

    fn chain_parameters(&self) -> &ChainParameters { &self.chain }

    fn get_validator(&self) -> Option<ValidatorIdentity> { None }

    fn is_local_validator_bonded(&self) -> bool { false }

    async fn get_history_exporter(&self) -> Arc<dyn RSpaceExporter> {
        self.runtime_manager.get_history_repo().exporter()
    }

    fn runtime_manager(&self) -> Arc<RuntimeManager> { self.runtime_manager.clone() }

    async fn has_pending_deploys_in_storage(&self) -> Result<bool, CasperError> { Ok(false) }

    fn evict_pending_deploy(
        &self,
        _sig: &[u8],
        _owner: Option<[u8; 32]>,
    ) -> Result<MempoolEviction, CasperError> {
        Ok(MempoolEviction::NotFound)
    }
}

#[async_trait]
impl Casper for NoOpsCasperEffect {
    fn effective_anchor_handle(&self) -> Arc<AtomicI64> { self.anchor_handle.clone() }

    fn effective_anchor_number(&self) -> i64 {
        self.anchor_handle
            .load(std::sync::atomic::Ordering::Acquire)
    }

    async fn get_snapshot(&self) -> Result<CasperSnapshot, CasperError> {
        Err(CasperError::RuntimeError(
            "get_snapshot not implemented for NoOpsCasperEffect - use TestCasperWithSnapshot for heartbeat tests".to_string(),
        ))
    }

    fn bucket_view(&self) -> Arc<casper::rust::economics::bucket_view::BucketView> {
        Arc::new(casper::rust::economics::bucket_view::BucketView::new(
            self.chain.leaky_bucket,
        ))
    }

    fn dag_contains(&self, _hash: &BlockHash) -> Result<bool, CasperError> { Ok(false) }

    fn state_root_recorded(
        &self,
        _root: &rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash,
    ) -> Result<bool, CasperError> {
        Ok(false)
    }

    fn signed_heights(&self) -> Vec<(models::rust::validator::Validator, i64)> { Vec::new() }

    fn deploy(
        &self,
        _deploy: Signed<DeployData>,
        _owner: Option<[u8; 32]>,
    ) -> Result<Either<DeployError, DeployId>, CasperError> {
        Ok(Either::Right(DeployId::default()))
    }

    async fn estimator(
        &self,
        _dag: &mut KeyValueDagRepresentation,
    ) -> Result<Vec<BlockHash>, CasperError> {
        Ok(self.estimator_func.clone())
    }

    fn get_version(&self) -> i64 { 1 }

    async fn validate(&self, _block: &BlockMessage) -> Result<IncomingValidation, CasperError> {
        Ok(IncomingValidation {
            dag: self.block_dag_storage.clone(),
            verdict: Ok(Either::Right(ValidBlock::Valid)),
        })
    }

    async fn validate_self_created(
        &self,
        _block: &BlockMessage,
        _snapshot: &mut CasperSnapshot,
        _pre_state_hash: Bytes,
        _post_state_hash: Bytes,
    ) -> Result<Either<BlockError, ValidBlock>, CasperError> {
        if self.self_created_should_fail {
            Ok(Either::Left(BlockError::Invalid(
                InvalidBlock::InvalidFormat,
            )))
        } else {
            Ok(Either::Right(ValidBlock::Valid))
        }
    }

    async fn handle_valid_block(
        &self,
        _block: &BlockMessage,
    ) -> Result<KeyValueDagRepresentation, CasperError> {
        Ok(self.block_dag_storage.clone())
    }

    fn handle_invalid_block(
        &self,
        _block: &BlockMessage,
        _status: &InvalidBlock,
        _dag: &KeyValueDagRepresentation,
    ) -> Result<KeyValueDagRepresentation, CasperError> {
        Ok(self.block_dag_storage.clone())
    }

    fn get_approved_block(&self) -> Result<&BlockMessage, CasperError> {
        // For test purposes, this is not used by our tests but we need to implement it
        // In a real implementation, this would return the actual approved block from storage
        Err(CasperError::RuntimeError(
            "get_approved_block not implemented for NoOpsCasperEffect test helper".to_string(),
        ))
    }
}

// Additional test-friendly methods for compatibility with the old MockCasper API
impl NoOpsCasperEffect {
    /// Add a block to the actual KeyValueBlockStore (preserving Scala test logic)
    pub fn add_block_to_store(&mut self, block: BlockMessage) {
        // Store in the KeyValueBlockStore (the actual block storage) - no HashMap fallback
        match self.block_store.put_block_message(&block) {
            Ok(_) => {
                tracing::debug!(
                    "Successfully stored block {} in KeyValueBlockStore",
                    hex::encode(&block.block_hash)
                );
            }
            Err(e) => tracing::error!("Failed to store block in KeyValueBlockStore: {:?}", e),
        }
    }

    /// Add block to DAG storage and update latest messages (like Scala blockDagStorage.insert)
    pub fn add_to_dag(&mut self, block_hash: BlockHash) {
        // Get the block from actual KeyValueBlockStore to add to DAG (preserving Scala test logic)
        if let Ok(Some(block)) = self.block_store.get(&block_hash) {
            // Add to DAG set
            self.block_dag_storage
                .fixture_mut()
                .dag_set
                .insert(block_hash.clone());

            // Add block metadata to the metadata store
            let block_metadata = BlockMetadata::from_block(&block, None, None, None);
            let mut metadata_guard = self.block_dag_storage.block_metadata_index.write();
            match metadata_guard.add(block_metadata) {
                Ok(_) => {
                    tracing::debug!(
                        "Successfully added block {} to DAG storage",
                        hex::encode(&block_hash)
                    );
                }
                Err(e) => tracing::error!("Failed to add block metadata to DAG storage: {:?}", e),
            }
            drop(metadata_guard);

            // Update latest messages following BlockDagKeyValueStorage.insert logic

            // 1. Update latest message for block sender (if not empty)
            if !block.sender.is_empty() {
                self.block_dag_storage
                    .fixture_mut()
                    .latest_messages_map
                    .insert(block.sender.clone(), block.block_hash.clone());
            }

            // 2. Handle newly bonded validators (matching Scala newLatestMessages logic)
            let bonded_validators: std::collections::HashSet<Validator> = block
                .body
                .state
                .bonds
                .iter()
                .map(|bond| bond.validator.clone())
                .collect();

            let justified_validators: std::collections::HashSet<Validator> = block
                .justifications
                .iter()
                .map(|justification| justification.validator.clone())
                .collect();

            let newly_bonded: std::collections::HashSet<_> = bonded_validators
                .difference(&justified_validators)
                .collect();

            // For newly bonded validators not already in latest messages, add current block
            for validator in newly_bonded {
                if !self
                    .block_dag_storage
                    .fixture_mut()
                    .latest_messages_map
                    .contains_key(validator)
                {
                    self.block_dag_storage
                        .fixture_mut()
                        .latest_messages_map
                        .insert(validator.clone(), block.block_hash.clone());
                }
            }
        } else {
            tracing::error!(
                "Cannot add block {} to DAG - block not found in store",
                hex::encode(&block_hash)
            );
        }
    }

    /// Insert block to both block store and DAG (matches Scala blockDagStorage.insert pattern)
    ///
    /// This method provides a more Scala-like API that combines storage and DAG operations
    /// matching the pattern: blockDagStorage.insert(block, approved)
    pub fn insert_block(&mut self, block: BlockMessage, approved: bool) {
        // First add to block store
        self.add_block_to_store(block.clone());

        // Then add to DAG
        self.add_to_dag(block.block_hash.clone());

        // If approved, also add to finalized blocks set
        if approved {
            self.block_dag_storage
                .fixture_mut()
                .finalized_blocks_set
                .insert(block.block_hash);
        }
    }
}
