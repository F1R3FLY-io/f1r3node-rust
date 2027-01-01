// See casper/src/main/scala/coop/rchain/casper/Casper.scala

use std::collections::{HashMap, HashSet};
use std::fmt::{self, Display};
use std::sync::atomic::AtomicI64;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use block_storage::rust::dag::block_dag_key_value_storage::{
    BlockDagKeyValueStorage, DeployId, KeyValueDagRepresentation,
};
use block_storage::rust::deploy::key_value_deploy_storage::{
    DeployPoolLimits, KeyValueDeployStorage, KeyValueRejectedDeployBuffer, MempoolEviction,
};
use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use crypto::rust::signatures::signed::Signed;
use dashmap::{DashMap, DashSet};
use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::{BlockMessage, DeployData, Justification};
use models::rust::validator::Validator;
use num_bigint::BigInt;
use prost::bytes::Bytes;
use rspace_plus_plus::rspace::history::Either;
use rspace_plus_plus::rspace::state::rspace_exporter::RSpaceExporter;
use shared::rust::shared::f1r3fly_events::F1r3flyEvents;
use shared::rust::token_amount::TokenAmount;

use crate::rust::block_status::{BlockError, InvalidBlock, ValidBlock};
use crate::rust::blocks::ingest::block_ingest::IngestHandle;
use crate::rust::engine::multi_parent_casper::{FinalizedBondCache, MultiParentCasperImpl};
use crate::rust::errors::CasperError;
use crate::rust::estimator::Estimator;
use crate::rust::safety::clique_oracle::OracleCacheBounds;
use crate::rust::util::rholang::runtime_manager::RuntimeManager;
use crate::rust::validator_identity::ValidatorIdentity;

/// Default for `CasperShardConf::active_validators_cache_max_entries`.
/// See the commit centralizing Phase 13 hardcoded defaults.
pub const ACTIVE_VALIDATORS_CACHE_MAX_ENTRIES_DEFAULT: usize = 4096;

pub const FINALIZER_ORACLE_CACHE_BOUNDS_DEFAULT: OracleCacheBounds = OracleCacheBounds {
    latest_justifications: 8192,
    self_justification: 131_072,
    ancestor: 131_072,
};

pub const FINALIZER_TIMEOUT_RERUNS_DEFAULT: u32 = 3;

pub const FINALIZER_DERIVATION_BUDGET_DEFAULT: Duration = Duration::from_secs(15);

pub const FINALIZER_STEP_BACKSTOP_DEFAULT: Duration = Duration::from_secs(60);

pub const DEPLOY_POOL_BLOCKS_OF_BACKLOG_DEFAULT: usize = 64;

pub const PROPOSAL_PACING_FLOOR_DISTANCE_DEFAULT: i64 = 128;

pub const REJECTION_SEARCH_GROUP_BRANCH_CAP_DEFAULT: usize = 16;

pub const V6_RETAINED_RECORDS_DEFAULT: usize = 1024;

pub const DEPLOY_LIFESPAN_DEFAULT: i64 = 50;

pub const FINALIZER_CURSOR_MAX_INVALIDATIONS_DEFAULT: u32 =
    crate::rust::finality::floor_runner::MAX_CONSECUTIVE_INVALIDATIONS;

/// Wire convention for `CasperShardConf::max_number_of_parents`: `-1`
/// disables the parent-count cap. C15 / Smell-3: hoisted from two
/// duplicate `const UNLIMITED_PARENTS: i32 = -1;` definitions (one in
/// `validate.rs` and one in `engine/multi_parent_casper/snapshot.rs`) so the wire
/// convention has a single source of truth. NOTE: this is the
/// config-parsing convention; the `Estimator::UNLIMITED_PARENTS`
/// (`i32::MAX`) sentinel used internally by the GHOST estimator is
/// a separate concern.
pub const UNLIMITED_PARENTS: i32 = -1;

/// `Display` is implemented by hand below, so variants intentionally omit `#[error(...)]`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DeployError {
    ParsingError(String),
    MissingUser,
    UnknownSignatureAlgorithm(String),
    SignatureVerificationFailed,
    DuplicateDeploy(DeployId),
    Evicted,
    /// Another deploy, named by its sig, already has this deploy's name seed.
    SeedReuse(DeployId),
    InvalidFreshness,
    PhloLimitAboveCap {
        phlo_limit: i64,
        max_phlo_limit: i64,
    },
    RecordTooLarge {
        record_bytes: u64,
        limit: u64,
    },
    PoolBusy {
        resource: &'static str,
        required: u64,
        limit: u64,
    },
    /// The deploy LMDB environment is at its configured map size and cannot
    /// accept more writes. Returned when admission had headroom in the
    /// configured pool limits but the underlying store already reached its
    /// map ceiling (see issue #1256). Treated as a retryable 503 by the API.
    PoolStorageFull,
    AdmissionBusy,
    PoolFull {
        pending: usize,
        cap: usize,
    },
}

impl DeployError {
    pub fn parsing_error(details: String) -> Self { DeployError::ParsingError(details) }

    pub fn missing_user() -> Self { DeployError::MissingUser }

    pub fn unknown_signature_algorithm(alg: String) -> Self {
        DeployError::UnknownSignatureAlgorithm(alg)
    }

    pub fn signature_verification_failed() -> Self { DeployError::SignatureVerificationFailed }
    pub fn duplicate_deploy(deploy_id: DeployId) -> Self { DeployError::DuplicateDeploy(deploy_id) }
    pub fn seed_reuse(holder: DeployId) -> Self { DeployError::SeedReuse(holder) }

    pub fn pool_full(pending: usize, cap: usize) -> Self { DeployError::PoolFull { pending, cap } }
}

impl Display for DeployError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DeployError::ParsingError(details) => write!(f, "Parsing error: {}", details),
            DeployError::MissingUser => write!(f, "Missing user"),
            DeployError::InvalidFreshness => write!(f, "invalid_deploy_window: deploy validity height is beyond the admission horizon. Retry the same deploy after the chain advances."),
            DeployError::PhloLimitAboveCap { phlo_limit, max_phlo_limit } => write!(
                f,
                "Phlo limit {} is greater than maximum limit {}.",
                phlo_limit, max_phlo_limit
            ),
            DeployError::RecordTooLarge { record_bytes, limit } => write!(
                f,
                "deploy_too_large: deploy record size {} exceeds the configured pool byte limit {}",
                record_bytes, limit
            ),
            DeployError::UnknownSignatureAlgorithm(alg) => {
                write!(f, "Unknown signature algorithm '{}'", alg)
            }
            DeployError::SignatureVerificationFailed => write!(f, "Signature verification failed"),
            DeployError::DuplicateDeploy(deploy_id) => {
                write!(f, "Deploy already known: {}", hex::encode(deploy_id))
            }
            DeployError::Evicted => write!(f, "deploy_evicted: an operator removed this signed deploy from the local mempool"),
            DeployError::SeedReuse(holder) => write!(
                f,
                "seed_reuse: deploy {} has the same deployer, timestamp and valid-after block, \
                 so it would create the same names. Sign this deploy with a different timestamp.",
                hex::encode(holder)
            ),
            DeployError::PoolBusy { resource, required, limit } => write!(
                f,
                "deploy_pool_busy: {} would require {}, above the configured limit {}. Retry later or submit to another validator.",
                resource, required, limit
            ),
            DeployError::PoolStorageFull => write!(
                f,
                "deploy_pool_busy: deploy storage reached its LMDB map size (MDB_MAP_FULL). Retry later or submit to another validator."
            ),
            DeployError::AdmissionBusy => write!(
                f,
                "deploy_admission_busy: admission state changed during retries. Deploy was not accepted. Retry later."
            ),
            DeployError::PoolFull { pending, cap } => write!(
                f,
                "Deploy pool is full ({} pending, cap {}); retry later",
                pending, cap
            ),
        }
    }
}

