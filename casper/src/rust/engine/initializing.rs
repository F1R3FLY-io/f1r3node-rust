// See casper/src/main/scala/coop/rchain/casper/engine/Initializing.scala

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use block_storage::rust::dag::block_dag_key_value_storage::{
    BlockDagKeyValueStorage, KeyValueDagRepresentation,
};
use block_storage::rust::deploy::key_value_deploy_storage::{
    KeyValueDeployStorage, KeyValueRejectedDeployBuffer,
};
use block_storage::rust::key_value_block_store::{BodyClaims, KeyValueBlockStore};
use comm::rust::errors::CommError;
use comm::rust::peer_node::PeerNode;
use comm::rust::rp::chain_id::ChainIdCell;
use comm::rust::rp::connect::ConnectionsCell;
use comm::rust::rp::rp_conf::RPConf;
use comm::rust::transport::transport_layer::TransportLayer;
use futures::stream::StreamExt;
use models::rust::block_hash::BlockHash;
use models::rust::casper::pretty_printer::PrettyPrinter;
use models::rust::casper::protocol::casper_message::{
    ApprovedBlock, BlockMessage, BlockPrunedResponse, CasperMessage, HandoffRecordsRequest,
    HandoffRecordsResponse, StoreItemsMessage, StoreItemsPrunedResponse, StoreValuePartRequest,
};
use rspace_plus_plus::rspace::state::rspace_state_manager::RSpaceStateManager;
use shared::rust::shared::f1r3fly_event::F1r3flyEvent;
use shared::rust::shared::f1r3fly_events::F1r3flyEvents;
use shared::rust::store::key_value_store::MissingBlockContext;
use tokio::sync::{broadcast, mpsc};
use tokio::time::sleep;

use crate::rust::blocks::ingest::block_ingest::IngestHandle;
use crate::rust::casper::{CasperShardConf, MultiParentCasper};
use crate::rust::committee_handoff::CommitteeChain;
use crate::rust::engine::block_approver_protocol::GenesisInputs;
use crate::rust::engine::deferred_values::{page_request, value_part_request};
use crate::rust::engine::engine::{
    log_no_approved_block_available, publish_chain_identity, send_no_approved_block_available,
    transition_to_running, Engine,
};
use crate::rust::engine::engine_cell::EngineCell;
use crate::rust::engine::lfs_block_requester::{self, BlockRequesterOps};
use crate::rust::engine::lfs_tuple_space_requester::{self, StatePartPath, TupleSpaceRequesterOps};
use crate::rust::errors::CasperError;
use crate::rust::estimator::Estimator;
use crate::rust::metrics_constants::{
    CASPER_INIT_APPROVED_BLOCK_RECEIVED_METRIC, CASPER_INIT_ATTEMPTS_METRIC,
    CASPER_INIT_RETRY_NO_APPROVED_BLOCK_METRIC, CASPER_INIT_TIME_TO_APPROVED_BLOCK_METRIC,
    CASPER_INIT_TIME_TO_RUNNING_METRIC, CASPER_METRICS_SOURCE,
    INIT_BLOCK_MESSAGE_QUEUE_PENDING_METRIC, INIT_TUPLE_SPACE_QUEUE_PENDING_METRIC,
};
use crate::rust::util::proto_util;
use crate::rust::util::rholang::runtime_manager::RuntimeManager;
use crate::rust::validate::Validate;
use crate::rust::validator_identity::ValidatorIdentity;

const BLOCK_PRUNED_CHANNEL_CAPACITY: usize = 256;
/// One page is asked for at a time; room for a few stray ones besides.
const HANDOFF_RECORDS_CHANNEL_CAPACITY: usize = 4;
/// How long a joiner waits for each page of handoff records.
const HANDOFF_RECORDS_TIMEOUT: Duration = Duration::from_secs(10);

const APPROVED_BLOCK_RETRY_INTERVAL: Duration = Duration::from_secs(10);

/// The minimum local height at which the startup horizon probe is still
/// within peers' retained window. The probe resumes from stored state only
/// when the node's latest block clears every window a peer enforces.
///
/// Body window: `floor - (max_parent_depth + depth_buffer + deploy_lifespan)`
/// when block-body GC is on, `floor - (max_parent_depth + depth_buffer)`
/// otherwise. Matches `mergeable_channels_gc::job::start_pass`.
///
/// State window (issue #1304): `floor - (max_parent_depth + depth_buffer)`
/// when history pruning is on. History pruning does not hold back for a
/// stopped validator the way #1057 made block-store GC do, so with pruning
/// on this window is the binding one — citation depth, never deepened by
/// `deploy_lifespan`. Resuming from state below this height produces blocks
/// whose pre-state the peers have swept, which panicked their replay (see
/// `create_event_log_index` fix in the same issue).
///
/// Citation depth is `<=` body depth, so picking citation depth when
/// pruning is on gives the larger required height — the stricter of the
/// two windows.
///
/// Saturating math: when `max_parent_depth` is `i32::MAX` (unlimited), the
/// result goes very negative and the probe becomes inert, as every real
/// local height satisfies it. Verified in TLA+ (BelowHorizonRecovery) and
/// in unit tests below (#1059, #1304).
pub(crate) fn horizon_required_height(
    peer_floor: i64,
    max_parent_depth: i32,
    depth_buffer: i32,
    deploy_lifespan: i64,
    enable_block_store_gc: bool,
    enable_history_pruning: bool,
) -> i64 {
    let citation_depth: i64 = i64::from(max_parent_depth).saturating_add(i64::from(depth_buffer));
    let depth = if enable_history_pruning {
        citation_depth
    } else if enable_block_store_gc {
        citation_depth.saturating_add(deploy_lifespan)
    } else {
        citation_depth
    };
    peer_floor.saturating_sub(depth)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HorizonVerdict {
    pub peer_floor: i64,
    pub our_latest: i64,
    pub required: i64,
}

impl HorizonVerdict {
    pub fn is_within(&self) -> bool { self.our_latest >= self.required }
}

/// The highest block number among the latest messages this node holds.
pub fn latest_message_height(dag: &KeyValueDagRepresentation) -> Result<i64, CasperError> {
    let mut highest = 0;
    for hash in dag.latest_message_hashes().values() {
        if let Some(meta) = dag.lookup(hash)? {
            highest = highest.max(meta.block_number);
        }
    }
    Ok(highest)
}

/// Judges a peer's finalized floor: the window below it is what the peer's
/// block-store GC and history pruning retain.
pub fn horizon_verdict(
    dag: &KeyValueDagRepresentation,
    shard: &CasperShardConf,
    peer_floor: i64,
) -> Result<HorizonVerdict, CasperError> {
    Ok(HorizonVerdict {
        peer_floor,
        our_latest: latest_message_height(dag)?,
        required: horizon_required_height(
            peer_floor,
            shard.max_parent_depth,
            shard.mergeable_channels_gc_depth_buffer,
            shard.deploy_lifespan,
            shard.enable_block_store_gc,
            shard.enable_history_pruning,
        ),
    })
}

fn install_slot<V>(slot: &Arc<Mutex<Option<V>>>, value: V, name: &str) -> Result<(), CasperError> {
    let mut guard = slot
        .lock()
        .map_err(|_| CasperError::RuntimeError(format!("Failed to acquire {} lock", name)))?;
    *guard = Some(value);
    Ok(())
}

/// Scala equivalent: `class Initializing[F[_]](...) extends Engine[F]`
///
/// Initializing engine makes sure node receives Approved State and transitions to Running after
pub struct Initializing<T: TransportLayer + Send + Sync + Clone + 'static> {
    transport_layer: T,
    rp_conf_ask: RPConf,
    connections_cell: ConnectionsCell,
    last_approved_block: Arc<Mutex<Option<ApprovedBlock>>>,
    block_store: KeyValueBlockStore,
    block_dag_storage: BlockDagKeyValueStorage,
    deploy_storage: KeyValueDeployStorage,
    rejected_deploy_buffer: Arc<Mutex<KeyValueRejectedDeployBuffer>>,
    rspace_state_manager: RSpaceStateManager,
    ingest: IngestHandle,
    casper_shard_conf: CasperShardConf,
    validator_id: Option<ValidatorIdentity>,
    signing_record: Option<Arc<crate::rust::signing_record::SigningRecord>>,
    the_init: Arc<
        dyn Fn() -> Pin<Box<dyn Future<Output = Result<(), CasperError>> + Send>> + Send + Sync,
    >,
    block_message_rx: Arc<Mutex<Option<mpsc::Receiver<BlockMessage>>>>,
    tuple_space_rx: Arc<Mutex<Option<mpsc::Receiver<StoreItemsMessage>>>>,
    // Senders to enqueue messages from `handle` (producer side)
    pub block_message_tx: Arc<Mutex<Option<mpsc::Sender<BlockMessage>>>>,
    pub tuple_space_tx: Arc<Mutex<Option<mpsc::Sender<StoreItemsMessage>>>>,
    block_message_queue_pending: Arc<AtomicUsize>,
    tuple_space_queue_pending: Arc<AtomicUsize>,
    pruned_replies: broadcast::Sender<StoreItemsPrunedResponse>,
    trim_state: bool,
    disable_state_exporter: bool,

    // TEMP: flag for single call for process approved block (Scala: `val startRequester = Ref.unsafe(true)`)
    start_requester: Arc<Mutex<bool>>,
    init_started_at: Arc<Mutex<Option<Instant>>>,
    no_approved_block_retries: Arc<Mutex<u64>>,
    approved_block_retry_spawned: Arc<std::sync::atomic::AtomicBool>,
    approved_block_retry_cancelled: Arc<std::sync::atomic::AtomicBool>,
    /// Restore attempts that got an approved block and failed to use it. Kept
    /// apart from `no_approved_block_retries`, which counts waiting for a peer
    /// to have an answer at all: these are bounded, that one is not.
    restore_retries: Arc<Mutex<RestoreRetries>>,
    /// Event publisher for F1r3fly events
    event_publisher: F1r3flyEvents,

    engine_cell: Arc<EngineCell>,
    runtime_manager: Arc<RuntimeManager>,
    estimator: Arc<Mutex<Option<Estimator>>>,
    /// Shared reference to heartbeat signal for triggering immediate wake on deploy
    heartbeat_signal_ref: crate::rust::heartbeat_signal::HeartbeatSignalRef,
    /// Handed through to Running: routes incoming `StoreItemsMessage`s to the
    /// runtime state requester once this node is past its restore.
    state_items_tx: Option<mpsc::Sender<StoreItemsMessage>>,
    block_pruned_tx: Arc<Mutex<Option<mpsc::Sender<BlockPrunedResponse>>>>,
    block_pruned_rx: Arc<Mutex<Option<mpsc::Receiver<BlockPrunedResponse>>>>,
    /// Pages of handoff records, with the peer that sent each, for the one
    /// fetch at a time that holds the receiver.
    handoff_records_tx: mpsc::Sender<(PeerNode, HandoffRecordsResponse)>,
    handoff_records_rx: Arc<tokio::sync::Mutex<mpsc::Receiver<(PeerNode, HandoffRecordsResponse)>>>,
    /// Observer / validator's own stored approved block at launch. Present on
    /// resume with on-disk data; `None` on a fresh join. When present, the
    /// first ApprovedBlock response from peers triggers the startup horizon
    /// probe (`on_approved_block` short-circuit): if local DAG height is
    /// within the peer-reported window, this node skips LFS and transitions
    /// directly to Running using the stored block as its anchor; if below,
    /// it falls through to the usual `request_approved_state` LFS flow
    /// (#1059).
    stored_approved_block: Arc<Mutex<Option<ApprovedBlock>>>,
    /// The inputs genesis is built from, when this node's configuration holds
    /// them: a node launched with its shard checks genesis against them.
    genesis_inputs: Option<GenesisInputs>,
    genesis_asked_at: Mutex<Option<Instant>>,
    /// The genesis block this node awaits, with where to hand it over.
    awaited_genesis: Mutex<Option<(BlockHash, tokio::sync::oneshot::Sender<BlockMessage>)>>,
    /// The shard's fault-tolerance threshold and epoch length, read from its
    /// genesis once.
    shard_rules: tokio::sync::Mutex<Option<(crate::rust::safety::clique_oracle::FtThreshold, i32)>>,
}

/// Cache each restored block's own committed floor and frontier, so the first
/// blocks above the anchor inherit them instead of re-deriving finality from
/// history the restore does not hold. Every validator checked these values
/// when it accepted the block, and the block hash commits them.
///
/// A pair naming a block the restore did not download is left out: it would
/// turn every walk that reads it into a demand for a block nothing fetches.
pub fn cache_committed_floors(
    dag: &block_storage::rust::dag::block_dag_key_value_storage::KeyValueDagRepresentation,
    block_store: &KeyValueBlockStore,
    restored: impl IntoIterator<Item = BlockHash>,
) -> Result<usize, CasperError> {
    let mut written = 0usize;
    for hash in restored {
        let Some(floor) = block_store
            .get(&hash)?
            .and_then(|block| block.body.state.floor)
        else {
            continue;
        };
        if dag.get_cached_floor(&hash)?.is_some()
            || !dag.contains(&floor.floor_hash)?
            || !dag.contains(&floor.frontier_hash)?
        {
            continue;
        }
        dag.put_cached_floor(hash.clone(), floor.floor_hash)?;
        dag.put_cached_frontier(hash, floor.frontier_hash)?;
        written += 1;
    }
    Ok(written)
}

/// Whether a validator restoring `anchor` must recover through its peers
/// before it signs. A restore drops the key's blocks above the anchor, so it
/// must when its signing record names no block of the anchor's chain. A
/// restore of genesis drops none the shard has finalized: it is how every
/// validator of a new shard starts, and its own blocks that peers hold reach
/// it while it catches up.
fn restore_needs_recovery(
    anchor: &BlockMessage,
    signing_record: Option<&crate::rust::signing_record::SigningRecord>,
) -> bool {
    if anchor.header.parents_hash_list.is_empty() {
        return false;
    }
    signing_record.is_some_and(|record| record.last_signed_on(&anchor.header.chain_id).is_none())
}

