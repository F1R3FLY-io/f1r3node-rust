// See casper/src/main/scala/coop/rchain/casper/engine/Running.scala

use std::collections::HashSet;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use block_storage::rust::dag::block_dag_key_value_storage::KeyValueDagRepresentation;
use comm::rust::peer_node::PeerNode;
use comm::rust::rp::connect::ConnectionsCell;
use comm::rust::rp::rp_conf::RPConf;
use comm::rust::transport::transport_layer::TransportLayer;
use models::rust::block_hash::BlockHash;
use models::rust::casper::pretty_printer::PrettyPrinter;
use models::rust::casper::protocol::casper_message::{
    self, AnchorProof, ApprovedBlock, ApprovedBlockCandidate, BlockMessage, BlockPrunedResponse,
    BlockRequest, CasperMessage, HasBlock, HasBlockRequest, StoreItemsMessageRequest,
    StoreItemsPrunedResponse, StoreValuePart, StoreValuePartRequest,
};
use models::rust::casper::protocol::packet_type_tag::encoded_block_message_packet;
use rspace_plus_plus::rspace::errors::RadixTreeError;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::state::exporters::rspace_exporter_items::RSpaceExporterItems;
use rspace_plus_plus::rspace::state::rspace_exporter::{RSpaceExporter, RSpaceExporterInstance};
use shared::rust::store::key_value_store::MissingBlockContext;
use tokio::sync::mpsc;

use crate::rust::blocks::ingest::block_ingest::IngestHandle;
use crate::rust::blocks::ingest::checked_block::IntegrityFailure;
use crate::rust::blocks::ingest::peer_reputation::Strike;
use crate::rust::blocks::ingest::receipt_verifier::{ReceiptRefusal, ReceiptVerifier};
use crate::rust::casper::MultiParentCasper;
use crate::rust::engine::casper_launch::CasperLaunch;
use crate::rust::engine::engine::{self, Engine};
use crate::rust::engine::engine_cell::EngineCell;
use crate::rust::engine::initializing::{horizon_verdict, latest_message_height};
use crate::rust::engine::snapshot_chunk_sync::SnapshotChunkSyncDriver;
use crate::rust::engine::snapshot_chunk_wire::{
    handle_get_snapshot_chunk_request, handle_has_snapshot_request,
};
use crate::rust::engine::state_export_limiter::{
    StateExportLimiter, MAX_PENDING_REQUESTS_PER_PEER, QUEUED_STREAM_BYTES_BUDGET,
    QUEUED_STREAM_BYTES_PER_PEER,
};
use crate::rust::engine::wal_payload_wire::{
    handle_get_wal_payload_request, handle_has_wal_payload_request,
};
use crate::rust::errors::CasperError;
use crate::rust::metrics_constants::{
    BLOCK_HASH_RECEIVED_METRIC, BLOCK_INGEST_LANE_DROPS_METRIC, BLOCK_INGEST_METRICS_SOURCE,
    BLOCK_INGEST_PEER_REPUTATION_DROPPED_MESSAGES_METRIC, BLOCK_REQUEST_RECEIVED_METRIC,
    RUNNING_METRICS_SOURCE,
};
use crate::rust::util::rspace_history_horizon::{
    compute_forward_horizon_roots_cached, StateRootsCache,
};

/// Largest `skip` and `take` a `StoreItemsMessageRequest` may carry. Honest
/// requesters page with `skip = 0` and at most this many items, so anything
/// outside the bound is a hostile request for an unbounded trie export.
pub const STORE_ITEMS_REQUEST_MAX_PAGE: i32 = 1024;

const _: () = assert!(
    crate::rust::engine::lfs_tuple_space_requester::PAGE_SIZE <= STORE_ITEMS_REQUEST_MAX_PAGE
        && crate::rust::engine::lfs_horizon_requester::PAGE_SIZE <= STORE_ITEMS_REQUEST_MAX_PAGE
);

/// Phase 7b-1 (2026-08-27): snapshot chunk-fetch context threaded
/// through the running engine's packet dispatch.  Optional so
/// nodes without a snapshot backing store don't have to wire it up.
///
/// * `sync_driver` — the joiner-side orchestrator that admits
///   incoming `SnapshotChunkResponse` / `HasSnapshot` replies via
///   its handler hooks.
/// * `snapshot_dir` — on-disk directory where completed snapshots
///   are materialized.
/// * `snapshot_merkle_roots` — shared cache populated by the
///   finalization effect; keyed by block hash, each entry
///   is `(atomic_root, merkle_root)`.
#[derive(Clone)]
pub struct SnapshotChunkContext {
    pub sync_driver: Arc<SnapshotChunkSyncDriver>,
    pub snapshot_dir: std::path::PathBuf,
    pub snapshot_merkle_roots:
        Arc<tokio::sync::RwLock<std::collections::HashMap<Vec<u8>, ([u8; 32], [u8; 32])>>>,
}

/// Phase 7b-2 WAL payload-fetch context installed on the running
/// engine.  Mirror of [`SnapshotChunkContext`] for the between-
/// snapshot payload-fetch flow.
///
/// Fields:
/// * `sync_driver` — the joiner-side driver that owns the retriever
///   + per-hash source map + global blacklist.  Receives incoming
///   `WalPayloadResponse` / `HasWalPayload` replies via its
///   `on_payload_response` / `on_has_wal_payload` hooks.
/// * `payload_lookup` — the backing store used to serve outbound
///   `GetWalPayloadRequest` / `HasWalPayloadRequest` responses.
///   Trait-object so operators can plug in an in-memory,
///   directory-backed, or hybrid impl without touching the dispatch
///   path.
/// * `tick_stop` — optional handle raised by the block-processing
///   catch-up path when the joiner has consumed the head block;
///   causes the `spawn_periodic_tick` task to exit cleanly at its
///   next select boundary.  `None` on nodes that never installed
///   a tick loop (observer nodes, tests that skip recovery_context).
#[derive(Clone)]
pub struct WalPayloadContext {
    pub sync_driver: Arc<crate::rust::engine::wal_payload_sync::WalPayloadSyncDriver>,
    pub payload_lookup: Arc<dyn crate::rust::engine::wal_payload_server::PayloadLookup>,
    pub tick_stop: Option<crate::rust::engine::wal_payload_sync::WalPayloadTickStop>,
}