pub struct IncomingValidation {
    pub dag: KeyValueDagRepresentation,
    pub verdict: Result<crate::rust::ValidBlockProcessing, CasperError>,
}

#[async_trait]
pub trait Casper {
    async fn get_snapshot(&self) -> Result<CasperSnapshot, CasperError>;

    /// Ask peers for one named block, honoring `BlockNotHeld`'s contract
    /// ("naming the missing block lets the caller fetch it and retry").
    /// Defaulted to a no-op so effect mocks need no block ingest.
    async fn request_block_from_peers(&self, _hash: BlockHash) -> Result<(), CasperError> { Ok(()) }

    /// Whether this node's validator must not sign from `snapshot` yet,
    /// because its peers may hold later blocks of its than it knows of.
    /// Defaulted to no, as on a node that asked its peers nothing.
    async fn awaits_start_check(&self, _snapshot: &CasperSnapshot) -> Result<bool, CasperError> {
        Ok(false)
    }

    fn v6_engine(&self) -> Option<Arc<crate::rust::v6::V6Engine>> { None }

    fn offered_pool_status(
        &self,
        _deploy_id: &[u8],
    ) -> Result<crate::rust::v6::receipt::PoolStatus, CasperError> {
        Ok(crate::rust::v6::receipt::PoolStatus::Absent)
    }

    fn dag_contains(&self, hash: &BlockHash) -> Result<bool, CasperError>;

    /// Whether this node once recorded the state at `root`, held or since
    /// pruned.
    fn state_root_recorded(
        &self,
        root: &rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash,
    ) -> Result<bool, CasperError>;

    /// The highest height each validator has signed on a block this node
    /// received, whether or not the node has processed it.
    fn signed_heights(&self) -> Vec<(Validator, i64)>;

    fn get_approved_block(&self) -> Result<&BlockMessage, CasperError>;

    /// Current effective anchor height: blocks at or below this height are
    /// treated as settled history, so walks are not expected to reach them
    /// and `BlockNotHeld` below the anchor defers rather than judging. On
    /// a sync-rooted node this is the restore anchor; on a genesis-rooted
    /// node it starts at zero and advances as block-store GC prunes past
    /// the citation horizon. Default reads the approved block's height so
    /// effect mocks inherit "genesis-rooted at approved-block height".
    fn effective_anchor_number(&self) -> i64 {
        self.get_approved_block()
            .ok()
            .map(crate::rust::util::proto_util::block_number)
            .unwrap_or(0)
    }

    /// Shared handle on the effective-anchor height. Used by block ingest
    /// to admit below-anchor settled history live and by GC to advance the
    /// anchor after a successful prune. Defaulted to a fresh atomic seeded
    /// with the current anchor so effect mocks need no shared state.
    fn effective_anchor_handle(&self) -> Arc<AtomicI64> {
        Arc::new(AtomicI64::new(self.effective_anchor_number()))
    }

    fn deploy(
        &self,
        deploy: Signed<DeployData>,
        owner: Option<[u8; 32]>,
    ) -> Result<Either<DeployError, DeployId>, CasperError>;

    async fn estimator(
        &self,
        dag: &mut KeyValueDagRepresentation,
    ) -> Result<Vec<BlockHash>, CasperError>;

    fn get_version(&self) -> i64;

    async fn validate(&self, block: &BlockMessage) -> Result<IncomingValidation, CasperError>;

    /// Validate a self-created block, skipping the expensive checkpoint replay and bonds_cache
    /// steps since both were already computed during `block_creator::create`.
    /// All other validation steps (shard and chain identity, equivocation, block_summary,
    /// neglect, phlo_price, block-index computation) still run.
    async fn validate_self_created(
        &self,
        block: &BlockMessage,
        snapshot: &mut CasperSnapshot,
        pre_state_hash: Bytes,
        post_state_hash: Bytes,
    ) -> Result<Either<BlockError, ValidBlock>, CasperError>;

    async fn handle_valid_block(
        &self,
        block: &BlockMessage,
    ) -> Result<KeyValueDagRepresentation, CasperError>;

    fn handle_invalid_block(
        &self,
        block: &BlockMessage,
        status: &InvalidBlock,
        dag: &KeyValueDagRepresentation,
    ) -> Result<KeyValueDagRepresentation, CasperError>;
}

#[async_trait]
pub trait MultiParentCasper: Casper + Send + Sync {
    fn attach_observer(
        &self,
        _binding: crate::rust::soak_observer::ObserverBinding,
    ) -> Result<
        crate::rust::soak_observer::CaptureEndpoint,
        crate::rust::soak_observer::AttachmentError,
    > {
        Err(crate::rust::soak_observer::AttachmentError::Unsupported)
    }

    // This is the weight of faults that have been accumulated so far.
    // We want the clique oracle to give us a fault tolerance that is greater than
    // this initial fault weight combined with our fault tolerance threshold t.
    fn normalized_initial_fault(
        &self,
        weights: HashMap<Validator, BigInt>,
    ) -> Result<f32, CasperError>;

    /// The persisted LFB. Reading it never advances finality.
    async fn last_finalized_block(&self) -> Result<BlockMessage, CasperError>;

    // Equivalent to Scala's blockDag: F[BlockDagRepresentation[F]]
    async fn block_dag(&self) -> Result<KeyValueDagRepresentation, CasperError>;

    /// Whether this node's validator is bonded at the persisted LFB.
    fn is_local_validator_bonded(&self) -> bool;

    fn block_store(&self) -> &KeyValueBlockStore;

    /// This node's validator's signed request about its last block peers
    /// hold: that they answer with it, until the start check is done, or that
    /// they commit to it, while it recovers.
    fn recovery_intent(
        &self,
    ) -> Result<Option<models::rust::casper::protocol::casper_message::RecoveryIntent>, CasperError>;