/// Whether `block` belongs to the chain whose genesis is `genesis`.
fn on_chain(block: &BlockMessage, genesis: &BlockHash) -> bool {
    if block.header.parents_hash_list.is_empty() {
        block.block_hash == *genesis
    } else {
        block.header.chain_id == *genesis
    }
}

/// The lowest height above which the restore holds EVERY block it will ever
/// need — the only claim the carrier index may make. Walks down from the top
/// while heights are contiguous, so a shipped genesis sitting at 0 behind the
/// restore gap is not mistaken for the bottom of held history.
///
/// Never below `accept_bound - 1`. A block's number exceeds its parents', so
/// every in-cone block one row under the bound has all its children at or above
/// it; those are accepted, and an accepted block requests all of its parents.
/// One row lower that breaks: a block whose only children were saved but never
/// accepted is never requested, so a deep secondary parent can fill the row
/// without the rest of it being reachable.
fn contiguous_coverage_start(
    height_map: &BTreeMap<i64, HashSet<BlockHash>>,
    accept_bound: i64,
) -> Option<i64> {
    let mut heights = height_map.keys().rev();
    let mut lowest = *heights.next()?;
    for height in heights {
        if *height != lowest - 1 {
            break;
        }
        lowest = *height;
    }
    Some(lowest.max(accept_bound - 1))
}

/// Land the genesis block a restore downloaded as this node's genesis, and
/// publish its hash as this node's chain identity.
///
/// The block was requested by `genesis`, this node's own genesis hash, and
/// must re-hash to it. The restore does this before its replay and before it
/// creates Casper, so a failure stops it before its expensive steps.
fn land_genesis(
    block_dag_storage: &BlockDagKeyValueStorage,
    block_store: &KeyValueBlockStore,
    genesis: &BlockHash,
    chain_id: &ChainIdCell,
) -> Result<(), CasperError> {
    let block = block_store.get(genesis)?.ok_or_else(|| {
        CasperError::RuntimeError(
            "The restore did not download the genesis block: the peer has pruned its body. \
             This node cannot follow the chain without it. Use a peer that still holds the \
             genesis block."
                .to_string(),
        )
    })?;
    if proto_util::hash_block(&block) != *genesis {
        return Err(CasperError::RuntimeError(
            "The downloaded genesis block does not hash to this node's genesis hash".to_string(),
        ));
    }
    block_dag_storage.record_genesis_hash(genesis.clone())?;
    block_dag_storage.insert(
        &block,
        block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Approved,
    )?;
    publish_chain_identity(Ok(Some(genesis.clone())), chain_id)
}

/// Land a restored chain in the DAG: genesis, then the blocks the restore
/// downloaded (`height_map`, covering from `min_height`), oldest first, the
/// anchor approved at its height. Each block lands after its sender's chain
/// below it, so telling two of a sender's blocks apart can walk down to where
/// they meet, and a sender's later block takes its latest-message slot.
///
/// Genesis goes first because the block where a bond takes effect names the
/// newcomer before any block cites it, and a newcomer that has not signed
/// gets the genesis hash as its latest message: every node seeds the slot
/// with that one value, so the hash must be known before that block lands.
pub fn land_restored_chain(
    block_dag_storage: &BlockDagKeyValueStorage,
    block_store: &KeyValueBlockStore,
    genesis: &BlockHash,
    chain_id: &ChainIdCell,
    anchor: &BlockMessage,
    min_height: i64,
    height_map: &BTreeMap<i64, HashSet<BlockHash>>,
) -> Result<(), CasperError> {
    use block_storage::rust::dag::block_dag_key_value_storage::InsertMode;

    land_genesis(block_dag_storage, block_store, genesis, chain_id)?;
    tracing::info!("Adding blocks for approved state to DAG.");
    let anchor_number = anchor.body.state.block_number;
    let mut anchor_landed = false;
    let mut inserted = 0usize;
    for hash in blocks_for_dag(height_map) {
        if hash == anchor.block_hash {
            continue;
        }
        let block = block_store.get(&hash)?.ok_or_else(|| {
            CasperError::BlockNotHeld(
                hash.clone(),
                MissingBlockContext::new("restored block body"),
            )
        })?;
        if !anchor_landed && block.body.state.block_number > anchor_number {
            block_dag_storage.insert(anchor, InsertMode::Approved)?;
            anchor_landed = true;
        }
        tracing::info!(
            "Adding {}.",
            PrettyPrinter::build_string(CasperMessage::BlockMessage(block.clone()), true)
        );
        block_dag_storage.insert(&block, InsertMode::Normal)?;
        inserted += 1;
    }
    if !anchor_landed {
        block_dag_storage.insert(anchor, InsertMode::Approved)?;
    }

    // What the horizon walk will actually see. The requester's `finished`
    // count is not this number — it counts downloads, and anything the
    // height map dropped never reaches the DAG. `min_height` is the
    // requester's bound, reported because the DAG now reaches below it.
    let lowest_height = height_map.keys().next().copied();
    let coverage_from = contiguous_coverage_start(height_map, min_height);
    if let Some(lowest_held) = coverage_from {
        block_dag_storage.record_carrier_coverage_from(lowest_held)?;
    }

    // Issue #1134. Any block the node held below `min_height` is now
    // unreachable from the restored DAG: pre-restore cruft from before this
    // join, or data left by a prior LFS whose anchor this restore has
    // superseded. Without a floor, GC's ancestor walk cannot cross the gap
    // to prove those blocks are moved past, so bodies leak indefinitely.
    // The floor is strict: `min_height` itself is part of the restore
    // coverage; only strictly-below blocks are admitted to collection.
    // `advance_restore_floor` is monotonic, so a fresh LFS at or below
    // genesis is a no-op. `try_gc_store` is None on in-memory fixtures
    // that have no transactional storage — GC is unreachable there anyway.
    if let Some(gc) = block_dag_storage.try_gc_store() {
        gc.advance_restore_floor(min_height.saturating_sub(1))?;
    }

    tracing::info!(
        inserted,
        min_height,
        lowest_height,
        coverage_from,
        "Blocks for approved state added to DAG."
    );
    Ok(())
}

/// A restore failure that every retry repeats.
///
/// The chain identity and the network identifier stay fixed while the process
/// runs. A restore that failed on one of them fails the same way again, so a
/// retry only repeats the download.
fn is_permanent_restore_failure(err: &CasperError) -> bool {
    matches!(
        err,
        CasperError::CommError(CommError::WrongChainId(..) | CommError::WrongNetwork(..))
    )
}

#[derive(Default)]
struct RestoreRetries {
    failures: u64,
    highest_pruned_checkpoint: Option<i64>,
}

impl<T: TransportLayer + Send + Sync + Clone> Initializing<T> {
    /// Scala equivalent: Constructor for `Initializing` class
    #[allow(clippy::too_many_arguments)]
    // NOTE: Parameter types adapted to match GenesisValidator changes
    // based on discussion with Steven for TestFixture compatibility
    pub fn new(
        transport_layer: T,
        rp_conf_ask: RPConf,
        connections_cell: ConnectionsCell,
        last_approved_block: Arc<Mutex<Option<ApprovedBlock>>>,
        block_store: KeyValueBlockStore,
        block_dag_storage: BlockDagKeyValueStorage,
        deploy_storage: KeyValueDeployStorage,
        rejected_deploy_buffer: Arc<Mutex<KeyValueRejectedDeployBuffer>>,
        rspace_state_manager: RSpaceStateManager,
        ingest: IngestHandle,
        casper_shard_conf: CasperShardConf,
        validator_id: Option<ValidatorIdentity>,
        signing_record: Option<Arc<crate::rust::signing_record::SigningRecord>>,
        the_init: Arc<
            dyn Fn() -> Pin<Box<dyn Future<Output = Result<(), CasperError>> + Send>> + Send + Sync,
        >,
        block_message_tx: mpsc::Sender<BlockMessage>,
        block_message_rx: mpsc::Receiver<BlockMessage>,
        tuple_space_tx: mpsc::Sender<StoreItemsMessage>,
        tuple_space_rx: mpsc::Receiver<StoreItemsMessage>,
        trim_state: bool,
        disable_state_exporter: bool,
        event_publisher: F1r3flyEvents,
        engine_cell: Arc<EngineCell>,
        runtime_manager: Arc<RuntimeManager>,
        estimator: Estimator,
        heartbeat_signal_ref: crate::rust::heartbeat_signal::HeartbeatSignalRef,
        state_items_tx: Option<mpsc::Sender<StoreItemsMessage>>,
        stored_approved_block: Option<ApprovedBlock>,
        genesis_inputs: Option<GenesisInputs>,
    ) -> Self {
        let (block_pruned_tx, block_pruned_rx) =
            mpsc::channel::<BlockPrunedResponse>(BLOCK_PRUNED_CHANNEL_CAPACITY);
        let (handoff_records_tx, handoff_records_rx) =
            mpsc::channel(HANDOFF_RECORDS_CHANNEL_CAPACITY);
        let state = Self {
            transport_layer,
            rp_conf_ask,
            connections_cell,
            last_approved_block,
            block_store,
            block_dag_storage,
            deploy_storage,
            rejected_deploy_buffer,
            rspace_state_manager,
            ingest,
            casper_shard_conf,
            validator_id,
            signing_record,
            the_init,
            block_message_rx: Arc::new(Mutex::new(Some(block_message_rx))),
            tuple_space_rx: Arc::new(Mutex::new(Some(tuple_space_rx))),
            block_message_tx: Arc::new(Mutex::new(Some(block_message_tx))),
            tuple_space_tx: Arc::new(Mutex::new(Some(tuple_space_tx))),
            block_message_queue_pending: Arc::new(AtomicUsize::new(0)),
            tuple_space_queue_pending: Arc::new(AtomicUsize::new(0)),
            pruned_replies: broadcast::channel(
                crate::rust::engine::lfs_horizon_requester::MAX_IN_FLIGHT_REQUESTS,
            )
            .0,
            trim_state,
            disable_state_exporter,
            start_requester: Arc::new(Mutex::new(true)),
            init_started_at: Arc::new(Mutex::new(None)),
            no_approved_block_retries: Arc::new(Mutex::new(0)),
            approved_block_retry_spawned: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            approved_block_retry_cancelled: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            restore_retries: Arc::new(Mutex::new(RestoreRetries::default())),
            event_publisher,
            engine_cell,
            runtime_manager,
            estimator: Arc::new(Mutex::new(Some(estimator))),
            heartbeat_signal_ref,
            state_items_tx,
            block_pruned_tx: Arc::new(Mutex::new(Some(block_pruned_tx))),
            block_pruned_rx: Arc::new(Mutex::new(Some(block_pruned_rx))),
            handoff_records_tx,
            handoff_records_rx: Arc::new(tokio::sync::Mutex::new(handoff_records_rx)),
            stored_approved_block: Arc::new(Mutex::new(stored_approved_block)),
            genesis_inputs,
            genesis_asked_at: Mutex::new(None),
            awaited_genesis: Mutex::new(None),
            shard_rules: tokio::sync::Mutex::new(None),
        };
        metrics::gauge!(
            INIT_BLOCK_MESSAGE_QUEUE_PENDING_METRIC,
            "source" => CASPER_METRICS_SOURCE
        )
        .set(0.0);
        metrics::gauge!(
            INIT_TUPLE_SPACE_QUEUE_PENDING_METRIC,
            "source" => CASPER_METRICS_SOURCE
        )
        .set(0.0);
        state
    }

    fn spawn_approved_block_retry(&self)
    where T: 'static {
        use std::sync::atomic::Ordering;
        if self
            .approved_block_retry_spawned
            .swap(true, Ordering::AcqRel)
        {
            return;
        }
        let transport = self.transport_layer.clone();
        let rp_conf = self.rp_conf_ask.clone();
        let trim_state = self.trim_state;
        let start_requester = self.start_requester.clone();
        let cancelled = self.approved_block_retry_cancelled.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(APPROVED_BLOCK_RETRY_INTERVAL).await;
                if cancelled.load(Ordering::Acquire) {
                    return;
                }
                let waiting = match start_requester.lock() {
                    Ok(guard) => *guard,
                    Err(_) => return,
                };
                if !waiting {
                    continue;
                }
                tracing::info!(
                    "Re-sending ApprovedBlockRequest: still waiting for a valid approved block"
                );
                if let Err(err) = transport
                    .request_approved_block(&rp_conf, Some(trim_state))
                    .await
                {
                    tracing::warn!(
                        error = %err,
                        "ApprovedBlockRequest retry failed; will try again on the next tick"
                    );
                }
            }
        });
    }

    fn update_init_queue_metrics(&self) {
        metrics::gauge!(
            INIT_BLOCK_MESSAGE_QUEUE_PENDING_METRIC,
            "source" => CASPER_METRICS_SOURCE
        )
        .set(self.block_message_queue_pending.load(Ordering::Relaxed) as f64);
        metrics::gauge!(
            INIT_TUPLE_SPACE_QUEUE_PENDING_METRIC,
            "source" => CASPER_METRICS_SOURCE
        )
        .set(self.tuple_space_queue_pending.load(Ordering::Relaxed) as f64);
    }
}

impl<T: TransportLayer + Send + Sync + Clone> Drop for Initializing<T> {
    fn drop(&mut self) {
        self.approved_block_retry_cancelled
            .store(true, std::sync::atomic::Ordering::Release);
    }
}

