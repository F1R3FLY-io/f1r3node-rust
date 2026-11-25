// See /home/spreston/src/firefly/f1r3fly/rspace/src/main/scala/coop/rchain/
// rspace/ReplayRSpace.scala

// NOTE: Manual marks are used instead of trace_i() because async functions
// are not compatible with the current Span trait's FnOnce closure pattern.
// This matches Scala's Span[F].traceI() semantics for async operations.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Debug;
use std::hash::Hash;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use async_trait::async_trait;
use dashmap::DashMap;
use serde::Serialize;
use tracing::{Level, event};

use super::candidate_order::order_candidates_with_index;
use super::checkpoint::SoftCheckpoint;
use super::data_index::{CandidatePool, RSpaceDataIndex};
use super::errors::RSpaceError;
use super::hashing::blake2b256_hash::Blake2b256Hash;
use super::hashing::stable_hash_provider::StableHashSerialize;
use super::history::history_reader::HistoryReader;
use super::history::instances::radix_history::RadixHistory;
use super::install_epoch::InstallEpoch;
use super::logging::{BasicLogger, RSpaceLogger};
use super::r#match::Match;
use super::metrics_constants::{
    CONSUME_COMM_LABEL, PRODUCE_COMM_LABEL, REPLAY_RSPACE_METRICS_SOURCE,
    REPLAY_WAITING_CONTINUATIONS_CHANNEL_DEPTH_METRIC,
    REPLAY_WAITING_CONTINUATIONS_ESTIMATE_METRIC,
    REPLAY_WAITING_CONTINUATIONS_MATCHED_TOTAL_METRIC,
    REPLAY_WAITING_CONTINUATIONS_STORED_TOTAL_METRIC,
};
use super::rho_path::RhoPathEncode;
use super::rspace_interface::{
    ContResult, ISpace, MaybeConsumeResult, MaybeProduceCandidate, MaybeProduceResult, RSpaceResult,
};
use super::trace::Log;
use super::trace::event::{COMM, Consume, Event, IOEvent, Produce};
use super::util::unpack_option;
use crate::rspace::checkpoint::Checkpoint;
use crate::rspace::history::history_repository::HistoryRepository;
use crate::rspace::hot_store::{
    AcceptedMatch, AcceptedMatchOutcome, ContinuationVersion, HotStore, HotStoreInstances,
    StoredContinuationCommit,
};
use crate::rspace::internal::*;
#[cfg(test)]
use crate::rspace::persistence::journal_owner_hooks;
use crate::rspace::serializers::cold_store_decode::ColdStoreDecode;
use crate::rspace::space_matcher::SpaceMatcher;
use crate::rspace::state::rspace_state_authority::DurableViewV1;

#[repr(C)]
#[derive(Clone)]
pub struct ReplayRSpace<C, P, A, K> {
    history_repository:
        Arc<std::sync::RwLock<Arc<Box<dyn HistoryRepository<C, P, A, K> + Send + Sync + 'static>>>>,
    pub store: Arc<std::sync::RwLock<Arc<Box<dyn HotStore<C, P, A, K>>>>>,
    installs: Arc<Mutex<HashMap<Vec<C>, Install<P, K>>>>,
    event_log: Arc<Mutex<Log>>,
    produce_counter: Arc<Mutex<BTreeMap<Produce, i32>>>,
    matcher: Arc<Box<dyn Match<P, A, K>>>,
    pub replay_data: Arc<Mutex<MultisetMultiMap<IOEvent, COMM>>>,
    logger: Arc<Mutex<Box<dyn RSpaceLogger<C, P, A, K>>>>,
    replay_waiting_continuations_estimate: Arc<AtomicI64>,
    phase_a_locks: Arc<DashMap<u64, Arc<tokio::sync::Mutex<()>>>>,
    phase_b_locks: Arc<DashMap<u64, Arc<tokio::sync::Mutex<()>>>>,
    /// Coordinates checkpoint/reset publication with replay mutations. The
    /// hot store remains copy-on-write, but its root, replay log, and history
    /// authority must be observed as one transaction boundary.
    operation_gate: Arc<tokio::sync::RwLock<()>>,
    durable_view: Option<Arc<DurableViewV1<C, P, A, K>>>,
    install_epoch: Arc<InstallEpoch>,
}

