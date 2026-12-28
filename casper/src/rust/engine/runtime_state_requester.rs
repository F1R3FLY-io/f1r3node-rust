//! Runtime state healing: fetch a named rspace root from peers while the node
//! runs.
//!
//! LFS restore fetches state once, for the blocks the DAG holds at that
//! moment. Anything admitted afterwards — a settled-history straggler the
//! restore's closure missed — arrives with bytes but no state, and a block
//! built on it cannot replay. The replay reports the missing root typed
//! ([`RootError::RootNotFound`] → [`BlockError::AwaitingState`]); block ingest
//! holds the block until the root arrives. This module fetches it: it asks a
//! peer for the root's trie, imports the content-addressed chunks, records the
//! root once verification passes, and reports each fetch's outcome.
//!
//! Trust model, unchanged from the restore-time horizon sync this reuses the
//! wire protocol of: chunks are radix nodes validated against their own
//! hashes and the trie walk before import, so a peer cannot substitute state
//! for a root — it can only fail to serve, which leaves the waiting blocks
//! deferred under their existing retry bounds. Roots enter the queue from
//! exactly two places, both authenticated: the declared state of an admitted block
//! (bonded-citer-gated, budgeted) and a replay of a signature-checked block.
//!
//! [`RootError::RootNotFound`]: rspace_plus_plus::rspace::errors::RootError::RootNotFound
//! [`BlockError::AwaitingState`]: crate::rust::block_status::BlockError::AwaitingState

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use comm::rust::rp::rp_conf::RPConf;
use comm::rust::transport::transport_layer::TransportLayer;
use models::rust::casper::protocol::casper_message::{
    StoreItemsMessage, StoreValuePart, StoreValuePartRequest,
};
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::state::rspace_importer::RSpaceImporter;
use tokio::sync::mpsc;

use crate::rust::blocks::ingest::ingest_state::{StateFetchDrop, StateFetchResult};
use crate::rust::engine::deferred_values::{
    page_request, value_part_request, PartOutcome, ValueFetch,
};
use crate::rust::engine::lfs_horizon_requester::{HasRootFn, HorizonRequesterOps};
use crate::rust::engine::lfs_tuple_space_requester::{
    validate_store_items, StatePartPath, StoreItems, ValidChunk, PAGE_SIZE,
};
use crate::rust::errors::CasperError;

/// Lifetime cap on roots this node will fetch at runtime. A healthy join needs
/// a handful (two per admitted straggler); the cap prices the worst case the
/// same way the admission budget does — bounded, alarmed, degrade to deferral.
const ROOT_FETCH_BUDGET: u64 = 1_024;

const MAX_PENDING_ROOTS: usize = 4;

/// Re-request cadence for outstanding chunks, and how long a root may stay
/// outstanding before it is dropped with an alarm. Waiting blocks keep their
/// own deferral bounds either way.
const RESEND_INTERVAL: Duration = Duration::from_secs(10);
const ROOT_DEADLINE: Duration = Duration::from_secs(120);

struct Chunk {
    root: Blake2b256Hash,
    start_path: StatePartPath,
    last_path: StatePartPath,
    page_take: i32,
    deferred_data: bool,
}

struct HeldChunk {
    chunk: Chunk,
    valid: ValidChunk,
    fetch: ValueFetch,
}

struct PendingRoot {
    started: Instant,
    /// Chunk paths currently outstanding for this root's pagination walk.
    outstanding: HashSet<StatePartPath>,
    chunks_imported: usize,
    sent_at: Instant,
    resend_after: Duration,
}

/// The requester's decision core: pure state transitions in, chunk paths to
/// request out. The spawned task owns the channels and the wire; every rule
/// lives here where a test can drive it deterministically.
struct Core {
    pending: HashMap<Blake2b256Hash, PendingRoot>,
    queued: VecDeque<Blake2b256Hash>,
    path_to_root: HashMap<StatePartPath, Blake2b256Hash>,
    held: HashMap<StatePartPath, HeldChunk>,
    fetched_total: u64,
    importer: Arc<dyn RSpaceImporter>,
    has_root: HasRootFn,
    outcomes: Vec<(Blake2b256Hash, StateFetchResult)>,
}

