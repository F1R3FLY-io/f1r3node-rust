// Replay and reporting modes of the Reified RSpaces substrate: `SpaceTxnHost`
// for `ReplayRSpace`, and for `ReportingRspace`, which delegates to its inner
// replay space with mode `Reporting` (its logger feeds the report).
//
// `OrderState` holds the order rule of the replay design (rules R1 to R3 and
// the structures of R.4): the positions of the rigged log by event and by
// channel, the used positions, the count of used positions of each channel,
// and the tickets of the jobs that are not finished. `rig` builds it again
// from each rigged log (base edit E3), and `check_replay_data` reports each
// ticket that is left (base edit E4).
//
// `apply_op` makes the steps of a replay host operation in their order
// (section 4.2 of the substrate design):
// 1. The read-only commit checks (`ready_produce`, `ready_consume`), and the
//    check that the staged outcome is the recorded row of the operation. A
//    failed check has no effect.
// 2. The issue charge of the operation.
// 3. The log of its event (`log_produce`, `log_consume`) and the walk notes of
//    the event (C1.5). The log of a non-persistent produce steps its counter,
//    as in the host.
// 4. COMMIT-ROW of its IO position.
// 5. The store, or the fire: `log_comm`, the removals, `remove_bindings_for`
//    and COMMIT-ROW of its COMM position.
// 6. The result charge.
// Replay makes no search charge, because legacy replay prices the searches
// of play from the log of play.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Debug;
use std::hash::Hash;
// Turned off by the base change to ca-canary (owner ruling B10): only the
// estimate decrement of the sweep used it.
// use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use serde::Serialize;

use super::ReplayRSpace;
use crate::rspace::errors::RSpaceError;
use crate::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use crate::rspace::hashing::stable_hash_provider::hash;
use crate::rspace::hot_store::HotStore;
use crate::rspace::internal::{Datum, WaitingContinuation};
use crate::rspace::r#match::Match;
use crate::rspace::reporting_rspace::ReportingRspace;
use crate::rspace::search_charge::{GuardSize, ReceiveNote};
use crate::rspace::space_store_handle::{
    BoxedSpaceTxn, HostTxn, JobKey, OpCtx, ParkOutcome, RSpaceOperationSource, ReadyConsumeFire,
    ReadyFire, RecordedRow, ReplayTicket, ReplayWaker, RowOutcome, SharedStore, SpaceMode,
    SpaceOpReceipt, SpaceOpView, SpaceTxnError, SpaceTxnHost, StagedConsume, StagedConsumeFire,
    StagedFire, StagedOperation, StagedProduce, SweepReport, TxnBackend, TxnRegistration,
    fired_receipt, installed_channels, ready_consume, ready_produce, remove_matched_datum_and_join,
    root_leaf_records, store_persistent_data, sweep_channels, sweep_volatile_channels,
};
use crate::rspace::striped_locks::{self, ChannelLockGuard};
use crate::rspace::trace::event::{COMM, Consume, Event, IOEvent, Produce};

/// The event at one position of the rigged log, as the order rule reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum OrderEvent {
    /// A produce with its event hash.
    Produce(Blake2b256Hash),
    /// A consume with its event hash.
    Consume(Blake2b256Hash),
    /// A COMM with its trigger: the latest position before it of an IO event
    /// of one of its participants. It is the rule of `walk.comm` in
    /// search_charge.rs. The operation at the trigger found the match on
    /// arrival, and the other participants were waiting.
    Comm { trigger: Option<usize> },
}

/// The positions of one IO event hash in ascending order, with the index of
/// the first position that is not used. Replay uses the positions of one
/// hash in log order (lemma L4 of the replay design), so the index only
/// moves forward.
#[derive(Debug, Default)]
struct EventRun {
    positions: Vec<usize>,
    first_unused: usize,
}

/// The used positions of the rigged log, one bit for each position.
#[derive(Debug, Default)]
struct UsedPositions {
    words: Vec<u64>,
}

impl UsedPositions {
    fn with_len(len: usize) -> Self {
        Self {
            words: vec![0; len.div_ceil(64)],
        }
    }

    fn contains(&self, position: usize) -> bool {
        self.words
            .get(position / 64)
            .is_some_and(|word| word & (1 << (position % 64)) != 0)
    }

    fn insert(&mut self, position: usize) {
        if let Some(word) = self.words.get_mut(position / 64) {
            *word |= 1 << (position % 64);
        }
    }
}

/// A ticket that the order state keeps, by the first row of its job. The
/// remaining wait entries of a parked job are in `ticket.missing`, and its
/// waker waits until no entry is left. A woken job keeps its ticket until
/// its first row commits. A cut job keeps its ticket with no entry and no
/// waker.
///
/// A waker is `Send` but not `Sync`, and the readers of the order state share
/// it under its `RwLock`. So the waker sits in a `Mutex`, which is `Sync` for
/// a `Send` value. Only the writers of the order state reach the waker, and
/// they hold the order state mutably, so they take it with `get_mut` and the
/// `Mutex` never locks.
struct HeldTicket {
    ticket: ReplayTicket,
    waker: Mutex<Option<ReplayWaker>>,
}

impl HeldTicket {
    /// Takes the waker of the ticket, if it still has one.
    fn take_waker(&mut self) -> Option<ReplayWaker> {
        self.waker
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }
}

/// The order state of one rigged log (R.4 of the replay design). Every
/// position is a position of the rigged log.
#[derive(Default)]
pub(super) struct OrderState {
    /// The event at each position.
    events: Vec<OrderEvent>,
    /// The channel hashes that the event at each position names, sorted and
    /// without repeats. A produce names its channel, a consume its channels,
    /// and a COMM its consume and produce channels.
    channels: Vec<Box<[Blake2b256Hash]>>,
    /// Each IO event hash to its positions (`by_event`).
    by_event: HashMap<Blake2b256Hash, EventRun>,
    /// Each channel hash to the ascending positions of the events that name
    /// it (`by_chan`).
    by_chan: HashMap<Blake2b256Hash, Vec<usize>>,
    used: UsedPositions,
    /// Each channel hash to the count of its used positions. The used
    /// positions of a channel are always the first positions of its
    /// `by_chan` list (lemma L4).
    prefix: HashMap<Blake2b256Hash, usize>,
    /// Each channel hash to the parked tickets that wait on it, by the
    /// count of used positions that each one needs. A ticket is named by
    /// the first row of its job.
    waits: HashMap<Blake2b256Hash, BTreeMap<usize, Vec<usize>>>,
    /// The tickets of the parked, woken and cut jobs, by first row.
    tickets: HashMap<usize, HeldTicket>,
    /// The tickets of the dormant jobs, which have no first row.
    dormant: Vec<ReplayTicket>,
}

impl OrderState {
    /// The order state of the rigged log `log`, with no position used. It
    /// costs O(L) for a log of L events.
    pub(super) fn build(log: &[Event]) -> Self {
        let len = log.len();
        let mut events = Vec::with_capacity(len);
        let mut channels = Vec::with_capacity(len);
        let mut by_event: HashMap<Blake2b256Hash, EventRun> = HashMap::new();
        let mut by_chan: HashMap<Blake2b256Hash, Vec<usize>> = HashMap::new();
        let mut latest: HashMap<&Blake2b256Hash, usize> = HashMap::new();
        for (position, event) in log.iter().enumerate() {
            let (event, mut names) = match event {
                Event::IoEvent(IOEvent::Produce(produce)) => {
                    latest.insert(&produce.hash, position);
                    by_event
                        .entry(produce.hash.clone())
                        .or_default()
                        .positions
                        .push(position);
                    (OrderEvent::Produce(produce.hash.clone()), vec![produce.channel_hash.clone()])
                }
                Event::IoEvent(IOEvent::Consume(consume)) => {
                    latest.insert(&consume.hash, position);
                    by_event
                        .entry(consume.hash.clone())
                        .or_default()
                        .positions
                        .push(position);
                    (OrderEvent::Consume(consume.hash.clone()), consume.channel_hashes.clone())
                }
                Event::Comm(comm) => {
                    let trigger = std::iter::once(&comm.consume.hash)
                        .chain(comm.produces.iter().map(|produce| &produce.hash))
                        .filter_map(|participant| latest.get(participant).copied())
                        .max();
                    let mut names =
                        Vec::with_capacity(comm.consume.channel_hashes.len() + comm.produces.len());
                    names.extend(comm.consume.channel_hashes.iter().cloned());
                    names.extend(
                        comm.produces
                            .iter()
                            .map(|produce| produce.channel_hash.clone()),
                    );
                    (OrderEvent::Comm { trigger }, names)
                }
            };
            names.sort();
            names.dedup();
            for name in &names {
                by_chan.entry(name.clone()).or_default().push(position);
            }
            events.push(event);
            channels.push(names.into_boxed_slice());
        }
        Self {
            events,
            channels,
            by_event,
            by_chan,
            used: UsedPositions::with_len(len),
            prefix: HashMap::new(),
            waits: HashMap::new(),
            tickets: HashMap::new(),
            dormant: Vec::new(),
        }
    }

