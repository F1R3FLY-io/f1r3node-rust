// See /home/spreston/src/firefly/f1r3fly/rspace/src/main/scala/coop/rchain/
// rspace/ReplayRSpace.scala

// NOTE: Manual marks are used instead of trace_i() because async functions
// are not compatible with the current Span trait's FnOnce closure pattern.
// This matches Scala's Span[F].traceI() semantics for async operations.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Debug;
use std::hash::Hash;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use async_trait::async_trait;
use serde::Serialize;

use super::checkpoint::SoftCheckpoint;
use super::errors::RSpaceError;
use super::guard_walk::{self, GuardDebit, GuardTerm, ReceiveContent};
use super::hashing::blake2b256_hash::Blake2b256Hash;
use super::hashing::stable_hash_provider::hash;
use super::history::history_reader::HistoryReader;
use super::history::instances::radix_history::RadixHistory;
use super::logging::{BasicLogger, RSpaceLogger};
use super::r#match::Match;
use super::metrics_constants::{
    CONSUME_COMM_LABEL, PRODUCE_COMM_LABEL, REPLAY_RSPACE_METRICS_SOURCE,
    REPLAY_WAITING_CONTINUATIONS_CHANNEL_DEPTH_METRIC,
    REPLAY_WAITING_CONTINUATIONS_ESTIMATE_METRIC,
    REPLAY_WAITING_CONTINUATIONS_MATCHED_TOTAL_METRIC,
    REPLAY_WAITING_CONTINUATIONS_STORED_TOTAL_METRIC,
};
use super::rspace_interface::{
    ContResult, ISpace, MaybeConsumeResult, MaybeProduceCandidate, MaybeProduceResult, RSpaceResult,
};
use super::search_charge::{self, GuardSize, ReceiveNote, SearchWork, TermOperations};
use super::striped_locks::{self, ChannelLockGuard};
use super::trace::Log;
use super::trace::event::{COMM, Consume, Event, IOEvent, Produce};
use crate::rspace::checkpoint::Checkpoint;
use crate::rspace::gc_roots::GcRootRegistry;
use crate::rspace::history::history_repository::HistoryRepository;
use crate::rspace::hot_store::{HotStore, HotStoreInstances};
use crate::rspace::internal::*;
use crate::rspace::space_matcher::SpaceMatcher;

#[repr(C)]
#[derive(Clone)]
pub struct ReplayRSpace<C, P, A, K> {
    pub history_repository:
        Arc<std::sync::RwLock<Arc<Box<dyn HistoryRepository<C, P, A, K> + Send + Sync + 'static>>>>,
    pub store: Arc<std::sync::RwLock<Arc<Box<dyn HotStore<C, P, A, K>>>>>,
    installs: Arc<Mutex<HashMap<Vec<C>, Install<P, K>>>>,
    event_log: Arc<Mutex<Log>>,
    produce_counter: Arc<Mutex<BTreeMap<Produce, i32>>>,
    matcher: Arc<Box<dyn Match<P, A, K>>>,
    pub replay_data: Arc<Mutex<MultisetMultiMap<IOEvent, Arc<COMM>>>>,
    // Secondary index over `replay_data`: consume.hash -> produce.hash ->
    // recorded COMMs containing both. A persistent contract's single consume
    // key can hold one recorded COMM PER FIRE (100k+ for a hot loop), and
    // `locked_consume` previously cloned that entire multiset on every
    // replayed fire — O(n^2) COMM clones across a deploy's replay, which
    // turned seconds of execution into hours of validation (the PR #280
    // convergence stall). The index narrows each fire to the COMMs whose
    // produce is actually present in the hot store (almost always exactly
    // one). Kept strictly in sync with `replay_data` (rig populates, clears
    // clear, remove_bindings_for prunes); on any miss the caller falls back
    // to the full multiset scan, so behavior is unchanged in edge cases.
    consume_replay_index:
        Arc<Mutex<HashMap<Blake2b256Hash, HashMap<Blake2b256Hash, Vec<Arc<COMM>>>>>>,
    // The rigged log in recorded order, and since then every channel replay
    // has used by hash, the channels of every receive it has made, in the
    // order they are stored under, with its patterns' sizes, by the receive's
    // hash, and the size of every datum it has sent, by the datum's hash: what
    // recomputing a deploy's search charge reads.
    rigged_log: Arc<Mutex<Log>>,
    channels: Arc<dashmap::DashMap<Blake2b256Hash, C>>,
    receives: Arc<dashmap::DashMap<Blake2b256Hash, ReceiveNote<C>>>,
    data_sizes: Arc<dashmap::DashMap<Blake2b256Hash, usize>>,
    receive_content: Arc<dashmap::DashMap<Blake2b256Hash, ReceiveContent<C, P, K>>>,
    data_content: Arc<dashmap::DashMap<Blake2b256Hash, A>>,
    guard_recording: Arc<AtomicBool>,
    logger: Arc<Mutex<Box<dyn RSpaceLogger<C, P, A, K>>>>,
    replay_waiting_continuations_estimate: Arc<AtomicI64>,
    // Fixed-size striped locks — mirrors the RSpace fix in rspace.rs (PR #72).
    // ReplayRSpace still had the pre-#72 growing DashMap<u64, Arc<Mutex>>
    // (unbounded, `entry()` shard contention on insert), which #72 never
    // ported here — see #43. See striped_locks.rs for the shared scheme.
    phase_a_locks: Arc<Vec<Arc<tokio::sync::Mutex<()>>>>,
    phase_b_locks: Arc<Vec<Arc<tokio::sync::Mutex<()>>>>,
    // GC root pins. Mirrors `RSpace::gc_roots` — see docs in rspace.rs.
    // Not automatically shared with the paired play RSpace; callers that need
    // play/replay sweep symmetry must pin on both registries.
    pub gc_roots: Arc<GcRootRegistry>,
}

