// See casper/src/main/scala/coop/rchain/casper/util/rholang/RuntimeManager.scala
// See casper/src/main/scala/coop/rchain/casper/util/rholang/RuntimeManagerSyntax.scala

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Duration;

// Retired by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the import
// of `PendingDeployCandidate` for `compute_state_with_bonds_envelopes`, which retires. Restore:
// git show 14b867d52:casper/src/rust/util/rholang/runtime_manager.rs | sed -n '8,8p'
use crypto::rust::hash::blake2b256::Blake2b256;
// Retired by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the import
// of `PublicKey`, whose last user, `play_exploratory_deploy`, retires. Restore:
// git show 14b867d52:casper/src/rust/util/rholang/runtime_manager.rs | sed -n '10,10p'
use crypto::rust::signatures::signed::Signed;
use hex::ToHex;
use models::rhoapi::{BindPattern, ListParWithRandom, Par, TaggedContinuation};
use models::rust::block::state_hash::{StateHash, StateHashSerde};
use models::rust::block_hash::BlockHash;
// Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): no function
// of this file takes `ProcessedUserDeploy` after the envelope play and replay retire. It was:
// git show 14b867d52:casper/src/rust/util/rholang/runtime_manager.rs | sed -n '16,19p'
use models::rust::casper::protocol::casper_message::{
    Bond, DeployData, Event, ProcessedDeploy, ProcessedSystemDeploy, SystemDeployData,
};
// Retired by the ca-canary merge of 2026-11-28 (D.1 and D.3, deletion-manifest.md sections 1 and
// 3.2): the imports of `read_direct_offered_wallet_snapshot` and
// `replay_offered_native_user_checked`, which retire. Restore:
// git show 14b867d52:casper/src/rust/util/rholang/runtime_manager.rs | sed -n '20,22p'
// Retired by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the import
// of `DeployParameter`, whose only user, `play_exploratory_deploy`, retires. Restore:
// git show 14b867d52:casper/src/rust/util/rholang/runtime_manager.rs | sed -n '23,23p'
// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.2): an import
// of `replay_offered_native_user_checked`, which retires. Restore:
// git show 14b867d52:casper/src/rust/util/rholang/runtime_manager.rs | sed -n '24,24p'
use models::rust::validator::Validator;
use num_bigint::BigInt;
// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.2): the imports
// of `replay_offered_native_user_checked`, which retires. Restore:
// git show 14b867d52:casper/src/rust/util/rholang/runtime_manager.rs | sed -n '27,28p'
use rholang::rust::interpreter::accounting::rev_stack::native::rev_wallet_definition;
use rholang::rust::interpreter::external_services::ExternalServices;
use rholang::rust::interpreter::matcher::r#match::Matcher;
use rholang::rust::interpreter::merging::rholang_merging_logic::{
    DeployMergeableData, NumberChannel, RholangMergingLogic,
};
use rholang::rust::interpreter::rho_runtime::{
    self, RhoHistoryRepository, RhoRuntime, RhoRuntimeImpl,
};
use rholang::rust::interpreter::system_processes::{BlockData, Definition};
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1): the native
// history reader and `Datum`, used only by `save_mergeable_channels_metered`, which retires.
// Restore:
// git show 14b867d52:casper/src/rust/util/rholang/runtime_manager.rs | sed -n '39,42p'
use rspace_plus_plus::rspace::merger::merging_logic::{NumberChannelsDiff, NumberChannelsEndVal};
use rspace_plus_plus::rspace::replay_rspace::ReplayRSpace;
use rspace_plus_plus::rspace::rspace::{RSpace, RSpaceStore};
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use shared::rust::store::key_value_store::KvStoreError;
use shared::rust::store::key_value_typed_store::KeyValueTypedStore;
use shared::rust::store::key_value_typed_store_impl::KeyValueTypedStoreImpl;
use shared::rust::ByteVector;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::rust::errors::CasperError;
use crate::rust::merging::block_index::BlockIndex;
use crate::rust::metrics_constants::{
    BLOCK_INDEX_CACHE_SIZE_METRIC, BLOCK_REPLAY_RUNTIME_EXECUTE_TIME_METRIC,
    BLOCK_REPLAY_RUNTIME_LOCK_WAIT_TIME_METRIC, BLOCK_REPLAY_RUNTIME_REPORTING_DEFERRED_METRIC,
    BLOCK_REPLAY_RUNTIME_SAVE_MERGEABLE_TIME_METRIC, CASPER_METRICS_SOURCE,
    PARENTS_POST_STATE_CACHE_SIZE_METRIC, REPLAY_CACHE_ENTRIES_METRIC,
    REPLAY_CACHE_RETAINED_BYTES_METRIC, RUNTIME_SPAWN_REPLAY_CALLS_METRIC,
    RUNTIME_SPAWN_REPLAY_TIME_METRIC, RUNTIME_SPAWN_TIME_METRIC,
};
// Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F3
// (b)): the offered replay preflight retires. It was
// `use crate::rust::rholang::replay_runtime::{validate_offered_replay_preflight, ReplayRuntimeOps};`.
use crate::rust::rholang::replay_runtime::ReplayRuntimeOps;
use crate::rust::rholang::runtime::{ConsensusParameters, RuntimeOps};
use crate::rust::util::bounded_cache::BoundedCache;
use crate::rust::util::proto_util;
// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md sections 3.1 and 3.2):
// the offered candidate checks and direct wallet funding. Restore:
// git show 14b867d52:casper/src/rust/util/rholang/runtime_manager.rs | sed -n '67,72p'
// Retired by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the import
// of `AdoptedResourcePolicy`, whose last users, `capture_results` and `play_exploratory_deploy`,
// retire. Restore:
// git show 14b867d52:casper/src/rust/util/rholang/runtime_manager.rs | sed -n '73,73p'
// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1; review
// decision Q2): the offered budget recorder, which nothing writes after the change, and the offered
// grants. Restore:
// git show 14b867d52:casper/src/rust/util/rholang/runtime_manager.rs | sed -n '74,81p'
use crate::rust::util::rholang::interpreter_util::MAX_PARENT_MERGE_SCOPE_BLOCKS;
use crate::rust::util::rholang::replay_cache::{
    InMemoryReplayCache, ReplayCache, ReplayCacheEntry, ReplayCacheKey,
};

type MergeableStore = KeyValueTypedStoreImpl<ByteVector, Vec<DeployMergeableData>>;

#[derive(serde::Serialize, serde::Deserialize)]
struct MergeableKey {
    state_hash: StateHashSerde,
    #[serde(with = "shared::rust::serde_bytes")]
    creator: prost::bytes::Bytes,
    seq_num: i32,
}

#[derive(Debug, Clone, Copy)]
pub struct ExploratoryDeployConfig {
    pub max_concurrent: usize,
    pub phlo_limit: i64,
    pub execution_timeout: Duration,
}

impl ExploratoryDeployConfig {
    /// Rejects a non-positive value rather than clamping it. A clamped `0`
    /// yields a node that answers nothing on this endpoint — one phlogiston
    /// fails every query on cost, a one-millisecond deadline times out every
    /// query — with no diagnostic distinguishing that from a working node.
    pub fn new(
        max_concurrent: usize,
        phlo_limit: i64,
        execution_timeout: Duration,
    ) -> Result<Self, CasperError> {
        if max_concurrent == 0 {
            return Err(CasperError::Other(
                "exploratory-deploy-max-concurrent must be at least 1".to_string(),
            ));
        }
        if phlo_limit <= 0 {
            return Err(CasperError::Other(format!(
                "exploratory-deploy-phlo-limit must be positive, got {}",
                phlo_limit
            )));
        }
        if execution_timeout.is_zero() {
            return Err(CasperError::Other(
                "exploratory-deploy-execution-timeout must be greater than zero".to_string(),
            ));
        }
        Ok(Self {
            max_concurrent,
            phlo_limit,
            execution_timeout,
        })
    }

    /// Resolve the operator-facing form of `max_concurrent`: `0` derives the
    /// value from this host's cores (observers are the dedicated servers of
    /// exploratory traffic, and the right ceiling is a host property); an
    /// explicit value is honored, clamped to the semaphore's permit range.
    /// The constructed config always carries a real ceiling — `new` still
    /// rejects 0.
    pub fn resolve(
        max_concurrent: usize,
        phlo_limit: i64,
        execution_timeout: Duration,
    ) -> Result<Self, CasperError> {
        let resolved = if max_concurrent == 0 {
            let cores = std::thread::available_parallelism()
                .map(std::num::NonZeroUsize::get)
                .unwrap_or(4);
            Self::derive_max_concurrent(cores)
        } else {
            max_concurrent.min(Semaphore::MAX_PERMITS)
        };
        Self::new(resolved, phlo_limit, execution_timeout)
    }

    /// Two cores stay reserved for block-following; a floor of two keeps any
    /// host able to serve overlapping clients.
    pub fn derive_max_concurrent(cores: usize) -> usize { cores.saturating_sub(2).max(2) }

    /// Fixture for the test-only constructors. Deliberately not a `Default`
    /// impl: the operator-facing default lives in `defaults.conf` and reaches
    /// the runtime through `create_with_history_config`, so a second
    /// authoritative-looking declaration in Rust could drift from it silently.
    /// These values are not that default — they are only what the test
    /// constructors have always used.
    pub fn for_tests() -> Self {
        Self {
            max_concurrent: 1,
            phlo_limit: 5_000_000,
            execution_timeout: Duration::from_secs(15),
        }
    }
}

const REPLAY_LOCK_PERMITS: usize = 4;
const REPORTING_REPLAY_WAIT_WARN: Duration = Duration::from_secs(30);

pub struct ReplayLock {
    semaphore: Arc<Semaphore>,
    consensus_waiters: std::sync::atomic::AtomicUsize,
    changed: Arc<tokio::sync::Notify>,
}

#[derive(Debug)]
pub struct ReplayPermit {
    permit: Option<OwnedSemaphorePermit>,
    changed: Arc<tokio::sync::Notify>,
}

impl Drop for ReplayPermit {
    fn drop(&mut self) {
        drop(self.permit.take());
        self.changed.notify_waiters();
    }
}

struct ConsensusReplayWaiter<'a>(&'a ReplayLock);

impl Drop for ConsensusReplayWaiter<'_> {
    fn drop(&mut self) {
        self.0
            .consensus_waiters
            .fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
        self.0.changed.notify_waiters();
    }
}

impl ReplayLock {
    pub fn new() -> Self { Self::with_permits(REPLAY_LOCK_PERMITS) }

    pub fn with_permits(permits: usize) -> Self {
        assert!(permits > 0);
        Self {
            semaphore: Arc::new(Semaphore::new(permits)),
            consensus_waiters: std::sync::atomic::AtomicUsize::new(0),
            changed: Arc::new(tokio::sync::Notify::new()),
        }
    }

    fn permit(&self, permit: OwnedSemaphorePermit) -> ReplayPermit {
        ReplayPermit {
            permit: Some(permit),
            changed: self.changed.clone(),
        }
    }

    fn consensus_waiting(&self) -> bool {
        self.consensus_waiters
            .load(std::sync::atomic::Ordering::Acquire)
            > 0
    }

    pub async fn acquire_consensus(&self) -> Result<ReplayPermit, tokio::sync::AcquireError> {
        self.consensus_waiters
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        let waiter = ConsensusReplayWaiter(self);
        let permit = self.semaphore.clone().acquire_owned().await;
        drop(waiter);
        permit.map(|permit| self.permit(permit))
    }

    pub async fn acquire_reporting(&self) -> Result<ReplayPermit, tokio::sync::TryAcquireError> {
        let started = tokio::time::Instant::now();
        let mut warned = false;
        let mut deferred = false;
        loop {
            let changed = self.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            if !self.consensus_waiting() {
                match self.semaphore.clone().try_acquire_owned() {
                    Ok(permit) => {
                        let permit = self.permit(permit);
                        if !self.consensus_waiting() {
                            return Ok(permit);
                        }
                        drop(permit);
                        continue;
                    }
                    Err(tokio::sync::TryAcquireError::NoPermits) => {}
                    Err(error) => return Err(error),
                }
            }
            if !deferred {
                deferred = true;
                metrics::counter!(BLOCK_REPLAY_RUNTIME_REPORTING_DEFERRED_METRIC, "source" => CASPER_METRICS_SOURCE)
                    .increment(1);
            }
            if warned {
                changed.await;
            } else if tokio::time::timeout_at(started + REPORTING_REPLAY_WAIT_WARN, changed)
                .await
                .is_err()
            {
                warned = true;
                tracing::warn!(
                    waited_ms = started.elapsed().as_millis() as u64,
                    "report replay is still waiting for a replay permit behind consensus replays"
                );
            }
        }
    }
}

