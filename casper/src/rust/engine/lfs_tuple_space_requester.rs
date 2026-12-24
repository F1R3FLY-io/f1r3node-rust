// See casper/src/main/scala/coop/rchain/casper/engine/LfsTupleSpaceRequester.scala

use std::hash::Hash;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_stream;
use async_trait::async_trait;
use futures::Stream;
use imbl::HashMap;
use models::rust::casper::protocol::casper_message::{
    ApprovedBlock, DeferredItem, StoreItemsMessage, StoreItemsPrunedResponse, StoreValuePart,
    StoreValuePartRequest,
};
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::state::rspace_importer::{RSpaceImporter, RSpaceImporterInstance};
use tokio::sync::{broadcast, mpsc};

use crate::rust::engine::deferred_values::{
    missing_values, DeferredValue, PartOutcome, ValueFetch,
};
use crate::rust::errors::CasperError;
use crate::rust::metrics_constants::{
    CASPER_METRICS_SOURCE, INIT_TUPLE_SPACE_QUEUE_PENDING_METRIC,
};

// Last Finalized State processor for receiving Rholang state.

/// Possible request statuses
///
/// **Scala equivalent**: `trait ReqStatus` with case objects
/// - Init, Requested, Received, Done
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReqStatus {
    Init,      // Scala: case object Init extends ReqStatus
    Requested, // Scala: case object Requested extends ReqStatus
    Received,  // Scala: case object Received extends ReqStatus
    Done,      // Scala: case object Done extends ReqStatus
}

/// Definition of RSpace state path (history tree).
///
/// **Scala equivalent**: `type StatePartPath = Seq[(Blake2b256Hash, Option[Byte])]`
/// Elements in the sequence represents nested levels, with 'byte' as index
/// in pointers if node is PointerBlock.
pub type StatePartPath = Vec<(Blake2b256Hash, Option<u8>)>;

/// Number of nodes in LFS sync data transfer
///
/// **Scala equivalent**: `val pageSize = 750`
/// Per-request chunk size, carried in the request (the responder pages by
/// it); independent of `lfs_horizon_requester::PAGE_SIZE`.
pub const PAGE_SIZE: i32 = 750;

pub fn state_page_byte_budget(max_stream_message_size: u64) -> u64 {
    max_stream_message_size / 4 * 3
}

/// Trait that abstracts the network operations needed by the LFS tuple space requester
///
/// **Scala equivalent**: Function parameter `requestForStoreItem: (StatePartPath, Int) => F[Unit]`
/// in the stream method - we extract this into a trait for better Rust patterns
#[async_trait]
pub trait TupleSpaceRequesterOps: Send + Sync {
    fn subscribe_pruned_replies(&self) -> Option<broadcast::Receiver<StoreItemsPrunedResponse>> {
        None
    }

    /// Send request for state chunk
    ///
    /// **Scala equivalent**: `requestForStoreItem(id, pageSize)` call in broadcastStreams
    async fn request_for_store_item(
        &self,
        path: &StatePartPath,
        page_size: i32,
    ) -> Result<(), CasperError>;

    async fn request_for_value_part(
        &self,
        _path: &StatePartPath,
        _part: StoreValuePartRequest,
    ) -> Result<(), CasperError> {
        Err(value_parts_unsupported())
    }

    #[allow(clippy::too_many_arguments)]
    async fn validate_tuple_space_items(
        &self,
        history_items: StoreItems,
        data_items: StoreItems,
        deferred_items: Vec<DeferredItem>,
        start_path: StatePartPath,
        last_path: StatePartPath,
        page_take: i32,
        get_from_history: Arc<dyn RSpaceImporter>,
    ) -> Result<ValidChunk, CasperError> {
        validate_store_items(
            history_items,
            data_items,
            deferred_items,
            start_path,
            last_path,
            PAGE_SIZE,
            page_take,
            get_from_history,
        )
        .await
    }
}

pub(super) fn value_parts_unsupported() -> CasperError {
    CasperError::RuntimeError("This requester cannot ask for value parts".to_string())
}

pub(super) async fn receive_pruned_reply(
    receiver: Option<&mut broadcast::Receiver<StoreItemsPrunedResponse>>,
) -> Option<StoreItemsPrunedResponse> {
    let Some(receiver) = receiver else {
        return std::future::pending().await;
    };
    loop {
        match receiver.recv().await {
            Ok(reply) => return Some(reply),
            Err(broadcast::error::RecvError::Lagged(_)) => continue,
            Err(broadcast::error::RecvError::Closed) => return None,
        }
    }
}