    /// LOCATE: the earliest unused position of an IO event whose hash is a
    /// candidate of the job `job` (rule R1).
    fn locate(&self, job: &JobKey) -> Option<usize> {
        job.hashes()
            .filter_map(|candidate| self.by_event.get(candidate))
            .filter_map(|run| run.positions.get(run.first_unused).copied())
            .min()
    }

    /// NEED: the count of the positions below `position` that name the
    /// channel `key`.
    fn need(&self, key: &Blake2b256Hash, position: usize) -> usize {
        self.by_chan
            .get(key)
            .map_or(0, |positions| positions.partition_point(|&at| at < position))
    }

    fn prefix_of(&self, key: &Blake2b256Hash) -> usize {
        self.prefix.get(key).copied().unwrap_or(0)
    }

    /// The first position after `after` whose event names a channel of
    /// `keys`: the next position of the projection of the log on `keys`.
    fn next_projection(&self, after: usize, keys: &[Blake2b256Hash]) -> Option<usize> {
        keys.iter()
            .filter_map(|key| {
                let positions = self.by_chan.get(key)?;
                positions
                    .get(positions.partition_point(|&at| at <= after))
                    .copied()
            })
            .min()
    }

    /// CHECK-READY (rule R2): the first row of the job `job` when every
    /// position below it is used on each channel of its lock-key set
    /// `keys`. Otherwise the ticket of the job: dormant without a first row,
    /// and parked with the missing channels.
    pub(super) fn check_ready(
        &self,
        job: JobKey,
        keys: &[Blake2b256Hash],
    ) -> Result<usize, ReplayTicket> {
        let Some(position) = self.locate(&job) else {
            return Err(ReplayTicket::dormant(job));
        };
        let missing: Vec<(Blake2b256Hash, usize)> = keys
            .iter()
            .filter_map(|key| {
                let need = self.need(key, position);
                (self.prefix_of(key) < need).then(|| (key.clone(), need))
            })
            .collect();
        match missing.is_empty() {
            true => Ok(position),
            false => Err(ReplayTicket {
                job,
                position: Some(position),
                missing,
            }),
        }
    }

    /// The recorded row of the operation `source` (rule R3). The row is at
    /// the first row `base` of the job when `after` is `None`, and otherwise
    /// at the next position of the projection on `keys` after `after`. The
    /// event there must be the unused IO event of `source`. The row is
    /// matched when the next position of the projection is an unused COMM
    /// whose trigger is the row. The result holds the IO position and the
    /// COMM position of a matched row. `None` ends the record.
    fn row_positions(
        &self,
        source: RSpaceOperationSource<'_>,
        after: Option<usize>,
        base: usize,
        keys: &[Blake2b256Hash],
    ) -> Option<(usize, Option<usize>)> {
        let at = match after {
            None => base,
            Some(last) => self.next_projection(last, keys)?,
        };
        let names_source = match (source, self.events.get(at)?) {
            (RSpaceOperationSource::Produce(produce), OrderEvent::Produce(event)) => {
                produce.hash == *event
            }
            (RSpaceOperationSource::Consume(consume), OrderEvent::Consume(event)) => {
                consume.hash == *event
            }
            (RSpaceOperationSource::Produce(_), _) | (RSpaceOperationSource::Consume(_), _) => {
                false
            }
        };
        if !names_source || self.used.contains(at) {
            return None;
        }
        let comm_at = self.next_projection(at, keys).filter(|&next| {
            !self.used.contains(next) &&
                matches!(self.events.get(next), Some(OrderEvent::Comm { trigger: Some(trigger) }) if *trigger == at)
        });
        Some((at, comm_at))
    }

    /// The check of a recorded row `row` of the operation `source` at the
    /// commit, before any effect of the operation: its positions are unused,
    /// its IO position holds the event of `source`, and the COMM position of
    /// a matched row holds a COMM.
    fn check_row(
        &self,
        source: RSpaceOperationSource<'_>,
        row: &RecordedRow,
    ) -> Result<(), SpaceTxnError> {
        let io = match (source, self.events.get(row.at)) {
            (RSpaceOperationSource::Produce(produce), Some(OrderEvent::Produce(event))) => {
                produce.hash == *event
            }
            (RSpaceOperationSource::Consume(consume), Some(OrderEvent::Consume(event))) => {
                consume.hash == *event
            }
            (RSpaceOperationSource::Produce(_), _) | (RSpaceOperationSource::Consume(_), _) => {
                false
            }
        };
        let comm = match &row.outcome {
            RowOutcome::Stored => true,
            RowOutcome::Matched { comm_at, .. } => {
                !self.used.contains(*comm_at) &&
                    matches!(self.events.get(*comm_at), Some(OrderEvent::Comm { .. }))
            }
        };
        match io && comm && !self.used.contains(row.at) {
            true => Ok(()),
            false => Err(SpaceTxnError::Inconsistent(
                "a recorded row is used or names another event at the commit",
            )),
        }
    }

    /// Removes the ticket of the job whose first row is `position`, with its
    /// wait entries.
    fn forget(&mut self, position: usize) {
        let Some(held) = self.tickets.remove(&position) else {
            return;
        };
        for (key, need) in &held.ticket.missing {
            if let Some(waiting) = self.waits.get_mut(key) {
                if let Some(firsts) = waiting.get_mut(need) {
                    firsts.retain(|&first| first != position);
                    if firsts.is_empty() {
                        waiting.remove(need);
                    }
                }
                if waiting.is_empty() {
                    self.waits.remove(key);
                }
            }
        }
    }

    /// PARK: under the write lock of the order state, the park drops each
    /// entry of `ticket` whose positions are now used. With no entry left,
    /// the waker comes back in `Retry`. Otherwise the waker waits, and each
    /// entry waits on its channel. A park replaces the earlier ticket of the
    /// same first row. A dormant ticket has no first row, so it never wakes,
    /// and its waker drops.
    pub(super) fn park(&mut self, ticket: ReplayTicket, waker: ReplayWaker) -> ParkOutcome {
        let Some(position) = ticket.position else {
            self.dormant.push(ticket);
            drop(waker);
            return ParkOutcome::Parked;
        };
        self.forget(position);
        let ReplayTicket { job, missing, .. } = ticket;
        let missing: Vec<(Blake2b256Hash, usize)> = missing
            .into_iter()
            .filter(|(key, need)| self.prefix_of(key) < *need)
            .collect();
        if missing.is_empty() {
            return ParkOutcome::Retry(waker);
        }
        for (key, need) in &missing {
            self.waits
                .entry(key.clone())
                .or_default()
                .entry(*need)
                .or_default()
                .push(position);
        }
        self.tickets.insert(position, HeldTicket {
            ticket: ReplayTicket {
                job,
                position: Some(position),
                missing,
            },
            waker: Mutex::new(Some(waker)),
        });
        ParkOutcome::Parked
    }

    /// Keeps the cut ticket `ticket`. It replaces the earlier ticket of the
    /// same first row, and it waits on no channel.
    pub(super) fn cut(&mut self, ticket: ReplayTicket) {
        match ticket.position {
            Some(position) => {
                self.forget(position);
                self.tickets.insert(position, HeldTicket {
                    ticket: ReplayTicket {
                        missing: Vec::new(),
                        ..ticket
                    },
                    waker: Mutex::new(None),
                });
            }
            None => self.dormant.push(ticket),
        }
    }