impl WalPayloadContext {
    /// Boot-pipeline convenience constructor: build a
    /// `WalPayloadContext` for a node identified by its
    /// [`RuntimeManager`](crate::rust::util::rholang::runtime_manager::RuntimeManager).
    ///
    /// Allocates a fresh
    /// [`WalPayloadRetriever`](crate::rust::engine::wal_payload_retriever::WalPayloadRetriever)
    /// and
    /// [`WalPayloadSyncDriver`](crate::rust::engine::wal_payload_sync::WalPayloadSyncDriver),
    /// reads the shared
    /// [`RuntimeManager.payload_store`](crate::rust::util::rholang::runtime_manager::RuntimeManager::payload_store)
    /// slot for the serving-side
    /// [`PayloadLookup`](crate::rust::engine::wal_payload_server::PayloadLookup),
    /// and sets `tick_stop: None` (the tick loop is spawned later
    /// by the transition code that has `ConnectionsCell` in hand).
    ///
    /// # Fallback for an unpopulated `payload_store` slot
    ///
    /// Production boots populate `payload_store` with a
    /// `DirectoryPayloadStore` pointing at
    /// `<data-dir>/wal_payload_store/`.  Test harnesses that
    /// skip that pipeline leave the slot `None`; this constructor
    /// then falls back to an empty
    /// [`InMemoryPayloadStore`](crate::rust::engine::wal_payload_server::InMemoryPayloadStore),
    /// which answers `UnknownPayload` for every request.  Safe-
    /// inert: a joiner asking this node won't get served, but
    /// the dispatch path won't crash.
    pub async fn from_runtime_manager(
        runtime_manager: &crate::rust::util::rholang::runtime_manager::RuntimeManager,
    ) -> Self {
        use crate::rust::engine::wal_payload_retriever::WalPayloadRetriever;
        use crate::rust::engine::wal_payload_server::{InMemoryPayloadStore, PayloadLookup};
        use crate::rust::engine::wal_payload_sync::WalPayloadSyncDriver;
        let retriever = Arc::new(WalPayloadRetriever::new());
        let sync_driver = Arc::new(WalPayloadSyncDriver::new(Arc::clone(&retriever)));
        let payload_lookup: Arc<dyn PayloadLookup> =
            match runtime_manager.payload_store.read().await.as_ref() {
                Some(b) => b.lookup.clone(),
                None => Arc::new(InMemoryPayloadStore::new()),
            };
        Self {
            sync_driver,
            payload_lookup,
            tick_stop: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastFinalizedBlockNotFoundError;

impl std::fmt::Display for LastFinalizedBlockNotFoundError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Last finalized block not found in the block storage.")
    }
}

impl std::error::Error for LastFinalizedBlockNotFoundError {}

/// Asks every connected peer for its tips, with this node's recovery intent.
pub async fn send_recovery_intent<T: TransportLayer + Send + Sync + ?Sized>(
    transport: &T,
    connections_cell: &ConnectionsCell,
    conf: &RPConf,
    intent: casper_message::RecoveryIntent,
) -> Result<(), CasperError> {
    let request = casper_message::ForkChoiceTipRequest {
        recovery_intent: Some(intent),
    };
    transport
        .send_message_to_peers(connections_cell, conf, Arc::new(request.to_proto()), None)
        .await?;
    metrics::counter!(
        crate::rust::metrics_constants::RECOVERY_INTENTS_SENT_METRIC,
        "source" => crate::rust::metrics_constants::CASPER_METRICS_SOURCE
    )
    .increment(1);
    Ok(())
}

/**
 * As we introduced synchrony constraint - there might be situation when node is stuck.
 * As an edge case with `sync = 0.99`, if node misses the block that is the last one to meet sync constraint,
 * it has no way to request it after it was broadcasted. So it will never meet synchrony constraint.
 * To mitigate this issue we can update fork choice tips if current fork-choice tip has old timestamp,
 * which means node does not propose new blocks and no new blocks were received recently.
 */
pub async fn update_fork_choice_tips_if_stuck<T: TransportLayer + Send + Sync>(
    engine_cell: &EngineCell,
    transport: &Arc<T>,
    connections_cell: &ConnectionsCell,
    conf: &RPConf,
    delay_threshold: Duration,
) -> Result<(), CasperError> {
    // Get engine from engine cell
    let engine = engine_cell.get().await;

    // Check if we have casper
    if let Some(casper) = engine.with_casper() {
        // A recovering validator asks every connected peer again each check,
        // so peers that connected since, or missed it, commit too.
        if let Some(intent) = casper.recovery_intent()? {
            send_recovery_intent(transport.as_ref(), connections_cell, conf, intent).await?;
        }
        // Get latest messages from block dag
        let latest_messages = casper.block_dag().await?.latest_message_hashes();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;

        // Check if any latest message is recent
        let mut has_recent_latest_message = false;
        for (_, block_hash) in latest_messages.iter() {
            if let Ok(Some(block)) = casper.block_store().get(block_hash) {
                let block_timestamp = block.header.timestamp;
                if (now - block_timestamp) < delay_threshold.as_millis() as i64 {
                    has_recent_latest_message = true;
                    break;
                }
            }
        }

        // If stuck, request fork choice tips
        let stuck = !has_recent_latest_message;
        if stuck {
            tracing::info!(
                "Requesting tips update as newest latest message is more than {:?} old. Might be network is faulty.",
                delay_threshold
            );
            transport
                .send_fork_choice_tip_request(connections_cell, conf)
                .await?;
        }
    }

    Ok(())
}

/// Judge a prune floor block ingest has recorded. A floor is a claim, from any
/// peer or from this node's own missing body: one at or below this node's
/// latest block is refuted at once; otherwise the bootstrap is asked, and only
/// its confirmation syncs the finalized state again. `launch` enters
/// Initializing from the stored approved block, the path a restart takes.
/// Returns whether it relaunched.
pub async fn sync_state_if_below_horizon<T: TransportLayer + Send + Sync>(
    engine_cell: &EngineCell,
    ingest: &IngestHandle,
    launch: &dyn CasperLaunch,
    transport: &Arc<T>,
    conf: &RPConf,
) -> Result<bool, CasperError> {
    let Some(casper) = engine_cell.get().await.with_casper() else {
        return Ok(false);
    };
    let view = ingest.view();
    if view.below_horizon_confirmed() {
        tracing::warn!(
            "The bootstrap confirms this node has fallen past the block-store GC horizon; \
             syncing the finalized state again"
        );
        ingest.detach_casper().await?;
        launch.launch().await?;
        return Ok(true);
    }
    let Some(prune_floor) = view.below_horizon_floor() else {
        return Ok(false);
    };
    let our_latest = latest_message_height(&casper.block_dag().await?)?;
    if our_latest >= prune_floor {
        tracing::info!(
            prune_floor,
            our_latest_height = our_latest,
            "A reported prune floor does not put this node past the horizon; fetching the \
             blocks it held back again"
        );
        ingest.horizon_refuted().await?;
        return Ok(false);
    }
    if conf.bootstrap.is_none() {
        tracing::info!(
            prune_floor,
            "No bootstrap can confirm a reported prune floor; fetching the blocks it held \
             back again"
        );
        ingest.horizon_refuted().await?;
        return Ok(false);
    }
    let now_ms = view.now_ms();
    if view.horizon_probe_due(now_ms, HORIZON_PROBE_RESEND.as_millis() as u64) {
        tracing::info!(
            prune_floor,
            our_latest_height = our_latest,
            "A reported prune floor is above this node's latest block; asking the bootstrap"
        );
        view.horizon_probe_sent(now_ms);
        transport.request_approved_block(conf, Some(true)).await?;
    }
    Ok(false)
}

const HORIZON_PROBE_RESEND: Duration = Duration::from_secs(10);

#[async_trait]
impl<T: TransportLayer + Send + Sync + Clone + 'static> Engine for Running<T> {
    async fn init(&self) -> Result<(), CasperError> {
        {
            let mut init_called = self.init_called.lock().map_err(|_| {
                CasperError::RuntimeError("Failed to acquire init lock".to_string())
            })?;

            if *init_called {
                return Err(CasperError::RuntimeError(
                    "Init function already called".to_string(),
                ));
            }

            *init_called = true;
        }

        // Call the async init function and await it
        (self.the_init)().await?;
        Ok(())
    }