    /// Keeps a peer's recovery intent when it is signed, for this chain, by a
    /// validator bonded at this node's last finalized block or in the latest
    /// block of some validator. Returns whether it was kept.
    fn note_recovery_intent(
        &self,
        intent: models::rust::casper::protocol::casper_message::RecoveryIntent,
    ) -> Result<bool, CasperError>;

    /// This node's validator's answer to a start check signed for this chain,
    /// by a validator bonded or not; `None` without a validator.
    fn answer_start_check(
        &self,
        _intent: &models::rust::casper::protocol::casper_message::RecoveryIntent,
    ) -> Result<Option<models::rust::casper::protocol::casper_message::RecoveryAnswer>, CasperError>
    {
        Ok(None)
    }

    /// Keeps a bonded peer's answer to this node's start check.
    fn note_start_answer(
        &self,
        _answer: models::rust::casper::protocol::casper_message::RecoveryAnswer,
    ) -> Result<(), CasperError> {
        Ok(())
    }

    /// This node's validator's pending recovery and how far it has come;
    /// `None` while it does not recover.
    async fn recovery_progress(
        &self,
    ) -> Result<
        Option<(
            models::rust::casper::protocol::casper_message::RecoveryState,
            crate::rust::recovery::RecoveryProgress,
        )>,
        CasperError,
    >;

    /// The shard's genesis block hash when this node holds or has learned it.
    fn genesis_block_hash(&self) -> Result<Option<BlockHash>, CasperError>;

    /// Read-only access to the shard configuration. Used by APIs that need
    /// shard-scoped parameters such as `deploy_lifespan` to compute deploy
    /// finalization status.
    fn casper_shard_conf(&self) -> &CasperShardConf;

    fn rejected_deploy_buffer_contains_sig(&self, _sig: &[u8]) -> Result<bool, CasperError> {
        Ok(false)
    }

    fn evict_pending_deploy(
        &self,
        sig: &[u8],
        owner: Option<[u8; 32]>,
    ) -> Result<MempoolEviction, CasperError>;

    fn runtime_manager(&self) -> Arc<RuntimeManager>;

    fn get_validator(&self) -> Option<ValidatorIdentity>;

    async fn get_history_exporter(&self) -> Arc<dyn RSpaceExporter>;

    /// Check if pending deploys exist in storage (not yet included in blocks).
    async fn has_pending_deploys_in_storage(&self) -> Result<bool, CasperError>;

    /// Check if pending deploys exist in storage using an already computed snapshot.
    /// Default fallback uses the legacy method and may compute a fresh snapshot.
    async fn has_pending_deploys_in_storage_for_snapshot(
        &self,
        _snapshot: &CasperSnapshot,
    ) -> Result<bool, CasperError> {
        self.has_pending_deploys_in_storage().await
    }

    /// Bulk snapshot of pending deploys from both `deploy_storage` (fresh,
    /// not yet proposed) and `rejected_deploy_buffer` (recovering after a
    /// merge conflict). Each entry is paired with an `is_rejected` flag
    /// (`true` = recovery backlog, `false` = fresh).
    ///
    /// The queue is **node-local**: deploys never gossip, so an observer
    /// node always answers empty (it rejects `doDeploy`). For cross-node
    /// deploy status, use `deployFinalizationStatus` — it is DAG-derived
    /// and consistent across nodes. This API is for validator-side
    /// introspection of the local proposer pool.
    ///
    /// Default returns an empty Vec — used by `NoopEngine` and other
    /// engine states where `with_casper()` returns `None`.
    async fn list_pending_deploys(&self) -> Result<Vec<(Signed<DeployData>, bool)>, CasperError> {
        Ok(Vec::new())
    }
}

/// The post-state a starting node reads its on-chain configuration from: its
/// last finalized block's. History pruning always retains that state, while
/// the stored approved block's state may already be swept.
pub(crate) fn consensus_state_hash(
    block_dag_storage: &BlockDagKeyValueStorage,
    block_store: &KeyValueBlockStore,
) -> Result<models::rust::block::state_hash::StateHash, CasperError> {
    let lfb_hash = block_dag_storage
        .last_finalized_block()
        .filter(|hash| !hash.is_empty())
        .ok_or_else(|| {
            CasperError::RuntimeError(
                "the DAG records no last finalized block to read on-chain configuration from"
                    .to_string(),
            )
        })?;
    let lfb = block_store.get(&lfb_hash)?.ok_or_else(|| {
        CasperError::RuntimeError(format!(
            "last finalized block {} is absent from the block store",
            hex::encode(&lfb_hash)
        ))
    })?;
    Ok(lfb.body.state.post_state_hash)
}

/// Replace the consensus parameters in `casper_shard_conf` with the ones the
/// PoS contract holds in `consensus_state`.
pub(crate) async fn adopt_on_chain_consensus_parameters(
    runtime_manager: &RuntimeManager,
    consensus_state: &models::rust::block::state_hash::StateHash,
    casper_shard_conf: &mut CasperShardConf,
) -> Result<(), CasperError> {
    let onchain = crate::rust::util::token_metadata_check::read_on_chain_consensus_parameters(
        runtime_manager,
        consensus_state,
    )
    .await?;
    let local = crate::rust::rholang::runtime::ConsensusParameters {
        max_parent_depth: casper_shard_conf.max_parent_depth,
        deploy_lifespan: casper_shard_conf.deploy_lifespan,
        min_phlo_price: casper_shard_conf.min_phlo_price.clone(),
        epoch_length: casper_shard_conf.epoch_length,
        quarantine_length: casper_shard_conf.quarantine_length,
        max_phlo_limit: casper_shard_conf.max_phlo_limit,
    };
    if onchain != local {
        tracing::info!(
            ?onchain,
            ?local,
            "Adopting on-chain consensus parameters over local configuration"
        );
    }
    casper_shard_conf.max_parent_depth = onchain.max_parent_depth;
    casper_shard_conf.deploy_lifespan = onchain.deploy_lifespan;
    casper_shard_conf.min_phlo_price = onchain.min_phlo_price;
    casper_shard_conf.epoch_length = onchain.epoch_length;
    casper_shard_conf.quarantine_length = onchain.quarantine_length;
    casper_shard_conf.max_phlo_limit = onchain.max_phlo_limit;
    Ok(())
}