    /// COMMIT-ROW of the position `position`. `first` holds when the position
    /// is the first row of its job, so the ticket of the job goes. Each
    /// channel of the event counts one more used position. A parked ticket
    /// whose last entry this meets gives its waker to `wakers`, which run
    /// after the commit releases its stripes (AFTER-COMMIT).
    fn commit_row(
        &mut self,
        position: usize,
        first: bool,
        wakers: &mut Vec<ReplayWaker>,
    ) -> Result<(), SpaceTxnError> {
        if position >= self.events.len() || self.used.contains(position) {
            return Err(SpaceTxnError::Inconsistent("a recorded row is used twice"));
        }
        self.used.insert(position);
        if let OrderEvent::Produce(event) | OrderEvent::Consume(event) = &self.events[position] {
            if let Some(run) = self.by_event.get_mut(event) {
                while run
                    .positions
                    .get(run.first_unused)
                    .is_some_and(|&at| self.used.contains(at))
                {
                    run.first_unused += 1;
                }
            }
        }
        if first {
            self.forget(position);
        }
        for key in self.channels[position].iter() {
            let count = self.prefix.entry(key.clone()).or_insert(0);
            *count += 1;
            let count = *count;
            let Some(waiting) = self.waits.get_mut(key) else {
                continue;
            };
            while let Some(entry) = waiting.first_entry() {
                if *entry.key() > count {
                    break;
                }
                let (need, firsts) = entry.remove_entry();
                for first_row in firsts {
                    let Some(held) = self.tickets.get_mut(&first_row) else {
                        continue;
                    };
                    held.ticket
                        .missing
                        .retain(|(missing, at)| !(missing == key && *at == need));
                    if held.ticket.missing.is_empty() {
                        if let Some(waker) = held.take_waker() {
                            wakers.push(waker);
                        }
                    }
                }
            }
            if waiting.is_empty() {
                self.waits.remove(key);
            }
        }
        Ok(())
    }

    /// The tickets that are left, for `check_replay_data` (base edit E4):
    /// the tickets with a first row in log order, then the dormant tickets.
    pub(super) fn leftover(&self) -> Vec<String> {
        let mut held: Vec<&ReplayTicket> = self.tickets.values().map(|held| &held.ticket).collect();
        held.sort_by_key(|ticket| ticket.position);
        held.into_iter()
            .chain(self.dormant.iter())
            .map(|ticket| format!("{ticket:?}"))
            .collect()
    }
}

struct ReplayBackend<C, P, A, K> {
    space: ReplayRSpace<C, P, A, K>,
}

impl<C, P, A, K> TxnBackend<C, P, A, K> for ReplayBackend<C, P, A, K>
where
    C: Clone + Debug + Default + Serialize + Hash + Ord + Eq + 'static + Sync + Send,
    P: Clone + Debug + Default + Serialize + 'static + Sync + Send,
    A: Clone + Debug + Default + Serialize + 'static + Sync + Send,
    K: Clone + Debug + Default + Serialize + 'static + Sync + Send,
{
    type Store = Box<dyn HotStore<C, P, A, K>>;

    fn store(&self) -> SharedStore<C, P, A, K> { self.space.get_store() }

    fn matcher(&self) -> Arc<Box<dyn Match<P, A, K>>> { Arc::clone(&self.space.matcher) }

    fn host_counter(&self, produce: &Produce) -> i32 { self.space.get_produce_count(produce) }

    // Every operation of a rigged replay commit has its recorded row.
    fn apply_op(
        &self,
        store: &Self::Store,
        operation: StagedOperation<C, P, A, K>,
        slot: Option<&RecordedRow>,
        ctx: &mut OpCtx<'_, C, P, A, K>,
        events: &mut Vec<Event>,
    ) -> Result<SpaceOpReceipt<C, P, A, K>, SpaceTxnError> {
        let store: &dyn HotStore<C, P, A, K> = &**store;
        let row = slot.ok_or(SpaceTxnError::RowDivergence { op: ctx.index })?;
        match operation {
            StagedOperation::Produce(produce) => {
                self.apply_produce(store, produce, row, ctx, events)
            }
            StagedOperation::Consume(consume) => {
                self.apply_consume(store, consume, row, ctx, events)
            }
        }
    }

    fn check_ready(
        &self,
        job: JobKey,
        keys: &[Blake2b256Hash],
    ) -> Result<Option<usize>, SpaceTxnError> {
        self.space
            .order
            .read()
            .expect("order state lock")
            .check_ready(job, keys)
            .map(Some)
            .map_err(|ticket| SpaceTxnError::NotReady(Box::new(ticket)))
    }

    // The positions come from the order state. The COMM of a matched row
    // comes from the rigged log, which `rig` set with the order state.
    fn recorded_row(
        &self,
        source: RSpaceOperationSource<'_>,
        after: Option<usize>,
        base: usize,
        keys: &[Blake2b256Hash],
    ) -> Result<Option<RecordedRow>, SpaceTxnError> {
        let positions = self
            .space
            .order
            .read()
            .expect("order state lock")
            .row_positions(source, after, base, keys);
        let Some((at, comm_at)) = positions else {
            return Ok(None);
        };
        let outcome = match comm_at {
            None => RowOutcome::Stored,
            Some(comm_at) => match self
                .space
                .rigged_log
                .lock()
                .expect("rigged log lock")
                .get(comm_at)
            {
                Some(Event::Comm(comm)) => RowOutcome::Matched {
                    comm: comm.clone(),
                    comm_at,
                },
                Some(Event::IoEvent(_)) | None => {
                    return Err(SpaceTxnError::Inconsistent(
                        "the order state names a COMM that the rigged log does not hold",
                    ));
                }
            },
        };
        Ok(Some(RecordedRow { at, outcome }))
    }

    fn cut(&self, ticket: ReplayTicket) -> Result<(), SpaceTxnError> {
        self.space
            .order
            .write()
            .expect("order state lock")
            .cut(ticket);
        Ok(())
    }

    // The checks of the row, the log and the notes of the event, and
    // COMMIT-ROW, as `apply_produce` and `apply_consume` make them before
    // the store or the fire of the operation.
    fn commit_io_row(
        &self,
        op: SpaceOpView<'_, C, P, A, K>,
        at: usize,
        ctx: &mut OpCtx<'_, C, P, A, K>,
    ) -> Result<(), SpaceTxnError> {
        let row = RecordedRow {
            at,
            outcome: RowOutcome::Stored,
        };
        match op {
            SpaceOpView::Produce {
                source,
                channel,
                data,
                persist,
            } => {
                self.check_row(RSpaceOperationSource::Produce(source), &row)?;
                self.space
                    .log_produce(source.clone(), channel, data, persist);
                self.note_produce(source, channel, self.space.matcher.data_size(data));
            }
            SpaceOpView::Consume {
                source,
                channels,
                patterns,
                continuation,
                persist,
                peeks,
            } => {
                self.check_row(RSpaceOperationSource::Consume(source), &row)?;
                self.space.log_consume(
                    source.clone(),
                    &channels.to_vec(),
                    &patterns.to_vec(),
                    continuation,
                    persist,
                    peeks,
                );
                let pattern_sizes: Vec<usize> = patterns
                    .iter()
                    .map(|pattern| self.space.matcher.pattern_size(pattern))
                    .collect();
                let guard_size = self.space.matcher.guard_size(continuation);
                self.note_consume(source, channels, &pattern_sizes, guard_size);
            }
        }
        self.commit_row(at, ctx.index == 0, ctx)
    }

    // Added by decision 94: phase B as the host produce and consume take it.
    async fn lock_phase_b(&self, hashes: &[u64]) -> Result<ChannelLockGuard, SpaceTxnError> {
        Ok(striped_locks::acquire_locks(&self.space.phase_b_locks, hashes).await)
    }
}

/// The staged outcome against the recorded row `row`: a store or a park has
/// a stored row, and a fire has a matched row with the same COMM. Otherwise
/// the operation diverges from the log (decision 36).
fn check_outcome(row: &RecordedRow, fired: Option<&COMM>) -> Result<(), SpaceTxnError> {
    match (&row.outcome, fired) {
        (RowOutcome::Stored, None) => Ok(()),
        (RowOutcome::Matched { comm, .. }, Some(fired)) if comm == fired => Ok(()),
        (RowOutcome::Matched { .. }, Some(fired)) | (RowOutcome::Stored, Some(fired)) => {
            Err(SpaceTxnError::ReplayDivergence(Box::new(fired.clone())))
        }
        (RowOutcome::Matched { comm, .. }, None) => {
            Err(SpaceTxnError::ReplayDivergence(Box::new(comm.clone())))
        }
    }
}