pub(super) fn pruned_path_error(phase: &str, reply: &StoreItemsPrunedResponse) -> CasperError {
    CasperError::PrunedStatePath(format!(
        "{phase}: bootstrap pruned requested state path {:?} (retention floor {})",
        reply.start_path, reply.retention_floor
    ))
}

pub type StoreItems = Vec<(Blake2b256Hash, Vec<u8>)>;

pub struct ValidChunk {
    pub history_items: StoreItems,
    pub data_items: StoreItems,
    pub complete: bool,
    pub deferred: Vec<DeferredValue>,
}

#[allow(clippy::too_many_arguments)]
pub async fn validate_store_items(
    history_items: StoreItems,
    data_items: StoreItems,
    deferred_items: Vec<DeferredItem>,
    start_path: StatePartPath,
    last_path: StatePartPath,
    page_size: i32,
    page_take: i32,
    get_from_history: Arc<dyn RSpaceImporter>,
) -> Result<ValidChunk, CasperError> {
    tokio::task::spawn_blocking(move || {
        let deferred_keys: Vec<Blake2b256Hash> =
            deferred_items.iter().map(|item| item.key.clone()).collect();
        let kinds = RSpaceImporterInstance::page_take(page_size, page_take)
            .and_then(|take| {
                RSpaceImporterInstance::validate_page(
                    &history_items,
                    &data_items,
                    &deferred_keys,
                    start_path,
                    &last_path,
                    take,
                    0,
                    None,
                    get_from_history.clone(),
                )
            })
            .map_err(|e| CasperError::RuntimeError(e.to_string()))?;
        let deferred = missing_values(deferred_items, kinds, get_from_history.as_ref())
            .map_err(CasperError::RuntimeError)?;
        Ok(ValidChunk {
            complete: last_path.len() == 1,
            history_items,
            data_items,
            deferred,
        })
    })
    .await
    .map_err(|e| CasperError::RuntimeError(format!("State chunk validation failed: {}", e)))?
}

/// State to control processing of requests
///
/// **Scala equivalent**: `final case class ST[Key](private val d: Map[Key, ReqStatus])`
/// Note: Scala version is much simpler than block requester - no latest, lowerBound, etc.
#[derive(Debug, Clone, PartialEq)]
pub struct ST<Key: Hash + Eq + Clone> {
    d: HashMap<Key, ReqStatus>, // Scala: private val d: Map[Key, ReqStatus]
}

impl<Key: Hash + Eq + Clone> ST<Key> {
    /// Create requests state with initial keys.
    ///
    /// **Scala equivalent**: `ST.apply[Key](initial: Seq[Key]): ST[Key]` in companion object
    pub fn new(initial: Vec<Key>) -> Self {
        let d = initial
            .into_iter()
            .map(|key| (key, ReqStatus::Init))
            .collect();

        Self { d }
    }

    /// Adds new keys to Init state, ready for processing. Existing keys are skipped.
    ///
    /// **Scala equivalent**: `def add(keys: Set[Key]): ST[Key]`
    pub fn add(&self, keys: std::collections::HashSet<Key>) -> Self {
        let mut new_d = self.d.clone();

        // Add keys that don't already exist in the map, setting them to Init
        for key in keys {
            if !self.d.contains_key(&key) {
                new_d.insert(key, ReqStatus::Init);
            }
        }

        Self { d: new_d }
    }

    /// Get next keys not already requested or in case of resend together with Requested.
    ///
    /// **Scala equivalent**: `def getNext(resend: Boolean): (ST[Key], Seq[Key])`
    pub fn get_next(&self, resend: bool) -> (Self, Vec<Key>) {
        let mut new_d = self.d.clone();
        let mut requested_keys: Vec<Key> = Vec::new();

        for (key, status) in &self.d {
            match status {
                ReqStatus::Init => {
                    new_d.insert(key.clone(), ReqStatus::Requested);
                    requested_keys.push(key.clone());
                }
                ReqStatus::Requested if resend => requested_keys.push(key.clone()),
                _ => {}
            }
        }

        (Self { d: new_d }, requested_keys)
    }

    /// Confirm key is Received if it was Requested.
    ///
    /// **Scala equivalent**: `def received(k: Key): (ST[Key], Boolean)`
    pub fn received(&self, k: Key) -> (Self, bool) {
        // Accept both Requested and Init states to handle fast test scenarios
        // where responses arrive before the request processing loop runs.
        // In production (slow network), paths are Requested before responses arrive.
        // In tests (fast in-memory channels), paths might be Init when responses arrive.
        let current_status = self.d.get(&k);
        let is_valid = current_status == Some(&ReqStatus::Requested)
            || current_status == Some(&ReqStatus::Init);

        let new_d = if is_valid {
            let mut updated_d = self.d.clone();
            updated_d.insert(k, ReqStatus::Received);
            updated_d
        } else {
            self.d.clone()
        };

        (Self { d: new_d }, is_valid)
    }