impl Default for ReplayLock {
    fn default() -> Self { Self::new() }
}

#[derive(Clone, Default)]
pub struct SystemGate {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1, 6 and 17; step 5): the close
    // runs in the owner-only mode of the branch meter, with its close budgets (S7, S7b); Greg's
    // membrane meter is not in the merged rholang. The line was
    // `pub funding: Option<Arc<rholang::rust::interpreter::accounting::membrane::MembraneMeter>>,`.
    pub close: Option<crate::rust::v6::meter::CloseMeter>,
    pub close_phlo: Arc<parking_lot::Mutex<Option<u64>>>,
}

impl SystemGate {
    // Changed by the ca-canary merge of 2026-11-28 (D.1, scope D; review decision F2): the block
    // report applies the gate of a close to its reporting runtime. It was
    // `fn apply(&self, runtime_ops: &mut RuntimeOps) {`.
    pub(crate) fn apply(&self, runtime_ops: &mut RuntimeOps) {
        // Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4, the
        // runtime_manager.rs:273 row): the commented `set_seal_records(true)` and `set_funding`,
        // Greg's seal-record mode and funding hook, which are not adopted. Restore:
        // sed -n '319,323p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__src__rust__util__rholang__runtime_manager.rs
        // Added by the ca-canary merge of 2026-11-25 (DR-139 items 1, 6 and 17; step 5): the close
        // meter of the block (S7, S7b).
        runtime_ops.close_meter = self.close.clone();
        runtime_ops.close_phlo = Some(self.close_phlo.clone());
        runtime_ops.trace_close_failure = true;
    }
}

#[derive(Clone)]
pub struct RuntimeManager {
    pub space: RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>,
    pub replay_space: ReplayRSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>,
    pub history_repo: RhoHistoryRepository,
    pub mergeable_store: MergeableStore,
    pub(crate) mergeable_tags: std::sync::Arc<
        std::collections::HashMap<Par, rspace_plus_plus::rspace::merger::merging_logic::MergeType>,
    >,
    // TODO: make proper storage for block indices - OLD
    pub block_index_cache: Arc<BoundedCache<BlockHash, BlockIndex>>,
    pub active_validators_cache: Arc<BoundedCache<StateHash, Vec<Validator>>>,
    pub bonds_cache: Arc<BoundedCache<StateHash, Vec<Bond>>>,
    pub quarantined_cache: Arc<BoundedCache<StateHash, Vec<Bond>>>,
    /// Cache for merged parent post-state computation keyed by parent-set snapshot context.
    pub parents_post_state_cache:
        Arc<BoundedCache<ParentsPostStateCacheKey, ParentsPostStateCacheVal>>,
    /// Optional replay cache for delta replay optimization
    pub replay_cache: Option<Arc<InMemoryReplayCache>>,
    /// Optional state hash cache for skipping known replays
    replay_lock: Arc<ReplayLock>,
    exploratory_deploy_semaphore: Arc<Semaphore>,
    exploratory_deploy_phlo_limit: i64,
    exploratory_deploy_execution_timeout: Duration,
    pub external_services: ExternalServices,
    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, P2-03): whether the shard runs
    // protocol 6. The runtimes of a protocol-6 shard register `rho:rev:wallet`.
    protocol_v6: Arc<std::sync::atomic::AtomicBool>,
    // Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1; review
    // decision Q2): the offered budget recorder. Restore:
    // git show 14b867d52:casper/src/rust/util/rholang/runtime_manager.rs | sed -n '317,319p'
    /// Slice 30b: shared snapshot-writer config threaded into every
    /// runtime spawned by this manager.  `None` when the operator
    /// has no consensus-static provisioning (backward compat).
    /// Populated at boot via `set_fs_snapshot_writer`.  Wrapped in
    /// `Arc<RwLock<_>>` so a Cloned `RuntimeManager` shares the
    /// same slot — a boot-time set on one clone is visible to all
    /// others.  Default on triage: `Arc::new(RwLock::new(None))`.
    pub fs_snapshot_writer:
        Arc<tokio::sync::RwLock<Option<rholang::rust::interpreter::io::snapshot::SnapshotWriter>>>,
    /// Phase 7b-1 (2026-08-27): per-block snapshot Merkle roots
    /// keyed by finalized block hash.  Populated by the
    /// `WalSnapshotWrite` finalization effect after `maybe_write`
    /// returns `Some((root, merkle_root))`; consumed by the
    /// snapshot-chunk retriever so joiners can verify chunks over
    /// `get_snapshot_chunk` against a locally-anchored Merkle root.
    /// Values are `(atomic_root, merkle_root)`.  Default on triage:
    /// `Arc::new(RwLock::new(HashMap::new()))` — no writer wires
    /// in production yet; the slice-5.103 `snapshot_chunk_sync`
    /// driver reads this cache in its boot enumerator.
    pub snapshot_merkle_roots:
        Arc<tokio::sync::RwLock<std::collections::HashMap<Vec<u8>, ([u8; 32], [u8; 32])>>>,
    /// Phase 7b-2 shared write-payload store bundle.  Boot pipeline
    /// populates via `set_payload_store` from a
    /// `PayloadStoreBundle::from_directory(...)` pointed at
    /// `<data-dir>/wal_payload_store/`.  The bundle carries both
    /// trait-object aspects of the same underlying store —
    /// `PayloadPersistence` (write side, threaded into every
    /// spawned runtime's handler-table payload store) and
    /// `PayloadLookup` (read side, threaded into the future
    /// `WalPayloadContext.payload_lookup`).
    ///
    /// `None` when the operator has no consensus-static provisioning
    /// (observer nodes, dev-mode nodes) OR when the boot pipeline
    /// hasn't fired yet.  Handlers see `None` and skip the persist
    /// step; joiners can still fetch from other peers.
    ///
    /// Wrapped in `Arc<RwLock<Option<...>>>` for the same reason
    /// as `fs_snapshot_writer` — a boot-time set on one clone is
    /// visible to every other clone.  Default on triage:
    /// `Arc::new(RwLock::new(None))`.
    pub payload_store: Arc<
        tokio::sync::RwLock<Option<crate::rust::engine::wal_payload_server::PayloadStoreBundle>>,
    >,
    /// Operator-provisioned consensus-static roots.  Threaded into
    /// the WAL applier's `allowed_roots` via the boot apply
    /// subscriber (slice 5.131) as defense-in-depth: a WAL entry
    /// whose target path does not sit under one of these roots is
    /// rejected by the applier.
    ///
    /// Populated at boot via `register_consensus_static_root` from
    /// each entry in the operator's fs bundle (file paths + dir
    /// paths).  Empty on observer nodes without consensus
    /// provisioning; the applier skips validation on empty.
    ///
    /// Shared `Arc<RwLock<_>>` so a boot-time register from one
    /// clone is visible to every other clone (same discipline as
    /// `payload_store` / `fs_snapshot_writer`).
    pub consensus_static_roots: Arc<tokio::sync::RwLock<Vec<std::path::PathBuf>>>,
    /// Manager-shared `RootIdentityRegistry`.  Owns the two-layer
    /// indirection (`Arc<RwLock<Arc<RwLock<Inner>>>>`); every
    /// spawned runtime's `fs_handles.root_registry` is pointed at
    /// this backing via `share_root_registry` so a boot-time
    /// `register(logical, root)` on the manager-held handle is
    /// visible to every runtime clone (same discipline as
    /// `payload_store` and the WAL registries).
    ///
    /// Populated at boot via
    /// [`RootIdentityRegistry::register`] for each entry in the
    /// operator's fs bundle (file paths + dir paths).  Empty on
    /// observer nodes without consensus provisioning; handlers'
    /// `safe_descend` falls through to the identity branch
    /// (matches pre-Shape-A behavior).
    pub root_registry: rholang::rust::interpreter::io::path::identity::RootIdentityRegistry,

    /// Shared range-lock registry — broadcast to every spawned
    /// runtime via `FileHandleTable::share_lock_registry` in
    /// `broadcast_fs_slots`.  Cross-cap lock coordination on the
    /// same `(dev, inode)` has to live above the per-fd table
    /// because each `File` cap mints its own fd (slice 27's
    /// fresh-mint posture), so same-file concurrent operations
    /// via different caps need a shared coordinator.  Mirrors
    /// [`root_registry`](Self::root_registry) in shape — a
    /// single manager-owned registry fans out to every
    /// runtime's handle-table at spawn time.
    pub shared_lock_registry: rholang::rust::interpreter::io::lock::SharedLockRegistry,
}

// Moved by G2-1 to
// `casper/src/rust/util/rholang/costacc/direct_wallet_funding/execution/offered_block.rs`,
// unchanged: `CertifiedOfferedDraft` and its impl.

// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1):
// `mergeable_read_error`, used only by `save_mergeable_channels_metered`. Restore:
// git show 14b867d52:casper/src/rust/util/rholang/runtime_manager.rs | sed -n '411,421p'

#[derive(Clone, Hash, PartialEq, Eq)]
pub struct ParentsPostStateCacheKey {
    pub sorted_parent_hashes: Vec<BlockHash>,
    // Snapshot LFB participates in visible-ancestor filtering, so cache key must include it.
    pub snapshot_lfb_hash: BlockHash,
    // The finalized-floor merge base is derived from the block's frozen
    // justification snapshot (finality/floor.rs), so identical parent sets
    // under different justification maps can merge from different floors.
    // Sorted (validator, latest_block_hash) pairs keep such contexts from
    // sharing a cache entry.
    pub sorted_latest_messages: Vec<(Validator, BlockHash)>,
    // Whether the computation ran with a rejected-deploy buffer attached.
    // Buffer population is a side effect of the merge, not part of the
    // cached value — a bufferless computation (exploratory deploy) must
    // never satisfy a lookup from the create/validate path, or that
    // path's buffer populate is silently skipped.
    pub buffer_populated: bool,
}

/// The merged pre-state a block builds on, with every fact the merge
/// derived alongside it. One struct through the derivation, the
/// parents-post-state cache, and the checkpoint path — the facts travel
/// together or not at all: a consumer holding the state without the
/// applied set cannot tell which deploys' effects that state already
/// contains, and executing one of them again double-applies it.
#[derive(Clone, Debug)]
pub struct MergedPreState {
    pub state: StateHash,
    /// Rejected user deploys as full records — each names the carrier it
    /// adjudicated and carries the formation-time duplicate flag. These
    /// travel to the block body as-is; the record IS the consensus content.
    pub rejected_user: Vec<models::rust::casper::protocol::casper_message::RejectedDeploy>,
    /// User sigs whose chains the merge APPLIED from scope: their effects
    /// are in `state`, so executing any of them on top would double-apply.
    /// Empty on the non-merging shapes (genesis, single parent, covering
    /// parent), where effects arrive via a parent's post-state instead.
    pub applied_from_scope: std::collections::HashSet<prost::bytes::Bytes>,
    /// The block whose committed state `state` derives from: on the merged
    /// path the main parent, or the floor when the main parent's state does
    /// not hold the floor's settled content. `None` where the header already
    /// determines it (genesis, single parent, covering parent).
    pub merge_base: Option<BlockHash>,
}

pub type ParentsPostStateCacheVal = MergedPreState;

impl RuntimeManager {
    // Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md sections 3.1 and 3.2;
    // review decision Q2): the offered budget recorder's accessors and
    // `read_direct_offered_wallet_snapshot`, whose callers (offered_batch.rs, offered_block.rs)
    // retire. Restore:
    // git show 14b867d52:casper/src/rust/util/rholang/runtime_manager.rs | sed -n '470,517p'

    // Changed by the dev merge of 2026-11-18 (DR-138): dev sizes the cache to one
    // full merge scope.
    // const MAX_BLOCK_INDEX_CACHE_ENTRIES: usize = 128;
    /// One full merge scope, so the next merge finds the indexes this one computed.
    pub const MAX_BLOCK_INDEX_CACHE_ENTRIES: usize = MAX_PARENT_MERGE_SCOPE_BLOCKS;
    const MAX_PARENTS_POST_STATE_CACHE_ENTRIES: usize = 64;
    const MAX_ACTIVE_VALIDATORS_CACHE_ENTRIES: usize = 256;
    const MAX_BONDS_CACHE_ENTRIES: usize = 64;
    const MAX_REPLAY_CACHE_ENTRIES: usize = 192;
    const MAX_REPLAY_CACHE_BYTES: usize = 32 * 1024 * 1024;
    const MAX_REPLAY_CACHE_EVENT_LOG_ENTRIES: usize = 1_536;