impl Core {
    fn new(importer: Arc<dyn RSpaceImporter>, has_root: HasRootFn) -> Self {
        Self {
            pending: HashMap::new(),
            queued: VecDeque::new(),
            path_to_root: HashMap::new(),
            held: HashMap::new(),
            fetched_total: 0,
            importer,
            has_root,
            outcomes: Vec::new(),
        }
    }

    /// How each root asked for since the last call was resolved.
    fn take_outcomes(&mut self) -> Vec<(Blake2b256Hash, StateFetchResult)> {
        std::mem::take(&mut self.outcomes)
    }

    fn has_root(&self, root: &Blake2b256Hash) -> bool {
        match (self.has_root)(root) {
            Ok(present) => present,
            Err(error) => {
                tracing::warn!(%root, %error, "state requester: root presence check failed");
                false
            }
        }
    }

    /// A root was named as missing. Returns the chunk path to request, or
    /// `None` when nothing should be sent (already present, already in
    /// flight, or budget exhausted). A root already in flight is resolved by
    /// that fetch's own outcome.
    fn on_fetch(&mut self, root: Blake2b256Hash) -> Option<StatePartPath> {
        if self.pending.contains_key(&root) || self.queued.contains(&root) {
            return None;
        }
        if self.has_root(&root) {
            self.outcomes.push((root, StateFetchResult::Imported));
            return None;
        }
        if self.fetched_total >= ROOT_FETCH_BUDGET {
            tracing::warn!(
                %root,
                budget = ROOT_FETCH_BUDGET,
                "State-root fetch budget exhausted; the root stays absent and its \
                 dependents are dropped"
            );
            self.outcomes.push((
                root,
                StateFetchResult::Dropped(StateFetchDrop::BudgetExhausted),
            ));
            return None;
        }
        self.fetched_total += 1;
        if self.fetched_total == ROOT_FETCH_BUDGET / 2 {
            tracing::warn!(
                fetched = self.fetched_total,
                budget = ROOT_FETCH_BUDGET,
                "State-root fetches at half budget; a healthy node needs a handful — \
                 investigate what keeps missing state"
            );
        }
        if self.pending.len() < MAX_PENDING_ROOTS {
            Some(self.activate(root))
        } else {
            self.queued.push_back(root);
            None
        }
    }

    fn activate(&mut self, root: Blake2b256Hash) -> StatePartPath {
        let path: StatePartPath = vec![(root.clone(), None)];
        let now = Instant::now();
        self.pending.insert(root.clone(), PendingRoot {
            started: now,
            outstanding: HashSet::from([path.clone()]),
            chunks_imported: 0,
            sent_at: now,
            resend_after: RESEND_INTERVAL,
        });
        self.path_to_root.insert(path.clone(), root);
        path
    }

    fn fill_window(&mut self) -> Vec<StatePartPath> {
        let mut paths = Vec::new();
        while self.pending.len() < MAX_PENDING_ROOTS {
            let Some(root) = self.queued.pop_front() else {
                break;
            };
            if self.has_root(&root) {
                self.outcomes.push((root, StateFetchResult::Imported));
                continue;
            }
            paths.push(self.activate(root));
        }
        paths
    }

    /// A chunk arrived. Imports its items and returns the continuation path to
    /// request, if the walk paginates further.
    fn accept(&mut self, message: StoreItemsMessage) -> Option<(Chunk, StoreItems, StoreItems)> {
        let StoreItemsMessage {
            start_path,
            last_path,
            history_items,
            data_items,
            page_take,
            deferred_data,
            value_part: _,
        } = message;

        if self.held.contains_key(&start_path) {
            tracing::debug!(
                "state requester: ignoring a repeated chunk whose deferred values are being \
                 requested"
            );
            return None;
        }

        let Some(root) = self.path_to_root.remove(&start_path) else {
            tracing::debug!("state requester: chunk for unknown/stale path; ignoring");
            return None;
        };
        let pending = self.pending.get_mut(&root)?;
        pending.outstanding.remove(&start_path);

        let is_terminal = last_path == start_path;
        let first_chunk = pending.chunks_imported == 0;
        if is_terminal && first_chunk && history_items.is_empty() {
            // Terminal cursor on an empty first chunk: the peer does not have
            // this root. Same byzantine signal the restore-time horizon sync
            // fails loudly on.
            tracing::error!(
                %root,
                "state requester: peer served an empty terminal first chunk — it does \
                 not have this root; dropping the fetch"
            );
            self.drop_root(
                &root,
                StateFetchResult::Dropped(StateFetchDrop::PeerLacksRoot),
            );
            return None;
        }

        let history_items: StoreItems = history_items
            .into_iter()
            .map(|(hash, bytes)| (hash, bytes.to_vec()))
            .collect();
        let data_items: StoreItems = data_items
            .into_iter()
            .map(|(hash, bytes)| (hash, bytes.to_vec()))
            .collect();
        let chunk = Chunk {
            root,
            start_path,
            last_path,
            page_take,
            deferred_data,
        };
        Some((chunk, history_items, data_items))
    }