    /// Return a Received key to Init so it is requested again.
    pub fn rejected(&self, k: Key) -> Self {
        let mut new_d = self.d.clone();
        if self.d.get(&k) == Some(&ReqStatus::Received) {
            new_d.insert(k, ReqStatus::Init);
        }
        Self { d: new_d }
    }

    /// Mark key as finished (Done).
    ///
    /// **Scala equivalent**: `def done(k: Key): ST[Key]`
    pub fn done(&self, k: Key) -> Self {
        let is_received = self.d.get(&k) == Some(&ReqStatus::Received);

        if is_received {
            let mut new_d = self.d.clone();
            new_d.insert(k, ReqStatus::Done);
            Self { d: new_d }
        } else {
            self.clone()
        }
    }

    /// Returns flag if all keys are marked as finished (Done).
    ///
    /// **Scala equivalent**: `def isFinished: Boolean`
    pub fn is_finished(&self) -> bool { !self.d.values().any(|status| *status != ReqStatus::Done) }

    pub fn len(&self) -> usize { self.d.len() }

    pub fn is_empty(&self) -> bool { self.d.is_empty() }

    pub fn done_count(&self) -> usize {
        self.d
            .values()
            .filter(|status| **status == ReqStatus::Done)
            .count()
    }
}

struct HeldChunk {
    chunk: ValidChunk,
    last_path: StatePartPath,
    fetch: ValueFetch,
}

/// Stream processor for tuple space requester operations
///
/// **Scala equivalent**: This corresponds to the collection of nested functions inside
/// `createStream(st, requestQueue, responseHashQueue)` in the Scala implementation:
/// - processBlock(block)
/// - validateReceivedBlock(block)  
/// - saveBlock(block)
/// - requestNext(resend)
/// We group these into a processor struct for better Rust organization
struct TupleSpaceStreamProcessor<T: TupleSpaceRequesterOps> {
    request_ops: T, // For network operations (broadcastStreams equivalent)
    state_importer: Arc<dyn RSpaceImporter>, // Scala: stateImporter parameter
    st: Arc<Mutex<ST<StatePartPath>>>, // Scala: st: Ref[F, ST[StatePartPath]]
    request_tx: mpsc::Sender<bool>, // Scala: requestQueue for triggering new request cycles
    held: std::collections::HashMap<StatePartPath, HeldChunk>,
    value_progress: usize,
}

impl<T: TupleSpaceRequesterOps> TupleSpaceStreamProcessor<T> {
    /// Create a new tuple space stream processor
    fn new(
        request_ops: T,
        state_importer: Arc<dyn RSpaceImporter>,
        st: Arc<Mutex<ST<StatePartPath>>>,
        request_tx: mpsc::Sender<bool>,
    ) -> Self {
        Self {
            request_ops,
            state_importer,
            st,
            request_tx,
            held: std::collections::HashMap::new(),
            value_progress: 0,
        }
    }