impl<C, P, A, K> ReplayBackend<C, P, A, K>
where
    C: Clone + Debug + Default + Serialize + Hash + Ord + Eq + 'static + Sync + Send,
    P: Clone + Debug + Default + Serialize + 'static + Sync + Send,
    A: Clone + Debug + Default + Serialize + 'static + Sync + Send,
    K: Clone + Debug + Default + Serialize + 'static + Sync + Send,
{
    fn check_row(
        &self,
        source: RSpaceOperationSource<'_>,
        row: &RecordedRow,
    ) -> Result<(), SpaceTxnError> {
        self.space
            .order
            .read()
            .expect("order state lock")
            .check_row(source, row)
    }

    // COMMIT-ROW of the position `position` of the operation of `ctx`. The IO
    // position of the first operation of a transaction is the first row of
    // its job.
    fn commit_row(
        &self,
        position: usize,
        first: bool,
        ctx: &mut OpCtx<'_, C, P, A, K>,
    ) -> Result<(), SpaceTxnError> {
        self.space
            .order
            .write()
            .expect("order state lock")
            .commit_row(position, first, ctx.wakers)
    }

    // The notes of a produce for the walk of legacy replay (C1.5): its
    // channel and the size of its datum.
    fn note_produce(&self, source: &Produce, channel: &C, size: usize) {
        self.space.note_channel(&source.channel_hash, channel);
        self.space
            .data_sizes
            .entry(source.hash.clone())
            .or_insert(size);
    }

    // The notes of a consume for the walk of legacy replay (C1.5): each of its
    // channels and the sizes of its receive.
    fn note_consume(
        &self,
        source: &Consume,
        channels: &[C],
        pattern_sizes: &[usize],
        guard_size: Option<GuardSize>,
    ) {
        for channel in channels {
            self.space.note_channel(&hash(channel), channel);
        }
        self.space
            .receives
            .entry(source.hash.clone())
            .or_insert_with(|| ReceiveNote {
                channels: channels.to_vec(),
                pattern_sizes: pattern_sizes.to_vec(),
                guard_size,
            });
    }

    // replay_rspace.rs `locked_produce` and `handle_match`: the checks, the
    // issue charge, the log and the notes of the produce, COMMIT-ROW, then
    // the store of the datum or the fire, and the result charge. A fire logs
    // the COMM, removes the continuation unless it persists, counts the
    // match, removes the matched records and their joins, removes the
    // bindings of the COMM, and wraps the result. The incoming datum is never
    // stored. The receipt carries the produce as the recorded COMM holds it.
    fn apply_produce(
        &self,
        store: &dyn HotStore<C, P, A, K>,
        produce: StagedProduce<C, P, A, K>,
        row: &RecordedRow,
        ctx: &mut OpCtx<'_, C, P, A, K>,
        events: &mut Vec<Event>,
    ) -> Result<SpaceOpReceipt<C, P, A, K>, SpaceTxnError> {
        let host_counter = self.host_counter(&produce.source);
        let mut ready = ready_produce(store, produce, host_counter, |produces| {
            self.space.produce_counters(produces)
        })?;
        check_outcome(row, ready.fire.as_ref().map(|fire| &fire.comm))?;
        self.check_row(RSpaceOperationSource::Produce(&ready.source), row)?;
        ctx.issue(ready.view())?;
        self.space
            .log_produce(ready.source.clone(), &ready.channel, &ready.data, ready.persist);
        events.push(Event::IoEvent(IOEvent::Produce(ready.source.clone())));
        self.note_produce(&ready.source, &ready.channel, ready.size);
        self.commit_row(row.at, ctx.index == 0, ctx)?;
        let receipt = match (ready.fire.take(), &row.outcome) {
            (None, _) => {
                let _ = self.space.store_data(ready.channel.clone(), Datum {
                    a: ready.data.clone(),
                    persist: ready.persist,
                    source: ready.source.clone(),
                    size: ready.size,
                });
                SpaceOpReceipt::Stored {
                    produce: ready.source.clone(),
                }
            }
            (
                Some(fire),
                RowOutcome::Matched {
                    comm: recorded,
                    comm_at,
                },
            ) => {
                let ReadyFire {
                    fire:
                        StagedFire {
                            channels,
                            continuation,
                            candidates,
                            ..
                        },
                    comm,
                    continuation_index,
                    committed,
                } = fire;
                self.space
                    .log_comm(&committed, &channels, &continuation, &comm, "comm.produce");
                events.push(Event::Comm(comm.clone()));
                if let Some(index) = continuation_index {
                    store.remove_continuation(&channels, index);
                }
                self.space.mark_replay_waiting_continuation_match();
                remove_matched_datum_and_join(store, &channels, &committed);
                self.space.remove_bindings_for(comm.clone());
                self.commit_row(*comm_at, false, ctx)?;
                let produce = recorded
                    .produces
                    .iter()
                    .find(|produce| produce.hash == ready.source.hash)
                    .cloned()
                    .unwrap_or_else(|| ready.source.clone());
                let fired = candidates.len();
                let wrapped = self
                    .space
                    .wrap_result(channels, Arc::new(continuation), candidates);
                fired_receipt(comm, wrapped, fired, Some(produce))?
            }
            (Some(fire), RowOutcome::Stored) => {
                return Err(SpaceTxnError::ReplayDivergence(Box::new(fire.comm)));
            }
        };
        ctx.result(ready.view(), &receipt)?;
        Ok(receipt)
    }

    // replay_rspace.rs `locked_consume`: the checks, the issue charge, the log
    // and the notes of the consume, COMMIT-ROW, then the park of the
    // continuation or the fire, and the result charge. A fire logs the COMM,
    // removes the stored non-persistent records, removes the bindings of the
    // COMM, and wraps the result.
    fn apply_consume(
        &self,
        store: &dyn HotStore<C, P, A, K>,
        consume: StagedConsume<C, P, A, K>,
        row: &RecordedRow,
        ctx: &mut OpCtx<'_, C, P, A, K>,
        events: &mut Vec<Event>,
    ) -> Result<SpaceOpReceipt<C, P, A, K>, SpaceTxnError> {
        let mut ready =
            ready_consume(store, consume, |produces| self.space.produce_counters(produces))?;
        check_outcome(row, ready.fire.as_ref().map(|fire| &fire.comm))?;
        self.check_row(RSpaceOperationSource::Consume(&ready.source), row)?;
        ctx.issue(ready.view())?;
        self.space.log_consume(
            ready.source.clone(),
            &ready.channels,
            &ready.patterns,
            &ready.continuation,
            ready.persist,
            &ready.peeks,
        );
        events.push(Event::IoEvent(IOEvent::Consume(ready.source.clone())));
        self.note_consume(&ready.source, &ready.channels, &ready.pattern_sizes, ready.guard_size);
        self.commit_row(row.at, ctx.index == 0, ctx)?;
        let wk = WaitingContinuation {
            patterns: ready.patterns.clone(),
            continuation: ready.continuation.clone(),
            persist: ready.persist,
            peeks: ready.peeks.clone(),
            source: ready.source.clone(),
            pattern_sizes: ready.pattern_sizes.clone(),
            guard_size: ready.guard_size,
        };
        let receipt = match (ready.fire.take(), &row.outcome) {
            (None, _) => {
                let _ = self
                    .space
                    .store_waiting_continuation(ready.channels.clone(), wk);
                SpaceOpReceipt::Parked {
                    consume: ready.source.clone(),
                }
            }
            (
                Some(ReadyConsumeFire {
                    fire: StagedConsumeFire { candidates, .. },
                    comm,
                    committed,
                }),
                RowOutcome::Matched { comm_at, .. },
            ) => {
                self.space
                    .log_comm(&committed, &ready.channels, &wk, &comm, "comm.consume");
                events.push(Event::Comm(comm.clone()));
                store_persistent_data(store, &committed);
                self.space.remove_bindings_for(comm.clone());
                self.commit_row(*comm_at, false, ctx)?;
                let fired = candidates.len();
                let wrapped =
                    self.space
                        .wrap_result(ready.channels.clone(), Arc::new(wk), candidates);
                fired_receipt(comm, wrapped, fired, None)?
            }
            (Some(fire), RowOutcome::Stored) => {
                return Err(SpaceTxnError::ReplayDivergence(Box::new(fire.comm)));
            }
        };
        ctx.result(ready.view(), &receipt)?;
        Ok(receipt)
    }
}

