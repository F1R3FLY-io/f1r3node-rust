//! Data shape — `MultiParentCasperImpl` struct + module-level constants.
//!
//! Phase 3 Step 2 — extracted from `engine::multi_parent_casper`. The struct
//! fields stay `pub` because cross-crate test fixtures (test_node, api
//! tests) build the struct via field-init expressions. See the parent
//! plan's "Layout C" entry for the wider context.

use std::collections::HashMap;
use std::sync::atomic::AtomicI64;
use std::sync::{Arc, Mutex};

use block_storage::rust::dag::block_dag_key_value_storage::BlockDagKeyValueStorage;
use block_storage::rust::deploy::key_value_deploy_storage::{
    KeyValueDeployStorage, KeyValueRejectedDeployBuffer,
};
use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::BlockMessage;
use models::rust::validator::Validator;
// Merge of dev (EPOCH-004) into feature/slashing: the rspace++
// concurrency rewrite made `RuntimeManager` interior-mutable (every
// method on `&self`), so the historical justification for wrapping
// the manager in `Arc<tokio::sync::Mutex<RuntimeManager>>` is no
// longer load-bearing — the field is now `Arc<RuntimeManager>` and
// callers hand it out without `.lock().await`. The
// `rejected_deploy_buffer` field comes in from dev and uses
// `std::sync::Mutex` (held purely synchronously inside the
// proposer / validator flows, never across `.await`).
use parking_lot::Mutex as PlMutex;
use prost::bytes::Bytes;
use shared::rust::shared::f1r3fly_events::F1r3flyEvents;

use crate::rust::block_status::InvalidBlock;
use crate::rust::blocks::ingest::block_ingest::IngestHandle;
use crate::rust::casper::CasperShardConf;
use crate::rust::engine::multi_parent_casper::bond_cache::FinalizedBondCache;
use crate::rust::estimator::Estimator;
use crate::rust::util::bounded_cache::BoundedCache;
use crate::rust::util::rholang::runtime_manager::RuntimeManager;
use crate::rust::validator_identity::ValidatorIdentity;

// Phase 13 (TC-2): the previous `MAX_ACTIVE_VALIDATORS_CACHE_ENTRIES`
// constant is now `CasperShardConf::active_validators_cache_max_entries`;
// `snapshot::compute_snapshot` reads it from
// `this.casper_shard_conf.active_validators_cache_max_entries`.
//
// Phase 8 (C-4): `deploy_heartbeat_wake_enabled` is now a
// `CasperShardConf::deploy_heartbeat_wake_enabled` field rather than a
// hardcoded predicate. The caller in `block_admission::add_deploy`
// reads `this.casper_shard_conf.deploy_heartbeat_wake_enabled`.

/// Proof that a validator left the committee after signing an unchanged
/// latest message and later returned. Reused across snapshots until the
/// validator publishes a new block or the cached floor is no longer finalized.
#[derive(Clone, Debug)]
pub struct CommitteeExitProof {
    pub latest_hash: BlockHash,
    pub floor_hash: BlockHash,
    pub floor_number: i64,
}

pub struct PendingDeploysView {
    pub last_finalized_block: BlockHash,
    pub latest_messages: imbl::HashMap<Validator, BlockHash>,
    pub latest_block_number: i64,
    pub deploy_lifespan: i64,
    pub deploys_in_scope: Arc<dashmap::DashSet<Bytes>>,
    pub rejected_in_scope: Arc<dashmap::DashSet<Bytes>>,
}

pub struct MainChainTips {
    pub(super) sequence: u64,
    pub(super) floor: BlockHash,
    pub(super) latest: HashMap<Validator, BlockHash>,
    pub(super) tips: Vec<BlockHash>,
}