impl<C, P, A, K> ReplayRSpace<C, P, A, K>
where
    C: Clone
        + Debug
        + Default
        + StableHashSerialize
        + RhoPathEncode
        + ColdStoreDecode
        + std::hash::Hash
        + Ord
        + Eq
        + 'static
        + Sync
        + Send,
    P: Clone + Debug + Default + Serialize + StableHashSerialize + 'static + Sync + Send,
    A: Clone
        + Debug
        + Default
        + Serialize
        + StableHashSerialize
        + RhoPathEncode
        + ColdStoreDecode
        + 'static
        + Sync
        + Send,
    K: Clone + Debug + Default + Serialize + StableHashSerialize + 'static + Sync + Send,
{
    async fn reset_inner(&self, root: &Blake2b256Hash) -> Result<(), RSpaceError> {
        let next_history = self.get_history_repository().reset(root)?;
        let install_window = self.install_epoch.begin();
        *self.history_repository.write().expect("history write lock") = Arc::new(next_history);

        *self.event_log.lock().expect("event log lock") = Vec::new();
        *self.produce_counter.lock().expect("produce counter lock") = BTreeMap::new();
        self.phase_a_locks.clear();
        self.phase_b_locks.clear();

        let history_reader = self.get_history_repository().get_history_reader(root)?;
        self.create_new_hot_store(history_reader);
        self.restore_installs();
        drop(install_window);
        self.replay_waiting_continuations_estimate
            .store(0, Ordering::Relaxed);
        metrics::gauge!(
            REPLAY_WAITING_CONTINUATIONS_ESTIMATE_METRIC,
            "source" => REPLAY_RSPACE_METRICS_SOURCE
        )
        .set(0.0);

        Ok(())
    }

    fn reset_durable_view(
        &self,
        view: &DurableViewV1<C, P, A, K>,
        root: &Blake2b256Hash,
    ) -> Result<(), RSpaceError> {
        let next_history = self.get_history_repository().reset(root)?;
        let (base, next_store) = view.view_at(&next_history.root())?;
        let install_window = self.install_epoch.begin();
        *self.history_repository.write().expect("history write lock") = Arc::new(next_history);
        self.event_log.lock().expect("event log lock").clear();
        self.produce_counter
            .lock()
            .expect("produce counter lock")
            .clear();
        self.phase_a_locks.clear();
        self.phase_b_locks.clear();
        *self.store.write().expect("store write lock") = Arc::new(next_store);
        view.record_base(base);
        self.restore_installs();
        drop(install_window);
        self.replay_waiting_continuations_estimate
            .store(0, Ordering::Relaxed);
        metrics::gauge!(
            REPLAY_WAITING_CONTINUATIONS_ESTIMATE_METRIC,
            "source" => REPLAY_RSPACE_METRICS_SOURCE
        )
        .set(0.0);
        Ok(())
    }

    fn load_replay_data(
        replay_data: &MultisetMultiMap<IOEvent, COMM>,
        log: &Log,
    ) -> Result<(), RSpaceError> {
        let (io_events, comm_events): (Vec<_>, Vec<_>) =
            log.iter().partition(|event| match event {
                Event::IoEvent(IOEvent::Produce(_)) => true,
                Event::IoEvent(IOEvent::Consume(_)) => true,
                Event::Comm(_) => false,
            });

        let new_stuff: HashSet<_> = io_events.into_iter().collect();

        for event in comm_events {
            match event {
                Event::Comm(comm) => {
                    let comm_cloned = comm.clone();
                    let (consume, produces) = (comm_cloned.consume, comm_cloned.produces);
                    let produce_io_events: Vec<IOEvent> = produces
                        .into_iter()
                        .map(|produce| IOEvent::Produce(produce))
                        .collect();

                    let mut io_events = produce_io_events.clone();
                    io_events.insert(0, IOEvent::Consume(consume));

                    for io_event in io_events {
                        let io_event_converted: Event = match io_event {
                            IOEvent::Produce(ref p) => Event::IoEvent(IOEvent::Produce(p.clone())),
                            IOEvent::Consume(ref c) => Event::IoEvent(IOEvent::Consume(c.clone())),
                        };

                        if new_stuff.contains(&io_event_converted) {
                            replay_data.add_binding(io_event, comm.clone());
                        }
                    }
                    Ok(())
                }
                _ => Err(RSpaceError::BugFoundError(
                    "BUG FOUND: only COMM events are expected here".to_string(),
                )),
            }?
        }

        Ok(())
    }

    fn check_replay_data_locked(&self) -> Result<(), RSpaceError> {
        let replay_data = self.replay_data.lock().expect("replay data lock");
        if replay_data.is_empty() {
            Ok(())
        } else {
            Err(RSpaceError::BugFoundError(format!(
                "Unused COMM event: replayData multimap has {} elements left",
                replay_data.map.len()
            )))
        }
    }

    async fn create_durable_checkpoint(
        &self,
        view: &DurableViewV1<C, P, A, K>,
    ) -> Result<Checkpoint, RSpaceError> {
        let permit = Arc::clone(&self.operation_gate).write_owned().await;
        self.check_replay_data_locked()?;
        let hot = self.get_store();
        let (root, _operation_guard) = view.checkpoint(permit, &self.operation_gate, &hot).await?;
        #[cfg(test)]
        journal_owner_hooks::run(
            journal_owner_hooks::JournalOwnerHookPoint::BeforeViewInstallation,
        );
        let (base, next_store) = view.view_at(&root)?;
        let next_history = self.get_history_repository().reset(&root)?;
        let install_window = self.install_epoch.begin();
        *self.history_repository.write().expect("history write lock") = Arc::new(next_history);
        let log = std::mem::take(&mut *self.event_log.lock().expect("event log lock"));
        self.produce_counter
            .lock()
            .expect("produce counter lock")
            .clear();
        *self.store.write().expect("store write lock") = Arc::new(next_store);
        view.record_base(base);
        self.restore_installs();
        drop(install_window);
        Ok(Checkpoint { root, log })
    }

    pub fn get_store(&self) -> Arc<Box<dyn HotStore<C, P, A, K>>> {
        self.store.read().expect("store read lock").clone()
    }

    /// `E(S)` for the replay space — see
    /// [`crate::rspace::space_matcher::SpaceMatcher::enumerate_enabled_rendezvous`],
    /// which is where the whole query lives. Byte-for-byte the same three lines
    /// as `RSpace::enabled_rendezvous`; the shared default method is what makes
    /// play and replay enumerate identically rather than agreeing by assertion.
    ///
    /// Read-only: no store mutation, no event log entry, no `replay_data`
    /// consumption. Replay orders continuations through
    /// `order_candidates_with_index` and data through the same PathMap-backed
    /// candidate pools as play, so an identical hot store produces the same
    /// `E(S)` in the same order.
    pub fn enabled_rendezvous(&self) -> Vec<ProduceCandidate<C, P, A, K>> {
        self.enumerate_enabled_rendezvous(&self.matcher, &self.get_store())
    }

    pub fn get_history_repository(
        &self,
    ) -> Arc<Box<dyn HistoryRepository<C, P, A, K> + Send + Sync + 'static>> {
        self.history_repository
            .read()
            .expect("history read lock")
            .clone()
    }

    fn channel_hash(channel: &C) -> u64 {
        use std::hash::Hasher;
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        channel.hash(&mut hasher);
        hasher.finish()
    }

    async fn acquire_locks(
        lock_map: &DashMap<u64, Arc<tokio::sync::Mutex<()>>>,
        keys: &[u64],
    ) -> ChannelLockGuard {
        let mut sorted_keys: Vec<u64> = keys.to_vec();
        sorted_keys.sort();
        sorted_keys.dedup();

        let mut held: Vec<HeldLock> = Vec::with_capacity(sorted_keys.len());
        for k in &sorted_keys {
            let lock = lock_map
                .entry(*k)
                .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
                .clone();
            let guard = lock.clone().lock_owned().await;
            held.push(HeldLock {
                _guard: guard,
                _lock: lock,
            });
        }

        ChannelLockGuard { _held: held }
    }

    async fn consume_lock(&self, channel_hashes: &[u64]) -> (ChannelLockGuard, ChannelLockGuard) {
        let phase_a = Self::acquire_locks(&self.phase_a_locks, channel_hashes).await;
        let phase_b = Self::acquire_locks(&self.phase_b_locks, channel_hashes).await;
        (phase_a, phase_b)
    }

    async fn produce_lock(&self, channel: &C) -> (ChannelLockGuard, ChannelLockGuard) {
        let channel_hash = Self::channel_hash(channel);
        let phase_a = Self::acquire_locks(&self.phase_a_locks, &[channel_hash]).await;

        let store = self.get_store();
        let join_hashes: Vec<u64> = store
            .get_joins(channel)
            .into_iter()
            .flatten()
            .map(|ch| Self::channel_hash(&ch))
            .collect();

        let phase_b = Self::acquire_locks(&self.phase_b_locks, &join_hashes).await;
        (phase_a, phase_b)
    }

    fn revert_durable_view(
        &self,
        view: &DurableViewV1<C, P, A, K>,
        checkpoint: SoftCheckpoint<C, P, A, K>,
    ) -> Result<(), RSpaceError> {
        let reverted = view.store_on_base(checkpoint.cache_snapshot)?;
        reverted.rebase_pending_deltas(
            &checkpoint.pending_data_delta,
            &checkpoint.pending_continuation_delta,
            &checkpoint.pending_continuation_content,
            &checkpoint.pending_continuation_source_bytes,
            &checkpoint.pending_join_delta,
        )?;
        *self.store.write().expect("store write lock") = Arc::new(reverted);
        *self.event_log.lock().expect("event log lock") = checkpoint.log;
        *self.produce_counter.lock().expect("produce counter lock") = checkpoint.produce_counter;
        Ok(())
    }
}

struct HeldLock {
    _guard: tokio::sync::OwnedMutexGuard<()>,
    _lock: Arc<tokio::sync::Mutex<()>>,
}

struct ChannelLockGuard {
    _held: Vec<HeldLock>,
}

impl<C, P, A, K> SpaceMatcher<C, P, A, K> for ReplayRSpace<C, P, A, K>
where
    C: Clone
        + Debug
        + Default
        + StableHashSerialize
        + RhoPathEncode
        + ColdStoreDecode
        + std::hash::Hash
        + Ord
        + Eq
        + 'static
        + Sync
        + Send,
    P: Clone + Debug + Default + Serialize + StableHashSerialize + 'static + Sync + Send,
    A: Clone
        + Debug
        + Default
        + Serialize
        + StableHashSerialize
        + RhoPathEncode
        + ColdStoreDecode
        + 'static
        + Sync
        + Send,
    K: Clone + Debug + Default + Serialize + StableHashSerialize + 'static + Sync + Send,
{
}