#[async_trait]
impl<T: TransportLayer + Send + Sync + Clone + 'static> Engine for Initializing<T> {
    async fn init(&self) -> Result<(), CasperError> {
        metrics::counter!(
            CASPER_INIT_ATTEMPTS_METRIC,
            "source" => CASPER_METRICS_SOURCE
        )
        .increment(1);
        {
            let mut started_at = self.init_started_at.lock().map_err(|_| {
                CasperError::RuntimeError("Failed to acquire init_started_at lock".to_string())
            })?;
            if started_at.is_none() {
                *started_at = Some(Instant::now());
            }
        }
        (self.the_init)().await?;
        // Proactively request ApprovedBlock on init to handle the race condition where
        // the ApprovedBlock was broadcast while this node was still in GenesisValidator state
        // (verifying the UnapprovedBlock). Without this, the node could get stuck forever
        // waiting for an ApprovedBlock that was already sent and dropped.
        let first_send = self
            .transport_layer
            .request_approved_block(&self.rp_conf_ask, Some(self.trim_state))
            .await
            .map_err(CasperError::CommError);
        self.spawn_approved_block_retry();
        first_send
    }

    async fn handle(&self, peer: PeerNode, msg: CasperMessage) -> Result<(), CasperError> {
        match msg {
            CasperMessage::ApprovedBlock(approved_block) => {
                self.on_approved_block(peer, approved_block).await
            }
            CasperMessage::ApprovedBlockRequest(approved_block_request) => {
                send_no_approved_block_available(
                    &self.rp_conf_ask,
                    &self.transport_layer,
                    &approved_block_request.identifier,
                    peer,
                )
                .await
            }
            CasperMessage::NoApprovedBlockAvailable(no_approved_block_available) => {
                let retry_count = {
                    let mut retries = self.no_approved_block_retries.lock().map_err(|_| {
                        CasperError::RuntimeError(
                            "Failed to acquire no_approved_block_retries lock".to_string(),
                        )
                    })?;
                    *retries += 1;
                    *retries
                };
                metrics::counter!(
                    CASPER_INIT_RETRY_NO_APPROVED_BLOCK_METRIC,
                    "source" => CASPER_METRICS_SOURCE
                )
                .increment(1);
                log_no_approved_block_available(&no_approved_block_available.node_identifier);
                tracing::info!(
                    retry_count = retry_count,
                    "Retrying approved block request after NoApprovedBlockAvailable"
                );
                const APPROVED_BLOCK_RETRY_DELAY: Duration = Duration::from_secs(10);
                sleep(APPROVED_BLOCK_RETRY_DELAY).await;
                self.transport_layer
                    .request_approved_block(&self.rp_conf_ask, Some(self.trim_state))
                    .await
                    .map_err(CasperError::CommError)
            }
            CasperMessage::StoreItemsPrunedResponse(reply) => {
                if self.rp_conf_ask.bootstrap.as_ref() == Some(&peer) {
                    let _ = self.pruned_replies.send(reply);
                }
                Ok(())
            }
            CasperMessage::StoreItemsMessage(store_items_message) => {
                // Tuple-space restore is bootstrap-only: every StoreItemsMessageRequest goes
                // out through send_to_bootstrap, and with no bootstrap on_approved_block never
                // starts a restore. `peer` is the node id the message declares, so this filter
                // only narrows the input. Chunk validation is what rejects bad data.
                if self.rp_conf_ask.bootstrap.as_ref() != Some(&peer) {
                    tracing::warn!(
                        "Dropping StoreItemsMessage from {}: state chunks are requested only from the bootstrap.",
                        peer
                    );
                    return Ok(());
                }
                tracing::info!(
                    "Received {} from {}.",
                    store_items_message.clone().pretty(),
                    peer
                );
                // Enqueue into tuple space channel for requester stream
                let sender = self.tuple_space_tx.lock().unwrap().as_ref().cloned();
                if let Some(tx) = sender {
                    match tx.send(store_items_message).await {
                        Ok(()) => {
                            let _ = self.tuple_space_queue_pending.fetch_update(
                                Ordering::AcqRel,
                                Ordering::Acquire,
                                |curr| Some(curr + 1),
                            );
                            self.update_init_queue_metrics();
                        }
                        Err(e) => {
                            tracing::warn!(
                                "Failed to enqueue StoreItemsMessage into tuple_space channel: {:?}",
                                e
                            );
                        }
                    }
                } else {
                    tracing::warn!(
                        "tuple_space_tx sender is None; tuple space channel not available (message not enqueued)"
                    );
                }
                Ok(())
            }
            CasperMessage::BlockMessage(block_message) => {
                tracing::info!(
                    "BlockMessage received {} from {}.",
                    PrettyPrinter::build_string_block_message(&block_message, true),
                    peer
                );
                let awaited = {
                    let mut slot = self.awaited_genesis.lock().map_err(|_| {
                        CasperError::RuntimeError(
                            "Failed to acquire awaited_genesis lock".to_string(),
                        )
                    })?;
                    match slot.take() {
                        Some((hash, to)) if hash == block_message.block_hash => Some(to),
                        other => {
                            *slot = other;
                            None
                        }
                    }
                };
                if let Some(to) = awaited {
                    let _ = to.send(block_message);
                    return Ok(());
                }
                // Enqueue into block message channel for requester stream
                let sender = self.block_message_tx.lock().unwrap().as_ref().cloned();
                if let Some(tx) = sender {
                    match tx.send(block_message).await {
                        Ok(()) => {
                            let _ = self.block_message_queue_pending.fetch_update(
                                Ordering::AcqRel,
                                Ordering::Acquire,
                                |curr| Some(curr + 1),
                            );
                            self.update_init_queue_metrics();
                        }
                        Err(_) => {
                            tracing::debug!(
                                "Dropping BlockMessage from {}: the LFS block requester is no longer running",
                                peer
                            );
                        }
                    }
                } else {
                    tracing::warn!(
                        "block_message_tx sender is None; block message channel not available (message not enqueued)"
                    );
                }
                Ok(())
            }
            CasperMessage::BlockPrunedResponse(resp) => {
                if self.rp_conf_ask.bootstrap.as_ref() != Some(&peer) {
                    tracing::debug!(
                        "Ignoring BlockPrunedResponse from {}: only the bootstrap's answer counts.",
                        peer
                    );
                    return Ok(());
                }
                if let Some(genesis) = self.rp_conf_ask.chain_id.get() {
                    if (resp.block_height == 0) != (resp.hash == *genesis) {
                        tracing::warn!(
                            block = %PrettyPrinter::build_string_bytes(&resp.hash),
                            height = resp.block_height,
                            "BlockPrunedResponse disagrees with this node's genesis hash; ignoring it"
                        );
                        return Ok(());
                    }
                }
                let sender = self.block_pruned_tx.lock().unwrap().as_ref().cloned();
                if let Some(tx) = sender {
                    if tx.try_send(resp).is_err() {
                        tracing::debug!(
                            "pruned-block channel full or closed; the next request round asks again"
                        );
                    }
                }
                Ok(())
            }
            CasperMessage::HandoffRecordsResponse(page) => {
                if self
                    .handoff_records_tx
                    .try_send((peer.clone(), page))
                    .is_err()
                {
                    tracing::debug!(
                        "Dropping handoff records from {}: more pages wait than a fetch asked for",
                        peer
                    );
                }
                Ok(())
            }
            _ => {
                // **Scala equivalent**: `case _ => ().pure`
                Ok(())
            }
        }
    }

    /// Scala equivalent: Engine trait - Initializing doesn't have casper yet, so withCasper returns default
    /// In Scala: `def withCasper[A](f: MultiParentCasper[F] => F[A], default: F[A]): F[A] = default`
    fn with_casper(&self) -> Option<Arc<dyn MultiParentCasper + Send + Sync>> { None }
}

impl<T: TransportLayer + Send + Sync + Clone> Initializing<T> {
    /// This node's genesis hash: the one its configuration pins, or the one
    /// its own stored chain records. A node holding both must hold one value.
    fn expected_genesis(&self) -> Result<Option<BlockHash>, CasperError> {
        let pinned = self.rp_conf_ask.chain_id.get().cloned();
        let stored = self.block_dag_storage.genesis_hash()?;
        match (pinned, stored) {
            (Some(pinned), Some(stored)) if pinned != stored => {
                Err(CasperError::RuntimeError(format!(
                    "this node's pinned genesis hash {} differs from the genesis its stored \
                     chain records, {}",
                    PrettyPrinter::build_string_bytes(&pinned),
                    PrettyPrinter::build_string_bytes(&stored)
                )))
            }
            (pinned, stored) => Ok(pinned.or(stored)),
        }
    }

    /// Pins this node's genesis hash from its genesis inputs while it knows
    /// none: a genesis block that is what its inputs build is its genesis. A
    /// later block does not show its genesis, so the node asks the bootstrap
    /// for the block the bootstrap started from. Once pinned, a node that
    /// restores the latest state asks again, as the shard may have moved past
    /// genesis. Returns whether `approved_block` is still to be judged.
    async fn learn_genesis(&self, approved_block: &ApprovedBlock) -> Result<bool, CasperError> {
        let Some(inputs) = self.genesis_inputs.as_ref() else {
            return Ok(true);
        };
        if !matches!(self.expected_genesis(), Ok(None)) {
            return Ok(true);
        }
        let block = &approved_block.candidate.block;
        if !block.header.parents_hash_list.is_empty() {
            // A bootstrap that itself started from a later block answers
            // with one again, so the ask goes out at the retry cadence.
            let due = {
                let mut last = self.genesis_asked_at.lock().map_err(|_| {
                    CasperError::RuntimeError("Failed to acquire genesis_asked_at lock".to_string())
                })?;
                let due = last.is_none_or(|at| at.elapsed() >= APPROVED_BLOCK_RETRY_INTERVAL);
                if due {
                    *last = Some(Instant::now());
                }
                due
            };
            if due {
                tracing::info!(
                    "This node knows no genesis hash yet; asking the bootstrap for the block it \
                     started from, to check it against this node's genesis inputs."
                );
                self.transport_layer
                    .request_approved_block(&self.rp_conf_ask, Some(false))
                    .await
                    .map_err(CasperError::CommError)?;
            }
            return Ok(false);
        }
        if let Err(reason) = inputs
            .builds(
                &self.runtime_manager,
                block,
                &self.casper_shard_conf.shard_name,
            )
            .await
        {
            tracing::info!(
                "Refusing genesis {}: it is not the genesis this node's genesis inputs build. {}",
                PrettyPrinter::build_string_bytes(&block.block_hash),
                reason
            );
            return Ok(false);
        }
        self.rp_conf_ask
            .chain_id
            .set_once(block.block_hash.clone())
            .map_err(CasperError::CommError)?;
        tracing::info!(
            "Genesis {} is the one this node's genesis inputs build; it is this node's chain.",
            PrettyPrinter::build_string_bytes(&block.block_hash)
        );
        if !self.trim_state {
            return Ok(true);
        }
        self.transport_layer
            .request_approved_block(&self.rp_conf_ask, Some(true))
            .await
            .map_err(CasperError::CommError)?;
        Ok(false)
    }

    /// The shard's fault-tolerance threshold and epoch length, read from the
    /// state of the genesis this node pins. They are fixed in the PoS contract
    /// at genesis, so a joiner checks anchors and handoff records with the
    /// shard's own values, whatever its configuration says. The genesis block
    /// comes from the block store or, asked by its hash, from `sender`.
    async fn shard_rules(
        &self,
        sender: &PeerNode,
        genesis: &BlockHash,
    ) -> Result<(crate::rust::safety::clique_oracle::FtThreshold, i32), String> {
        let mut rules = self.shard_rules.lock().await;
        if let Some(known) = *rules {
            return Ok(known);
        }
        let held = self
            .block_store
            .get(genesis)
            .map_err(|e| format!("reading the genesis block failed: {e}"))?;
        let block = match held {
            Some(block) => block,
            None => {
                let (to, from) = tokio::sync::oneshot::channel();
                *self
                    .awaited_genesis
                    .lock()
                    .map_err(|_| "Failed to acquire awaited_genesis lock".to_string())? =
                    Some((genesis.clone(), to));
                self.transport_layer
                    .send_message_to_peer(
                        &self.rp_conf_ask,
                        sender,
                        Arc::new(
                            models::rust::casper::protocol::casper_message::BlockRequest {
                                hash: genesis.clone(),
                            }
                            .to_proto(),
                        ),
                    )
                    .await
                    .map_err(|e| format!("asking {sender} for the genesis block failed: {e}"))?;
                tokio::time::timeout(HANDOFF_RECORDS_TIMEOUT, from)
                    .await
                    .map_err(|_| format!("{sender} sent no genesis block in time"))?
                    .map_err(|_| "the genesis block wait closed".to_string())?
            }
        };
        if !block.header.parents_hash_list.is_empty() || proto_util::hash_block(&block) != *genesis
        {
            return Err("the genesis block received is not this node's genesis".to_string());
        }
        self.replay_genesis_block(&block)
            .await
            .map_err(|e| e.to_string())?;
        self.block_store
            .put_block_message(&block)
            .map_err(|e| format!("storing the genesis block failed: {e}"))?;
        let state = &block.body.state.post_state_hash;
        let ppm =
            crate::rust::util::token_metadata_check::read_on_chain_fault_tolerance_threshold_ppm(
                &self.runtime_manager,
                state,
            )
            .await
            .map_err(|e| format!("reading genesis's fault-tolerance threshold failed: {e}"))?;
        let parameters =
            crate::rust::util::token_metadata_check::read_on_chain_consensus_parameters(
                &self.runtime_manager,
                state,
            )
            .await
            .map_err(|e| format!("reading genesis's consensus parameters failed: {e}"))?;
        let known = (
            crate::rust::safety::clique_oracle::FtThreshold::from_ppm(ppm),
            parameters.epoch_length,
        );
        *rules = Some(known);
        Ok(known)
    }