    async fn handle(&self, peer: PeerNode, msg: CasperMessage) -> Result<(), CasperError> {
        let view = self.ingest.view();
        let unrequested_block_traffic = match &msg {
            CasperMessage::BlockHashMessage(_) => true,
            CasperMessage::BlockMessage(b) => !view.is_solicited(&b.block_hash),
            CasperMessage::HasBlock(h) => !view.is_solicited(&h.hash),
            // A `BlockPrunedResponse` is legitimate only for a hash this
            // node is actually awaiting; an ignored peer's response for any
            // other hash is not the solicited answer to a request and is
            // treated the same way an unsolicited `BlockMessage` is (#1059).
            CasperMessage::BlockPrunedResponse(r) => !view.is_awaited(&r.hash),
            _ => false,
        };
        if unrequested_block_traffic && view.is_ignored(&peer) {
            metrics::counter!(
                BLOCK_INGEST_PEER_REPUTATION_DROPPED_MESSAGES_METRIC,
                "source" => BLOCK_INGEST_METRICS_SOURCE
            )
            .increment(1);
            tracing::debug!("Ignoring block traffic from scored-out peer {}", peer);
            return Ok(());
        }
        match msg {
            CasperMessage::BlockHashMessage(h) => {
                metrics::counter!(BLOCK_HASH_RECEIVED_METRIC, "source" => RUNNING_METRICS_SOURCE)
                    .increment(1);
                self.handle_announcement(peer, h.block_hash, "BlockHashMessage")
            }
            CasperMessage::BlockMessage(b) => {
                if self.is_known(&b.block_hash)? {
                    tracing::debug!(
                        "Ignoring BlockMessage {} from {}",
                        PrettyPrinter::build_string_block_message(&b, true),
                        peer.endpoint.host
                    );
                } else {
                    let block_hash = b.block_hash.clone();
                    let checked = match ReceiptVerifier::shared()
                        .verify(&peer.id.key, b, RUNNING_METRICS_SOURCE, |hash| {
                            self.is_known(hash)
                        })
                        .await
                    {
                        Ok(checked) => checked,
                        Err(ReceiptRefusal::Overloaded) => {
                            metrics::counter!(
                                BLOCK_INGEST_LANE_DROPS_METRIC,
                                "source" => BLOCK_INGEST_METRICS_SOURCE,
                                "lane" => "verification"
                            )
                            .increment(1);
                            tracing::debug!(
                                "Dropping BlockMessage {} from {}: block verification is at capacity",
                                PrettyPrinter::build_string_bytes(&block_hash),
                                peer.endpoint.host
                            );
                            return Ok(());
                        }
                        Err(ReceiptRefusal::KnownCheck(error)) => return Err(error),
                        Err(ReceiptRefusal::AlreadyKnown) => {
                            tracing::debug!(
                                "Skipping BlockMessage {}: another copy passed its check",
                                PrettyPrinter::build_string_bytes(&block_hash)
                            );
                            return Ok(());
                        }
                        Err(ReceiptRefusal::Invalid(failure)) => {
                            let strike = match failure {
                                IntegrityFailure::Malformed => Strike::Malformed,
                                IntegrityFailure::HashMismatch => Strike::HashMismatch,
                            };
                            tracing::warn!(
                                "Refused BlockMessage {} from {}: {:?}",
                                PrettyPrinter::build_string_bytes(&block_hash),
                                peer,
                                failure
                            );
                            self.ingest.misbehaved(peer, strike);
                            return Ok(());
                        }
                    };
                    if let Some(id) = self.casper.get_validator() {
                        if checked.block().sender == id.public_key.bytes {
                            tracing::warn!(
                                "There is another node {} proposing using the same private key as you. Or did you restart your node?",
                                peer
                            );
                        }
                    }
                    tracing::debug!(
                        "Incoming BlockMessage {} from {}",
                        PrettyPrinter::build_string_block_message(checked.block(), true),
                        peer.endpoint.host
                    );
                    self.ingest.deliver(checked, peer);
                }
                Ok(())
            }
            CasperMessage::BlockRequest(br) => {
                metrics::counter!(BLOCK_REQUEST_RECEIVED_METRIC, "source" => RUNNING_METRICS_SOURCE).increment(1);
                self.handle_block_request(peer, br).await
            }

            CasperMessage::HasBlockRequest(hbr) => {
                self.handle_has_block_request(peer, hbr, |hash| self.casper.dag_contains(&hash))
                    .await
            }
            CasperMessage::HasBlock(hb) => self.handle_announcement(peer, hb.hash, "HasBlock"),
            CasperMessage::BlockPrunedResponse(resp) => {
                self.handle_block_pruned_response(peer, resp);
                Ok(())
            }
            CasperMessage::ForkChoiceTipRequest(request) => {
                if let Some(intent) = request.recovery_intent {
                    let validator = PrettyPrinter::build_string_bytes(&intent.validator);
                    if let Err(error) = self.handle_recovery_intent(&peer, intent).await {
                        tracing::warn!(
                            target: crate::rust::recovery::LOG_TARGET,
                            %validator,
                            %peer,
                            %error,
                            "Could not judge a recovery intent"
                        );
                    }
                } else if let Some(intent) = self.casper.recovery_intent()? {
                    // A node asks for tips when it starts running, so it may
                    // not have heard this node's own request.
                    let request = casper_message::ForkChoiceTipRequest {
                        recovery_intent: Some(intent),
                    };
                    self.transport
                        .send_message_to_peer(&self.conf, &peer, Arc::new(request.to_proto()))
                        .await?;
                }
                self.handle_fork_choice_tip_request(peer).await
            }
            CasperMessage::RecoveryAnswer(answer) => self.casper.note_start_answer(answer),
            CasperMessage::ApprovedBlockRequest(abr) => {
                let conf = self.casper.casper_shard_conf();
                let permit = if abr.trim_state
                    && conf.enable_history_pruning
                    && !self.disable_state_exporter
                {
                    let Some(permit) = self.state_export_limiter.try_acquire() else {
                        return engine::send_no_approved_block_available(
                            &self.conf,
                            self.transport.as_ref(),
                            &abr.identifier,
                            peer,
                        )
                        .await;
                    };
                    Some(permit)
                } else {
                    None
                };
                let dag = self.casper.block_dag().await?;
                let last_finalized_block_hash = dag.last_finalized_block();

                // Create approved block from last finalized block
                let last_finalized_block = self
                    .casper
                    .block_store()
                    .get(&last_finalized_block_hash)?
                    .ok_or_else(|| {
                        CasperError::RuntimeError(LastFinalizedBlockNotFoundError.to_string())
                    })?;

                let anchor_proof = if last_finalized_block.header.parents_hash_list.is_empty() {
                    None
                } else {
                    self.anchor_proof(&last_finalized_block, &dag, self.casper.chain_parameters())
                        .await?
                };
                let last_approved_block = ApprovedBlock {
                    candidate: ApprovedBlockCandidate {
                        block: last_finalized_block,
                        required_sigs: 0,
                    },
                    sigs: vec![],
                    anchor_proof,
                };

                let approved_block = if abr.trim_state {
                    // If Last Finalized State is requested return Last Finalized block as Approved block
                    last_approved_block
                } else {
                    // Respond with approved block that this node is started from.
                    // The very first one is genesis, but this node still might start from later block,
                    // so it will not necessary be genesis.
                    self.approved_block.clone()
                };

                if let Some(permit) = permit {
                    let conf = conf.clone();
                    let max_parent_depth = self.casper.chain_parameters().max_parent_depth;
                    let runtime = self.casper.runtime_manager();
                    let block_store = self.casper.block_store().clone();
                    let roots_cache = Arc::clone(&self.export_state_roots);
                    let anchor = approved_block.candidate.block.clone();
                    let peer_id = peer.id.clone();
                    let retained = tokio::task::spawn_blocking(move || {
                        let _permit = permit;
                        let floor = conf.state_retention_floor(
                            anchor.body.state.block_number,
                            max_parent_depth,
                        );
                        let roots = compute_forward_horizon_roots_cached(
                            &dag,
                            &block_store,
                            &anchor,
                            floor,
                            Some(&roots_cache),
                        )?;
                        let root =
                            Blake2b256Hash::from_bytes_prost(&anchor.body.state.post_state_hash);
                        runtime.state_export_leases.reserve(
                            peer_id,
                            anchor.block_hash,
                            root,
                            roots.into_iter().collect(),
                            floor,
                            runtime.history_repo.history_store().as_ref(),
                        )
                    })
                    .await
                    .map_err(|error| CasperError::RuntimeError(error.to_string()))??;
                    if !retained {
                        return engine::send_no_approved_block_available(
                            &self.conf,
                            self.transport.as_ref(),
                            &abr.identifier,
                            peer,
                        )
                        .await;
                    }
                }

                self.handle_approved_block_request(peer, approved_block)
                    .await
            }
            CasperMessage::ApprovedBlock(approved_block) => {
                self.judge_horizon(peer, approved_block).await
            }
            CasperMessage::NoApprovedBlockAvailable(na) => {
                engine::log_no_approved_block_available(&na.node_identifier);
                Ok(())
            }
            CasperMessage::StoreItemsMessageRequest(req) => {
                let start = req
                    .start_path
                    .iter()
                    .map(RSpaceExporterInstance::path_pretty)
                    .collect::<Vec<_>>()
                    .join(" ");

                tracing::info!(
                    "Received request for store items, startPath: [{}], chunk: {}, skip: {}, from: {}",
                    start,
                    req.take,
                    req.skip,
                    peer
                );

                if !self.disable_state_exporter {
                    self.handle_state_items_message_request(peer, req).await
                } else {
                    tracing::info!(
                        "Received StoreItemsMessage request but the node is configured to not respond to StoreItemsMessage, from {}.",
                        peer
                    );
                    Ok(())
                }
            }
            // Chunks answering the runtime state requester's root fetches.
            // Without a requester wired these fall through as they always did.
            CasperMessage::StoreItemsMessage(items) => {
                if self.conf.bootstrap.as_ref() != Some(&peer) {
                    tracing::warn!(
                        "Dropping StoreItemsMessage from {}: state chunks are requested only from the bootstrap.",
                        peer
                    );
                    return Ok(());
                }
                if let Some(tx) = &self.state_items_tx {
                    if tx.try_send(items).is_err() {
                        tracing::warn!(
                            "state requester items queue full or closed; dropping chunk \
                             (the resend tick re-requests it)"
                        );
                    }
                }
                Ok(())
            }
            CasperMessage::StoreItemsPrunedResponse(pruned) => {
                if self.conf.bootstrap.as_ref() != Some(&peer) {
                    tracing::warn!(
                        "Dropping StoreItemsPrunedResponse from {}: state is requested only from the bootstrap.",
                        peer
                    );
                    return Ok(());
                }
                tracing::warn!(
                    retention_floor = pruned.retention_floor,
                    "The bootstrap has pruned state this node requested."
                );
                self.ingest
                    .view()
                    .record_below_horizon(pruned.retention_floor);
                Ok(())
            }
            // Phase 7b-1 snapshot chunk-fetch dispatch.  Only routed
            // if a `SnapshotChunkContext` has been installed (via
            // `install_snapshot_chunk_context`); otherwise falls
            // through as a silent no-op — observers and transitional
            // engines without an fs_snapshot_writer still see these
            // messages but never need to serve or consume them.
            CasperMessage::GetSnapshotChunkRequest(req) => {
                if let Some(ctx) = self.snapshot_chunk_ctx() {
                    // Per-request O(1) lookup instead of cloning the
                    // whole map — anchor is `Copy` so the closure
                    // returns the value, no borrow held across await.
                    let anchor: Option<([u8; 32], [u8; 32])> = ctx
                        .snapshot_merkle_roots
                        .read()
                        .await
                        .get(req.block_hash.as_ref())
                        .copied();
                    handle_get_snapshot_chunk_request(
                        &*self.transport,
                        &self.conf,
                        &peer,
                        &req,
                        &ctx.snapshot_dir,
                        |_| anchor,
                    )
                    .await;
                }
                Ok(())
            }
            CasperMessage::HasSnapshotRequest(req) => {
                if let Some(ctx) = self.snapshot_chunk_ctx() {
                    let anchor: Option<([u8; 32], [u8; 32])> = ctx
                        .snapshot_merkle_roots
                        .read()
                        .await
                        .get(req.block_hash.as_ref())
                        .copied();
                    handle_has_snapshot_request(
                        &*self.transport,
                        &self.conf,
                        &peer,
                        &req,
                        &ctx.snapshot_dir,
                        |_| anchor,
                    )
                    .await;
                }
                Ok(())
            }
            CasperMessage::SnapshotChunkResponse(resp) => {
                if let Some(ctx) = self.snapshot_chunk_ctx() {
                    ctx.sync_driver.on_chunk_response(peer, &resp).await;
                }
                Ok(())
            }
            CasperMessage::HasSnapshot(hs) => {
                if let Some(ctx) = self.snapshot_chunk_ctx() {
                    ctx.sync_driver.on_has_snapshot(peer, &hs).await;
                }
                Ok(())
            }
            // Phase 7b-2 WAL payload-fetch dispatch.  Same
            // installed-or-silent-no-op posture as the snapshot
            // chunk arms above — nodes without a payload backing
            // store (observers, test harnesses) leave the context
            // unset and these messages fall through.
            CasperMessage::GetWalPayloadRequest(req) => {
                if let Some(ctx) = self.wal_payload_ctx() {
                    handle_get_wal_payload_request(
                        &*self.transport,
                        &self.conf,
                        &peer,
                        &req,
                        &*ctx.payload_lookup,
                    )
                    .await;
                }
                Ok(())
            }
            CasperMessage::HasWalPayloadRequest(req) => {
                if let Some(ctx) = self.wal_payload_ctx() {
                    handle_has_wal_payload_request(
                        &*self.transport,
                        &self.conf,
                        &peer,
                        &req,
                        &*ctx.payload_lookup,
                    )
                    .await;
                }
                Ok(())
            }
            CasperMessage::WalPayloadResponse(resp) => {
                if let Some(ctx) = self.wal_payload_ctx() {
                    ctx.sync_driver.on_payload_response(peer, &resp).await;
                }
                Ok(())
            }
            CasperMessage::HasWalPayload(hs) => {
                if let Some(ctx) = self.wal_payload_ctx() {
                    ctx.sync_driver.on_has_wal_payload(peer, &hs).await;
                }
                Ok(())
            }
            CasperMessage::HandoffRecordsRequest(request) => {
                self.handle_handoff_records_request(peer, request).await
            }
            _ => Ok(()),
        }
    }