// Added by decision 94: phase A of the transaction, as the host produce and
// consume take it. Phase B follows through `lock_phase_b`.
async fn begin_replay<C, P, A, K>(
    space: &ReplayRSpace<C, P, A, K>,
    mode: SpaceMode,
    lock_keys: &[C],
    registration: TxnRegistration,
) -> Result<BoxedSpaceTxn<C, P, A, K>, SpaceTxnError>
where
    C: Clone + Debug + Default + Serialize + Hash + Ord + Eq + 'static + Sync + Send,
    P: Clone + Debug + Default + Serialize + 'static + Sync + Send,
    A: Clone + Debug + Default + Serialize + 'static + Sync + Send,
    K: Clone + Debug + Default + Serialize + 'static + Sync + Send,
{
    if lock_keys.is_empty() {
        return Err(SpaceTxnError::InvalidOperation("lock keys must not be empty"));
    }
    let hashes: Vec<u64> = lock_keys.iter().map(striped_locks::channel_hash).collect();
    let phase_a = striped_locks::acquire_locks(&space.phase_a_locks, &hashes).await;
    let store = space.get_store();
    let installed = installed_channels(&space.installs)?;
    let backend = ReplayBackend {
        space: space.clone(),
    };
    Ok(Box::new(HostTxn::new(
        mode,
        backend,
        store,
        installed,
        lock_keys.to_vec(),
        phase_a,
        registration,
    )))
}

fn replay_root_leaf_record_count<C, P, A, K>(
    space: &ReplayRSpace<C, P, A, K>,
    channel: &C,
) -> Result<u64, SpaceTxnError>
where
    C: Clone + Debug + Default + Serialize + Hash + Ord + Eq + 'static + Sync + Send,
    P: Clone + Debug + Default + Serialize + 'static + Sync + Send,
    A: Clone + Debug + Default + Serialize + 'static + Sync + Send,
    K: Clone + Debug + Default + Serialize + 'static + Sync + Send,
{
    let repository = space.get_history_repository();
    let reader = repository
        .get_history_reader(&repository.root())
        .map_err(RSpaceError::from)?;
    root_leaf_records(reader.as_ref(), channel)
}

// The volatile sweep of a replay space. The sweep removes data only (owner
// ruling B10), so the waiting-continuations estimate does not change.
async fn sweep_replay<C, P, A, K>(
    space: &ReplayRSpace<C, P, A, K>,
    channels: &[C],
) -> Result<SweepReport, SpaceTxnError>
where
    C: Clone + Debug + Default + Serialize + Hash + Ord + Eq + 'static + Sync + Send,
    P: Clone + Debug + Default + Serialize + 'static + Sync + Send,
    A: Clone + Debug + Default + Serialize + 'static + Sync + Send,
    K: Clone + Debug + Default + Serialize + 'static + Sync + Send,
{
    let channels = sweep_channels(channels)?;
    let hashes: Vec<u64> = channels.values().map(striped_locks::channel_hash).collect();
    let _guards = space.consume_lock(&hashes).await;
    let repository = space.get_history_repository();
    let reader = repository
        .get_history_reader(&repository.root())
        .map_err(RSpaceError::from)?;
    let installed = installed_channels(&space.installs)?;
    let store = space.get_store();
    // Turned off by the base change to ca-canary (owner ruling B10, the
    // data-only sweep): each swept continuation lowered the waiting-continuations
    // estimate as host continuation removal (`handle_match`) does. The sweep now
    // removes no continuation.
    // sweep_volatile_channels(
    //     &**store,
    //     reader.as_ref(),
    //     &installed,
    //     &channels,
    //     || {
    //         if space
    //             .replay_waiting_continuations_estimate
    //             .load(Ordering::Relaxed) >
    //             0
    //         {
    //             space.dec_replay_waiting_continuations();
    //         }
    //     },
    // )
    sweep_volatile_channels(&**store, reader.as_ref(), &installed, &channels)
}

// PARK of the replay design under the write lock of the order state.
fn park_replay<C, P, A, K>(
    space: &ReplayRSpace<C, P, A, K>,
    ticket: ReplayTicket,
    waker: ReplayWaker,
) -> ParkOutcome {
    space
        .order
        .write()
        .expect("order state lock")
        .park(ticket, waker)
}

#[async_trait]
impl<C, P, A, K> SpaceTxnHost<C, P, A, K> for ReplayRSpace<C, P, A, K>
where
    C: Clone + Debug + Default + Serialize + Hash + Ord + Eq + 'static + Sync + Send,
    P: Clone + Debug + Default + Serialize + 'static + Sync + Send,
    A: Clone + Debug + Default + Serialize + 'static + Sync + Send,
    K: Clone + Debug + Default + Serialize + 'static + Sync + Send,
{
    fn mode(&self) -> SpaceMode { SpaceMode::Replay }

    fn matcher(&self) -> Arc<Box<dyn Match<P, A, K>>> { Arc::clone(&self.matcher) }

    async fn begin_phase_a(
        &self,
        lock_keys: &[C],
        registration: TxnRegistration,
    ) -> Result<BoxedSpaceTxn<C, P, A, K>, SpaceTxnError> {
        begin_replay(self, SpaceMode::Replay, lock_keys, registration).await
    }

    fn root_leaf_record_count(&self, channel: &C) -> Result<u64, SpaceTxnError> {
        replay_root_leaf_record_count(self, channel)
    }

    async fn sweep_volatile(
        &self,
        channels: &[C],
        _registration: &TxnRegistration,
    ) -> Result<SweepReport, SpaceTxnError> {
        sweep_replay(self, channels).await
    }

    fn park(
        &self,
        ticket: Box<ReplayTicket>,
        waker: ReplayWaker,
    ) -> Result<ParkOutcome, SpaceTxnError> {
        Ok(park_replay(self, *ticket, waker))
    }
}