    /// Process incoming store items message from the network
    ///
    /// **Scala equivalent**: The main logic inside `responseStream` for handling `StoreItemsMessage`
    /// This combines the message destructuring and the validation/import workflow
    ///
    /// Returns whether the chunk was imported. A chunk that fails validation
    /// changes nothing but its path, which goes back to Init to be asked again.
    async fn process_store_items_message(
        &mut self,
        message: StoreItemsMessage,
    ) -> Result<bool, CasperError> {
        // Extract message fields (Scala: StoreItemsMessage(startPath, lastPath, historyItems, dataItems) = msg)
        let StoreItemsMessage {
            start_path,
            last_path,
            history_items,
            data_items,
            page_take,
            deferred_items,
            value_part,
        } = message;

        if let Some(part) = value_part {
            return self.process_value_part(start_path, part).await;
        }
        if self.held.contains_key(&start_path) {
            tracing::debug!("Ignoring a repeated chunk whose deferred values are being requested");
            return Ok(false);
        }

        // Convert Bytes to Vec<u8> for compatibility
        let history_items: Vec<(Blake2b256Hash, Vec<u8>)> = history_items
            .into_iter()
            .map(|(hash, bytes)| (hash, bytes.to_vec()))
            .collect();

        let data_items: Vec<(Blake2b256Hash, Vec<u8>)> = data_items
            .into_iter()
            .map(|(hash, bytes)| (hash, bytes.to_vec()))
            .collect();

        // Mark chunk as received (Scala: isReceived <- Stream.eval(st.modify(_.received(startPath))))
        let is_received = self.mark_chunk_received(start_path.clone()).await?;

        if !is_received {
            return Ok(false);
        }

        // Validate before the chunk can change any state: an invalid chunk must
        // neither be imported nor extend the request set with its last path.
        let total_validation_start = std::time::Instant::now();
        tracing::info!(
            "Validating and importing chunk for path (length: {}) - {} history items, {} data items",
            start_path.len(),
            history_items.len(),
            data_items.len()
        );
        // Scala: validateTupleSpaceItems(...)
        let mut chunk = match self
            .request_ops
            .validate_tuple_space_items(
                history_items,
                data_items,
                deferred_items,
                start_path.clone(),
                last_path.clone(),
                page_take,
                self.state_importer.clone(),
            )
            .await
        {
            Ok(chunk) => chunk,
            Err(err) => {
                tracing::warn!(
                    error = %err,
                    "Rejected invalid tuple space chunk for path (length: {}); it will be requested again",
                    start_path.len()
                );
                self.mark_chunk_rejected(start_path).await?;
                let _ = self.request_tx.try_send(false);
                return Ok(false);
            }
        };
        tracing::debug!(
            "Validation completed in {:?}",
            total_validation_start.elapsed()
        );

        if let Some(fetch) = ValueFetch::new(std::mem::take(&mut chunk.deferred)) {
            self.held.insert(start_path.clone(), HeldChunk {
                chunk,
                last_path,
                fetch,
            });
            self.mark_chunk_rejected(start_path).await?;
            let _ = self.request_tx.try_send(false);
            return Ok(true);
        }

        self.complete_chunk(start_path, last_path, chunk).await?;
        tracing::info!(
            "Chunk validation and import completed in {:?}",
            total_validation_start.elapsed()
        );
        Ok(true)
    }

    async fn process_value_part(
        &mut self,
        start_path: StatePartPath,
        part: StoreValuePart,
    ) -> Result<bool, CasperError> {
        let Some(held) = self.held.get_mut(&start_path) else {
            tracing::debug!("Ignoring a value part for a path that waits for none");
            return Ok(false);
        };
        let outcome = held.fetch.receive(part, &self.state_importer).await?;
        if outcome == PartOutcome::Ignored {
            return Ok(false);
        }
        {
            let mut state = self.st.lock().map_err(|_| {
                CasperError::StreamError(
                    "Failed to acquire state lock for process_value_part".to_string(),
                )
            })?;
            *state = state.received(start_path.clone()).0;
        }
        if outcome == PartOutcome::Complete {
            self.value_progress += 1;
            if let Some(held) = self.held.remove(&start_path) {
                self.complete_chunk(start_path, held.last_path, held.chunk)
                    .await?;
            }
            return Ok(true);
        }
        self.mark_chunk_rejected(start_path).await?;
        let _ = self.request_tx.try_send(false);
        if outcome == PartOutcome::Repeated {
            return Ok(false);
        }
        self.value_progress += 1;
        Ok(true)
    }

    async fn complete_chunk(
        &mut self,
        start_path: StatePartPath,
        last_path: StatePartPath,
        chunk: ValidChunk,
    ) -> Result<(), CasperError> {
        // Add next paths for requesting (Scala: st.update(_.add(Set(lastPath))))
        // Scala adds all lastPath values without checking if empty - match that behavior
        if !chunk.complete {
            let mut next_paths = std::collections::HashSet::new();
            next_paths.insert(last_path);
            self.add_next_paths(next_paths).await?;
        }

        // Trigger request processing after adding next paths (Scala: requestQueue.enqueue1(false))
        // Use non-blocking send to avoid deadlock. The biased select with response-first
        // ordering ensures fair scheduling between request and response processing.
        // If the channel is full (capacity 2), requests are already queued for processing.
        if let Err(_) = self.request_tx.try_send(false) {
            tracing::debug!("Request queue full - requests already pending");
        }

        self.import_chunk(chunk.history_items, chunk.data_items);

        // Mark chunk as done (Scala: st.update(_.done(startPath)))
        self.mark_chunk_done(start_path).await?;

        // Trigger request processing again after marking chunk as done (Scala: requestQueue.enqueue1(false))
        // Use non-blocking send to avoid deadlock when producer and consumer are in the same task
        if let Err(_) = self.request_tx.try_send(false) {
            tracing::debug!("Failed to trigger request processing - channel may be closed or full");
        }

        Ok(())
    }