pub async fn hash_set_casper(
    ingest: IngestHandle,
    event_publisher: F1r3flyEvents,
    runtime_manager: Arc<RuntimeManager>,
    estimator: Estimator,
    block_store: KeyValueBlockStore,
    block_dag_storage: BlockDagKeyValueStorage,
    deploy_storage: KeyValueDeployStorage,
    rejected_deploy_buffer: Arc<Mutex<KeyValueRejectedDeployBuffer>>,
    validator_id: Option<ValidatorIdentity>,
    signing_record: Option<Arc<crate::rust::signing_record::SigningRecord>>,
    mut casper_shard_conf: CasperShardConf,
    approved_block: BlockMessage,
    heartbeat_signal_ref: crate::rust::heartbeat_signal::HeartbeatSignalRef,
) -> Result<MultiParentCasperImpl, CasperError> {
    // SINGLE ADOPTION POINT for the protocol fault-tolerance threshold.
    //
    // θ is a CONSENSUS value: the finalized-floor oracle runs on it, and the
    // floor decides the multi-parent merge base — a validated, node-identical
    // quantity. Every node (validator or observer) must therefore run the ppm
    // baked into the PoS contract at genesis, regardless of local config.
    //
    // All three constructors of a running casper (`initializing`,
    // `casper_launch`, `genesis_ceremony_master`) funnel through here, so this
    // is the only place the adoption can be guaranteed for every path.
    //
    // The assignment is UNCONDITIONAL — the `if` gates only the log line. That
    // is precisely Rocq `FtProvenance.reconcile_agrees_on_onchain`:
    // `reconcile(local, onchain) = onchain`, so two nodes with ANY two local
    // configs derive the same floor. Absent/out-of-range now FAILS the node
    // (see `read_on_chain_fault_tolerance_threshold_ppm`) rather than silently
    // reopening node-local floor divergence.
    let consensus_state = consensus_state_hash(&block_dag_storage, &block_store)?;
    let onchain_ppm =
        crate::rust::util::token_metadata_check::read_on_chain_fault_tolerance_threshold_ppm(
            &runtime_manager,
            &consensus_state,
        )
        .await?;
    if onchain_ppm != casper_shard_conf.fault_tolerance_threshold_ppm {
        tracing::info!(
            onchain_ppm,
            local_ppm = casper_shard_conf.fault_tolerance_threshold_ppm,
            "Adopting on-chain protocol fault-tolerance threshold over local configuration"
        );
    }
    casper_shard_conf.fault_tolerance_threshold_ppm = onchain_ppm;
    // Keep the display f32 in lock-step with the exact ppm that decides
    // finalization, so the API can never report a threshold the oracle is not
    // using. The ppm remains the sole DECISION input; this f32 is display-only.
    casper_shard_conf.fault_tolerance_threshold = (onchain_ppm as f64 / 1_000_000.0) as f32;

    crate::rust::v6::resource_policy::check_protocol_version(approved_block.header.version)
        .map_err(|e| CasperError::RuntimeError(format!("the approved block: {e}")))?;
    casper_shard_conf.casper_version = approved_block.header.version;
    if approved_block.header.version == crate::rust::v6::resource_policy::PROTOCOL_V7 {
        tracing::info!(
            target: "f1r3fly.v6",
            "the approved block is protocol 7: this node runs the v6 executor"
        );
        casper_shard_conf.v6_order_then_execute = true;
    }

    // Same adoption, same reasoning, for the parameters the VALIDITY rules
    // fork on: parent spread (max-parent-depth), expiry and repeat-deploy
    // windows (deploy-lifespan), the phlo floor (min-phlo-price), the epoch
    // slash authorization and neglect are judged in (epoch-length), and the
    // per-deploy phlo cap (max-phlo-limit). The
    // assignment is unconditional — `reconcile(local, onchain) = onchain` —
    // and absent/out-of-range fails the node (see
    // `read_on_chain_consensus_parameters`).
    adopt_on_chain_consensus_parameters(&runtime_manager, &consensus_state, &mut casper_shard_conf)
        .await?;

    crate::rust::util::token_metadata_check::verify_token_metadata_matches_config(
        &runtime_manager,
        &consensus_state,
        &casper_shard_conf.native_token_name,
        &casper_shard_conf.native_token_symbol,
        casper_shard_conf.native_token_decimals,
    )
    .await?;

    // Startup validation ran on the LOCAL values; everything derived from or
    // judged against max-parent-depth is finished HERE, on the adopted one.
    if casper_shard_conf.deploy_play_budget_is_derived
        && !casper_shard_conf.heartbeat_check_interval.is_zero()
    {
        casper_shard_conf.deploy_play_budget = Some(std::time::Duration::from_millis(
            ((casper_shard_conf.max_parent_depth as i64).max(1)
                * (casper_shard_conf.heartbeat_check_interval.as_millis() as i64)
                / 5) as u64,
        ));
    }
    if casper_shard_conf.max_parent_depth != i32::MAX
        && casper_shard_conf.deploy_lifespan <= casper_shard_conf.max_parent_depth as i64
    {
        tracing::warn!(
            deploy_lifespan = casper_shard_conf.deploy_lifespan,
            max_parent_depth = casper_shard_conf.max_parent_depth,
            "adopted deploy-lifespan is at or below the adopted max-parent-depth: \
             deploys can expire inside the citability window"
        );
    }
    if casper_shard_conf.max_parent_depth != i32::MAX
        && !casper_shard_conf.heartbeat_check_interval.is_zero()
    {
        let citability_window = casper_shard_conf
            .heartbeat_check_interval
            .saturating_mul(casper_shard_conf.max_parent_depth as u32);
        if let Some(budget) = casper_shard_conf.deploy_play_budget {
            if budget > citability_window / 3 {
                tracing::warn!(
                    ?budget,
                    ?citability_window,
                    "deploy-play-budget exceeds a third of the ADOPTED citability \
                     window: a carrier built for that long risks being born below \
                     the parent-depth horizon"
                );
            }
        }
        let recovery_span = std::time::Duration::from_millis(
            crate::rust::blocks::ingest::fetch_scheduler::total_unresolved_rerequest_span_ms(),
        );
        if citability_window < recovery_span {
            tracing::warn!(
                ?citability_window,
                ?recovery_span,
                "the ADOPTED citability window is smaller than the full \
                 dependency-recovery re-request span: a lost delivery cannot \
                 finish recovering before its blocks fall below the horizon"
            );
        }
    }

    let finalized_bond_cache =
        FinalizedBondCache::from_storage(&block_dag_storage, validator_id.as_ref())?;
    // Effective anchor: whichever is higher — the approved block's height
    // (startup baseline) or the persisted GC pruning cutoff (survives
    // restart). Block-store GC only advances this, so the max is monotone.
    // Test fixtures build the storage without persistence; skip the
    // persisted read there — GC is unreachable on such storages anyway.
    let anchor_from_approved = crate::rust::util::proto_util::block_number(&approved_block);
    let anchor_persisted = match block_dag_storage.try_gc_store() {
        Some(gc) => gc.effective_anchor()?.unwrap_or(anchor_from_approved),
        None => anchor_from_approved,
    };
    let effective_anchor = Arc::new(std::sync::atomic::AtomicI64::new(
        anchor_from_approved.max(anchor_persisted),
    ));
    let deploy_storage = Arc::new(deploy_storage);
    let v6 = if casper_shard_conf.v6_order_then_execute {
        let policy = match crate::rust::v6::genesis_policy::read_genesis_policy(
            &runtime_manager,
            &consensus_state,
        )
        .await?
        {
            Some(policy) => policy,
            None => {
                tracing::warn!(
                    target: "f1r3fly.v6",
                    "the last finalized state holds no shard resource policy; using the defaults"
                );
                crate::rust::v6::resource_policy::ShardResourcePolicy::default()
            }
        };
        let max_phlo_limit = policy.effective_max_phlo_limit(casper_shard_conf.max_phlo_limit);
        if max_phlo_limit != casper_shard_conf.max_phlo_limit {
            tracing::info!(
                target: "f1r3fly.v6",
                max_phlo_limit = casper_shard_conf.max_phlo_limit,
                demand_cap = policy.demand_cap,
                "a deploy cannot declare more phlo than the block demand cap: the shard's phlo cap is the demand cap"
            );
            casper_shard_conf.max_phlo_limit = max_phlo_limit;
        }
        let max_envelopes = u32::try_from(policy.max_envelopes).unwrap_or(u32::MAX);
        if max_envelopes != casper_shard_conf.max_user_deploys_per_block {
            tracing::info!(
                target: "f1r3fly.v6",
                max_user_deploys_per_block = casper_shard_conf.max_user_deploys_per_block,
                max_envelopes,
                "the proposer selects up to the shard's envelope limit: the per-block deploy limit is that limit"
            );
            casper_shard_conf.max_user_deploys_per_block = max_envelopes;
        }
        let engine = crate::rust::v6::V6Engine::new(
            &approved_block,
            runtime_manager.clone(),
            block_store.clone(),
            block_dag_storage.clone(),
            deploy_storage.clone(),
            casper_shard_conf.v6_execution_lag_threshold,
            casper_shard_conf.v6_fallback_distance,
            policy,
            casper_shard_conf.v6_retained_records,
            casper_shard_conf.v6_conservation_audit_interval,
            casper_shard_conf.deploy_lifespan,
        )?;
        engine.start();
        Some(engine)
    } else {
        None
    };
    let finalization = crate::rust::engine::multi_parent_casper::FinalizationContext {
        observer: Arc::new(std::sync::OnceLock::new()),
        finalized_bond_cache: finalized_bond_cache.clone(),
        block_dag_storage,
        block_store,
        runtime_manager,
        event_publisher,
        divergence_monitor: Arc::new(
            crate::rust::engine::multi_parent_casper::DivergenceMonitor::default(),
        ),
        deploy_storage,
        shard_conf: casper_shard_conf,
        effective_anchor: effective_anchor.clone(),
        v6: v6.clone(),
    };
    let casper = MultiParentCasperImpl {
        observer: finalization.observer.clone(),
        divergence_monitor: finalization.divergence_monitor.clone(),
        ingest,
        event_publisher: finalization.event_publisher.clone(),
        runtime_manager: finalization.runtime_manager.clone(),
        estimator,
        main_chain_tips: Default::default(),
        block_store: finalization.block_store.clone(),
        block_dag_storage: finalization.block_dag_storage.clone(),
        deploy_storage: finalization.deploy_storage.clone(),
        rejected_deploy_buffer,
        validator_id,
        signing_record,
        start_check: parking_lot::Mutex::new(None),
        finalized_bond_cache,
        casper_shard_conf: finalization.shard_conf.clone(),
        approved_block,
        effective_anchor,
        finalizer: crate::rust::engine::multi_parent_casper::Finalizer::start(finalization),
        heartbeat_signal_ref,
        deploys_in_scope_cache: Arc::new(parking_lot::Mutex::new(None)),
        active_validators_cache: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
        v6,
        judged_twins: Arc::new(crate::rust::util::bounded_cache::BoundedCache::new(
            MultiParentCasperImpl::MAX_JUDGED_TWINS,
        )),
        committee_exit_proofs: Arc::new(dashmap::DashMap::new()),
        pending_deploys_view: Arc::new(parking_lot::Mutex::new(None)),
        pending_deploys_refresh: Arc::new(tokio::sync::Mutex::new(())),
    };
    casper.begin_start_check()?;
    Ok(casper)
}