pub struct MultiParentCasperImpl {
    pub observer: Arc<std::sync::OnceLock<crate::rust::soak_observer::ObserverBinding>>,
    pub ingest: IngestHandle,
    pub event_publisher: F1r3flyEvents,
    /// P4-4 (slashing audit) originally required
    /// `Arc<tokio::sync::Mutex<RuntimeManager>>` because `RuntimeManager`
    /// exposed `&mut self` methods (`compute_state`, `compute_state_with_bonds`,
    /// `compute_genesis`, `replay_compute_state`) that needed serialized
    /// exclusive access to the underlying RSpace.
    ///
    /// The dev (EPOCH-004) rspace++ concurrency rewrite performed exactly the
    /// interior-mutability refactor that P4-4 deferred: every method on
    /// `RuntimeManager` now takes `&self`, with per-channel locks inside
    /// `RSpace` / `ReplayRSpace` handling the serialization. So the outer
    /// `tokio::sync::Mutex` is no longer load-bearing and was dropped at
    /// merge time. Callers reach the manager by cloning the `Arc` directly.
    pub runtime_manager: Arc<RuntimeManager>,
    pub estimator: Estimator,
    pub main_chain_tips: tokio::sync::Mutex<Option<MainChainTips>>,
    pub block_store: KeyValueBlockStore,
    pub block_dag_storage: BlockDagKeyValueStorage,
    pub deploy_storage: Arc<KeyValueDeployStorage>,
    /// Persistence buffer for in-scope-but-rejected deploys, surfaced from
    /// dev (EPOCH-004). Held under `std::sync::Mutex` because all accesses
    /// happen synchronously inside the proposer (block_creator) and
    /// validator (validate.rs::repeat_deploy) — never across `.await`.
    pub rejected_deploy_buffer: Arc<Mutex<KeyValueRejectedDeployBuffer>>,
    /// This node's leaky-bucket view of every committee member's earning
    /// capacity: fed by block admission, reconciled at each adopted floor.
    pub bucket_view: Arc<crate::rust::economics::bucket_view::BucketView>,
    pub ejection_requests: Arc<PlMutex<super::ejection_requests::EjectionRequests>>,
    pub validator_id: Option<ValidatorIdentity>,
    /// The last block the validator key signed on each chain, kept off the
    /// data directory; `None` on a node without a validator key.
    pub signing_record: Option<Arc<crate::rust::signing_record::SigningRecord>>,
    /// What peers have answered since this node started; `None` once this
    /// node's validator may sign, and on a node without one.
    pub start_check: PlMutex<Option<crate::rust::recovery::StartCheck>>,
    pub finalized_bond_cache: FinalizedBondCache,
    pub casper_shard_conf: CasperShardConf,
    pub chain_parameters: crate::rust::chain_parameters::ChainParameters,
    pub approved_block: BlockMessage,
    /// Live effective-anchor height. Initialized to the approved block's
    /// height and advanced by block-store GC past the citation horizon.
    /// Shared with block ingest (gates settled-history admission) and
    /// validation (gates deferral vs. invalid-recording) so a single
    /// store write updates every consumer.
    pub effective_anchor: Arc<AtomicI64>,
    /// Escalates a persistent containment hold (the shard finalizing floors
    /// this node's LFB is not contained in) to a finality-divergence ERROR
    /// and metric. See `finalization_runner::DivergenceMonitor`.
    pub divergence_monitor:
        Arc<crate::rust::engine::multi_parent_casper::finalization_runner::DivergenceMonitor>,
    /// The instance's one finalizer task; its cycles are the only LFB writer.
    pub finalizer: crate::rust::engine::multi_parent_casper::Finalizer,
    /// Shared reference to heartbeat signal for triggering immediate wake on deploy
    pub heartbeat_signal_ref: crate::rust::heartbeat_signal::HeartbeatSignalRef,
    /// Cache for deploys_in_scope BFS result keyed by DAG generation, snapshot LFB, and selected parents.
    /// Including LFB and parents in the key avoids stale scope reuse across finalization and parent selection changes.
    /// Merge of dev: tuple carries both scope sets — the trailing
    /// `Arc<DashSet<Bytes>>` is the `rejected_in_scope` companion set
    /// to `deploys_in_scope`, used by `validate.rs::repeat_deploy` and
    /// `block_creator.rs` to distinguish in-scope deploys that were
    /// merge-rejected (and therefore eligible for re-inclusion) from
    /// those that were both executed and finalized.
    pub deploys_in_scope_cache: Arc<
        PlMutex<
            Option<(
                u64,
                BlockHash,
                Vec<BlockHash>,
                Arc<dashmap::DashSet<Bytes>>,
                Arc<dashmap::DashSet<Bytes>>,
                Arc<dashmap::DashMap<Vec<u8>, Vec<Bytes>>>,
            )>,
        >,
    >,
    /// Cache for get_active_validators results keyed by post_state_hash bytes.
    /// Avoids re-reading from RSpace when the main parent block hasn't changed.
    pub active_validators_cache: Arc<tokio::sync::Mutex<HashMap<Vec<u8>, Vec<Validator>>>>,
    /// Final verdicts on the contents of equivocations held as parents.
    pub judged_twins: Arc<BoundedCache<BlockHash, Result<(), InvalidBlock>>>,
    /// Committee-exit proofs keyed by validator. A proof is keyed to the
    /// validator's latest-message hash and is reused until that message
    /// changes or the proof floor is no longer finalized.
    pub committee_exit_proofs: Arc<dashmap::DashMap<Validator, CommitteeExitProof>>,
    pub pending_deploys_view: Arc<PlMutex<Option<Arc<PendingDeploysView>>>>,
    pub pending_deploys_refresh: Arc<tokio::sync::Mutex<()>>,
}

impl MultiParentCasperImpl {
    pub const MAX_JUDGED_TWINS: usize = 1024;
}
