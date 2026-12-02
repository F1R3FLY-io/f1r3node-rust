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
use block_storage::rust::key_value_block_store::KeyValueBlockStore;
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
    // Changed by the dev merge of 2026-11-18 (DR-138): dev removed the
    // mergeable-entry exchange (a6f7fedd8), and no merged code names
    // `FloorCacheEntry` unqualified.
    // ApprovedBlock, BlockMessage, CasperMessage, FloorCacheEntry, FloorCacheResponse,
    // MergeableEntryRequest, MergeableEntryResponse, StoreItemsMessage, StoreItemsMessageRequest,
    ApprovedBlock,
    BlockMessage,
    CasperMessage,
    FloorCacheResponse,
    StoreItemsMessage,
    StoreItemsMessageRequest,
};
use rspace_plus_plus::rspace::state::rspace_state_manager::RSpaceStateManager;
use shared::rust::shared::f1r3fly_event::F1r3flyEvent;
use shared::rust::shared::f1r3fly_events::F1r3flyEvents;
use tokio::sync::mpsc;
use tokio::time::sleep;

use crate::rust::blocks::ingest::block_ingest::IngestHandle;
use crate::rust::casper::{CasperShardConf, MultiParentCasper};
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
// Retired by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the import
// of the adopted policy, which only the retired envelope replay read. Restore:
// git show 14b867d52:casper/src/rust/engine/initializing.rs | sed -n '64,64p'
use crate::rust::util::rholang::runtime_manager::RuntimeManager;
use crate::rust::validate::Validate;
use crate::rust::validator_identity::ValidatorIdentity;

/// Shared by `Initializing::new` and `reinstall_sync_channels`, so a retry gets
/// the same channel as the first attempt.
const FLOOR_CACHE_CHANNEL_CAPACITY: usize = 4;

/// The minimum local height at which the startup horizon probe is still
/// within peers' body-prune window. Matches the GC formula used in
/// `mergeable_channels_gc::job::start_pass`: `floor - (max_parent_depth +
/// depth_buffer + deploy_lifespan)` when block-body GC is on, `floor -
/// (max_parent_depth + depth_buffer)` otherwise. Saturating math: when
/// `max_parent_depth` is `i32::MAX` (unlimited), the result goes very
/// negative and the probe becomes inert, as every real local height
/// satisfies it. Verified in TLA+ (BelowHorizonRecovery) and in unit
/// tests below (#1059).
pub(crate) fn horizon_required_height(
    peer_floor: i64,
    max_parent_depth: i32,
    depth_buffer: i32,
    deploy_lifespan: i64,
    enable_block_store_gc: bool,
) -> i64 {
    let citation_depth: i64 = i64::from(max_parent_depth).saturating_add(i64::from(depth_buffer));
    let depth = if enable_block_store_gc {
        citation_depth.saturating_add(deploy_lifespan)
    } else {
        citation_depth
    };
    peer_floor.saturating_sub(depth)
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
    trim_state: bool,
    disable_state_exporter: bool,

    // TEMP: flag for single call for process approved block (Scala: `val startRequester = Ref.unsafe(true)`)
    start_requester: Arc<Mutex<bool>>,
    init_started_at: Arc<Mutex<Option<Instant>>>,
    no_approved_block_retries: Arc<Mutex<u64>>,
    /// Restore attempts that got an approved block and failed to use it. Kept
    /// apart from `no_approved_block_retries`, which counts waiting for a peer
    /// to have an answer at all: these are bounded, that one is not.
    restore_failures: Arc<Mutex<u64>>,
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
    /// Routes incoming `FloorCacheResponse`s to `request_floor_cache`. Created
    /// internally; both halves live here like the other sync channels.
    floor_cache_tx: Arc<Mutex<Option<mpsc::Sender<FloorCacheResponse>>>>,
    floor_cache_rx: Arc<Mutex<Option<mpsc::Receiver<FloorCacheResponse>>>>,
    /// Observer / validator's own stored approved block at launch. Present on
    /// resume with on-disk data; `None` on a fresh join. When present, the
    /// first ApprovedBlock response from peers triggers the startup horizon
    /// probe (`on_approved_block` short-circuit): if local DAG height is
    /// within the peer-reported window, this node skips LFS and transitions
    /// directly to Running using the stored block as its anchor; if below,
    /// it falls through to the usual `request_approved_state` LFS flow
    /// (#1059).
    stored_approved_block: Arc<Mutex<Option<ApprovedBlock>>>,
}