    /// Running always contains casper; enables `EngineDynExt::with_casper(...)`
    /// to mirror Scala `Engine.withCasper` behavior.
    fn with_casper(&self) -> Option<Arc<dyn MultiParentCasper + Send + Sync>> {
        Some(Arc::clone(&self.casper) as Arc<dyn MultiParentCasper + Send + Sync>)
    }
}

// NOTE: Changed to use Arc<dyn MultiParentCasper> directly instead of generic M
// based on discussion with Steven for TestFixture compatibility - avoids ?Sized issues
pub struct Running<T: TransportLayer + Send + Sync> {
    ingest: IngestHandle,
    casper: Arc<dyn MultiParentCasper + Send + Sync>,
    approved_block: ApprovedBlock,
    // Scala: theInit: F[Unit] - lazy async computation
    the_init: Arc<
        dyn Fn() -> Pin<Box<dyn Future<Output = Result<(), CasperError>> + Send>> + Send + Sync,
    >,
    init_called: Arc<Mutex<bool>>,
    disable_state_exporter: bool,
    transport: Arc<T>,
    conf: RPConf,
    /// Routes incoming [`casper_message::StoreItemsMessage`]s to the runtime
    /// state requester. `None` on a node that cannot need one (genesis
    /// ceremony); without it those messages are dropped, as they always were.
    state_items_tx: Option<mpsc::Sender<casper_message::StoreItemsMessage>>,
    /// Phase 7b-1 (2026-08-27): snapshot chunk-fetch context, installed
    /// AFTER construction via [`install_snapshot_chunk_context`].  Uses
    /// `OnceLock` so the read-side lookup is lock-free (acquire-load).
    /// Unset on nodes without a snapshot writer (observers, test harnesses).
    snapshot_chunk_ctx: std::sync::OnceLock<SnapshotChunkContext>,
    /// Phase 7b-2: WAL payload-fetch context, installed AFTER
    /// construction via [`install_wal_payload_context`].  Mirror of
    /// `snapshot_chunk_ctx`'s shape.  Unset on nodes without a
    /// configured payload store (observers, test harnesses that
    /// skip the boot pipeline).
    wal_payload_ctx: std::sync::OnceLock<WalPayloadContext>,
    state_export_limiter: StateExportLimiter,
    export_state_roots: Arc<StateRootsCache>,
    /// The last anchor proof built, by the anchor it proves: every request
    /// while the last finalized block stands gets it without a walk.
    anchor_proof: std::sync::Mutex<Option<(BlockHash, AnchorProof)>>,
}