    /// Import a validated chunk to RSpace
    ///
    /// **Scala equivalent**: The import part of the responseStream:
    /// ```scala
    /// val historySaveProcess = Stream.eval { stateImporter.setHistoryItems(...) }
    /// val dataSaveProcess = Stream.eval { stateImporter.setDataItems(...) }
    /// ```
    fn import_chunk(
        &self,
        history_items: Vec<(Blake2b256Hash, Vec<u8>)>,
        data_items: Vec<(Blake2b256Hash, Vec<u8>)>,
    ) {
        // Create history import task (Scala: stateImporter.setHistoryItems(...))
        let history_start = std::time::Instant::now();
        self.state_importer.set_history_items(history_items);
        let history_duration = history_start.elapsed();
        tracing::debug!("History import completed in {:?}", history_duration);

        // Create data import task (Scala: stateImporter.setDataItems(...))
        let data_start = std::time::Instant::now();
        self.state_importer.set_data_items(data_items);
        let data_duration = data_start.elapsed();
        tracing::debug!("Data import completed in {:?}", data_duration);
    }

    /// Read current state for next state chunks and send the requests
    ///
    /// **Scala equivalent**: The `requestNext(resend: Boolean)` nested function inside createStream
    /// which calls `broadcastStreams(ids).parJoinUnbounded.compile.drain`
    async fn request_next(&self, resend: bool) -> Result<(), CasperError> {
        // Check if stream is finished (no more requests)
        let (is_end, active_count) = {
            let state = self.st.lock().map_err(|_| {
                CasperError::StreamError(
                    "Failed to acquire state lock for request_next".to_string(),
                )
            })?;
            (state.is_finished(), state.d.len())
        };

        if resend {
            tracing::info!(
                "Processing resend request - active: {}, is_finished: {}",
                active_count,
                is_end
            );
        } else {
            tracing::debug!(
                "Processing new request - active: {}, is_finished: {}",
                active_count,
                is_end
            );
        }

        // Take next set of paths to request
        let paths = {
            let mut state = self.st.lock().map_err(|_| {
                CasperError::StreamError("Failed to acquire state lock for get_next".to_string())
            })?;
            let (new_state, next_paths) = state.get_next(resend);
            *state = new_state;
            next_paths
        };

        if paths.is_empty() {
            tracing::debug!("No new state paths to request (resend: {})", resend);
            return Ok(());
        }

        tracing::info!(
            "Requesting {} state paths (resend: {})",
            paths.len(),
            resend
        );

        // Send all requests in parallel (Scala: broadcastStreams(ids).parJoinUnbounded)
        if !is_end {
            let request_futures: Vec<_> = paths
                .into_iter()
                .map(|path| async move {
                    match self.held.get(&path).and_then(|held| held.fetch.next_part()) {
                        Some(part) => self.request_ops.request_for_value_part(&path, part).await,
                        None => {
                            self.request_ops
                                .request_for_store_item(&path, PAGE_SIZE)
                                .await
                        }
                    }
                })
                .collect();

            let results = futures::future::join_all(request_futures).await;
            let failed = results.iter().filter(|result| result.is_err()).count();
            if failed > 0 {
                tracing::warn!(
                    "LFS tuple-space: {}/{} chunk send(s) failed; paths remain pending for resend",
                    failed,
                    results.len()
                );
            }

            tracing::debug!("Completed broadcasting state chunk requests");
        }

        Ok(())
    }

    /// Mark chunk as received if it was requested
    ///
    /// **Scala equivalent**: `st.modify(_.received(startPath))` call in responseStream
    async fn mark_chunk_received(&self, start_path: StatePartPath) -> Result<bool, CasperError> {
        let was_init = {
            let state = self.st.lock().map_err(|_| {
                CasperError::StreamError(
                    "Failed to acquire state lock for mark_chunk_received".to_string(),
                )
            })?;

            state.d.get(&start_path) == Some(&ReqStatus::Init)
        };

        // If path was in Init state (response arrived before request was sent),
        // send the network request now to maintain proper request/response accounting.
        // This handles fast test scenarios where in-memory responses arrive before
        // the request processing loop runs, but we still need to account for the request.
        if was_init {
            self.request_ops
                .request_for_store_item(&start_path, PAGE_SIZE)
                .await?;
        }

        let mut state = self.st.lock().map_err(|_| {
            CasperError::StreamError(
                "Failed to acquire state lock for mark_chunk_received".to_string(),
            )
        })?;

        let (new_state, is_valid) = state.received(start_path.clone());
        *state = new_state;

        tracing::debug!(
            "Marked chunk as received for path (length: {}), was_valid: {}",
            start_path.len(),
            is_valid
        );

        Ok(is_valid)
    }