    fn on_validated(
        &mut self,
        chunk: Chunk,
        validated: Result<ValidChunk, CasperError>,
    ) -> Option<StatePartPath> {
        let Chunk {
            root,
            start_path,
            last_path,
            ..
        } = &chunk;
        let (root, start_path, last_path) = (root.clone(), start_path.clone(), last_path.clone());
        let pending = self.pending.get_mut(&root)?;
        let mut valid = match validated {
            Ok(valid) => valid,
            Err(error) => {
                tracing::warn!(
                    %root,
                    %error,
                    "state requester: rejected an invalid chunk; asking for it again"
                );
                pending.outstanding.insert(start_path.clone());
                pending.sent_at = Instant::now();
                self.path_to_root.insert(start_path.clone(), root);
                return Some(start_path);
            }
        };
        if let Some(fetch) = ValueFetch::new(std::mem::take(&mut valid.deferred)) {
            pending.outstanding.insert(start_path.clone());
            pending.sent_at = Instant::now();
            pending.resend_after = RESEND_INTERVAL;
            self.path_to_root.insert(start_path.clone(), root);
            self.held.insert(start_path.clone(), HeldChunk {
                chunk,
                valid,
                fetch,
            });
            return Some(start_path);
        }
        let is_terminal = last_path == start_path || valid.complete;

        self.importer.set_history_items(valid.history_items);
        self.importer.set_data_items(valid.data_items);
        pending.chunks_imported += 1;

        if is_terminal {
            self.importer.set_root(&root);
            let chunks = pending.chunks_imported;
            let outcome = if self.has_root(&root) {
                tracing::info!(
                    %root,
                    chunks,
                    "state requester: root imported and verified present"
                );
                StateFetchResult::Imported
            } else {
                tracing::error!(
                    %root,
                    "state requester: import completed but the root did not verify — \
                     peer shipped incomplete data; dropping the fetch"
                );
                StateFetchResult::Dropped(StateFetchDrop::Unverified)
            };
            self.drop_root(&root, outcome);
            None
        } else {
            pending.outstanding.insert(last_path.clone());
            pending.sent_at = Instant::now();
            pending.resend_after = RESEND_INTERVAL;
            self.path_to_root.insert(last_path.clone(), root);
            Some(last_path)
        }
    }

    async fn on_value_part(
        &mut self,
        path: StatePartPath,
        part: StoreValuePart,
    ) -> Option<StatePartPath> {
        let Some(held) = self.held.get_mut(&path) else {
            tracing::debug!("state requester: value part for unknown/stale path; ignoring");
            return None;
        };
        let pending = self.pending.get_mut(&held.chunk.root)?;
        let outcome = match held.fetch.receive(part, &self.importer).await {
            Ok(outcome) => outcome,
            Err(error) => {
                tracing::warn!(%error, "state requester: value part not imported");
                return None;
            }
        };
        match outcome {
            PartOutcome::Ignored => None,
            PartOutcome::Repeated => {
                pending.sent_at = Instant::now();
                Some(path)
            }
            PartOutcome::Advanced => {
                let now = Instant::now();
                pending.started = now;
                pending.sent_at = now;
                pending.resend_after = RESEND_INTERVAL;
                Some(path)
            }
            PartOutcome::Complete => {
                pending.started = Instant::now();
                pending.outstanding.remove(&path);
                self.path_to_root.remove(&path);
                let HeldChunk { chunk, valid, .. } = self.held.remove(&path)?;
                self.on_validated(chunk, Ok(valid))
            }
        }
    }