impl<T: TransportLayer + Send + Sync> Running<T> {
    /// The bootstrap's answer to the question `sync_state_if_below_horizon`
    /// asked: the floor its last finalized block commits to confirms or
    /// refutes the recorded one.
    async fn judge_horizon(
        &self,
        peer: PeerNode,
        approved_block: ApprovedBlock,
    ) -> Result<(), CasperError> {
        let view = self.ingest.view();
        if self.conf.bootstrap.as_ref() != Some(&peer) || !view.horizon_probe_outstanding() {
            tracing::debug!(
                "Ignoring an approved block from {} this node did not ask for",
                peer
            );
            return Ok(());
        }
        let Some(floor) = approved_block.candidate.block.body.state.floor.as_ref() else {
            tracing::info!(
                "The bootstrap reports no floor; fetching the blocks a reported prune floor held \
                 back again"
            );
            return self.ingest.horizon_refuted().await;
        };
        let verdict = horizon_verdict(
            &self.casper.block_dag().await?,
            self.casper.chain_parameters(),
            self.casper.casper_shard_conf(),
            floor.floor_number,
        )?;
        if verdict.is_within() {
            tracing::info!(
                bootstrap_floor = verdict.peer_floor,
                our_latest_height = verdict.our_latest,
                required_height = verdict.required,
                "The bootstrap's floor leaves this node within the horizon; fetching the blocks a \
                 reported prune floor held back again"
            );
            return self.ingest.horizon_refuted().await;
        }
        tracing::warn!(
            bootstrap_floor = verdict.peer_floor,
            our_latest_height = verdict.our_latest,
            required_height = verdict.required,
            "The bootstrap's floor puts this node past the horizon"
        );
        view.confirm_below_horizon();
        Ok(())
    }