/**
 * Casper snapshot is a state that is changing in discrete manner with each new block added.
 * It captures the state used to create a local block.
 */
#[derive(Clone)]
pub struct CasperSnapshot {
    pub dag: KeyValueDagRepresentation,
    pub last_finalized_block: BlockHash,
    pub parents: Vec<BlockMessage>,
    // C13 / Perf-4: `justifications` and `max_seq_nums` are
    // constructed once per snapshot in `compute_snapshot` and
    // observed read-only by all downstream consumers (no
    // production caller mutates either after CasperSnapshot
    // assembly). DashSet/DashMap's stripe-locking overhead is
    // pure cost for a zero-contention workload — plain
    // HashSet/HashMap are strictly cheaper and have the same
    // iteration/lookup API consumers already use.
    pub justifications: HashSet<Justification>,
    pub invalid_blocks: HashMap<BlockHash, Validator>,
    /// Signatures of deploys seen in ancestry window.
    /// Keeping signatures avoids retaining full deploy payloads in long-lived snapshots.
    pub deploys_in_scope: Arc<DashSet<Bytes>>,
    /// Signatures of deploys that appeared in a merge block's rejected_deploys list
    /// within the ancestry window. Intersects with `deploys_in_scope` when a deploy
    /// was executed in one block and rejected during a descendant merge; the block
    /// creator uses this set to know which in-scope deploys are eligible for re-inclusion.
    pub rejected_in_scope: Arc<DashSet<Bytes>>,
    /// Unforgeable-name seed of each deploy in the ancestry window, mapped to
    /// the signatures of the deploys carrying it. A deploy whose seed maps to
    /// another signature would create that deploy's names.
    pub seeds_in_scope: Arc<DashMap<Vec<u8>, Vec<Bytes>>>,
    pub max_block_num: i64,
    pub max_seq_nums: HashMap<Validator, u64>,
    pub on_chain_state: OnChainCasperState,
    /// The genesis block hash: the chain every block of this node's shard
    /// names in its header.
    pub chain_id: BlockHash,
}

pub trait BlockValidationContext: Send + Sync {
    fn dag(&self) -> &KeyValueDagRepresentation;
    fn chain_id(&self) -> &BlockHash;
    fn last_finalized_block(&self) -> &BlockHash;
    fn shard_conf(&self) -> &CasperShardConf;
}

impl BlockValidationContext for CasperSnapshot {
    fn dag(&self) -> &KeyValueDagRepresentation { &self.dag }

    fn chain_id(&self) -> &BlockHash { &self.chain_id }

    fn last_finalized_block(&self) -> &BlockHash { &self.last_finalized_block }

    fn shard_conf(&self) -> &CasperShardConf { &self.on_chain_state.shard_conf }
}