    fn next_part(&self, path: &StatePartPath) -> Option<StoreValuePartRequest> {
        self.held.get(path)?.fetch.next_part()
    }

    /// Periodic maintenance: paths to re-request, with expired roots dropped.
    fn on_tick(&mut self) -> Vec<StatePartPath> {
        let expired: Vec<Blake2b256Hash> = self
            .pending
            .iter()
            .filter(|(_, p)| p.started.elapsed() >= ROOT_DEADLINE)
            .map(|(root, _)| root.clone())
            .collect();
        for root in expired {
            tracing::error!(
                %root,
                deadline = ?ROOT_DEADLINE,
                "state requester: no peer served this root within the deadline; \
                 dropping the fetch"
            );
            self.drop_root(&root, StateFetchResult::Dropped(StateFetchDrop::Deadline));
        }
        let now = Instant::now();
        self.pending
            .values_mut()
            .filter(|p| now.duration_since(p.sent_at) >= p.resend_after)
            .flat_map(|p| {
                p.sent_at = now;
                p.resend_after = p.resend_after.saturating_mul(2).min(ROOT_DEADLINE);
                p.outstanding.iter().cloned().collect::<Vec<_>>()
            })
            .collect()
    }

    fn drop_root(&mut self, root: &Blake2b256Hash, outcome: StateFetchResult) {
        if let Some(pending) = self.pending.remove(root) {
            for path in pending.outstanding {
                self.path_to_root.remove(&path);
                self.held.remove(&path);
            }
            self.outcomes.push((root.clone(), outcome));
        }
    }
}

/// Sends chunk requests to the bootstrap, exactly as the restore-time
/// requesters do.
struct BootstrapChunkSender<T: TransportLayer + Send + Sync> {
    transport: Arc<T>,
    rp_conf: RPConf,
}

#[async_trait::async_trait]
impl<T: TransportLayer + Send + Sync> HorizonRequesterOps for BootstrapChunkSender<T> {
    async fn request_for_horizon_chunk(
        &self,
        path: &StatePartPath,
        page_size: i32,
    ) -> Result<(), CasperError> {
        let message = page_request(path, page_size, self.rp_conf.max_stream_message_size);
        self.transport
            .send_to_bootstrap(&self.rp_conf, Arc::new(message.to_proto()))
            .await?;
        Ok(())
    }

    async fn request_for_value_part(
        &self,
        path: &StatePartPath,
        part: StoreValuePartRequest,
    ) -> Result<(), CasperError> {
        let message = value_part_request(path, part, self.rp_conf.max_stream_message_size);
        self.transport
            .send_to_bootstrap(&self.rp_conf, Arc::new(message.to_proto()))
            .await?;
        Ok(())
    }
}

/// The handles the rest of the node holds: `fetch_tx` for naming missing
/// roots, `items_tx` for routing incoming [`StoreItemsMessage`]s from Running,
/// and `results` for how each named root was resolved.
pub struct StateRequesterHandles {
    pub fetch_tx: mpsc::Sender<Blake2b256Hash>,
    pub items_tx: mpsc::Sender<StoreItemsMessage>,
    pub results: mpsc::UnboundedReceiver<(Blake2b256Hash, StateFetchResult)>,
}