    pub fn new(
        ingest: IngestHandle,
        casper: Arc<dyn MultiParentCasper + Send + Sync>,
        approved_block: ApprovedBlock,
        the_init: Arc<
            dyn Fn() -> Pin<Box<dyn Future<Output = Result<(), CasperError>> + Send>> + Send + Sync,
        >,
        disable_state_exporter: bool,
        transport: Arc<T>,
        conf: RPConf,
        state_items_tx: Option<mpsc::Sender<casper_message::StoreItemsMessage>>,
    ) -> Self {
        Running {
            ingest,
            casper,
            approved_block,
            the_init,
            init_called: Arc::new(Mutex::new(false)),
            disable_state_exporter,
            transport,
            conf,
            state_items_tx,
            snapshot_chunk_ctx: std::sync::OnceLock::new(),
            wal_payload_ctx: std::sync::OnceLock::new(),
            state_export_limiter: StateExportLimiter::default(),
            export_state_roots: Arc::new(StateRootsCache::new(4096)),
            anchor_proof: std::sync::Mutex::new(None),
        }
    }

    /// Phase 7b-1 boot hook: attach the snapshot chunk-fetch context
    /// AFTER construction (same lifetime boundary as the state-items
    /// channel but installed by a different boot subsystem).  Uses
    /// `OnceLock::set` so installing twice is a quiet no-op (the first
    /// install wins; subsequent calls return `Err`, which we discard).
    /// If a future test path needs mock-swap semantics, we'll revisit.
    pub fn install_snapshot_chunk_context(&self, ctx: SnapshotChunkContext) {
        let _ = self.snapshot_chunk_ctx.set(ctx);
    }

    /// Lock-free read of the snapshot chunk-fetch context.  Single
    /// acquire-load of the `OnceLock`; no mutex, no clone.
    #[allow(dead_code)]
    fn snapshot_chunk_ctx(&self) -> Option<&SnapshotChunkContext> { self.snapshot_chunk_ctx.get() }

    /// Phase 7b-2 boot hook: attach the WAL payload-fetch context
    /// AFTER construction.  Same OnceLock install-once semantics
    /// as [`install_snapshot_chunk_context`] — a second call is a
    /// quiet no-op (the first install wins).
    pub fn install_wal_payload_context(&self, ctx: WalPayloadContext) {
        let _ = self.wal_payload_ctx.set(ctx);
    }

    /// Lock-free read of the WAL payload-fetch context.  Single
    /// acquire-load of the `OnceLock`; no mutex, no clone.  Marked
    /// `#[allow(dead_code)]` because the actual consumer (payload-
    /// packet dispatch) lands in a follow-up slice; the hook stays
    /// available for integration.
    #[allow(dead_code)]
    fn wal_payload_ctx(&self) -> Option<&WalPayloadContext> { self.wal_payload_ctx.get() }

    /// Held by block ingest or already in the DAG.
    fn is_known(&self, hash: &BlockHash) -> Result<bool, CasperError> {
        Ok(self.ingest.view().is_held(hash) || self.casper.dag_contains(hash)?)
    }

    /// A peer says it holds `hash` (a block-hash broadcast or a HasBlock).
    fn handle_announcement(
        &self,
        peer: PeerNode,
        hash: BlockHash,
        kind: &'static str,
    ) -> Result<(), CasperError> {
        if self.is_known(&hash)? {
            tracing::debug!(
                "Ignoring {} {} from {}",
                kind,
                PrettyPrinter::build_string_bytes(&hash),
                peer.endpoint.host
            );
            return Ok(());
        }
        tracing::debug!(
            "Incoming {} {} from {}",
            kind,
            PrettyPrinter::build_string_bytes(&hash),
            peer.endpoint.host
        );
        self.ingest.announce(hash, peer);
        Ok(())
    }

    pub async fn handle_block_request(
        &self,
        peer: PeerNode,
        br: BlockRequest,
    ) -> Result<(), CasperError> {
        let maybe_encoded = self.casper.block_store().get_encoded(&br.hash)?;
        if let Some(encoded) = maybe_encoded {
            tracing::info!(
                "Received request for block {} from {}. Response sent.",
                PrettyPrinter::build_string_bytes(&br.hash),
                peer
            );
            self.transport
                .stream_packet_to_peer(
                    &self.conf,
                    &peer,
                    encoded_block_message_packet(encoded.into()),
                )
                .await?;
            return Ok(());
        }

        // Body is missing. Distinguish "the retention sweep deleted it"
        // (BlockPrunedResponse) from "we have no record" (silent, as before).
        // The DAG metadata index is not swept by #1010 / #1045, so its
        // presence of the hash tells us we knew the block once. Mirrors the
        // client-API split introduced in #1052 (BlockPrunedError) onto the
        // peer-to-peer wire so a requester can switch to LFS instead of
        // retrying forever (#1059).
        let dag = self.casper.block_dag().await?;
        if let Some(metadata) = dag.lookup(&br.hash)? {
            let prune_floor = self
                .casper
                .effective_anchor_handle()
                .load(std::sync::atomic::Ordering::Acquire);
            // Only claim "pruned" when the block is actually at or below our
            // body-prune floor. Metadata-present-but-body-missing above the
            // anchor is an inconsistent-storage edge case, not a GC sweep:
            // stay silent (as before #1059) rather than mislead the requester
            // into a false below-horizon signal.
            if metadata.block_number <= prune_floor {
                tracing::info!(
                    "Received request for block {} from {}. Block pruned at height {} (floor {}); sending BlockPrunedResponse.",
                    PrettyPrinter::build_string_bytes(&br.hash),
                    peer,
                    metadata.block_number,
                    prune_floor
                );
                let pruned = BlockPrunedResponse {
                    hash: br.hash,
                    block_height: metadata.block_number,
                    prune_floor,
                };
                self.transport
                    .send_message_to_peer(&self.conf, &peer, Arc::new(pruned.to_proto()))
                    .await?;
                return Ok(());
            }
            tracing::warn!(
                "Block {} metadata is present but body is missing above the prune floor (height {}, floor {}); not responding",
                PrettyPrinter::build_string_bytes(&br.hash),
                metadata.block_number,
                prune_floor
            );
            return Ok(());
        }

        tracing::info!(
            "Received request for block {} from {}. No response given since block not found.",
            PrettyPrinter::build_string_bytes(&br.hash),
            peer
        );
        Ok(())
    }