    /// Return a chunk that failed validation to Init so it is requested again
    async fn mark_chunk_rejected(&self, start_path: StatePartPath) -> Result<(), CasperError> {
        let mut state = self.st.lock().map_err(|_| {
            CasperError::StreamError(
                "Failed to acquire state lock for mark_chunk_rejected".to_string(),
            )
        })?;
        *state = state.rejected(start_path);
        Ok(())
    }

    /// Mark chunk as done after successful import
    ///
    /// **Scala equivalent**: `st.update(_.done(startPath))` call in responseStream
    async fn mark_chunk_done(&self, start_path: StatePartPath) -> Result<(), CasperError> {
        let mut state = self.st.lock().map_err(|_| {
            CasperError::StreamError("Failed to acquire state lock for mark_chunk_done".to_string())
        })?;

        let new_state = state.done(start_path.clone());
        *state = new_state.clone();

        tracing::debug!(
            "Marked chunk as done for path (length: {})",
            start_path.len()
        );

        Ok(())
    }

    /// Add new state paths for requesting (from lastPath in messages)
    ///
    /// **Scala equivalent**: `st.update(_.add(Set(lastPath)))` call in responseStream
    async fn add_next_paths(
        &self,
        paths: std::collections::HashSet<StatePartPath>,
    ) -> Result<(), CasperError> {
        if paths.is_empty() {
            return Ok(());
        }

        let mut state = self.st.lock().map_err(|_| {
            CasperError::StreamError("Failed to acquire state lock for add_next_paths".to_string())
        })?;

        let new_state = state.add(paths.clone());
        *state = new_state;

        tracing::debug!("Added {} new state paths for processing", paths.len());

        Ok(())
    }
}

/// Create a stream to receive tuple space needed for Last Finalized State.
///
/// **Scala equivalent**: The main `stream` method that creates the fs2.Stream[F, ST[StatePartPath]]
///
/// The Scala implementation structure:
/// 1. Extract stateHash from approvedBlock
/// 2. Create initial startRequest  
/// 3. Set root in stateImporter
/// 4. Create st: Ref[F, ST[StatePartPath]]
/// 5. Create requestQueue and responseHashQueue
/// 6. Return createStream(st, requestQueue, responseHashQueue) which has:
///    - requestStream (pulls and processes requests)
///    - responseStream (handles incoming messages)
///    - timeout handling with resendRequests
///    - final result with concurrency and termination
///
/// # Arguments
/// * `approved_block` - Last finalized block (Scala: approvedBlock: ApprovedBlock)
/// * `tuple_space_message_receiver` - Handler of tuple space messages (Scala: tupleSpaceMessageQueue)
/// * `request_timeout` - Time after request will be resent if not received (Scala: requestTimeout)
/// * `request_ops` - Network operations for requesting state chunks (Scala: requestForStoreItem function)
/// * `state_importer` - RSpace importer (Scala: stateImporter: RSpaceImporter[F])
///
/// # Returns
/// fs2.Stream processing all tuple space state (Scala: F[Stream[F, ST[StatePartPath]]])
pub async fn stream<T: TupleSpaceRequesterOps>(
    approved_block: &ApprovedBlock,
    mut tuple_space_message_receiver: mpsc::Receiver<StoreItemsMessage>,
    tuple_space_queue_pending: Arc<AtomicUsize>,
    request_timeout: Duration,
    request_ops: T,
    state_importer: Arc<dyn RSpaceImporter>,
    overall_deadline: Duration,
) -> Result<
    (
        impl Stream<Item = ST<StatePartPath>>,
        Arc<Mutex<Option<CasperError>>>,
    ),
    CasperError,