#[async_trait]
impl<C, P, A, K> ISpace<C, P, A, K> for ReplayRSpace<C, P, A, K>
where
    C: Clone
        + Debug
        + Default
        + StableHashSerialize
        + RhoPathEncode
        + ColdStoreDecode
        + std::hash::Hash
        + Ord
        + Eq
        + 'static
        + Sync
        + Send,
    P: Clone + Debug + Default + Serialize + StableHashSerialize + 'static + Sync + Send,
    A: Clone
        + Debug
        + Default
        + Serialize
        + StableHashSerialize
        + RhoPathEncode
        + ColdStoreDecode
        + 'static
        + Sync
        + Send,
    K: Clone + Debug + Default + Serialize + StableHashSerialize + 'static + Sync + Send,
{
    async fn create_checkpoint(&self) -> Result<Checkpoint, RSpaceError> {
        if let Some(view) = self.durable_view.as_deref() {
            return self.create_durable_checkpoint(view).await;
        }
        let _operation_guard = self.operation_gate.write().await;
        self.check_replay_data_locked()?;

        let changes = self.get_store().checkpoint_changes()?;
        let next_history = self.get_history_repository().checkpoint(changes)?;
        let install_window = self.install_epoch.begin();
        *self.history_repository.write().expect("history write lock") = Arc::new(next_history);

        let history_reader = self
            .get_history_repository()
            .get_history_reader(&self.get_history_repository().root())?;

        self.create_new_hot_store(history_reader);
        self.restore_installs();
        drop(install_window);

        Ok(Checkpoint {
            root: self.get_history_repository().root(),
            log: Vec::new(),
        })
    }

    async fn reset(&self, root: &Blake2b256Hash) -> Result<(), RSpaceError> {
        let _operation_guard = self.operation_gate.write().await;
        if let Some(view) = self.durable_view.as_deref() {
            return self.reset_durable_view(view, root);
        }
        self.reset_inner(root).await
    }

    async fn consume_result(
        &self,
        channel: Vec<C>,
        pattern: Vec<P>,
    ) -> Result<Option<(K, Vec<A>)>, RSpaceError> {
        let consume_res = self
            .consume(channel, pattern, K::default(), false, BTreeSet::new())
            .await?;
        Ok(unpack_option(&consume_res))
    }

    async fn get_data(&self, channel: &C) -> Vec<Datum<A>> {
        self.install_epoch
            .read(|| self.get_store().get_data(channel))
            .await
    }

    async fn get_waiting_continuations(&self, channels: Vec<C>) -> Vec<WaitingContinuation<P, K>> {
        self.install_epoch
            .read(|| self.get_store().get_continuations(&channels))
            .await
    }

    async fn get_joins(&self, channel: C) -> Vec<Vec<C>> {
        self.install_epoch
            .read(|| self.get_store().get_joins(&channel))
            .await
    }

    async fn remove_all_data(&self, channel: &C) -> Result<(), RSpaceError> {
        let _operation_guard = self.operation_gate.read().await;
        self.get_store().remove_all_data(channel)
    }

    async fn remove_all_continuations(&self, channels: Vec<C>) -> Result<(), RSpaceError> {
        let _operation_guard = self.operation_gate.read().await;
        self.get_store().remove_all_continuations(&channels);
        Ok(())
    }

    async fn clear(&self) -> Result<(), RSpaceError> {
        let _operation_guard = self.operation_gate.write().await;
        if let Some(view) = self.durable_view.as_deref() {
            let empty_root = self.get_history_repository().empty_root();
            self.reset_durable_view(view, &empty_root)?;
            self.replay_data.lock().expect("replay data lock").clear();
            return Ok(());
        }
        self.replay_data.lock().expect("replay data lock").clear();
        self.reset_inner(&RadixHistory::empty_root_node_hash())
            .await
    }

    async fn get_root(&self) -> Blake2b256Hash {
        self.install_epoch
            .read(|| self.get_history_repository().root())
            .await
    }

    async fn to_map(&self) -> HashMap<Vec<C>, Row<P, A, K>> {
        self.install_epoch.read(|| self.get_store().to_map()).await
    }

    async fn create_soft_checkpoint(&self) -> SoftCheckpoint<C, P, A, K> {
        let _operation_guard = self.operation_gate.write().await;
        let cache_snapshot = self.get_store().snapshot();
        let curr_event_log = std::mem::take(&mut *self.event_log.lock().expect("event log lock"));
        let curr_produce_counter =
            std::mem::take(&mut *self.produce_counter.lock().expect("produce counter lock"));
        let pending = self
            .get_store()
            .pending_deltas()
            .expect("replay hot store journal snapshot");
        let pending_data_delta = pending
            .data
            .expect("replay hot store must expose a data journal for soft checkpoints");
        let pending_continuation_delta = pending
            .continuations
            .expect("replay hot store must expose a continuation journal for soft checkpoints");
        let pending_continuation_content = pending
            .continuation_content
            .expect("replay hot store must expose continuation content transitions");
        let pending_continuation_source_bytes = pending
            .continuation_source_bytes
            .expect("replay hot store must expose continuation source bytes");
        let pending_join_delta = pending
            .joins
            .expect("replay hot store must expose a join journal for soft checkpoints");

        SoftCheckpoint {
            cache_snapshot,
            log: curr_event_log,
            produce_counter: curr_produce_counter,
            pending_data_delta,
            pending_continuation_delta,
            pending_continuation_content,
            pending_continuation_source_bytes,
            pending_join_delta,
        }
    }

    async fn take_event_log(&self) -> Log {
        let _operation_guard = self.operation_gate.write().await;
        let curr_event_log = std::mem::take(&mut *self.event_log.lock().expect("event log lock"));
        let _ = std::mem::take(&mut *self.produce_counter.lock().expect("produce counter lock"));
        curr_event_log
    }

    async fn revert_to_soft_checkpoint(
        &self,
        checkpoint: SoftCheckpoint<C, P, A, K>,
    ) -> Result<(), RSpaceError> {
        let _operation_guard = self.operation_gate.write().await;
        if let Some(view) = self.durable_view.as_deref() {
            return self.revert_durable_view(view, checkpoint);
        }
        let history = self.get_history_repository();
        let history_reader = history.get_history_reader(&history.root())?;
        let hot_store = HotStoreInstances::create_from_hs_and_hr(
            checkpoint.cache_snapshot,
            history_reader.base(),
        );

        *self.store.write().expect("store write lock") = Arc::new(hot_store);
        self.get_store().restore_pending_deltas(
            checkpoint.pending_data_delta,
            checkpoint.pending_continuation_delta,
            checkpoint.pending_continuation_content,
            checkpoint.pending_continuation_source_bytes,
            checkpoint.pending_join_delta,
        )?;
        *self.event_log.lock().expect("event log lock") = checkpoint.log;
        *self.produce_counter.lock().expect("produce counter lock") = checkpoint.produce_counter;

        Ok(())
    }

    async fn consume(
        &self,
        channels: Vec<C>,
        patterns: Vec<P>,
        continuation: K,
        persist: bool,
        peeks: BTreeSet<i32>,
    ) -> Result<MaybeConsumeResult<C, P, A, K>, RSpaceError> {
        // ★★ THE SHARPER HALF OF THE PAIR. `RSpace::consume` and this function
        // must classify a malformed request IDENTICALLY, because a refusal that
        // happens during replay but not during play — or the reverse — is the
        // divergence class itself, not a mere inconsistency: replay would report
        // a mismatch against a play run that never saw one.
        //
        // Both now refuse, with the same variant and the same text, so the pair
        // is symmetric by construction. Before this change both panicked, which
        // was also symmetric — but symmetric in the mode where the node dies,
        // and a dead node cannot report a rejection.
        //
        // The classification argument is `RSpace::consume`'s, verbatim: the two
        // lengths are in the caller's own arguments, and `ConsumeParams` carries
        // them in independent repeated fields.
        if channels.is_empty() {
            Err(RSpaceError::BugFoundError("RUST ERROR: channels can't be empty".to_string()))
        } else if channels.len() != patterns.len() {
            Err(RSpaceError::BugFoundError(
                "RUST ERROR: channels.length must equal patterns.length".to_string(),
            ))
        } else {
            let _operation_guard = self.operation_gate.read().await;
            let consume_ref = Consume::create(&channels, &patterns, &continuation, persist);
            let channel_hashes: Vec<u64> =
                channels.iter().map(|ch| Self::channel_hash(ch)).collect();
            let _lock_guard = self.consume_lock(&channel_hashes).await;

            metrics::counter!("replay_rspace.consume.calls", "source" => "rspace").increment(1);
            let start = Instant::now();
            let result =
                self.locked_consume(channels, patterns, continuation, persist, peeks, consume_ref);
            metrics::histogram!("replay_consume_time_seconds", "source" => "rspace")
                .record(start.elapsed().as_secs_f64());
            result
        }
    }

    async fn produce(
        &self,
        channel: C,
        data: A,
        persist: bool,
    ) -> Result<MaybeProduceResult<C, P, A, K>, RSpaceError> {
        let _operation_guard = self.operation_gate.read().await;
        let produce_ref = Produce::create(&channel, &data, persist);
        let _lock_guard = self.produce_lock(&channel).await;
        metrics::counter!("replay_rspace.produce.calls", "source" => "rspace").increment(1);
        let start = Instant::now();
        let result = self.locked_produce(channel, data, persist, produce_ref);
        metrics::histogram!("replay_produce_time_seconds", "source" => "rspace")
            .record(start.elapsed().as_secs_f64());
        result
    }

    async fn install(
        &self,
        channels: Vec<C>,
        patterns: Vec<P>,
        continuation: K,
    ) -> Result<Option<(K, Vec<A>)>, RSpaceError> {
        let _operation_guard = self.operation_gate.read().await;
        let channel_hashes: Vec<u64> = channels.iter().map(Self::channel_hash).collect();
        let _channel_locks = self.consume_lock(&channel_hashes).await;
        self.locked_install_internal(channels, patterns, continuation, true)
    }

    async fn rig_and_reset(&self, start_root: Blake2b256Hash, log: Log) -> Result<(), RSpaceError> {
        let rigged = MultisetMultiMap::empty();
        Self::load_replay_data(&rigged, &log)?;
        let operation_guard = self.operation_gate.write().await;
        let (previous, reset) = match self.durable_view.as_deref() {
            Some(view) => {
                self.reset_durable_view(view, &start_root)?;
                let previous = std::mem::replace(
                    &mut *self.replay_data.lock().expect("replay data lock"),
                    rigged,
                );
                (previous, Ok(()))
            }
            None => {
                let previous = std::mem::replace(
                    &mut *self.replay_data.lock().expect("replay data lock"),
                    rigged,
                );
                (previous, self.reset_inner(&start_root).await)
            }
        };
        drop(operation_guard);
        drop(previous);
        reset
    }

    async fn rig(&self, log: Log) -> Result<(), RSpaceError> {
        let rigged = MultisetMultiMap::empty();
        Self::load_replay_data(&rigged, &log)?;
        let operation_guard = self.operation_gate.write().await;
        let previous =
            std::mem::replace(&mut *self.replay_data.lock().expect("replay data lock"), rigged);
        drop(operation_guard);
        drop(previous);
        Ok(())
    }

    async fn check_replay_data(&self) -> Result<(), RSpaceError> {
        let _operation_guard = self.operation_gate.write().await;
        self.check_replay_data_locked()
    }

    async fn is_replay(&self) -> bool { true }

    async fn update_produce(&self, produce_ref: Produce) -> () {
        for event in self.event_log.lock().expect("event log lock").iter_mut() {
            match event {
                Event::IoEvent(IOEvent::Produce(produce)) => {
                    if produce.hash == produce_ref.hash {
                        *produce = produce_ref.clone();
                    }
                }

                Event::Comm(comm) => {
                    let COMM {
                        produces: _produces,
                        times_repeated: _times_repeated,
                        ..
                    } = comm;

                    let updated_comm = COMM {
                        produces: _produces
                            .iter()
                            .map(|p| {
                                if p.hash == produce_ref.hash {
                                    produce_ref.clone()
                                } else {
                                    p.clone()
                                }
                            })
                            .collect(),
                        times_repeated: _times_repeated
                            .iter()
                            .map(|(k, v)| {
                                if k.hash == produce_ref.hash {
                                    (produce_ref.clone(), v.clone())
                                } else {
                                    (k.clone(), v.clone())
                                }
                            })
                            .collect(),
                        ..comm.clone()
                    };

                    *comm = updated_comm;
                }

                _ => continue,
            }
        }
    }
}