    /// The committee `approved_block`'s proof is checked against, followed from
    /// this node's `genesis` through the handoff records `sender` sends a page
    /// at a time, up to the epoch the proof names. `None` for genesis itself,
    /// or a block with no proof, which the approved-block check refuses.
    async fn follow_handoff_records(
        &self,
        sender: &PeerNode,
        approved_block: &ApprovedBlock,
        genesis: &BlockHash,
        threshold: crate::rust::safety::clique_oracle::FtThreshold,
    ) -> Result<Option<CommitteeChain>, String> {
        let Some(proof) = approved_block.anchor_proof.as_ref() else {
            return Ok(None);
        };
        if approved_block
            .candidate
            .block
            .header
            .parents_hash_list
            .is_empty()
        {
            return Ok(None);
        }
        let mut chain = CommitteeChain::from_genesis(proof, genesis)?;
        let up_to_epoch = proof.last_record_epoch;
        if chain.epoch() >= up_to_epoch {
            return Ok(Some(chain));
        }
        let mut pages = self.handoff_records_rx.lock().await;
        while pages.try_recv().is_ok() {}
        while chain.epoch() < up_to_epoch {
            let request = HandoffRecordsRequest {
                after_epoch: chain.epoch(),
                up_to_epoch,
            };
            self.transport_layer
                .send_message_to_peer(&self.rp_conf_ask, sender, Arc::new(request.to_proto()))
                .await
                .map_err(|e| format!("asking {sender} for handoff records failed: {e}"))?;
            let page = loop {
                match tokio::time::timeout(HANDOFF_RECORDS_TIMEOUT, pages.recv()).await {
                    Ok(Some((peer, page))) if peer == *sender => break page,
                    Ok(Some(_)) => continue,
                    Ok(None) => return Err("the handoff records channel closed".to_string()),
                    Err(_) => {
                        return Err(format!(
                            "{sender} sent no handoff records after epoch {} in time",
                            chain.epoch()
                        ))
                    }
                }
            };
            if page.records.is_empty() {
                return Err(format!(
                    "{sender} has no handoff records after epoch {}, up to the epoch {up_to_epoch} \
                     it named",
                    chain.epoch()
                ));
            }
            for record in &page.records {
                chain.follow(record, threshold)?;
            }
        }
        Ok(Some(chain))
    }

    async fn on_approved_block(
        &self,
        sender: PeerNode,
        approved_block: ApprovedBlock,
    ) -> Result<(), CasperError> {
        let received_shard = approved_block.candidate.block.shard_id.clone();
        let expected_shard = self.casper_shard_conf.shard_name.clone();
        let shard_name_is_valid = received_shard == expected_shard;

        async fn handle_approved_block<T: TransportLayer + Send + Sync + Clone>(
            initializing: &Initializing<T>,
            approved_block: &ApprovedBlock,
        ) -> Result<(), CasperError> {
            let block = &approved_block.candidate.block;

            tracing::info!(
                "Valid approved block {} received. Restoring approved state.",
                PrettyPrinter::build_string(CasperMessage::BlockMessage(block.clone()), true)
            );

            initializing.request_approved_state(approved_block).await?;

            initializing
                .block_store
                .put_approved_block(approved_block)?;

            {
                let mut last_approved = initializing.last_approved_block.lock().unwrap();
                *last_approved = Some(approved_block.clone());
            }

            let _ = initializing
                .event_publisher
                .publish(F1r3flyEvent::approved_block_received(
                    PrettyPrinter::build_string_no_limit(&block.block_hash),
                ));

            tracing::info!(
                "Approved state for block {} is successfully restored.",
                PrettyPrinter::build_string(CasperMessage::BlockMessage(block.clone()), true)
            );

            Ok(())
        }

        let version_check = crate::rust::v6::resource_policy::check_protocol_version(
            approved_block.candidate.block.header.version,
        );
        if let Err(e) = &version_check {
            tracing::error!(
                "Approved block has an unsupported protocol version; refusing it before \
                state restore: {}",
                e
            );
            return Ok(());
        }
        if !self.learn_genesis(&approved_block).await? {
            return Ok(());
        }

        // Whoever sent it, the approved block is trusted only as far as it is
        // proven on the chain this node pins: genesis by the pin and the
        // ceremony's signatures, a later block by validator signatures from
        // genesis on. The download is then checked against its hash chain and
        // post-state root.
        let genesis = self.expected_genesis();
        let on_this_chain = matches!(
            &genesis,
            Ok(Some(genesis)) if on_chain(&approved_block.candidate.block, genesis)
        );
        let proven = match &genesis {
            // Genesis, or an anchor with no proof that the check refuses:
            // neither needs the shard's rules.
            Ok(Some(_))
                if approved_block
                    .candidate
                    .block
                    .header
                    .parents_hash_list
                    .is_empty()
                    || approved_block.anchor_proof.is_none() =>
            {
                Validate::approved_block(&approved_block, None)
            }
            Ok(Some(genesis)) if shard_name_is_valid && on_this_chain => {
                match self.shard_rules(&sender, genesis).await {
                    Ok((threshold, epoch_length)) => match self
                        .follow_handoff_records(&sender, &approved_block, genesis, threshold)
                        .await
                    {
                        Ok(chain) => Validate::approved_block(
                            &approved_block,
                            chain.as_ref().map(|chain| (chain, epoch_length, threshold)),
                        ),
                        Err(reason) => Err(reason),
                    },
                    Err(reason) => Err(reason),
                }
            }
            Ok(Some(_)) => Err("it is not on this node's chain or shard".to_string()),
            _ => Err("this node cannot check it without its genesis hash".to_string()),
        };
        let is_valid = shard_name_is_valid && on_this_chain && proven.is_ok();

        if is_valid {
            tracing::info!("Received approved block from {}.", sender);
        } else {
            let chain_reason = match &genesis {
                Ok(None) => Some(
                    "this node does not know its genesis hash; set casper.genesis-block-hash"
                        .to_string(),
                ),
                Err(_) => Some(
                    "this node's pinned genesis hash differs from its stored genesis".to_string(),
                ),
                Ok(Some(_)) => {
                    (!on_this_chain).then(|| "it is not on this node's chain".to_string())
                }
            };
            let reasons: Vec<String> = [
                (!shard_name_is_valid).then(|| "it is in another shard".to_string()),
                chain_reason,
                proven.err().filter(|_| on_this_chain),
            ]
            .into_iter()
            .flatten()
            .collect();
            tracing::info!(
                "Refusing approved block {} from {}: {}.",
                PrettyPrinter::build_string_bytes(&approved_block.candidate.block.block_hash),
                sender,
                reasons.join("; ")
            );
        }

        if !shard_name_is_valid {
            tracing::info!(
                "Connected to the wrong shard. Approved block received is in shard \
                '{}' but expected is '{}'. Check configuration option shard-name.",
                received_shard,
                expected_shard
            );
        }

        let start = {
            let mut requester = self.start_requester.lock().map_err(|_| {
                CasperError::RuntimeError("Failed to acquire start_requester lock".to_string())
            })?;
            match (*requester, is_valid) {
                (true, true) => {
                    *requester = false;
                    true
                }
                (true, false) => {
                    // *requester stays true (no change needed)
                    false
                }
                _ => false,
            }
        };

        if start {
            metrics::counter!(
                CASPER_INIT_APPROVED_BLOCK_RECEIVED_METRIC,
                "source" => CASPER_METRICS_SOURCE
            )
            .increment(1);
            let no_approved_block_retries =
                *self.no_approved_block_retries.lock().map_err(|_| {
                    CasperError::RuntimeError(
                        "Failed to acquire no_approved_block_retries lock".to_string(),
                    )
                })?;
            if let Some(started_at) = *self.init_started_at.lock().map_err(|_| {
                CasperError::RuntimeError("Failed to acquire init_started_at lock".to_string())
            })? {
                let elapsed = started_at.elapsed();
                metrics::histogram!(
                    CASPER_INIT_TIME_TO_APPROVED_BLOCK_METRIC,
                    "source" => CASPER_METRICS_SOURCE
                )
                .record(elapsed.as_secs_f64());
                tracing::info!(
                    retries = no_approved_block_retries,
                    elapsed_ms = elapsed.as_millis(),
                    "Approved block accepted during initialization"
                );
            }
            // #1059 startup horizon probe. Before committing to LFS, check
            // whether the on-disk approved block is within peers' current
            // body-prune window. If so, resume from the stored block and
            // skip the (expensive) state restore. Below the window, fall
            // through to the LFS path. TLA+ contract:
            // `formal/tlaplus/below_horizon_recovery`.
            let maybe_stored = self
                .stored_approved_block
                .lock()
                .map_err(|_| {
                    CasperError::RuntimeError(
                        "Failed to acquire stored_approved_block lock".to_string(),
                    )
                })?
                .take();
            if let Some(stored) = maybe_stored {
                if let Some(floor) = approved_block.candidate.block.body.state.floor.as_ref() {
                    let peer_floor = floor.floor_number;
                    if peer_floor > 0 {
                        let dag = self.block_dag_storage.get_representation()?;
                        let shard = &self.casper_shard_conf;
                        let verdict = horizon_verdict(&dag, shard, peer_floor)?;
                        if verdict.is_within() {
                            tracing::info!(
                                peer_floor,
                                our_latest_height = verdict.our_latest,
                                required_height = verdict.required,
                                max_parent_depth = shard.max_parent_depth,
                                deploy_lifespan = shard.deploy_lifespan,
                                enable_block_store_gc = shard.enable_block_store_gc,
                                enable_history_pruning = shard.enable_history_pruning,
                                "Startup horizon probe: stored state is within window. \
                                 Resuming from stored approved block; skipping LFS (#1059)."
                            );
                            let transport = self.transport_layer.clone();
                            let connections = self.connections_cell.clone();
                            let rp_conf = self.rp_conf_ask.clone();
                            let the_init = Arc::new(move || {
                                let transport = transport.clone();
                                let connections = connections.clone();
                                let rp_conf = rp_conf.clone();
                                Box::pin(async move {
                                    transport
                                        .send_fork_choice_tip_request(&connections, &rp_conf)
                                        .await?;
                                    Ok(())
                                })
                                    as Pin<Box<dyn Future<Output = Result<(), CasperError>> + Send>>
                            });
                            if let Err(err) = self
                                .create_casper_and_transition_to_running(&stored, the_init)
                                .await
                            {
                                self.recover_from_restore_failure(err).await?;
                            }
                            return Ok(());
                        }
                        tracing::warn!(
                            peer_floor,
                            our_latest_height = verdict.our_latest,
                            required_height = verdict.required,
                            max_parent_depth = shard.max_parent_depth,
                            deploy_lifespan = shard.deploy_lifespan,
                            enable_block_store_gc = shard.enable_block_store_gc,
                            enable_history_pruning = shard.enable_history_pruning,
                            "Startup horizon probe: stored state is below peers' GC horizon. \
                             Running last-finalized-state sync (#1059)."
                        );
                    }
                }
            }
            // The caller is a task the transport spawned for this message, and it
            // logs an error and drops it. Anything left unhandled here is
            // therefore lost, and the engine waits forever for a restore that
            // already failed.
            if let Err(err) = handle_approved_block(self, &approved_block).await {
                let height = proto_util::block_number(&approved_block.candidate.block);
                self.retry_restore(err, Some(height)).await?;
            }
        }
        Ok(())
    }

    /// Put the engine back where it stood before the approved block arrived, and
    /// ask for one again.
    ///
    /// Two pieces of state outlive a failed attempt and would each defeat the
    /// next one silently: `request_approved_state` TOOK the sync-channel
    /// receivers, and `on_approved_block` closed the gate that lets an approved
    /// block start a restore at all. Both are restored before re-requesting.
    ///
    /// A failure on the chain identity or the network is not retried at all:
    /// every retry repeats it (see `is_permanent_restore_failure`).
    pub async fn recover_from_restore_failure(&self, err: CasperError) -> Result<(), CasperError> {
        self.retry_restore(err, None).await
    }

    async fn retry_restore(
        &self,
        err: CasperError,
        checkpoint_height: Option<i64>,
    ) -> Result<(), CasperError> {
        const MAX_RESTORE_ATTEMPTS: u64 = 3;

        let (attempts, checkpoint_advanced) = {
            let mut retries = self.restore_retries.lock().map_err(|_| {
                CasperError::RuntimeError("Failed to acquire restore_retries lock".to_string())
            })?;
            let advanced_height = checkpoint_height.filter(|&height| {
                matches!(err, CasperError::PrunedStatePath(_))
                    && retries
                        .highest_pruned_checkpoint
                        .is_none_or(|highest| height > highest)
            });
            if let Some(height) = advanced_height {
                retries.highest_pruned_checkpoint = Some(height);
            } else {
                retries.failures += 1;
            }
            (retries.failures, advanced_height.is_some())
        };

        if checkpoint_advanced {
            tracing::info!(
                error = %err,
                ?checkpoint_height,
                "Approved checkpoint was pruned; requesting a replacement"
            );
        } else {
            tracing::error!(
                error = %err,
                attempt = attempts,
                "Approved-state restore failed; this node holds no state it can run on"
            );
        }

        if is_permanent_restore_failure(&err) {
            return Err(CasperError::RuntimeError(format!(
                "approved-state restore failed on this node's chain identity or network, which \
                 a retry cannot change; giving up: {}",
                err
            )));
        }

        if attempts >= MAX_RESTORE_ATTEMPTS {
            return Err(CasperError::RuntimeError(format!(
                "approved-state restore failed {} times, giving up; last error: {}",
                attempts, err
            )));
        }

        self.reinstall_sync_channels()?;
        {
            let mut requester = self.start_requester.lock().map_err(|_| {
                CasperError::RuntimeError("Failed to acquire start_requester lock".to_string())
            })?;
            *requester = true;
        }

        if !checkpoint_advanced {
            tracing::info!(
                attempt = attempts,
                "Re-requesting approved state after a failed restore"
            );
        }
        self.transport_layer
            .request_approved_block(&self.rp_conf_ask, Some(self.trim_state))
            .await
            .map_err(CasperError::CommError)
    }