    /// A peer answered a `BlockRequest` we sent (directly or via an upstream
    /// requester) with `BlockPrunedResponse`: the block has been swept past
    /// the peer's horizon. Hand the signal to block ingest so the fetch
    /// scheduler stops retrying and the below-horizon flag is set on the
    /// shared view (#1059).
    ///
    /// Guards against unsolicited responses: an attacker peer cannot flip
    /// the shared below-horizon flag or drop an arbitrary need by sending
    /// pruned-responses for hashes the node never asked for. We only accept
    /// the signal for hashes block ingest is currently awaiting.
    pub fn handle_block_pruned_response(&self, peer: PeerNode, resp: BlockPrunedResponse) {
        if !self.ingest.view().is_awaited(&resp.hash) {
            tracing::debug!(
                "Dropping unsolicited BlockPrunedResponse from {} for block {} (height {}, floor {})",
                peer,
                PrettyPrinter::build_string_bytes(&resp.hash),
                resp.block_height,
                resp.prune_floor
            );
            return;
        }
        tracing::debug!(
            "Received BlockPrunedResponse from {} for block {} (height {}, floor {})",
            peer,
            PrettyPrinter::build_string_bytes(&resp.hash),
            resp.block_height,
            resp.prune_floor
        );
        self.ingest
            .block_pruned(resp.hash, resp.block_height, resp.prune_floor, peer);
    }

    pub async fn handle_has_block_request(
        &self,
        peer: PeerNode,
        hbr: HasBlockRequest,
        block_lookup: impl Fn(BlockHash) -> Result<bool, CasperError>,
    ) -> Result<(), CasperError> {
        if block_lookup(hbr.hash.clone())? {
            let has_block = HasBlock { hash: hbr.hash };
            self.transport
                .send_message_to_peer(&self.conf, &peer, Arc::new(has_block.to_proto()))
                .await?;
        }
        Ok(())
    }

    /// Answers `intent` when it only asks, and otherwise keeps it for this
    /// node's validator to commit to.
    async fn handle_recovery_intent(
        &self,
        peer: &PeerNode,
        intent: casper_message::RecoveryIntent,
    ) -> Result<(), CasperError> {
        if !intent.anchor_hash.is_empty() {
            self.casper.note_recovery_intent(intent)?;
        } else if let Some(answer) = self.casper.answer_start_check(&intent)? {
            self.transport
                .send_message_to_peer(&self.conf, peer, Arc::new(answer.to_proto()))
                .await?;
        }
        Ok(())
    }

    /**
     * Peer asks for fork-choice tip
     */
    // TODO name for this message is misleading, as its a request for all tips, not just fork choice. -- OLD
    pub async fn handle_fork_choice_tip_request(&self, peer: PeerNode) -> Result<(), CasperError> {
        tracing::info!("Received ForkChoiceTipRequest from {}", peer.endpoint.host);
        let latest_messages = self.casper.block_dag().await?.latest_message_hashes();
        let tips: Vec<BlockHash> = latest_messages
            .iter()
            .map(|(_, hash)| hash.clone())
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        tracing::info!(
            "Sending tips {} to {}",
            tips.iter()
                .map(|tip| PrettyPrinter::build_string_bytes(tip))
                .collect::<Vec<_>>()
                .join(", "),
            peer.endpoint.host
        );
        for tip in tips {
            let has_block = HasBlock { hash: tip };
            self.transport
                .send_message_to_peer(&self.conf, &peer, Arc::new(has_block.to_proto()))
                .await?;
        }
        Ok(())
    }

    /// The proof that `anchor`, this node's last finalized block, is on its
    /// chain. `None`, logged, when this node holds no quorum of witnesses yet:
    /// the joiner refuses the block and asks again. A proof found is kept for
    /// as long as `anchor` stands; none found is looked for again, since its
    /// witnesses may arrive.
    async fn anchor_proof(
        &self,
        anchor: &BlockMessage,
        dag: &KeyValueDagRepresentation,
        chain: &crate::rust::chain_parameters::ChainParameters,
    ) -> Result<Option<AnchorProof>, CasperError> {
        if let Some((proven, proof)) = self
            .anchor_proof
            .lock()
            .expect("the anchor proof lock is never held across a panic")
            .as_ref()
        {
            if *proven == anchor.block_hash {
                return Ok(Some(proof.clone()));
            }
        }
        let block_store = self.casper.block_store();
        let genesis =
            crate::rust::committee_handoff::held_genesis(block_store, &anchor.header.chain_id)?;
        let floor_epoch = crate::rust::committee_handoff::anchor_epoch(anchor, chain.epoch_length)
            .map_err(CasperError::RuntimeError)?;
        let last_record = crate::rust::committee_handoff::latest_record_at(
            &self.casper.runtime_manager(),
            &anchor.body.state.post_state_hash,
            floor_epoch,
        )
        .await?;
        let proof = crate::rust::committee_handoff::anchor_proof(
            anchor,
            &genesis,
            last_record.as_ref(),
            dag,
            block_store,
            crate::rust::safety::clique_oracle::FtThreshold::from_ppm(
                chain.fault_tolerance_threshold_ppm,
            ),
        )?;
        match &proof {
            Some(proof) => {
                *self
                    .anchor_proof
                    .lock()
                    .expect("the anchor proof lock is never held across a panic") =
                    Some((anchor.block_hash.clone(), proof.clone()));
            }
            None => tracing::info!(
                "No quorum of the committee of {} has built on it here yet; it goes without an \
                 anchor proof.",
                PrettyPrinter::build_string_bytes(&anchor.block_hash)
            ),
        }
        Ok(proof)
    }

    /// Answers with a page of the handoff records this node's last finalized
    /// state holds in the range asked for; an empty page when none is left.
    async fn handle_handoff_records_request(
        &self,
        peer: PeerNode,
        request: casper_message::HandoffRecordsRequest,
    ) -> Result<(), CasperError> {
        if request.after_epoch < 0 || request.up_to_epoch <= request.after_epoch {
            tracing::debug!(
                "Ignoring a handoff records request from {} for epochs {} to {}",
                peer,
                request.after_epoch,
                request.up_to_epoch
            );
            return Ok(());
        }
        let dag = self.casper.block_dag().await?;
        let lfb_hash = dag.last_finalized_block();
        let lfb = self.casper.block_store().get(&lfb_hash)?.ok_or_else(|| {
            CasperError::BlockNotHeld(
                lfb_hash.clone(),
                MissingBlockContext::new("handoff records request"),
            )
        })?;
        let state = &lfb.body.state.post_state_hash;
        let runtime_manager = self.casper.runtime_manager();
        let page = crate::rust::committee_handoff::records_page(
            &runtime_manager.recorded_epochs(state).await?,
            request.after_epoch,
            request.up_to_epoch,
        );
        let records = if page.is_empty() {
            Vec::new()
        } else {
            runtime_manager
                .handoff_records(state, &page)
                .await?
                .into_values()
                .collect()
        };
        tracing::info!(
            "Sending {} handoff record(s) after epoch {} to {}",
            records.len(),
            request.after_epoch,
            peer
        );
        self.transport
            .stream_message_to_peer(
                &self.conf,
                &peer,
                Arc::new(casper_message::HandoffRecordsResponse { records }.to_proto()),
            )
            .await?;
        Ok(())
    }