impl<C, P, A, K> ReplayRSpace<C, P, A, K>
where
    C: Clone + Debug + Default + Serialize + std::hash::Hash + Ord + Eq + 'static + Sync + Send,
    P: Clone + Debug + Default + Serialize + 'static + Sync + Send,
    A: Clone + Debug + Default + Serialize + 'static + Sync + Send,
    K: Clone + Debug + Default + Serialize + 'static + Sync + Send,
{
    pub fn get_store(&self) -> Arc<Box<dyn HotStore<C, P, A, K>>> {
        self.store.read().expect("store read lock").clone()
    }

    pub fn get_history_repository(
        &self,
    ) -> Arc<Box<dyn HistoryRepository<C, P, A, K> + Send + Sync + 'static>> {
        self.history_repository
            .read()
            .expect("history read lock")
            .clone()
    }

    fn note_channel(&self, channel_hash: &Blake2b256Hash, channel: &C) {
        self.channels
            .entry(channel_hash.clone())
            .or_insert_with(|| channel.clone());
    }

    async fn consume_lock(&self, channel_hashes: &[u64]) -> (ChannelLockGuard, ChannelLockGuard) {
        striped_locks::consume_lock(&self.phase_a_locks, &self.phase_b_locks, channel_hashes).await
    }

    async fn produce_lock(&self, channel: &C) -> (ChannelLockGuard, ChannelLockGuard) {
        let channel_hash = striped_locks::channel_hash(channel);
        let phase_a = striped_locks::acquire_locks(&self.phase_a_locks, &[channel_hash]).await;

        let store = self.get_store();
        let join_hashes: Vec<u64> = store
            .get_joins(channel)
            .into_iter()
            .flatten()
            .map(|ch| striped_locks::channel_hash(&ch))
            .collect();

        let phase_b = striped_locks::acquire_locks(&self.phase_b_locks, &join_hashes).await;
        (phase_a, phase_b)
    }

    fn new_striped_locks() -> Arc<Vec<Arc<tokio::sync::Mutex<()>>>> {
        striped_locks::new_striped_locks()
    }
}

impl<C, P, A, K> SpaceMatcher<C, P, A, K> for ReplayRSpace<C, P, A, K>
where
    C: Clone + Debug + Default + Serialize + std::hash::Hash + Ord + Eq + 'static + Sync + Send,
    P: Clone + Debug + Default + Serialize + 'static + Sync + Send,
    A: Clone + Debug + Default + Serialize + 'static + Sync + Send,
    K: Clone + Debug + Default + Serialize + 'static + Sync + Send,
{
    fn heeds_starved_mark(&self) -> bool { false }

    fn send_must_be_used(&self) -> bool { false }
}