    /// Fresh sync channels for a retry.
    ///
    /// `request_approved_state` takes each receiver out of its slot and hands it
    /// to a requester, so a second attempt finds the slots empty and fails
    /// before it starts. The pending counters go with them: they describe queues
    /// that no longer exist.
    fn reinstall_sync_channels(&self) -> Result<(), CasperError> {
        // The sizing the engine is constructed with (see `engine::transition_to_initializing`).
        const SYNC_CHANNEL_CAPACITY: usize = 50;

        let (block_tx, block_rx) = mpsc::channel::<BlockMessage>(SYNC_CHANNEL_CAPACITY);
        let (tuple_tx, tuple_rx) = mpsc::channel::<StoreItemsMessage>(SYNC_CHANNEL_CAPACITY);

        install_slot(&self.block_message_tx, block_tx, "block_message_tx")?;
        install_slot(&self.block_message_rx, block_rx, "block_message_rx")?;
        install_slot(&self.tuple_space_tx, tuple_tx, "tuple_space_tx")?;
        install_slot(&self.tuple_space_rx, tuple_rx, "tuple_space_rx")?;

        let (block_pruned_tx, block_pruned_rx) =
            mpsc::channel::<BlockPrunedResponse>(BLOCK_PRUNED_CHANNEL_CAPACITY);
        install_slot(&self.block_pruned_tx, block_pruned_tx, "block_pruned_tx")?;
        install_slot(&self.block_pruned_rx, block_pruned_rx, "block_pruned_rx")?;

        self.block_message_queue_pending.store(0, Ordering::Relaxed);
        self.tuple_space_queue_pending.store(0, Ordering::Relaxed);
        Ok(())
    }

    /// **Scala equivalent**: `def requestApprovedState(approvedBlock: ApprovedBlock): F[Unit]`
    ///
    /// This function is functionally equivalent to the Scala version, though the implementation differs
    /// due to fundamental differences between Scala fs2 streams and Rust tokio channels:
    ///
    /// Scala approach:
    /// - Uses fs2 Queue (async) for both blockMessageQueue and tupleSpaceQueue
    /// - Passes queues directly to LfsBlockRequester.stream and LfsTupleSpaceRequester.stream
    /// - fs2 handles async message passing internally
    ///
    /// Rust approach (this implementation):
    /// - block_message_queue is Arc<Mutex<VecDeque>> (sync) for thread-safe access
    /// - tuple_space_queue is mpsc::Sender (async channel sender)
    /// - For block messages: drains existing sync queue into new async channel, then uses that channel
    /// - For tuple space: uses existing sender directly
    ///
    /// The functional result is identical: both block and tuple space streams are processed
    /// concurrently, DAG is populated with final state, and system transitions to Running.
    /// The difference is in the underlying queue/channel implementation details.
    async fn request_approved_state(
        &self,
        approved_block: &ApprovedBlock,
    ) -> Result<(), CasperError> {
        // Starting minimum block height. When latest blocks are downloaded new minimum will be calculated.
        let block = &approved_block.candidate.block;
        let start_block_number = proto_util::block_number(block);
        // Compute the LFS lower bound: take the lower (= older floor) of
        // (a) deploy_lifespan window and (b) forward-horizon parent reach.
        // See `rspace_history_horizon::lfs_min_block_number` for the rule
        // and `casper/tests/util/rspace_history_horizon_test.rs` plus the
        // module's `#[cfg(test)] mod tests` for the spec.
        let unseeded_min_block_number =
            crate::rust::util::rspace_history_horizon::lfs_min_block_number(
                start_block_number,
                self.casper_shard_conf.deploy_lifespan,
                self.casper_shard_conf.max_parent_depth,
                self.casper_shard_conf.mergeable_channels_gc_depth_buffer,
            );

        // The anchor commits its floor and frontier, and a restored node needs
        // to hold both blocks to derive finality from the anchor up. Widening
        // the window here — before a single block is requested — is the only
        // chance to do it: the requester accepts a block only if its height
        // clears this bound. Genesis commits none and is its own floor.
        let min_block_number_for_deploy_lifespan = match &block.body.state.floor {
            Some(floor) => crate::rust::util::rspace_history_horizon::lfs_seeded_min_block_number(
                unseeded_min_block_number,
                floor.floor_number,
                floor.frontier_number,
            ),
            None => unseeded_min_block_number,
        };

        // How deep rspace state and the mergeable replay reach. Shallower than
        // the block floor by design — see `lfs_min_state_block_number`.
        let min_state_block_number =
            crate::rust::util::rspace_history_horizon::lfs_min_state_block_number(
                start_block_number,
                self.casper_shard_conf.max_parent_depth,
                self.casper_shard_conf.mergeable_channels_gc_depth_buffer,
            );

        tracing::info!(
            "request_approved_state: start (block {}, min_height {}, state_min_height {}, unseeded_min_height {}, floor committed {})",
            PrettyPrinter::build_string(CasperMessage::BlockMessage(block.clone()), true),
            min_block_number_for_deploy_lifespan,
            min_state_block_number,
            unseeded_min_block_number,
            block.body.state.floor.is_some()
        );

        // Use external block message receiver provided by test (equivalent to Scala blockMessageQueue)
        let response_message_rx =
            self.block_message_rx
                .lock()
                .unwrap()
                .take()
                .ok_or_else(|| {
                    CasperError::RuntimeError("Block message receiver not available".to_string())
                })?;

        let block_pruned_rx = self.block_pruned_rx.lock().unwrap().take().ok_or_else(|| {
            CasperError::RuntimeError("Pruned block receiver not available".to_string())
        })?;

        // Create block requester wrapper with needed components and stream
        let mut block_requester = BlockRequesterWrapper::new(
            &self.transport_layer,
            &self.connections_cell,
            &self.rp_conf_ask,
            self.block_store.clone(),
            Box::new(|block| self.validate_block(block)),
        );

        // Create empty queue for block requester (must be created outside tokio::join! for lifetime reasons)
        let empty_queue = VecDeque::new(); // Empty queue since we drained it above

        // Use external tuple space message receiver provided by test (equivalent to Scala tupleSpaceQueue)
        let tuple_space_rx = self.tuple_space_rx.lock().unwrap().take().ok_or_else(|| {
            CasperError::RuntimeError("Tuple space receiver not available".to_string())
        })?;
        let tuple_space_requester = TupleSpaceRequester::new(
            &self.transport_layer,
            &self.rp_conf_ask,
            &self.pruned_replies,
        );

        const LFS_REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
        const LFS_SYNC_DEADLINE: Duration = Duration::from_secs(600);
        let lfs_request_timeout = LFS_REQUEST_TIMEOUT;

        // **Scala equivalent**: Create both streams (blockRequestStream and tupleSpaceStream)
        let (block_request_stream_result, tuple_space_stream_result) = tokio::join!(
            lfs_block_requester::stream(
                approved_block,
                &empty_queue,
                response_message_rx,
                block_pruned_rx,
                self.block_message_queue_pending.clone(),
                min_block_number_for_deploy_lifespan,
                lfs_request_timeout,
                &mut block_requester,
            ),
            lfs_tuple_space_requester::stream(
                approved_block,
                tuple_space_rx,
                self.tuple_space_queue_pending.clone(),
                lfs_request_timeout,
                tuple_space_requester,
                self.rspace_state_manager.importer.clone(),
                LFS_SYNC_DEADLINE,
            )
        );

        let block_request_stream = block_request_stream_result?;
        let (tuple_space_stream, tuple_space_err) = tuple_space_stream_result?;

        // **Scala equivalent**: `blockRequestAddDagStream = blockRequestStream.last.unNoneTerminate.evalMap { st => populateDag(...) }`
        // Process block request stream and return the final state for later DAG population.
        // The stream yields `Arc<Mutex<ST<BlockHash>>>` aliases of the processor's state to
        // avoid per-block deep clones; only the terminal snapshot is cloned once here.
        let block_request_future = async move {
            let mut stream = Box::pin(block_request_stream);
            let mut last_st = None;
            while let Some(st) = stream.next().await {
                last_st = Some(st);
            }
            last_st
                .map(|arc| arc.lock().expect("LFS state mutex poisoned").clone())
                .filter(|state| state.is_finished())
                .ok_or_else(|| {
                    CasperError::StreamError("LFS block download did not finish".to_string())
                })
        };

        // **Scala equivalent**: `tupleSpaceLogStream = tupleSpaceStream ++ fs2.Stream.eval(Log[F].info(...)).drain`
        // Process tuple space stream and log completion message
        let tuple_space_future = async move {
            // Stream items are processed by the stream itself, we just consume them to completion
            let mut stream = Box::pin(tuple_space_stream);
            let mut finished = false;
            while let Some(progress) = stream.next().await {
                finished = progress.is_finished();
            }
            if let Some(e) = tuple_space_err.lock().unwrap().take() {
                return Err(e);
            }
            if !finished {
                return Err(CasperError::StreamError(
                    "LFS tuple-space finished without importing all state".to_string(),
                ));
            }
            tracing::info!("Rholang state received and saved to store.");
            Ok::<(), CasperError>(())
        };

        let (st, ()) = tokio::try_join!(block_request_future, tuple_space_future)?;
        let stored_anchor = self.block_store.get(&block.block_hash)?.ok_or_else(|| {
            CasperError::StreamError(
                "LFS block download did not store the approved anchor".to_string(),
            )
        })?;
        // Record the recovery before the restored chain is visible, so a
        // restart keeps it and no proposal goes out without it. A restore
        // while recovering keeps the recovery id its peers commit to.
        if restore_needs_recovery(block, self.signing_record.as_deref()) {
            let recovery_id = match self.block_store.get_recovery_state()? {
                Some(recorded) => recorded.recovery_id,
                None => rand::random::<[u8; 32]>().to_vec().into(),
            };
            let state = models::rust::casper::protocol::casper_message::RecoveryState {
                recovery_id,
                anchor_hash: block.block_hash.clone(),
            };
            self.block_store.put_recovery_state(&state)?;
            tracing::info!(
                target: crate::rust::recovery::LOG_TARGET,
                recovery_id = %PrettyPrinter::build_string_bytes(&state.recovery_id),
                anchor = %PrettyPrinter::build_string_bytes(&state.anchor_hash),
                "The restore left this validator's signing record without a block on the chain; \
                 it recovers before it proposes"
            );
        }
        let genesis = self.expected_genesis()?.ok_or_else(|| {
            CasperError::RuntimeError(
                "this node does not know its genesis hash; set casper.genesis-block-hash"
                    .to_string(),
            )
        })?;
        let restored: Vec<BlockHash> = st.height_map.values().flatten().cloned().collect();
        land_restored_chain(
            &self.block_dag_storage,
            &self.block_store,
            &genesis,
            &self.rp_conf_ask.chain_id,
            &stored_anchor,
            st.coverage_bound(),
            &st.height_map,
        )?;
        // After the blocks are in, never before: a cached floor naming a block
        // the DAG does not hold reads back as a missing block, not a floor.
        let cached = cache_committed_floors(
            &self.block_dag_storage.get_representation()?,
            &self.block_store,
            restored,
        )?;
        tracing::info!(cached, "Restored blocks carry their committed finality");

        // Forward-horizon rspace history sync — ship rspace state for every
        // block from `min_state_block_number` up. That floor is the parent
        // reach, NOT the block-download floor: state is only ever needed for
        // blocks that can be executed, and `validate::parents` rejects any block
        // naming a parent below the reach. See
        // `casper/src/rust/util/rspace_history_horizon.rs` for the
        // reachability calc and `casper/src/rust/engine/lfs_horizon_requester.rs`
        // for the orchestrator. Companion to the proposer-side
        // `Estimator::filterDeepParents` and the validator-side parent-depth
        // check in `validate::parents`.
        {
            let dag = self.block_dag_storage.get_representation()?;
            let horizon_roots =
                crate::rust::util::rspace_history_horizon::compute_forward_horizon_roots(
                    &dag,
                    &self.block_store,
                    &approved_block.candidate.block,
                    &self.casper_shard_conf,
                    min_state_block_number,
                )
                .map_err(CasperError::from)?;

            if !horizon_roots.is_empty() {
                // Phase 1's tuple_space_message_receiver was consumed by
                // lfs_tuple_space_requester::stream. Install a fresh
                // (tx, rx) pair on `tuple_space_tx` so handle_message_recv
                // routes incoming `StoreItemsMessage`s to the orchestrator.
                let (horizon_tx, horizon_rx) = mpsc::channel::<StoreItemsMessage>(50);
                {
                    let mut sender_slot = self.tuple_space_tx.lock().unwrap();
                    *sender_slot = Some(horizon_tx);
                }

                const HORIZON_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
                let request_timeout = HORIZON_REQUEST_TIMEOUT;
                tracing::info!(
                    "LFS forward-horizon: requesting {} ancestor rspace roots below LFB",
                    horizon_roots.len()
                );

                // Consume the streaming-parallel orchestrator the same way
                // `lfs_tuple_space_requester::stream` is consumed above:
                // drive to completion, then check the final ST.is_finished()
                // to detect incomplete sync.
                use futures::StreamExt;
                let horizon_requester = HorizonRequester::new(
                    &self.transport_layer,
                    &self.rp_conf_ask,
                    &self.pruned_replies,
                );
                let rm_for_has_root = self.runtime_manager.clone();
                let has_root: crate::rust::engine::lfs_horizon_requester::HasRootFn =
                    Arc::new(move |root| rm_for_has_root.has_root(root));
                let horizon_stream = crate::rust::engine::lfs_horizon_requester::stream(
                    horizon_roots,
                    has_root,
                    self.rspace_state_manager.importer.clone(),
                    horizon_requester,
                    horizon_rx,
                    request_timeout,
                    LFS_SYNC_DEADLINE,
                )
                .await;

                // Drop the temporary sender so subsequent StoreItemsMessages
                // (none expected once Running) don't queue indefinitely.
                let (final_horizon_state, horizon_err) = match horizon_stream {
                    Ok((stream, err_handle)) => {
                        let mut stream = Box::pin(stream);
                        let mut final_state = None;
                        while let Some(st) = stream.next().await {
                            final_state = Some(st);
                        }
                        (Ok(final_state), err_handle.lock().unwrap().take())
                    }
                    Err(e) => (Err(e), None),
                };
                {
                    let mut sender_slot = self.tuple_space_tx.lock().unwrap();
                    *sender_slot = None;
                }

                if let Some(e) = horizon_err {
                    return Err(e);
                }

                // Loud failure: cannot transition to Running without a
                // complete forward horizon. Subsequent block validation
                // would hit `UnknownRootError` and cascade-invalidate.
                match final_horizon_state? {
                    Some(st) if st.is_finished() => {}
                    Some(st) => {
                        return Err(CasperError::RuntimeError(format!(
                            "LFS forward-horizon: incomplete sync; {} chunk paths still pending (state machine has {} entries)",
                            st.len() - st.done_count(),
                            st.len(),
                        )));
                    }
                    None => {
                        return Err(CasperError::RuntimeError(
                            "LFS forward-horizon: stream produced no final state".to_string(),
                        ));
                    }
                }
            } else {
                tracing::info!(
                    "LFS forward-horizon: skipped (max_parent_depth unlimited or LFB at genesis)"
                );
            }
        }

        // Replay blocks to populate the mergeable channel cache. Needed for
        // multi-parent block validation: any block whose mergeable-channel
        // metadata predates this node's LFS sync must be replayed against the
        // stored post-state so `RuntimeManager::load_mergeable_channels`
        // succeeds during validation.
        //
        // Bounded by the state floor, not the block floor: the replay executes
        // blocks, so it must not walk below the history the horizon sync just
        // imported, and a block below the parent reach is never merged on.
        self.replay_blocks_for_mergeable_channels(approved_block, min_state_block_number)
            .await?;

        // Transition to Running state
        tracing::info!("request_approved_state: transitioning to Running");
        // LFS path: state is synced from peers, no startup propose or
        // fork-choice-tip re-ask needed. The empty init is the Scala
        // `().pure[F]` equivalent.
        let empty_init = Arc::new(|| {
            Box::pin(async { Ok(()) })
                as Pin<Box<dyn Future<Output = Result<(), CasperError>> + Send>>
        });
        self.create_casper_and_transition_to_running(approved_block, empty_init)
            .await?;
        tracing::info!("request_approved_state: transition_to_running completed");

        Ok(())
    }