/// Write shipped floor-cache entries into the DAG's floor and frontier
/// indices. Only entries that were SOLICITED and whose block this node holds
/// are written — a peer cannot seed floors for blocks we did not ask about.
///
/// An entry's VALUES must be held too: one naming history below the restore
/// horizon turns every walk that reads it into a demand for a block nothing
/// fetches. The anchor's verified seed is solicited like any other restored
/// block, so an entry never replaces a floor this node already has.
fn apply_floor_cache_entries(
    dag: &block_storage::rust::dag::block_dag_key_value_storage::KeyValueDagRepresentation,
    solicited: &HashSet<BlockHash>,
    entries: Vec<models::rust::casper::protocol::casper_message::FloorCacheEntry>,
) -> Result<usize, CasperError> {
    let mut written = 0usize;
    for entry in entries {
        if !solicited.contains(&entry.block_hash) || !dag.contains(&entry.block_hash)? {
            continue;
        }
        if !dag.contains(&entry.floor_hash)? || !dag.contains(&entry.frontier_hash)? {
            tracing::debug!(
                block = %PrettyPrinter::build_string_bytes(&entry.block_hash),
                floor = %PrettyPrinter::build_string_bytes(&entry.floor_hash),
                frontier = %PrettyPrinter::build_string_bytes(&entry.frontier_hash),
                "discarding a shipped floor entry naming history this node did not download"
            );
            continue;
        }
        if dag.get_cached_floor(&entry.block_hash)?.is_some() {
            continue;
        }
        dag.put_cached_floor(entry.block_hash.clone(), entry.floor_hash)?;
        dag.put_cached_frontier(entry.block_hash, entry.frontier_hash)?;
        written += 1;
    }
    Ok(written)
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

/// Fail a restore that did not establish the genesis hash.
///
/// The genesis hash is this node's chain identity, and the node does not run
/// without one. A genesis-anchored restore holds the genesis block. A restore
/// anchored above genesis learns the hash from the bootstrap's floor-cache
/// response. Without the hash, the restore fails here, before the replay, and
/// `recover_from_restore_failure` asks for the approved state again.
fn require_genesis_hash(block_dag_storage: &BlockDagKeyValueStorage) -> Result<(), CasperError> {
    match block_dag_storage.genesis_hash()? {
        Some(_) => Ok(()),
        None => Err(CasperError::RuntimeError(
            "The restore did not establish the genesis hash: the bootstrap did not ship it \
             with the floor cache. This node cannot know its chain identity without it."
                .to_string(),
        )),
    }
}

/// Publish the genesis hash of a restore as this node's chain identity.
///
/// The restore does this before its replay and before it creates Casper. A
/// conflict with an identity adopted from the bootstrap thus stops the restore
/// before its expensive steps, and `recover_from_restore_failure` does not
/// retry it.
fn establish_chain_identity(
    block_dag_storage: &BlockDagKeyValueStorage,
    chain_id: &ChainIdCell,
) -> Result<(), CasperError> {
    require_genesis_hash(block_dag_storage)?;
    publish_chain_identity(
        block_dag_storage.genesis_hash().map_err(Into::into),
        chain_id,
    )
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

/// Land the shipped genesis block on a truncated node: verified against the
/// learned register (claimed hash equals the register AND the content
/// re-hashes to it), then stored and inserted finalized. Holding genesis
/// makes this node's latest-message structures identical to a ceremony
/// node's — the newly-bonded sentinel points at it and the propose snapshot
/// dereferences every slot. Refusal is not an error: the restore proceeds on
/// the hash-only register (slot seeding stays network-uniform); only this
/// node's ability to propose as a fresh validator degrades, loudly, until a
/// peer ships a verifiable copy.
fn receive_shipped_genesis(
    block_dag_storage: &BlockDagKeyValueStorage,
    block_store: &KeyValueBlockStore,
    learned_genesis_hash: &BlockHash,
    genesis_block: BlockMessage,
) -> Result<bool, CasperError> {
    let refuse = || {
        metrics::counter!(
            crate::rust::metrics_constants::RESTORE_GENESIS_REFUSED_METRIC,
            "source" => crate::rust::metrics_constants::CASPER_METRICS_SOURCE
        )
        .increment(1);
    };
    if genesis_block.block_hash != *learned_genesis_hash {
        tracing::warn!(
            claimed = %PrettyPrinter::build_string_bytes(&genesis_block.block_hash),
            learned = %PrettyPrinter::build_string_bytes(learned_genesis_hash),
            "shipped genesis claims a different hash than the learned register; refusing"
        );
        refuse();
        return Ok(false);
    }
    let computed = proto_util::hash_block(&genesis_block);
    if computed != *learned_genesis_hash {
        tracing::warn!(
            computed = %PrettyPrinter::build_string_bytes(&computed),
            learned = %PrettyPrinter::build_string_bytes(learned_genesis_hash),
            "shipped genesis content does not re-hash to the learned register; refusing"
        );
        refuse();
        return Ok(false);
    }
    block_store.put_block_message(&genesis_block)?;
    block_dag_storage.insert(
        &genesis_block,
        block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Approved,
    )?;
    Ok(true)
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
    ) -> Self {
        let (floor_cache_tx, floor_cache_rx) =
            mpsc::channel::<FloorCacheResponse>(FLOOR_CACHE_CHANNEL_CAPACITY);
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
            the_init,
            block_message_rx: Arc::new(Mutex::new(Some(block_message_rx))),
            tuple_space_rx: Arc::new(Mutex::new(Some(tuple_space_rx))),
            block_message_tx: Arc::new(Mutex::new(Some(block_message_tx))),
            tuple_space_tx: Arc::new(Mutex::new(Some(tuple_space_tx))),
            block_message_queue_pending: Arc::new(AtomicUsize::new(0)),
            tuple_space_queue_pending: Arc::new(AtomicUsize::new(0)),
            trim_state,
            disable_state_exporter,
            start_requester: Arc::new(Mutex::new(true)),
            init_started_at: Arc::new(Mutex::new(None)),
            no_approved_block_retries: Arc::new(Mutex::new(0)),
            restore_failures: Arc::new(Mutex::new(0)),
            event_publisher,
            engine_cell,
            runtime_manager,
            estimator: Arc::new(Mutex::new(Some(estimator))),
            heartbeat_signal_ref,
            state_items_tx,
            floor_cache_tx: Arc::new(Mutex::new(Some(floor_cache_tx))),
            floor_cache_rx: Arc::new(Mutex::new(Some(floor_cache_rx))),
            stored_approved_block: Arc::new(Mutex::new(stored_approved_block)),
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
        self.transport_layer
            .request_approved_block(&self.rp_conf_ask, Some(self.trim_state))
            .await
            .map_err(CasperError::CommError)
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
                        Err(e) => {
                            tracing::warn!(
                                "Failed to enqueue BlockMessage into block_message channel: {:?}",
                                e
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
            CasperMessage::FloorCacheResponse(resp) => {
                // The response carries the genesis hash, which becomes this node's
                // chain identity and is write-once in storage. The floor cache is
                // requested only from the bootstrap, so only its answer counts.
                if self.rp_conf_ask.bootstrap.as_ref() != Some(&peer) {
                    tracing::warn!(
                        "Dropping FloorCacheResponse from {}: the floor cache is requested only from the bootstrap.",
                        peer
                    );
                    return Ok(());
                }
                let sender = self.floor_cache_tx.lock().unwrap().as_ref().cloned();
                if let Some(tx) = sender {
                    if tx.try_send(resp).is_err() {
                        tracing::warn!(
                            "floor-cache channel full or closed; dropping response (the \
                             request loop re-asks)"
                        );
                    }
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
    async fn on_approved_block(
        &self,
        sender: PeerNode,
        approved_block: ApprovedBlock,
    ) -> Result<(), CasperError> {
        let sender_is_bootstrap = self
            .rp_conf_ask
            .bootstrap
            .as_ref()
            .map(|bootstrap| bootstrap == &sender)
            .unwrap_or(false);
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

            // Unchanged by the dev merge of 2026-11-18 (DR-138): dev inserts the anchor
            // here. The branch inserts it in `request_approved_state`, after
            // `request_genesis_before_inserting`: the insert seeds the slots of newly
            // bonded validators with the genesis hash, which a truncated node learns
            // only from the bootstrap.
            // initializing.block_dag_storage.insert(
            //     block,
            //     block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Approved,
            // )?;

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

        // TODO: Scala resolve validation of approved block - we should be sure that bootstrap is not lying
        // Might be Validate.approvedBlock is enough but have to check
        let validate_ok = Validate::approved_block(&approved_block);
        let is_valid = sender_is_bootstrap && shard_name_is_valid && validate_ok;

        if is_valid {
            tracing::info!("Received approved block from bootstrap node.");
        } else {
            tracing::info!("Invalid LastFinalizedBlock received; refusing to add.");
        }

        if !shard_name_is_valid {
            tracing::info!(
                "Connected to the wrong shard. Approved block received from bootstrap is in shard \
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
                if let Some(seed) = approved_block.floor_seed.as_ref() {
                    let peer_floor = seed.floor_number;
                    if peer_floor > 0 {
                        let dag = self.block_dag_storage.get_representation()?;
                        let our_latest: i64 = dag
                            .latest_message_hashes()
                            .values()
                            .filter_map(|h| dag.lookup(h).ok().flatten().map(|m| m.block_number))
                            .max()
                            .unwrap_or(0);
                        let shard = &self.casper_shard_conf;
                        let required = horizon_required_height(
                            peer_floor,
                            shard.max_parent_depth,
                            shard.mergeable_channels_gc_depth_buffer,
                            shard.deploy_lifespan,
                            shard.enable_block_store_gc,
                        );
                        if our_latest >= required {
                            tracing::info!(
                                peer_floor,
                                our_latest_height = our_latest,
                                required_height = required,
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
                            // Changed by the ca-canary merge of 2026-11-25: the branch's
                            // state floor argument; a resume replays no blocks. It was:
                            // .create_casper_and_transition_to_running(&stored, the_init)
                            if let Err(err) = self
                                .create_casper_and_transition_to_running(&stored, None, the_init)
                                .await
                            {
                                self.recover_from_restore_failure(err).await?;
                            }
                            return Ok(());
                        }
                        tracing::warn!(
                            peer_floor,
                            our_latest_height = our_latest,
                            required_height = required,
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
                self.recover_from_restore_failure(err).await?;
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
    /// Bounded, unlike the `NoApprovedBlockAvailable` retry. That one waits for a
    /// peer that has no answer yet, and waiting is the right thing to do
    /// indefinitely. This one had an answer and could not use it, which is a
    /// fault to surface rather than to hide behind an endless loop.
    ///
    /// A failure on the chain identity or the network is not retried at all:
    /// every retry repeats it (see `is_permanent_restore_failure`).
    pub async fn recover_from_restore_failure(&self, err: CasperError) -> Result<(), CasperError> {
        const MAX_RESTORE_ATTEMPTS: u64 = 3;

        let attempts = {
            let mut failures = self.restore_failures.lock().map_err(|_| {
                CasperError::RuntimeError("Failed to acquire restore_failures lock".to_string())
            })?;
            *failures += 1;
            *failures
        };

        tracing::error!(
            error = %err,
            attempt = attempts,
            "Approved-state restore failed; this node holds no state it can run on"
        );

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

        tracing::info!(
            attempt = attempts,
            "Re-requesting approved state after a failed restore"
        );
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
    ///
    /// The floor-cache receiver is taken the same way by `request_floor_cache`
    /// and dropped when it returns. Its sender is replaced too: the old one
    /// feeds a dropped receiver, so the response to the retry would be lost.
    fn reinstall_sync_channels(&self) -> Result<(), CasperError> {
        // The sizing the engine is constructed with (see `engine::transition_to_initializing`).
        const SYNC_CHANNEL_CAPACITY: usize = 50;

        let (block_tx, block_rx) = mpsc::channel::<BlockMessage>(SYNC_CHANNEL_CAPACITY);
        let (tuple_tx, tuple_rx) = mpsc::channel::<StoreItemsMessage>(SYNC_CHANNEL_CAPACITY);
        let (floor_cache_tx, floor_cache_rx) =
            mpsc::channel::<FloorCacheResponse>(FLOOR_CACHE_CHANNEL_CAPACITY);

        install_slot(&self.block_message_tx, block_tx, "block_message_tx")?;
        install_slot(&self.block_message_rx, block_rx, "block_message_rx")?;
        install_slot(&self.tuple_space_tx, tuple_tx, "tuple_space_tx")?;
        install_slot(&self.tuple_space_rx, tuple_rx, "tuple_space_rx")?;
        install_slot(&self.floor_cache_tx, floor_cache_tx, "floor_cache_tx")?;
        install_slot(&self.floor_cache_rx, floor_cache_rx, "floor_cache_rx")?;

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

        // The anchor's floor cannot be derived from anything above the anchor,
        // so the responder sent it. Widening the window here — before a single
        // block is requested — is the only chance to do it: the requester
        // accepts a block only if its height clears this bound, and the seed's
        // blocks are useless to us unless we hold them.
        let min_block_number_for_deploy_lifespan = match &approved_block.floor_seed {
            Some(seed) => crate::rust::util::rspace_history_horizon::lfs_seeded_min_block_number(
                unseeded_min_block_number,
                seed.floor_number,
                seed.frontier_number,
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
            "request_approved_state: start (block {}, min_height {}, state_min_height {}, unseeded_min_height {}, seeded {})",
            PrettyPrinter::build_string(CasperMessage::BlockMessage(block.clone()), true),
            min_block_number_for_deploy_lifespan,
            min_state_block_number,
            unseeded_min_block_number,
            approved_block.floor_seed.is_some()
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
        let tuple_space_requester =
            TupleSpaceRequester::new(&self.transport_layer, &self.rp_conf_ask);

        const LFS_REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
        const LFS_SYNC_DEADLINE: Duration = Duration::from_secs(600);
        let lfs_request_timeout = LFS_REQUEST_TIMEOUT;

        // **Scala equivalent**: Create both streams (blockRequestStream and tupleSpaceStream)
        let (block_request_stream_result, tuple_space_stream_result) = tokio::join!(
            lfs_block_requester::stream(
                approved_block,
                &empty_queue,
                response_message_rx,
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
        // Process block request stream and return the final state for later DAG population
        let block_request_future = async move {
            // Process the stream to completion and get the last state
            let mut stream = Box::pin(block_request_stream);
            let mut last_st = None;
            while let Some(st) = stream.next().await {
                last_st = Some(st);
            }
            Ok::<Option<lfs_block_requester::ST<BlockHash>>, CasperError>(last_st)
        };

        // **Scala equivalent**: `tupleSpaceLogStream = tupleSpaceStream ++ fs2.Stream.eval(Log[F].info(...)).drain`
        // Process tuple space stream and log completion message
        let tuple_space_future = async move {
            // Stream items are processed by the stream itself, we just consume them to completion
            let mut stream = Box::pin(tuple_space_stream);
            while let Some(_) = stream.next().await {}
            if let Some(e) = tuple_space_err.lock().unwrap().take() {
                return Err(e);
            }
            tracing::info!("Rholang state received and saved to store.");
            Ok::<(), CasperError>(())
        };

        // **Scala equivalent**: `fs2.Stream(blockRequestAddDagStream, tupleSpaceLogStream).parJoinUnbounded.compile.drain`
        // Run both futures to completion; avoid canceling one branch if the other errors first.
        let (final_state_result, tuple_space_result) =
            tokio::join!(block_request_future, tuple_space_future);
        let final_state_result = final_state_result?;
        tuple_space_result?;

        // Now populate DAG with the final state (equivalent to evalMap in Scala)
        if let Some(st) = final_state_result {
            // Changed by the dev merge of 2026-11-18 (DR-138): dev pages the floor-cache
            // request over the restored DAG, so it runs after `populate_dag`. The branch
            // asked first because the inserts below seed the slots of newly bonded
            // validators with the genesis hash, which a truncated node learns only from
            // the bootstrap; `request_genesis_before_inserting` keeps that order.
            // let dag = self.block_dag_storage.get_representation()?;
            // let mut hashes: HashSet<BlockHash> = dag.dag_set.iter().cloned().collect();
            // hashes.extend(st.height_map.values().flatten().cloned());
            // let entries = self.request_floor_cache(approved_block, &hashes).await;
            let anchor_height = proto_util::block_number(&approved_block.candidate.block);
            let restored_min = st
                .height_map
                .keys()
                .next()
                .copied()
                .unwrap_or(anchor_height);
            let restored_max = st
                .height_map
                .keys()
                .next_back()
                .copied()
                .unwrap_or(anchor_height);
            self.request_genesis_before_inserting(approved_block)
                .await?;
            self.block_dag_storage.insert(
                block,
                block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Approved,
            )?;
            // Changed by the dev merge of 2026-11-18 (DR-138): dev's `populate_dag`
            // takes no start block.
            // self.populate_dag(
            //     approved_block.candidate.block.clone(),
            //     st.lower_bound,
            //     st.height_map,
            // )
            // .await?;
            self.populate_dag(st.lower_bound, st.height_map).await?;
            // After the blocks are in, never before: the caches are keyed by
            // hash, and a floor entry pointing at a block the DAG does not hold
            // reads back as a missing block rather than as a floor.
            self.seed_floor_caches(approved_block)?;
            // Changed by the dev merge of 2026-11-18 (DR-138): dev's paged request
            // applies each page after `populate_dag`, then fails the restore without a
            // genesis hash. The genesis half of the branch's early request runs first in
            // `request_genesis_before_inserting`.
            // let dag = self.block_dag_storage.get_representation()?;
            // match apply_floor_cache_entries(&dag, &hashes, entries) {
            //     Ok(written) => tracing::info!(written, "Floor cache applied to restored blocks"),
            //     Err(error) => tracing::warn!(
            //         error = %error,
            //         "Could not apply the shipped floor cache. Finality will be derived locally."
            //     ),
            // }
            self.request_floor_cache(approved_block, restored_min, restored_max)
                .await?;
            establish_chain_identity(&self.block_dag_storage, &self.rp_conf_ask.chain_id)?;
        } else {
            tracing::warn!(
                "request_approved_state: block_request_stream returned no final state (None)"
            );
        }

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
                let horizon_requester =
                    HorizonRequester::new(&self.transport_layer, &self.rp_conf_ask);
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
                tracing::info!("LFS forward-horizon: no state roots to import");
            }
        }

        // Transition to Running state
        tracing::info!("request_approved_state: transitioning to Running");
        // LFS path: state is synced from peers, no startup propose or
        // fork-choice-tip re-ask needed. The empty init is the Scala
        // `().pure[F]` equivalent.
        let empty_init = Arc::new(|| {
            Box::pin(async { Ok(()) })
                as Pin<Box<dyn Future<Output = Result<(), CasperError>> + Send>>
        });
        self.create_casper_and_transition_to_running(
            approved_block,
            Some(min_state_block_number),
            empty_init,
        )
        .await?;
        tracing::info!("request_approved_state: transition_to_running completed");

        Ok(())
    }

    fn validate_block(&self, block: &BlockMessage) -> bool { Validate::historical_block(block) }

    /// Receive finality for the restored window instead of re-deriving it.
    ///
    /// `floor_of_block` recurses until a CACHED floor or genesis, and a
    /// restored node has cached floors for nothing below its anchor — so the
    /// first sibling-branch validation walks toward genesis, surfacing one
    /// missing ancient block per retry cycle. The responder computed every
    /// window block's floor when it validated it; asking for those values
    /// makes the recursion terminate inside the window at any chain height,
    /// for O(window) bytes.
    ///
    /// The genesis hash that the response also
    /// carries is different: `require_genesis_hash` fails the restore without
    /// it, because it is this node's chain identity. So the request waits for
    /// a slow or briefly unreachable bootstrap for up to five minutes, which is
    /// far cheaper than the full restore that a failure starts again.
    pub async fn request_floor_cache(
        &self,
        approved_block: &ApprovedBlock,
        restored_min: i64,
        restored_max: i64,
    ) -> Result<(), CasperError> {
        const ATTEMPTS: u32 = 30;
        const RESPONSE_TIMEOUT: Duration = Duration::from_secs(10);

        // A genesis-anchored restore holds a parentless root, so every floor
        // derivation terminates locally — the same discriminator guard_deferral
        // and the settled door use. Nothing to ask for.
        if proto_util::block_number(&approved_block.candidate.block) == 0 {
            return Ok(());
        }

        let result: Result<bool, CasperError> = async {
            let dag = self.block_dag_storage.get_representation()?;
            let Some(mut rx) = self.floor_cache_rx.lock().unwrap().take() else {
                tracing::warn!("floor-cache receiver not available");
                return Ok(false);
            };
            let mut after = None;
            loop {
                let page = dag.scan_height_range(restored_min, restored_max, false, after.as_deref(), 1024)?;
                let hashes = page.rows;
                let solicited: HashSet<BlockHash> = hashes.iter().cloned().collect();
                if !hashes.is_empty() {
                    let mut received = false;
                    let request = models::rust::casper::protocol::casper_message::FloorCacheRequest {
                        hashes: hashes.clone(),
                    };
                    for attempt in 1..=ATTEMPTS {
                        if let Err(e) = self
                            .transport_layer
                            .send_to_bootstrap(&self.rp_conf_ask, Arc::new(request.clone().to_proto()))
                            .await
                        {
                            tracing::warn!(attempt, error = %e, "floor-cache request failed; retrying");
                            sleep(RESPONSE_TIMEOUT).await;
                            continue;
                        }
                        match tokio::time::timeout(RESPONSE_TIMEOUT, rx.recv()).await {
                            Ok(Some(response)) => {
                                if !response.entries.is_empty()
                                    && !response.entries.iter().any(|entry| solicited.contains(&entry.block_hash))
                                {
                                    continue;
                                }
                                // This node may already hold an identity, for example one
                                // adopted from the bootstrap. A different shipped hash cannot
                                // agree with it, and the record is write-once, so such a
                                // hash is not recorded.
                                if let Some(adopted) = self.rp_conf_ask.chain_id.get() {
                                    if !response.genesis_hash.is_empty()
                                        && response.genesis_hash != *adopted
                                    {
                                        tracing::warn!(
                                            attempt,
                                            shipped = %PrettyPrinter::build_string_bytes(&response.genesis_hash),
                                            adopted = %PrettyPrinter::build_string_bytes(adopted),
                                            "floor-cache response names a genesis hash other than this \
                                             node's chain identity; ignoring it"
                                        );
                                        continue;
                                    }
                                }
                                // The genesis hash rides the same trusted exchange:
                                // a truncated node holds no height-0 block, and the
                                // newly-bonded latest-message placeholder must be
                                // this network-uniform value on every node. The block
                                // body lands too (verified against the hash) so this
                                // node's latest-message structures stay identical to
                                // a ceremony node's.
                                if !response.genesis_hash.is_empty() {
                                    self.block_dag_storage
                                        .record_genesis_hash(response.genesis_hash.clone())?;
                                }
                                let genesis_landed = match response.genesis_block {
                                    Some(block) if !response.genesis_hash.is_empty() => {
                                        receive_shipped_genesis(
                                            &self.block_dag_storage,
                                            &self.block_store,
                                            &response.genesis_hash,
                                            block,
                                        )?
                                    }
                                    _ => false,
                                };
                                let written =
                                    apply_floor_cache_entries(&dag, &solicited, response.entries)?;
                                tracing::info!(
                                    written,
                                    requested = hashes.len(),
                                    genesis_learned = !response.genesis_hash.is_empty(),
                                    genesis_landed,
                                    "Floor cache received: restored blocks carry their finality"
                                );
                                received = true;
                                break;
                            }
                            Ok(None) => {
                                tracing::warn!("floor-cache channel closed");
                                return Ok(false);
                            }
                            Err(_) => {
                                tracing::warn!(attempt, "floor-cache request timed out; retrying");
                            }
                        }
                    }
                    if !received { return Ok(false); }
                }
                after = page.next;
                if after.is_none() { break; }
            }
            Ok(true)
        }
        .await;

        if !result? {
            tracing::warn!(
                "Proceeding without the shipped floor cache: sibling-branch validation \
                 will re-derive finality gap-by-gap (slow, not wrong)"
            );
        }
        Ok(())
    }

    // Changed by the dev merge of 2026-11-18 (DR-138): dev's request above replaces
    // this one. Dev's version pages under the responder's 4,096-hash cap, makes 30
    // attempts, refuses a genesis hash that contradicts the adopted identity, and
    // fails the restore without a genesis hash. `request_genesis_before_inserting`
    // keeps this version's reason to run before the inserts.
    // /// Failure degrades to that crawl — alive and alarmed, never a wedge — so
    // /// this never fails the restore.
    // async fn request_floor_cache(
    //     &self,
    //     approved_block: &ApprovedBlock,
    //     hashes: &HashSet<BlockHash>,
    // ) -> Vec<FloorCacheEntry> {
    //     const ATTEMPTS: u32 = 3;
    //     const RESPONSE_TIMEOUT: Duration = Duration::from_secs(10);
    //
    //     // A genesis-anchored restore holds a parentless root, so every floor
    //     // derivation terminates locally — the same discriminator guard_deferral
    //     // and the settled door use. Nothing to ask for.
    //     if proto_util::block_number(&approved_block.candidate.block) == 0 {
    //         return Vec::new();
    //     }
    //
    //     let result: Result<Vec<FloorCacheEntry>, CasperError> = async {
    //         let mut rx = self.floor_cache_rx.lock().unwrap().take().ok_or_else(|| {
    //             CasperError::RuntimeError("floor-cache receiver not available".to_string())
    //         })?;
    //
    //         let request = models::rust::casper::protocol::casper_message::FloorCacheRequest {
    //             hashes: hashes.iter().cloned().collect(),
    //         };
    //         for attempt in 1..=ATTEMPTS {
    //             self.transport_layer
    //                 .send_to_bootstrap(&self.rp_conf_ask, Arc::new(request.clone().to_proto()))
    //                 .await?;
    //             match tokio::time::timeout(RESPONSE_TIMEOUT, rx.recv()).await {
    //                 Ok(Some(response)) => {
    //                     // The genesis hash rides the same trusted exchange:
    //                     // a truncated node holds no height-0 block, and the
    //                     // newly-bonded latest-message placeholder must be
    //                     // this network-uniform value on every node. The block
    //                     // body lands too (verified against the hash) so this
    //                     // node's latest-message structures stay identical to
    //                     // a ceremony node's.
    //                     if !response.genesis_hash.is_empty() {
    //                         self.block_dag_storage
    //                             .record_genesis_hash(response.genesis_hash.clone())?;
    //                     }
    //                     let genesis_landed = match response.genesis_block {
    //                         Some(block) if !response.genesis_hash.is_empty() => {
    //                             receive_shipped_genesis(
    //                                 &self.block_dag_storage,
    //                                 &self.block_store,
    //                                 &response.genesis_hash,
    //                                 block,
    //                             )?
    //                         }
    //                         _ => false,
    //                     };
    //                     tracing::info!(
    //                         received = response.entries.len(),
    //                         requested = hashes.len(),
    //                         genesis_learned = !response.genesis_hash.is_empty(),
    //                         genesis_landed,
    //                         "Floor cache received for restored blocks"
    //                     );
    //                     return Ok(response.entries);
    //                 }
    //                 Ok(None) => {
    //                     return Err(CasperError::RuntimeError(
    //                         "floor-cache channel closed".to_string(),
    //                     ));
    //                 }
    //                 Err(_) => {
    //                     tracing::warn!(attempt, "floor-cache request timed out; retrying");
    //                 }
    //             }
    //         }
    //         Err(CasperError::RuntimeError(format!(
    //             "no floor-cache response after {} attempts",
    //             ATTEMPTS
    //         )))
    //     }
    //     .await;
    //
    //     result.unwrap_or_else(|e| {
    //         tracing::warn!(
    //             error = %e,
    //             "Proceeding without the shipped floor cache: sibling-branch validation \
    //              will re-derive finality gap-by-gap (slow, not wrong)"
    //         );
    //         Vec::new()
    //     })
    // }

    // Added by the dev merge of 2026-11-18 (DR-138): the genesis half of the
    // branch's early floor-cache request.
    /// Learn the genesis hash, and land the genesis block, before the restore
    /// inserts a block. Each insert seeds the latest-message slot of a validator
    /// that the block bonds and does not justify with the genesis hash, and a
    /// truncated node holds no height-0 block, so without the hash those inserts
    /// fail. The request names only the anchor; the bootstrap ships the genesis
    /// hash and block with every floor-cache response. The rules are those of
    /// `request_floor_cache`, which asks for the whole window afterwards: only
    /// the bootstrap's answer is routed here, a hash that contradicts the adopted
    /// identity is ignored, and the record is write-once.
    async fn request_genesis_before_inserting(
        &self,
        approved_block: &ApprovedBlock,
    ) -> Result<(), CasperError> {
        const ATTEMPTS: u32 = 30;
        const RESPONSE_TIMEOUT: Duration = Duration::from_secs(10);

        if proto_util::block_number(&approved_block.candidate.block) == 0
            || self.block_dag_storage.genesis_hash()?.is_some()
        {
            return Ok(());
        }
        let Some(mut rx) = self.floor_cache_rx.lock().unwrap().take() else {
            tracing::warn!("floor-cache receiver not available");
            return require_genesis_hash(&self.block_dag_storage);
        };
        let request = models::rust::casper::protocol::casper_message::FloorCacheRequest {
            hashes: vec![approved_block.candidate.block.block_hash.clone()],
        };
        let outcome: Result<(), CasperError> = async {
            for attempt in 1..=ATTEMPTS {
                if let Err(e) = self
                    .transport_layer
                    .send_to_bootstrap(&self.rp_conf_ask, Arc::new(request.clone().to_proto()))
                    .await
                {
                    tracing::warn!(attempt, error = %e, "genesis request failed; retrying");
                    sleep(RESPONSE_TIMEOUT).await;
                    continue;
                }
                match tokio::time::timeout(RESPONSE_TIMEOUT, rx.recv()).await {
                    Ok(Some(response)) if response.genesis_hash.is_empty() => return Ok(()),
                    Ok(Some(response)) => {
                        if let Some(adopted) = self.rp_conf_ask.chain_id.get() {
                            if response.genesis_hash != *adopted {
                                tracing::warn!(
                                    attempt,
                                    shipped = %PrettyPrinter::build_string_bytes(&response.genesis_hash),
                                    adopted = %PrettyPrinter::build_string_bytes(adopted),
                                    "floor-cache response names a genesis hash other than this \
                                     node's chain identity; ignoring it"
                                );
                                continue;
                            }
                        }
                        self.block_dag_storage
                            .record_genesis_hash(response.genesis_hash.clone())?;
                        let genesis_landed = match response.genesis_block {
                            Some(block) => receive_shipped_genesis(
                                &self.block_dag_storage,
                                &self.block_store,
                                &response.genesis_hash,
                                block,
                            )?,
                            None => false,
                        };
                        tracing::info!(
                            genesis_landed,
                            "Genesis learned before inserting the restored blocks"
                        );
                        return Ok(());
                    }
                    Ok(None) => return Ok(()),
                    Err(_) => tracing::warn!(attempt, "genesis request timed out; retrying"),
                }
            }
            Ok(())
        }
        .await;
        // An answer to an earlier attempt would read as the answer to the first
        // page of `request_floor_cache`, which takes this receiver next.
        while rx.try_recv().is_ok() {}
        install_slot(&self.floor_cache_rx, rx, "floor_cache_rx")?;
        outcome?;
        require_genesis_hash(&self.block_dag_storage)
    }

    /// Record the anchor's floor and frontier as this node's own, so the first
    /// block above the anchor inherits them instead of trying to re-derive
    /// finality from history that stops at the anchor.
    ///
    /// This is what makes a restored node able to judge at all. Both entries are
    /// pure functions of the anchor, so accepting them from the peer that served
    /// the anchor adds no trust: that peer already chose the anchor, and every
    /// block below it arrived by hash from the anchor's own ancestry.
    ///
    /// A seed naming a block the download did not reach is refused rather than
    /// written — a floor entry pointing at absent history would turn every later
    /// derivation into a deferral, which is worse than having no seed at all,
    /// because it looks like success.
    fn seed_floor_caches(&self, approved_block: &ApprovedBlock) -> Result<(), CasperError> {
        let Some(seed) = &approved_block.floor_seed else {
            tracing::warn!(
                "LFS restore has no floor seed: this node cannot derive finality above \
                 its anchor and will defer on blocks it cannot judge. The serving peer \
                 predates the seed, or could not derive one."
            );
            return Ok(());
        };

        let anchor = approved_block.candidate.block.block_hash.clone();
        let dag = self.block_dag_storage.get_representation()?;
        for (hash, label) in [
            (&seed.floor_hash, "floor"),
            (&seed.frontier_hash, "frontier"),
        ] {
            if !dag.contains(hash)? {
                tracing::warn!(
                    seeded = %PrettyPrinter::build_string_bytes(hash),
                    kind = label,
                    "Floor seed names a block the sync did not download; discarding the \
                     seed rather than caching a floor this node cannot read"
                );
                return Ok(());
            }
        }

        dag.put_cached_floor(anchor.clone(), seed.floor_hash.clone())?;
        dag.put_cached_frontier(anchor.clone(), seed.frontier_hash.clone())?;
        tracing::info!(
            anchor = %PrettyPrinter::build_string_bytes(&anchor),
            floor = %PrettyPrinter::build_string_bytes(&seed.floor_hash),
            floor_number = seed.floor_number,
            frontier = %PrettyPrinter::build_string_bytes(&seed.frontier_hash),
            frontier_number = seed.frontier_number,
            "Seeded the anchor's finalized floor and frontier from the approved block"
        );
        Ok(())
    }

    async fn populate_dag(
        &self,
        min_height: i64,
        height_map: BTreeMap<i64, HashSet<BlockHash>>,
    ) -> Result<(), CasperError> {
        tracing::info!("Adding blocks for approved state to DAG.");

        let mut inserted = 0usize;

        // Add sorted DAG in order from approved block to oldest
        for hash in blocks_for_dag(&height_map) {
            // NOTE: This is not in original Scala code. Added because we changed block_store
            // to Option<KeyValueBlockStore> to support moving it in create_casper_and_transition_to_running
            let block = self.block_store.get_unsafe(&hash);
            tracing::info!(
                "Adding {}.",
                PrettyPrinter::build_string(CasperMessage::BlockMessage(block.clone()), true)
            );
            self.block_dag_storage.insert(
                &block,
                block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal,
            )?;
            inserted += 1;
        }

        // What the horizon walk will actually see. The requester's `finished`
        // count is not this number — it counts downloads, and anything the
        // height map dropped never reaches the DAG. `min_height` is the
        // requester's bound, reported because the DAG now reaches below it.
        let lowest_height = height_map.keys().next().copied();
        let coverage_from = contiguous_coverage_start(&height_map, min_height);
        if let Some(lowest_held) = coverage_from {
            self.block_dag_storage
                .record_carrier_coverage_from(lowest_held)?;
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
        // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
        // parameter of 3c5d4fe4c; only the retired envelope replay read the adopted policy. It was:
        // git show 14b867d52:casper/src/rust/engine/initializing.rs | sed -n '1725,1725p'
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
            // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29):
            // the call of 3c5d4fe4c. It was:
            // git show 14b867d52:casper/src/rust/engine/initializing.rs | sed -n '1596,1596p'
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
        // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
        // parameter of 3c5d4fe4c. It was:
        // git show 14b867d52:casper/src/rust/engine/initializing.rs | sed -n '1725,1725p'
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
                // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of
                // 2026-11-29): the call of 3c5d4fe4c. It was:
                // git show 14b867d52:casper/src/rust/engine/initializing.rs | sed -n '1652,1652p'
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

    /// Replay genesis block to populate its mergeable channel cache entry.
    /// Genesis is special because it starts from empty state.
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
        // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
        // replay runs through `replay_compute_state`, as in 3c5d4fe4c. `proto_util::legacy_deploys`
        // returns the refusal of the retired envelope replay for an offered entry, so the verdicts
        // stay the same. It was:
        // git show 14b867d52:casper/src/rust/engine/initializing.rs | sed -n '1687,1697p'
        let result = match proto_util::legacy_deploys(deploys) {
            Ok(legacy_deploys) => {
                self.runtime_manager
                    .replay_compute_state(
                        &pre_state_hash,
                        legacy_deploys,
                        system_deploys,
                        &block_data,
                        None, // No invalid blocks for genesis
                        true, // isGenesis = true
                    )
                    .await
            }
            Err(refusal) => Err(refusal),
        };

        // A replay failure or state mismatch means the mergeable channel
        // store would be silently incomplete — a consensus hazard once the
        // node is Running. Fail bootstrap loudly instead.
        let computed_post_state = result.map_err(|e| {
            CasperError::RuntimeError(format!(
                "Genesis block replay failed while populating mergeable channel cache: {:?}",
                e
            ))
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
    // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
    // signature of 3c5d4fe4c; only the retired envelope replay read the adopted policy. It was:
    // git show 14b867d52:casper/src/rust/engine/initializing.rs | sed -n '1722,1726p'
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
            block.body.state.pre_state_hash.clone()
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
        // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
        // replay runs through `replay_compute_state`, as in 3c5d4fe4c. `proto_util::legacy_deploys`
        // returns the refusal of the retired envelope replay for an offered entry, so the verdicts
        // stay the same. It was:
        // git show 14b867d52:casper/src/rust/engine/initializing.rs | sed -n '1767,1779p'
        let result = match proto_util::legacy_deploys(deploys) {
            Ok(legacy_deploys) => {
                self.runtime_manager
                    .replay_compute_state(
                        &pre_state_hash,
                        legacy_deploys,
                        system_deploys,
                        &block_data,
                        Some(invalid_blocks_map),
                        is_genesis,
                    )
                    .await
            }
            Err(refusal) => Err(refusal),
        };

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
        min_state_block_number: Option<i64>,
        the_init: Arc<
            dyn Fn() -> Pin<Box<dyn Future<Output = Result<(), CasperError>> + Send>> + Send + Sync,
        >,
    ) -> Result<(), CasperError> {
        let ab = approved_block.candidate.block.clone();
        let genesis_post_state_hash = ab.body.state.post_state_hash.clone();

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
            casper_shard_conf,
            ab,
            self.heartbeat_signal_ref.clone(),
        )
        .await?;

        tracing::info!(
            "create_casper_and_transition_to_running: MultiParentCasper instance created"
        );

        // Replay blocks to populate the mergeable channel cache. Needed for
        // multi-parent block validation: any block whose mergeable-channel
        // metadata predates this node's LFS sync must be replayed against the
        // stored post-state so `RuntimeManager::load_mergeable_channels`
        // succeeds during validation.
        //
        // Changed by the dev merge of 2026-11-18 (DR-138): dev removed the
        // mergeable-entry exchange (a6f7fedd8), so this replay is the only path
        // that fills the cache after a restore. It is a no-op when the cache is
        // already warm.
        // Merge of dev (EPOCH-004): dev's `lfs_block_requester::stream` now
        // routes `MergeableEntryResponse` messages through
        // `mergeable_message_rx` to populate the cache during sync, which
        // covers most of the same ground. This explicit replay is the
        // defensive companion path — it catches any block whose mergeable
        // entry was missed by the streaming response (e.g. a peer that
        // didn't ship one), and is a no-op when the cache is already warm.
        // Bounded by the state floor, not the block floor: the replay executes
        // blocks, so it must not walk below the history the horizon sync just
        // imported, and a block below the parent reach is never merged on.
        // Changed by the ca-canary merge of 2026-11-25 (6aa4da470, #1059): a node
        // that resumes from a stored approved block within the window passes no
        // state floor and skips this replay, as on ca-canary. It was:
        // self.replay_blocks_for_mergeable_channels(
        //     casper.adopted_resource_policy.as_ref(),
        //     min_state_block_number,
        // )
        // .await?;
        if let Some(min_state_block_number) = min_state_block_number {
            // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29):
            // the call passes the approved block, as in 3c5d4fe4c; only the retired envelope replay
            // read the adopted policy. It was:
            // sed -n '2016,2020p' ~/.claude/plans/ca-merge-d123-pre-apply/casper__src__rust__engine__initializing.rs
            self.replay_blocks_for_mergeable_channels(approved_block, min_state_block_number)
                .await?;
        }
        let _ = self.estimator.lock().unwrap().take();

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

        // Guard joiners (first-time connections requesting an approved block from
        // peers) against config drift: the node's local native-token-* values
        // must match what this network baked into the TokenMetadata contract at
        // genesis. See casper/src/rust/util/token_metadata_check.rs for details.
        crate::rust::util::token_metadata_check::verify_token_metadata_matches_config(
            &self.runtime_manager,
            &genesis_post_state_hash,
            &self.casper_shard_conf.native_token_name,
            &self.casper_shard_conf.native_token_symbol,
            self.casper_shard_conf.native_token_decimals,
        )
        .await?;

        self.transport_layer
            .send_fork_choice_tip_request(&self.connections_cell, &self.rp_conf_ask)
            .await
            .map_err(CasperError::CommError)?;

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
        Ok(self.block_store.contains(block_hash)?)
    }

    fn get_block_from_store(&self, block_hash: &BlockHash) -> BlockMessage {
        self.block_store.get_unsafe(block_hash)
    }

    fn put_block_to_store(
        &mut self,
        block_hash: BlockHash,
        block: &BlockMessage,
    ) -> Result<(), CasperError> {
        Ok(self.block_store.put(block_hash, block)?)
    }

    fn validate_block(&self, block: &BlockMessage) -> bool { (self.validate_block_fn)(block) }
}

/// Wrapper struct for block request operations
pub struct BlockRequesterWrapper<'a, T: TransportLayer> {
    transport_layer: &'a T,
    connections_cell: &'a ConnectionsCell,
    rp_conf_ask: &'a RPConf,
    block_store: KeyValueBlockStore,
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
            block_store,
            validate_block_fn,
        }
    }
}

/// Wrapper struct for tuple space request operations
pub struct TupleSpaceRequester<'a, T: TransportLayer> {
    transport_layer: &'a T,
    rp_conf_ask: &'a RPConf,
}

impl<'a, T: TransportLayer> TupleSpaceRequester<'a, T> {
    pub fn new(transport_layer: &'a T, rp_conf_ask: &'a RPConf) -> Self {
        Self {
            transport_layer,
            rp_conf_ask,
        }
    }
}

// Implement TupleSpaceRequesterOps trait for the wrapper struct
#[async_trait]
impl<T: TransportLayer + Send + Sync> TupleSpaceRequesterOps for TupleSpaceRequester<'_, T> {
    async fn request_for_store_item(
        &self,
        path: &StatePartPath,
        page_size: i32,
    ) -> Result<(), CasperError> {
        let message = StoreItemsMessageRequest {
            start_path: path.clone(),
            skip: 0,
            take: page_size,
        };

        let message_proto = message.to_proto();

        self.transport_layer
            .send_to_bootstrap(self.rp_conf_ask, Arc::new(message_proto))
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
}

impl<'a, T: TransportLayer> HorizonRequester<'a, T> {
    pub fn new(transport_layer: &'a T, rp_conf_ask: &'a RPConf) -> Self {
        Self {
            transport_layer,
            rp_conf_ask,
        }
    }
}

#[async_trait]
impl<T: TransportLayer + Send + Sync>
    crate::rust::engine::lfs_horizon_requester::HorizonRequesterOps for HorizonRequester<'_, T>
{
    async fn request_for_horizon_chunk(
        &self,
        path: &StatePartPath,
        page_size: i32,
    ) -> Result<(), CasperError> {
        let message = StoreItemsMessageRequest {
            start_path: path.clone(),
            skip: 0,
            take: page_size,
        };
        let message_proto = message.to_proto();
        self.transport_layer
            .send_to_bootstrap(self.rp_conf_ask, Arc::new(message_proto))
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

/// The blocks the restored DAG must hold, highest height first.
///
/// The height map is the requester's own record of what it downloaded and
/// validated, and it fetched each of those because something needs it — it
/// reaches below its own bound to pick up the parents of every latest message.
/// A second bound applied here can only disagree with the first, and the DAG
/// then holds blocks whose parents it threw away.
fn blocks_for_dag(height_map: &BTreeMap<i64, HashSet<BlockHash>>) -> Vec<BlockHash> {
    height_map
        .iter()
        .rev()
        .flat_map(|(_, hashes)| hashes.iter().cloned())
        .collect()
}

#[cfg(test)]
mod horizon_required_height_tests {
    use super::horizon_required_height;

    #[test]
    fn with_body_gc_subtracts_full_citation_plus_lifespan() {
        // floor=1000, max_parent_depth=10, buffer=25, lifespan=300 → 1000 - 335 = 665
        assert_eq!(horizon_required_height(1000, 10, 25, 300, true), 665);
    }

    #[test]
    fn without_body_gc_uses_only_citation_depth() {
        // Same peer_floor, body GC off: lifespan drops out.
        assert_eq!(horizon_required_height(1000, 10, 25, 300, false), 965);
    }

    #[test]
    fn small_floor_is_handled_without_underflow() {
        // Peer at a very early floor: the probe is permissive (required
        // height may be negative, which any real latest-message satisfies).
        assert_eq!(horizon_required_height(50, 10, 25, 300, true), -285);
    }

    #[test]
    fn unlimited_max_parent_depth_makes_the_probe_inert() {
        // When max_parent_depth is the "unlimited" sentinel, required_height
        // becomes a very large negative number (peer_floor - i32::MAX - …),
        // which any real latest-message satisfies. The probe does not fire.
        let required = horizon_required_height(1000, i32::MAX, 25, 300, true);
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
        assert_eq!(horizon_required_height(-1, 10, 25, 300, true), -336);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hash(tag: &[u8]) -> BlockHash { BlockHash::from(tag.to_vec()) }

    /// Shipped floor entries are written only for blocks this node asked about
    /// AND holds. Anything else in the response is a peer trying to seed
    /// finality for blocks outside the window — ignored, not an error, so a
    /// partially-covering response still lands everything legitimate.
    #[test]
    fn shipped_floor_entries_apply_only_to_solicited_held_blocks() {
        use block_storage::rust::dag::block_metadata_store::BlockMetadataStore;
        use models::rust::casper::protocol::casper_message::FloorCacheEntry;
        use parking_lot::RwLock as PlRwLock;
        use rspace_plus_plus::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore;
        use shared::rust::store::key_value_typed_store_impl::KeyValueTypedStoreImpl;

        let held = BlockHash::from(vec![0x11; 32]);
        let unheld = BlockHash::from(vec![0x22; 32]);
        let floor = BlockHash::from(vec![0x33; 32]);

        let mut dag_set = imbl::HashSet::new();
        dag_set.insert(held.clone());
        dag_set.insert(floor.clone());
        let dag = block_storage::rust::dag::block_dag_key_value_storage::DagFixture {
            history: None,
            view_sequence: u64::MAX,
            pruning_cutoff: 0,
            view_max_height: None,
            dag_set,
            latest_messages_map: imbl::HashMap::new(),
            child_map: imbl::HashMap::new(),
            height_map: imbl::OrdMap::new(),
            block_number_map: imbl::HashMap::new(),
            main_parent_map: imbl::HashMap::new(),
            self_justification_map: imbl::HashMap::new(),
            last_finalized_block_hash: prost::bytes::Bytes::new(),
            finalized_blocks_set: imbl::HashSet::new(),
            block_metadata_index: Arc::new(PlRwLock::new(BlockMetadataStore::new(
                KeyValueTypedStoreImpl::new(Arc::new(InMemoryKeyValueStore::new())),
            ))),
            floor_index: KeyValueTypedStoreImpl::new(Arc::new(InMemoryKeyValueStore::new())),
            frontier_index: KeyValueTypedStoreImpl::new(Arc::new(InMemoryKeyValueStore::new())),
            lifecycle: Arc::new(parking_lot::RwLock::new(
                block_storage::rust::dag::deploy_lifecycle_types::DeployLifecycleTables::in_memory(
                ),
            )),
            carrier_index: Arc::new(parking_lot::RwLock::new(
                block_storage::rust::dag::carrier_index::CarrierIndex::in_memory(),
            )),
        }
        .build();

        let entry = |hash: &BlockHash| FloorCacheEntry {
            block_hash: hash.clone(),
            floor_hash: floor.clone(),
            frontier_hash: floor.clone(),
        };
        let solicited = HashSet::from([held.clone(), unheld.clone()]);
        let written = apply_floor_cache_entries(&dag, &solicited, vec![
            entry(&held),
            entry(&unheld),
            entry(&BlockHash::from(vec![0x44; 32])),
        ])
        .expect("apply");

        assert_eq!(
            written, 1,
            "only the solicited AND held block is written; the unheld and the \
             unsolicited entries are ignored"
        );
        assert_eq!(
            dag.get_cached_floor(&held).expect("read"),
            Some(floor.clone()),
            "the held block's floor landed in the same cache its own validation \
             would have filled"
        );
        assert_eq!(
            dag.get_cached_floor(&unheld).expect("read"),
            None,
            "a peer cannot seed finality for a block this node does not hold"
        );
    }

    /// The anchor's seed is written moments earlier and verified against this
    /// same rule, then solicited like every other restored block.
    #[test]
    fn a_shipped_entry_naming_unheld_history_is_refused_and_never_replaces_a_seed() {
        use block_storage::rust::dag::block_metadata_store::BlockMetadataStore;
        use models::rust::casper::protocol::casper_message::FloorCacheEntry;
        use parking_lot::RwLock as PlRwLock;
        use rspace_plus_plus::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore;
        use shared::rust::store::key_value_typed_store_impl::KeyValueTypedStoreImpl;

        let anchor = BlockHash::from(vec![0x11; 32]);
        let band = BlockHash::from(vec![0x12; 32]);
        let seeded_floor = BlockHash::from(vec![0x13; 32]);
        let below_horizon = BlockHash::from(vec![0x99; 32]);

        let mut dag_set = imbl::HashSet::new();
        dag_set.insert(anchor.clone());
        dag_set.insert(band.clone());
        dag_set.insert(seeded_floor.clone());
        let dag = block_storage::rust::dag::block_dag_key_value_storage::DagFixture {
            history: None,
            view_sequence: u64::MAX,
            pruning_cutoff: 0,
            view_max_height: None,
            dag_set,
            latest_messages_map: imbl::HashMap::new(),
            child_map: imbl::HashMap::new(),
            height_map: imbl::OrdMap::new(),
            block_number_map: imbl::HashMap::new(),
            main_parent_map: imbl::HashMap::new(),
            self_justification_map: imbl::HashMap::new(),
            last_finalized_block_hash: prost::bytes::Bytes::new(),
            finalized_blocks_set: imbl::HashSet::new(),
            block_metadata_index: Arc::new(PlRwLock::new(BlockMetadataStore::new(
                KeyValueTypedStoreImpl::new(Arc::new(InMemoryKeyValueStore::new())),
            ))),
            floor_index: KeyValueTypedStoreImpl::new(Arc::new(InMemoryKeyValueStore::new())),
            frontier_index: KeyValueTypedStoreImpl::new(Arc::new(InMemoryKeyValueStore::new())),
            lifecycle: Arc::new(parking_lot::RwLock::new(
                block_storage::rust::dag::deploy_lifecycle_types::DeployLifecycleTables::in_memory(
                ),
            )),
            carrier_index: Arc::new(parking_lot::RwLock::new(
                block_storage::rust::dag::carrier_index::CarrierIndex::in_memory(),
            )),
        }
        .build();

        dag.put_cached_floor(anchor.clone(), seeded_floor.clone())
            .expect("seed the anchor");
        dag.put_cached_frontier(anchor.clone(), seeded_floor.clone())
            .expect("seed the anchor");

        let solicited = HashSet::from([anchor.clone(), band.clone()]);
        let written = apply_floor_cache_entries(&dag, &solicited, vec![
            FloorCacheEntry {
                block_hash: band.clone(),
                floor_hash: below_horizon.clone(),
                frontier_hash: below_horizon.clone(),
            },
            FloorCacheEntry {
                block_hash: anchor.clone(),
                floor_hash: below_horizon.clone(),
                frontier_hash: below_horizon.clone(),
            },
        ])
        .expect("apply");

        assert_eq!(
            written, 0,
            "an entry pointing at history the node never downloaded is refused"
        );
        assert_eq!(
            dag.get_cached_floor(&band).expect("read"),
            None,
            "no entry is better than one whose walk cannot terminate"
        );
        assert_eq!(
            dag.get_cached_floor(&anchor).expect("read"),
            Some(seeded_floor),
            "the verified seed survives the peer's answer for the same block"
        );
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
            selected.first(),
            Some(&tip),
            "highest height first: inserting descending keeps each sender's latest \
             message at its highest sequence number"
        );
    }

    /// The shipped genesis must land only when it verifies against the
    /// learned register: claimed hash equals the register AND the content
    /// re-hashes to it. A verified copy is stored and inserted finalized
    /// without moving the LFB off the anchor; anything else is refused and
    /// leaves no trace.
    #[test]
    fn shipped_genesis_lands_verified_and_finalized_without_moving_the_lfb() {
        use block_storage::rust::dag::block_dag_key_value_storage::{
            BlockDagKeyValueStorage, InsertMode,
        };
        use models::rust::block_implicits::get_random_block;
        use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;

        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut kvm = InMemoryStoreManager::new();
            let dag_storage = BlockDagKeyValueStorage::new(&mut kvm).await.unwrap();
            let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm).await.unwrap();

            let anchor = get_random_block(
                Some(5),
                None,
                None,
                None,
                None,
                None,
                None,
                Some(vec![BlockHash::from(vec![0xaa; 32])]),
                None,
                None,
                None,
                Some(vec![]),
                None,
                None,
            );
            dag_storage.insert(&anchor, InsertMode::Approved).unwrap();

            let mut genesis = get_random_block(
                Some(0),
                None,
                None,
                None,
                None,
                None,
                None,
                Some(vec![]),
                Some(vec![]),
                None,
                None,
                Some(vec![]),
                None,
                None,
            );
            genesis.block_hash = crate::rust::util::proto_util::hash_block(&genesis);
            dag_storage
                .record_genesis_hash(genesis.block_hash.clone())
                .unwrap();

            let landed = receive_shipped_genesis(
                &dag_storage,
                &block_store,
                &genesis.block_hash.clone(),
                genesis.clone(),
            )
            .expect("receive_shipped_genesis");
            assert!(landed, "a verified genesis copy must land");

            let dag = dag_storage.get_representation().unwrap();
            assert!(
                dag.contains(&genesis.block_hash).unwrap(),
                "genesis enters the DAG"
            );
            assert!(
                dag.is_finalized(&genesis.block_hash).unwrap(),
                "genesis is finalized by definition"
            );
            assert_eq!(
                dag.last_finalized_block(),
                anchor.block_hash,
                "landing genesis must not move the LFB off the anchor"
            );
            assert!(
                block_store.get(&genesis.block_hash).unwrap().is_some(),
                "the block body is stored"
            );

            // A copy whose CONTENT does not re-hash to the register is refused
            // even though its claimed hash matches: the claimed field is what
            // a lying peer controls.
            let mut kvm2 = InMemoryStoreManager::new();
            let dag_storage2 = BlockDagKeyValueStorage::new(&mut kvm2).await.unwrap();
            let block_store2 = KeyValueBlockStore::create_from_kvm(&mut kvm2)
                .await
                .unwrap();
            dag_storage2.insert(&anchor, InsertMode::Approved).unwrap();
            dag_storage2
                .record_genesis_hash(genesis.block_hash.clone())
                .unwrap();
            let mut forged = genesis.clone();
            forged.shard_id = "forged".to_string();
            forged.block_hash = genesis.block_hash.clone();
            let landed = receive_shipped_genesis(
                &dag_storage2,
                &block_store2,
                &genesis.block_hash.clone(),
                forged,
            )
            .expect("refusal is not an error");
            assert!(!landed, "a forged copy must be refused");
            let dag2 = dag_storage2.get_representation().unwrap();
            assert!(
                !dag2.contains(&genesis.block_hash).unwrap(),
                "a refused copy leaves no trace in the DAG"
            );
            assert!(
                block_store2.get(&genesis.block_hash).unwrap().is_none(),
                "a refused copy leaves no trace in the block store"
            );
        });
    }

    /// An anchor just above genesis puts genesis inside the downloaded window,
    /// so it reaches the DAG as an ordinary block before the shipped copy
    /// arrives.
    #[test]
    fn genesis_inside_the_restore_window_is_finalized() {
        use block_storage::rust::dag::block_dag_key_value_storage::{
            BlockDagKeyValueStorage, InsertMode,
        };
        use models::rust::block_implicits::get_random_block;
        use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;

        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut kvm = InMemoryStoreManager::new();
            let dag_storage = BlockDagKeyValueStorage::new(&mut kvm).await.unwrap();
            let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm).await.unwrap();

            let mut genesis = get_random_block(
                Some(0),
                None,
                None,
                None,
                None,
                None,
                None,
                Some(vec![]),
                Some(vec![]),
                None,
                None,
                Some(vec![]),
                None,
                None,
            );
            genesis.block_hash = crate::rust::util::proto_util::hash_block(&genesis);

            let anchor = get_random_block(
                Some(1),
                None,
                None,
                None,
                None,
                None,
                None,
                Some(vec![genesis.block_hash.clone()]),
                None,
                None,
                None,
                Some(vec![]),
                None,
                None,
            );
            dag_storage.insert(&anchor, InsertMode::Approved).unwrap();
            dag_storage.insert(&genesis, InsertMode::Normal).unwrap();
            dag_storage
                .record_genesis_hash(genesis.block_hash.clone())
                .unwrap();

            let landed = receive_shipped_genesis(
                &dag_storage,
                &block_store,
                &genesis.block_hash.clone(),
                genesis.clone(),
            )
            .expect("receive_shipped_genesis");
            assert!(landed, "a verified genesis copy must land");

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

    /// A restore anchored above genesis holds no height-0 block, so it knows
    /// its chain identity only when it learned the genesis hash.
    #[test]
    fn a_restore_without_a_genesis_hash_fails() {
        use block_storage::rust::dag::block_dag_key_value_storage::{
            BlockDagKeyValueStorage, InsertMode,
        };
        use models::rust::block_implicits::get_random_block;
        use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;

        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut kvm = InMemoryStoreManager::new();
            let dag_storage = BlockDagKeyValueStorage::new(&mut kvm).await.unwrap();
            let anchor = get_random_block(
                Some(5),
                None,
                None,
                None,
                None,
                None,
                None,
                Some(vec![BlockHash::from(vec![0xaa; 32])]),
                None,
                None,
                None,
                Some(vec![]),
                None,
                None,
            );
            dag_storage.insert(&anchor, InsertMode::Approved).unwrap();

            assert!(require_genesis_hash(&dag_storage).is_err());

            dag_storage
                .record_genesis_hash(BlockHash::from(vec![0x01; 32]))
                .unwrap();
            assert!(require_genesis_hash(&dag_storage).is_ok());
        });
    }

    #[test]
    fn a_genesis_anchored_restore_has_its_genesis_hash() {
        use block_storage::rust::dag::block_dag_key_value_storage::{
            BlockDagKeyValueStorage, InsertMode,
        };
        use models::rust::block_implicits::get_random_block;
        use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;

        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut kvm = InMemoryStoreManager::new();
            let dag_storage = BlockDagKeyValueStorage::new(&mut kvm).await.unwrap();
            let genesis = get_random_block(
                Some(0),
                None,
                None,
                None,
                None,
                None,
                None,
                Some(vec![]),
                Some(vec![]),
                None,
                None,
                Some(vec![]),
                None,
                None,
            );
            dag_storage.insert(&genesis, InsertMode::Approved).unwrap();

            assert!(require_genesis_hash(&dag_storage).is_ok());
            assert_eq!(
                dag_storage.genesis_hash().unwrap(),
                Some(genesis.block_hash.clone())
            );
        });
    }

    /// A restore publishes its genesis hash before the replay. A conflict with
    /// an identity adopted from the bootstrap is a failure that no retry fixes.
    #[test]
    fn a_restore_publishes_its_genesis_hash_and_does_not_retry_a_conflict() {
        use block_storage::rust::dag::block_dag_key_value_storage::BlockDagKeyValueStorage;
        use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;

        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut kvm = InMemoryStoreManager::new();
            let dag_storage = BlockDagKeyValueStorage::new(&mut kvm).await.unwrap();
            let genesis = hash(&[0x01; 32]);

            let unknown = ChainIdCell::unknown();
            assert!(establish_chain_identity(&dag_storage, &unknown).is_err());
            assert!(unknown.get().is_none());

            dag_storage.record_genesis_hash(genesis.clone()).unwrap();
            establish_chain_identity(&dag_storage, &unknown).unwrap();
            assert_eq!(unknown.get(), Some(&genesis));

            let adopted = ChainIdCell::known(hash(&[0x02; 32]));
            let conflict = establish_chain_identity(&dag_storage, &adopted).unwrap_err();
            assert!(is_permanent_restore_failure(&conflict));
            assert!(!is_permanent_restore_failure(&CasperError::RuntimeError(
                "a transient failure".to_string()
            )));
        });
    }
}