/// Spawn the requester task and return its handles.
pub fn spawn<T: TransportLayer + Send + Sync + 'static>(
    transport: Arc<T>,
    rp_conf: RPConf,
    importer: Arc<dyn RSpaceImporter>,
    has_root: HasRootFn,
) -> StateRequesterHandles {
    let (fetch_tx, mut fetch_rx) = mpsc::channel::<Blake2b256Hash>(256);
    let (items_tx, mut items_rx) = mpsc::channel::<StoreItemsMessage>(64);
    let (results_tx, results) = mpsc::unbounded_channel();
    let sender = BootstrapChunkSender { transport, rp_conf };

    tokio::spawn(async move {
        let mut core = Core::new(importer.clone(), has_root);
        let mut resend = tokio::time::interval(RESEND_INTERVAL);
        resend.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            let mut to_request: Vec<StatePartPath> = tokio::select! {
                biased;
                Some(mut message) = items_rx.recv() => match message.value_part.take() {
                    Some(part) => core
                        .on_value_part(message.start_path, part)
                        .await
                        .into_iter()
                        .collect(),
                    None => match core.accept(message) {
                        Some((chunk, history_items, data_items)) => {
                            let validated = validate_store_items(
                                history_items,
                                data_items,
                                chunk.deferred_data,
                                chunk.start_path.clone(),
                                chunk.last_path.clone(),
                                PAGE_SIZE,
                                chunk.page_take,
                                importer.clone(),
                            )
                            .await;
                            core.on_validated(chunk, validated).into_iter().collect()
                        }
                        None => Vec::new(),
                    },
                },
                Some(root) = fetch_rx.recv() => core.on_fetch(root).into_iter().collect(),
                _ = resend.tick() => core.on_tick(),
                else => break,
            };
            to_request.extend(core.fill_window());
            for outcome in core.take_outcomes() {
                if results_tx.send(outcome).is_err() {
                    tracing::debug!("state requester: no one reads fetch results");
                }
            }
            for path in to_request {
                let sent = match core.next_part(&path) {
                    Some(part) => sender.request_for_value_part(&path, part).await,
                    None => sender.request_for_horizon_chunk(&path, PAGE_SIZE).await,
                };
                if let Err(e) = sent {
                    tracing::warn!(error = %e, "state requester: chunk request failed; the resend tick will retry");
                }
            }
        }
        tracing::info!("state requester: channels closed, stopping");
    });

    StateRequesterHandles {
        fetch_tx,
        items_tx,
        results,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use rspace_plus_plus::rspace::shared::trie_importer::TrieImporter;

    use super::*;

    /// Records every `set_root`; `has_root` reads the same set, so the core's
    /// post-import verification sees exactly what was recorded.
    struct RecordingImporter {
        recorded: Arc<Mutex<HashSet<Blake2b256Hash>>>,
    }

    impl TrieImporter for RecordingImporter {
        fn set_history_items(&self, _data: Vec<(Blake2b256Hash, Vec<u8>)>) {}
        fn set_data_items(&self, _data: Vec<(Blake2b256Hash, Vec<u8>)>) {}
        fn set_root(&self, key: &Blake2b256Hash) {
            self.recorded.lock().unwrap().insert(key.clone());
        }
    }

    impl RSpaceImporter for RecordingImporter {
        fn get_history_item(&self, _hash: Blake2b256Hash) -> Option<Vec<u8>> { None }

        fn has_data_items(&self, hashes: &[Blake2b256Hash]) -> Vec<bool> {
            vec![false; hashes.len()]
        }

        fn get_data_item(&self, _hash: &Blake2b256Hash) -> Option<Vec<u8>> { None }
    }

    fn core_with_store() -> (Core, Arc<Mutex<HashSet<Blake2b256Hash>>>) {
        let recorded = Arc::new(Mutex::new(HashSet::new()));
        let importer: Arc<dyn RSpaceImporter> = Arc::new(RecordingImporter {
            recorded: recorded.clone(),
        });
        let has_root: HasRootFn = {
            let recorded = recorded.clone();
            Arc::new(move |root| Ok(recorded.lock().unwrap().contains(root)))
        };
        (Core::new(importer, has_root), recorded)
    }

    fn deliver(core: &mut Core, message: StoreItemsMessage, valid: bool) -> Option<StatePartPath> {
        let (chunk, history_items, data_items) = core.accept(message)?;
        let validated = if valid {
            Ok(ValidChunk {
                history_items,
                data_items,
                complete: false,
                deferred: Vec::new(),
            })
        } else {
            Err(CasperError::RuntimeError("invalid".to_string()))
        };
        core.on_validated(chunk, validated)
    }

    fn root(tag: u8) -> Blake2b256Hash { Blake2b256Hash::from_bytes(vec![tag; 32]) }

    fn chunk(start: StatePartPath, last: StatePartPath, items: usize) -> StoreItemsMessage {
        StoreItemsMessage {
            start_path: start,
            last_path: last,
            history_items: (0..items)
                .map(|i| (root(0xE0 + i as u8), prost::bytes::Bytes::from_static(b"x")))
                .collect(),
            data_items: vec![],
            ..Default::default()
        }
    }

    /// The reason this module exists: a missing root, fetched and verified, so
    /// the block that deferred on it can pass on its next retry. Run 12's
    /// joiner recorded four slashable verdicts and poisoned ninety-one blocks
    /// for want of exactly this.
    #[test]
    fn a_fetched_root_is_imported_verified_and_visible() {
        let (mut core, recorded) = core_with_store();
        let r = root(0x4F);

        let path = core.on_fetch(r.clone()).expect("an absent root is fetched");
        assert_eq!(path, vec![(r.clone(), None)]);

        let more = deliver(&mut core, chunk(path.clone(), path.clone(), 2), true);
        assert!(more.is_none(), "a terminal chunk ends the walk");
        assert!(
            recorded.lock().unwrap().contains(&r),
            "the root must be recorded after its trie is imported — this is the \
             moment the deferred block's next retry starts succeeding"
        );
        assert!(core.pending.is_empty(), "nothing left outstanding");
        assert_eq!(core.take_outcomes(), vec![(r, StateFetchResult::Imported)]);
    }

    #[test]
    fn an_import_that_does_not_verify_is_reported_unverified() {
        let importer: Arc<dyn RSpaceImporter> = Arc::new(RecordingImporter {
            recorded: Arc::new(Mutex::new(HashSet::new())),
        });
        let mut core = Core::new(importer, Arc::new(|_| Ok(false)));
        let r = root(0x4F);
        let path = core.on_fetch(r.clone()).expect("fetch starts");
        deliver(&mut core, chunk(path.clone(), path, 2), true);
        assert_eq!(core.take_outcomes(), vec![(
            r,
            StateFetchResult::Dropped(StateFetchDrop::Unverified)
        )]);
    }

    /// Pagination continues the walk under the same root until the cursor is
    /// terminal; the root is recorded only at the end.
    #[test]
    fn a_paginated_walk_records_the_root_only_at_the_terminal() {
        let (mut core, recorded) = core_with_store();
        let r = root(0x4F);
        let cursor: StatePartPath = vec![(root(0x11), Some(3))];

        let first = core.on_fetch(r.clone()).expect("fetch starts");
        let next = deliver(&mut core, chunk(first, cursor.clone(), 1), true)
            .expect("non-terminal chunk paginates");
        assert_eq!(next, cursor);
        assert!(
            !recorded.lock().unwrap().contains(&r),
            "a root recorded before its trie is complete would verify against a lie"
        );

        let done = deliver(&mut core, chunk(cursor.clone(), cursor, 1), true);
        assert!(done.is_none());
        assert!(recorded.lock().unwrap().contains(&r));
    }

    #[test]
    fn an_invalid_chunk_is_not_imported_and_is_asked_again() {
        let (mut core, recorded) = core_with_store();
        let r = root(0x5A);

        let path = core.on_fetch(r.clone()).expect("fetch starts");
        assert_eq!(
            deliver(&mut core, chunk(path.clone(), path.clone(), 1), false),
            Some(path.clone())
        );
        assert!(
            !recorded.lock().unwrap().contains(&r),
            "a root was recorded from a chunk that failed validation"
        );
        core.pending.get_mut(&r).unwrap().sent_at -= RESEND_INTERVAL;
        assert_eq!(core.on_tick(), vec![path.clone()]);
        assert!(
            core.on_fetch(r).is_none(),
            "the fetch is still in flight, not dropped"
        );
    }

    #[test]
    fn at_most_max_in_flight_roots_are_requested_and_the_rest_wait() {
        let (mut core, _) = core_with_store();
        let roots: Vec<Blake2b256Hash> = (1..=MAX_PENDING_ROOTS as u8 + 2).map(root).collect();

        let started: Vec<StatePartPath> = roots
            .iter()
            .filter_map(|r| core.on_fetch(r.clone()))
            .collect();
        assert_eq!(started.len(), MAX_PENDING_ROOTS);
        assert!(core.fill_window().is_empty());
        assert!(core.on_fetch(roots[MAX_PENDING_ROOTS].clone()).is_none());

        let first = started[0].clone();
        assert!(deliver(&mut core, chunk(first.clone(), first, 1), true).is_none());
        assert_eq!(core.fill_window(), vec![vec![(
            roots[MAX_PENDING_ROOTS].clone(),
            None
        )]]);
        assert_eq!(core.pending.len(), MAX_PENDING_ROOTS);
    }

    #[test]
    fn a_queued_root_present_by_its_turn_is_reported_imported() {
        let (mut core, recorded) = core_with_store();
        let roots: Vec<Blake2b256Hash> = (1..=MAX_PENDING_ROOTS as u8 + 1).map(root).collect();
        let started: Vec<StatePartPath> = roots
            .iter()
            .filter_map(|r| core.on_fetch(r.clone()))
            .collect();
        let queued = roots[MAX_PENDING_ROOTS].clone();
        recorded.lock().unwrap().insert(queued.clone());

        let first = started[0].clone();
        deliver(&mut core, chunk(first.clone(), first, 1), true);
        assert!(
            core.fill_window().is_empty(),
            "a present root is not fetched"
        );
        assert!(
            core.take_outcomes()
                .contains(&(queued, StateFetchResult::Imported)),
            "the blocks waiting on a queued root are released when it is present"
        );
    }

    #[test]
    fn resends_of_an_unanswered_root_back_off() {
        let (mut core, _) = core_with_store();
        let r = root(0x4F);
        let path = core.on_fetch(r.clone()).expect("fetch starts");

        assert!(
            core.on_tick().is_empty(),
            "nothing is due before the interval"
        );
        core.pending.get_mut(&r).unwrap().sent_at -= RESEND_INTERVAL;
        assert_eq!(core.on_tick(), vec![path.clone()]);
        core.pending.get_mut(&r).unwrap().sent_at -= RESEND_INTERVAL;
        assert!(
            core.on_tick().is_empty(),
            "the second resend waits twice as long"
        );
        core.pending.get_mut(&r).unwrap().sent_at -= RESEND_INTERVAL;
        assert_eq!(core.on_tick(), vec![path]);
    }

    /// A peer that answers "terminal, empty" on the first chunk does not have
    /// the root. The fetch is dropped loudly and the root is never recorded —
    /// recording it would make later resets succeed against absent state.
    #[test]
    fn an_empty_terminal_first_chunk_is_a_peer_without_the_root() {
        let (mut core, recorded) = core_with_store();
        let r = root(0x4F);

        let path = core.on_fetch(r.clone()).expect("fetch starts");
        let more = deliver(&mut core, chunk(path.clone(), path, 0), true);
        assert!(more.is_none());
        assert!(
            !recorded.lock().unwrap().contains(&r),
            "a root the peer could not serve must not be recorded"
        );
        assert!(
            core.pending.is_empty(),
            "the failed fetch is dropped, not retried forever"
        );
        assert_eq!(core.take_outcomes(), vec![(
            r,
            StateFetchResult::Dropped(StateFetchDrop::PeerLacksRoot)
        )]);
    }

    /// Present and in-flight roots are not re-fetched; the budget bounds the
    /// lifetime total and degrades to deferral past it.
    #[test]
    fn fetches_are_deduplicated_and_budgeted() {
        let (mut core, recorded) = core_with_store();
        let r = root(0x4F);

        assert!(core.on_fetch(r.clone()).is_some());
        assert!(
            core.on_fetch(r.clone()).is_none(),
            "in flight: no second request"
        );

        recorded.lock().unwrap().insert(root(0x50));
        assert!(
            core.on_fetch(root(0x50)).is_none(),
            "a root already present is never fetched"
        );

        core.fetched_total = ROOT_FETCH_BUDGET;
        assert!(
            core.on_fetch(root(0x51)).is_none(),
            "past the budget the node degrades to deferral, never silent growth"
        );
        assert_eq!(
            core.take_outcomes(),
            vec![
                (root(0x50), StateFetchResult::Imported),
                (
                    root(0x51),
                    StateFetchResult::Dropped(StateFetchDrop::BudgetExhausted)
                ),
            ],
            "a present root is reported imported and an in-flight one reports nothing yet"
        );
    }
}