    fn validate_block(&self, block: &BlockMessage) -> bool { Validate::historical_block(block) }

    /// Replay blocks in topological order to populate the mergeable channel cache.
    /// This is necessary for multi-parent block validation, which requires mergeable
    /// channel data from parent blocks to compute merged state.
    ///
    /// Before this fix, this loop replayed EVERY block from `min_block_number`
    /// to the LFB unconditionally, regardless of whether its cache entry was
    /// already present. With `disable-lfs=true` (or any join where
    /// `min_block_number` resolves to genesis), that meant single-threaded,
    /// full-history block execution gating the transition to `Running` — and
    /// since the chain tip keeps advancing while this runs, a joiner that
    /// falls far enough behind can never finish before it needs to start
    /// over, wedging permanently short of the tip (see
    /// f1r3fly-io/f1r3node-rust "observer permanent early stall" report).
    /// Skipping blocks whose entry already exists bounds the actual replay
    /// work to genuinely missing entries instead of full chain depth.
    async fn replay_blocks_for_mergeable_channels(
        &self,
        approved_block: &ApprovedBlock,
        min_block_number: i64,
    ) -> Result<(), CasperError> {
        // Bounds the replay so a stuck cold-start produces an explicit error
        // instead of an infinite hang (see issues/05-casper-cold-restart-replay-hang.md).
        // 20 minutes matches the slowest recovery window the issue itself
        // considers acceptable (49-71 finalized blocks).
        const MERGEABLE_CHANNEL_REPLAY_DEADLINE: Duration = Duration::from_secs(1200);

        match tokio::time::timeout(
            MERGEABLE_CHANNEL_REPLAY_DEADLINE,
            self.replay_blocks_for_mergeable_channels_inner(approved_block, min_block_number),
        )
        .await
        {
            Ok(result) => result,
            Err(_) => Err(CasperError::RuntimeError(format!(
                "replay_blocks_for_mergeable_channels timed out after {:?}; cold-start cannot proceed",
                MERGEABLE_CHANNEL_REPLAY_DEADLINE
            ))),
        }
    }

    async fn replay_blocks_for_mergeable_channels_inner(
        &self,
        _approved_block: &ApprovedBlock,
        min_block_number: i64,
    ) -> Result<(), CasperError> {
        tracing::info!("Replaying blocks to populate mergeable channel cache...");

        // Get DAG representation for traversal
        let dag = self.block_dag_storage.get_representation()?;

        // Get all blocks in the DAG that need replay (from minBlockNumber to LFB)
        // We process in topological order (by block number, then by hash for determinism)
        let blocks_to_replay = blocks_for_mergeable_replay(&dag, min_block_number)?;

        tracing::info!(
            "Found {} blocks in range for mergeable channel cache check.",
            blocks_to_replay.len()
        );

        let mut skipped = 0usize;
        let mut replayed = 0usize;
        for block_hash in blocks_to_replay {
            let block = self.block_store.get(&block_hash)?.ok_or_else(|| {
                CasperError::RuntimeError(format!(
                    "Block {} missing from block store during mergeable channel replay",
                    PrettyPrinter::build_string_bytes(&block_hash)
                ))
            })?;

            if self
                .runtime_manager
                .get_mergeable_entry_bytes(&block)
                .map(|(_, value)| value.is_some())
                .unwrap_or(false)
            {
                skipped += 1;
                continue;
            }

            let parents = &block.header.parents_hash_list;
            if parents.is_empty() {
                // Genesis block - replay from empty state
                self.replay_genesis_block(&block).await?;
            } else {
                self.replay_single_block(&block).await?;
            }
            replayed += 1;
        }

        tracing::info!(
            "Mergeable channel cache populated: {} already cached (skipped), {} replayed.",
            skipped,
            replayed
        );
        Ok(())
    }

    /// Replays the genesis block from empty state, which stores its state and
    /// its mergeable channel cache entry; its post-state must be the one it
    /// names.
    async fn replay_genesis_block(&self, block: &BlockMessage) -> Result<(), CasperError> {
        let block_hash = &block.block_hash;
        let block_number = proto_util::block_number(block);

        tracing::debug!(
            "Replaying genesis block #{} ({})",
            block_number,
            PrettyPrinter::build_string_bytes(block_hash)
        );

        let deploys = proto_util::deploys(block);
        let system_deploys = proto_util::system_deploys(block);
        let block_data = rholang::rust::interpreter::system_processes::BlockData::from_block(block);

        // Genesis starts from empty state
        let pre_state_hash = RuntimeManager::empty_state_hash_fixed();

        // Replay genesis - this will save mergeable channels to the store.
        // `Arc<RuntimeManager>` is interior-mutable post rspace++ rewrite, so no
        // outer Mutex / lock acquisition is required.
        let result = self
            .runtime_manager
            .replay_compute_state(
                &pre_state_hash,
                deploys,
                system_deploys,
                &block_data,
                None, // No invalid blocks for genesis
                true, // isGenesis = true
            )
            .await;

        // A replay failure or state mismatch means the mergeable channel
        // store would be silently incomplete — a consensus hazard once the
        // node is Running. Fail bootstrap loudly instead.
        let computed_post_state = result.map_err(|e| {
            CasperError::RuntimeError(format!("Genesis block replay failed: {:?}", e))
        })?;
        let expected_post_state = &block.body.state.post_state_hash;
        if computed_post_state != *expected_post_state {
            return Err(CasperError::RuntimeError(format!(
                "Genesis block replay state mismatch: computed={}, expected={}",
                PrettyPrinter::build_string_bytes(&computed_post_state),
                PrettyPrinter::build_string_bytes(expected_post_state)
            )));
        }
        tracing::debug!("Genesis block replayed successfully.");

        Ok(())
    }

    /// Replay a single block to populate its mergeable channel cache entry.
    async fn replay_single_block(&self, block: &BlockMessage) -> Result<(), CasperError> {
        let block_hash = &block.block_hash;
        let block_number = proto_util::block_number(block);
        let parents = &block.header.parents_hash_list;

        // For single-parent blocks, use parent's post-state
        // For multi-parent blocks, we need the pre-state from the block itself
        // (by the time we reach a multi-parent block, all its parents have been replayed)
        let pre_state_hash = if parents.len() == 1 {
            let parent_block = self.block_store.get(&parents[0])?.ok_or_else(|| {
                CasperError::RuntimeError(format!(
                    "Parent block {} missing from block store during mergeable channel replay",
                    PrettyPrinter::build_string_bytes(&parents[0])
                ))
            })?;
            parent_block.body.state.post_state_hash.clone()
        } else {
            // Multi-parent: use the block's recorded pre-state
            // This works because we're replaying in topological order
            proto_util::pre_state_hash(block)
        };

        let deploys = proto_util::deploys(block);
        let system_deploys = proto_util::system_deploys(block);
        let block_data = rholang::rust::interpreter::system_processes::BlockData::from_block(block);
        let is_genesis = parents.is_empty();

        let invalid_blocks_map =
            proto_util::slash_evidence_senders(proto_util::slash_evidence(block));

        tracing::debug!(
            "Replaying block #{} ({}) with {} deploys, {} parents",
            block_number,
            PrettyPrinter::build_string_bytes(block_hash),
            deploys.len(),
            parents.len()
        );

        // Replay the block - this will save mergeable channels to the store.
        // `Arc<RuntimeManager>` is interior-mutable post rspace++ rewrite, so no
        // outer Mutex / lock acquisition is required.
        let result = self
            .runtime_manager
            .replay_compute_state(
                &pre_state_hash,
                deploys,
                system_deploys,
                &block_data,
                Some(invalid_blocks_map),
                is_genesis,
            )
            .await;

        // A replay failure or state mismatch means the mergeable channel
        // store would be silently incomplete — a consensus hazard once the
        // node is Running. Fail bootstrap loudly instead.
        let computed_post_state = result.map_err(|e| {
            CasperError::RuntimeError(format!(
                "Block #{} replay failed while populating mergeable channel cache: {:?}",
                block_number, e
            ))
        })?;
        let expected_post_state = &block.body.state.post_state_hash;
        if computed_post_state != *expected_post_state {
            return Err(CasperError::RuntimeError(format!(
                "Block #{} replay state mismatch: computed={}, expected={}",
                block_number,
                PrettyPrinter::build_string_bytes(&computed_post_state),
                PrettyPrinter::build_string_bytes(expected_post_state)
            )));
        }
        tracing::debug!("Block #{} replayed successfully.", block_number);

        Ok(())
    }

    /// **Scala equivalent**: `private def createCasperAndTransitionToRunning(approvedBlock: ApprovedBlock): F[Unit]`
    ///
    /// `the_init` is the init callback the transitioned Running engine
    /// will invoke. The LFS path passes an empty init (state is already
    /// synced from peers). The #1059 within-window short-circuit path
    /// passes an init that does `send_fork_choice_tip_request` so the
    /// peers' latest tips can be fetched on resume.
    async fn create_casper_and_transition_to_running(
        &self,
        approved_block: &ApprovedBlock,
        the_init: Arc<
            dyn Fn() -> Pin<Box<dyn Future<Output = Result<(), CasperError>> + Send>> + Send + Sync,
        >,
    ) -> Result<(), CasperError> {
        let ab = approved_block.candidate.block.clone();

        // RuntimeManager is lock-free Arc<RuntimeManager>; clone the Arc.
        let runtime_manager = self.runtime_manager.clone();

        // Cloned, not taken: a failure after this point leaves the estimator for
        // the retry that `recover_from_restore_failure` starts.
        let estimator = self
            .estimator
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| CasperError::RuntimeError("Estimator not available".to_string()))?;

        // The on-chain fault-tolerance threshold is read and adopted by
        // `hash_set_casper` (the single adoption point shared by all three
        // casper constructors), so this path deliberately does NOT read it
        // again — a second read here would be a second policy site and could
        // drift from the one the running casper actually finalizes with.
        let casper_shard_conf = self.casper_shard_conf.clone();

        // Pass Arc<RuntimeManager> directly to hash_set_casper
        let casper = crate::rust::casper::hash_set_casper(
            self.ingest.clone(),
            self.event_publisher.clone(),
            runtime_manager,
            estimator,
            self.block_store.clone(),
            self.block_dag_storage.clone(),
            self.deploy_storage.clone(),
            self.rejected_deploy_buffer.clone(),
            self.validator_id.clone(),
            self.signing_record.clone(),
            casper_shard_conf,
            ab,
            self.heartbeat_signal_ref.clone(),
        )
        .await?;

        tracing::info!(
            "create_casper_and_transition_to_running: MultiParentCasper instance created"
        );

        // **Scala equivalent**: `transitionToRunning[F](...)`
        tracing::info!("create_casper_and_transition_to_running: calling transition_to_running");

        // The spawn_periodic_tick calls below need `Arc<T>`; the
        // `Initializing` struct stores `T` directly (same shape as
        // `transition_to_running`'s existing transport-layer
        // conversion a few lines down).  Build the Arc once and
        // reuse for both tick spawns.
        let transport_for_ticks = Arc::new(self.transport_layer.clone());