> {
    use crate::rust::util::proto_util;

    // 1. Extract state hash (Scala: Blake2b256Hash.fromByteString(ProtoUtil.postStateHash(approvedBlock.candidate.block)))
    let state_hash_bytes = proto_util::post_state_hash(&approved_block.candidate.block);
    let state_hash = Blake2b256Hash::from_bytes(state_hash_bytes.to_vec());

    // 2. Create start request (Scala: val startRequest: StatePartPath = Seq((stateHash, None)))
    let start_request: StatePartPath = vec![(state_hash.clone(), None)];

    // 4. Create ST state (Scala: st <- Ref.of[F, ST[StatePartPath]](ST(Seq(startRequest))))
    let st = Arc::new(Mutex::new(ST::new(vec![start_request.clone()])));

    // 5. Create request queue (Scala: requestQueue <- Queue.bounded[F, Boolean](maxSize = 2))
    let (request_tx, mut request_rx) = mpsc::channel::<bool>(2);

    // 6. Enqueue initial request (Scala: requestQueue.enqueue1(false))
    request_tx
        .send(false)
        .await
        .map_err(|_| CasperError::StreamError("Failed to send initial request".to_string()))?;

    let mut pruned_replies = request_ops.subscribe_pruned_replies();
    // Create the stream processor
    let mut processor =
        TupleSpaceStreamProcessor::new(request_ops, state_importer, st.clone(), request_tx.clone());

    tracing::info!("LFS Tuple Space Requester stream initialized - starting processing");

    let max_request_timeout = crate::rust::engine::lfs_block_requester::LFS_MAX_REQUEST_TIMEOUT;
    let last_error: Arc<Mutex<Option<CasperError>>> = Arc::new(Mutex::new(None));
    let last_error_for_stream = last_error.clone();

    // 7. Create and return the main stream (Scala: createStream equivalent)
    let stream = async_stream::stream! {
        // Exponential backoff: current timeout starts at request_timeout,
        // doubles on each idle timeout (up to max_request_timeout),
        // resets to request_timeout when a response is received.
        let mut current_timeout = request_timeout;
        let mut idle_timeout = Box::pin(tokio::time::sleep(current_timeout));
        let mut no_progress_deadline = Box::pin(tokio::time::sleep(overall_deadline));
        let mut last_progress = std::time::Instant::now();
        let mut last_done: usize = 0;
        let mut last_value_progress: usize = 0;

        // Main stream processing loop (Scala: requestStream.evalMap(_ => st.get).onIdle(...).terminateAfter(...) concurrently responseStream)
        loop {
            tokio::select! {
                // IMPORTANT: biased prevents starvation - ensures fair scheduling between arms
                // Without this, request_rx could starve tuple_space_message_receiver
                biased;

                // Polled before the responses: a peer that keeps the response queue
                // non-empty must not hold off the no-progress deadline.
                _ = &mut no_progress_deadline => {
                    tracing::error!(
                        "LFS tuple-space: no progress for {:?} (deadline {:?}); giving up",
                        last_progress.elapsed(),
                        overall_deadline
                    );
                    *last_error_for_stream.lock().expect("last_error lock") =
                        Some(CasperError::RuntimeError(format!(
                            "LFS tuple-space: peer made no progress within {:?}",
                            overall_deadline
                        )));
                    break;
                }

                Some(reply) = receive_pruned_reply(pruned_replies.as_mut()) => {
                    let is_requested = st.lock().expect("state lock").d.get(&reply.start_path)
                        == Some(&ReqStatus::Requested);
                    if is_requested {
                        *last_error_for_stream.lock().expect("last_error lock") =
                            Some(pruned_path_error("LFS tuple-space", &reply));
                        break;
                    }
                }

                // Prioritize incoming responses over new requests for better flow
                // Response stream processing (Scala: responseStream) - check FIRST for fairness
                Some(message) = tuple_space_message_receiver.recv() => {
                    let _ = tuple_space_queue_pending.fetch_update(
                        Ordering::AcqRel,
                        Ordering::Acquire,
                        |curr| Some(curr.saturating_sub(1)),
                    );
                    metrics::gauge!(
                        INIT_TUPLE_SPACE_QUEUE_PENDING_METRIC,
                        "source" => CASPER_METRICS_SOURCE
                    )
                    .set(tuple_space_queue_pending.load(Ordering::Relaxed) as f64);

                    let imported = match processor.process_store_items_message(message).await {
                        Ok(imported) => {
                            tracing::debug!("Store items message processed (imported: {})", imported);
                            imported
                        }
                        Err(e) => {
                            tracing::error!(error = ?e, "store items message processing failed; terminating stream");
                            *last_error_for_stream.lock().expect("last_error lock") = Some(e);
                            break;
                        }
                    };

                    // Get current state after processing response
                    let current_state = {
                        match st.lock() {
                            Ok(state) => state.clone(),
                            Err(e) => {
                                tracing::error!(error = ?e, "state lock acquisition failed during response processing");
                                continue;
                            }
                        }
                    };

                    let done = current_state.done_count();
                    if done > last_done || processor.value_progress > last_value_progress {
                        last_done = done;
                        last_value_progress = processor.value_progress;
                        last_progress = std::time::Instant::now();
                        no_progress_deadline
                            .as_mut()
                            .reset(tokio::time::Instant::now() + overall_deadline);
                    }

                    // Check termination condition
                    let is_finished = current_state.is_finished();

                    if is_finished {
                        processor.state_importer.set_root(&state_hash);
                        tracing::info!("Response processing completed - all state downloaded");
                        yield current_state;
                        break;
                    }

                    // Reset idle timeout and backoff only for an imported chunk: a
                    // peer that sends nothing but rejected chunks must still run
                    // into the no-progress deadline.
                    if imported {
                        current_timeout = request_timeout;
                        idle_timeout = Box::pin(tokio::time::sleep(current_timeout));
                    }

                    // Emit state to stream
                    yield current_state;
                }

                // Request stream processing (Scala: requestStream.evalMap(_ => st.get))
                Some(resend_flag) = request_rx.recv() => {
                    match processor.request_next(resend_flag).await {
                        Ok(()) => {
                            tracing::debug!("Request processing completed (resend: {})", resend_flag);
                        }
                        Err(e) => {
                            tracing::error!(error = ?e, "tuple space request processing failed");
                            // Continue processing other arms instead of breaking
                            continue;
                        }
                    }

                    // Get current state and emit to stream (Scala: .evalMap(_ => st.get))
                    let current_state = {
                        match st.lock() {
                            Ok(state) => state.clone(),
                            Err(e) => {
                                tracing::error!(error = ?e, "state lock acquisition failed during request processing");
                                continue;
                            }
                        }
                    };

                    // Check termination condition (Scala: .terminateAfter(_.isFinished))
                    if current_state.is_finished() {
                        tracing::info!("Tuple space processing completed - all state downloaded");
                        yield current_state;
                        break;
                    }

                    // Reset idle timeout and backoff due to activity
                    current_timeout = request_timeout;
                    idle_timeout = Box::pin(tokio::time::sleep(current_timeout));

                    // Emit state to stream
                    yield current_state;
                }

                // Timeout handling with exponential backoff (Scala: .onIdleWithBackoff)
                _ = &mut idle_timeout => {
                    let stalled_for = last_progress.elapsed();
                    let next_timeout = current_timeout.saturating_mul(2).min(max_request_timeout);
                    tracing::warn!(
                        "No tuple space state responses for {:?} (stalled {:?} of {:?}). Resending requests. (backoff: {:?} -> {:?})",
                        current_timeout,
                        stalled_for,
                        overall_deadline,
                        current_timeout,
                        next_timeout
                    );

                    // Trigger resend request (Scala: resendRequests = requestQueue.enqueue1(true))
                    match request_tx.try_send(true) {
                        Ok(()) => {
                            tracing::debug!("Timeout triggered - resend request enqueued successfully");
                            // Exponential backoff: double the timeout up to max_request_timeout
                            current_timeout = next_timeout;
                            idle_timeout = Box::pin(tokio::time::sleep(current_timeout));
                        }
                        Err(e) => {
                            tracing::error!(error = ?e, "resend request enqueue failed: channel error or full");
                            tracing::warn!("Request queue channel appears closed or full, checking if stream should terminate");

                            // Check if we should terminate gracefully
                            let should_terminate = {
                                match st.lock() {
                                    Ok(state) => state.is_finished(),
                                    Err(_) => {
                                        tracing::error!("state lock acquisition failed while checking stream termination");
                                        true // Assume termination if we can't check state
                                    }
                                }
                            };

                            if should_terminate {
                                tracing::info!("Stream terminating gracefully - processing appears complete");
                                break;
                            }
                            // Exponential backoff even on error
                            current_timeout = next_timeout;
                            idle_timeout = Box::pin(tokio::time::sleep(current_timeout));
                        }
                    }
                }
            }
        }

        // Final state emission (similar to block requester pattern)
        let final_state = {
            match st.lock() {
                Ok(state) => {
                    let final_stats = (
                        state.d.len(),
                        state.is_finished()
                    );
                    tracing::info!("LFS Tuple Space Requester stream completed - Final state: active: {}, is_finished: {}",
                        final_stats.0, final_stats.1);

                    if final_stats.1 {
                        tracing::info!("LFS Tuple Space Requester completed successfully - all required state downloaded");
                    } else {
                        tracing::warn!("LFS Tuple Space Requester terminated with incomplete state - some state may be missing");
                    }

                    Some(state.clone())
                }
                Err(e) => {
                    tracing::error!(error = ?e, "final state lock acquisition failed");
                    None
                }
            }
        };

        // Emit final state if available
        if let Some(final_state) = final_state {
            yield final_state;
        }

        tracing::info!("LFS Tuple Space Requester stream processing completed");
    };

    Ok((stream, last_error))
}