#[async_trait]
impl<C, P, A, K> SpaceTxnHost<C, P, A, K> for ReportingRspace<C, P, A, K>
where
    C: Clone + Debug + Default + Serialize + Hash + Ord + Eq + 'static + Sync + Send,
    P: Clone + Debug + Default + Serialize + 'static + Sync + Send,
    A: Clone + Debug + Default + Serialize + 'static + Sync + Send,
    K: Clone + Debug + Default + Serialize + 'static + Sync + Send,
{
    fn mode(&self) -> SpaceMode { SpaceMode::Reporting }

    fn matcher(&self) -> Arc<Box<dyn Match<P, A, K>>> { Arc::clone(&self.replay_rspace.matcher) }

    async fn begin_phase_a(
        &self,
        lock_keys: &[C],
        registration: TxnRegistration,
    ) -> Result<BoxedSpaceTxn<C, P, A, K>, SpaceTxnError> {
        begin_replay(&self.replay_rspace, SpaceMode::Reporting, lock_keys, registration).await
    }

    fn root_leaf_record_count(&self, channel: &C) -> Result<u64, SpaceTxnError> {
        replay_root_leaf_record_count(&self.replay_rspace, channel)
    }

    async fn sweep_volatile(
        &self,
        channels: &[C],
        _registration: &TxnRegistration,
    ) -> Result<SweepReport, SpaceTxnError> {
        sweep_replay(&self.replay_rspace, channels).await
    }

    fn park(
        &self,
        ticket: Box<ReplayTicket>,
        waker: ReplayWaker,
    ) -> Result<ParkOutcome, SpaceTxnError> {
        Ok(park_replay(&self.replay_rspace, *ticket, waker))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::rspace::rspace::RSpace;
    use crate::rspace::rspace_interface::ISpace;
    use crate::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
    use crate::rspace::shared::key_value_store_manager::KeyValueStoreManager;
    use crate::rspace::space_store_handle::{
        ConsumeOutcome, OpSource, ProduceOutcome, SpaceConsume, SpaceProduce, SpaceStoreHandle,
        bind_candidate, incoming_candidate,
    };

    struct AnyMatch;

    impl Match<String, String, String> for AnyMatch {
        fn get(&self, _pattern: &String, datum: &String) -> Option<String> { Some(datum.clone()) }

        fn pattern_size(&self, _pattern: &String) -> usize { 1 }

        fn data_size(&self, datum: &String) -> usize { datum.len() }
    }

    type Play = RSpace<String, String, String, String>;
    type Replay = ReplayRSpace<String, String, String, String>;
    type Produced = SpaceProduce<String, String, String, String>;
    type Consumed = SpaceConsume<String, String, String, String>;

    fn s(value: &str) -> String { value.to_string() }

    fn key(channel: &str) -> Blake2b256Hash { hash(&s(channel)) }

    // A play space and its replay space over one in-memory store.
    async fn spaces() -> (Play, Replay) {
        let mut stores = InMemoryStoreManager::new();
        RSpace::create_with_replay(
            stores
                .r_space_stores()
                .await
                .expect("create the in-memory RSpace stores"),
            Arc::new(Box::new(AnyMatch)),
        )
        .expect("create the play and replay spaces")
    }

    fn produce_source(channel: &str, data: &str) -> Produce {
        Produce::create(&s(channel), &s(data), false)
    }

    fn consume_source(channels: &[&str], continuation: &str) -> Consume {
        let channels: Vec<String> = channels.iter().map(|channel| s(channel)).collect();
        let patterns = vec![s("_"); channels.len()];
        Consume::create(&channels, &patterns, &s(continuation), false)
    }

    fn store_op(channel: &str, data: &str) -> Produced {
        SpaceProduce {
            channel: s(channel),
            data: s(data),
            persist: false,
            outcome: ProduceOutcome::Store,
            own: true,
        }
    }

    fn park_op(channels: &[&str], continuation: &str) -> Consumed {
        SpaceConsume {
            channels: channels.iter().map(|channel| s(channel)).collect(),
            patterns: vec![s("_"); channels.len()],
            continuation: s(continuation),
            persist: false,
            peeks: BTreeSet::new(),
            outcome: ConsumeOutcome::Park,
            own: true,
        }
    }

    // A consume on `channel` that fires with the stored record `stored`.
    fn fire_op(channel: &str, continuation: &str, stored: &Datum<String>) -> Consumed {
        SpaceConsume {
            outcome: ConsumeOutcome::Fire {
                data: vec![bind_candidate(s(channel), stored, stored.a.clone(), 0)],
            },
            ..park_op(&[channel], continuation)
        }
    }

    fn produce_event(channel: &str, data: &str) -> Event {
        Event::IoEvent(IOEvent::Produce(produce_source(channel, data)))
    }

    fn consume_event(channels: &[&str], continuation: &str) -> Event {
        Event::IoEvent(IOEvent::Consume(consume_source(channels, continuation)))
    }

    fn comm_event(consume: Consume, produces: Vec<Produce>) -> Event {
        let times_repeated = produces
            .iter()
            .map(|produce| (produce.clone(), 0))
            .collect();
        Event::Comm(COMM {
            consume,
            produces,
            peeks: BTreeSet::new(),
            times_repeated,
        })
    }

    fn declared(hash: &Blake2b256Hash) -> JobKey {
        JobKey {
            anchor: None,
            declared: Some(hash.clone()),
        }
    }

    // A waker that counts its runs in `runs`.
    fn counting_waker(runs: &Arc<AtomicUsize>) -> ReplayWaker {
        let runs = Arc::clone(runs);
        Box::new(move || {
            runs.fetch_add(1, Ordering::SeqCst);
        })
    }

    // The log of a stored produce on "a" and a consume on "a" that fires
    // with it.
    fn store_then_fire_log() -> Vec<Event> {
        vec![
            produce_event("a", "x"),
            consume_event(&["a"], "k"),
            comm_event(consume_source(&["a"], "k"), vec![produce_source("a", "x")]),
        ]
    }

    // The trigger rule (rule R3 and `walk.comm`): a join consume on "a" and
    // "b" waits, a produce on "a" is stored, and a produce on "b" fires the
    // join. The COMM follows the stored row of "a" on the projection on
    // "a", but its trigger is the produce on "b". So the row of "a" is a
    // stored row, and the row of "b" is the matched row.
    #[test]
    fn order_state_gives_a_join_comm_to_its_trigger_only() {
        let join = consume_source(&["a", "b"], "k");
        let on_a = produce_source("a", "x");
        let on_b = produce_source("b", "y");
        let log = vec![
            Event::IoEvent(IOEvent::Consume(join.clone())),
            Event::IoEvent(IOEvent::Produce(on_a.clone())),
            Event::IoEvent(IOEvent::Produce(on_b.clone())),
            comm_event(join.clone(), vec![on_a.clone(), on_b.clone()]),
        ];
        let state = OrderState::build(&log);
        assert_eq!(state.events[3], OrderEvent::Comm { trigger: Some(2) });
        let mut both = vec![key("a"), key("b")];
        both.sort();
        assert_eq!(&*state.channels[3], both.as_slice());
        assert_eq!(state.by_chan.get(&key("a")), Some(&vec![0, 1, 3]));
        assert_eq!(state.by_chan.get(&key("b")), Some(&vec![0, 2, 3]));
        assert_eq!(
            state.row_positions(RSpaceOperationSource::Produce(&on_a), None, 1, &[key("a")]),
            Some((1, None))
        );
        assert_eq!(
            state.row_positions(RSpaceOperationSource::Produce(&on_b), None, 2, &[key("b")]),
            Some((2, Some(3)))
        );
        assert_eq!(
            state.row_positions(RSpaceOperationSource::Consume(&join), None, 0, &both),
            Some((0, None))
        );
        assert_eq!(
            state.row_positions(RSpaceOperationSource::Produce(&on_b), None, 1, &[key("b")]),
            None
        );
        let ticket = state
            .check_ready(declared(&on_b.hash), &[key("a"), key("b")])
            .expect_err("the produce on b waits for the earlier rows");
        assert_eq!(ticket.position, Some(2));
        assert_eq!(ticket.missing, vec![(key("a"), 2), (key("b"), 1)]);
    }

    // PARK and COMMIT-ROW (rule R2): the consume job waits for the stored
    // produce on "a". The commit of that row gives its waker back, and the
    // job is then ready at its first row. The commit of the first row
    // removes the ticket. A used row is never located again, and a second
    // commit of a row fails closed.
    #[test]
    fn order_state_wakes_a_parked_job_when_its_predecessors_commit() {
        let mut state = OrderState::build(&store_then_fire_log());
        let consume = declared(&consume_source(&["a"], "k").hash);
        let runs = Arc::new(AtomicUsize::new(0));
        let ticket = state
            .check_ready(consume.clone(), &[key("a")])
            .expect_err("the consume waits for the produce");
        assert_eq!(ticket.position, Some(1));
        assert_eq!(ticket.missing, vec![(key("a"), 1)]);
        assert!(matches!(state.park(ticket, counting_waker(&runs)), ParkOutcome::Parked));
        assert_eq!(state.leftover().len(), 1);

        let mut wakers = Vec::new();
        state
            .commit_row(0, true, &mut wakers)
            .expect("commit the produce row");
        assert_eq!(wakers.len(), 1);
        wakers.drain(..).for_each(|waker| waker());
        assert_eq!(runs.load(Ordering::SeqCst), 1);
        assert_eq!(state.check_ready(consume.clone(), &[key("a")]), Ok(1));
        assert_eq!(
            state.check_ready(declared(&produce_source("a", "x").hash), &[key("a")]),
            Err(ReplayTicket::dormant(declared(&produce_source("a", "x").hash)))
        );

        state
            .commit_row(1, true, &mut wakers)
            .expect("commit the consume row");
        state
            .commit_row(2, false, &mut wakers)
            .expect("commit the COMM row");
        assert!(wakers.is_empty());
        assert!(state.leftover().is_empty());
        assert_eq!(
            state.commit_row(2, false, &mut wakers),
            Err(SpaceTxnError::Inconsistent("a recorded row is used twice"))
        );
    }

    // The atomic park: the predecessors commit between CHECK-READY and the
    // park, so the park gives the waker back and keeps no ticket.
    #[test]
    fn order_state_park_retries_when_the_predecessors_committed_first() {
        let mut state = OrderState::build(&store_then_fire_log());
        let runs = Arc::new(AtomicUsize::new(0));
        let ticket = state
            .check_ready(declared(&consume_source(&["a"], "k").hash), &[key("a")])
            .expect_err("the consume waits for the produce");
        let mut wakers = Vec::new();
        state
            .commit_row(0, true, &mut wakers)
            .expect("commit the produce row");
        assert!(wakers.is_empty());
        match state.park(ticket, counting_waker(&runs)) {
            ParkOutcome::Retry(waker) => waker(),
            ParkOutcome::Parked => panic!("the park finds every predecessor used"),
        }
        assert_eq!(runs.load(Ordering::SeqCst), 1);
        assert!(state.leftover().is_empty());
    }

    // A job without a candidate row is dormant: its park drops the waker.
    // A cut job keeps its ticket with no wait entry. The report lists the
    // tickets with a first row in log order, then the dormant tickets.
    #[test]
    fn order_state_keeps_dormant_and_cut_tickets_for_the_report() {
        let mut state = OrderState::build(&store_then_fire_log());
        let runs = Arc::new(AtomicUsize::new(0));
        let absent = declared(&produce_source("z", "w").hash);
        let dormant = state
            .check_ready(absent.clone(), &[key("z")])
            .expect_err("no row of the job is in the log");
        assert_eq!(dormant, ReplayTicket::dormant(absent));
        assert!(matches!(state.park(dormant.clone(), counting_waker(&runs)), ParkOutcome::Parked));
        assert_eq!(Arc::strong_count(&runs), 1);

        let cut = ReplayTicket {
            job: declared(&consume_source(&["a"], "k").hash),
            position: Some(1),
            missing: Vec::new(),
        };
        state.cut(cut.clone());
        assert_eq!(state.leftover(), vec![format!("{cut:?}"), format!("{dormant:?}")]);
        let mut wakers = Vec::new();
        for position in [0, 2] {
            state
                .commit_row(position, false, &mut wakers)
                .expect("commit a row of another job");
        }
        assert!(wakers.is_empty());
        assert_eq!(runs.load(Ordering::SeqCst), 0);
        assert_eq!(state.leftover().len(), 2);
    }

    // Rules R1 to R3 over the log of play: in replay the consume runs first,
    // finds that it is not ready, and parks. The replay of the stored
    // produce wakes it, and the consume then fires with the recorded COMM.
    // Every row of the log is used at the end.
    #[tokio::test]
    async fn replay_parks_a_consume_fire_until_its_stored_produce_commits() {
        let (play, replay) = spaces().await;
        let played = SpaceStoreHandle::new(play.clone());
        let mut store = played.begin(&[s("a")]).await.expect("begin the play store");
        store.produce(store_op("a", "x")).expect("stage the store");
        store.commit().await.expect("commit the play store");
        let mut fire = played.begin(&[s("a")]).await.expect("begin the play fire");
        let stored = fire.data(&s("a")).expect("the data of a")[0].clone();
        fire.consume(fire_op("a", "k", &stored))
            .expect("stage the fire");
        fire.commit().await.expect("commit the play fire");
        let log = play.take_event_log().await;
        assert_eq!(log.len(), 3);

        replay.rig(log).await.expect("rig the replay");
        let handle = SpaceStoreHandle::new(replay.clone());
        let runs = Arc::new(AtomicUsize::new(0));
        let consume = OpSource::Consume(consume_source(&["a"], "k"));
        let mut early = handle
            .begin(&[s("a")])
            .await
            .expect("begin the early consume");
        early
            .declare_own(consume.clone(), &s("cfg"))
            .expect("declare the consume");
        let ticket = match early.check_ready(None) {
            Err(SpaceTxnError::NotReady(ticket)) => ticket,
            other => panic!("the consume is not ready yet: {other:?}"),
        };
        drop(early);
        let parked = handle
            .park(ticket, counting_waker(&runs))
            .expect("park the consume");
        assert!(matches!(parked, ParkOutcome::Parked));

        let mut store = handle
            .begin(&[s("a")])
            .await
            .expect("begin the replay store");
        store
            .declare_own(OpSource::Produce(produce_source("a", "x")), &s("cfg"))
            .expect("declare the produce");
        store.check_ready(None).expect("the produce is ready");
        store.produce(store_op("a", "x")).expect("stage the store");
        let receipt = store.commit().await.expect("commit the replay store");
        assert_eq!(receipt.ops, vec![SpaceOpReceipt::Stored {
            produce: produce_source("a", "x"),
        }]);
        assert_eq!(runs.load(Ordering::SeqCst), 1);

        let mut fire = handle
            .begin(&[s("a")])
            .await
            .expect("begin the replay fire");
        fire.declare_own(consume, &s("cfg"))
            .expect("declare the consume");
        fire.check_ready(None).expect("the consume is ready");
        let stored = fire.data(&s("a")).expect("the data of a")[0].clone();
        fire.consume(fire_op("a", "k", &stored))
            .expect("stage the fire");
        let receipt = fire.commit().await.expect("commit the replay fire");
        assert!(matches!(receipt.ops.as_slice(), [SpaceOpReceipt::Fired { .. }]));
        replay
            .check_replay_data()
            .await
            .expect("every row of the log is used");
    }

    // Every continuation that the replay sweep removes lowers the waiting
    // continuations estimate as host continuation removal does: one
    // decrement while the estimate is positive, never below zero.
    // Changed by the base change to ca-canary (owner ruling B10): the
    // data-only sweep keeps the waiting continuations and their join entries,
    // so the waiting-continuations estimate does not change.
    #[tokio::test]
    async fn replay_sweep_keeps_the_waiting_continuations_and_the_estimate() {
        let (play, replay) = spaces().await;
        let keys = vec![s("v1"), s("v2")];
        let played = SpaceStoreHandle::new(play.clone());
        let mut parks = played.begin(&keys).await.expect("begin the play parks");
        parks.consume(park_op(&["v1"], "k1")).expect("park k1");
        parks
            .consume(park_op(&["v1", "v2"], "k2"))
            .expect("park k2");
        parks.consume(park_op(&["v2"], "k3")).expect("park k3");
        parks.commit().await.expect("commit the play parks");
        let log = play.take_event_log().await;

        replay.rig(log).await.expect("rig the replay");
        let estimate = || {
            replay
                .replay_waiting_continuations_estimate
                .load(Ordering::Relaxed)
        };
        let handle = SpaceStoreHandle::new(replay.clone());
        let mut txn = handle.begin(&keys).await.expect("begin the replay parks");
        txn.declare_own(OpSource::Consume(consume_source(&["v1"], "k1")), &s("cfg"))
            .expect("declare the first park");
        txn.check_ready(None).expect("the parks are ready");
        txn.consume(park_op(&["v1"], "k1")).expect("park k1");
        txn.consume(park_op(&["v1", "v2"], "k2")).expect("park k2");
        txn.consume(park_op(&["v2"], "k3")).expect("park k3");
        txn.commit().await.expect("commit the replay parks");
        assert_eq!(estimate(), 3);
        replay
            .check_replay_data()
            .await
            .expect("every row of the log is used");
        let direct = WaitingContinuation::create(
            &vec![s("v2")],
            &vec![s("_")],
            &s("direct"),
            false,
            BTreeSet::new(),
            vec![1],
            None,
        );
        assert_eq!(replay.get_store().put_continuation(&[s("v2")], direct), Some(()));
        assert_eq!(estimate(), 3);

        let store = replay.get_store();
        let waiting = |group: &[String]| store.get_continuations_arc(group).len();
        let joined = |channel: &String| store.get_joins(channel).len();
        let before = ([waiting(&[s("v1")]), waiting(&[s("v1"), s("v2")]), waiting(&[s("v2")])], [
            joined(&s("v1")),
            joined(&s("v2")),
        ]);
        assert_eq!(before, ([1, 1, 2], [2, 2]));

        let report = handle
            .sweep_volatile(&keys)
            .await
            .expect("sweep the volatile channels");
        assert_eq!(report, SweepReport {
            channels: 2,
            data: 0,
        });
        assert_eq!(estimate(), 3);
        let after = ([waiting(&[s("v1")]), waiting(&[s("v1"), s("v2")]), waiting(&[s("v2")])], [
            joined(&s("v1")),
            joined(&s("v2")),
        ]);
        assert_eq!(after, before);
    }

    // Rules R5 and R7: the record of a refused transaction is its stored
    // leading anchor. The cursor then follows no row, so a later stage call
    // takes no row. The commit ends the record normally after the anchor.
    #[tokio::test]
    async fn replay_record_that_ends_after_a_stored_anchor_ends_normally() {
        let (play, replay) = spaces().await;
        let played = SpaceStoreHandle::new(play.clone());
        let mut anchor = played
            .begin(&[s("cfg")])
            .await
            .expect("begin the play anchor");
        anchor
            .consume(park_op(&["cfg"], "anchor"))
            .expect("stage the anchor");
        anchor.commit().await.expect("commit the play anchor");
        let log = play.take_event_log().await;

        replay.rig(log).await.expect("rig the replay");
        let handle = SpaceStoreHandle::new(replay.clone());
        let source = consume_source(&["cfg"], "anchor");
        let mut txn = handle
            .begin(&[s("cfg"), s("a")])
            .await
            .expect("begin the replay");
        txn.check_ready(Some(&source)).expect("the anchor is ready");
        txn.consume(park_op(&["cfg"], "anchor"))
            .expect("stage the anchor");
        txn.mark_leading_anchor();
        txn.produce(store_op("a", "x"))
            .expect("a stage call after a stored anchor follows no row");
        let receipt = txn.commit().await.expect("the record ends normally");
        assert_eq!(receipt.ops, vec![SpaceOpReceipt::Parked { consume: source }]);
        replay
            .check_replay_data()
            .await
            .expect("every row of the log is used");
    }

    // Rule R3: a record that ends after a row that is not a stored leading
    // anchor cuts the job. The rows before the end stay applied, and the cut
    // ticket stays for the report (base edit E4).
    #[tokio::test]
    async fn replay_record_that_ends_after_another_row_cuts_the_job() {
        let (play, replay) = spaces().await;
        let played = SpaceStoreHandle::new(play.clone());
        let mut store = played.begin(&[s("a")]).await.expect("begin the play store");
        store.produce(store_op("a", "x")).expect("stage the store");
        store.commit().await.expect("commit the play store");
        let log = play.take_event_log().await;

        replay.rig(log).await.expect("rig the replay");
        let handle = SpaceStoreHandle::new(replay.clone());
        let source = produce_source("a", "x");
        let mut txn = handle.begin(&[s("a")]).await.expect("begin the replay");
        txn.declare_own(OpSource::Produce(source.clone()), &s("cfg"))
            .expect("declare the produce");
        txn.check_ready(None).expect("the produce is ready");
        txn.produce(store_op("a", "x"))
            .expect("stage the recorded store");
        assert_eq!(txn.produce(store_op("a", "y")).err(), Some(SpaceTxnError::RecordEnded));
        assert_eq!(txn.commit().await.err(), Some(SpaceTxnError::RecordCut));
        assert_eq!(
            replay
                .get_store()
                .get_data(&s("a"))
                .into_iter()
                .map(|datum| datum.a)
                .collect::<Vec<_>>(),
            vec![s("x")]
        );
        let cut = ReplayTicket {
            job: declared(&source.hash),
            position: Some(0),
            missing: Vec::new(),
        };
        assert_eq!(
            replay.check_replay_data().await,
            Err(RSpaceError::UnusedCommEvent {
                leftover_count: 1,
                leftover: vec![format!("{cut:?}")],
            })
        );
    }

    // Step 7 of a space job and C1.5: play logged a consume on "a" and ran out
    // of phlo at its search charge, before the COMM with the stored "x". The
    // record of the consume ends at its COMM row. Replay commits the IO row of
    // the consume with its notes, fires nothing and parks nothing, and cuts
    // the job. So legacy replay prices the search of the consume from the log.
    #[tokio::test]
    async fn replay_cut_at_a_comm_row_commits_the_io_row_of_a_consume() {
        let (_play, replay) = spaces().await;
        let log = vec![produce_event("a", "x"), consume_event(&["a"], "k")];
        replay.rig(log.clone()).await.expect("rig the replay");
        let pre_state = replay.create_soft_checkpoint().await;
        let handle = SpaceStoreHandle::new(replay.clone());
        let mut store = handle
            .begin(&[s("a")])
            .await
            .expect("begin the replay store");
        store
            .declare_own(OpSource::Produce(produce_source("a", "x")), &s("cfg"))
            .expect("declare the produce");
        store.check_ready(None).expect("the produce is ready");
        store.produce(store_op("a", "x")).expect("stage the store");
        store.commit().await.expect("commit the replay store");

        let consume = consume_source(&["a"], "k");
        let mut fire = handle
            .begin(&[s("a")])
            .await
            .expect("begin the replay fire");
        fire.declare_own(OpSource::Consume(consume.clone()), &s("cfg"))
            .expect("declare the consume");
        fire.check_ready(None).expect("the consume is ready");
        let stored = fire.data(&s("a")).expect("the data of a")[0].clone();
        assert_eq!(
            fire.consume(fire_op("a", "k", &stored)).err(),
            Some(SpaceTxnError::RecordEnded)
        );
        assert_eq!(fire.commit().await.err(), Some(SpaceTxnError::RecordCut));
        assert_eq!(
            replay
                .get_store()
                .get_data(&s("a"))
                .into_iter()
                .map(|datum| datum.a)
                .collect::<Vec<_>>(),
            vec![s("x")]
        );
        assert!(replay.get_store().get_continuations(&[s("a")]).is_empty());
        replay
            .search_work(&pre_state, 0..log.len())
            .await
            .expect("legacy replay prices the logged consume from its notes");
        let cut = ReplayTicket {
            job: declared(&consume.hash),
            position: Some(1),
            missing: Vec::new(),
        };
        assert_eq!(
            replay.check_replay_data().await,
            Err(RSpaceError::UnusedCommEvent {
                leftover_count: 1,
                leftover: vec![format!("{cut:?}")],
            })
        );
    }

    // Step 7 of a space job and C1.5: play logged a produce on "a" and ran out
    // of phlo at its search charge, before the COMM with the waiting "k". The
    // record of the produce ends at its COMM row. Replay commits the IO row of
    // the produce with its notes, fires nothing and stores nothing, and cuts
    // the job. So legacy replay prices the search of the produce from the log.
    #[tokio::test]
    async fn replay_cut_at_a_comm_row_commits_the_io_row_of_a_produce() {
        let (_play, replay) = spaces().await;
        let log = vec![consume_event(&["a"], "k"), produce_event("a", "x")];
        replay.rig(log.clone()).await.expect("rig the replay");
        let pre_state = replay.create_soft_checkpoint().await;
        let handle = SpaceStoreHandle::new(replay.clone());
        let mut park = handle
            .begin(&[s("a")])
            .await
            .expect("begin the replay park");
        park.declare_own(OpSource::Consume(consume_source(&["a"], "k")), &s("cfg"))
            .expect("declare the consume");
        park.check_ready(None).expect("the consume is ready");
        park.consume(park_op(&["a"], "k")).expect("stage the park");
        park.commit().await.expect("commit the replay park");

        let produce = produce_source("a", "x");
        let waiting = replay.get_store().get_continuations(&[s("a")]);
        assert_eq!(waiting.len(), 1);
        let mut fire = handle
            .begin(&[s("a")])
            .await
            .expect("begin the replay fire");
        fire.declare_own(OpSource::Produce(produce.clone()), &s("cfg"))
            .expect("declare the produce");
        fire.check_ready(None).expect("the produce is ready");
        let staged = fire.produce(SpaceProduce {
            outcome: ProduceOutcome::Fire {
                channels: vec![s("a")],
                continuation: waiting[0].clone(),
                data: vec![incoming_candidate(s("a"), produce.clone(), s("x"), false, s("x"))],
            },
            ..store_op("a", "x")
        });
        assert_eq!(staged.err(), Some(SpaceTxnError::RecordEnded));
        assert_eq!(fire.commit().await.err(), Some(SpaceTxnError::RecordCut));
        assert!(replay.get_store().get_data(&s("a")).is_empty());
        assert_eq!(replay.get_store().get_continuations(&[s("a")]), waiting);
        replay
            .search_work(&pre_state, 0..log.len())
            .await
            .expect("legacy replay prices the logged produce from its notes");
        let cut = ReplayTicket {
            job: declared(&produce.hash),
            position: Some(1),
            missing: Vec::new(),
        };
        assert_eq!(
            replay.check_replay_data().await,
            Err(RSpaceError::UnusedCommEvent {
                leftover_count: 1,
                leftover: vec![format!("{cut:?}")],
            })
        );
    }

    // Base edits E3 and E4: a dormant ticket fails the check of the replay
    // data, and the next rig starts with a clean order state.
    #[tokio::test]
    async fn replay_reports_a_dormant_ticket_until_the_next_rig() {
        let (_play, replay) = spaces().await;
        replay.rig(Vec::new()).await.expect("rig an empty log");
        let handle = SpaceStoreHandle::new(replay.clone());
        let source = produce_source("a", "x");
        let mut txn = handle.begin(&[s("a")]).await.expect("begin the replay");
        txn.declare_own(OpSource::Produce(source.clone()), &s("cfg"))
            .expect("declare the produce");
        let ticket = match txn.check_ready(None) {
            Err(SpaceTxnError::NotReady(ticket)) => ticket,
            other => panic!("the log holds no row of the job: {other:?}"),
        };
        assert_eq!(*ticket, ReplayTicket::dormant(declared(&source.hash)));
        drop(txn);
        let runs = Arc::new(AtomicUsize::new(0));
        let report = format!("{ticket:?}");
        assert!(matches!(handle.park(ticket, counting_waker(&runs)), Ok(ParkOutcome::Parked)));
        assert_eq!(
            replay.check_replay_data().await,
            Err(RSpaceError::UnusedCommEvent {
                leftover_count: 1,
                leftover: vec![report],
            })
        );
        replay.rig(Vec::new()).await.expect("rig again");
        assert_eq!(replay.check_replay_data().await, Ok(()));
        assert_eq!(runs.load(Ordering::SeqCst), 0);
    }
}