        // Phase 7b-1: build the snapshot chunk-fetch context if
        // this node has an `fs_snapshot_writer`.  The joiner-side
        // path through `Initializing` is where snapshot sync is
        // actually consequential — this is the engine that
        // observes a new finalized horizon and needs to fetch
        // snapshot chunks for state reconstruction.  Returns
        // `None` on observer / unconfigured deployments.  When
        // `Some`, spawn the periodic tick loop that drives
        // outbound snapshot-chunk requests.  The `JoinHandle` is
        // intentionally dropped — the task lives for the engine's
        // lifetime.
        let snapshot_chunk_ctx = {
            let ctx = crate::rust::engine::snapshot_chunk_sync::build_snapshot_chunk_context(
                &self.runtime_manager,
            )
            .await;
            if let Some(ref ctx) = ctx {
                let _tick_handle = crate::rust::engine::snapshot_chunk_sync::spawn_periodic_tick(
                    Arc::clone(&ctx.sync_driver),
                    Arc::clone(&transport_for_ticks),
                    self.rp_conf_ask.clone(),
                    self.connections_cell.clone(),
                );
            }
            ctx
        };

        // Phase 7b-2: build the WAL payload-fetch context from
        // the shared `RuntimeManager.payload_store` slot.  Spawn
        // the periodic tick loop and attach its stop handle to
        // the context.  See
        // [`WalPayloadContext::from_runtime_manager`] for the
        // production vs. test-harness fallback discipline.
        let wal_payload_ctx = {
            let mut ctx = crate::rust::engine::running::WalPayloadContext::from_runtime_manager(
                &self.runtime_manager,
            )
            .await;
            let tick = crate::rust::engine::wal_payload_sync::spawn_periodic_tick(
                Arc::clone(&ctx.sync_driver),
                Arc::clone(&transport_for_ticks),
                self.rp_conf_ask.clone(),
                self.connections_cell.clone(),
            );
            ctx.tick_stop = Some(tick.stop);
            // JoinHandle intentionally dropped: the task either
            // lives for the process lifetime or exits cleanly when
            // `tick_stop.stop()` fires.
            drop(tick.join_handle);
            Some(ctx)
        };

        // Phase 7b-2 boot wire-in: install a completion sink on
        // the snapshot chunk driver + spawn the subscriber that
        // decodes each completed snapshot and drives the WAL
        // payload fetch + applier (slice 5.130).  Mirror of the
        // wire-in at `casper_launch`.  Joiner-side significance:
        // `Initializing` is where snapshot sync is actually
        // consequential (new finalized horizon → fetch chunks),
        // so this is the engine the apply subscriber matters
        // most on.
        if let (Some(snap_ctx), Some(wal_ctx)) =
            (snapshot_chunk_ctx.as_ref(), wal_payload_ctx.as_ref())
        {
            let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<
                crate::rust::engine::snapshot_chunk_sync::SnapshotCompletion,
            >();
            snap_ctx.sync_driver.install_completion_sink(tx);
            // Share the manager's `RootIdentityRegistry` into the
            // subscriber via `.clone()` — the two-layer indirection
            // means Clone shares the outer slot, so any post-spawn
            // `register(logical, root)` on the manager is visible
            // through this handle.  `allowed_roots` reads the shared
            // `RuntimeManager.consensus_static_roots` slot (slice
            // 5.134) populated at boot by
            // `node::rust::runtime::setup::register_consensus_bundle_roots`.
            let registry = self.runtime_manager.root_registry.clone();
            let allowed_roots = self.runtime_manager.consensus_static_roots().await;
            let _subscriber_handle =
                crate::rust::engine::wal_apply_boot::spawn_boot_apply_subscriber(
                    rx,
                    Arc::clone(&wal_ctx.sync_driver),
                    snap_ctx.snapshot_dir.clone(),
                    registry,
                    allowed_roots,
                    Some(Arc::clone(&wal_ctx.payload_lookup)),
                );
            // JoinHandle intentionally dropped — subscriber exits
            // naturally when the completion-sink sender is dropped.
        }

        transition_to_running(
            self.ingest.clone(),
            Arc::new(casper),
            approved_block.clone(),
            the_init,
            self.disable_state_exporter,
            Arc::new(self.transport_layer.clone()),
            self.rp_conf_ask.clone(),
            snapshot_chunk_ctx,
            wal_payload_ctx,
            &self.engine_cell,
            &self.event_publisher,
            self.state_items_tx.clone(),
        )
        .await?;

        self.approved_block_retry_cancelled
            .store(true, std::sync::atomic::Ordering::Release);

        if let Some(started_at) = *self.init_started_at.lock().map_err(|_| {
            CasperError::RuntimeError("Failed to acquire init_started_at lock".to_string())
        })? {
            let elapsed = started_at.elapsed();
            metrics::histogram!(
                CASPER_INIT_TIME_TO_RUNNING_METRIC,
                "source" => CASPER_METRICS_SOURCE
            )
            .record(elapsed.as_secs_f64());
        }

        tracing::info!(
            "create_casper_and_transition_to_running: transition_to_running completed successfully"
        );

        self.transport_layer
            .send_fork_choice_tip_request(&self.connections_cell, &self.rp_conf_ask)
            .await
            .map_err(CasperError::CommError)?;
        if let Some(casper) = self.engine_cell.get().await.with_casper() {
            if let Some(intent) = casper.recovery_intent()? {
                tracing::info!(
                    "Asking peers for the last block of this validator they hold; it does not \
                     propose before they answer."
                );
                crate::rust::engine::running::send_recovery_intent(
                    &self.transport_layer,
                    &self.connections_cell,
                    &self.rp_conf_ask,
                    intent,
                )
                .await?;
            }
        }

        Ok(())
    }
}

/// **Scala equivalent**: Engine trait implementation
// Remove the following block:
// impl<T: TransportLayer + Send + Sync> Engine for Initializing<T> { ... }

// Implement BlockRequesterOps trait for the wrapper struct
#[async_trait]
impl<T: TransportLayer + Send + Sync> BlockRequesterOps for BlockRequesterWrapper<'_, T> {
    async fn request_for_block(&self, block_hash: &BlockHash) -> Result<(), CasperError> {
        self.transport_layer
            .broadcast_request_for_block(self.connections_cell, self.rp_conf_ask, block_hash)
            .await?;
        Ok(())
    }

    fn contains_block(&self, block_hash: &BlockHash) -> Result<bool, CasperError> {
        Ok(self.claims.claim_stored(block_hash)?)
    }

    fn get_block_from_store(&self, block_hash: &BlockHash) -> BlockMessage {
        self.block_store.get_unsafe(block_hash)
    }

    fn put_block_to_store(
        &mut self,
        block_hash: BlockHash,
        block: &BlockMessage,
    ) -> Result<(), CasperError> {
        Ok(self.claims.put(block_hash, block)?)
    }

    fn validate_block(&self, block: &BlockMessage) -> bool { (self.validate_block_fn)(block) }
}

/// Wrapper struct for block request operations
pub struct BlockRequesterWrapper<'a, T: TransportLayer> {
    transport_layer: &'a T,
    connections_cell: &'a ConnectionsCell,
    rp_conf_ask: &'a RPConf,
    block_store: KeyValueBlockStore,
    /// Every body the restore counts as downloaded stays on disk until the
    /// restore ends: block ingest and block-store GC delete bodies the DAG
    /// does not hold yet.
    claims: BodyClaims,
    validate_block_fn: Box<dyn Fn(&BlockMessage) -> bool + Send + Sync + 'a>,
}

impl<'a, T: TransportLayer> BlockRequesterWrapper<'a, T> {
    pub fn new(
        transport_layer: &'a T,
        connections_cell: &'a ConnectionsCell,
        rp_conf_ask: &'a RPConf,
        block_store: KeyValueBlockStore,
        validate_block_fn: Box<dyn Fn(&BlockMessage) -> bool + Send + Sync + 'a>,
    ) -> Self {
        Self {
            transport_layer,
            connections_cell,
            rp_conf_ask,
            claims: block_store.claims(),
            block_store,
            validate_block_fn,
        }
    }
}

/// Wrapper struct for tuple space request operations
pub struct TupleSpaceRequester<'a, T: TransportLayer> {
    transport_layer: &'a T,
    rp_conf_ask: &'a RPConf,
    pruned_replies: &'a broadcast::Sender<StoreItemsPrunedResponse>,
}

impl<'a, T: TransportLayer> TupleSpaceRequester<'a, T> {
    pub fn new(
        transport_layer: &'a T,
        rp_conf_ask: &'a RPConf,
        pruned_replies: &'a broadcast::Sender<StoreItemsPrunedResponse>,
    ) -> Self {
        Self {
            transport_layer,
            rp_conf_ask,
            pruned_replies,
        }
    }
}

// Implement TupleSpaceRequesterOps trait for the wrapper struct
#[async_trait]
impl<T: TransportLayer + Send + Sync> TupleSpaceRequesterOps for TupleSpaceRequester<'_, T> {
    fn subscribe_pruned_replies(&self) -> Option<broadcast::Receiver<StoreItemsPrunedResponse>> {
        Some(self.pruned_replies.subscribe())
    }

    async fn request_for_store_item(
        &self,
        path: &StatePartPath,
        page_size: i32,
    ) -> Result<(), CasperError> {
        let message = page_request(path, page_size, self.rp_conf_ask.max_stream_message_size);

        let message_proto = message.to_proto();

        self.transport_layer
            .send_to_bootstrap(self.rp_conf_ask, Arc::new(message_proto))
            .await?;
        Ok(())
    }

    async fn request_for_value_part(
        &self,
        path: &StatePartPath,
        part: StoreValuePartRequest,
    ) -> Result<(), CasperError> {
        let message =
            value_part_request(path, part, self.rp_conf_ask.max_stream_message_size).to_proto();
        self.transport_layer
            .send_to_bootstrap(self.rp_conf_ask, Arc::new(message))
            .await?;
        Ok(())
    }
}

/// Wrapper struct for forward-horizon request operations. Mirrors
/// `TupleSpaceRequester` — same trait shape, same single-peer
/// `send_to_bootstrap` body. Lives here (not in the requester module)
/// for the same reason: the requester module is transport-agnostic and
/// this wrapper is the seam where `TransportLayer` is plugged in.
pub struct HorizonRequester<'a, T: TransportLayer> {
    transport_layer: &'a T,
    rp_conf_ask: &'a RPConf,
    pruned_replies: &'a broadcast::Sender<StoreItemsPrunedResponse>,
}

impl<'a, T: TransportLayer> HorizonRequester<'a, T> {
    pub fn new(
        transport_layer: &'a T,
        rp_conf_ask: &'a RPConf,
        pruned_replies: &'a broadcast::Sender<StoreItemsPrunedResponse>,
    ) -> Self {
        Self {
            transport_layer,
            rp_conf_ask,
            pruned_replies,
        }
    }
}

#[async_trait]
impl<T: TransportLayer + Send + Sync>
    crate::rust::engine::lfs_horizon_requester::HorizonRequesterOps for HorizonRequester<'_, T>
{
    fn subscribe_pruned_replies(&self) -> Option<broadcast::Receiver<StoreItemsPrunedResponse>> {
        Some(self.pruned_replies.subscribe())
    }

    async fn request_for_horizon_chunk(
        &self,
        path: &StatePartPath,
        page_size: i32,
    ) -> Result<(), CasperError> {
        let message = page_request(path, page_size, self.rp_conf_ask.max_stream_message_size);
        let message_proto = message.to_proto();
        self.transport_layer
            .send_to_bootstrap(self.rp_conf_ask, Arc::new(message_proto))
            .await?;
        Ok(())
    }

    async fn request_for_value_part(
        &self,
        path: &StatePartPath,
        part: StoreValuePartRequest,
    ) -> Result<(), CasperError> {
        let message =
            value_part_request(path, part, self.rp_conf_ask.max_stream_message_size).to_proto();
        self.transport_layer
            .send_to_bootstrap(self.rp_conf_ask, Arc::new(message))
            .await?;
        Ok(())
    }
}

fn blocks_for_mergeable_replay(
    dag: &KeyValueDagRepresentation,
    min_block_number: i64,
) -> Result<Vec<BlockHash>, CasperError> {
    let mut blocks = Vec::new();
    for hash in dag.topo_sort(min_block_number, None)?.into_iter().flatten() {
        let metadata = dag.lookup_unsafe(&hash)?;
        if !metadata.is_invalid() {
            blocks.push(hash);
        }
    }
    Ok(blocks)
}

/// The blocks the restored DAG must hold, lowest height first, so each lands
/// with its sender's chain below it held: telling two of a sender's blocks at
/// one sequence number apart walks down to where their chains meet.
///
/// The height map is the requester's own record of what it downloaded and
/// validated, and it fetched each of those because something needs it — it
/// reaches below its own bound to pick up the parents of every latest message.
/// A second bound applied here can only disagree with the first, and the DAG
/// then holds blocks whose parents it threw away.
fn blocks_for_dag(height_map: &BTreeMap<i64, HashSet<BlockHash>>) -> Vec<BlockHash> {
    height_map
        .values()
        .flat_map(|hashes| hashes.iter().cloned())
        .collect()
}

#[cfg(test)]
mod horizon_required_height_tests {
    use super::horizon_required_height;

    #[test]
    fn with_body_gc_subtracts_full_citation_plus_lifespan() {
        // floor=1000, max_parent_depth=10, buffer=25, lifespan=300 → 1000 - 335 = 665
        assert_eq!(horizon_required_height(1000, 10, 25, 300, true, false), 665);
    }

    #[test]
    fn without_body_gc_uses_only_citation_depth() {
        // Same peer_floor, body GC off: lifespan drops out.
        assert_eq!(
            horizon_required_height(1000, 10, 25, 300, false, false),
            965
        );
    }

    #[test]
    fn small_floor_is_handled_without_underflow() {
        // Peer at a very early floor: the probe is permissive (required
        // height may be negative, which any real latest-message satisfies).
        assert_eq!(horizon_required_height(50, 10, 25, 300, true, false), -285);
    }