impl<C, P, A, K> ReplayRSpace<C, P, A, K>
where
    C: Clone
        + Debug
        + Default
        + StableHashSerialize
        + RhoPathEncode
        + ColdStoreDecode
        + Hash
        + Ord
        + Eq
        + 'static
        + Sync
        + Send,
    P: Clone + Debug + Default + Serialize + StableHashSerialize + 'static + Sync + Send,
    A: Clone
        + Debug
        + Default
        + Serialize
        + StableHashSerialize
        + RhoPathEncode
        + ColdStoreDecode
        + 'static
        + Sync
        + Send,
    K: Clone + Debug + Default + Serialize + StableHashSerialize + 'static + Sync + Send,
{
    /**
     * Creates [[ReplayRSpace]] from [[HistoryRepository]] and [[HotStore]].
     */
    pub fn apply(
        history_repository: Arc<Box<dyn HistoryRepository<C, P, A, K> + Send + Sync + 'static>>,
        store: Arc<Box<dyn HotStore<C, P, A, K>>>,
        matcher: Arc<Box<dyn Match<P, A, K>>>,
    ) -> ReplayRSpace<C, P, A, K>
    where
        C: Clone + Debug + Ord + Hash,
        P: Clone + Debug,
        A: Clone + Debug,
        K: Clone + Debug,
    {
        ReplayRSpace {
            history_repository: Arc::new(std::sync::RwLock::new(history_repository)),
            store: Arc::new(std::sync::RwLock::new(store)),
            matcher,
            installs: Arc::new(Mutex::new(HashMap::new())),
            event_log: Arc::new(Mutex::new(Vec::new())),
            produce_counter: Arc::new(Mutex::new(BTreeMap::new())),
            replay_data: Arc::new(Mutex::new(MultisetMultiMap::empty())),
            logger: Arc::new(Mutex::new(Box::new(BasicLogger::new()))),
            replay_waiting_continuations_estimate: Arc::new(AtomicI64::new(0)),
            phase_a_locks: Arc::new(DashMap::new()),
            phase_b_locks: Arc::new(DashMap::new()),
            operation_gate: Arc::new(tokio::sync::RwLock::new(())),
            durable_view: None,
            install_epoch: Arc::new(InstallEpoch::default()),
        }
    }

    pub fn apply_with_logger(
        history_repository: Arc<Box<dyn HistoryRepository<C, P, A, K> + Send + Sync + 'static>>,
        store: Arc<Box<dyn HotStore<C, P, A, K>>>,
        matcher: Arc<Box<dyn Match<P, A, K>>>,
        logger: Box<dyn RSpaceLogger<C, P, A, K>>,
    ) -> ReplayRSpace<C, P, A, K>
    where
        C: Clone + Debug + Ord + Hash,
        P: Clone + Debug,
        A: Clone + Debug,
        K: Clone + Debug,
    {
        ReplayRSpace {
            history_repository: Arc::new(std::sync::RwLock::new(history_repository)),
            store: Arc::new(std::sync::RwLock::new(store)),
            matcher,
            installs: Arc::new(Mutex::new(HashMap::new())),
            event_log: Arc::new(Mutex::new(Vec::new())),
            produce_counter: Arc::new(Mutex::new(BTreeMap::new())),
            replay_data: Arc::new(Mutex::new(MultisetMultiMap::empty())),
            logger: Arc::new(Mutex::new(logger)),
            replay_waiting_continuations_estimate: Arc::new(AtomicI64::new(0)),
            phase_a_locks: Arc::new(DashMap::new()),
            phase_b_locks: Arc::new(DashMap::new()),
            operation_gate: Arc::new(tokio::sync::RwLock::new(())),
            durable_view: None,
            install_epoch: Arc::new(InstallEpoch::default()),
        }
    }

    pub(super) fn with_durable_view(mut self, view: DurableViewV1<C, P, A, K>) -> Self {
        self.durable_view = Some(Arc::new(view));
        self
    }

    fn inc_replay_waiting_continuations(&self, channels: &[C]) {
        metrics::counter!(
            REPLAY_WAITING_CONTINUATIONS_STORED_TOTAL_METRIC,
            "source" => REPLAY_RSPACE_METRICS_SOURCE
        )
        .increment(1);
        let estimate = self
            .replay_waiting_continuations_estimate
            .fetch_add(1, Ordering::Relaxed) +
            1;
        metrics::gauge!(
            REPLAY_WAITING_CONTINUATIONS_ESTIMATE_METRIC,
            "source" => REPLAY_RSPACE_METRICS_SOURCE
        )
        .set(estimate as f64);
        let channel_depth = self.get_store().get_continuations(channels).len();
        metrics::histogram!(
            REPLAY_WAITING_CONTINUATIONS_CHANNEL_DEPTH_METRIC,
            "source" => REPLAY_RSPACE_METRICS_SOURCE
        )
        .record(channel_depth as f64);
    }

    fn dec_replay_waiting_continuations(&self) {
        let mut current = self
            .replay_waiting_continuations_estimate
            .load(Ordering::Relaxed);
        loop {
            if current <= 0 {
                metrics::gauge!(
                    REPLAY_WAITING_CONTINUATIONS_ESTIMATE_METRIC,
                    "source" => REPLAY_RSPACE_METRICS_SOURCE
                )
                .set(0.0);
                return;
            }
            match self
                .replay_waiting_continuations_estimate
                .compare_exchange_weak(current, current - 1, Ordering::Relaxed, Ordering::Relaxed)
            {
                Ok(_) => {
                    metrics::gauge!(
                        REPLAY_WAITING_CONTINUATIONS_ESTIMATE_METRIC,
                        "source" => REPLAY_RSPACE_METRICS_SOURCE
                    )
                    .set((current - 1) as f64);
                    return;
                }
                Err(observed) => current = observed,
            }
        }
    }

    fn inc_replay_waiting_continuations_matched_total(&self) {
        metrics::counter!(
            REPLAY_WAITING_CONTINUATIONS_MATCHED_TOTAL_METRIC,
            "source" => REPLAY_RSPACE_METRICS_SOURCE
        )
        .increment(1);
    }

    fn mark_replay_waiting_continuation_match(&self) {
        if self
            .replay_waiting_continuations_estimate
            .load(Ordering::Relaxed) >
            0
        {
            self.dec_replay_waiting_continuations();
        }
        self.inc_replay_waiting_continuations_matched_total();
    }

    fn produce_counters(&self, produce_refs: &[Produce]) -> BTreeMap<Produce, i32> {
        produce_refs
            .iter()
            .cloned()
            .map(|p| {
                (
                    p.clone(),
                    self.produce_counter
                        .lock()
                        .expect("produce counter lock")
                        .get(&p)
                        .unwrap_or(&0)
                        .clone(),
                )
            })
            .collect()
    }

    #[inline]
    fn get_produce_count(&self, produce_ref: &Produce) -> i32 {
        *self
            .produce_counter
            .lock()
            .expect("produce counter lock")
            .get(produce_ref)
            .unwrap_or(&0)
    }

    fn locked_consume(
        &self,
        channels: Vec<C>,
        patterns: Vec<P>,
        continuation: K,
        persist: bool,
        peeks: BTreeSet<i32>,
        consume_ref: Consume,
    ) -> Result<MaybeConsumeResult<C, P, A, K>, RSpaceError> {
        // Span[F].traceI("locked-consume") from Scala - works because this is NOT async
        let _span = tracing::info_span!(target: "f1r3fly.rspace", "locked-consume").entered();
        event!(Level::DEBUG, mark = "started-locked-consume", "locked_consume");

        self.log_consume(consume_ref.clone(), &channels, &patterns, &continuation, persist, &peeks);

        let wk = WaitingContinuation {
            patterns: Arc::new(patterns.clone()),
            continuation: Arc::new(continuation),
            persist,
            peeks: peeks.clone(),
            source: consume_ref.clone(),
        };

        let comms_option = self
            .replay_data
            .lock()
            .unwrap()
            .get_distinct_values_sorted(&IOEvent::Consume(consume_ref.clone()));
        match comms_option {
            None => Ok(self.store_waiting_continuation(channels, wk)),
            Some(comms_list) => loop {
                match self.get_comm_and_consume_candidates(
                    channels.clone(),
                    patterns.clone(),
                    // The continuation the commit guard is evaluated against.
                    // `wk` already owns it behind the `Arc` built above.
                    &wk.continuation,
                    comms_list.clone(),
                ) {
                    None => return Ok(self.store_waiting_continuation(channels, wk)),
                    Some((_, data_candidates)) => {
                        let produce_counters_closure =
                            |produces: &[Produce]| self.produce_counters(produces);

                        let comm_ref = COMM::new(
                            &data_candidates,
                            consume_ref.clone(),
                            peeks.clone(),
                            produce_counters_closure,
                        );

                        if !comms_list.contains(&comm_ref) {
                            return Err(RSpaceError::BugFoundError(format!(
                                "COMM Event {:?} was not contained in the trace {:?}",
                                comm_ref, comms_list
                            )));
                        }
                        if !self.try_commit_data_match(&data_candidates)? {
                            // Refused proposals have no store, log, binding, or
                            // replay-counter effects. Re-select against the
                            // current PathMap root without an artificial cap.
                            continue;
                        }
                        self.log_comm(
                            &data_candidates,
                            &channels,
                            wk.clone(),
                            comm_ref.clone(),
                            "comm.consume",
                        );
                        self.remove_bindings_for(comm_ref);
                        return Ok(self.wrap_result(channels, wk, consume_ref, data_candidates));
                    }
                }
            },
        }
    }

    /*
     * Here, we create a cache of the data at each channel as
     * `channelToIndexedData` which is used for finding matches.  When a
     * speculative match is found, we can remove the matching datum from the
     * remaining data candidates in the cache.
     *
     * Put another way, this allows us to speculatively remove matching data
     * without affecting the actual store contents.
     */
    fn fetch_channel_to_index_data(&self, channels: &[C]) -> HashMap<C, CandidatePool<A>> {
        let mut map = HashMap::with_capacity(channels.len());
        for c in channels {
            map.insert(c.clone(), self.get_store().get_candidate_pool(c));
        }
        map
    }

    fn get_comm_and_consume_candidates(
        &self,
        channels: Vec<C>,
        patterns: Vec<P>,
        continuation: &K,
        comms: Vec<COMM>,
    ) -> Option<(COMM, Vec<ConsumeCandidate<C, A>>)> {
        let run_matcher = |comm: COMM| -> Option<Vec<ConsumeCandidate<C, A>>> {
            self.run_matcher_consume(channels.clone(), patterns.clone(), continuation, comm)
        };

        self.get_comm_or_candidate(comms, run_matcher)
    }

    /// Rebuild, under replay, the candidate selection the recorded `comm` says
    /// the play space made.
    ///
    /// ★ Play and replay must agree on the SELECTION, not merely on the COMM.
    /// `COMM::new` sorts its produce refs, so two selections that permute the
    /// same data across binds — `for(@x <- c; @y <- c)` fed by two data on `c`
    /// — build the SAME COMM and slip past the trace assertion while binding
    /// the receive's variables the other way round, which diverges the
    /// post-state silently. Two things make that unreachable, and both are
    /// required:
    ///
    /// 1. the pools are ordered by THE canonical candidate order, the same one
    ///    the play space uses (replay previously used raw store order), and
    /// 2. the selection is made by the same guard-aware search the play space
    ///    uses, so a guard that discriminates between two assignments decides
    ///    the same way on both sides (this path did not consult the guard at
    ///    all before — it did not need to while a guard rejection could only
    ///    ever mean "no COMM at all", which defect D1's fix changes).
    ///
    /// The COMM filter below only REMOVES candidates, so replay's pool is a
    /// subsequence of play's and the lexicographically least admissible
    /// selection is the same in both. See
    /// [`crate::rspace::space_matcher::SpaceMatcher::extract_guarded_data_candidates`].
    fn run_matcher_consume(
        &self,
        channels: Vec<C>,
        patterns: Vec<P>,
        continuation: &K,
        comm: COMM,
    ) -> Option<Vec<ConsumeCandidate<C, A>>> {
        let mut channel_to_indexed_data_list: Vec<(C, CandidatePool<A>)> = Vec::new();

        for c in &channels {
            let mut pool = self.get_store().get_candidate_pool(c);
            assert!(
                pool.retain_before_selection(|datum| self.matches(&comm, datum)),
                "replay candidates must be filtered before selection"
            );
            channel_to_indexed_data_list.push((c.clone(), pool));
        }

        let mut channel_to_indexed_data_map: HashMap<C, CandidatePool<A>> =
            channel_to_indexed_data_list.into_iter().collect();

        // Borrow-zip: no per-attempt channel/pattern clones.
        let pairs: Vec<(&C, &P)> = channels.iter().zip(patterns.iter()).collect();

        self.extract_guarded_data_candidates(
            &self.matcher,
            &pairs,
            continuation,
            &mut channel_to_indexed_data_map,
        )
    }

    fn locked_produce(
        &self,
        channel: C,
        data: A,
        persist: bool,
        produce_ref: Produce,
    ) -> Result<MaybeProduceResult<C, P, A, K>, RSpaceError> {
        // Span[F].traceI("locked-produce") from Scala - works because this is NOT async
        let _span = tracing::info_span!(target: "f1r3fly.rspace", "locked-produce").entered();
        event!(Level::DEBUG, mark = "started-locked-produce", "locked_produce");

        self.log_produce(produce_ref.clone(), &channel, &data, persist);

        let data = Arc::new(data);
        let arrival = Datum {
            a: Arc::clone(&data),
            persist,
            source: produce_ref.clone(),
        };

        // O(1) hash lookup. `IOEvent` derives `Hash`/`Eq`, and `Produce`'s
        // manual impls hash/compare on `self.hash` only — the metadata
        // fields (`is_deterministic`, `output_value`, `failed`) are
        // documented as non-identity, so this is semantically identical
        // to a hash-only linear scan over the map.
        let comms_option = self
            .replay_data
            .lock()
            .unwrap()
            .get_distinct_values_sorted(&IOEvent::Produce(produce_ref.clone()));
        match comms_option {
            None => Ok(self.store_data(channel, data, persist, produce_ref)),
            Some(comms) => loop {
                let grouped_channels = self.get_store().get_joins(&channel);
                match self.get_comm_or_produce_candidate(
                    channel.clone(),
                    Arc::clone(&data),
                    persist,
                    comms.clone(),
                    produce_ref.clone(),
                    grouped_channels,
                ) {
                    Some((comm, pc)) => {
                        // ★ Produced-datum totality, mirroring the play space's
                        // `locked_produce`: the datum rides in its own pool at
                        // fresh address, so the COMM consumed it exactly when a
                        // candidate carries that address; otherwise it must be
                        // STORED rather than dropped, or replay's post-state
                        // diverges from play's. Stored after `handle_match`,
                        // which removes resting data by exact trie path.
                        let comm_consumed_the_produced_datum = pc
                            .data_candidates
                            .iter()
                            .any(|candidate| candidate.address.is_fresh());

                        let Some(consume_result) = self.try_handle_match(
                            pc,
                            &comms,
                            Some((channel.clone(), arrival.clone())),
                        )?
                        else {
                            continue;
                        };
                        let result = Some(consume_result).map(|consume_result| {
                            let p = comm
                                .produces
                                .into_iter()
                                .find(|p| p.hash == produce_ref.hash);
                            (consume_result.0, consume_result.1, p.unwrap_or(produce_ref.clone()))
                        });

                        debug_assert!(
                            comm_consumed_the_produced_datum ||
                                self.get_store().get_data(&channel).iter().any(|datum| {
                                    datum.source == produce_ref && datum.persist == persist
                                }),
                            "an unconsumed replay arrival must be published by the accepted match"
                        );
                        return Ok(result);
                    }
                    None => {
                        return Ok(self.store_data(channel, data, persist, produce_ref));
                    }
                }
            },
        }
    }

    fn get_comm_or_produce_candidate(
        &self,
        channel: C,
        data: Arc<A>,
        persist: bool,
        comms: Vec<COMM>,
        produce_ref: Produce,
        grouped_channels: Vec<Vec<C>>,
    ) -> Option<(COMM, ProduceCandidate<C, P, A, K>)> {
        let run_matcher = |comm: COMM| -> Option<ProduceCandidate<C, P, A, K>> {
            self.run_matcher_produce(
                channel.clone(),
                data.clone(),
                persist,
                comm,
                produce_ref.clone(),
                grouped_channels.clone(),
            )
        };

        self.get_comm_or_candidate(comms, run_matcher)
    }

    fn run_matcher_produce(
        &self,
        channel: C,
        data: Arc<A>,
        persist: bool,
        comm: COMM,
        produce_ref: Produce,
        grouped_channels: Vec<Vec<C>>,
    ) -> Option<ProduceCandidate<C, P, A, K>> {
        self.run_matcher_for_channels(
            grouped_channels,
            |channels| {
                // THE canonical candidate order, as in the play space — the
                // `extract_first_match` this feeds now makes a guard-aware
                // selection, so the two sides must enumerate alike (see
                // `run_matcher_consume`).
                let (version, continuations) =
                    self.get_store().get_continuations_versioned(&channels);
                let candidates = order_candidates_with_index(continuations)
                    .into_iter()
                    .filter(|(wc, _)| comm.consume == wc.source)
                    .collect::<Vec<_>>();
                (version, candidates)
            },
            |c| {
                let mut result = self.get_store().get_candidate_pool(&c);
                if c == channel {
                    assert!(
                        result.prepend_fresh(Datum {
                            a: Arc::clone(&data),
                            persist,
                            source: produce_ref.clone(),
                        }),
                        "a replay produce must be prepended before selection"
                    );
                }
                assert!(
                    result.retain_before_selection(|datum| self.matches(&comm, datum)),
                    "replay candidates must be filtered before selection"
                );
                (c.clone(), result)
            },
        )
    }

    fn matches(&self, comm: &COMM, datum: &Datum<A>) -> bool {
        let x = comm.produces.contains(&datum.source);

        x && self.was_repeated_enough_times(comm, datum)
    }

    fn was_repeated_enough_times(&self, comm: &COMM, datum: &Datum<A>) -> bool {
        if !datum.persist {
            let x = *comm.times_repeated.get(&datum.source).unwrap_or(&0) ==
                self.get_produce_count(&datum.source);
            x
        } else {
            true
        }
    }

    fn try_handle_match(
        &self,
        pc: ProduceCandidate<C, P, A, K>,
        comms: &[COMM],
        arrival: Option<(C, Datum<A>)>,
    ) -> Result<MaybeConsumeResult<C, P, A, K>, RSpaceError> {
        let ProduceCandidate {
            channels,
            continuation,
            continuation_address,
            data_candidates,
        } = pc;

        if continuation_address.version.is_none() {
            return Err(RSpaceError::BugFoundError(
                "replay rendezvous has no continuation freshness capability".to_string(),
            ));
        }

        let WaitingContinuation {
            patterns: _patterns,
            continuation: _cont,
            persist,
            peeks,
            source: consume_ref,
        } = &continuation;

        let produce_counters_closure = |produces: &[Produce]| self.produce_counters(produces);
        let comm_ref = COMM::new(
            &data_candidates,
            consume_ref.clone(),
            peeks.clone(),
            produce_counters_closure,
        );

        if !comms.contains(&comm_ref) {
            return Err(RSpaceError::BugFoundError(format!(
                "COMM Event {:?} was not contained in the trace {:?}",
                comm_ref, comms
            )));
        }

        let selected_fresh = data_candidates
            .iter()
            .any(|candidate| candidate.address.is_fresh());
        if selected_fresh && arrival.is_none() {
            return Ok(None);
        }
        let mut datum_delta = AcceptedDatumChanges::from_candidates(&data_candidates)
            .map_err(super::data_index::DataIndexError::from)?;
        if !selected_fresh {
            if let Some((arrival_channel, arrival_datum)) = &arrival {
                let path = RSpaceDataIndex::datum_path(arrival_channel, arrival_datum);
                datum_delta
                    .record_addition(&path, super::bag::Multiplicity::ONE)
                    .map_err(super::data_index::DataIndexError::from)?;
            }
        }
        let required_persistent_paths = data_candidates
            .iter()
            .filter_map(|candidate| {
                (candidate.datum.persist).then(|| match &candidate.address {
                    DatumAddress::Stored(path) => Some(Arc::clone(path)),
                    DatumAddress::Fresh => None,
                })?
            })
            .collect();
        let join_channels = data_candidates
            .iter()
            .map(|candidate| candidate.channel.clone())
            .collect();
        let transition = AcceptedMatch {
            channels: channels.clone(),
            continuation: Some(StoredContinuationCommit {
                address: continuation_address,
                source: continuation.source.clone(),
                persist: *persist,
                peeks: peeks.clone(),
            }),
            datum_delta,
            required_persistent_paths,
            join_channels,
        };
        let authoritative_continuation = match self.get_store().apply_accepted_match(transition)? {
            AcceptedMatchOutcome::Committed {
                continuation: Some(continuation),
            } => continuation,
            AcceptedMatchOutcome::Committed { continuation: None } => {
                return Err(RSpaceError::BugFoundError(
                    "accepted replay match returned no authoritative continuation".to_string(),
                ));
            }
            AcceptedMatchOutcome::Stale => return Ok(None),
        };

        self.log_comm(
            &data_candidates,
            &channels,
            authoritative_continuation.clone(),
            comm_ref.clone(),
            "comm.produce",
        );
        self.mark_replay_waiting_continuation_match();
        self.remove_bindings_for(comm_ref);
        Ok(self.wrap_result(
            channels,
            authoritative_continuation,
            consume_ref.clone(),
            data_candidates,
        ))
    }

    fn remove_bindings_for(&self, comm_ref: COMM) {
        let replay_data = self.replay_data.lock().expect("replay data lock");
        replay_data.remove_binding_in_place(&IOEvent::Consume(comm_ref.consume.clone()), &comm_ref);

        for produce_ref in comm_ref.produces.iter() {
            replay_data.remove_binding_in_place(&IOEvent::Produce(produce_ref.clone()), &comm_ref);
        }
    }

    pub fn log_comm(
        &self,
        data_candidates: &Vec<ConsumeCandidate<C, A>>,
        channels: &Vec<C>,
        wk: WaitingContinuation<P, K>,
        comm: COMM,
        label: &str,
    ) {
        // Record metrics using constants to avoid memory leaks
        let metric_label = match label {
            "comm.consume" => CONSUME_COMM_LABEL,
            "comm.produce" => PRODUCE_COMM_LABEL,
            _ => {
                // This should never happen, but guards against future errors.
                tracing::warn!("log_comm called with unexpected dynamic label: {}", label);
                "" // Return an empty string to avoid creating a metric
            }
        };

        if !metric_label.is_empty() {
            metrics::counter!(metric_label, "source" => REPLAY_RSPACE_METRICS_SOURCE).increment(1);
        }

        // Call logger for reporting events
        if let Ok(logger_guard) = self.logger.lock() {
            logger_guard.log_comm(data_candidates, channels, wk, comm, label);
        }
    }

    pub fn log_consume(
        &self,
        consume_ref: Consume,
        channels: &Vec<C>,
        patterns: &Vec<P>,
        continuation: &K,
        persist: bool,
        peeks: &BTreeSet<i32>,
    ) {
        // Call logger for reporting events
        if let Ok(logger_guard) = self.logger.lock() {
            logger_guard.log_consume(consume_ref, channels, patterns, continuation, persist, peeks);
        }
    }

    pub fn log_produce(&self, produce_ref: Produce, channel: &C, data: &A, persist: bool) {
        // Call logger for reporting events
        if let Ok(logger_guard) = self.logger.lock() {
            logger_guard.log_produce(produce_ref.clone(), channel, data, persist);
        }

        if !persist {
            let mut counter = self.produce_counter.lock().expect("produce counter lock");
            let current = counter.get(&produce_ref).copied().unwrap_or(0);
            counter.insert(produce_ref.clone(), current + 1);
        }
    }

    fn get_comm_or_candidate<Candidate>(
        &self,
        comms: Vec<COMM>,
        run_matcher: impl Fn(COMM) -> Option<Candidate>,
    ) -> Option<(COMM, Candidate)> {
        let go = |cs: Vec<COMM>| match cs.as_slice() {
            [] => {
                let msg = "List comms must not be empty";
                panic!("{}", msg);
            }
            [comm_ref] => match run_matcher(comm_ref.clone()) {
                Some(data_candidates) => Ok(Ok((comm_ref.clone(), data_candidates))),
                None => Ok(Err(comm_ref.clone())),
            },
            [comm_ref, rem @ ..] => match run_matcher(comm_ref.clone()) {
                Some(data_candidates) => Ok(Ok((comm_ref.clone(), data_candidates))),
                None => Err(rem.to_vec()),
            },
        };

        let mut cs = comms;
        loop {
            match go(cs.clone()) {
                Ok(Ok(comm_or_candidate)) => return Some(comm_or_candidate),
                Ok(Err(_)) => return None,
                Err(new_cs) => cs = new_cs,
            }
        }
    }

    // This function may need to clear 'replay_data'
    pub fn spawn(&self) -> Result<Self, RSpaceError> {
        // Span[F].withMarks("spawn") from Scala - works because this is NOT async
        let _span = tracing::info_span!(target: "f1r3fly.rspace", "spawn").entered();
        event!(Level::DEBUG, mark = "started-spawn", "spawn");

        let history_repo = self.get_history_repository();
        let next_history = history_repo.reset(&history_repo.root())?;
        if let Some(view) = self.durable_view.as_deref() {
            let (spawned_view, hot_store) = view.spawned_view_at(&next_history.root())?;
            let rspace =
                Self::apply(Arc::new(next_history), Arc::new(hot_store), self.matcher.clone())
                    .with_durable_view(spawned_view);
            rspace.restore_installs();
            event!(Level::DEBUG, mark = "finished-spawn", "spawn");
            return Ok(rspace);
        }
        let history_reader = next_history.get_history_reader(&next_history.root())?;
        let hot_store = HotStoreInstances::create_from_hr(history_reader.base());
        let rspace = Self::apply(Arc::new(next_history), Arc::new(hot_store), self.matcher.clone());
        rspace.restore_installs();

        // Mark the completion of spawn operation
        event!(Level::DEBUG, mark = "finished-spawn", "spawn");
        Ok(rspace)
    }

    #[cfg(test)]
    pub(crate) fn durable_view_for_test(&self) -> Option<&DurableViewV1<C, P, A, K>> {
        self.durable_view.as_deref()
    }

    /* RSpaceOps */

    fn store_waiting_continuation(
        &self,
        channels: Vec<C>,
        wc: WaitingContinuation<P, K>,
    ) -> MaybeConsumeResult<C, P, A, K> {
        if self
            .get_store()
            .put_continuation_with_joins(&channels, wc)
            .unwrap_or(false)
        {
            self.inc_replay_waiting_continuations(&channels);
        }
        None
    }

    fn store_data(
        &self,
        channel: C,
        data: Arc<A>,
        persist: bool,
        produce_ref: Produce,
    ) -> MaybeProduceResult<C, P, A, K> {
        self.get_store().put_datum(&channel, Datum {
            a: data,
            persist,
            source: produce_ref,
        });

        None
    }

    fn try_commit_data_match(
        &self,
        data_candidates: &[ConsumeCandidate<C, A>],
    ) -> Result<bool, RSpaceError> {
        let delta = AcceptedDatumChanges::from_candidates(data_candidates)
            .map_err(super::data_index::DataIndexError::from)?;
        let required_persistent_paths = data_candidates
            .iter()
            .filter_map(|candidate| {
                (candidate.datum.persist).then(|| match &candidate.address {
                    DatumAddress::Stored(path) => Some(Arc::clone(path)),
                    DatumAddress::Fresh => None,
                })?
            })
            .collect();
        let transition = AcceptedMatch {
            channels: Vec::new(),
            continuation: None,
            datum_delta: delta,
            required_persistent_paths,
            join_channels: Vec::new(),
        };
        match self.get_store().apply_accepted_match(transition)? {
            AcceptedMatchOutcome::Committed { continuation: None } => Ok(true),
            AcceptedMatchOutcome::Committed {
                continuation: Some(_),
            } => Err(RSpaceError::BugFoundError(
                "data-only replay match returned a continuation".to_string(),
            )),
            AcceptedMatchOutcome::Stale => Ok(false),
        }
    }

    fn restore_installs(&self) {
        // Move out the install map to avoid cloning the whole structure on each
        // restore.
        let installs = {
            let mut installs_lock = self.installs.lock().unwrap();
            std::mem::take(&mut *installs_lock)
        };
        {
            let mut installs_lock = self.installs.lock().unwrap();
            installs_lock.reserve(installs.len());
        }

        for (channels, install) in installs {
            self.locked_install_internal(channels, install.patterns, install.continuation, true)
                .unwrap();
        }
    }

    fn locked_install_internal(
        &self,
        channels: Vec<C>,
        patterns: Vec<P>,
        continuation: K,
        record_install: bool,
    ) -> Result<Option<(K, Vec<A>)>, RSpaceError> {
        if channels.len() != patterns.len() {
            Err(RSpaceError::BugFoundError(
                "RUST ERROR: channels.length must equal patterns.length".to_string(),
            ))
        } else {
            let consume_ref = Consume::create(&channels, &patterns, &continuation, true);
            let mut channel_to_indexed_data = self.fetch_channel_to_index_data(&channels);
            // Borrow-zip: no per-install channel/pattern clones.
            let zipped: Vec<(&C, &P)> = channels.iter().zip(patterns.iter()).collect();
            let options: Option<Vec<ConsumeCandidate<C, A>>> = self
                .extract_data_candidates(&self.matcher, &zipped, &mut channel_to_indexed_data)
                .into_iter()
                .collect();

            match options {
                None => {
                    if record_install {
                        self.installs
                            .lock()
                            .unwrap()
                            .insert(channels.clone(), Install {
                                patterns: patterns.clone(),
                                continuation: continuation.clone(),
                            });
                    }

                    self.get_store().install_continuation_with_joins(
                        &channels,
                        WaitingContinuation {
                            patterns: Arc::new(patterns),
                            continuation: Arc::new(continuation),
                            persist: true,
                            peeks: BTreeSet::default(),
                            source: consume_ref,
                        },
                    );
                    Ok(None)
                }
                Some(_) => Err(RSpaceError::BugFoundError(
                    "RUST ERROR: Installing can be done only on startup".to_string(),
                )),
            }
        }
    }

    fn create_new_hot_store(
        &self,
        history_reader: Box<dyn HistoryReader<Blake2b256Hash, C, P, A, K>>,
    ) {
        let next_hot_store = HotStoreInstances::create_from_hr(history_reader.base());
        *self.store.write().expect("store write lock") = Arc::new(next_hot_store);
    }

    // The public result stays value-shaped — the single per-fired-COMM
    // materialization boundary (`Arc::unwrap_or_clone` takes the value when
    // uniquely owned, clones otherwise — same semantics as the earlier value-shaped
    // moves/clones).
    fn wrap_result(
        &self,
        channels: Vec<C>,
        wk: WaitingContinuation<P, K>,
        _consume_ref: Consume,
        data_candidates: Vec<ConsumeCandidate<C, A>>,
    ) -> MaybeConsumeResult<C, P, A, K> {
        let cont_result = ContResult {
            continuation: Arc::unwrap_or_clone(wk.continuation),
            persistent: wk.persist,
            channels,
            patterns: Arc::unwrap_or_clone(wk.patterns),
            peek: !wk.peeks.is_empty(),
        };

        let rspace_results = data_candidates
            .into_iter()
            .map(|data_candidate| RSpaceResult {
                channel: data_candidate.channel,
                matched_datum: Arc::unwrap_or_clone(data_candidate.datum.a),
                removed_datum: Arc::unwrap_or_clone(data_candidate.removed_datum),
                persistent: data_candidate.datum.persist,
            })
            .collect();

        Some((cont_result, rspace_results))
    }

    fn run_matcher_for_channels(
        &self,
        grouped_channels: Vec<Vec<C>>,
        fetch_matching_continuations: impl Fn(
            Vec<C>,
        ) -> (
            Option<ContinuationVersion>,
            Vec<(WaitingContinuation<P, K>, i32)>,
        ),
        fetch_matching_data: impl Fn(C) -> (C, CandidatePool<A>),
    ) -> MaybeProduceCandidate<C, P, A, K> {
        let mut remaining = grouped_channels;

        loop {
            match remaining.split_first() {
                Some((channels, rest)) => {
                    let (continuation_version, match_candidates) =
                        fetch_matching_continuations(channels.to_vec());
                    let channel_to_indexed_data: HashMap<C, CandidatePool<A>> = channels
                        .iter()
                        .map(|c| fetch_matching_data(c.clone()))
                        .collect();

                    let first_match = self.extract_first_match(
                        &self.matcher,
                        channels.to_vec(),
                        continuation_version,
                        match_candidates,
                        channel_to_indexed_data,
                    );

                    match first_match {
                        Some(produce_candidate) => return Some(produce_candidate),
                        None => remaining = rest.to_vec(),
                    }
                }
                None => {
                    return None;
                }
            }
        }
    }
}