    pub async fn handle_approved_block_request(
        &self,
        peer: PeerNode,
        approved_block: ApprovedBlock,
    ) -> Result<(), CasperError> {
        tracing::info!("Received ApprovedBlockRequest from {}", peer);
        self.transport
            .stream_message_to_peer(&self.conf, &peer, Arc::new(approved_block.to_proto()))
            .await?;
        tracing::info!("ApprovedBlock sent to {}", peer);
        Ok(())
    }

    async fn handle_state_items_message_request(
        &self,
        peer: PeerNode,
        request: StoreItemsMessageRequest,
    ) -> Result<(), CasperError> {
        let StoreItemsMessageRequest { skip, take, .. } = request;
        let is_page = request.value_part.is_none();
        if is_page
            && (!(0..=STORE_ITEMS_REQUEST_MAX_PAGE).contains(&skip)
                || !(1..=STORE_ITEMS_REQUEST_MAX_PAGE).contains(&take))
        {
            tracing::warn!(
                skip,
                take,
                max = STORE_ITEMS_REQUEST_MAX_PAGE,
                %peer,
                "StoreItemsMessageRequest outside page bounds; ignoring"
            );
            return Ok(());
        }

        let Some(slot) = self.state_export_limiter.reserve(&peer) else {
            tracing::warn!(
                %peer,
                max = MAX_PENDING_REQUESTS_PER_PEER,
                "Too many StoreItemsMessageRequests in progress for peer; ignoring"
            );
            return Ok(());
        };
        let admitted = self
            .state_export_limiter
            .acquire(
                &slot,
                || self.transport.queued_stream_bytes(),
                || self.transport.peer_stream_queue(&peer).bytes,
                || self.transport.reserve_stream_slot(&peer),
                |queue_slot| self.transport.stream_slot_is_active(&peer, queue_slot),
            )
            .await?;
        let Some((permit, queue_slot)) = admitted else {
            tracing::warn!(
                %peer,
                budget = QUEUED_STREAM_BYTES_BUDGET,
                peer_budget = QUEUED_STREAM_BYTES_PER_PEER,
                "Outgoing stream queue stayed full; ignoring StoreItemsMessageRequest"
            );
            return Ok(());
        };

        let exporter = self.casper.get_history_exporter().await;
        let start_path = request.start_path.clone();
        let (_permit, export) = match tokio::task::spawn_blocking(move || {
            (permit, export_store_items(exporter, request))
        })
        .await
        {
            Ok(export) => export,
            Err(error) => {
                tracing::warn!(
                    %error,
                    %peer,
                    "State export task for StoreItemsMessageRequest failed; ignoring"
                );
                return Ok(());
            }
        };

        let resp = match export {
            Ok(resp) => resp,
            // Issue #1157: a `MissingNode` on an export walk means the
            // responder's retention sweep has deleted the trie subtree the
            // joiner's start_path descends into. Reply with an explicit
            // `StoreItemsPrunedResponse` carrying this node's retention
            // floor so the requester can choose another peer rather than
            // sit through the timeout (pre-#1157 silent-drop behaviour).
            Err(RadixTreeError::MissingNode { ptr }) => {
                let lfb_number = match self.casper.last_finalized_block().await {
                    Ok(lfb) => lfb.body.state.block_number,
                    Err(_) => 0,
                };
                let retention_floor = self.casper.casper_shard_conf().state_retention_floor(
                    lfb_number,
                    self.casper.chain_parameters().max_parent_depth,
                );
                tracing::info!(
                    %peer,
                    missing_ptr = %hex::encode(ptr.bytes()),
                    retention_floor,
                    "StoreItemsMessageRequest walked into a pruned subtree; replying with \
                     StoreItemsPrunedResponse"
                );
                metrics::counter!(
                    "state_export.pruned_responses",
                    "source" => RUNNING_METRICS_SOURCE
                )
                .increment(1);
                let resp = StoreItemsPrunedResponse {
                    start_path,
                    retention_floor,
                };
                self.transport
                    .stream_message_in_slot(
                        &self.conf,
                        &peer,
                        Arc::new(resp.to_proto()),
                        queue_slot,
                    )
                    .await?;
                return Ok(());
            }
            Err(error) => {
                tracing::warn!(
                    %error,
                    %peer,
                    "StoreItemsMessageRequest for an unknown or malformed start path; ignoring"
                );
                return Ok(());
            }
        };
        let resp_proto = resp.to_proto();

        self.transport
            .stream_message_in_slot(&self.conf, &peer, Arc::new(resp_proto), queue_slot)
            .await?;

        if self.casper.casper_shard_conf().enable_history_pruning {
            self.casper
                .runtime_manager()
                .state_export_leases
                .renew(&peer.id);
        }

        tracing::info!("Store items sent to {}", peer);
        Ok(())
    }
}

fn export_store_items(
    exporter: Arc<dyn RSpaceExporter>,
    request: StoreItemsMessageRequest,
) -> Result<casper_message::StoreItemsMessage, RadixTreeError> {
    let StoreItemsMessageRequest {
        start_path,
        skip,
        take,
        max_bytes,
        accepts_deferred,
        value_part,
    } = request;
    if let Some(StoreValuePartRequest { key, offset }) = value_part {
        let (content, size) =
            RSpaceExporterItems::get_value_part(exporter, key.clone(), offset, max_bytes)?;
        return Ok(casper_message::StoreItemsMessage {
            start_path,
            value_part: Some(StoreValuePart {
                key,
                offset,
                content: content.into(),
                size,
            }),
            ..Default::default()
        });
    }

    let mut page = RSpaceExporterItems::get_history_and_data_within(
        exporter,
        start_path.clone(),
        skip,
        take,
        max_bytes,
    )?;
    let deferred_data =
        accepts_deferred && RSpaceExporterItems::defer_large_values(&mut page, max_bytes);
    let bytes = |items: Vec<(Blake2b256Hash, Vec<u8>)>| {
        items
            .into_iter()
            .map(|(key, value)| (key, prost::bytes::Bytes::from(value)))
            .collect()
    };
    Ok(casper_message::StoreItemsMessage {
        start_path,
        last_path: page.history.last_path,
        history_items: bytes(page.history.items),
        data_items: bytes(page.data.items),
        page_take: page.page_take.unwrap_or(0),
        deferred_data,
        value_part: None,
    })
}