#[async_trait]
impl<C, P, A, K> ISpace<C, P, A, K> for ReplayRSpace<C, P, A, K>
where
    C: Clone + Debug + Default + Serialize + std::hash::Hash + Ord + Eq + 'static + Sync + Send,
    P: Clone + Debug + Default + Serialize + 'static + Sync + Send,
    A: Clone + Debug + Default + Serialize + 'static + Sync + Send,
    K: Clone + Debug + Default + Serialize + 'static + Sync + Send,
{
    async fn create_checkpoint(&self) -> Result<Checkpoint, RSpaceError> {
        self.check_replay_data().await?;

        let changes = self.get_store().changes();
        let next_history = self.get_history_repository().checkpoint(changes);
        *self.history_repository.write().expect("history write lock") = Arc::new(next_history);

        let history_reader = self
            .get_history_repository()
            .get_history_reader(&self.get_history_repository().root())?;

        self.create_new_hot_store(history_reader);
        self.restore_installs();

        Ok(Checkpoint {
            root: self.get_history_repository().root(),
            log: Vec::new(),
        })
    }

    async fn reset(&self, root: &Blake2b256Hash) -> Result<(), RSpaceError> {
        let next_history = self.get_history_repository().reset(root)?;
        *self.history_repository.write().expect("history write lock") = Arc::new(next_history);

        *self.event_log.lock().expect("event log lock") = Vec::new();
        *self.produce_counter.lock().expect("produce counter lock") = BTreeMap::new();

        // Striped locks are fixed-size and stateless (Mutex<()>); nothing to
        // clear on reset — they are reused across checkpoints.

        let history_reader = self.get_history_repository().get_history_reader(root)?;
        self.create_new_hot_store(history_reader);
        self.restore_installs();
        self.replay_waiting_continuations_estimate
            .store(0, Ordering::Relaxed);
        metrics::gauge!(
            REPLAY_WAITING_CONTINUATIONS_ESTIMATE_METRIC,
            "source" => REPLAY_RSPACE_METRICS_SOURCE
        )
        .set(0.0);

        Ok(())
    }

    async fn consume_result(
        &self,
        _channel: Vec<C>,
        _pattern: Vec<P>,
    ) -> Result<Option<(K, Vec<A>)>, RSpaceError> {
        panic!("\nERROR: ReplayRSpace consume_result should not be called here");
    }

    async fn get_data(&self, channel: &C) -> Vec<Datum<A>> { self.get_store().get_data(channel) }

    fn hot_store(&self) -> Option<Arc<Box<dyn HotStore<C, P, A, K>>>> { Some(self.get_store()) }

    async fn get_data_at(
        &self,
        checkpoint: &SoftCheckpoint<C, P, A, K>,
        channel: &C,
    ) -> Vec<Datum<A>> {
        self.get_store()
            .get_data_at(&checkpoint.cache_snapshot, channel)
    }

    async fn get_waiting_continuations(&self, channels: Vec<C>) -> Vec<WaitingContinuation<P, K>> {
        self.get_store().get_continuations(&channels)
    }

    async fn get_joins(&self, channel: C) -> Vec<Vec<C>> { self.get_store().get_joins(&channel) }

    async fn clear(&self) -> Result<(), RSpaceError> {
        self.replay_data.lock().expect("replay data lock").clear();
        self.consume_replay_index
            .lock()
            .expect("consume replay index lock")
            .clear();
        self.reset(&RadixHistory::empty_root_node_hash()).await
    }

    async fn sweep_channels(&self, trapped_channels: Vec<C>) -> Result<(), RSpaceError>
    where C: 'async_trait {
        crate::rspace::rspace::ops_sweep::locked_sweep(&**self.get_store(), trapped_channels)
    }

    fn gc_roots(&self) -> std::sync::Arc<crate::rspace::gc_roots::GcRootRegistry> {
        self.gc_roots.clone()
    }

    async fn get_root(&self) -> Blake2b256Hash { self.get_history_repository().root() }

    async fn to_map(&self) -> HashMap<Vec<C>, Row<P, A, K>> { self.get_store().to_map() }

    async fn create_soft_checkpoint(&self) -> SoftCheckpoint<C, P, A, K> {
        let cache_snapshot = self.get_store().snapshot();
        let curr_event_log = std::mem::take(&mut *self.event_log.lock().expect("event log lock"));
        let curr_produce_counter =
            std::mem::take(&mut *self.produce_counter.lock().expect("produce counter lock"));

        SoftCheckpoint {
            cache_snapshot,
            log: curr_event_log,
            produce_counter: curr_produce_counter,
        }
    }

    async fn take_event_log(&self) -> Log {
        let curr_event_log = std::mem::take(&mut *self.event_log.lock().expect("event log lock"));
        let _ = std::mem::take(&mut *self.produce_counter.lock().expect("produce counter lock"));
        curr_event_log
    }

    async fn revert_to_soft_checkpoint(
        &self,
        checkpoint: SoftCheckpoint<C, P, A, K>,
    ) -> Result<(), RSpaceError> {
        let history = self.get_history_repository();
        let history_reader = history.get_history_reader(&history.root())?;
        let hot_store = HotStoreInstances::create_from_hs_and_hr(
            checkpoint.cache_snapshot,
            history_reader.base(),
        );

        *self.store.write().expect("store write lock") = Arc::new(hot_store);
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
        if channels.is_empty() {
            panic!("RUST ERROR: channels can't be empty");
        } else if channels.len() != patterns.len() {
            panic!("RUST ERROR: channels.length must equal patterns.length");
        } else {
            let consume_ref = Consume::create(&channels, &patterns, &continuation, persist);
            for channel in &channels {
                self.note_channel(&hash(channel), channel);
            }
            let pattern_sizes: Vec<usize> = patterns
                .iter()
                .map(|p| self.matcher.pattern_size(p))
                .collect();
            let guard_size = self.matcher.guard_size(&continuation);
            self.receives
                .entry(consume_ref.hash.clone())
                .or_insert_with(|| ReceiveNote {
                    channels: channels.clone(),
                    pattern_sizes: pattern_sizes.clone(),
                    guard_size,
                });
            let channel_hashes: Vec<u64> = channels
                .iter()
                .map(|ch| striped_locks::channel_hash(ch))
                .collect();
            if self.guard_recording.load(Ordering::Relaxed) {
                self.receive_content
                    .entry(consume_ref.hash.clone())
                    .or_insert_with(|| ReceiveContent {
                        channels: channels.clone(),
                        patterns: patterns.clone(),
                        continuation: continuation.clone(),
                    });
            }
            let _lock_guard = self.consume_lock(&channel_hashes).await;

            metrics::counter!("replay_rspace.consume.calls", "source" => "rspace").increment(1);
            let start = Instant::now();
            let result = self.locked_consume(
                channels,
                patterns,
                pattern_sizes,
                guard_size,
                continuation,
                persist,
                peeks,
                consume_ref,
            );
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
        let produce_ref = Produce::create(&channel, &data, persist);
        self.note_channel(&produce_ref.channel_hash, &channel);
        let size = self.matcher.data_size(&data);
        self.data_sizes
            .entry(produce_ref.hash.clone())
            .or_insert(size);
        if self.guard_recording.load(Ordering::Relaxed) {
            self.data_content
                .entry(produce_ref.hash.clone())
                .or_insert_with(|| data.clone());
        }
        let _lock_guard = self.produce_lock(&channel).await;
        metrics::counter!("replay_rspace.produce.calls", "source" => "rspace").increment(1);
        let start = Instant::now();
        let result = self.locked_produce(channel, data, size, persist, produce_ref);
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
        self.locked_install_internal(channels, patterns, continuation)
    }

    async fn rig_and_reset(&self, start_root: Blake2b256Hash, log: Log) -> Result<(), RSpaceError> {
        self.rig(log).await?;
        self.reset(&start_root).await
    }

    async fn rig(&self, log: Log) -> Result<(), RSpaceError> {
        let (io_events, comm_events): (Vec<_>, Vec<_>) =
            log.iter().partition(|event| match event {
                Event::IoEvent(IOEvent::Produce(_)) => true,
                Event::IoEvent(IOEvent::Consume(_)) => true,
                Event::Comm(_) => false,
            });

        // Create a set of the "new" IOEvents
        let new_stuff: HashSet<_> = io_events.into_iter().collect();

        // Create and prepare the ReplayData table
        let replay_data = self.replay_data.lock().expect("replay data lock");
        replay_data.clear();
        let mut consume_index = self
            .consume_replay_index
            .lock()
            .expect("consume replay index lock");
        consume_index.clear();

        for event in comm_events {
            match event {
                Event::Comm(comm) => {
                    let shared = Arc::new(comm.clone());
                    for produce in &comm.produces {
                        consume_index
                            .entry(comm.consume.hash.clone())
                            .or_default()
                            .entry(produce.hash.clone())
                            .or_default()
                            .push(shared.clone());
                    }

                    let io_events = std::iter::once(IOEvent::Consume(comm.consume.clone()))
                        .chain(comm.produces.iter().cloned().map(IOEvent::Produce));
                    for io_event in io_events {
                        if new_stuff.contains(&Event::IoEvent(io_event.clone())) {
                            replay_data.add_binding(io_event, shared.clone());
                        }
                    }
                    Ok(())
                }
                _ => Err(RSpaceError::BugFoundError(
                    "BUG FOUND: only COMM events are expected here".to_string(),
                )),
            }?
        }
        drop(consume_index);
        drop(replay_data);
        drop(new_stuff);

        self.channels.clear();
        self.receives.clear();
        self.data_sizes.clear();
        self.receive_content.clear();
        self.data_content.clear();
        *self.rigged_log.lock().expect("rigged log lock") = log;
        Ok(())
    }

    fn require_search_charging(&self) {}

    async fn search_work(
        &self,
        pre_state: &SoftCheckpoint<C, P, A, K>,
        term_log: std::ops::Range<usize>,
    ) -> Result<Vec<SearchWork>, RSpaceError> {
        let log = self.rigged_log.lock().expect("rigged log lock");
        let term = log.get(term_log.clone()).ok_or_else(|| {
            RSpaceError::SearchMismatch(format!(
                "the deploy's term logged events {}..{}, outside the {} the deploy logged",
                term_log.start,
                term_log.end,
                log.len()
            ))
        })?;
        let history = self.get_history_repository();
        let history_reader = history.get_history_reader(&history.root())?;
        let store = HotStoreInstances::create_from_hs_and_hr(
            pre_state.cache_snapshot.clone(),
            history_reader.base(),
        );
        let operations = TermOperations {
            channels: self
                .channels
                .iter()
                .map(|entry| (entry.key().clone(), entry.value().clone()))
                .collect(),
            receives: self
                .receives
                .iter()
                .map(|entry| (entry.key().clone(), entry.value().clone()))
                .collect(),
            data_sizes: self
                .data_sizes
                .iter()
                .map(|entry| (entry.key().clone(), *entry.value()))
                .collect(),
        };
        search_charge::walk_work(&*store, &operations, term)
    }

    fn set_guard_recording(&self, enabled: bool) {
        self.guard_recording.store(enabled, Ordering::Relaxed);
    }

    async fn guard_replay(
        &self,
        pre_state: &SoftCheckpoint<C, P, A, K>,
        term_log: std::ops::Range<usize>,
    ) -> Result<Vec<GuardDebit<K>>, RSpaceError> {
        let replay = {
            let log = self.rigged_log.lock().expect("rigged log lock");
            let term = log.get(term_log.clone()).ok_or_else(|| {
                RSpaceError::SearchMismatch(format!(
                    "the deploy's term logged events {}..{}, outside the {} the deploy logged",
                    term_log.start,
                    term_log.end,
                    log.len()
                ))
            })?;
            let history = self.get_history_repository();
            let history_reader = history.get_history_reader(&history.root())?;
            let store = HotStoreInstances::create_from_hs_and_hr(
                pre_state.cache_snapshot.clone(),
                history_reader.base(),
            );
            let content = GuardTerm {
                channels: self
                    .channels
                    .iter()
                    .map(|entry| (entry.key().clone(), entry.value().clone()))
                    .collect(),
                receives: self
                    .receive_content
                    .iter()
                    .map(|entry| (entry.key().clone(), entry.value().clone()))
                    .collect(),
                data: self
                    .data_content
                    .iter()
                    .map(|entry| (entry.key().clone(), entry.value().clone()))
                    .collect(),
            };
            guard_walk::walk(&*store, self.matcher.as_ref().as_ref(), &content, term)?
        };
        let store = self.get_store();
        for mark in replay.marks {
            let waiting = store.get_continuations_arc(&mark.channels);
            let Some((index, stored)) = waiting.iter().enumerate().find(|(_, wc)| {
                wc.source.hash == mark.receive &&
                    self.matcher.is_starved(&wc.continuation) != mark.starved
            }) else {
                return Err(RSpaceError::SearchMismatch(format!(
                    "receive {} is not waiting when its starved mark is set",
                    mark.receive
                )));
            };
            if let Some(marked) = self
                .matcher
                .marked_starved(&stored.continuation, mark.starved)
            {
                let replaced = WaitingContinuation {
                    continuation: marked,
                    ..stored.as_ref().clone()
                };
                let _ = store.remove_continuation(&mark.channels, index as i32);
                let _ = store.put_continuation(&mark.channels, replaced);
            }
        }
        Ok(replay.debits)
    }

    async fn check_replay_data(&self) -> Result<(), RSpaceError> {
        let replay_data = self.replay_data.lock().expect("replay data lock");
        if replay_data.is_empty() {
            Ok(())
        } else {
            let leftover: Vec<String> = replay_data
                .map
                .iter()
                .take(8)
                .map(|e| format!("{:?}", e.key()))
                .collect();
            Err(RSpaceError::UnusedCommEvent {
                leftover_count: replay_data.map.len(),
                leftover,
            })
        }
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
    C: Clone + Debug + Default + Serialize + Hash + Ord + Eq + 'static + Sync + Send,
    P: Clone + Debug + Default + Serialize + 'static + Sync + Send,
    A: Clone + Debug + Default + Serialize + 'static + Sync + Send,
    K: Clone + Debug + Default + Serialize + 'static + Sync + Send,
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
            consume_replay_index: Arc::new(Mutex::new(HashMap::new())),
            rigged_log: Arc::new(Mutex::new(Vec::new())),
            channels: Arc::new(dashmap::DashMap::new()),
            receives: Arc::new(dashmap::DashMap::new()),
            data_sizes: Arc::new(dashmap::DashMap::new()),
            guard_recording: Arc::new(AtomicBool::new(true)),
            receive_content: Arc::new(dashmap::DashMap::new()),
            data_content: Arc::new(dashmap::DashMap::new()),
            logger: Arc::new(Mutex::new(Box::new(BasicLogger::new()))),
            replay_waiting_continuations_estimate: Arc::new(AtomicI64::new(0)),
            phase_a_locks: Self::new_striped_locks(),
            phase_b_locks: Self::new_striped_locks(),
            gc_roots: GcRootRegistry::new(),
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
            consume_replay_index: Arc::new(Mutex::new(HashMap::new())),
            rigged_log: Arc::new(Mutex::new(Vec::new())),
            channels: Arc::new(dashmap::DashMap::new()),
            receives: Arc::new(dashmap::DashMap::new()),
            data_sizes: Arc::new(dashmap::DashMap::new()),
            guard_recording: Arc::new(AtomicBool::new(true)),
            receive_content: Arc::new(dashmap::DashMap::new()),
            data_content: Arc::new(dashmap::DashMap::new()),
            logger: Arc::new(Mutex::new(logger)),
            replay_waiting_continuations_estimate: Arc::new(AtomicI64::new(0)),
            phase_a_locks: Self::new_striped_locks(),
            phase_b_locks: Self::new_striped_locks(),
            gc_roots: GcRootRegistry::new(),
        }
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
        let channel_depth = self.get_store().get_continuations_arc(channels).len();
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
        let counter = self.produce_counter.lock().expect("produce counter lock");
        produce_refs
            .iter()
            .map(|p| (p.clone(), Self::count_in(&counter, p)))
            .collect()
    }

    #[inline]
    fn get_produce_count(&self, produce_ref: &Produce) -> i32 {
        Self::count_in(&self.produce_counter.lock().expect("produce counter lock"), produce_ref)
    }

    /// A produce the counter has not seen has fired zero times.
    fn count_in(counter: &BTreeMap<Produce, i32>, produce_ref: &Produce) -> i32 {
        counter.get(produce_ref).copied().unwrap_or(0)
    }

    fn locked_consume(
        &self,
        channels: Vec<C>,
        patterns: Vec<P>,
        pattern_sizes: Vec<usize>,
        guard_size: Option<GuardSize>,
        continuation: K,
        persist: bool,
        peeks: BTreeSet<i32>,
        consume_ref: Consume,
    ) -> Result<MaybeConsumeResult<C, P, A, K>, RSpaceError> {
        // Span[F].traceI("locked-consume") from Scala - works because this is NOT async
        let _span = tracing::info_span!(target: "f1r3fly.rspace", "locked-consume").entered();
        tracing::trace!(target: "f1r3fly.rspace.ops", mark = "started-locked-consume", "locked_consume");

        self.log_consume(consume_ref.clone(), &channels, &patterns, &continuation, persist, &peeks);
        tracing::trace!(target: "f1r3fly.rspace.ops", channels = ?consume_ref.channel_hashes, persist, "replay.consume ENTER");

        let wk = WaitingContinuation {
            patterns,
            continuation,
            persist,
            peeks,
            source: consume_ref.clone(),
            pattern_sizes,
            guard_size,
        };

        // Fast path: a persistent contract's consume key can hold one
        // recorded COMM per fire (100k+ for a hot loop), and the replayed
        // re-consume of such a contract runs BEFORE its next produce exists,
        // so the hot store holds no data for its channels. The old path
        // cloned the whole COMM multiset and ran the matcher over every
        // candidate against that empty data — deterministically None, at
        // O(n) clones per fire, O(n^2) per replay (the PR #280 convergence
        // stall). With zero store data the outcome is always
        // store_waiting_continuation, so take it directly. When data IS
        // present, narrow candidates through the consume/produce index;
        // any miss falls back to the full clone, preserving behavior.
        let present_data: Vec<Arc<Datum<A>>> = channels
            .iter()
            .flat_map(|c| self.get_store().get_data_arc(c))
            .collect();
        if present_data.is_empty() {
            let recorded = self
                .replay_data
                .lock()
                .unwrap()
                .map
                .contains_key(&IOEvent::Consume(consume_ref.clone()));
            if recorded {
                tracing::trace!(target: "f1r3fly.rspace.ops", channels = ?consume_ref.channel_hashes, "replay.consume STALL-B: recorded COMM exists but no data in store yet (matcher would find no candidate)");
            } else {
                tracing::trace!(target: "f1r3fly.rspace.ops", channels = ?consume_ref.channel_hashes, "replay.consume STALL-A: no recorded COMM for this consume (validator did a consume absent from the proposer's trace -> execution diverged)");
            }
            return Ok(self.store_waiting_continuation(channels, wk));
        }
        let comms_option = {
            let full = || {
                self.replay_data
                    .lock()
                    .unwrap()
                    .map
                    .get(&IOEvent::Consume(consume_ref.clone()))
                    .map(|comms| {
                        comms
                            .iter()
                            .map(|tuple| tuple.0.clone())
                            .collect::<Vec<_>>()
                    })
            };
            let narrowed: Option<Vec<Arc<COMM>>> = {
                let index = self
                    .consume_replay_index
                    .lock()
                    .expect("consume replay index lock");
                index.get(&consume_ref.hash).map(|by_produce| {
                    let mut out: Vec<Arc<COMM>> = Vec::new();
                    let mut seen: HashSet<&COMM> = HashSet::new();
                    for datum in &present_data {
                        if let Some(comms) = by_produce.get(&datum.source.hash) {
                            for comm in comms {
                                if seen.insert(comm.as_ref()) {
                                    out.push(comm.clone());
                                }
                            }
                        }
                    }
                    out
                })
            };
            match narrowed {
                Some(comms) if !comms.is_empty() => Some(comms),
                _ => full(),
            }
        };
        match comms_option {
            None => {
                tracing::trace!(target: "f1r3fly.rspace.ops", channels = ?consume_ref.channel_hashes, "replay.consume STALL-A: no recorded COMM for this consume (validator did a consume absent from the proposer's trace -> execution diverged)");
                Ok(self.store_waiting_continuation(channels, wk))
            }
            Some(comms_list) => {
                let channel_patterns: Vec<(C, P)> = channels
                    .iter()
                    .cloned()
                    .zip(wk.patterns.iter().cloned())
                    .collect();
                match self.get_comm_and_consume_candidates(
                    &channel_patterns,
                    &wk.continuation,
                    &comms_list,
                ) {
                    None => {
                        tracing::trace!(target: "f1r3fly.rspace.ops", channels = ?consume_ref.channel_hashes, n_recorded_comms = comms_list.len(), "replay.consume STALL-B: recorded COMM exists but matching produce data not present (produce diverged / missing in merged pre-state)");
                        Ok(self.store_waiting_continuation(channels, wk))
                    }
                    Some((_, data_candidates)) => {
                        let produce_counters_closure =
                            |produces: &[Produce]| self.produce_counters(produces);

                        let comm_ref = COMM::new(
                            &data_candidates,
                            consume_ref.clone(),
                            wk.peeks.clone(),
                            produce_counters_closure,
                        );

                        self.log_comm(&data_candidates, &channels, &wk, &comm_ref, "comm.consume");

                        assert!(
                            comms_list.iter().any(|comm| **comm == comm_ref),
                            "{}",
                            format!(
                                "COMM Event {:?} was not contained in the trace {:?}",
                                comm_ref, comms_list
                            )
                        );

                        self.store_persistent_data(&data_candidates);
                        self.remove_bindings_for(comm_ref);
                        tracing::trace!(target: "f1r3fly.rspace.ops", channels = ?consume_ref.channel_hashes, "replay.consume OK: COMM reproduced");
                        Ok(self.wrap_result(channels, wk, data_candidates))
                    }
                }
            }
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
    fn fetch_channel_to_index_data(&self, channels: &[C]) -> HashMap<C, IndexedData<A>> {
        channels
            .iter()
            .map(|c| {
                (
                    c.clone(),
                    self.get_store()
                        .get_data_arc(c)
                        .into_iter()
                        .zip(0..)
                        .collect(),
                )
            })
            .collect()
    }

    fn get_comm_and_consume_candidates<'c>(
        &self,
        channel_patterns: &[(C, P)],
        continuation: &K,
        comms: &'c [Arc<COMM>],
    ) -> Option<(&'c COMM, Vec<ConsumeCandidate<C, A>>)> {
        self.get_comm_or_candidate(comms, |comm| {
            self.run_matcher_consume(channel_patterns, continuation, comm)
        })
    }

    fn run_matcher_consume(
        &self,
        channel_patterns: &[(C, P)],
        continuation: &K,
        comm: &COMM,
    ) -> Option<Vec<ConsumeCandidate<C, A>>> {
        let channel_to_indexed_data_map: HashMap<C, IndexedData<A>> = channel_patterns
            .iter()
            .map(|(c, _)| {
                let filtered_data = self
                    .get_store()
                    .get_data_arc(c)
                    .into_iter()
                    .zip(0..)
                    .filter(|(d, _)| self.matches(comm, &d.source, d.persist))
                    .collect();
                (c.clone(), filtered_data)
            })
            .collect();

        self.extract_data_candidates(
            &self.matcher,
            channel_patterns,
            &channel_to_indexed_data_map,
            |matched| self.matcher.check_commit(continuation, matched),
        )
    }

    fn locked_produce(
        &self,
        channel: C,
        data: A,
        size: usize,
        persist: bool,
        produce_ref: Produce,
    ) -> Result<MaybeProduceResult<C, P, A, K>, RSpaceError> {
        // Span[F].traceI("locked-produce") from Scala - works because this is NOT async
        let _span = tracing::info_span!(target: "f1r3fly.rspace", "locked-produce").entered();
        tracing::trace!(target: "f1r3fly.rspace.ops", mark = "started-locked-produce", "locked_produce");

        let grouped_channels = self.get_store().get_joins(&channel);

        self.log_produce(produce_ref.clone(), &channel, &data, persist);
        tracing::trace!(target: "f1r3fly.rspace.ops", channel = ?produce_ref.channel_hash, persist, "replay.produce ENTER");
        let datum = Datum {
            a: data,
            persist,
            source: produce_ref.clone(),
            size,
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
            .map
            .get(&IOEvent::Produce(produce_ref.clone()))
            .map(|comms| {
                comms
                    .iter()
                    .map(|tuple| tuple.0.clone())
                    .collect::<Vec<_>>()
            });
        match comms_option {
            None => {
                tracing::trace!(target: "f1r3fly.rspace.ops", channel = ?produce_ref.channel_hash, "replay.produce: stored (no recorded COMM for this produce)");
                Ok(self.store_data(channel, datum))
            }
            Some(comms) => {
                match self.get_comm_or_produce_candidate(
                    &channel,
                    &datum,
                    &comms,
                    &grouped_channels,
                ) {
                    Some((comm, pc)) => {
                        tracing::trace!(target: "f1r3fly.rspace.ops", channel = ?produce_ref.channel_hash, "replay.produce OK: matched a recorded COMM (fired a waiting consume)");
                        let produce = comm
                            .produces
                            .iter()
                            .find(|p| p.hash == produce_ref.hash)
                            .cloned()
                            .unwrap_or(produce_ref);
                        Ok(self
                            .handle_match(pc, &comms)
                            .map(|consume_result| (consume_result.0, consume_result.1, produce)))
                    }
                    None => {
                        tracing::trace!(target: "f1r3fly.rspace.ops", channel = ?produce_ref.channel_hash, "replay.produce: stored (recorded COMM exists but no matching consume waiting yet)");
                        Ok(self.store_data(channel, datum))
                    }
                }
            }
        }
    }

    fn get_comm_or_produce_candidate<'c>(
        &self,
        channel: &C,
        datum: &Datum<A>,
        comms: &'c [Arc<COMM>],
        grouped_channels: &[Vec<C>],
    ) -> Option<(&'c COMM, ProduceCandidate<C, P, A, K>)> {
        self.get_comm_or_candidate(comms, |comm| {
            self.run_matcher_produce(channel, datum, comm, grouped_channels)
        })
    }

    fn run_matcher_produce(
        &self,
        channel: &C,
        datum: &Datum<A>,
        comm: &COMM,
        grouped_channels: &[Vec<C>],
    ) -> Option<ProduceCandidate<C, P, A, K>> {
        self.run_matcher_for_channels(
            grouped_channels,
            |channels| {
                let continuations = self.get_store().get_continuations_arc(&channels);
                continuations
                    .into_iter()
                    .enumerate()
                    .filter(|(_, wc)| comm.consume == wc.source)
                    .map(|(i, wc)| (wc, i as i32))
                    .collect::<Vec<_>>()
            },
            |c| {
                let mut candidates = Vec::new();
                if &c == channel && self.matches(comm, &datum.source, datum.persist) {
                    candidates.push((Arc::new(datum.clone()), -1));
                }
                candidates.extend(
                    self.get_store()
                        .get_data_arc(&c)
                        .into_iter()
                        .zip(0..)
                        .filter(|(datum, _)| self.matches(comm, &datum.source, datum.persist)),
                );
                (c, candidates)
            },
        )
    }

    /// Whether a datum produced by `source` takes part in `comm`.
    fn matches(&self, comm: &COMM, source: &Produce, persist: bool) -> bool {
        comm.produces.contains(source) && self.was_repeated_enough_times(comm, source, persist)
    }

    /// A recorded COMM counts every produce it lists, so a listed produce
    /// without a count is a malformed record and does not match.
    fn was_repeated_enough_times(&self, comm: &COMM, source: &Produce, persist: bool) -> bool {
        persist || comm.times_repeated.get(source) == Some(&self.get_produce_count(source))
    }

    fn handle_match(
        &self,
        pc: ProduceCandidate<C, P, A, K>,
        comms: &[Arc<COMM>],
    ) -> MaybeConsumeResult<C, P, A, K> {
        let ProduceCandidate {
            channels,
            continuation,
            continuation_index,
            data_candidates,
        } = pc;

        let WaitingContinuation {
            persist,
            peeks,
            source: consume_ref,
            ..
        } = &continuation;

        let produce_counters_closure = |produces: &[Produce]| self.produce_counters(produces);
        let comm_ref = COMM::new(
            &data_candidates,
            consume_ref.clone(),
            peeks.clone(),
            produce_counters_closure,
        );

        self.log_comm(&data_candidates, &channels, &continuation, &comm_ref, "comm.produce");

        assert!(
            comms.iter().any(|comm| **comm == comm_ref),
            "COMM Event {:?} was not contained in the trace {:?}",
            comm_ref,
            comms
        );

        if !persist {
            self.get_store()
                .remove_continuation(&channels, continuation_index);
            self.mark_replay_waiting_continuation_match();
        } else {
            self.mark_replay_waiting_continuation_match();
        }

        self.remove_matched_datum_and_join(&channels, &data_candidates);
        self.remove_bindings_for(comm_ref);
        self.wrap_result(channels, continuation, data_candidates)
    }

    fn remove_bindings_for(&self, comm_ref: COMM) {
        let comm_ref = Arc::new(comm_ref);
        {
            let mut index = self
                .consume_replay_index
                .lock()
                .expect("consume replay index lock");
            if let Some(by_produce) = index.get_mut(&comm_ref.consume.hash) {
                for produce in &comm_ref.produces {
                    if let Some(comms) = by_produce.get_mut(&produce.hash) {
                        if let Some(pos) = comms.iter().position(|c| c == &comm_ref) {
                            comms.remove(pos);
                        }
                        if comms.is_empty() {
                            by_produce.remove(&produce.hash);
                        }
                    }
                }
                if by_produce.is_empty() {
                    index.remove(&comm_ref.consume.hash);
                }
            }
        }
        let replay_data = shared::rust::lock_probe::timed_lock(
            shared::rust::lock_probe::Site::ReplayData,
            &self.replay_data,
        )
        .expect("replay data lock");
        replay_data.remove_binding_in_place(&IOEvent::Consume(comm_ref.consume.clone()), &comm_ref);

        for produce_ref in comm_ref.produces.iter() {
            replay_data.remove_binding_in_place(&IOEvent::Produce(produce_ref.clone()), &comm_ref);
        }
    }

    pub fn log_comm(
        &self,
        data_candidates: &[ConsumeCandidate<C, A>],
        channels: &[C],
        wk: &WaitingContinuation<P, K>,
        comm: &COMM,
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
            super::comm_throughput::record("replay");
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

    /// The first recorded COMM, in trace order, the matcher reproduces, with
    /// what the matcher found for it.
    fn get_comm_or_candidate<'c, Candidate>(
        &self,
        comms: &'c [Arc<COMM>],
        run_matcher: impl Fn(&COMM) -> Option<Candidate>,
    ) -> Option<(&'c COMM, Candidate)> {
        assert!(!comms.is_empty(), "List comms must not be empty");
        comms
            .iter()
            .find_map(|comm| run_matcher(comm).map(|candidate| (comm.as_ref(), candidate)))
    }

    // This function may need to clear 'replay_data'
    pub fn spawn(&self, root: &Blake2b256Hash) -> Result<Self, RSpaceError> {
        // Span[F].withMarks("spawn") from Scala - works because this is NOT async
        let _span = tracing::info_span!(target: "f1r3fly.rspace", "spawn").entered();
        tracing::trace!(target: "f1r3fly.rspace.ops", mark = "started-spawn", "spawn");

        let history_repo = self.get_history_repository();
        let next_history = history_repo.reset(root)?;
        let history_reader = next_history.get_history_reader(&next_history.root())?;
        let hot_store = HotStoreInstances::create_from_hr(history_reader.base());
        let rspace = Self::apply(Arc::new(next_history), Arc::new(hot_store), self.matcher.clone());
        rspace.restore_installs();

        // Mark the completion of spawn operation
        tracing::trace!(target: "f1r3fly.rspace.ops", mark = "finished-spawn", "spawn");
        Ok(rspace)
    }

    pub fn spawn_with_logger(
        &self,
        root: &Blake2b256Hash,
        logger: Box<dyn RSpaceLogger<C, P, A, K>>,
    ) -> Result<Self, RSpaceError> {
        let history_repo = self.get_history_repository();
        let next_history = history_repo.reset(root)?;
        let history_reader = next_history.get_history_reader(&next_history.root())?;
        let hot_store = HotStoreInstances::create_from_hr(history_reader.base());
        let rspace = Self::apply_with_logger(
            Arc::new(next_history),
            Arc::new(hot_store),
            self.matcher.clone(),
            logger,
        );
        rspace.restore_installs();
        Ok(rspace)
    }

    /* RSpaceOps */

    fn store_waiting_continuation(
        &self,
        channels: Vec<C>,
        wc: WaitingContinuation<P, K>,
    ) -> MaybeConsumeResult<C, P, A, K> {
        let _ = self.get_store().put_continuation(&channels, wc);
        self.inc_replay_waiting_continuations(&channels);
        for channel in channels.iter() {
            self.get_store().put_join(channel, &channels);
        }
        None
    }

    fn store_data(&self, channel: C, datum: Datum<A>) -> MaybeProduceResult<C, P, A, K> {
        self.get_store().put_datum(&channel, datum);
        None
    }

    fn store_persistent_data(&self, data_candidates: &[ConsumeCandidate<C, A>]) {
        let mut sorted_candidates: Vec<_> = data_candidates.iter().collect();
        sorted_candidates.sort_by_key(|candidate| candidate.datum_index);
        let store = self.get_store();
        for consume_candidate in sorted_candidates {
            if !consume_candidate.datum.persist {
                let _ =
                    store.remove_datum(&consume_candidate.channel, consume_candidate.datum_index);
            }
        }
    }

    fn restore_installs(&self) {
        // Move out the install map to avoid cloning the whole structure on each
        // restore.
        let installs = std::mem::take(&mut *self.installs.lock().unwrap());
        for (channels, install) in installs {
            self.locked_install_internal(channels, install.patterns, install.continuation)
                .unwrap();
        }
    }

    fn locked_install_internal(
        &self,
        channels: Vec<C>,
        patterns: Vec<P>,
        continuation: K,
    ) -> Result<Option<(K, Vec<A>)>, RSpaceError> {
        if channels.len() != patterns.len() {
            Err(RSpaceError::BugFoundError(
                "RUST ERROR: channels.length must equal patterns.length".to_string(),
            ))
        } else {
            let consume_ref = Consume::create(&channels, &patterns, &continuation, true);
            let channel_to_indexed_data = self.fetch_channel_to_index_data(&channels);
            let zipped: Vec<(C, P)> = channels
                .iter()
                .cloned()
                .zip(patterns.iter().cloned())
                .collect();
            // Installs run at startup against an empty store, so there is no
            // guard to evaluate; the predicate is the default-true no-op.
            let options: Option<Vec<ConsumeCandidate<C, A>>> = self.extract_data_candidates(
                &self.matcher,
                &zipped,
                &channel_to_indexed_data,
                |_| true,
            );

            match options {
                None => {
                    self.installs
                        .lock()
                        .unwrap()
                        .insert(channels.clone(), Install {
                            patterns: patterns.clone(),
                            continuation: continuation.clone(),
                        });

                    let store = self.get_store();
                    store.install_continuation(&channels, WaitingContinuation {
                        pattern_sizes: patterns
                            .iter()
                            .map(|pattern| self.matcher.pattern_size(pattern))
                            .collect(),
                        guard_size: self.matcher.guard_size(&continuation),
                        patterns,
                        continuation,
                        persist: true,
                        peeks: BTreeSet::default(),
                        source: consume_ref,
                    });

                    for channel in channels.iter() {
                        store.install_join(channel, &channels);
                    }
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

    fn wrap_result(
        &self,
        channels: Vec<C>,
        wk: WaitingContinuation<P, K>,
        data_candidates: Vec<ConsumeCandidate<C, A>>,
    ) -> MaybeConsumeResult<C, P, A, K> {
        let cont_result = ContResult {
            continuation: wk.continuation,
            persistent: wk.persist,
            channels,
            patterns: wk.patterns,
            peek: !wk.peeks.is_empty(),
        };

        let rspace_results = data_candidates
            .into_iter()
            .map(|data_candidate| RSpaceResult {
                channel: data_candidate.channel,
                matched_datum: data_candidate.datum.a,
                removed_datum: data_candidate.removed_datum,
                persistent: data_candidate.datum.persist,
            })
            .collect();

        Some((cont_result, rspace_results))
    }

    fn remove_matched_datum_and_join(
        &self,
        channels: &[C],
        data_candidates: &[ConsumeCandidate<C, A>],
    ) {
        let mut sorted_candidates: Vec<_> = data_candidates.iter().collect();
        sorted_candidates.sort_by_key(|candidate| candidate.datum_index);
        let store = self.get_store();
        for consume_candidate in sorted_candidates {
            let channel = &consume_candidate.channel;
            let datum_index = consume_candidate.datum_index;

            if datum_index >= 0 &&
                !consume_candidate.datum.persist &&
                store.remove_datum(channel, datum_index).is_err()
            {
                continue;
            }
            store.remove_join(channel, channels);
        }
    }

    fn run_matcher_for_channels(
        &self,
        grouped_channels: &[Vec<C>],
        fetch_matching_continuations: impl Fn(
            Vec<C>,
        )
            -> Vec<(std::sync::Arc<WaitingContinuation<P, K>>, i32)>,
        fetch_matching_data: impl Fn(C) -> (C, IndexedData<A>),
    ) -> MaybeProduceCandidate<C, P, A, K> {
        grouped_channels.iter().find_map(|channels| {
            let match_candidates = fetch_matching_continuations(channels.clone());
            let channel_to_indexed_data: HashMap<C, IndexedData<A>> = channels
                .iter()
                .map(|c| fetch_matching_data(c.clone()))
                .collect();

            self.extract_first_match(
                &self.matcher,
                channels.clone(),
                match_candidates,
                channel_to_indexed_data,
            )
        })
    }
}

#[cfg(test)]
mod tests {
    // Regression guard for the phase_a_locks/phase_b_locks fix ported from
    // RSpace (PR #72 "Per-channel locks → fixed striped locks") — see
    // f1r3node-rust#43. Before this fix, ReplayRSpace still used a growing
    // DashMap<u64, Arc<Mutex>> (the pre-#72 pattern RSpace moved away from),
    // which PR #72 explicitly flagged as an untouched residual: "Replay path
    // still times out at forks >= 16". Mirrors
    // `par_branch_event_log_does_not_contend_at_rholang_par_scale` in
    // rspace.rs, but drives ReplayRSpace::produce() so it exercises
    // produce_lock/phase_a_locks/phase_b_locks instead of the event log.

    use serde::{Deserialize, Serialize};

    use super::*;
    use crate::rspace::r#match::Match;
    use crate::rspace::rspace::RSpace;
    use crate::rspace::rspace_interface::ISpace;
    use crate::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
    use crate::rspace::shared::key_value_store_manager::KeyValueStoreManager;

    #[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
    struct Wildcard;

    struct AlwaysMatch;

    impl Match<Wildcard, String, String> for AlwaysMatch {
        fn pattern_size(&self, _: &Wildcard) -> usize { 1 }

        fn data_size(&self, a: &String) -> usize { a.len() }

        fn get(&self, _: &Wildcard, a: &String) -> Option<String> { Some(a.clone()) }
    }

    async fn make_replay_rspace() -> ReplayRSpace<String, Wildcard, String, String> {
        let mut kvm = InMemoryStoreManager::new();
        let store = kvm.r_space_stores().await.unwrap();
        let (_play, replay) = RSpace::<String, Wildcard, String, String>::create_with_replay(
            store,
            Arc::new(Box::new(AlwaysMatch)),
        )
        .unwrap();
        replay
    }

    #[tokio::test]
    async fn replay_keeps_payloads_only_when_guard_recording_is_enabled() {
        let space = make_replay_rspace().await;
        for enabled in [true, false, true] {
            space.set_guard_recording(enabled);
            space.rig(Vec::new()).await.unwrap();
            space
                .produce("out".into(), "data".into(), false)
                .await
                .unwrap();
            space
                .consume(vec!["in".into()], vec![Wildcard], "body".into(), false, BTreeSet::new())
                .await
                .unwrap();
            assert_eq!(space.receive_content.len(), usize::from(enabled));
            assert_eq!(space.data_content.len(), usize::from(enabled));
            assert_eq!(space.receives.len(), 1);
            assert_eq!(space.data_sizes.len(), 1);
        }
    }

    // 32 par-branches, each calling produce() on its own private channels —
    // mirrors the rholang-par benchmark's replay side. Regression guard for
    // the documented symptom "replay path still times out at forks >= 16"
    // (PR #72's own follow-up list, f1r3node-rust#43): before this fix,
    // ReplayRSpace acquired phase locks through an unbounded
    // DashMap<u64, Arc<Mutex>> (the pre-#72 pattern RSpace already moved
    // away from). A solo-vs-concurrent speedup ratio isn't a reliable
    // assertion here — on the in-memory test store a single produce() is
    // low-single-digit microseconds, so tokio task-spawn/scheduling
    // overhead dominates the timing at that scale and swamps any lock
    // signal. What's actually being guarded is forward progress: this
    // bound (30s for 16,000 ops) is generous by roughly two orders of
    // magnitude relative to observed run time, so it fails on a hang or
    // reintroduced serialization, not on ordinary timing noise.
    #[tokio::test(flavor = "multi_thread", worker_threads = 8)]
    async fn par_branch_replay_produce_completes_at_rholang_par_scale() {
        const PAR_BRANCHES: usize = 32;
        const OPS_PER_BRANCH: usize = 500;
        const MAX_WALL_CLOCK: std::time::Duration = std::time::Duration::from_secs(30);

        let rspace = make_replay_rspace().await;

        let t0 = std::time::Instant::now();
        let handles: Vec<_> = (0..PAR_BRANCHES)
            .map(|i| {
                let s = rspace.clone();
                tokio::spawn(async move {
                    for j in 0..OPS_PER_BRANCH {
                        s.produce(format!("branch_{}_{}", i, j), "datum".to_string(), false)
                            .await
                            .unwrap();
                    }
                })
            })
            .collect();
        for h in handles {
            h.await.unwrap();
        }
        let elapsed = t0.elapsed();

        eprintln!(
            "replay_par_branch_scaling: branches={PAR_BRANCHES}  ops_per_branch={OPS_PER_BRANCH}  \
             elapsed={:.3}s  (bound {:.0}s)",
            elapsed.as_secs_f64(),
            MAX_WALL_CLOCK.as_secs_f64(),
        );

        assert!(
            elapsed < MAX_WALL_CLOCK,
            "ReplayRSpace produce() at {PAR_BRANCHES} par-branches took {:.2}s (bound {:.0}s) — \
             regression back to unbounded per-channel locking, the pre-#72 pattern that made \
             replay time out at forks >= 16.",
            elapsed.as_secs_f64(),
            MAX_WALL_CLOCK.as_secs_f64(),
        );
    }

    #[tokio::test]
    async fn a_linear_produce_matches_a_comm_only_at_its_recorded_count() {
        let rspace = make_replay_rspace().await;
        let source = Produce::default();
        let comm = |count: Option<i32>| COMM {
            consume: Consume::default(),
            produces: vec![source.clone()],
            peeks: BTreeSet::new(),
            times_repeated: count.map(|c| (source.clone(), c)).into_iter().collect(),
        };

        assert!(rspace.matches(&comm(Some(0)), &source, false));
        assert!(!rspace.matches(&comm(Some(1)), &source, false));
        assert!(!rspace.matches(&comm(None), &source, false));
        assert!(rspace.matches(&comm(None), &source, true));
    }
}