impl CasperSnapshot {
    pub fn is_validator_bonded(&self, validator: &[u8]) -> Result<bool, CasperError> {
        let Some(parent) = self.parents.first() else {
            return Ok(false);
        };
        let metadata = self.dag.lookup_unsafe(&parent.block_hash)?;
        Ok(metadata
            .weight_map
            .get(validator)
            .is_some_and(|stake| !stake.is_zero()))
    }

    pub fn new(dag: KeyValueDagRepresentation, chain_id: BlockHash) -> Self {
        Self {
            chain_id,
            dag,
            last_finalized_block: BlockHash::default(),
            parents: vec![],
            justifications: HashSet::new(),
            invalid_blocks: HashMap::new(),
            deploys_in_scope: Arc::new(DashSet::new()),
            rejected_in_scope: Arc::new(DashSet::new()),
            seeds_in_scope: Arc::new(DashMap::new()),
            max_block_num: 0,
            max_seq_nums: HashMap::new(),
            on_chain_state: OnChainCasperState::new(CasperShardConf::new()),
        }
    }
}

#[derive(Clone)]
pub struct OnChainCasperState {
    pub shard_conf: CasperShardConf,
    pub bonds_map: HashMap<Validator, BigInt>,
    pub active_validators: Vec<Validator>,
}

impl OnChainCasperState {
    pub fn new(shard_conf: CasperShardConf) -> Self {
        Self {
            shard_conf,
            bonds_map: HashMap::new(),
            active_validators: vec![],
        }
    }
}

/// Protocol version of a new genesis. A running node stamps and judges
/// blocks with the version of its approved block. Protocol 7 becomes the
/// default when its activation row records the FIP approval.
pub const CASPER_PROTOCOL_VERSION: i64 =
    crate::rust::v6::resource_policy::default_genesis_protocol();

#[derive(Debug, Clone)]
pub struct CasperShardConf {
    /// Display/back-compat `f32` view of the fault-tolerance threshold θ. The
    /// finalization DECISION is derived from the exact
    /// [`fault_tolerance_threshold_ppm`](Self::fault_tolerance_threshold_ppm),
    /// never from this lossy value.
    pub fault_tolerance_threshold: f32,
    /// Exact fault-tolerance threshold θ as an on-chain ppm numerator
    /// (θ = ppm / 1_000_000). Source of truth for the integer-exact finalization
    /// DECISION (`CliqueOracle::ft_decides_exact`).
    pub fault_tolerance_threshold_ppm: i64,
    pub shard_name: String,
    pub parent_shard_id: String,
    pub finalization_rate: i32,
    pub max_number_of_parents: i32,
    pub max_parent_depth: i32,
    pub synchrony_constraint_threshold: f32,
    pub height_constraint_threshold: i64,
    // Validators will try to put deploy in a block only for next `deploy_lifespan` blocks.
    // Required to enable protection from re-submitting duplicate deploys
    pub deploy_lifespan: i64,
    /// Wall-clock ceiling on user-deploy execution per proposed block
    /// (`None` = unbounded). Packaging policy, not a validity rule: the
    /// block carries exactly the deploys that executed in budget. The
    /// operator conf's zero-means-derive sentinel is resolved at launch
    /// (`casper_launch`), so a construction that bypasses launch is
    /// explicitly unbounded, never a misread sentinel.
    pub deploy_play_budget: Option<std::time::Duration>,
    /// Whether `deploy_play_budget` came from the operator conf's derive
    /// sentinel. A derived budget is recomputed from the ADOPTED
    /// max-parent-depth at the adoption point; an explicit budget is kept.
    pub deploy_play_budget_is_derived: bool,
    /// The heartbeat cadence the citability window is a multiple of.
    /// `ZERO` (test constructions) skips the adoption-point geometry
    /// re-judgements.
    pub heartbeat_check_interval: std::time::Duration,
    pub casper_version: i64,
    pub bond_minimum: TokenAmount,
    pub bond_maximum: TokenAmount,
    pub epoch_length: i32,
    pub quarantine_length: i32,
    pub min_phlo_price: TokenAmount,
    pub max_phlo_limit: i64,
    /// When `true`, `add_deploy` triggers an immediate heartbeat-signal
    /// wake so the heartbeat task picks up the new deploy on the next
    /// tick rather than waiting up to `check_interval` seconds. Defaults
    /// to `false`; Phase 8 (C-4) lifted this from a hardcoded predicate
    /// to a configuration knob so operators can opt in.
    pub deploy_heartbeat_wake_enabled: bool,
    /// Disable validator progress check (for standalone mode)
    pub disable_validator_progress_check: bool,
    /// Enable background garbage collection for mergeable channels.
    /// When enabled, uses safe reachability-based GC (required for multi-parent mode).
    /// When disabled (default), mergeable data is retained.
    pub enable_mergeable_channel_gc: bool,
    pub rejection_search_cap_from_height: Option<i64>,
    pub rejection_search_group_branch_cap: usize,
    pub v6_order_then_execute: bool,
    pub v6_retained_records: usize,
    pub v6_conservation_audit_interval: u64,
    /// Depth buffer for mergeable channels garbage collection.
    /// Additional safety margin beyond max-parent-depth before deleting data.
    pub mergeable_channels_gc_depth_buffer: i32,
    /// Delete finalized block bodies from the block store once no honest
    /// validator can still cite them. Shares the mergeable-channel GC
    /// horizon and predicate; requires `enable_mergeable_channel_gc = true`.
    pub enable_block_store_gc: bool,
    /// Mark-and-sweep the `rspace/history` radix-trie LMDB env, deleting
    /// nodes no retained state root can reach. Issue #923, Option D; #1061
    /// fixed the LFB-bound walk and the writer-vs-sweep race. Default off:
    /// enabling mutates the trie-node store, and the sweep's correctness
    /// envelope assumes a stable `compute_gc_retention_roots` enumeration
    /// combined with the rspace `PruneGuard`'s pinned-roots LRU — a soak
    /// run should confirm no `MissingNode` regressions before flipping on
    /// by default. File does not shrink after sweeping (LMDB holds freed
    /// pages for reuse).
    pub enable_history_pruning: bool,
    /// Delete the cold-store entries each history-pruning pass finds
    /// unreferenced; when off the pass only counts them. Default off;
    /// see `CasperConf::enable_cold_gc_sweep`.
    pub enable_cold_gc_sweep: bool,
    pub synchrony_recovery_stall_window: Duration,
    pub synchrony_recovery_cooldown: Duration,
    pub synchrony_recovery_max_bypasses: u32,
    pub synchrony_finalized_baseline_enabled: bool,
    pub synchrony_finalized_baseline_max_distance: u64,
    pub max_user_deploys_per_block: u32,
    pub deploy_admission: DeployPoolLimits,
    pub v6_execution_lag_threshold: u64,
    pub v6_fallback_distance: usize,
    /// Native token metadata baked into the TokenMetadata contract at genesis.
    /// Present on every node (joiner, validator, ceremony master, observer, standalone)
    /// so each path can log the effective values at startup.
    pub native_token_name: String,
    pub native_token_symbol: String,
    pub native_token_decimals: u32,
    /// Maximum entries in `compute_snapshot`'s `active_validators_cache`.
    /// Always `ACTIVE_VALIDATORS_CACHE_MAX_ENTRIES_DEFAULT` in production —
    /// no conf key feeds it. Distinct from the `runtime_manager`'s own
    /// 256-entry validator-key cache.
    pub active_validators_cache_max_entries: usize,
    pub finalizer_oracle_cache_bounds: OracleCacheBounds,
    pub finalizer_timeout_reruns: u32,
    pub finalizer_derivation_budget: Duration,
    pub finalizer_step_backstop: Duration,
    pub finalizer_cursor_max_invalidations: u32,
    pub deploy_pool_blocks_of_backlog: usize,
    pub proposal_pacing_floor_distance: i64,
}

