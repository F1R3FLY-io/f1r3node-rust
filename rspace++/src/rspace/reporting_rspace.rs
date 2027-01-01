// See rspace/src/main/scala/coop/rchain/rspace/ReportingRspace.scala

use std::collections::{BTreeSet, HashMap};
use std::fmt::Debug;
use std::hash::Hash;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use super::checkpoint::{Checkpoint, SoftCheckpoint};
use super::errors::RSpaceError;
use super::hashing::blake2b256_hash::Blake2b256Hash;
use super::history::history_repository::HistoryRepository;
use super::hot_store::HotStore;
use super::internal::{ConsumeCandidate, Datum, Row, WaitingContinuation};
use super::r#match::Match;
use super::replay_rspace::ReplayRSpace;
use super::rspace::RSpace;
use super::trace::Log;
use super::trace::event::{COMM, Consume, Produce};
use crate::rspace::rspace_interface::{ISpace, MaybeConsumeResult, MaybeProduceResult};

/// ReportingRspace works exactly like how ReplayRspace works. It can replay the
/// deploy and try to find if the deploy can be replayed well. But instead of
/// just replaying the deploy, the ReportingRspace also save the comm event data
/// into the `report` field.
///
/// Currently only the unmatched comm event data are left in the tuplespace
/// which means that the comm event data happened in the processing of the
/// deploy does not save anywhere in the software. It is believed that if we
/// save every comm event data during processing the deploy, the execution of
/// Rholang would be much slower. But this(not saving all comm event data) also
/// leads to another problem that a developer can not get history data of deploy
/// which some of the comm event data are important to them. This
/// ReportingRspace is trying to address this issue and let people get the comm
/// event data from replay.

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReportingEvent<C, P, A, K>
where
    C: Clone + Debug,
    P: Clone + Debug,
    A: Clone + Debug,
    K: Clone + Debug,
{
    ReportingProduce(ReportingProduce<C, A>),
    ReportingConsume(ReportingConsume<C, P, K>),
    ReportingComm(ReportingComm<C, P, A, K>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportingProduce<C, A>
where
    C: Clone + Debug,
    A: Clone + Debug,
{
    pub channel: C,
    pub data: A,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportingConsume<C, P, K>
where
    C: Clone + Debug,
    P: Clone + Debug,
    K: Clone + Debug,
{
    pub channels: Vec<C>,
    pub patterns: Vec<P>,
    pub continuation: K,
    pub peeks: Vec<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportingComm<C, P, A, K>
where
    C: Clone + Debug,
    P: Clone + Debug,
    A: Clone + Debug,
    K: Clone + Debug,
{
    pub consume: ReportingConsume<C, P, K>,
    pub produces: Vec<ReportingProduce<C, A>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ReportPhase {
    #[default]
    Unspecified,
    Precharge,
    User,
    Refund,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportBatch<C, P, A, K>
where
    C: Clone + Debug,
    P: Clone + Debug,
    A: Clone + Debug,
    K: Clone + Debug,
{
    pub phase: ReportPhase,
    pub events: Vec<ReportingEvent<C, P, A, K>>,
}

/// Whether a reporting space keeps the waiting continuation of consume and
/// comm events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReportContinuations {
    /// Keep the continuation and charge report bytes for it.
    Keep,
    /// Store `K::default()` in its place and charge nothing for it. The
    /// continuation is the largest part of most events. Use this when the
    /// report is written in a format that does not carry the continuation,
    /// such as the protobuf `BlockEventInfo`. `ReportingEventStringTransformer`
    /// then prints an empty continuation for these events.
    Omit,
}

/// A byte budget that several report limits share. A limit made with
/// [`ReportLimit::from_budget`] charges this budget as well as itself, and
/// gives its bytes back when it is dropped. The reports alive at one time
/// therefore charge at most `max_bytes` together.
#[derive(Debug)]
pub struct ReportBudget {
    max_bytes: usize,
    used: AtomicUsize,
}

impl ReportBudget {
    pub fn new(max_bytes: usize) -> Self {
        Self {
            max_bytes,
            used: AtomicUsize::new(0),
        }
    }

    pub fn max_bytes(&self) -> usize { self.max_bytes }

    /// The bytes that the limits alive now have charged.
    pub fn used(&self) -> usize { self.used.load(Ordering::Acquire) }

    fn try_reserve(&self, bytes: usize) -> bool {
        try_add_within(&self.used, bytes, self.max_bytes)
    }

    fn release(&self, bytes: usize) { self.used.fetch_sub(bytes, Ordering::AcqRel); }
}

/// The byte limit of one report. The logger charges each event's bincode size
/// before it keeps the event. Once a charge does not fit, the report is
/// dropped and `get_report` returns an error.
#[derive(Debug)]
pub struct ReportLimit {
    max_bytes: usize,
    used: AtomicUsize,
    reached: AtomicBool,
    budget: Option<Arc<ReportBudget>>,
}

impl ReportLimit {
    /// A limit of `max_bytes` for one report.
    pub fn new(max_bytes: usize) -> Self {
        Self {
            max_bytes,
            used: AtomicUsize::new(0),
            reached: AtomicBool::new(false),
            budget: None,
        }
    }

    /// A limit that charges `budget`, which other limits share. The bytes go
    /// back to the budget when the last clone of the `Arc` that holds this
    /// limit is dropped, so the holder of a report should keep a clone until
    /// it frees the report.
    pub fn from_budget(budget: Arc<ReportBudget>) -> Self {
        Self {
            max_bytes: budget.max_bytes(),
            used: AtomicUsize::new(0),
            reached: AtomicBool::new(false),
            budget: Some(budget),
        }
    }

    /// The bytes this report has charged.
    pub fn used(&self) -> usize { self.used.load(Ordering::Acquire) }

    fn is_reached(&self) -> bool { self.reached.load(Ordering::Acquire) }

    fn try_reserve(&self, bytes: usize) -> bool {
        if !try_add_within(&self.used, bytes, self.max_bytes) {
            return false;
        }
        if self
            .budget
            .as_ref()
            .is_some_and(|budget| !budget.try_reserve(bytes))
        {
            self.used.fetch_sub(bytes, Ordering::AcqRel);
            return false;
        }
        true
    }
}

impl Drop for ReportLimit {
    fn drop(&mut self) {
        if let Some(budget) = &self.budget {
            budget.release(*self.used.get_mut());
        }
    }
}

fn try_add_within(counter: &AtomicUsize, bytes: usize, max: usize) -> bool {
    counter
        .fetch_update(Ordering::AcqRel, Ordering::Acquire, |used| {
            used.checked_add(bytes).filter(|total| *total <= max)
        })
        .is_ok()
}

#[derive(Clone)]
pub struct ReportingRspace<C, P, A, K>
where
    C: Clone + Debug + Default + Serialize + Hash + Ord + Eq + 'static + Sync + Send,
    P: Clone + Debug + Default + Serialize + 'static + Sync + Send,
    A: Clone + Debug + Default + Serialize + 'static + Sync + Send,
    K: Clone + Debug + Default + Serialize + 'static + Sync + Send,
{
    replay_rspace: ReplayRSpace<C, P, A, K>,
    // Global lock order (hold this order in every path, and never acquire
    // an earlier lock while holding a later one): soft_report -> report ->
    // current_phase. `collect_report_locked` holds the `soft_report`
    // guard (passed in by the caller) across the `report` push and the
    // `current_phase` read so the flush + phase read stay atomic
    // relative to concurrent logger writes. `get_report` and
    // `set_report_phase` retain that guard through the phase write too,
    // so no event can be recorded between a flush and the phase change
    // that would otherwise tag it with the wrong phase.
    /// The report buffer, segmented and phase-tagged at each soft
    /// checkpoint / phase boundary.
    report: Arc<Mutex<Vec<ReportBatch<C, P, A, K>>>>,
    soft_report: Arc<Mutex<Vec<ReportingEvent<C, P, A, K>>>>,
    /// The phase currently in force for events accumulating in
    /// `soft_report`. Set by `set_report_phase` at each phase boundary,
    /// which first flushes the soft buffer (tagging it with the phase
    /// that held until now). Reset to `Unspecified` by `get_report` so
    /// each deploy starts unmarked, and system deploys (which never set
    /// a phase) stay `Unspecified` end to end.
    current_phase: Arc<Mutex<ReportPhase>>,
    limit: Option<Arc<ReportLimit>>,
}

impl<C, P, A, K> ReportingRspace<C, P, A, K>
where
    C: Clone
        + Debug
        + Default
        + Send
        + Sync
        + Serialize
        + Ord
        + Hash
        + Eq
        + for<'a> Deserialize<'a>
        + 'static,
    P: Clone + Debug + Default + Send + Sync + Serialize + for<'a> Deserialize<'a> + 'static,
    A: Clone + Debug + Default + Send + Sync + Serialize + for<'a> Deserialize<'a> + 'static,
    K: Clone + Debug + Default + Send + Sync + Serialize + for<'a> Deserialize<'a> + 'static,
{
    /// Creates [[ReportingRspace]] from [[HistoryRepository]] and [[HotStore]].
    pub fn apply(
        history_repository: Arc<Box<dyn HistoryRepository<C, P, A, K> + Send + Sync + 'static>>,
        store: Arc<Box<dyn HotStore<C, P, A, K>>>,
        matcher: Arc<Box<dyn Match<P, A, K>>>,
        continuations: ReportContinuations,
    ) -> ReportingRspace<C, P, A, K> {
        Self::apply_with_limit(history_repository, store, matcher, None, continuations)
    }

    fn apply_with_limit(
        history_repository: Arc<Box<dyn HistoryRepository<C, P, A, K> + Send + Sync + 'static>>,
        store: Arc<Box<dyn HotStore<C, P, A, K>>>,
        matcher: Arc<Box<dyn Match<P, A, K>>>,
        limit: Option<Arc<ReportLimit>>,
        continuations: ReportContinuations,
    ) -> ReportingRspace<C, P, A, K> {
        let report = Arc::new(Mutex::new(Vec::new()));
        let soft_report = Arc::new(Mutex::new(Vec::new()));
        let current_phase = Arc::new(Mutex::new(ReportPhase::Unspecified));

        let logger = Box::new(ReportingLogger {
            report: report.clone(),
            soft_report: soft_report.clone(),
            limit: limit.clone(),
            continuations,
        });

        let replay_rspace =
            ReplayRSpace::apply_with_logger(history_repository, store, matcher, logger);

        ReportingRspace {
            replay_rspace,
            report,
            soft_report,
            current_phase,
            limit,
        }
    }

    /// Spawns a reporting space at `root` that charges its events to
    /// `limit`. The caller may keep a clone of `limit`, for example to hold a
    /// shared [`ReportBudget`] until it frees the report.
    pub fn spawn_from(
        source: &ReplayRSpace<C, P, A, K>,
        root: &Blake2b256Hash,
        limit: Arc<ReportLimit>,
        continuations: ReportContinuations,
    ) -> Result<ReportingRspace<C, P, A, K>, RSpaceError> {
        let report = Arc::new(Mutex::new(Vec::new()));
        let soft_report = Arc::new(Mutex::new(Vec::new()));
        let current_phase = Arc::new(Mutex::new(ReportPhase::Unspecified));
        let logger = Box::new(ReportingLogger {
            report: report.clone(),
            soft_report: soft_report.clone(),
            limit: Some(limit.clone()),
            continuations,
        });
        let replay_rspace = source.spawn_with_logger(root, logger)?;
        Ok(ReportingRspace {
            replay_rspace,
            report,
            soft_report,
            current_phase,
            limit: Some(limit),
        })
    }

    /// Creates [[ReportingRspace]] from [[KeyValueStore]]'s
    pub fn create(
        store: super::rspace::RSpaceStore,
        matcher: Arc<Box<dyn Match<P, A, K>>>,
        continuations: ReportContinuations,
    ) -> Result<ReportingRspace<C, P, A, K>, RSpaceError> {
        Self::create_from_store(store, matcher, None, continuations)
    }

    /// Like [`Self::create`], but charges the events to `limit`. Once an
    /// event does not fit, the report is discarded and `get_report` returns
    /// an error.
    pub fn create_with_limit(
        store: super::rspace::RSpaceStore,
        matcher: Arc<Box<dyn Match<P, A, K>>>,
        limit: Arc<ReportLimit>,
        continuations: ReportContinuations,
    ) -> Result<ReportingRspace<C, P, A, K>, RSpaceError> {
        Self::create_from_store(store, matcher, Some(limit), continuations)
    }

    fn create_from_store(
        store: super::rspace::RSpaceStore,
        matcher: Arc<Box<dyn Match<P, A, K>>>,
        limit: Option<Arc<ReportLimit>>,
        continuations: ReportContinuations,
    ) -> Result<ReportingRspace<C, P, A, K>, RSpaceError> {
        let (history_repository, replay_store) =
            RSpace::create_history_repo(store).map_err(|e| {
                RSpaceError::InterpreterError(format!("Failed to create history repo: {:?}", e))
            })?;
        Ok(Self::apply_with_limit(
            Arc::new(history_repository),
            Arc::new(replay_store),
            matcher,
            limit,
            continuations,
        ))
    }

    fn collect_report(&self) {
        let mut soft_report_guard = self.soft_report.lock().unwrap();
        self.collect_report_locked(&mut soft_report_guard)
    }

    fn collect_report_locked(
        &self,
        soft_report_guard: &mut std::sync::MutexGuard<'_, Vec<ReportingEvent<C, P, A, K>>>,
    ) {
        if !soft_report_guard.is_empty() {
            let soft_report_content = std::mem::take(&mut **soft_report_guard);
            // Acquire `report` before `current_phase` to preserve the
            // documented global order (soft_report -> report ->
            // current_phase). The `current_phase` guard is intentionally
            // transient; never extend its lifetime while `report` is held
            // in a way that another path could invert, or refactor to hold
            // it across the `report` push — that would re-introduce the
            // A-then-B / B-then-A inversion this structure documents away.
            let mut report_guard = self.report.lock().unwrap();
            let phase = *self.current_phase.lock().unwrap();
            report_guard.push(ReportBatch {
                phase,
                events: soft_report_content,
            });
        }
    }

    pub fn get_report(&self) -> Result<Vec<ReportBatch<C, P, A, K>>, RSpaceError> {
        let mut soft_report_guard = self.soft_report.lock().unwrap();
        if let Some(limit) = self.limit.as_ref().filter(|limit| limit.is_reached()) {
            return Err(RSpaceError::ReportingError(format!(
                "the report is larger than {} bytes",
                limit.max_bytes
            )));
        }
        self.collect_report_locked(&mut soft_report_guard);

        let drained = {
            let mut report_guard = self.report.lock().unwrap();
            std::mem::take(&mut *report_guard)
        };

        // Reset the phase so the next deploy starts unmarked. System
        // deploys, which never call `set_report_phase`, therefore
        // produce only `Unspecified` segments. User deploys set their
        // own phases before each phase emits events.
        //
        // `soft_report` is still held here, so a concurrent
        // write cannot land between the flush above and this reset and
        // get tagged with the stale phase. `report` was released in the
        // block above so this does not nest `report -> current_phase`.
        *self.current_phase.lock().unwrap() = ReportPhase::Unspecified;

        Ok(drained)
    }

    #[allow(unused)]
    fn get_soft_report(&self) -> Result<Vec<ReportingEvent<C, P, A, K>>, RSpaceError> {
        Ok(self.soft_report.lock().unwrap().clone())
    }

    pub async fn create_checkpoint(&self) -> Result<Checkpoint, RSpaceError> {
        let checkpoint = self.replay_rspace.create_checkpoint().await?;

        let mut soft_report_guard = self.soft_report.lock().unwrap();
        soft_report_guard.clear();
        self.report.lock().unwrap().clear();
        *self.current_phase.lock().unwrap() = ReportPhase::Unspecified;

        Ok(checkpoint)
    }

    pub async fn create_soft_checkpoint(&self) -> Result<SoftCheckpoint<C, P, A, K>, RSpaceError> {
        self.collect_report();
        Ok(self.replay_rspace.create_soft_checkpoint().await)
    }

    pub async fn rig_and_reset(
        &self,
        start_root: Blake2b256Hash,
        log: super::trace::Log,
    ) -> Result<(), RSpaceError> {
        self.replay_rspace.rig_and_reset(start_root, log).await
    }

    pub async fn consume(
        &self,
        channels: Vec<C>,
        patterns: Vec<P>,
        continuation: K,
        persist: bool,
        peeks: BTreeSet<i32>,
    ) -> Result<MaybeConsumeResult<C, P, A, K>, RSpaceError> {
        self.replay_rspace
            .consume(channels, patterns, continuation, persist, peeks)
            .await
    }

    pub async fn produce(
        &self,
        channel: C,
        data: A,
        persist: bool,
    ) -> Result<MaybeProduceResult<C, P, A, K>, RSpaceError> {
        self.replay_rspace.produce(channel, data, persist).await
    }
}

/// Implement ISpace for ReportingRspace by delegating to the underlying
/// ReplayRSpace This allows ReportingRspace to be used with create_rho_runtime
/// and create_replay_rho_runtime
#[async_trait]
impl<C, P, A, K> ISpace<C, P, A, K> for ReportingRspace<C, P, A, K>
where
    C: Clone
        + Debug
        + Default
        + Send
        + Sync
        + Serialize
        + Ord
        + Hash
        + Eq
        + for<'a> Deserialize<'a>
        + 'static,
    P: Clone + Debug + Default + Send + Sync + Serialize + for<'a> Deserialize<'a> + 'static,
    A: Clone + Debug + Default + Send + Sync + Serialize + for<'a> Deserialize<'a> + 'static,
    K: Clone + Debug + Default + Send + Sync + Serialize + for<'a> Deserialize<'a> + 'static,
{
    async fn create_checkpoint(&self) -> Result<Checkpoint, RSpaceError> {
        ReportingRspace::create_checkpoint(self).await
    }

    async fn get_data(&self, channel: &C) -> Vec<Datum<A>> {
        self.replay_rspace.get_data(channel).await
    }

    async fn get_data_at(
        &self,
        checkpoint: &SoftCheckpoint<C, P, A, K>,
        channel: &C,
    ) -> Vec<Datum<A>> {
        self.replay_rspace.get_data_at(checkpoint, channel).await
    }

    async fn get_waiting_continuations(&self, channels: Vec<C>) -> Vec<WaitingContinuation<P, K>> {
        self.replay_rspace.get_waiting_continuations(channels).await
    }

    async fn get_joins(&self, channel: C) -> Vec<Vec<C>> {
        self.replay_rspace.get_joins(channel).await
    }

    async fn clear(&self) -> Result<(), RSpaceError> { self.replay_rspace.clear().await }

    async fn sweep_channels(&self, trapped_channels: Vec<C>) -> Result<(), RSpaceError>
    where C: 'async_trait {
        self.replay_rspace.sweep_channels(trapped_channels).await
    }

    fn gc_roots(&self) -> std::sync::Arc<crate::rspace::gc_roots::GcRootRegistry> {
        self.replay_rspace.gc_roots()
    }

    async fn get_root(&self) -> Blake2b256Hash { self.replay_rspace.get_root().await }

    async fn reset(&self, root: &Blake2b256Hash) -> Result<(), RSpaceError> {
        self.replay_rspace.reset(root).await
    }

    async fn consume_result(
        &self,
        channel: Vec<C>,
        pattern: Vec<P>,
    ) -> Result<Option<(K, Vec<A>)>, RSpaceError> {
        self.replay_rspace.consume_result(channel, pattern).await
    }

    async fn to_map(&self) -> HashMap<Vec<C>, Row<P, A, K>> { self.replay_rspace.to_map().await }

    async fn create_soft_checkpoint(&self) -> SoftCheckpoint<C, P, A, K> {
        ReportingRspace::create_soft_checkpoint(self).await.unwrap()
    }

    async fn take_event_log(&self) -> Log { self.replay_rspace.take_event_log().await }

    async fn revert_to_soft_checkpoint(
        &self,
        checkpoint: SoftCheckpoint<C, P, A, K>,
    ) -> Result<(), RSpaceError> {
        self.replay_rspace
            .revert_to_soft_checkpoint(checkpoint)
            .await
    }

    async fn consume(
        &self,
        channels: Vec<C>,
        patterns: Vec<P>,
        continuation: K,
        persist: bool,
        peeks: BTreeSet<i32>,
    ) -> Result<MaybeConsumeResult<C, P, A, K>, RSpaceError> {
        ReportingRspace::consume(self, channels, patterns, continuation, persist, peeks).await
    }

    async fn produce(
        &self,
        channel: C,
        data: A,
        persist: bool,
    ) -> Result<MaybeProduceResult<C, P, A, K>, RSpaceError> {
        ReportingRspace::produce(self, channel, data, persist).await
    }

    async fn install(
        &self,
        channels: Vec<C>,
        patterns: Vec<P>,
        continuation: K,
    ) -> Result<Option<(K, Vec<A>)>, RSpaceError> {
        self.replay_rspace
            .install(channels, patterns, continuation)
            .await
    }

    async fn rig_and_reset(&self, start_root: Blake2b256Hash, log: Log) -> Result<(), RSpaceError> {
        ReportingRspace::rig_and_reset(self, start_root, log).await
    }

    async fn rig(&self, log: Log) -> Result<(), RSpaceError> { self.replay_rspace.rig(log).await }

    async fn check_replay_data(&self) -> Result<(), RSpaceError> {
        self.replay_rspace.check_replay_data().await
    }

    fn require_search_charging(&self) {}

    async fn search_work(
        &self,
        pre_state: &SoftCheckpoint<C, P, A, K>,
        term_log: std::ops::Range<usize>,
    ) -> Result<Vec<crate::rspace::search_charge::SearchWork>, RSpaceError> {
        self.replay_rspace.search_work(pre_state, term_log).await
    }

    async fn is_replay(&self) -> bool { self.replay_rspace.is_replay().await }

    async fn update_produce(&self, produce: Produce) -> () {
        self.replay_rspace.update_produce(produce).await
    }

    /// Flush the current segment (tagged with the phase in force until
    /// now) and then record the new phase for subsequent events. Called
    /// by the shared replay path at each phase boundary. The trait
    /// default is a no-op, so plain replay spaces are unaffected.
    ///
    /// Atomicity: the `soft_report` guard is held across both the flush
    /// and the `current_phase` write, so the two form a single atomic
    /// step. No concurrent logger event can land in the window between
    /// them and be tagged with the wrong phase. The phase boundary is
    /// therefore atomic at the rspace layer and does not rely on
    /// external serialization.
    async fn set_report_phase(&self, phase: ReportPhase) {
        let mut soft_report_guard = self.soft_report.lock().unwrap();
        self.collect_report_locked(&mut soft_report_guard);
        *self.current_phase.lock().unwrap() = phase;
    }
}

/// Logger used to collect reporting events from underlying replay space
pub struct ReportingLogger<C, P, A, K>
where
    C: Clone + Debug + Send,
    P: Clone + Debug + Send,
    A: Clone + Debug + Send,
    K: Clone + Debug + Send,
{
    pub report: Arc<Mutex<Vec<ReportBatch<C, P, A, K>>>>,
    pub soft_report: Arc<Mutex<Vec<ReportingEvent<C, P, A, K>>>>,
    pub limit: Option<Arc<ReportLimit>>,
    pub continuations: ReportContinuations,
}

impl<C, P, A, K> ReportingLogger<C, P, A, K>
where
    C: Clone + Debug + Send + Serialize,
    P: Clone + Debug + Send + Serialize,
    A: Clone + Debug + Send + Serialize,
    K: Clone + Debug + Send + Serialize,
{
    fn reserve(&self, payload_bytes: impl FnOnce() -> bincode::Result<u64>) -> bool {
        let Some(limit) = &self.limit else {
            return true;
        };
        if limit.is_reached() {
            return false;
        }
        let reserved = payload_bytes()
            .ok()
            .and_then(|bytes| usize::try_from(bytes).ok())
            .and_then(|bytes| bytes.checked_add(std::mem::size_of::<ReportingEvent<C, P, A, K>>()))
            .is_some_and(|bytes| limit.try_reserve(bytes));
        if !reserved {
            limit.reached.store(true, Ordering::Release);
            if let Ok(mut soft_report_guard) = self.soft_report.lock() {
                *soft_report_guard = Vec::new();
                if let Ok(mut report_guard) = self.report.lock() {
                    *report_guard = Vec::new();
                }
            }
        }
        reserved
    }

    fn records_continuations(&self) -> bool { self.continuations == ReportContinuations::Keep }

    fn record(&self, event: ReportingEvent<C, P, A, K>) {
        if let Ok(mut soft_report_guard) = self.soft_report.lock() {
            if !self.limit.as_ref().is_some_and(|limit| limit.is_reached()) {
                soft_report_guard.push(event);
            }
        }
    }
}

impl<C, P, A, K> super::logging::RSpaceLogger<C, P, A, K> for ReportingLogger<C, P, A, K>
where
    C: Clone + Debug + Send + Serialize,
    P: Clone + Debug + Send + Serialize,
    A: Clone + Debug + Send + Serialize,
    K: Clone + Debug + Default + Send + Serialize,
{
    fn log_comm(
        &self,
        data_candidates: &[ConsumeCandidate<C, A>],
        channels: &[C],
        wk: &WaitingContinuation<P, K>,
        _comm: &COMM,
        _label: &str,
    ) {
        let with_continuation = self.records_continuations();
        let admitted = self.reserve(|| {
            let consume = if with_continuation {
                bincode::serialized_size(&(channels, &wk.patterns, &wk.continuation, &wk.peeks))?
            } else {
                bincode::serialized_size(&(channels, &wk.patterns, &wk.peeks))?
            };
            data_candidates.iter().try_fold(consume, |total, dc| {
                Ok(total + bincode::serialized_size(&(&dc.channel, &dc.datum.a))?)
            })
        });
        if !admitted {
            return;
        }

        let reporting_consume = ReportingConsume {
            channels: channels.to_vec(),
            patterns: wk.patterns.clone(),
            continuation: if with_continuation {
                wk.continuation.clone()
            } else {
                K::default()
            },
            peeks: wk.peeks.iter().copied().collect(),
        };

        let reporting_produces = data_candidates
            .iter()
            .map(|dc| ReportingProduce {
                channel: dc.channel.clone(),
                data: dc.datum.a.clone(),
            })
            .collect();

        self.record(ReportingEvent::ReportingComm(ReportingComm {
            consume: reporting_consume,
            produces: reporting_produces,
        }));
    }

    fn log_consume(
        &self,
        consume_ref: Consume,
        channels: &Vec<C>,
        patterns: &Vec<P>,
        continuation: &K,
        _persist: bool,
        peeks: &BTreeSet<i32>,
    ) -> Consume {
        let with_continuation = self.records_continuations();
        let admitted = self.reserve(|| {
            if with_continuation {
                bincode::serialized_size(&(channels, patterns, continuation, peeks))
            } else {
                bincode::serialized_size(&(channels, patterns, peeks))
            }
        });
        if admitted {
            self.record(ReportingEvent::ReportingConsume(ReportingConsume {
                channels: channels.clone(),
                patterns: patterns.clone(),
                continuation: if with_continuation {
                    continuation.clone()
                } else {
                    K::default()
                },
                peeks: peeks.iter().copied().collect(),
            }));
        }

        consume_ref
    }

    fn log_produce(&self, produce_ref: Produce, channel: &C, data: &A, _persist: bool) -> Produce {
        if self.reserve(|| bincode::serialized_size(&(channel, data))) {
            self.record(ReportingEvent::ReportingProduce(ReportingProduce {
                channel: channel.clone(),
                data: data.clone(),
            }));
        }

        produce_ref
    }
}