    fn collect_replay_logs(
        usr_processed: &[ProcessedDeploy],
        sys_processed: &[ProcessedSystemDeploy],
    ) -> Vec<Event> {
        let user_log_len: usize = usr_processed.iter().map(|pd| pd.deploy_log.len()).sum();
        let sys_log_len: usize = sys_processed
            .iter()
            .map(|psd| match psd {
                ProcessedSystemDeploy::Succeeded { event_list, .. } => event_list.len(),
                ProcessedSystemDeploy::Failed { event_list, .. } => event_list.len(),
            })
            .sum();

        let mut all_logs = Vec::with_capacity(user_log_len + sys_log_len);

        for pd in usr_processed {
            all_logs.extend(pd.deploy_log.iter().cloned());
        }

        for psd in sys_processed {
            match psd {
                ProcessedSystemDeploy::Succeeded { event_list, .. } => {
                    all_logs.extend(event_list.iter().cloned());
                }
                ProcessedSystemDeploy::Failed { event_list, .. } => {
                    all_logs.extend(event_list.iter().cloned());
                }
            }
        }

        all_logs
    }

    fn replay_payload_hash(
        usr_processed: &[ProcessedDeploy],
        sys_processed: &[ProcessedSystemDeploy],
        is_genesis: bool,
    ) -> Vec<u8> {
        #[inline]
        fn push_len_prefixed(bytes: &mut Vec<u8>, data: &[u8]) {
            bytes.extend_from_slice(&(data.len() as u64).to_le_bytes());
            bytes.extend_from_slice(data);
        }

        // Fingerprint replay-relevant payload so cache keys stay safe under adversarial input.
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&(usr_processed.len() as u64).to_le_bytes());
        for pd in usr_processed {
            push_len_prefixed(&mut bytes, &pd.deploy.sig);
            bytes.extend_from_slice(&pd.cost.cost.to_le_bytes());
            bytes.push(u8::from(pd.is_failed));
            match &pd.system_deploy_error {
                Some(err) => {
                    bytes.push(1);
                    push_len_prefixed(&mut bytes, err.as_bytes());
                }
                None => bytes.push(0),
            }
        }
        bytes.extend_from_slice(&(sys_processed.len() as u64).to_le_bytes());
        for psd in sys_processed {
            match psd {
                ProcessedSystemDeploy::Succeeded { system_deploy, .. } => {
                    bytes.push(0);
                    match system_deploy {
                        SystemDeployData::Slash {
                            evidence,
                            issuer_public_key,
                        } => {
                            bytes.push(0);
                            push_len_prefixed(
                                &mut bytes,
                                &proto_util::commitment_hash(&evidence.first),
                            );
                            push_len_prefixed(
                                &mut bytes,
                                &proto_util::commitment_hash(&evidence.second),
                            );
                            push_len_prefixed(&mut bytes, &issuer_public_key.bytes);
                        }
                        SystemDeployData::CloseBlockSystemDeployData => {
                            bytes.push(1);
                        }
                        SystemDeployData::Empty => {
                            bytes.push(2);
                        }
                    }
                }
                ProcessedSystemDeploy::Failed { error_msg, .. } => {
                    bytes.push(1);
                    push_len_prefixed(&mut bytes, error_msg.as_bytes());
                }
            }
        }
        bytes.push(u8::from(is_genesis));
        Blake2b256::hash(bytes)
    }

    fn max_replay_cache_entries() -> usize { Self::MAX_REPLAY_CACHE_ENTRIES }

    fn max_replay_cache_bytes() -> usize { Self::MAX_REPLAY_CACHE_BYTES }

    fn max_replay_cache_event_log_entries() -> usize { Self::MAX_REPLAY_CACHE_EVENT_LOG_ENTRIES }

    fn record_replay_cache_metrics(cache: &InMemoryReplayCache) -> (usize, usize) {
        let stats = cache.stats();
        metrics::gauge!(REPLAY_CACHE_ENTRIES_METRIC, "source" => CASPER_METRICS_SOURCE)
            .set(stats.0 as f64);
        metrics::gauge!(REPLAY_CACHE_RETAINED_BYTES_METRIC, "source" => CASPER_METRICS_SOURCE)
            .set(stats.1 as f64);
        stats
    }

    // Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1): the
    // offered replay cache (`offered_replay_payload_hash`, `admit_offered_replay_cache`,
    // `offered_replay_cache_hit`), whose callers (the offered play and offered_block.rs) retire.
    // Dev's cache stays. Restore:
    // git show 14b867d52:casper/src/rust/util/rholang/runtime_manager.rs | sed -n '644,805p'

    fn try_acquire_exploratory_deploy_permit_with(
        semaphore: Arc<Semaphore>,
    ) -> Option<OwnedSemaphorePermit> {
        semaphore.try_acquire_owned().ok()
    }

    pub fn try_acquire_exploratory_deploy_permit(&self) -> Option<OwnedSemaphorePermit> {
        Self::try_acquire_exploratory_deploy_permit_with(self.exploratory_deploy_semaphore.clone())
    }

    pub fn replay_lock(&self) -> Arc<ReplayLock> { self.replay_lock.clone() }

    pub fn exploratory_deploy_execution_timeout_value(&self) -> Duration {
        self.exploratory_deploy_execution_timeout
    }

    pub fn trim_allocator() {
        #[cfg(target_os = "linux")]
        unsafe {
            unsafe extern "C" {
                fn malloc_trim(pad: usize) -> i32;
            }
            let _ = malloc_trim(0);
        }
    }

    /// Phase 7b-2 boot hook: install (or clear) the shared
    /// payload persistence backend.  Writes to the `payload_store`
    /// slot are visible across every clone of the `RuntimeManager`
    /// because the outer slot is an `Arc<RwLock<_>>` shared by
    /// construction.
    ///
    /// Consensus-safety: `journal_write` reads the store slot per
    /// call; a boot-time set is immediately visible to every live
    /// runtime.  Store identity (which dir, which retention) is a
    /// per-node local concern and does not affect consensus — only
    /// the WAL entries themselves are consensus-observable.
    ///
    /// Idempotent: a boot pipeline that calls this a second time
    /// with the same bundle replaces the slot's contents atomically
    /// without disturbing concurrent reads.
    pub async fn set_payload_store(
        &self,
        bundle: Option<crate::rust::engine::wal_payload_server::PayloadStoreBundle>,
    ) {
        *self.payload_store.write().await = bundle;
    }

    /// Slice-30b boot hook: install (or clear) the shared
    /// `SnapshotWriter` config.  Same clone-visibility discipline
    /// as [`set_payload_store`](Self::set_payload_store) — the
    /// slot's `Arc<RwLock<_>>` is shared across clones.
    ///
    /// A `None` writer disables Consensus-mode WAL-snapshot
    /// scheduling (the pre-slice-30b default); an observer boot
    /// without consensus provisioning passes `None` here.
    pub async fn set_fs_snapshot_writer(
        &self,
        writer: Option<rholang::rust::interpreter::io::snapshot::SnapshotWriter>,
    ) {
        *self.fs_snapshot_writer.write().await = writer;
    }

    /// Boot hook: append `root` to the operator's consensus-static
    /// root list.  Called from `node::setup` for each entry in the
    /// operator's fs bundle (file paths + dir paths).  Duplicates
    /// are permitted (the applier's `allowed_roots` check uses
    /// `starts_with`, which is set-semantic — duplicate entries
    /// cost one extra prefix compare per lookup but don't change
    /// the accept/reject outcome).  No normalization applied here;
    /// callers are expected to pass canonical absolute paths.
    pub async fn register_consensus_static_root(&self, root: std::path::PathBuf) {
        self.consensus_static_roots.write().await.push(root);
    }

    /// Snapshot the current consensus-static root list.  Used by
    /// the boot apply subscriber (slice 5.131) to populate the
    /// WAL applier's `allowed_roots` defense-in-depth check.
    pub async fn consensus_static_roots(&self) -> Vec<std::path::PathBuf> {
        self.consensus_static_roots.read().await.clone()
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, P2-03): a runtime of a
    // protocol-6 shard registers `rho:rev:wallet`. The line was
    // `self.spawn_runtime_with(Vec::new(), self.external_services.clone())`.
    pub async fn spawn_runtime(&self) -> Result<RhoRuntimeImpl, CasperError> {
        self.spawn_runtime_with(self.protocol_definitions(), self.external_services.clone())
            .await
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, P2-03): marks the shard as a
    /// protocol-6 shard, so that each later runtime registers `rho:rev:wallet`. The node sets it
    /// when it creates casper from a protocol-6 approved block, before it replays blocks. The
    /// genesis approver sets it from its resource policy before it replays a candidate.
    // Changed by the ca-canary merge of 2026-11-30 (DR-139 item 3, P2-03): no code sets the flag
    // at start; casper creation and the genesis approver set it. It was:
    // /// at start, before it replays the approved block.
    pub fn set_protocol_v6(&self, enabled: bool) {
        self.protocol_v6
            .store(enabled, std::sync::atomic::Ordering::Release);
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, P2-03).
    pub fn protocol_v6(&self) -> bool {
        self.protocol_v6.load(std::sync::atomic::Ordering::Acquire)
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, P2-03): the extra system
    /// processes of the shard's protocol. Each runtime gets its own definitions.
    fn protocol_definitions(&self) -> Vec<Definition> {
        match self.protocol_v6() {
            true => vec![rev_wallet_definition()],
            false => Vec::new(),
        }
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, P2-03): a protocol-6 play
    /// runtime, which registers `rho:rev:wallet`.
    pub async fn spawn_v6_runtime(&self) -> Result<RhoRuntimeImpl, CasperError> {
        self.spawn_runtime_with(
            vec![rev_wallet_definition()],
            self.external_services.clone(),
        )
        .await
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, P2-03): a protocol-6 replay
    /// runtime, which registers `rho:rev:wallet`.
    pub async fn spawn_v6_replay_runtime(&self) -> Result<RhoRuntimeImpl, CasperError> {
        self.spawn_replay_runtime_with(
            vec![rev_wallet_definition()],
            self.external_services.clone(),
        )
        .await
    }

    // Retired by the ca-canary merge of 2026-11-28 (D.1 and D.3, deletion-manifest.md sections 1
    // and 3.1): `spawn_offered_runtime`, whose callers (the offered play, offered_block.rs,
    // offered_batch.rs) retire, with the grant definition. Restore:
    // git show 14b867d52:casper/src/rust/util/rholang/runtime_manager.rs | sed -n '894,903p'

    /// Added by DR-134 (DR-71): the operator's exploratory limit, which bounds
    /// the native dry run.
    pub(crate) fn exploratory_deploy_phlo_limit(&self) -> i64 { self.exploratory_deploy_phlo_limit }

    // Retired by the ca-canary merge of 2026-11-28 (D.1 and D.3, deletion-manifest.md sections 1
    // and 3.1): `spawn_offered_play_runtime`, whose callers retire, with the grant definition.
    // Restore:
    // git show 14b867d52:casper/src/rust/util/rholang/runtime_manager.rs | sed -n '909,921p'

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, P2-03): the runtime of the
    /// exploratory dry run. On a protocol-6 shard it also registers `rho:rev:wallet`, so that a
    /// query reads a wallet through the vault facade. The dry run publishes no state.
    // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1): the
    // grant definition retires with offered_grants (grants survive through grant.rs). It was:
    // sed -n '992,1001p' ~/.claude/plans/ca-merge-d123-pre-apply/casper__src__rust__util__rholang__runtime_manager.rs
    pub(crate) async fn spawn_dry_run_runtime(&self) -> Result<RhoRuntimeImpl, CasperError> {
        self.spawn_runtime_with(self.protocol_definitions(), self.external_services.clone())
            .await
    }

    async fn spawn_runtime_with(
        &self,
        mut definitions: Vec<Definition>,
        services: ExternalServices,
    ) -> Result<RhoRuntimeImpl, CasperError> {
        let start = std::time::Instant::now();
        let new_space = self.space.spawn().expect("Failed to spawn RSpace");
        let runtime = rho_runtime::create_rho_runtime(
            new_space,
            self.mergeable_tags.clone(),
            true,
            &mut definitions,
            services,
        )
        .await?;
        self.broadcast_fs_slots(&runtime).await;
        metrics::histogram!(RUNTIME_SPAWN_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
            .record(start.elapsed().as_secs_f64());

        Ok(runtime)
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, P2-03): a replay runtime of a
    // protocol-6 shard registers `rho:rev:wallet`. The line was
    // `self.spawn_replay_runtime_with(Vec::new(), self.external_services.clone())`.
    pub async fn spawn_replay_runtime(&self) -> Result<RhoRuntimeImpl, CasperError> {
        self.spawn_replay_runtime_with(self.protocol_definitions(), self.external_services.clone())
            .await
    }

    // Retired by the ca-canary merge of 2026-11-28 (D.1 and D.3, deletion-manifest.md sections 1
    // and 3.1): `spawn_offered_replay_runtime`, whose callers retire, with the grant definition.
    // Restore:
    // git show 14b867d52:casper/src/rust/util/rholang/runtime_manager.rs | sed -n '950,959p'

    async fn spawn_replay_runtime_with(
        &self,
        mut definitions: Vec<Definition>,
        services: ExternalServices,
    ) -> Result<RhoRuntimeImpl, CasperError> {
        let start = std::time::Instant::now();
        let new_replay_space = self
            .replay_space
            .spawn()
            .expect("Failed to spawn ReplayRSpace");

        let runtime = rho_runtime::create_replay_rho_runtime(
            new_replay_space,
            self.mergeable_tags.clone(),
            true,
            &mut definitions,
            services,
        )
        .await?;
        self.broadcast_fs_slots(&runtime).await;
        metrics::counter!(RUNTIME_SPAWN_REPLAY_CALLS_METRIC, "source" => CASPER_METRICS_SOURCE)
            .increment(1);
        metrics::histogram!(RUNTIME_SPAWN_REPLAY_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
            .record(start.elapsed().as_secs_f64());

        Ok(runtime)
    }

    /// Phase 7b boot broadcast: push the manager's shared
    /// `payload_store` and `fs_snapshot_writer` slot contents onto
    /// a freshly-spawned runtime.  Called by `spawn_runtime` and
    /// `spawn_replay_runtime` so every runtime the manager hands
    /// out starts with the same handler-facing state regardless
    /// of boot-sequence ordering (the slots can be populated
    /// before OR after any given spawn — both orderings end up
    /// consistent).
    ///
    /// Both slots are `Option<_>`:
    ///   * `payload_store` populated by `set_payload_store` at boot
    ///     — the broadcast threads `bundle.persistence` into
    ///     `fs_handles.share_payload_store` so every Consensus-cap
    ///     write handler can content-address-persist its bytes.
    ///   * `fs_snapshot_writer` populated by `set_fs_snapshot_writer`
    ///     — the broadcast threads it onto the runtime's own
    ///     `fs_snapshot_writer` slot so the WAL-snapshot scheduler
    ///     can fire on cadence-hit blocks.
    ///
    /// A `None` slot is a no-op broadcast — matches the observer /
    /// unconfigured deployment case.
    async fn broadcast_fs_slots(&self, runtime: &RhoRuntimeImpl) {
        if let Some(bundle) = self.payload_store.read().await.as_ref() {
            runtime
                .fs_handles
                .share_payload_store(Some(bundle.persistence.clone()));
        }
        // Snapshot the writer out of the manager's read guard
        // BEFORE awaiting the runtime's own write guard.  Avoids
        // holding `self.fs_snapshot_writer.read()` across the
        // `.await` on `runtime.set_fs_snapshot_writer`.  Both
        // locks are on different objects so no deadlock risk
        // today — this is defensive scoping that keeps the hot
        // path free of cross-object-held async guards.
        let writer = self.fs_snapshot_writer.read().await.clone();
        if let Some(writer) = writer {
            runtime.set_fs_snapshot_writer(Some(writer)).await;
        }
        // Share the manager's `RootIdentityRegistry` backing with
        // the spawned runtime via the two-layer-indirection
        // discipline (see `RootIdentityRegistry::share_from`).
        // After this call, the runtime's own `fs_handles.root_registry`
        // routes every read through the manager's inner map — so a
        // post-spawn `register(logical, root)` on the manager is
        // visible through the runtime's handlers.  Idempotent on
        // re-spawn (sharing the same inner twice is a no-op).
        runtime
            .fs_handles
            .share_root_registry(self.root_registry.clone());
        // Share the manager's `SharedLockRegistry` backing with the
        // spawned runtime via the same two-layer-indirection
        // discipline (see `SharedLockRegistry::share_from`).  Cross-
        // cap lock coordination on the same `(dev, inode)` is now
        // visible across every runtime spawned from this manager —
        // without this call, each runtime would carry its own
        // disjoint `LockRegistry` and a `File` cap holding a
        // range-lock in one runtime would not block a sibling cap's
        // acquire attempt in another runtime, defeating the
        // whole-shard coordination guarantee.
        runtime
            .fs_handles
            .share_lock_registry(self.shared_lock_registry.clone());
    }

    pub async fn compute_state(
        &self,
        start_hash: &StateHash,
        terms: Vec<Signed<DeployData>>,
        system_deploys: Vec<super::system_deploy_enum::SystemDeployEnum>,
        block_data: BlockData,
        invalid_blocks: Option<HashMap<BlockHash, Validator>>,
    ) -> Result<(StateHash, Vec<ProcessedDeploy>, Vec<ProcessedSystemDeploy>), CasperError> {
        self.compute_state_gated(
            start_hash,
            terms,
            system_deploys,
            block_data,
            invalid_blocks,
            None,
        )
        .await
    }

    pub async fn compute_state_gated(
        &self,
        start_hash: &StateHash,
        terms: Vec<Signed<DeployData>>,
        system_deploys: Vec<super::system_deploy_enum::SystemDeployEnum>,
        block_data: BlockData,
        invalid_blocks: Option<HashMap<BlockHash, Validator>>,
        gate: Option<SystemGate>,
    ) -> Result<(StateHash, Vec<ProcessedDeploy>, Vec<ProcessedSystemDeploy>), CasperError> {
        // Added by DR-134 (DR-66 item 5): a body-only user deploy returns the
        // compatibility error before a runtime is spawned.
        if !terms.is_empty() {
            return Err(super::costacc::offered_only::body_only_deploys_unsupported());
        }
        let invalid_blocks = invalid_blocks.unwrap_or_default();
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, P2-03): a gated run is a
        // system run of the protocol-6 executor, so its runtime registers `rho:rev:wallet`. The
        // line was `let runtime = self.spawn_runtime().await?;`.
        let runtime = match &gate {
            Some(_) => self.spawn_v6_runtime().await?,
            None => self.spawn_runtime().await?,
        };
        let mut runtime_ops = RuntimeOps::new(runtime);
        if let Some(gate) = &gate {
            gate.apply(&mut runtime_ops);
        }

        // Block data used for mergeable key
        let sender = block_data.sender.clone();
        let seq_num = block_data.seq_num;

        let (state_hash, usr_deploy_res, sys_deploy_res) = runtime_ops
            .compute_state(
                start_hash,
                terms,
                system_deploys,
                block_data,
                invalid_blocks,
                None,
            )
            .await?;

        let (usr_processed, usr_mergeable): (Vec<ProcessedDeploy>, Vec<NumberChannelsEndVal>) =
            usr_deploy_res.into_iter().unzip();
        let (sys_processed, sys_mergeable): (
            Vec<ProcessedSystemDeploy>,
            Vec<NumberChannelsEndVal>,
        ) = sys_deploy_res.into_iter().unzip();
        let replay_cache_event_log_cap = Self::max_replay_cache_event_log_entries();

        // Concat user and system deploys mergeable channel maps
        let mergeable_chs = usr_mergeable
            .into_iter()
            .chain(sys_mergeable.into_iter())
            .collect();

        // Convert from final to diff values and persist mergeable (number) channels for post-state hash
        let pre_state_hash = Blake2b256Hash::from_bytes_prost(start_hash);
        let post_state_hash = Blake2b256Hash::from_bytes_prost(&state_hash);

        // Save mergeable channels to store
        self.save_mergeable_channels(
            post_state_hash,
            sender.bytes.clone(),
            seq_num,
            mergeable_chs,
            &pre_state_hash,
        )?;

        // Cache replay result for potential replay shortcut (including event logs)
        if let Some(ref cache) = self.replay_cache {
            let all_logs = Self::collect_replay_logs(&usr_processed, &sys_processed);
            let replay_payload_hash =
                Self::replay_payload_hash(&usr_processed, &sys_processed, false);

            if !all_logs.is_empty() && all_logs.len() <= replay_cache_event_log_cap {
                let key = ReplayCacheKey::new(
                    start_hash.clone(),
                    sender.bytes.to_vec(),
                    seq_num as i64,
                    replay_payload_hash,
                );
                let entry = ReplayCacheEntry::new(all_logs, state_hash.clone());
                let replay_cached = cache.put(key, entry);
                let (cache_entries, cache_retained_bytes) =
                    Self::record_replay_cache_metrics(cache);
                tracing::debug!("[CACHE] Replay cache admission for sender seq={}: cached={}, entries={}, retained_bytes={}", seq_num, replay_cached, cache_entries, cache_retained_bytes);
            } else if !all_logs.is_empty() {
                tracing::debug!(
                    "[CACHE] Skipped replay cache store for sender seq={} (event_log={})",
                    seq_num,
                    all_logs.len()
                );
            }
        }

        Ok((state_hash, usr_processed, sys_processed))
    }

    // Retired by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29):
    // `compute_state_with_bonds_envelopes`. Its envelope arm ended in an error after the offered
    // batch play retired, and its only caller, `interpreter_util::compute_deploys_checkpoint`,
    // passes legacy deploys to `compute_state_with_bonds`, as dev does. Restore:
    // sed -n '1254,1377p' ~/.claude/plans/ca-merge-d123-pre-apply/casper__src__rust__util__rholang__runtime_manager.rs

    pub async fn compute_state_with_bonds(
        &self,
        start_hash: &StateHash,
        terms: Vec<Signed<DeployData>>,
        system_deploys: Vec<super::system_deploy_enum::SystemDeployEnum>,
        block_data: BlockData,
        invalid_blocks: Option<HashMap<BlockHash, Validator>>,
        play_budget: Option<std::time::Duration>,
    ) -> Result<
        (
            StateHash,
            Vec<ProcessedDeploy>,
            Vec<ProcessedSystemDeploy>,
            Vec<Bond>,
            // Per-deploy Merkle leaves in commit order (user deploys
            // first, then system deploys).  Fed to
            // `proto_util::hash_block_with_leaves` by the propose path
            // to skip re-hashing the body at package time.
            Vec<[u8; 32]>,
        ),
        CasperError,
    > {
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "start", rss_kb);
        }

        let invalid_blocks = invalid_blocks.unwrap_or_default();
        let runtime = self.spawn_runtime().await?;
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_spawn_runtime", rss_kb);
        }
        let mut runtime_ops = RuntimeOps::new(runtime);

        // Block data used for mergeable key
        let sender = block_data.sender.clone();
        let seq_num = block_data.seq_num;

        let (state_hash, usr_deploy_res, sys_deploy_res) = runtime_ops
            .compute_state(
                start_hash,
                terms,
                system_deploys,
                block_data,
                invalid_blocks,
                play_budget,
            )
            .await?;
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_compute_state", rss_kb);
        }

        let (usr_processed, usr_mergeable): (Vec<ProcessedDeploy>, Vec<NumberChannelsEndVal>) =
            usr_deploy_res.into_iter().unzip();
        let (sys_processed, sys_mergeable): (
            Vec<ProcessedSystemDeploy>,
            Vec<NumberChannelsEndVal>,
        ) = sys_deploy_res.into_iter().unzip();
        let replay_cache_event_log_cap = Self::max_replay_cache_event_log_entries();

        // Concat user and system deploys mergeable channel maps
        let mergeable_chs = usr_mergeable
            .into_iter()
            .chain(sys_mergeable.into_iter())
            .collect();

        // Convert from final to diff values and persist mergeable (number) channels for post-state hash
        let pre_state_hash = Blake2b256Hash::from_bytes_prost(start_hash);
        let post_state_hash = Blake2b256Hash::from_bytes_prost(&state_hash);

        // Save mergeable channels to store
        self.save_mergeable_channels(
            post_state_hash,
            sender.bytes.clone(),
            seq_num,
            mergeable_chs,
            &pre_state_hash,
        )?;
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_save_mergeable_channels", rss_kb);
        }

        // Cache replay result for potential replay shortcut (including event logs)
        if let Some(ref cache) = self.replay_cache {
            let all_logs = Self::collect_replay_logs(&usr_processed, &sys_processed);
            let replay_payload_hash =
                Self::replay_payload_hash(&usr_processed, &sys_processed, false);

            if !all_logs.is_empty() && all_logs.len() <= replay_cache_event_log_cap {
                let key = ReplayCacheKey::new(
                    start_hash.clone(),
                    sender.bytes.to_vec(),
                    seq_num as i64,
                    replay_payload_hash,
                );
                let entry = ReplayCacheEntry::new(all_logs, state_hash.clone());
                let replay_cached = cache.put(key, entry);
                let (cache_entries, cache_retained_bytes) =
                    Self::record_replay_cache_metrics(cache);
                tracing::debug!("[CACHE] Replay cache admission for sender seq={}: cached={}, entries={}, retained_bytes={}", seq_num, replay_cached, cache_entries, cache_retained_bytes);
            } else if !all_logs.is_empty() {
                tracing::debug!(
                    "[CACHE] Skipped replay cache store for sender seq={} (event_log={})",
                    seq_num,
                    all_logs.len()
                );
            }
        }

        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_cache_updates", rss_kb);
        }

        // Reuse the same spawned runtime for bonds query to avoid a second runtime init.
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the shard's
        // protocol chooses the bonds query (lane J design section 4.4, round 1 F2). It was:
        // let bonds = runtime_ops.compute_bonds(&state_hash).await?;
        let bonds = runtime_ops
            .compute_bonds(&state_hash, self.protocol_v6())
            .await?;
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_compute_bonds", rss_kb);
        }
        drop(runtime_ops);
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_drop_runtime_ops", rss_kb);
        }

        // Per-deploy Merkle leaves for `hash_block_with_leaves`.  Computed
        // from the processed deploys after the propose loop; cheaper than
        // rehashing from the body at package time, and keeps the Merkle
        // hash recipe owned by `proto_util`.
        let mut block_hash_leaves: Vec<[u8; 32]> =
            Vec::with_capacity(usr_processed.len() + sys_processed.len());
        for pd in &usr_processed {
            block_hash_leaves.push(crate::rust::util::proto_util::hash_processed_deploy_leaf(
                pd,
            ));
        }
        for psd in &sys_processed {
            block_hash_leaves
                .push(crate::rust::util::proto_util::hash_processed_system_deploy_leaf(psd));
        }

        Ok((
            state_hash,
            usr_processed,
            sys_processed,
            bonds,
            block_hash_leaves,
        ))
    }

    pub async fn compute_genesis(
        &self,
        terms: Vec<Signed<DeployData>>,
        block_time: i64,
        block_number: i64,
    ) -> Result<(StateHash, StateHash, Vec<ProcessedDeploy>), CasperError> {
        let runtime = self.spawn_runtime().await?;
        self.compute_genesis_in(runtime, terms, block_time, block_number)
            .await
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 7, P2-03): the genesis of
    /// a protocol-6 shard, whose runtime registers `rho:rev:wallet` for `SystemVaultV6.rho`.
    pub async fn compute_v6_genesis(
        &self,
        terms: Vec<Signed<DeployData>>,
        block_time: i64,
        block_number: i64,
    ) -> Result<(StateHash, StateHash, Vec<ProcessedDeploy>), CasperError> {
        let runtime = self.spawn_v6_runtime().await?;
        self.compute_genesis_in(runtime, terms, block_time, block_number)
            .await
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, P2-03): the genesis body runs
    // in the runtime that the caller spawns; `compute_genesis` spawned it here.
    async fn compute_genesis_in(
        &self,
        runtime: RhoRuntimeImpl,
        terms: Vec<Signed<DeployData>>,
        block_time: i64,
        block_number: i64,
    ) -> Result<(StateHash, StateHash, Vec<ProcessedDeploy>), CasperError> {
        let mut runtime_ops = RuntimeOps::new(runtime);

        let (pre_state, state_hash, processed) = runtime_ops
            .compute_genesis(terms, block_time, block_number)
            .await?;
        let (processed_deploys, mergeable_chs) = processed.into_iter().unzip();

        // Convert from final to diff values and persist mergeable (number) channels for post-state hash
        let pre_state_hash = Blake2b256Hash::from_bytes_prost(&pre_state);
        let post_state_hash = Blake2b256Hash::from_bytes_prost(&state_hash);

        // Save mergeable channels to store
        self.save_mergeable_channels(
            post_state_hash,
            prost::bytes::Bytes::new(),
            0,
            mergeable_chs,
            &pre_state_hash,
        )?;

        Ok((pre_state, state_hash, processed_deploys))
    }

    pub async fn replay_compute_state(
        &self,
        start_hash: &StateHash,
        terms: Vec<ProcessedDeploy>,
        system_deploys: Vec<ProcessedSystemDeploy>,
        block_data: &BlockData,
        invalid_blocks: Option<HashMap<BlockHash, Validator>>,
        is_genesis: bool, // FIXME have a better way of knowing this. Pass the replayDeploy function maybe? - OLD
    ) -> Result<StateHash, CasperError> {
        self.replay_compute_state_gated(
            start_hash,
            terms,
            system_deploys,
            block_data,
            invalid_blocks,
            is_genesis,
            None,
        )
        .await
    }

    pub async fn replay_compute_state_gated(
        &self,
        start_hash: &StateHash,
        terms: Vec<ProcessedDeploy>,
        system_deploys: Vec<ProcessedSystemDeploy>,
        block_data: &BlockData,
        invalid_blocks: Option<HashMap<BlockHash, Validator>>,
        is_genesis: bool,
        gate: Option<SystemGate>,
    ) -> Result<StateHash, CasperError> {
        // Added by DR-134 (DR-66 item 5): body-only user deploys and a genesis
        // that the legacy meter produced return the compatibility error before
        // the replay cache, any runtime and any state reset.
        if !is_genesis && !terms.is_empty() {
            return Err(super::costacc::offered_only::body_only_deploys_unsupported());
        }
        if is_genesis && super::costacc::offered_only::is_legacy_metered_genesis(&terms) {
            return Err(super::costacc::offered_only::legacy_metered_genesis_unsupported());
        }
        let sender = block_data.sender.clone();
        let seq_num = block_data.seq_num;
        let replay_payload_hash = Self::replay_payload_hash(&terms, &system_deploys, is_genesis);

        // Step 1: Check replay cache (deterministic replay delta)
        let replay_cache_key = ReplayCacheKey::new(
            start_hash.clone(),
            sender.bytes.to_vec(),
            seq_num as i64,
            replay_payload_hash,
        );
        if let (Some(ref cache), None) = (&self.replay_cache, &gate) {
            if let Some(entry) = cache.get(&replay_cache_key) {
                // A replay that returns Ok must leave the mergeable entry for its
                // post-state persisted — `ensure_mergeable_entry` exists precisely
                // to rebuild a collected entry and has no other way to do it. The
                // cache carries only the event log and the post-state, so honoring
                // the shortcut while the entry is absent returns success having
                // rebuilt nothing; the caller then reports the entry still missing
                // and that error becomes a slashable verdict against the block's
                // proposer. Verify presence first and fall through to the full
                // replay (which persists) when it is gone.
                let mergeable_key = MergeableKey {
                    state_hash: StateHashSerde(entry.post_state.clone()),
                    creator: sender.bytes.clone(),
                    seq_num,
                };
                let mergeable_key_encoded = bincode::serialize(&mergeable_key).map_err(|e| {
                    CasperError::KvStoreError(KvStoreError::SerializationError(e.to_string()))
                })?;

                if self.mergeable_store.contains_key(mergeable_key_encoded)? {
                    tracing::info!("[CACHE] ReplayCache hit for sender seq={}", seq_num);

                    // Rig the replay runtime with cached event log
                    let replay_runtime = self.spawn_replay_runtime().await?;
                    let rspace_events: Vec<_> = entry
                        .event_log
                        .iter()
                        .map(crate::rust::util::event_converter::to_rspace_event)
                        .collect();
                    replay_runtime.rig(rspace_events).await?;

                    return Ok(entry.post_state);
                }

                tracing::warn!(
                    "[CACHE] ReplayCache hit without mergeable entry for sender seq={}; falling back to full replay",
                    seq_num
                );
            }
        }

        // Step 2: Full replay (cache miss)
        let lock_start = std::time::Instant::now();
        let replay_permit = self.replay_lock.acquire_consensus().await;
        metrics::histogram!(BLOCK_REPLAY_RUNTIME_LOCK_WAIT_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
            .record(lock_start.elapsed().as_secs_f64());
        let _replay_permit = replay_permit
            .map_err(|error| CasperError::Other(format!("Replay semaphore closed: {}", error)))?;
        let invalid_blocks = invalid_blocks.unwrap_or_default();
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, P2-03): a gated replay is a
        // system run of the protocol-6 executor, so its runtime registers `rho:rev:wallet`. The
        // line was `let replay_runtime = self.spawn_replay_runtime().await?;`.
        let replay_runtime = match &gate {
            Some(_) => self.spawn_v6_replay_runtime().await?,
            None => self.spawn_replay_runtime().await?,
        };
        let mut runtime_ops = RuntimeOps::new(replay_runtime);
        if let Some(gate) = &gate {
            gate.apply(&mut runtime_ops);
        }
        let mut replay_runtime_ops = ReplayRuntimeOps::new(runtime_ops);

        let execute_start = std::time::Instant::now();
        let replay_result = replay_runtime_ops
            .replay_compute_state(
                start_hash,
                terms,
                system_deploys,
                block_data,
                Some(invalid_blocks),
                is_genesis,
            )
            .await;
        metrics::histogram!(BLOCK_REPLAY_RUNTIME_EXECUTE_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
            .record(execute_start.elapsed().as_secs_f64());
        // Discard per-deploy Merkle leaves at this API boundary: callers of
        // `RuntimeManager::replay_compute_state` only need the state hash.
        // The leaves exist to give fail-fast replay semantics (bad deploy
        // detected the moment its leaf is computed); they are also used on
        // the propose path (`compute_state_with_bonds`) to feed
        // `hash_block_with_leaves` without rehashing.  Validation computes
        // `block_hash` via `Validate::block_hash` which recomputes leaves
        // from the stored block body.
        let (state_hash, mergeable_chs, _block_hash_leaves) = replay_result?;

        // Convert from final to diff values and persist mergeable (number) channels for post-state hash
        let pre_state_hash = Blake2b256Hash::from_bytes_prost(start_hash);
        let post_state = state_hash.to_bytes_prost();

        // Phase 9 (G-1): surface persistence failure as a typed
        // `CasperError` instead of a finalization-task panic. A panic
        // here would crash the runtime_manager future with an
        // unhelpful "task panicked" log; the typed Result lets the
        // caller decide how to react (likely abort the proposal, not
        // the whole node).
        let save_start = std::time::Instant::now();
        let save_result = self.save_mergeable_channels(
            state_hash.clone(),
            sender.bytes,
            seq_num,
            mergeable_chs,
            &pre_state_hash,
        );
        metrics::histogram!(BLOCK_REPLAY_RUNTIME_SAVE_MERGEABLE_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
            .record(save_start.elapsed().as_secs_f64());
        save_result.map_err(|e| {
            CasperError::RuntimeError(format!("Failed to save mergeable channels: {:?}", e))
        })?;

        Ok(post_state)
    }

    // Retired by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29):
    // `replay_compute_state_envelopes` and `replay_compute_state_envelopes_with_policy`. Their
    // callers replay with `replay_compute_state`, as 3c5d4fe4c does, and
    // `proto_util::legacy_deploys` gives its terms. The comment above them named
    // `certify_offered_draft` and `replay_offered_system_continuation` as moved to
    // `direct_wallet_funding/execution/offered_block.rs`, which D.1 deletes. Restore:
    // git show 14b867d52:casper/src/rust/util/rholang/runtime_manager.rs | sed -n '1571,1650p'

    // Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.2):
    // `replay_offered_native_user_checked`, which had no caller (the v6 replay is `meter::replay`).
    // Restore:
    // git show 14b867d52:casper/src/rust/util/rholang/runtime_manager.rs | sed -n '1651,1737p'

    // Retired by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29):
    // `capture_results`, a wrapper of the exploratory dry run without a production caller. Its
    // callers were tests, which call `play_exploratory_dry_run` with the deploy's term, signer key
    // and parameters. Restore:
    // git show 14b867d52:casper/src/rust/util/rholang/runtime_manager.rs | sed -n '1739,1770p'

    pub async fn get_active_validators(
        &self,
        start_hash: &StateHash,
    ) -> Result<Vec<Validator>, CasperError> {
        if let Some(cached) = self.active_validators_cache.get(start_hash) {
            return Ok((*cached).clone());
        }

        let runtime = self.spawn_runtime().await?;
        let mut runtime_ops = RuntimeOps::new(runtime);
        let computed = runtime_ops.get_active_validators(start_hash).await?;
        self.active_validators_cache
            .insert(start_hash.clone(), Arc::new(computed.clone()));
        Ok(computed)
    }

    /// On-chain protocol fault-tolerance threshold (ppm) at `start_hash`, or
    /// `None` when the chain's genesis predates the parameter. Read once at
    /// casper construction (`hash_set_casper`) — not cached here.
    pub async fn get_fault_tolerance_threshold_ppm(
        &self,
        start_hash: &StateHash,
    ) -> Result<Option<i64>, CasperError> {
        let runtime = self.spawn_runtime().await?;
        let mut runtime_ops = RuntimeOps::new(runtime);
        runtime_ops
            .get_fault_tolerance_threshold_ppm(start_hash)
            .await
    }

    pub async fn get_genesis_resource_policy(
        &self,
        start_hash: &StateHash,
    ) -> Result<crate::rust::v6::resource_policy::ShardGenesisPolicy, CasperError> {
        let mut runtime_ops = RuntimeOps::new(self.spawn_runtime().await?);
        runtime_ops.get_genesis_resource_policy(start_hash).await
    }

    pub async fn find_genesis_resource_policy(
        &self,
        start_hash: &StateHash,
    ) -> Result<Option<crate::rust::v6::resource_policy::ShardGenesisPolicy>, CasperError> {
        let mut runtime_ops = RuntimeOps::new(self.spawn_runtime().await?);
        runtime_ops.find_genesis_resource_policy(start_hash).await
    }

    /// On-chain consensus parameters at `start_hash`, or `None` when the
    /// chain's genesis predates them. Read once at casper construction
    /// (`hash_set_casper`) — not cached here.
    pub async fn get_consensus_parameters(
        &self,
        start_hash: &StateHash,
    ) -> Result<Option<ConsensusParameters>, CasperError> {
        let runtime = self.spawn_runtime().await?;
        let mut runtime_ops = RuntimeOps::new(runtime);
        runtime_ops.get_consensus_parameters(start_hash).await
    }

    pub async fn compute_bonds(&self, hash: &StateHash) -> Result<Vec<Bond>, CasperError> {
        if let Some(cached) = self.bonds_cache.get(hash) {
            return Ok((*cached).clone());
        }

        let runtime = self.spawn_runtime().await?;
        let mut runtime_ops = RuntimeOps::new(runtime);
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the shard's
        // protocol chooses the bonds query (lane J design section 4.4, round 1 F2). It was:
        // let computed = runtime_ops.compute_bonds(hash).await?;
        let computed = runtime_ops.compute_bonds(hash, self.protocol_v6()).await?;
        self.bonds_cache
            .insert(hash.clone(), Arc::new(computed.clone()));
        Ok(computed)
    }

    /// The stake a slash can take from each validator at `hash`: its bond
    /// plus any withdrawn stake still in quarantine. Validators with none
    /// are left out.
    pub async fn slashable_stakes(
        &self,
        hash: &StateHash,
    ) -> Result<HashMap<Validator, BigInt>, CasperError> {
        let bonds = self.compute_bonds(hash).await?;
        let quarantined = self.quarantined_stakes(hash).await?;
        let mut stakes: HashMap<Validator, BigInt> = HashMap::new();
        for bond in bonds.into_iter().chain(quarantined) {
            *stakes.entry(bond.validator).or_default() += bond.stake.into_bigint();
        }
        stakes.retain(|_, stake| *stake > BigInt::from(0));
        Ok(stakes)
    }

    /// Every withdrawn validator at `hash` with the stake it still holds in
    /// quarantine, until it is paid out.
    pub async fn quarantined_stakes(&self, hash: &StateHash) -> Result<Vec<Bond>, CasperError> {
        if let Some(cached) = self.quarantined_cache.get(hash) {
            return Ok((*cached).clone());
        }
        let runtime = self.spawn_runtime().await?;
        let computed = RuntimeOps::new(runtime).compute_quarantined(hash).await?;
        self.quarantined_cache
            .insert(hash.clone(), Arc::new(computed.clone()));
        Ok(computed)
    }

    // Retired by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29):
    // `play_exploratory_deploy`, a wrapper of the exploratory dry run without a production caller
    // (the exploratory API, the token metadata check and the genesis policy read of 3c5d4fe4c
    // called it; in this tree they call `play_exploratory_dry_run`, `play_exploratory_par_strict`
    // and `find_genesis_resource_policy`). Its callers were tests, which call
    // `play_exploratory_dry_run` with the same arguments. Restore:
    // git show 14b867d52:casper/src/rust/util/rholang/runtime_manager.rs | sed -n '1873,1908p'

    pub async fn get_data(&self, hash: StateHash, channel: &Par) -> Result<Vec<Par>, CasperError> {
        let mut runtime = self.spawn_runtime().await?;

        runtime
            .reset(&Blake2b256Hash::from_bytes_prost(&hash))
            .await?;

        let runtime_ops = RuntimeOps::new(runtime);
        let computed = runtime_ops.get_data_par(channel).await;
        Ok(computed)
    }

    pub async fn get_continuation(
        &self,
        hash: StateHash,
        channels: Vec<Par>,
    ) -> Result<Vec<(Vec<BindPattern>, Par)>, CasperError> {
        let mut runtime = self.spawn_runtime().await?;

        runtime
            .reset(&Blake2b256Hash::from_bytes_prost(&hash))
            .await?;

        let runtime_ops = RuntimeOps::new(runtime);
        let computed = runtime_ops.get_continuation_par(channels).await;
        Ok(computed)
    }

    pub fn get_history_repo(&self) -> RhoHistoryRepository { self.history_repo.clone() }

    /// Check whether a post-state root is recorded in the local rspace
    /// roots store. Used by joiner-side LFS forward-horizon sync to skip
    /// roots that have already been imported. Pure lookup — no side effects.
    pub fn has_root(&self, root: &Blake2b256Hash) -> Result<bool, CasperError> {
        self.history_repo
            .contains_root(root)
            .map_err(|e| CasperError::RuntimeError(format!("has_root lookup failed: {:?}", e)))
    }

    pub fn cached_block_index(&self, block_hash: &BlockHash) -> Option<BlockIndex> {
        self.block_index_cache
            .get(block_hash)
            .map(|cached| (*cached).clone())
    }

    /// Get or compute BlockIndex with caching
    pub fn get_or_compute_block_index<
        D: crate::rust::merging::block_index::ProcessedIndexDeploy,
    >(
        &self,
        block_hash: &BlockHash,
        block_number: i64,
        usr_processed_deploys: &[D],
        sys_processed_deploys: &Vec<ProcessedSystemDeploy>,
        pre_state_hash: &Blake2b256Hash,
        post_state_hash: &Blake2b256Hash,
        mergeable_chs: &Vec<NumberChannelsDiff>,
    ) -> Result<BlockIndex, CasperError> {
        if let Some(cached) = self.cached_block_index(block_hash) {
            metrics::gauge!(BLOCK_INDEX_CACHE_SIZE_METRIC, "source" => CASPER_METRICS_SOURCE)
                .set(self.block_index_cache.len() as f64);
            return Ok(cached);
        }

        // Cache miss - compute the BlockIndex.
        let block_index = crate::rust::merging::block_index::new(
            block_hash,
            block_number,
            usr_processed_deploys,
            sys_processed_deploys,
            pre_state_hash,
            post_state_hash,
            &self.history_repo,
            mergeable_chs,
        )?;

        self.block_index_cache
            .insert(block_hash.clone(), Arc::new(block_index.clone()));
        metrics::gauge!(BLOCK_INDEX_CACHE_SIZE_METRIC, "source" => CASPER_METRICS_SOURCE)
            .set(self.block_index_cache.len() as f64);
        Ok(block_index)
    }

    /// Remove BlockIndex from cache (used during finalization)
    pub fn remove_block_index_cache(&self, block_hash: &BlockHash) {
        self.block_index_cache.remove(block_hash);
        metrics::gauge!(BLOCK_INDEX_CACHE_SIZE_METRIC, "source" => CASPER_METRICS_SOURCE)
            .set(self.block_index_cache.len() as f64);
    }

    pub fn get_cached_parents_post_state(
        &self,
        key: &ParentsPostStateCacheKey,
    ) -> Option<ParentsPostStateCacheVal> {
        let result = self
            .parents_post_state_cache
            .get(key)
            .map(|cached| (*cached).clone());
        metrics::gauge!(PARENTS_POST_STATE_CACHE_SIZE_METRIC, "source" => CASPER_METRICS_SOURCE)
            .set(self.parents_post_state_cache.len() as f64);
        result
    }

    pub fn put_cached_parents_post_state(
        &self,
        key: ParentsPostStateCacheKey,
        value: ParentsPostStateCacheVal,
    ) {
        self.parents_post_state_cache.insert(key, Arc::new(value));
        metrics::gauge!(PARENTS_POST_STATE_CACHE_SIZE_METRIC, "source" => CASPER_METRICS_SOURCE)
            .set(self.parents_post_state_cache.len() as f64);
    }

    /**
     * Load mergeable channels from store
     */
    pub fn load_mergeable_channels(
        &self,
        state_hash_bs: &StateHash,
        creator: prost::bytes::Bytes,
        seq_num: i32,
    ) -> Result<Vec<NumberChannelsDiff>, CasperError> {
        let state_hash = Blake2b256Hash::from_bytes_prost(state_hash_bs);
        let mergeable_key = MergeableKey {
            state_hash: StateHashSerde(state_hash.to_bytes_prost()),
            creator: creator.clone(),
            seq_num,
        };

        let get_key =
            bincode::serialize(&mergeable_key).expect("Failed to serialize mergeable key");

        let res = self.mergeable_store.get_one(&get_key)?;

        match res {
            Some(res) => {
                let res_map = res
                    .into_iter()
                    .map(|x| {
                        x.channels
                            .into_iter()
                            .map(|y| (y.hash, (y.diff, y.merge_type)))
                            .collect::<BTreeMap<_, _>>()
                    })
                    .collect::<Vec<_>>();
                Ok(res_map)
            }
            None => {
                let msg = format!(
                    "Missing mergeable entry for state {} (creator={}, seq={})",
                    state_hash.bytes().encode_hex::<String>(),
                    creator.encode_hex::<String>(),
                    seq_num
                );
                tracing::error!(state_hash = %state_hash.bytes().encode_hex::<String>(), creator = %creator.encode_hex::<String>(), seq_num, "mergeable entry missing for block");
                Err(CasperError::KvStoreError(KvStoreError::KeyNotFound(msg)))
            }
        }
    }

    /// Build the mergeable-store key bytes for a block.
    pub fn mergeable_key_bytes_for_block(
        block: &models::rust::casper::protocol::casper_message::BlockMessage,
    ) -> Result<Vec<u8>, CasperError> {
        let key = MergeableKey {
            state_hash: StateHashSerde(block.body.state.post_state_hash.clone()),
            creator: block.sender.clone(),
            seq_num: block.seq_num,
        };
        bincode::serialize(&key)
            .map_err(|e| CasperError::KvStoreError(KvStoreError::SerializationError(e.to_string())))
    }

    /// Look up a block's mergeable-channels entry and return its over-the-wire
    /// byte form. Returns `(key_bytes, Some(value_bytes))` if present,
    /// `(key_bytes, None)` if absent. Re-serializes via bincode at the typed
    /// store boundary so the wire format is independent of LMDB's internal
    /// encoding.
    pub fn get_mergeable_entry_bytes(
        &self,
        block: &models::rust::casper::protocol::casper_message::BlockMessage,
    ) -> Result<(Vec<u8>, Option<Vec<u8>>), CasperError> {
        let key_bytes = Self::mergeable_key_bytes_for_block(block)?;
        let value: Option<Vec<DeployMergeableData>> = self.mergeable_store.get_one(&key_bytes)?;
        let value_bytes = value
            .map(|v| bincode::serialize(&v))
            .transpose()
            .map_err(|e| {
                CasperError::KvStoreError(KvStoreError::SerializationError(e.to_string()))
            })?;
        Ok((key_bytes, value_bytes))
    }

    /// True iff this node already holds the mergeable-channels entry for `block`.
    /// Its presence is a byproduct of whether this node executed/replayed the
    /// block: a block imported via LFS without replay — or rejected locally and
    /// never replayed — lacks it, while the multi-parent merge requires it for
    /// every scope block. Without a recompute that makes merge validity node-local.
    pub fn has_mergeable_entry(
        &self,
        block: &models::rust::casper::protocol::casper_message::BlockMessage,
    ) -> Result<bool, CasperError> {
        let key = Self::mergeable_key_bytes_for_block(block)?;
        let value: Option<Vec<DeployMergeableData>> = self.mergeable_store.get_one(&key)?;
        Ok(value.is_some())
    }

    /// Materialize the mergeable-channels entry for `block` by replaying it,
    /// unless already present. The mergeable diffs are a deterministic function
    /// of the block's content, so a full replay reconstructs exactly the entry
    /// the proposer stored — making mergeable presence a function of consensus
    /// data on every node rather than of local execution history.
    ///
    /// `invalid_blocks` MUST be the block's own invalid-block set (the set its
    /// original validation used); otherwise the replay computes a different
    /// post-state and the entry would be stored under the wrong key.
    pub async fn ensure_mergeable_entry(
        &self,
        block: &models::rust::casper::protocol::casper_message::BlockMessage,
        invalid_blocks: HashMap<BlockHash, Validator>,
        // Retired by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
        // adopted policy, which only the retired envelope replay read. It was:
        // git show 14b867d52:casper/src/rust/util/rholang/runtime_manager.rs | sed -n '2130,2132p'
    ) -> Result<(), CasperError> {
        if self.has_mergeable_entry(block)? {
            return Ok(());
        }

        let block_data = BlockData::from_block(block);
        let is_genesis = block.header.parents_hash_list.is_empty();
        // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
        // recompute replays with `replay_compute_state`, as 3c5d4fe4c does; an offered entry
        // returns the refusal of the retired envelope replay. It was:
        // git show 14b867d52:casper/src/rust/util/rholang/runtime_manager.rs | sed -n '2140,2166p'
        let computed_post_state = self
            .replay_compute_state(
                &block.body.state.pre_state_hash,
                crate::rust::util::proto_util::legacy_deploys(block.body.deploys.clone())?,
                block.body.system_deploys.clone(),
                &block_data,
                Some(invalid_blocks),
                is_genesis,
            )
            .await?;

        // The entry is keyed by post-state, so a replay that reproduces a
        // different one stores it where nobody looks. Name that case: it is a
        // replay-determinism failure, not a storage failure, and the two need
        // very different responses.
        if computed_post_state != block.body.state.post_state_hash {
            return Err(CasperError::RuntimeError(format!(
                "recompute for block {} (seq={}) produced post-state {} but the block declares {}; \
                 the mergeable entry was stored under the computed key",
                hex::encode(&block.block_hash),
                block.seq_num,
                hex::encode(&computed_post_state),
                hex::encode(&block.body.state.post_state_hash),
            )));
        }

        // Fail closed: the full-replay path persists the entry. If it is still
        // absent the merge would diverge across nodes, so surface it.
        if !self.has_mergeable_entry(block)? {
            return Err(CasperError::RuntimeError(format!(
                "mergeable entry still absent after recompute for block {} (seq={})",
                hex::encode(&block.block_hash),
                block.seq_num,
            )));
        }

        Ok(())
    }

    /// Delete mergeable channels entry keyed by (post-state-hash, creator, seq-num).
    /// Returns `true` if the entry existed prior to deletion.
    pub fn delete_mergeable_channels(
        &self,
        state_hash_bs: &StateHash,
        creator: prost::bytes::Bytes,
        seq_num: i32,
    ) -> Result<bool, CasperError> {
        let mergeable_key = MergeableKey {
            state_hash: StateHashSerde(state_hash_bs.clone()),
            creator,
            seq_num,
        };
        let encoded_key =
            bincode::serialize(&mergeable_key).expect("Failed to serialize mergeable key");
        let existed = self.mergeable_store.contains_key(encoded_key.clone())?;
        if existed {
            self.mergeable_store.delete(vec![encoded_key])?;
        }
        Ok(existed)
    }

    /**
     * Converts final mergeable (number) channel values and save to mergeable store.
     *
     * Tuple (postStateHash, creator, seqNum) is used as a key, preStateHash is used to
     * read initial value to get the difference.
     */
    fn save_mergeable_channels(
        &self,
        post_state_hash: Blake2b256Hash,
        creator: prost::bytes::Bytes,
        seq_num: i32,
        channels_data: Vec<NumberChannelsEndVal>,
        // Used to calculate value difference from final values
        pre_state_hash: &Blake2b256Hash,
    ) -> Result<(), CasperError> {
        // Calculate difference values from final values on number channels
        let diffs = self.convert_number_channels_to_diff(channels_data, pre_state_hash)?;

        // Convert to storage types
        let deploy_channels = diffs
            .into_iter()
            .map(|data| {
                let channels: Vec<NumberChannel> = data
                    .into_iter()
                    .map(|(hash, (diff, merge_type))| NumberChannel {
                        hash,
                        diff,
                        merge_type,
                    })
                    .collect::<Vec<_>>();

                DeployMergeableData { channels }
            })
            .collect();

        // Key is composed from post-state hash and block creator with seq number
        let mergeable_key = MergeableKey {
            state_hash: StateHashSerde(post_state_hash.to_bytes_prost()),
            creator,
            seq_num,
        };

        let key_encoded = bincode::serialize(&mergeable_key).map_err(|e| {
            CasperError::KvStoreError(KvStoreError::SerializationError(e.to_string()))
        })?;

        // Save to mergeable channels store
        self.mergeable_store.put_one(key_encoded, deploy_channels)?;

        Ok(())
    }

    // Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1):
    // `save_mergeable_channels_metered`, whose callers (the offered play and offered_block.rs)
    // retire. Restore:
    // git show 14b867d52:casper/src/rust/util/rholang/runtime_manager.rs | sed -n '2270,2358p'

    /**
     * Converts number channels final values to difference values. Excludes channels without an initial value.
     *
     * @param channelsData Final values
     * @param preStateHash Inital state
     * @return Map with values as difference on number channel
     */
    pub fn convert_number_channels_to_diff(
        &self,
        channels_data: Vec<NumberChannelsEndVal>,
        // Used to calculate value difference from final values
        pre_state_hash: &Blake2b256Hash,
    ) -> Result<Vec<NumberChannelsDiff>, CasperError> {
        let history_repo = self.history_repo.clone();
        let reader = history_repo
            .get_history_reader(pre_state_hash)
            .map_err(|e| {
                CasperError::RuntimeError(format!(
                    "Failed to get history reader for pre-state hash: {:?}",
                    e
                ))
            })?;

        // Build a one-shot base-value map to avoid repeatedly creating history readers per key.
        let unique_channels = channels_data
            .iter()
            .flat_map(|m| m.keys().cloned())
            .collect::<std::collections::BTreeSet<_>>();
        let mut initial_values: BTreeMap<Blake2b256Hash, BigInt> = BTreeMap::new();
        for ch in unique_channels {
            let data = reader.get_data(&ch).map_err(|e| {
                CasperError::RuntimeError(format!(
                    "Error getting data for channel {:?}: {:?}",
                    ch, e
                ))
            })?;
            if data.len() > 1 {
                return Err(CasperError::RuntimeError(format!(
                    "Expected at most one value for number channel {:?}, found {}",
                    ch,
                    data.len()
                )));
            }
            // None = channel doesn't exist (legitimate; start from 0). Some-but-non-numeric
            // is an invariant violation (channel-type stability is a contract-level
            // guarantee — interior nodes always numeric, leaves always Map). Treat as
            // hard failure so the merge is rejected rather than silently substituting 0.
            let value = match data.first() {
                None => BigInt::default(),
                Some(datum) => match RholangMergingLogic::try_get_number_with_rnd(&datum.a) {
                    Some((n, _)) => n,
                    None => {
                        return Err(CasperError::RuntimeError(format!(
                            "Pre-state value for number channel {:?} is non-numeric; \
                             channel-type invariant violated",
                            ch,
                        )));
                    }
                },
            };
            initial_values.insert(ch, value);
        }

        // Calculate difference values from final values on number channels. The diff is
        // the wrapping group inverse (see calculate_num_channel_diff): it faithfully
        // recovers each deploy's intended delta even when execution overflowed. Over-large
        // deltas are rejected downstream at merge (combine checked_add / apply checked_add).
        Ok(RholangMergingLogic::calculate_num_channel_diff(
            channels_data,
            move |ch| initial_values.get(ch).cloned(),
        ))
    }

    /**
     * This is a hard-coded value for `emptyStateHash` which is calculated by
     * [[coop.rchain.casper.rholang.RuntimeOps.emptyStateHash]].
     * Because of the value is actually the same all
     * the time. For some situations, we can just use the value directly for better performance.
     */
    pub fn empty_state_hash_fixed() -> StateHash {
        // Updated 2026-07-04 for the versioned registry FIP: Step 2 wires
        // VersionedRegistry.rho into genesis, adding one more contract to
        // the initial installed set and re-encoding the bootstrap
        // registry's continuations. Coordinated upgrade required.
        // (Prior update: 2026-04-29 by Phase 9 of where-clauses-and-match-guards.)
        hex::decode("b38db9a0203b6b9cf5987024f325b83da33be5c1b820b3f86fd979578f2985d5")
            .unwrap()
            .into()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_with_space_config(
        rspace: RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>,
        replay_rspace: ReplayRSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>,
        history_repo: RhoHistoryRepository,
        mergeable_store: MergeableStore,
        mergeable_tags: std::sync::Arc<
            std::collections::HashMap<
                Par,
                rspace_plus_plus::rspace::merger::merging_logic::MergeType,
            >,
        >,
        external_services: ExternalServices,
        exploratory_deploy_config: ExploratoryDeployConfig,
        replay_lock: Arc<ReplayLock>,
    ) -> RuntimeManager {
        let replay_cache_size = Self::max_replay_cache_entries();

        RuntimeManager {
            space: rspace,
            replay_space: replay_rspace,
            history_repo,
            mergeable_store,
            mergeable_tags,
            block_index_cache: Arc::new(BoundedCache::new(Self::MAX_BLOCK_INDEX_CACHE_ENTRIES)),
            active_validators_cache: Arc::new(BoundedCache::new(
                Self::MAX_ACTIVE_VALIDATORS_CACHE_ENTRIES,
            )),
            bonds_cache: Arc::new(BoundedCache::new(Self::MAX_BONDS_CACHE_ENTRIES)),
            quarantined_cache: Arc::new(BoundedCache::new(Self::MAX_BONDS_CACHE_ENTRIES)),
            parents_post_state_cache: Arc::new(BoundedCache::new(
                Self::MAX_PARENTS_POST_STATE_CACHE_ENTRIES,
            )),
            replay_cache: (replay_cache_size > 0).then(|| {
                Arc::new(InMemoryReplayCache::with_limits(
                    replay_cache_size,
                    Self::max_replay_cache_bytes(),
                ))
            }),
            replay_lock,
            exploratory_deploy_semaphore: Arc::new(Semaphore::new(
                exploratory_deploy_config.max_concurrent,
            )),
            exploratory_deploy_phlo_limit: exploratory_deploy_config.phlo_limit,
            exploratory_deploy_execution_timeout: exploratory_deploy_config.execution_timeout,
            external_services,
            protocol_v6: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            // Retired by the ca-canary merge of 2026-11-28 (D.3; review decision Q2): the offered
            // budget recorder. Restore:
            // git show 14b867d52:casper/src/rust/util/rholang/runtime_manager.rs | sed -n '2496,2497p'
            fs_snapshot_writer: Arc::new(tokio::sync::RwLock::new(None)),
            snapshot_merkle_roots: Arc::new(tokio::sync::RwLock::new(
                std::collections::HashMap::new(),
            )),
            payload_store: Arc::new(tokio::sync::RwLock::new(None)),
            consensus_static_roots: Arc::new(tokio::sync::RwLock::new(Vec::new())),
            root_registry:
                rholang::rust::interpreter::io::path::identity::RootIdentityRegistry::new(),
            shared_lock_registry: rholang::rust::interpreter::io::lock::SharedLockRegistry::new(),
        }
    }

    pub fn create_with_store(
        store: RSpaceStore,
        mergeable_store: MergeableStore,
        mergeable_tags: std::sync::Arc<
            std::collections::HashMap<
                Par,
                rspace_plus_plus::rspace::merger::merging_logic::MergeType,
            >,
        >,
        external_services: ExternalServices,
    ) -> RuntimeManager {
        let (rt_manager, _) =
            Self::create_with_history(store, mergeable_store, mergeable_tags, external_services);
        rt_manager
    }

    /// Test-only entry point: supplies `ExploratoryDeployConfig::for_tests()`.
    /// Production construction goes through `create_with_history_config` with
    /// the operator's configuration.
    pub fn create_with_history(
        store: RSpaceStore,
        mergeable_store: MergeableStore,
        mergeable_tags: std::sync::Arc<
            std::collections::HashMap<
                Par,
                rspace_plus_plus::rspace::merger::merging_logic::MergeType,
            >,
        >,
        external_services: ExternalServices,
    ) -> (RuntimeManager, RhoHistoryRepository) {
        Self::create_with_history_config(
            store,
            mergeable_store,
            mergeable_tags,
            external_services,
            ExploratoryDeployConfig::for_tests(),
            Arc::new(ReplayLock::new()),
        )
    }

    pub fn create_with_history_config(
        store: RSpaceStore,
        mergeable_store: MergeableStore,
        mergeable_tags: std::sync::Arc<
            std::collections::HashMap<
                Par,
                rspace_plus_plus::rspace::merger::merging_logic::MergeType,
            >,
        >,
        external_services: ExternalServices,
        exploratory_deploy_config: ExploratoryDeployConfig,
        replay_lock: Arc<ReplayLock>,
    ) -> (RuntimeManager, RhoHistoryRepository) {
        let (rspace, replay_rspace) =
            RSpace::create_with_replay(store, Arc::new(Box::new(Matcher)))
                .expect("Failed to create RSpaceWithReplay");

        let history_repo = rspace.get_history_repository();

        let runtime_manager = RuntimeManager::create_with_space_config(
            rspace,
            replay_rspace,
            history_repo.clone(),
            mergeable_store,
            mergeable_tags,
            external_services,
            exploratory_deploy_config,
            replay_lock,
        );

        (runtime_manager, history_repo)
    }

    /**
     * Creates connection to [[MergeableStore]] database.
     *
     * Mergeable (number) channels store is used in [[RuntimeManager]] implementation.
     * This function provides default instantiation.
     */
    pub async fn mergeable_store(
        kvm: &mut dyn KeyValueStoreManager,
    ) -> Result<MergeableStore, KvStoreError> {
        let store = kvm.store("mergeable-channel-cache".to_string()).await?;

        Ok(KeyValueTypedStoreImpl::new(store))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use tokio::sync::Semaphore;

    use super::{ExploratoryDeployConfig, ReplayLock, RuntimeManager, REPLAY_LOCK_PERMITS};

    #[test]
    fn exploratory_deploy_config_rejects_non_positive_values() {
        assert!(ExploratoryDeployConfig::new(0, 5_000_000, Duration::from_secs(15)).is_err());
        assert!(ExploratoryDeployConfig::new(1, 0, Duration::from_secs(15)).is_err());
        assert!(ExploratoryDeployConfig::new(1, -1, Duration::from_secs(15)).is_err());
        assert!(ExploratoryDeployConfig::new(1, 5_000_000, Duration::ZERO).is_err());

        let valid =
            ExploratoryDeployConfig::new(2, 42, Duration::from_millis(500)).expect("valid config");
        assert_eq!(valid.max_concurrent, 2);
        assert_eq!(valid.phlo_limit, 42);
        assert_eq!(valid.execution_timeout, Duration::from_millis(500));
    }

    #[test]
    fn exploratory_deploy_concurrency_derivation() {
        assert_eq!(ExploratoryDeployConfig::derive_max_concurrent(1), 2);
        assert_eq!(ExploratoryDeployConfig::derive_max_concurrent(4), 2);
        assert_eq!(ExploratoryDeployConfig::derive_max_concurrent(8), 6);
        assert_eq!(ExploratoryDeployConfig::derive_max_concurrent(16), 14);

        let derived = ExploratoryDeployConfig::resolve(0, 5_000_000, Duration::from_secs(15))
            .expect("the sentinel derives, never rejects");
        assert!(derived.max_concurrent >= 2);

        let explicit = ExploratoryDeployConfig::resolve(5, 5_000_000, Duration::from_secs(15))
            .expect("explicit value");
        assert_eq!(explicit.max_concurrent, 5);

        let clamped =
            ExploratoryDeployConfig::resolve(usize::MAX, 5_000_000, Duration::from_secs(15))
                .expect("an oversized explicit value clamps instead of panicking");
        assert_eq!(clamped.max_concurrent, Semaphore::MAX_PERMITS);

        assert!(
            ExploratoryDeployConfig::resolve(0, 0, Duration::from_secs(15)).is_err(),
            "the sentinel does not bypass the other range checks"
        );
    }

    #[tokio::test]
    async fn consensus_replay_has_priority_over_queued_reporting() {
        let lock = Arc::new(ReplayLock::with_permits(1));
        let first_consensus = lock.acquire_consensus().await.expect("Replay lock closed");
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();

        let reporting_lock = lock.clone();
        let reporting_tx = tx.clone();
        let reporting = tokio::spawn(async move {
            let _permit = reporting_lock
                .acquire_reporting()
                .await
                .expect("Replay lock closed");
            reporting_tx.send("reporting").expect("Receiver closed");
        });
        tokio::time::sleep(Duration::from_millis(10)).await;

        let consensus_lock = lock.clone();
        let consensus = tokio::spawn(async move {
            let _permit = consensus_lock
                .acquire_consensus()
                .await
                .expect("Replay lock closed");
            tx.send("consensus").expect("Receiver closed");
        });
        tokio::time::sleep(Duration::from_millis(10)).await;
        drop(first_consensus);

        assert_eq!(rx.recv().await, Some("consensus"));
        assert_eq!(rx.recv().await, Some("reporting"));
        consensus.await.expect("Consensus task failed");
        reporting.await.expect("Reporting task failed");
    }

    #[tokio::test]
    async fn cancelled_consensus_waiter_releases_reporting() {
        let lock = Arc::new(ReplayLock::with_permits(1));
        let reporting_permit = lock.acquire_reporting().await.expect("Replay lock closed");
        let consensus_lock = lock.clone();
        let consensus = tokio::spawn(async move { consensus_lock.acquire_consensus().await });
        tokio::time::sleep(Duration::from_millis(10)).await;
        consensus.abort();
        consensus
            .await
            .expect_err("Consensus task was not cancelled");
        drop(reporting_permit);

        let _permit = tokio::time::timeout(Duration::from_secs(1), lock.acquire_reporting())
            .await
            .expect("Reporting remained blocked")
            .expect("Replay lock closed");
    }

    #[tokio::test]
    async fn consensus_replays_run_concurrently() {
        let lock = ReplayLock::new();
        let _first = lock.acquire_consensus().await.expect("Replay lock closed");
        let _second = tokio::time::timeout(Duration::from_secs(1), lock.acquire_consensus())
            .await
            .expect("Second consensus replay waited for the first")
            .expect("Replay lock closed");
    }

    #[tokio::test]
    async fn reporting_runs_alongside_consensus_replays() {
        let lock = ReplayLock::new();
        let mut consensus = Vec::new();
        for _ in 0..REPLAY_LOCK_PERMITS - 1 {
            consensus.push(lock.acquire_consensus().await.expect("Replay lock closed"));
        }
        let _reporting = tokio::time::timeout(Duration::from_secs(1), lock.acquire_reporting())
            .await
            .expect("Reporting waited for running consensus replays")
            .expect("Replay lock closed");
    }

    #[tokio::test]
    async fn replay_permits_are_bounded() {
        let lock = ReplayLock::new();
        let mut consensus = Vec::new();
        for _ in 0..REPLAY_LOCK_PERMITS {
            consensus.push(lock.acquire_consensus().await.expect("Replay lock closed"));
        }
        assert!(
            tokio::time::timeout(Duration::from_millis(50), lock.acquire_consensus())
                .await
                .is_err(),
            "A replay ran past the permit bound"
        );
        consensus.pop();
        let _permit = tokio::time::timeout(Duration::from_secs(1), lock.acquire_consensus())
            .await
            .expect("A released permit was not reused")
            .expect("Replay lock closed");
    }

    #[tokio::test]
    async fn reporting_yields_to_waiting_consensus_when_permits_run_out() {
        let lock = Arc::new(ReplayLock::with_permits(2));
        let first = lock.acquire_consensus().await.expect("Replay lock closed");
        let second = lock.acquire_consensus().await.expect("Replay lock closed");

        let waiting_lock = lock.clone();
        let waiting = tokio::spawn(async move { waiting_lock.acquire_consensus().await });
        tokio::time::sleep(Duration::from_millis(10)).await;
        let reporting_lock = lock.clone();
        let reporting = tokio::spawn(async move { reporting_lock.acquire_reporting().await });
        tokio::time::sleep(Duration::from_millis(10)).await;

        drop(first);
        let _third = tokio::time::timeout(Duration::from_secs(1), waiting)
            .await
            .expect("Waiting consensus replay lost its turn to reporting")
            .expect("Consensus task failed")
            .expect("Replay lock closed");
        tokio::time::sleep(Duration::from_millis(10)).await;
        assert!(!reporting.is_finished());

        drop(second);
        tokio::time::timeout(Duration::from_secs(1), reporting)
            .await
            .expect("Reporting remained blocked")
            .expect("Reporting task failed")
            .expect("Replay lock closed");
    }

    #[tokio::test]
    async fn runtime_manager_clones_share_the_constructed_replay_budget() {
        use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
        use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

        let mut stores = InMemoryStoreManager::new();
        let replay_lock = Arc::new(ReplayLock::with_permits(8));
        let (manager, _) = RuntimeManager::create_with_history_config(
            stores.r_space_stores().await.unwrap(),
            RuntimeManager::mergeable_store(&mut stores).await.unwrap(),
            crate::rust::genesis::genesis::Genesis::default_mergeable_tags_arc(),
            rholang::rust::interpreter::external_services::ExternalServices::noop(),
            ExploratoryDeployConfig::for_tests(),
            replay_lock.clone(),
        );
        let runtime_clone = manager.clone();
        let reporting_lock = runtime_clone.replay_lock();
        assert!(Arc::ptr_eq(&manager.replay_lock(), &replay_lock));
        assert!(Arc::ptr_eq(&reporting_lock, &replay_lock));
        let reporting = reporting_lock.acquire_reporting().await.unwrap();
        let mut consensus = Vec::new();
        for _ in 0..7 {
            consensus.push(
                tokio::time::timeout(Duration::from_secs(1), replay_lock.acquire_consensus())
                    .await
                    .expect("The configured replay budget must be available at construction")
                    .unwrap(),
            );
        }
        assert_eq!(replay_lock.semaphore.available_permits(), 0);
        drop(reporting);
        assert_eq!(replay_lock.semaphore.available_permits(), 1);
        drop(consensus);
        assert_eq!(replay_lock.semaphore.available_permits(), 8);
    }

    #[test]
    fn exploratory_deploy_permit_is_bounded_and_released() {
        let semaphore = Arc::new(Semaphore::new(1));
        let first = RuntimeManager::try_acquire_exploratory_deploy_permit_with(semaphore.clone());
        assert!(first.is_some());

        let second = RuntimeManager::try_acquire_exploratory_deploy_permit_with(semaphore.clone());
        assert!(second.is_none());

        drop(first);

        let third = RuntimeManager::try_acquire_exploratory_deploy_permit_with(semaphore);
        assert!(third.is_some());
    }
}