impl CasperShardConf {
    pub fn new() -> Self {
        Self {
            fault_tolerance_threshold: 0.0,
            fault_tolerance_threshold_ppm: 0,
            shard_name: "".to_string(),
            parent_shard_id: "".to_string(),
            finalization_rate: 0,
            max_number_of_parents: 0,
            max_parent_depth: 0,
            synchrony_constraint_threshold: 0.0,
            height_constraint_threshold: 0,
            deploy_lifespan: 0,
            deploy_play_budget: None,
            deploy_play_budget_is_derived: false,
            heartbeat_check_interval: Duration::ZERO,
            casper_version: 0,
            bond_minimum: 0.into(),
            bond_maximum: 0.into(),
            epoch_length: 0,
            quarantine_length: 0,
            min_phlo_price: (0).into(),
            max_phlo_limit: i64::MAX,
            deploy_heartbeat_wake_enabled: false,
            disable_validator_progress_check: false,
            enable_mergeable_channel_gc: false,
            rejection_search_cap_from_height: None,
            rejection_search_group_branch_cap: REJECTION_SEARCH_GROUP_BRANCH_CAP_DEFAULT,
            v6_order_then_execute: false,
            v6_retained_records: V6_RETAINED_RECORDS_DEFAULT,
            v6_conservation_audit_interval:
                crate::rust::v6::conservation::CONSERVATION_AUDIT_INTERVAL_DEFAULT,
            mergeable_channels_gc_depth_buffer: 10,
            enable_block_store_gc: false,
            enable_history_pruning: false,
            enable_cold_gc_sweep: false,
            synchrony_recovery_stall_window: Duration::from_secs(60),
            synchrony_recovery_cooldown: Duration::from_secs(20),
            synchrony_recovery_max_bypasses: 2,
            synchrony_finalized_baseline_enabled: true,
            synchrony_finalized_baseline_max_distance: 2048,
            max_user_deploys_per_block: 128,
            deploy_admission: DeployPoolLimits::default(),
            v6_execution_lag_threshold: crate::rust::v6::lag::DEFAULT_LAG_THRESHOLD,
            v6_fallback_distance: crate::rust::v6::core::DEFAULT_FALLBACK_DISTANCE,
            native_token_name: "F1R3CAP".to_string(),
            native_token_symbol: "F1R3".to_string(),
            native_token_decimals: 8,
            active_validators_cache_max_entries: ACTIVE_VALIDATORS_CACHE_MAX_ENTRIES_DEFAULT,
            finalizer_oracle_cache_bounds: FINALIZER_ORACLE_CACHE_BOUNDS_DEFAULT,
            finalizer_timeout_reruns: FINALIZER_TIMEOUT_RERUNS_DEFAULT,
            finalizer_derivation_budget: FINALIZER_DERIVATION_BUDGET_DEFAULT,
            finalizer_step_backstop: FINALIZER_STEP_BACKSTOP_DEFAULT,
            finalizer_cursor_max_invalidations: FINALIZER_CURSOR_MAX_INVALIDATIONS_DEFAULT,
            deploy_pool_blocks_of_backlog: DEPLOY_POOL_BLOCKS_OF_BACKLOG_DEFAULT,
            proposal_pacing_floor_distance: PROPOSAL_PACING_FLOOR_DISTANCE_DEFAULT,
        }
    }

    /// Rspace-history retention floor for an anchor at `anchor_block_number`.
    ///
    /// When history pruning is enabled, GC retains the floor height and
    /// newer blocks. Older states can be swept. Archive readers do not
    /// apply this calculated floor. See
    /// [`crate::rust::util::rspace_history_horizon::state_retention_floor`].
    pub fn state_retention_floor(&self, anchor_block_number: i64) -> i64 {
        crate::rust::util::rspace_history_horizon::state_retention_floor(
            anchor_block_number,
            self.max_parent_depth,
            self.mergeable_channels_gc_depth_buffer,
        )
    }
}

#[cfg(test)]
mod retention_floor_tests {
    use super::*;

    /// Issue #1157: the floor a reader checks must come from the shard-governed
    /// parameters, not a per-node heuristic. Two configs differing only in
    /// `max_parent_depth` must give different floors at the same anchor.
    #[test]
    fn state_retention_floor_tracks_conf_fields() {
        let mut conf = CasperShardConf::new();
        conf.max_parent_depth = 100;
        conf.mergeable_channels_gc_depth_buffer = 10;
        assert_eq!(conf.state_retention_floor(200), 90);

        conf.max_parent_depth = 50;
        assert_eq!(conf.state_retention_floor(200), 140);

        // Below genesis clamps to zero.
        conf.max_parent_depth = 300;
        assert_eq!(conf.state_retention_floor(100), 0);

        // Sentinel disables the window — floor at genesis.
        conf.max_parent_depth = i32::MAX;
        assert_eq!(conf.state_retention_floor(1_000_000), 0);
    }
}

/// Test helpers for creating mock Casper implementations.
#[cfg(any(test, feature = "test-utils"))]
pub mod test_helpers {
    use async_trait::async_trait;
    use rspace_plus_plus::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore;

    use super::*;

    /// A test implementation of MultiParentCasper that returns a configurable snapshot and LFB.
    pub struct TestCasperWithSnapshot {
        snapshot: CasperSnapshot,
        lfb: BlockMessage,
        pending_deploy_count: usize,
        block_store: KeyValueBlockStore,
    }

    impl TestCasperWithSnapshot {
        fn create_test_block_store() -> KeyValueBlockStore {
            KeyValueBlockStore::new(
                Arc::new(InMemoryKeyValueStore::new()),
                Arc::new(InMemoryKeyValueStore::new()),
            )
        }

        pub fn new(snapshot: CasperSnapshot, lfb: BlockMessage) -> Self {
            let block_store = Self::create_test_block_store();
            block_store
                .put(snapshot.last_finalized_block.clone(), &lfb)
                .expect("store test LFB");
            Self {
                snapshot,
                lfb,
                pending_deploy_count: 0,
                block_store,
            }
        }