    #[test]
    fn unlimited_max_parent_depth_makes_the_probe_inert() {
        // When max_parent_depth is the "unlimited" sentinel, required_height
        // becomes a very large negative number (peer_floor - i32::MAX - …),
        // which any real latest-message satisfies. The probe does not fire.
        let required = horizon_required_height(1000, i32::MAX, 25, 300, true, false);
        assert!(
            required < -i64::from(i32::MAX / 2),
            "unlimited parent depth should push required_height very negative, got {}",
            required
        );
        // And any real height satisfies it:
        assert!(0i64 >= required);
    }

    #[test]
    fn negative_peer_floor_is_handled_gracefully() {
        // Caller filters peer_floor <= 0 before reaching here, but the
        // function must not panic for a nonsensical input.
        assert_eq!(horizon_required_height(-1, 10, 25, 300, true, false), -336);
    }

    /// Issue #1304: when history pruning is on, the state-prune window is
    /// the binding one. It sits at `floor - citation_depth`, shallower than
    /// the body-prune window, because history pruning does not hold back
    /// for stopped validators the way #1057 made block-store GC do. The
    /// required height must clear the state floor regardless of block-body
    /// GC.
    #[test]
    fn history_pruning_binds_required_height_to_citation_depth() {
        // Body GC on + pruning on: without pruning the required height
        // would be 665 (body window). Pruning tightens it to 965.
        assert_eq!(horizon_required_height(1000, 10, 25, 300, true, true), 965);
    }

    #[test]
    fn history_pruning_on_without_body_gc_is_citation_depth() {
        // With body GC off the two windows coincide at citation depth.
        assert_eq!(horizon_required_height(1000, 10, 25, 300, false, true), 965);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hash(tag: &[u8]) -> BlockHash { BlockHash::from(tag.to_vec()) }

    /// A validator restoring a later block recovers unless its signing record
    /// names a block of that chain; one restoring genesis, as every validator
    /// of a new shard does, and a node signing nothing, never recover.
    #[test]
    fn only_a_validator_restoring_past_genesis_with_no_record_of_the_chain_recovers() {
        use crypto::rust::signatures::secp256k1::Secp256k1;
        use crypto::rust::signatures::signatures_alg::SignaturesAlg;

        use crate::rust::signing_record::SigningRecord;

        let (secret, _) = Secp256k1.new_key_pair();
        let identity = ValidatorIdentity::new(&secret);
        let directory = tempfile::tempdir().expect("temporary directory");
        let record =
            SigningRecord::open(&directory.path().join("record"), &identity.public_key.bytes)
                .expect("record");
        let genesis = restored_block(0, vec![], None);
        let mut later = restored_block(5, vec![hash(&[0xaa; 32])], None);
        later.header.chain_id = genesis.block_hash.clone();

        assert!(!restore_needs_recovery(&genesis, Some(&record)));
        assert!(restore_needs_recovery(&later, Some(&record)));
        assert!(!restore_needs_recovery(&later, None));

        let mut signed = restored_block(3, vec![hash(&[0xbb; 32])], None);
        signed.header.chain_id = genesis.block_hash.clone();
        record
            .record(&identity.sign_block(&signed))
            .expect("record");
        assert!(!restore_needs_recovery(&later, Some(&record)));
    }

    fn restored_block(
        number: i64,
        parents: Vec<BlockHash>,
        floor: Option<(&BlockHash, &BlockHash)>,
    ) -> BlockMessage {
        let mut block = models::rust::block_implicits::get_random_block(
            Some(number),
            None,
            None,
            None,
            None,
            None,
            None,
            Some(parents),
            Some(vec![]),
            None,
            None,
            Some(vec![]),
            None,
            None,
        );
        block.body.state.floor = floor.map(|(floor, frontier)| {
            models::rust::casper::protocol::casper_message::FinalizedFloor {
                floor_hash: floor.clone(),
                floor_number: number - 1,
                frontier_hash: frontier.clone(),
                frontier_number: number - 1,
            }
        });
        block
    }

    /// A restored block's own committed floor is cached only when the restore
    /// holds both blocks it names, and never over a floor already cached.
    #[test]
    fn restored_blocks_cache_the_floors_they_commit_when_the_restore_holds_them() {
        use block_storage::rust::dag::block_dag_key_value_storage::{
            BlockDagKeyValueStorage, InsertMode,
        };
        use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;

        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut kvm = InMemoryStoreManager::new();
            let dag_storage = BlockDagKeyValueStorage::new(&mut kvm).await.unwrap();
            let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm).await.unwrap();

            let floor = restored_block(4, vec![hash(&[0xaa; 32])], None);
            let unheld = hash(&[0x99; 32]);
            let committing = restored_block(
                5,
                vec![floor.block_hash.clone()],
                Some((&floor.block_hash, &floor.block_hash)),
            );
            let naming_unheld = restored_block(
                6,
                vec![committing.block_hash.clone()],
                Some((&unheld, &unheld)),
            );
            let cached = restored_block(
                7,
                vec![naming_unheld.block_hash.clone()],
                Some((&floor.block_hash, &floor.block_hash)),
            );
            for block in [&floor, &committing, &naming_unheld, &cached] {
                block_store.put_block_message(block).unwrap();
                dag_storage.insert(block, InsertMode::Approved).unwrap();
            }
            let dag = dag_storage.get_representation().unwrap();
            dag.put_cached_floor(cached.block_hash.clone(), committing.block_hash.clone())
                .unwrap();

            let written = cache_committed_floors(&dag, &block_store, [
                floor.block_hash.clone(),
                committing.block_hash.clone(),
                naming_unheld.block_hash.clone(),
                cached.block_hash.clone(),
            ])
            .unwrap();

            assert_eq!(written, 1);
            assert_eq!(
                dag.get_cached_floor(&committing.block_hash).unwrap(),
                Some(floor.block_hash.clone())
            );
            assert_eq!(
                dag.get_cached_frontier(&committing.block_hash).unwrap(),
                Some(floor.block_hash.clone())
            );
            assert_eq!(
                dag.get_cached_floor(&naming_unheld.block_hash).unwrap(),
                None,
                "a floor naming history the restore never downloaded is refused"
            );
            assert_eq!(
                dag.get_cached_floor(&cached.block_hash).unwrap(),
                Some(committing.block_hash.clone()),
                "a floor already cached is kept"
            );
            assert_eq!(
                dag.get_cached_floor(&floor.block_hash).unwrap(),
                None,
                "a block that commits no floor caches none"
            );
        });
    }

    /// An LFS restore must keep every block it fetched. The requester lowers its
    /// own bound to `height - 1` for each latest message, so the download reaches
    /// under `min_height` by design; discarding those leaves the DAG's oldest
    /// blocks with parents it does not hold, and every walk that expands them
    /// dies on DAGStorageMissingHash. Observed twice: block #82 dropped under a
    /// window starting at 84, then #68 under one starting at 70 — each time the
    /// block had been downloaded from every peer moments earlier.
    #[test]
    fn every_downloaded_block_reaches_the_dag() {
        let deep = hash(b"below-the-window");
        let boundary = hash(b"at-the-window");
        let tip = hash(b"tip");
        let height_map = BTreeMap::from([
            (68, HashSet::from([deep.clone()])),
            (70, HashSet::from([boundary.clone()])),
            (120, HashSet::from([tip.clone()])),
        ]);

        let selected = blocks_for_dag(&height_map);

        assert!(
            selected.contains(&deep),
            "a block the requester downloaded below the window must still reach the \
             DAG; dropping it leaves #70's ancestry unresolvable"
        );
        assert_eq!(
            selected.len(),
            3,
            "every height-map entry is a block that was fetched and validated"
        );
        assert_eq!(
            selected,
            vec![deep, boundary, tip],
            "lowest height first: each block lands after its sender's chain below it"
        );
    }

    fn genesis_block() -> BlockMessage {
        let mut genesis = restored_block(0, vec![], None);
        genesis.block_hash = crate::rust::util::proto_util::hash_block(&genesis);
        genesis
    }

    /// The downloaded genesis lands only when it re-hashes to this node's
    /// genesis hash; it is then recorded, finalized without moving the LFB off
    /// the anchor, and published as the chain identity. Without it the restore
    /// fails and is retried; a conflicting identity is a failure no retry fixes.
    #[test]
    fn a_restore_lands_the_genesis_it_downloaded_by_this_nodes_genesis_hash() {
        use block_storage::rust::dag::block_dag_key_value_storage::{
            BlockDagKeyValueStorage, InsertMode,
        };
        use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;

        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let genesis = genesis_block();
            let anchor = restored_block(5, vec![hash(&[0xaa; 32])], None);
            let fresh = || async {
                let mut kvm = InMemoryStoreManager::new();
                let dag_storage = BlockDagKeyValueStorage::new(&mut kvm).await.unwrap();
                let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm).await.unwrap();
                dag_storage.insert(&anchor, InsertMode::Approved).unwrap();
                (dag_storage, block_store)
            };

            let (dag_storage, block_store) = fresh().await;
            let missing = land_genesis(
                &dag_storage,
                &block_store,
                &genesis.block_hash,
                &ChainIdCell::unknown(),
            )
            .unwrap_err();
            assert!(!is_permanent_restore_failure(&missing));

            block_store.put_block_message(&genesis).unwrap();
            let chain_id = ChainIdCell::unknown();
            land_genesis(&dag_storage, &block_store, &genesis.block_hash, &chain_id).unwrap();
            let dag = dag_storage.get_representation().unwrap();
            assert!(dag.is_finalized(&genesis.block_hash).unwrap());
            assert_eq!(dag.last_finalized_block(), anchor.block_hash);
            assert_eq!(
                dag_storage.genesis_hash().unwrap(),
                Some(genesis.block_hash.clone())
            );
            assert_eq!(chain_id.get(), Some(&genesis.block_hash));

            let (dag_storage, block_store) = fresh().await;
            let mut forged = genesis.clone();
            forged.shard_id = "forged".to_string();
            block_store
                .put(genesis.block_hash.clone(), &forged)
                .unwrap();
            assert!(land_genesis(
                &dag_storage,
                &block_store,
                &genesis.block_hash,
                &ChainIdCell::unknown()
            )
            .is_err());
            assert!(!dag_storage
                .get_representation()
                .unwrap()
                .contains(&genesis.block_hash)
                .unwrap());

            let (dag_storage, block_store) = fresh().await;
            block_store.put_block_message(&genesis).unwrap();
            let conflict = land_genesis(
                &dag_storage,
                &block_store,
                &genesis.block_hash,
                &ChainIdCell::known(hash(&[0x02; 32])),
            )
            .unwrap_err();
            assert!(is_permanent_restore_failure(&conflict));
        });
    }

    /// An anchor just above genesis puts genesis inside the downloaded window,
    /// so it reaches the DAG as an ordinary block before it is landed.
    #[test]
    fn genesis_inside_the_restore_window_is_finalized() {
        use block_storage::rust::dag::block_dag_key_value_storage::{
            BlockDagKeyValueStorage, InsertMode,
        };
        use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;

        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut kvm = InMemoryStoreManager::new();
            let dag_storage = BlockDagKeyValueStorage::new(&mut kvm).await.unwrap();
            let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm).await.unwrap();

            let genesis = genesis_block();
            let anchor = restored_block(1, vec![genesis.block_hash.clone()], None);
            dag_storage.insert(&anchor, InsertMode::Approved).unwrap();
            dag_storage.insert(&genesis, InsertMode::Normal).unwrap();
            block_store.put_block_message(&genesis).unwrap();

            land_genesis(
                &dag_storage,
                &block_store,
                &genesis.block_hash,
                &ChainIdCell::unknown(),
            )
            .unwrap();

            let dag = dag_storage.get_representation().unwrap();
            assert!(
                dag.is_finalized(&genesis.block_hash).unwrap(),
                "genesis is finalized by definition"
            );
            assert_eq!(
                dag.last_finalized_block(),
                anchor.block_hash,
                "landing genesis must not move the LFB off the anchor"
            );
        });
    }

    /// A restore holding 156165-156241 also holds the shipped genesis at 0, so
    /// the DAG minimum is 0; claiming coverage from there asserts completeness
    /// over 156,000 heights the node never downloaded.
    #[test]
    fn coverage_starts_above_a_shipped_genesis_not_at_the_dag_minimum() {
        use super::contiguous_coverage_start;

        let band = |lo: i64, hi: i64| -> BTreeMap<i64, HashSet<BlockHash>> {
            (lo..=hi)
                .map(|h| (h, HashSet::from([BlockHash::from(vec![h as u8; 32])])))
                .collect()
        };

        let mut restored = band(156_165, 156_241);
        restored.insert(0, HashSet::from([BlockHash::from(vec![0xba; 32])]));
        assert_eq!(
            contiguous_coverage_start(&restored, 156_165),
            Some(156_165),
            "the shipped genesis is not the bottom of held history"
        );

        assert_eq!(
            contiguous_coverage_start(&band(5, 12), 8),
            Some(7),
            "the row under the bound is complete; the rows under that are not"
        );

        assert_eq!(
            contiguous_coverage_start(&band(0, 12), 0),
            Some(0),
            "a genesis-rooted node holds every height and claims from 0"
        );
        assert_eq!(contiguous_coverage_start(&BTreeMap::new(), 0), None);
    }

    /// An approved block is on this node's chain when it is the pinned genesis
    /// itself or names the pinned genesis as its chain.
    #[test]
    fn an_approved_block_is_on_the_chain_whose_genesis_it_is_or_names() {
        let genesis = genesis_block();
        let mut anchor = restored_block(5, vec![hash(&[0xaa; 32])], None);
        anchor.header.chain_id = genesis.block_hash.clone();
        let other = hash(&[0x02; 32]);

        assert!(on_chain(&genesis, &genesis.block_hash));
        assert!(!on_chain(&genesis, &other));
        assert!(on_chain(&anchor, &genesis.block_hash));
        assert!(!on_chain(&anchor, &other));
    }
}