        pub fn new_with_pending_deploys(
            snapshot: CasperSnapshot,
            lfb: BlockMessage,
            pending_deploy_count: usize,
        ) -> Self {
            let block_store = Self::create_test_block_store();
            block_store
                .put(snapshot.last_finalized_block.clone(), &lfb)
                .expect("store test LFB");
            Self {
                snapshot,
                lfb,
                pending_deploy_count,
                block_store,
            }
        }

        /// Stage a block in the test block store (e.g. the validator's own
        /// latest message, so timestamp-based pacing reads a real header).
        pub fn insert_block(&self, block: &BlockMessage) {
            self.block_store
                .put_block_message(block)
                .expect("insert test block");
        }

        /// Create an empty CasperSnapshot for testing.
        pub fn create_empty_snapshot() -> CasperSnapshot {
            use std::sync::Arc;

            use block_storage::rust::dag::block_metadata_store::BlockMetadataStore;
            use parking_lot::RwLock;
            use rspace_plus_plus::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore;
            use shared::rust::store::key_value_typed_store_impl::KeyValueTypedStoreImpl;

            let block_metadata_store =
                KeyValueTypedStoreImpl::new(Arc::new(InMemoryKeyValueStore::new()));
            let dag = block_storage::rust::dag::block_dag_key_value_storage::DagFixture {
                history: None,
                view_sequence: u64::MAX,
            pruning_cutoff: 0,
                view_max_height: None,
                dag_set: imbl::HashSet::new(),
                latest_messages_map: imbl::HashMap::new(),
                child_map: imbl::HashMap::new(),
                height_map: imbl::OrdMap::new(),
                block_number_map: imbl::HashMap::new(),
                main_parent_map: imbl::HashMap::new(),
                self_justification_map: imbl::HashMap::new(),
                last_finalized_block_hash: BlockHash::new(),
                finalized_blocks_set: imbl::HashSet::new(),
                block_metadata_index: Arc::new(RwLock::new(BlockMetadataStore::new(
                    block_metadata_store,
                ))),
                floor_index: KeyValueTypedStoreImpl::new(Arc::new(InMemoryKeyValueStore::new())),
                frontier_index: KeyValueTypedStoreImpl::new(Arc::new(InMemoryKeyValueStore::new())),
                lifecycle: Arc::new(RwLock::new(
                    block_storage::rust::dag::deploy_lifecycle_types::DeployLifecycleTables::in_memory(),
                )),
                carrier_index: Arc::new(RwLock::new(
                    block_storage::rust::dag::carrier_index::CarrierIndex::in_memory(),
                )),
                committee_handoffs: block_storage::rust::dag::committee_handoff_index::CommitteeHandoffIndex::in_memory(),
            }.build();

            CasperSnapshot::new(dag, BlockHash::from(vec![0xC1; 32]))
        }

        pub fn bond_validator_in_snapshot(
            snapshot: &mut CasperSnapshot,
            validator: models::rust::validator::Validator,
        ) {
            use models::rust::casper::protocol::casper_message::Bond;

            if snapshot.parents.is_empty() {
                snapshot
                    .parents
                    .push(models::rust::block_implicits::get_random_block_default());
            }
            let parent = &mut snapshot.parents[0];
            if !parent
                .body
                .state
                .bonds
                .iter()
                .any(|bond| bond.validator == validator)
            {
                parent.body.state.bonds.push(Bond {
                    validator,
                    stake: 100.into(),
                });
            }
        }
    }

    #[async_trait]
    impl Casper for TestCasperWithSnapshot {
        async fn get_snapshot(&self) -> Result<CasperSnapshot, CasperError> {
            Ok(self.snapshot.clone())
        }

        fn dag_contains(&self, _hash: &BlockHash) -> Result<bool, CasperError> { Ok(false) }

        fn state_root_recorded(
            &self,
            _root: &rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash,
        ) -> Result<bool, CasperError> {
            Ok(false)
        }

        fn signed_heights(&self) -> Vec<(Validator, i64)> { Vec::new() }

        fn get_approved_block(&self) -> Result<&BlockMessage, CasperError> {
            Err(CasperError::RuntimeError(
                "get_approved_block not implemented for TestCasperWithSnapshot".to_string(),
            ))
        }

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
            Ok(Vec::new())
        }

        fn get_version(&self) -> i64 { 1 }

        async fn validate(&self, _block: &BlockMessage) -> Result<IncomingValidation, CasperError> {
            Ok(IncomingValidation {
                dag: self.snapshot.dag.clone(),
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
            Ok(Either::Right(ValidBlock::Valid))
        }

        async fn handle_valid_block(
            &self,
            _block: &BlockMessage,
        ) -> Result<KeyValueDagRepresentation, CasperError> {
            Ok(self.snapshot.dag.clone())
        }

        fn handle_invalid_block(
            &self,
            _block: &BlockMessage,
            _status: &InvalidBlock,
            dag: &KeyValueDagRepresentation,
        ) -> Result<KeyValueDagRepresentation, CasperError> {
            Ok(dag.clone())
        }
    }

    #[async_trait]
    impl MultiParentCasper for TestCasperWithSnapshot {
        fn recovery_intent(
            &self,
        ) -> Result<
            Option<models::rust::casper::protocol::casper_message::RecoveryIntent>,
            CasperError,
        > {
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
                crate::rust::recovery::RecoveryProgress,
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
            Ok(self.lfb.clone())
        }

        async fn block_dag(&self) -> Result<KeyValueDagRepresentation, CasperError> {
            Ok(self.snapshot.dag.clone())
        }

        fn block_store(&self) -> &KeyValueBlockStore { &self.block_store }

        fn genesis_block_hash(&self) -> Result<Option<BlockHash>, CasperError> { Ok(None) }

        fn casper_shard_conf(&self) -> &CasperShardConf { &self.snapshot.on_chain_state.shard_conf }

        fn runtime_manager(&self) -> Arc<RuntimeManager> {
            unimplemented!("runtime_manager not needed for heartbeat tests")
        }

        fn get_validator(&self) -> Option<ValidatorIdentity> { None }

        fn is_local_validator_bonded(&self) -> bool { false }

        async fn get_history_exporter(&self) -> Arc<dyn RSpaceExporter> {
            unimplemented!("get_history_exporter not needed for heartbeat tests")
        }

        async fn has_pending_deploys_in_storage(&self) -> Result<bool, CasperError> {
            Ok(self.pending_deploy_count > 0)
        }

        fn evict_pending_deploy(
            &self,
            _sig: &[u8],
            _owner: Option<[u8; 32]>,
        ) -> Result<MempoolEviction, CasperError> {
            Ok(MempoolEviction::NotFound)
        }
    }
}
