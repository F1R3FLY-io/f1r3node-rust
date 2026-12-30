// Reified RSpaces storage substrate: `SpaceTxnHost`, `SpaceStoreHandle` and
// `SpaceTxn`.
//
// A space agent opens a `SpaceTxn`, reads a staged view of the hot store, and
// stages whole host-equivalent operations (a produce or a consume with an
// explicit outcome). `commit` applies them with the events and store writes
// of the equivalent host `ISpace` program. `ISpace` is unchanged: spaces are
// not `ISpace` implementors.
//
// Identity and order. Every view map, set and comparison uses the store
// identity of a channel, `stable_hash_provider::hash(channel)`, and of a
// group, its channel keys in group order (FR-2). A group with two or more
// channels must be non-decreasing by channel key, so it may repeat a
// channel (FR-1'). The sorted list is the only canonical order of a channel
// multiset, so one multiset has one hot-store key. The check runs before any
// hot-store access, so an aborted transaction leaves no entry under a
// permuted key.
//
// Commit checks (FR-7'). Each operation checks only the entries it changes,
// taken from its staged effects, in every build profile. Before any effect,
// every record and continuation that it removes must sit where the staged
// view held it. After its effects, every staged change must have its event.
//
// Reads. A transaction reads through the hot store of its host (`TxnStore`)
// in play, replay and reporting. Each read gives the value that the host
// reads, and a value that the store does not hold is read at the history
// root.
//
// Charges. A space operation charges what its host operation charges. The
// interpreter charges the issue and the result of each operation through
// `SpaceOpCharges`. In play, the host charges the search work of each
// operation after it logs the event, as `RSpace` does.
//
// Rigged replay. A job finds its first row in the rigged log
// (`SpaceTxn::check_ready`). Each staged operation then takes the next row of
// the projection of the log on the lock keys of the transaction, and the
// commit uses each row once.
//
// Module layout:
//   space_store_handle.rs          — public API, staged view, staging rules,
//                                    commit loop, event correlation, sweep
//   rspace/space_play.rs           — `SpaceTxnHost` for `RSpace` (play)
//   replay_rspace/space_replay.rs  — `SpaceTxnHost` for `ReplayRSpace` and
//                                    `ReportingRspace` (replay, reporting)

use std::any::Any;
use std::borrow::Borrow;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::{self, Debug};
use std::hash::Hash;
use std::sync::{Arc, Mutex, Weak};
use std::thread::ThreadId;

use async_trait::async_trait;
use serde::Serialize;

use crate::rspace::errors::RSpaceError;
use crate::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use crate::rspace::hashing::stable_hash_provider::{hash, hash_from_hashes};
use crate::rspace::history::history_reader::HistoryReader;
use crate::rspace::hot_store::HotStore;
use crate::rspace::internal::{ConsumeCandidate, Datum, Install, WaitingContinuation};
use crate::rspace::r#match::Match;
use crate::rspace::operation_context::{self, CausalPath, OperationOrder};
use crate::rspace::rspace_interface::{ContResult, MaybeConsumeResult, RSpaceResult};
use crate::rspace::search_charge::{GuardSize, ReceiveNote, SearchWork, TermOperations};
use crate::rspace::striped_locks::{self, ChannelLockGuard};
use crate::rspace::trace::event::{COMM, Consume, Event, IOEvent, Produce};

/// The outcome of a recorded row: the operation was stored, or it fired the
/// COMM at the log position `comm_at`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum RowOutcome {
    Stored,
    Matched { comm: COMM, comm_at: usize },
}

/// A recorded row of rigged replay: the log position `at` of the IO event of
/// one operation, and the outcome of that operation.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RecordedRow {
    pub(crate) at: usize,
    pub(crate) outcome: RowOutcome,
}

impl RecordedRow {
    /// The last log position of the row: the COMM of a matched row, and the
    /// IO event of a stored row.
    pub(crate) fn last(&self) -> usize {
        match &self.outcome {
            RowOutcome::Stored => self.at,
            RowOutcome::Matched { comm_at, .. } => *comm_at,
        }
    }
}

/// Execution mode of a [`SpaceTxnHost`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpaceMode {
    /// Play: staging picks freely, and the commit logs new events.
    Play,
    /// Rigged replay: each staged operation follows its recorded row in the
    /// rigged log, and the commit uses each row once.
    Replay,
    /// Rigged replay for a block report. It follows the rows as `Replay` does.
    Reporting,
}

impl SpaceMode {
    /// True in the modes that follow the rigged log.
    pub fn is_rigged(&self) -> bool {
        match self {
            SpaceMode::Play => false,
            SpaceMode::Replay | SpaceMode::Reporting => true,
        }
    }
}

/// The candidate identities of a replay job: the event hash of its anchor,
/// the event hash of its declared own operation, or both. The first row of
/// the job is the earliest unused log position with one of these hashes.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct JobKey {
    pub anchor: Option<Blake2b256Hash>,
    pub declared: Option<Blake2b256Hash>,
}

impl JobKey {
    /// The candidate hashes of the job.
    pub fn hashes(&self) -> impl Iterator<Item = &Blake2b256Hash> {
        self.anchor.iter().chain(self.declared.iter())
    }
}

/// A replay job that has not finished. A parked job waits until the log
/// positions below its first row are used on each channel of `missing`. A
/// dormant job has no candidate row in the log. A cut job ended its record
/// before its last operation. `check_replay_data` reports every ticket that is
/// left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplayTicket {
    pub(crate) job: JobKey,
    /// The log position of the first row of the job, or None for a dormant
    /// job.
    pub(crate) position: Option<usize>,
    /// Each channel hash with the count of its log positions below
    /// `position`, all of which must be used first. Empty for a dormant or
    /// a cut job.
    pub(crate) missing: Vec<(Blake2b256Hash, usize)>,
}

impl ReplayTicket {
    /// The ticket of a job without a candidate row.
    pub(crate) fn dormant(job: JobKey) -> Self {
        Self {
            job,
            position: None,
            missing: Vec::new(),
        }
    }

    /// The candidate identities of the job.
    pub fn job(&self) -> &JobKey { &self.job }
}

/// The step that a commit runs when the predecessors of a parked job are
/// used. The commit runs it after it releases its lock stripes.
pub type ReplayWaker = Box<dyn FnOnce() + Send>;

/// What [`SpaceStoreHandle::park`] did with a ticket.
pub enum ParkOutcome {
    /// The waker waits in the order state, and a later commit runs it.
    Parked,
    /// Every missing position was used before the park. The waker comes
    /// back, and the job tries again now.
    Retry(ReplayWaker),
}

impl fmt::Debug for ParkOutcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParkOutcome::Parked => write!(f, "Parked"),
            ParkOutcome::Retry(_) => write!(f, "Retry"),
        }
    }
}

/// Typed failure of a space transaction. Host errors pass through unchanged
/// in [`SpaceTxnError::Host`].
#[derive(Clone, Debug, PartialEq)]
pub enum SpaceTxnError {
    /// Host or charge error, unchanged (`OutOfPhlogistons`, ...).
    Host(RSpaceError),
    /// Empty channels, arity mismatch, empty lock keys, or a bad incoming
    /// candidate.
    InvalidOperation(&'static str),
    /// Peeks that are neither empty nor `{0..binds-1}`.
    MixedArrowJoin { binds: usize, peeks: BTreeSet<i32> },
    /// A candidate or continuation is absent from the staged view.
    NotInView(&'static str),
    /// The channel carries an installed (system-process) continuation or join.
    InstalledChannel,
    /// The hot store was replaced between `begin` and `commit`.
    StoreSwapped,
    /// In rigged replay, the COMM of a fire differs from the COMM of its
    /// recorded row. The operations before the fire stay applied (decision
    /// 36).
    ReplayDivergence(Box<COMM>),
    /// In rigged replay, the IO event of the operation `op` differs from the
    /// log event of its recorded row, or that row is already used.
    RowDivergence { op: usize },
    /// A commit-time recomputation differs from staging (a substrate defect).
    Inconsistent(&'static str),
    /// A store change of operation `op` lacks its event.
    EventCoverage { op: usize, rule: &'static str },
    /// A join group mixes swept and kept channels.
    SweepCrossesDurable,
    /// A swept channel or group is present at the history root.
    SweepTouchesPersisted,
    /// The transaction was used after `commit`.
    Finished,
    /// A channel group is not sorted (non-decreasing) by channel hash.
    NonCanonicalChannelOrder,
    /// The channel key is not one of the keys of phase B
    /// ([`SpaceTxn::lock_phase_b`]). Before phase B, every channel is
    /// unlocked.
    UnlockedChannel,
    /// A transaction already committed under the current parent operation
    /// order.
    ParentOrderReused,
    /// A produce counter would exceed `i32::MAX`.
    CounterOverflow,
    /// The current task already holds an open transaction of this handle.
    NestedTransaction,
    /// In rigged replay, the job is not ready. Its predecessors are not
    /// used, or the log has no candidate row of it. The transaction applied
    /// nothing. The job parks its ticket ([`SpaceStoreHandle::park`]).
    NotReady(Box<ReplayTicket>),
    /// In rigged replay, a stage call found no matching row of its operation.
    /// The call stages nothing, and the staging ends.
    RecordEnded,
    /// In rigged replay, the record of the job ended before its last
    /// operation. The commit applied the rows before that operation and left
    /// a ticket of the job, which `check_replay_data` reports. The job ends
    /// without an error.
    RecordCut,
}

impl fmt::Display for SpaceTxnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SpaceTxnError::Host(error) => write!(f, "{}", error),
            SpaceTxnError::InvalidOperation(reason) => {
                write!(f, "Invalid space operation: {}", reason)
            }
            SpaceTxnError::MixedArrowJoin { binds, peeks } => {
                write!(f, "Mixed arrow join: {} binds with peeks {:?}", binds, peeks)
            }
            SpaceTxnError::NotInView(what) => write!(f, "Not in the staged view: {}", what),
            SpaceTxnError::InstalledChannel => {
                write!(f, "The channel carries an installed continuation or join")
            }
            SpaceTxnError::StoreSwapped => {
                write!(f, "The hot store was replaced while the space transaction was open")
            }
            SpaceTxnError::ReplayDivergence(comm) => {
                write!(f, "Replay divergence: COMM {:?} differs from its recorded row", comm)
            }
            SpaceTxnError::RowDivergence { op } => {
                write!(f, "Replay divergence: space operation {} differs from its recorded row", op)
            }
            SpaceTxnError::Inconsistent(what) => {
                write!(f, "Space transaction inconsistency: {}", what)
            }
            SpaceTxnError::EventCoverage { op, rule } => {
                write!(f, "Event correlation failed for space operation {}: {}", op, rule)
            }
            SpaceTxnError::SweepCrossesDurable => {
                write!(f, "The volatile sweep crosses a durable join group")
            }
            SpaceTxnError::SweepTouchesPersisted => {
                write!(f, "The volatile sweep touches state persisted at the history root")
            }
            SpaceTxnError::Finished => write!(f, "The space transaction is finished"),
            SpaceTxnError::NonCanonicalChannelOrder => {
                write!(f, "A channel group is not sorted by channel hash")
            }
            SpaceTxnError::UnlockedChannel => {
                write!(f, "The space transaction does not hold the lock of a touched channel")
            }
            SpaceTxnError::ParentOrderReused => {
                write!(f, "A space transaction already committed under this operation order")
            }
            SpaceTxnError::CounterOverflow => write!(f, "A produce counter overflows"),
            SpaceTxnError::NestedTransaction => {
                write!(f, "The current task already holds an open space transaction")
            }
            SpaceTxnError::NotReady(ticket) => match ticket.position {
                Some(position) => write!(
                    f,
                    "The space job at log position {position} waits for {} channels",
                    ticket.missing.len()
                ),
                None => write!(f, "The rigged log holds no row of the space job"),
            },
            SpaceTxnError::RecordEnded => {
                write!(f, "The recorded rows of the space transaction end before this operation")
            }
            SpaceTxnError::RecordCut => {
                write!(f, "The record of the space job ended before its last operation")
            }
        }
    }
}

impl From<RSpaceError> for SpaceTxnError {
    fn from(e: RSpaceError) -> Self { Self::Host(e) }
}

impl From<SpaceTxnError> for RSpaceError {
    fn from(e: SpaceTxnError) -> Self {
        match e {
            SpaceTxnError::Host(e) => e,
            o => RSpaceError::InterpreterError(o.to_string()),
        }
    }
}

/// Outcome of a space produce, decided by the space agent.
#[derive(Clone, Debug)]
pub enum ProduceOutcome<C, P: Clone, A: Clone, K: Clone> {
    /// Store the datum (host produce without a match).
    Store,
    /// Fire `continuation` on `channels`. `data[i]` binds `channels[i]`, and
    /// exactly one candidate is the incoming datum (`datum_index == -1`).
    /// A persistent incoming datum can be two or more candidates, each on the
    /// channel of the produce (CR-11).
    /// The fire never stores the incoming datum. When `continuation` peeks
    /// and is not persistent, the agent offers a non-persistent incoming
    /// datum again as the next produce of the transaction, with the same
    /// identity: the host re-produce. A persistent `continuation` stays in
    /// place, so the agent re-issues the datum in a new transaction instead.
    Fire {
        channels: Vec<C>,
        continuation: WaitingContinuation<P, K>,
        data: Vec<ConsumeCandidate<C, A>>,
    },
}

/// Outcome of a space consume, decided by the space agent.
#[derive(Clone, Debug)]
pub enum ConsumeOutcome<C, A: Clone> {
    /// Park the continuation (host consume without a match).
    Park,
    /// Fire with stored records; `data[i]` binds `channels[i]`.
    Fire { data: Vec<ConsumeCandidate<C, A>> },
}

/// A host-equivalent produce with its outcome.
pub struct SpaceProduce<C, P: Clone, A: Clone, K: Clone> {
    pub channel: C,
    pub data: A,
    pub persist: bool,
    pub outcome: ProduceOutcome<C, P, A, K>,
    /// True when the operation is its job's own, so its source is unique to
    /// the job. The random state of its record is the random state of the job
    /// or a purpose derivation of it. A transaction with a footprint key
    /// commits only when its first operation is its own
    /// ([`SpaceTxn::set_footprint_key`]).
    pub own: bool,
}

/// A host-equivalent consume with its outcome. `channels` is a canonical
/// group: non-decreasing by channel hash. A repeated channel binds one record
/// per occurrence.
pub struct SpaceConsume<C, P: Clone, A: Clone, K: Clone> {
    pub channels: Vec<C>,
    pub patterns: Vec<P>,
    pub continuation: K,
    pub persist: bool,
    pub peeks: BTreeSet<i32>,
    pub outcome: ConsumeOutcome<C, A>,
    /// True when the operation is its job's own, so its source is unique to
    /// the job. The random state of its continuation is the random state of
    /// the job or a purpose derivation of it ([`SpaceProduce::own`]).
    pub own: bool,
}

/// Identity of a staged operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpSource {
    Produce(Produce),
    Consume(Consume),
}

impl OpSource {
    /// The event hash of the operation.
    pub fn hash(&self) -> &Blake2b256Hash {
        match self {
            OpSource::Produce(produce) => &produce.hash,
            OpSource::Consume(consume) => &consume.hash,
        }
    }
}

/// A borrowed identity of an operation: its source produce or consume.
#[derive(Clone, Copy, Debug)]
pub enum RSpaceOperationSource<'a> {
    Produce(&'a Produce),
    Consume(&'a Consume),
}

/// Result of staging: the operation's position, identity, and staged COMM.
#[derive(Clone, Debug)]
pub struct StagedOp {
    pub index: usize,
    pub source: OpSource,
    pub comm: Option<COMM>,
}

/// Result of one committed operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpaceOpReceipt<C, P, A, K> {
    Stored {
        produce: Produce,
    },
    Parked {
        consume: Consume,
    },
    /// `produce` is the produce side of a produce-triggered fire: its own
    /// source in play, and the copy recorded in the COMM in replay.
    Fired {
        comm: COMM,
        continuation: ContResult<C, P, K>,
        results: Vec<RSpaceResult<C, A>>,
        produce: Option<Produce>,
    },
}

/// Results of a committed transaction, in staging order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpaceTxnReceipt<C, P, A, K> {
    pub ops: Vec<SpaceOpReceipt<C, P, A, K>>,
}

/// The terms of one staged operation, as the charges of its host operation
/// read them.
pub enum SpaceOpView<'a, C, P, A, K> {
    Produce {
        source: &'a Produce,
        channel: &'a C,
        data: &'a A,
        persist: bool,
    },
    Consume {
        source: &'a Consume,
        channels: &'a [C],
        patterns: &'a [P],
        continuation: &'a K,
        persist: bool,
        peeks: &'a BTreeSet<i32>,
    },
}

/// The charges of the host operation of each staged operation. The commit
/// calls `issue` before an operation logs its event, and `result` after the
/// operation applied. The commit calls `issue` for every operation. The
/// implementation skips an issue that the job charged before its
/// transaction. An error stops the commit, and the operations before it stay
/// applied, as for a host operation. A transaction without charges charges
/// nothing, and its commit computes no search work.
pub trait SpaceOpCharges<C, P, A, K>: Send {
    fn issue(&mut self, index: usize, op: SpaceOpView<'_, C, P, A, K>)
    -> Result<(), SpaceTxnError>;

    fn result(
        &mut self,
        index: usize,
        op: SpaceOpView<'_, C, P, A, K>,
        receipt: &SpaceOpReceipt<C, P, A, K>,
    ) -> Result<(), SpaceTxnError>;

    /// True when the transaction pays for its searches. Only then does the
    /// play commit compute the search works of its operations (C1.5,
    /// decision D29). Legacy replay prices the searches of play from its log
    /// only when searches are not free. Its walk can fail where a host search
    /// cannot, so a transaction with free searches must not run it.
    fn prices_searches(&self) -> bool;
}

/// A COMM that a transaction staged, with the parts that the meter hold of
/// `ca-canary` reads (cost mapping C1.2).
pub struct StagedComm<'a, A, K> {
    /// The index of the staged operation whose fire stages the COMM.
    pub index: usize,
    /// The continuation that fires.
    pub continuation: &'a K,
    /// The records that the fire matched, as the store held them, in the
    /// order of the candidates of the fire.
    pub removed: Vec<&'a A>,
    /// The number of channels of the continuation.
    pub channels: usize,
    /// The staged COMM.
    pub comm: &'a COMM,
}

/// Counts of [`SpaceTxnHost::sweep_volatile`]: the distinct swept channels and
/// the removed data records.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SweepReport {
    pub channels: usize,
    pub data: usize,
    // Turned off by the base change to ca-canary (owner ruling B10, the
    // data-only sweep): the sweep removes no waiting continuation and no join
    // entry, so it counts none.
    // pub continuations: usize,
    // pub joins: usize,
}

/// The source hash of a candidate: the hash of the source produce of a
/// record, or of the source consume of a waiting continuation.
pub(crate) trait CandidateSource {
    fn source_hash(&self) -> &Blake2b256Hash;
}

impl<A: Clone> CandidateSource for Datum<A> {
    fn source_hash(&self) -> &Blake2b256Hash { &self.source.hash }
}

impl<P: Clone, K: Clone> CandidateSource for WaitingContinuation<P, K> {
    fn source_hash(&self) -> &Blake2b256Hash { &self.source.hash }
}

impl<T: CandidateSource + ?Sized> CandidateSource for &T {
    fn source_hash(&self) -> &Blake2b256Hash { (**self).source_hash() }
}

/// The digest that settles a tie of source hashes: Blake2b-256 of the
/// bincode encoding of the candidate.
fn candidate_digest<D: Serialize>(value: &D) -> Blake2b256Hash {
    Blake2b256Hash::new(&bincode::serialize(value).unwrap_or_default())
}

/// The canonical order of the candidates `entries` (DR-75, decision 41): by
/// source hash, then by index. Inside a run of two or more equal source
/// hashes, the order is by digest ([`candidate_digest`]), then by index. Only
/// a member of such a run computes its digest. The result holds the indices
/// of `entries` in that order.
fn canonical_view_order<T: CandidateSource + Serialize>(entries: &[T]) -> Vec<usize> {
    let mut order = Vec::<usize>::with_capacity(entries.len());
    order.extend(0..entries.len());
    if entries.len() <= 1 {
        return order;
    }
    order.sort_unstable_by(|&left, &right| {
        entries[left]
            .source_hash()
            .cmp(entries[right].source_hash())
            .then_with(|| left.cmp(&right))
    });
    let mut start = 0;
    while start < order.len() {
        let mut end = start + 1;
        while end < order.len() &&
            entries[order[end - 1]].source_hash() == entries[order[end]].source_hash()
        {
            end += 1;
        }
        if end - start >= 2 {
            let mut run = Vec::<(Blake2b256Hash, usize)>::with_capacity(end - start);
            run.extend(
                order[start..end]
                    .iter()
                    .map(|&index| (candidate_digest(&entries[index]), index)),
            );
            run.sort_unstable();
            for (slot, (_, index)) in order[start..end].iter_mut().zip(run) {
                *slot = index;
            }
        }
        start = end;
    }
    order
}

/// The canonical order of the stored records `data` of one collection
/// (DR-75, decision 41): by the hash of the source produce of each record,
/// then by its full digest inside a run of equal source hashes, then by its
/// index. It returns the indices of `data` in that order. The records are
/// ordered as borrowed views, and the agent copies only the records that it
/// binds. A list that the staged view shares with the store (decision 163)
/// orders as the list of its records.
pub fn canonical_data_order<A, W>(data: &[W]) -> Vec<usize>
where
    A: Clone + Serialize,
    W: Borrow<Datum<A>>,
{
    let mut views = Vec::<&Datum<A>>::with_capacity(data.len());
    views.extend(data.iter().map(Borrow::borrow));
    canonical_view_order(&views)
}

/// [`canonical_data_order`] of the stored records `data` and one record `extra`
/// that is not stored: the indices of their union in the canonical order of
/// DR-75, where `extra` has the index `data.len()`. A VectorDB offer ranks its
/// datum among the stored records with it, so the list of a list-mode waiter
/// that the datum completes has the order of the records once the datum is
/// stored (P6, design v3 4.5).
pub fn canonical_data_order_with<A, W>(data: &[W], extra: &Datum<A>) -> Vec<usize>
where
    A: Clone + Serialize,
    W: Borrow<Datum<A>>,
{
    let mut views = Vec::<&Datum<A>>::with_capacity(data.len() + 1);
    views.extend(data.iter().map(Borrow::borrow));
    views.push(extra);
    canonical_view_order(&views)
}

/// [`canonical_data_order`] for the waiting continuations of one collection:
/// by the hash of the source consume of each continuation, then by its
/// digest, then by its index.
pub fn canonical_continuation_order<P, K, W>(waiters: &[W]) -> Vec<usize>
where
    P: Clone + Serialize,
    K: Clone + Serialize,
    W: Borrow<WaitingContinuation<P, K>>,
{
    let mut views = Vec::<&WaitingContinuation<P, K>>::with_capacity(waiters.len());
    views.extend(waiters.iter().map(Borrow::borrow));
    canonical_view_order(&views)
}

/// Candidate that binds the stored record `stored` (at `view_index` in the
/// staged view) with the matcher result `matched`. The candidate keeps the
/// size of the stored record, as the host matcher does.
pub fn bind_candidate<C, A: Clone>(
    channel: C,
    stored: &Datum<A>,
    matched: A,
    view_index: i32,
) -> ConsumeCandidate<C, A> {
    ConsumeCandidate {
        channel,
        datum: Datum {
            a: matched,
            persist: stored.persist,
            source: stored.source.clone(),
            size: stored.size,
        },
        removed_datum: stored.a.clone().into(),
        datum_index: view_index,
    }
}

/// Candidate that binds the incoming datum of a produce-triggered fire. The
/// staging of the produce sets the size of the candidate to the size of the
/// incoming datum, which the matcher of the host measures.
pub fn incoming_candidate<C, A: Clone>(
    channel: C,
    source: Produce,
    data: A,
    persist: bool,
    matched: A,
) -> ConsumeCandidate<C, A> {
    ConsumeCandidate {
        channel,
        datum: Datum {
            a: matched,
            persist,
            source,
            size: 0,
        },
        removed_datum: data.into(),
        datum_index: -1,
    }
}

/// Path tag of a sub-order. `ReductionContext` uses 0 (operation) and 1
/// (split).
pub const SUB_OPERATION_TAG: u64 = 2;

/// Order of operation `index` of a transaction committed under `parent`:
/// `parent.path ++ [(index, SUB_OPERATION_TAG)]`.
pub fn sub_order(parent: &OperationOrder, index: usize) -> OperationOrder {
    let mut path = parent.path.clone();
    path.push_back((index as u64, SUB_OPERATION_TAG));
    OperationOrder {
        session: parent.session,
        path,
    }
}

/// An open transaction as returned by [`SpaceTxnHost::begin`].
pub type BoxedSpaceTxn<C, P, A, K> = Box<dyn SpaceTxn<C, P, A, K> + Send>;

/// Implemented for `RSpace` (space_play.rs), and for `ReplayRSpace` and
/// `ReportingRspace` (space_replay.rs). The runtime builds its space handle
/// from this trait. ISpace is unchanged.
#[async_trait]
pub trait SpaceTxnHost<C, P, A, K>: Send + Sync
where
    C: Clone + Send + Sync + 'static,
    P: Clone + Send + Sync + 'static,
    A: Clone + Send + Sync + 'static,
    K: Clone + Send + Sync + 'static,
{
    /// Play, replay or reporting.
    fn mode(&self) -> SpaceMode;

    /// The host's own injected matcher.
    fn matcher(&self) -> Arc<Box<dyn Match<P, A, K>>>;

    /// Takes the striped consume locks of `lock_keys` (both phases, the host
    /// order) and opens a transaction over the current hot store. Only
    /// [`SpaceStoreHandle::begin`] can supply `registration`.
    ///
    /// Changed by decision 94: the default body takes phase A
    /// ([`SpaceTxnHost::begin_phase_a`]) and then phase B over the same keys
    /// ([`SpaceTxn::lock_phase_b`]). It is the lock sequence of the host
    /// consume.
    async fn begin(
        &self,
        lock_keys: &[C],
        registration: TxnRegistration,
    ) -> Result<BoxedSpaceTxn<C, P, A, K>, SpaceTxnError> {
        let mut txn = self.begin_phase_a(lock_keys, registration).await?;
        txn.lock_phase_b(&[]).await?;
        Ok(txn)
    }

    /// Added by decision 94: takes the phase A stripes of `lock_keys` in one
    /// sorted call and opens a transaction over the current hot store. The
    /// transaction covers no channel until [`SpaceTxn::lock_phase_b`] takes
    /// phase B (`JoinScopeLock.tla`). Only [`SpaceStoreHandle`] can supply
    /// `registration`.
    async fn begin_phase_a(
        &self,
        lock_keys: &[C],
        registration: TxnRegistration,
    ) -> Result<BoxedSpaceTxn<C, P, A, K>, SpaceTxnError>;

    /// Number of data records in `channel`'s leaf at the history root (outer
    /// frame).
    fn root_leaf_record_count(&self, channel: &C) -> Result<u64, SpaceTxnError>;

    /// Removes the data of `channels`. Their waiting continuations and join
    /// entries stay, as in the data-only sweep of ca-canary (owner ruling
    /// B10). It emits no events and charges nothing. Only
    /// [`SpaceStoreHandle::sweep_volatile`] can supply `registration`.
    async fn sweep_volatile(
        &self,
        channels: &[C],
        registration: &TxnRegistration,
    ) -> Result<SweepReport, SpaceTxnError>;

    /// Parks the ticket of a replay job that is not ready, with the waker
    /// that resumes the job (PARK of the replay design). Under the lock of
    /// the order state, the park drops each missing channel whose positions
    /// are now used. With no channel left, the waker comes back in `Retry`.
    /// Only the rigged replay hosts park, so the default fails.
    fn park(
        &self,
        ticket: Box<ReplayTicket>,
        waker: ReplayWaker,
    ) -> Result<ParkOutcome, SpaceTxnError> {
        drop((ticket, waker));
        Err(SpaceTxnError::InvalidOperation("only rigged replay parks a space job"))
    }
}

// The execution context that holds an open transaction: the tokio task, or
// the thread for code that `block_on` drives (it has no task id and cannot
// move to another thread).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum TxnContext {
    Task(tokio::task::Id),
    Thread(ThreadId),
}

impl TxnContext {
    fn current() -> Self {
        match tokio::task::try_id() {
            Some(id) => TxnContext::Task(id),
            None => TxnContext::Thread(std::thread::current().id()),
        }
    }
}

// The hot store that a commit ran against, without its type and without
// keeping it alive. The weak reference keeps the allocation, so a later store
// cannot reuse its address while the tracker records it.
type StoreIdentity = Weak<dyn Any + Send + Sync>;

// Parent orders committed in the current root evaluation (FR-5'). The set
// resets when `SpaceStoreHandle::begin_evaluation_scope` starts a root
// evaluation, when a commit runs against another hot store than the recorded
// one (a reset or a revert replaced it), and when a commit arrives with
// another session. So it holds at most the parents of one evaluation.
#[derive(Default)]
struct CommittedParents {
    session: Option<[u8; 32]>,
    store: Option<StoreIdentity>,
    paths: BTreeSet<CausalPath>,
}

impl CommittedParents {
    fn reset(&mut self) {
        self.session = None;
        self.store = None;
        self.paths.clear();
    }

    fn admit(
        &mut self,
        parent: &OperationOrder,
        store: StoreIdentity,
    ) -> Result<(), SpaceTxnError> {
        let same_store = self
            .store
            .as_ref()
            .is_some_and(|recorded| Weak::ptr_eq(recorded, &store));
        if !same_store || self.session != Some(parent.session) {
            self.session = Some(parent.session);
            self.store = Some(store);
            self.paths.clear();
        }
        match self.paths.insert(parent.path.clone()) {
            true => Ok(()),
            false => Err(SpaceTxnError::ParentOrderReused),
        }
    }
}

// State that a handle shares with its clones: the contexts with an open
// transaction or a running sweep (FR-9, FR-9') and the committed parent
// orders (FR-5'). A handle owns it, so no host struct changes.
#[derive(Default)]
struct HandleState {
    open: Mutex<HashSet<TxnContext>>,
    parents: Mutex<CommittedParents>,
}

/// Registration of an open transaction or a running sweep with its
/// [`SpaceStoreHandle`]. Only the handle creates one, so every transaction
/// and every sweep goes through a handle: the handle refuses a nested `begin`
/// or sweep in one task and admits one commit per parent operation order.
/// The registration ends when the transaction commits, fails closed, or is
/// dropped, and when the sweep returns.
pub struct TxnRegistration {
    state: Arc<HandleState>,
    context: TxnContext,
}

impl TxnRegistration {
    fn register(state: &Arc<HandleState>) -> Result<Self, SpaceTxnError> {
        let context = TxnContext::current();
        let inserted = state
            .open
            .lock()
            .expect("open transactions lock")
            .insert(context);
        match inserted {
            true => Ok(Self {
                state: Arc::clone(state),
                context,
            }),
            false => Err(SpaceTxnError::NestedTransaction),
        }
    }

    fn admit_parent<S: Any + Send + Sync>(
        &self,
        parent: &OperationOrder,
        store: &Arc<S>,
    ) -> Result<(), SpaceTxnError> {
        let weak = Arc::downgrade(store);
        let store: StoreIdentity = weak;
        self.state
            .parents
            .lock()
            .expect("committed parents lock")
            .admit(parent, store)
    }
}

impl Drop for TxnRegistration {
    fn drop(&mut self) {
        self.state
            .open
            .lock()
            .expect("open transactions lock")
            .remove(&self.context);
    }
}

/// Type-erased, cheaply clonable handle the runtime stores. Captured from the
/// concrete host before the DeterministicRSpace wrap; host clones share all
/// state (every host field is an Arc). Clones of one handle share the
/// nested-transaction set and the committed parent orders, so a host has one
/// handle.
pub struct SpaceStoreHandle<C, P, A, K>
where
    C: Clone + Send + Sync + 'static,
    P: Clone + Send + Sync + 'static,
    A: Clone + Send + Sync + 'static,
    K: Clone + Send + Sync + 'static,
{
    host: Arc<dyn SpaceTxnHost<C, P, A, K>>,
    state: Arc<HandleState>,
}

impl<C, P, A, K> Clone for SpaceStoreHandle<C, P, A, K>
where
    C: Clone + Send + Sync + 'static,
    P: Clone + Send + Sync + 'static,
    A: Clone + Send + Sync + 'static,
    K: Clone + Send + Sync + 'static,
{
    fn clone(&self) -> Self {
        Self {
            host: Arc::clone(&self.host),
            state: Arc::clone(&self.state),
        }
    }
}

impl<C, P, A, K> SpaceStoreHandle<C, P, A, K>
where
    C: Clone + Send + Sync + 'static,
    P: Clone + Send + Sync + 'static,
    A: Clone + Send + Sync + 'static,
    K: Clone + Send + Sync + 'static,
{
    /// Wraps a concrete host (`RSpace`, `ReplayRSpace` or `ReportingRspace`).
    pub fn new<H: SpaceTxnHost<C, P, A, K> + 'static>(host: H) -> Self {
        Self {
            host: Arc::new(host),
            state: Arc::new(HandleState::default()),
        }
    }

    /// See [`SpaceTxnHost::mode`].
    pub fn mode(&self) -> SpaceMode { self.host.mode() }

    /// See [`SpaceTxnHost::matcher`].
    pub fn matcher(&self) -> Arc<Box<dyn Match<P, A, K>>> { self.host.matcher() }

    /// See [`SpaceTxnHost::begin`]. Fails with `NestedTransaction`, before
    /// it takes any lock, when the current task already holds an open
    /// transaction of this handle.
    pub async fn begin(&self, lock_keys: &[C]) -> Result<BoxedSpaceTxn<C, P, A, K>, SpaceTxnError> {
        let registration = TxnRegistration::register(&self.state)?;
        self.host.begin(lock_keys, registration).await
    }

    /// Added by decision 94: see [`SpaceTxnHost::begin_phase_a`]. Fails with
    /// `NestedTransaction`, before it takes any lock, when the current task
    /// already holds an open transaction of this handle.
    pub async fn begin_phase_a(
        &self,
        lock_keys: &[C],
    ) -> Result<BoxedSpaceTxn<C, P, A, K>, SpaceTxnError> {
        let registration = TxnRegistration::register(&self.state)?;
        self.host.begin_phase_a(lock_keys, registration).await
    }

    /// Starts a root evaluation: the parent orders committed before it no
    /// longer count, so a deploy that is evaluated again (after a revert, or
    /// in a later block) commits under the same parent orders. Call it at the
    /// entry of every root evaluation, in play and in replay.
    pub fn begin_evaluation_scope(&self) {
        self.state
            .parents
            .lock()
            .expect("committed parents lock")
            .reset();
    }

    /// See [`SpaceTxnHost::root_leaf_record_count`].
    pub fn root_leaf_record_count(&self, channel: &C) -> Result<u64, SpaceTxnError> {
        self.host.root_leaf_record_count(channel)
    }

    /// See [`SpaceTxnHost::sweep_volatile`]. Fails with `NestedTransaction`,
    /// before it takes any lock, when the current task holds an open
    /// transaction of this handle.
    pub async fn sweep_volatile(&self, channels: &[C]) -> Result<SweepReport, SpaceTxnError> {
        let registration = TxnRegistration::register(&self.state)?;
        self.host.sweep_volatile(channels, &registration).await
    }

    /// See [`SpaceTxnHost::park`]. Fails with `NestedTransaction`, before it
    /// parks, when the current task holds an open transaction of this handle,
    /// so no job parks while it holds stripes.
    pub fn park(
        &self,
        ticket: Box<ReplayTicket>,
        waker: ReplayWaker,
    ) -> Result<ParkOutcome, SpaceTxnError> {
        drop(TxnRegistration::register(&self.state)?);
        self.host.park(ticket, waker)
    }
}

/// An open transaction. Reads see the hot store plus the effects staged so
/// far; the first touch of a key reads through history like a host read.
/// Every group (the channels of a continuation key or of a join) must be
/// sorted (non-decreasing) by channel hash.
#[async_trait]
pub trait SpaceTxn<C, P, A, K>: Send
where
    C: Clone + Send + Sync,
    P: Clone + Send + Sync,
    A: Clone + Send + Sync,
    K: Clone + Send + Sync,
{
    /// The mode of the host that opened the transaction.
    fn mode(&self) -> SpaceMode;

    /// Data at `channel` in the staged view, as the records that the view
    /// shares with the store (decision 163).
    fn data(&mut self, channel: &C) -> Result<&[Arc<Datum<A>>], SpaceTxnError>;

    /// Waiting continuations keyed by the canonical group `channels` in the
    /// staged view, as the continuations that the view shares with the store.
    fn continuations(
        &mut self,
        channels: &[C],
    ) -> Result<&[Arc<WaitingContinuation<P, K>>], SpaceTxnError>;

    /// Join groups of `channel` in the staged view; each must be canonical.
    fn joins(&mut self, channel: &C) -> Result<&[Vec<C>], SpaceTxnError>;

    /// Host produce counters plus the increments staged so far.
    fn produce_counters(
        &mut self,
        produces: &[Produce],
    ) -> Result<BTreeMap<Produce, i32>, SpaceTxnError>;

    /// The COMMs of the recorded row of `source` at the cursor, in rigged
    /// replay (rules CR-4 and CR-5). A stored row gives no COMM, and a
    /// matched row gives its COMM. No row, and play, give `None`. After a
    /// stored leading anchor the record holds no later row, so every
    /// operation gives no COMM (rules R5, R6 and R7). The call never answers
    /// `RecordEnded`, and the next stage call of `source` takes the row.
    fn recorded_comms(&mut self, source: RSpaceOperationSource<'_>) -> Option<Vec<COMM>>;

    /// Replay admission of `datum` for `comm` over the staged counters;
    /// always `true` in play. `incoming` is `true` when `datum.source` is
    /// the source of the produce being matched. In rigged replay the COMM
    /// must name the source of the record. A persistent record is admitted.
    /// For another record, the repetition that the COMM records must equal
    /// the staged counter of its source, plus one when `incoming` holds.
    fn admits(
        &mut self,
        comm: &COMM,
        datum: &Datum<A>,
        incoming: bool,
    ) -> Result<bool, SpaceTxnError>;

    /// Validates and stages a produce. Nothing touches the host before commit.
    fn produce(&mut self, op: SpaceProduce<C, P, A, K>) -> Result<StagedOp, SpaceTxnError>;

    /// Validates and stages a consume. Nothing touches the host before commit.
    fn consume(&mut self, op: SpaceConsume<C, P, A, K>) -> Result<StagedOp, SpaceTxnError>;

    /// Added by decision 94: takes phase B over the own lock keys and the
    /// keys `scope_keys` of a join scope, in one sorted call
    /// (`JoinScopeLock.tla`). The transaction then covers exactly these keys.
    /// It stages nothing before this call, and a second call fails with
    /// `InvalidOperation`.
    async fn lock_phase_b(&mut self, scope_keys: &[C]) -> Result<(), SpaceTxnError>;

    /// Added by decision 92: sets the footprint key `key` of a space
    /// transaction, `S(sid)`, which must be one of the own lock keys. The
    /// commit then requires that the first operation is its job's own: the
    /// leading anchor, or the declared operation. A second call fails with
    /// `InvalidOperation`.
    fn set_footprint_key(&mut self, key: C) -> Result<(), SpaceTxnError>;

    /// Declares the own first operation `source` of the job (rule R0 of the
    /// replay design). The first row of the job is then its anchor or this
    /// operation, and the commit accepts a first operation equal to
    /// `source`. The call must come before the staging reads a channel other
    /// than `config`, the channel of the config record. A later call, or a
    /// second declaration, fails with `InvalidOperation`. The declaration
    /// survives `discard_staged`.
    fn declare_own(&mut self, source: OpSource, config: &C) -> Result<(), SpaceTxnError>;

    /// CHECK-READY of the replay design, after phase B. In rigged replay it
    /// locates the first row of the job: the earliest unused log position of
    /// the anchor `anchor` or of the declared operation. The job is ready
    /// when every log position below that row is used on each channel that
    /// phase B covers. The staged rows then start at that row. Otherwise the
    /// call fails with `NotReady` and the ticket of the job. In play the call
    /// does nothing.
    fn check_ready(&mut self, anchor: Option<&Consume>) -> Result<(), SpaceTxnError>;

    /// The order in which play tries the candidates of one pick: the indices
    /// `order` in the random order of the host (`RSpace::shuffle_with_index`).
    /// The rigged modes fail with `InvalidOperation`, because they follow the
    /// recorded rows.
    fn play_order(&mut self, order: Vec<usize>) -> Result<Vec<usize>, SpaceTxnError>;

    /// Sets the charges of the host operation of each staged operation
    /// ([`SpaceOpCharges`]). A transaction without charges charges nothing.
    fn set_charges(&mut self, charges: Box<dyn SpaceOpCharges<C, P, A, K>>);

    /// The staged COMMs, in staged order (cost mapping C1.2). In play under
    /// the v6 meter, the job holds the needs of these COMMs before the
    /// commit, all or nothing.
    fn staged_comms(&self) -> Vec<StagedComm<'_, A, K>>;

    /// Added by decision 92: removes every staged operation and its staged
    /// effects. The transaction keeps its locks, its coverage, its footprint
    /// key, its declaration and its first row, so it can stage again and
    /// commit. The cursor of rigged replay starts again at the first row.
    fn discard_staged(&mut self) -> Result<(), SpaceTxnError>;

    /// Marks the operation that the caller just staged as the leading anchor
    /// of the transaction (rule CR-5). The commit accepts a leading anchor as
    /// the first operation. In rigged replay, the record of a job whose
    /// leading anchor follows a stored row holds no later row. The staging
    /// then follows no row, and the record ends normally after the anchor
    /// (rules R6 and R7 of the replay design).
    fn mark_leading_anchor(&mut self);

    /// The single mutation point. Releases the locks before returning.
    async fn commit(&mut self) -> Result<SpaceTxnReceipt<C, P, A, K>, SpaceTxnError>;

    /// Added by decision 90 (item 3.10, and decision 91 SQ-4): `commit`, which
    /// keeps the stripes and the registration of a committed transaction in
    /// the returned [`TxnHold`] until the caller drops it. The caller
    /// finishes work that must follow the commit under its stripes, such as
    /// the store of the seq claims and the mirror publication of play (decision
    /// 98). A failed commit releases them at once, as `commit` does. A
    /// transaction that holds no stripe returns a released hold.
    async fn commit_holding(
        &mut self,
    ) -> Result<(SpaceTxnReceipt<C, P, A, K>, TxnHold), SpaceTxnError> {
        self.commit()
            .await
            .map(|receipt| (receipt, TxnHold::released()))
    }
}

pub(crate) type SharedStore<C, P, A, K> = Arc<Box<dyn HotStore<C, P, A, K>>>;

/// The store that a transaction reads: the hot store of its host in play,
/// replay and reporting. Each read gives the list that the host reads, with
/// the installed entries first, and a value that the store does not hold is
/// read at the history root. `key` is the store identity of `channel`
/// ([`channel_key`]), and `keys` are the channel keys of a group in group
/// order. The hot store reads by the channels.
pub(crate) trait TxnStore<C, P, A, K>: Send + Sync
where
    C: Clone + Hash + Eq,
    P: Clone,
    A: Clone,
    K: Clone,
{
    /// The shared records of `channel`, whose key is `key`.
    fn data(&self, channel: &C, key: &Blake2b256Hash) -> Result<Vec<Arc<Datum<A>>>, SpaceTxnError>;

    /// The waiting continuations of the group `channels`, whose channel keys
    /// are `keys`.
    fn continuations(
        &self,
        channels: &[C],
        keys: &[Blake2b256Hash],
    ) -> Result<Vec<Arc<WaitingContinuation<P, K>>>, SpaceTxnError>;

    /// The join groups of `channel`, whose key is `key`.
    fn joins(&self, channel: &C, key: &Blake2b256Hash) -> Result<Vec<Vec<C>>, SpaceTxnError>;
}

// The hot store reads by the channels, so it does not use the keys.
impl<C, P, A, K> TxnStore<C, P, A, K> for dyn HotStore<C, P, A, K> + '_
where
    C: Clone + Hash + Eq,
    P: Clone,
    A: Clone,
    K: Clone,
{
    fn data(
        &self,
        channel: &C,
        _key: &Blake2b256Hash,
    ) -> Result<Vec<Arc<Datum<A>>>, SpaceTxnError> {
        Ok(self.get_data_arc(channel))
    }

    fn continuations(
        &self,
        channels: &[C],
        _keys: &[Blake2b256Hash],
    ) -> Result<Vec<Arc<WaitingContinuation<P, K>>>, SpaceTxnError> {
        Ok(self.get_continuations_arc(channels))
    }

    fn joins(&self, channel: &C, _key: &Blake2b256Hash) -> Result<Vec<Vec<C>>, SpaceTxnError> {
        Ok(self.get_joins(channel))
    }
}

// A boxed store reads as the store in the box. A host keeps its hot store
// boxed in an `Arc` (`SharedStore`).
impl<S, C, P, A, K> TxnStore<C, P, A, K> for Box<S>
where
    S: TxnStore<C, P, A, K> + ?Sized,
    C: Clone + Hash + Eq,
    P: Clone,
    A: Clone,
    K: Clone,
{
    fn data(&self, channel: &C, key: &Blake2b256Hash) -> Result<Vec<Arc<Datum<A>>>, SpaceTxnError> {
        (**self).data(channel, key)
    }

    fn continuations(
        &self,
        channels: &[C],
        keys: &[Blake2b256Hash],
    ) -> Result<Vec<Arc<WaitingContinuation<P, K>>>, SpaceTxnError> {
        (**self).continuations(channels, keys)
    }

    fn joins(&self, channel: &C, key: &Blake2b256Hash) -> Result<Vec<Vec<C>>, SpaceTxnError> {
        (**self).joins(channel, key)
    }
}

pub(crate) fn record_bytes<T: Serialize + ?Sized>(record: &T) -> Result<Vec<u8>, SpaceTxnError> {
    bincode::serialize(record)
        .map_err(|_| SpaceTxnError::InvalidOperation("a record is not serializable"))
}

/// The store identity of a channel: `stable_hash_provider::hash(channel)`,
/// the Blake2b-256 hash of its bincode bytes, with a typed error where that
/// function panics.
pub(crate) fn channel_key<C: Serialize>(channel: &C) -> Result<Blake2b256Hash, SpaceTxnError> {
    record_bytes(channel).map(|bytes| Blake2b256Hash::new(&bytes))
}

/// The store identity of a group: its channel keys in group order.
pub(crate) fn group_identity<C: Serialize>(
    group: &[C],
) -> Result<Vec<Blake2b256Hash>, SpaceTxnError> {
    let mut keys = Vec::with_capacity(group.len());
    for channel in group {
        keys.push(channel_key(channel)?);
    }
    Ok(keys)
}

/// A group is canonical when its keys are sorted (non-decreasing), so a group
/// may repeat a channel. The sorted list is the only canonical member of the
/// permutations of a key multiset. Any other order fails with
/// `NonCanonicalChannelOrder`. One channel is always canonical.
pub(crate) fn require_canonical(keys: &[Blake2b256Hash]) -> Result<(), SpaceTxnError> {
    match keys.windows(2).all(|pair| pair[0] <= pair[1]) {
        true => Ok(()),
        false => Err(SpaceTxnError::NonCanonicalChannelOrder),
    }
}

/// The key of a non-empty canonical group.
pub(crate) fn canonical_group_key<C: Serialize>(
    group: &[C],
) -> Result<Vec<Blake2b256Hash>, SpaceTxnError> {
    if group.is_empty() {
        return Err(SpaceTxnError::InvalidOperation("channels must not be empty"));
    }
    let keys = group_identity(group)?;
    require_canonical(&keys)?;
    Ok(keys)
}

/// Changed by decision 94: the exact channel keys ([`channel_key`]) of the
/// lock keys that the transaction holds in phase B (`JoinScopeLock.tla`,
/// `Covered`). [`SpaceTxn::lock_phase_b`] takes phase B over the own lock
/// keys and the keys of a join scope, and [`SpaceStoreHandle::begin`] takes
/// it over the own lock keys. A channel that a staged operation touches is
/// covered when its key is one of them. Before phase B the coverage is empty,
/// so no operation stages.
#[derive(Clone, Debug, Default)]
pub(crate) struct LockCoverage {
    // The covered channel keys, sorted and without repeats.
    keys: Vec<Blake2b256Hash>,
}

impl LockCoverage {
    // The coverage of the phase B keys `keys`.
    fn of<C: Serialize>(keys: &[C]) -> Result<Self, SpaceTxnError> {
        let mut covered = Vec::with_capacity(keys.len());
        for key in keys {
            covered.push(channel_key(key)?);
        }
        covered.sort_unstable();
        covered.dedup();
        Ok(Self { keys: covered })
    }

    // Changed by decision 94: the check takes the channel key, which the
    // staging computes once.
    fn require(&self, key: &Blake2b256Hash) -> Result<(), SpaceTxnError> {
        match self.keys.binary_search(key) {
            Ok(_) => Ok(()),
            Err(_) => Err(SpaceTxnError::UnlockedChannel),
        }
    }

    // The covered channel keys in key order. With phase B, they are the
    // lock-key set of the transaction (rule R2 of the replay design).
    fn keys(&self) -> &[Blake2b256Hash] { &self.keys }
}

// First record byte-equal to `record`, skipping claimed positions. Records
// with different sources cannot be byte-equal, so the source filters first.
pub(crate) fn first_equal_datum<A, W>(
    records: &[W],
    record: &Datum<A>,
    claimed: &BTreeSet<usize>,
) -> Result<Option<usize>, SpaceTxnError>
where
    A: Clone + Serialize,
    W: Borrow<Datum<A>>,
{
    let target = record_bytes(record)?;
    for (position, candidate) in records.iter().enumerate() {
        let candidate = candidate.borrow();
        if claimed.contains(&position) || candidate.source != record.source {
            continue;
        }
        if record_bytes(candidate)? == target {
            return Ok(Some(position));
        }
    }
    Ok(None)
}

pub(crate) fn first_equal_continuation<P, K, W>(
    waiting: &[W],
    continuation: &WaitingContinuation<P, K>,
) -> Result<Option<usize>, SpaceTxnError>
where
    P: Clone + Serialize,
    K: Clone + Serialize,
    W: Borrow<WaitingContinuation<P, K>>,
{
    let target = record_bytes(continuation)?;
    for (position, candidate) in waiting.iter().enumerate() {
        let candidate = candidate.borrow();
        if candidate.source != continuation.source {
            continue;
        }
        if record_bytes(candidate)? == target {
            return Ok(Some(position));
        }
    }
    Ok(None)
}

/// Peeks rule of an operation with `binds` channels: no peeks, or
/// `{0..binds-1}` (every bind peeks). Any other set is `MixedArrowJoin`. A peek
/// fire removes the same records as any other fire, because the host COMM
/// removes every stored non-persistent candidate whatever its peeks (decision
/// 45, Rule E).
pub(crate) fn check_peeks(binds: usize, peeks: &BTreeSet<i32>) -> Result<(), SpaceTxnError> {
    let all_binds = || i32::try_from(binds).is_ok_and(|binds| peeks.iter().copied().eq(0..binds));
    match peeks.is_empty() {
        true => Ok(()),
        false if all_binds() => Ok(()),
        false => Err(SpaceTxnError::MixedArrowJoin {
            binds,
            peeks: peeks.clone(),
        }),
    }
}

/// The stored record that the candidate `candidate` binds. The candidate
/// carries the size of that record, as the host matcher copies it.
pub(crate) fn stored_record<C, A: Clone>(candidate: &ConsumeCandidate<C, A>) -> Datum<A> {
    Datum {
        a: (*candidate.removed_datum).clone(),
        persist: candidate.datum.persist,
        source: candidate.datum.source.clone(),
        size: candidate.datum.size,
    }
}

/// Position of the record that each stored candidate binds: the first record
/// of its channel's list that is byte-equal to the bound record and that no
/// earlier non-persistent candidate claimed. `keys[i]` is the key of
/// candidate `i`, and `records` gives a key's list. The staged view and the
/// commit locate records with this one rule. The incoming candidate has no
/// position.
pub(crate) fn claim_positions<'r, C, A, W>(
    candidates: &[ConsumeCandidate<C, A>],
    keys: &[Blake2b256Hash],
    records: impl Fn(&Blake2b256Hash) -> Option<&'r [W]>,
    absent: SpaceTxnError,
) -> Result<Vec<Option<usize>>, SpaceTxnError>
where
    A: Clone + Serialize + 'r,
    W: Borrow<Datum<A>> + 'r,
{
    let mut claimed: BTreeMap<&Blake2b256Hash, BTreeSet<usize>> = BTreeMap::new();
    let mut positions = Vec::with_capacity(candidates.len());
    for (candidate, key) in candidates.iter().zip(keys) {
        if candidate.datum_index < 0 {
            positions.push(None);
            continue;
        }
        let list = records(key).ok_or_else(|| absent.clone())?;
        let claims = claimed.entry(key).or_default();
        let position = first_equal_datum(list, &stored_record(candidate), claims)?
            .ok_or_else(|| absent.clone())?;
        if !candidate.datum.persist {
            claims.insert(position);
        }
        positions.push(Some(position));
    }
    Ok(positions)
}

/// The records that a fire removes (its stored non-persistent candidates),
/// as `(candidate, position)` pairs. A peek fire removes them too, as the
/// host does (decision 45, Rule E).
pub(crate) fn removed_records<C, A: Clone>(
    candidates: &[ConsumeCandidate<C, A>],
    positions: &[Option<usize>],
) -> Vec<(usize, usize)> {
    candidates
        .iter()
        .zip(positions)
        .enumerate()
        .filter_map(|(index, (candidate, position))| match candidate.datum.persist {
            true => None,
            false => position.map(|position| (index, position)),
        })
        .collect()
}

/// Keys of every channel of every install key; touching one fails with
/// `InstalledChannel`.
pub(crate) fn installed_channels<C: Serialize, P, K>(
    installs: &Mutex<HashMap<Vec<C>, Install<P, K>>>,
) -> Result<BTreeSet<Blake2b256Hash>, SpaceTxnError> {
    let installs = installs.lock().expect("installs lock");
    installed_channel_keys(installs.keys())
}

/// Keys of every channel of the installed groups `groups` (R2). Each host
/// takes the groups from its installs ([`installed_channels`]).
pub fn installed_channel_keys<'g, C: Serialize + 'g>(
    groups: impl IntoIterator<Item = &'g Vec<C>>,
) -> Result<BTreeSet<Blake2b256Hash>, SpaceTxnError> {
    let mut installed = BTreeSet::new();
    for channel in groups.into_iter().flatten() {
        installed.insert(channel_key(channel)?);
    }
    Ok(installed)
}

// One channel's data list in the view (decision 163). An unread entry holds
// the records that the transaction stored, in staging order, and no record
// of the store. A read entry holds the list of the host: the stored records
// newest first, then the shared records of the store, with the effects of
// the transaction applied.
pub(crate) enum DataEntry<A: Clone> {
    Unread { added: Vec<Arc<Datum<A>>> },
    Read { records: Vec<Arc<Datum<A>>> },
}

// One group's waiting continuations in the view, in the form of `DataEntry`.
pub(crate) enum ContinuationEntry<P: Clone, K: Clone> {
    Unread {
        added: Vec<Arc<WaitingContinuation<P, K>>>,
    },
    Read {
        waiting: Vec<Arc<WaitingContinuation<P, K>>>,
    },
}

// One channel's join groups in the view, with each group's key.
pub(crate) struct JoinEntry<C> {
    pub(crate) groups: Vec<Vec<C>>,
    pub(crate) keys: Vec<Vec<Blake2b256Hash>>,
}

/// Staged view: the hot store plus the effects staged so far, keyed by store
/// identity. A data or continuation list reads the store only when an
/// operation reads it, and it shares the records of the store (decision
/// 163). Each list follows the hot store's list rules (hot_store.rs):
/// `put_datum` and `put_continuation` insert at 0, `put_join` inserts at 0
/// only if absent, `remove_join` removes only when the join's continuation
/// list is empty. A fire removes
/// records at their claimed positions (`claim_positions`, bincode equality,
/// which matches leaf identity), as the commit does.
pub(crate) struct TxnView<C, P: Clone, A: Clone, K: Clone> {
    pub(crate) data: BTreeMap<Blake2b256Hash, DataEntry<A>>,
    pub(crate) conts: BTreeMap<Vec<Blake2b256Hash>, ContinuationEntry<P, K>>,
    pub(crate) joins: BTreeMap<Blake2b256Hash, JoinEntry<C>>,
    pub(crate) count_delta: BTreeMap<Produce, i32>,
}

impl<C, P: Clone, A: Clone, K: Clone> Default for TxnView<C, P, A, K> {
    fn default() -> Self {
        Self {
            data: BTreeMap::new(),
            conts: BTreeMap::new(),
            joins: BTreeMap::new(),
            count_delta: BTreeMap::new(),
        }
    }
}

impl<C, P, A, K> TxnView<C, P, A, K>
where
    C: Clone + Debug + Serialize + Hash + Eq,
    P: Clone + Debug + Serialize,
    A: Clone + Serialize,
    K: Clone + Debug + Serialize,
{
    /// Adds the data entry of `key` with no read of the store, so that a
    /// store on it reads no record (decision 163).
    pub(crate) fn touch_data(&mut self, key: &Blake2b256Hash) {
        if !self.data.contains_key(key) {
            self.data
                .insert(key.clone(), DataEntry::Unread { added: Vec::new() });
        }
    }

    /// The records of `key` in the view, after a read loaded them.
    pub(crate) fn records(&self, key: &Blake2b256Hash) -> Option<&[Arc<Datum<A>>]> {
        match self.data.get(key) {
            Some(DataEntry::Read { records }) => Some(records.as_slice()),
            Some(DataEntry::Unread { .. }) | None => None,
        }
    }

    /// Loads `channel`'s data on its first read: the records that the
    /// transaction stored, newest first, then the shared records of the
    /// store (decision 163). A failed read changes nothing in the view.
    pub(crate) fn load_data<S: TxnStore<C, P, A, K> + ?Sized>(
        &mut self,
        store: &S,
        key: &Blake2b256Hash,
        channel: &C,
    ) -> Result<&[Arc<Datum<A>>], SpaceTxnError> {
        if !matches!(self.data.get(key), Some(DataEntry::Read { .. })) {
            let stored = store.data(channel, key)?;
            let added = match self.data.remove(key) {
                Some(DataEntry::Unread { added }) => added,
                Some(DataEntry::Read { .. }) | None => Vec::new(),
            };
            let mut records = Vec::with_capacity(added.len() + stored.len());
            records.extend(added.into_iter().rev());
            records.extend(stored);
            self.data.insert(key.clone(), DataEntry::Read { records });
        }
        self.records(key)
            .ok_or(SpaceTxnError::Inconsistent("staged data is not loaded"))
    }

    /// Adds the continuation entry of the group `key` with no read of the
    /// store, so that a park on it reads no continuation (decision 163).
    pub(crate) fn touch_continuations(&mut self, key: &[Blake2b256Hash]) {
        if !self.conts.contains_key(key) {
            self.conts
                .insert(key.to_vec(), ContinuationEntry::Unread { added: Vec::new() });
        }
    }

    /// The waiting continuations of the group `key` in the view, after a
    /// read loaded them.
    pub(crate) fn waiting(
        &self,
        key: &[Blake2b256Hash],
    ) -> Option<&[Arc<WaitingContinuation<P, K>>]> {
        match self.conts.get(key) {
            Some(ContinuationEntry::Read { waiting }) => Some(waiting.as_slice()),
            Some(ContinuationEntry::Unread { .. }) | None => None,
        }
    }

    /// Loads the continuations of the group `channels` on the first read of
    /// `key`: the parks of the transaction, newest first, then the shared
    /// continuations of the store (decision 163). A failed read changes
    /// nothing in the view.
    pub(crate) fn load_continuations<S: TxnStore<C, P, A, K> + ?Sized>(
        &mut self,
        store: &S,
        key: &[Blake2b256Hash],
        channels: &[C],
    ) -> Result<&[Arc<WaitingContinuation<P, K>>], SpaceTxnError> {
        if !matches!(self.conts.get(key), Some(ContinuationEntry::Read { .. })) {
            let stored = store.continuations(channels, key)?;
            let added = match self.conts.remove(key) {
                Some(ContinuationEntry::Unread { added }) => added,
                Some(ContinuationEntry::Read { .. }) | None => Vec::new(),
            };
            let mut waiting = Vec::with_capacity(added.len() + stored.len());
            waiting.extend(added.into_iter().rev());
            waiting.extend(stored);
            self.conts
                .insert(key.to_vec(), ContinuationEntry::Read { waiting });
        }
        self.waiting(key)
            .ok_or(SpaceTxnError::Inconsistent("staged continuations are not loaded"))
    }

    /// Loads `channel`'s join groups. A stored group that is not canonical
    /// fails the read and is not cached in the view.
    pub(crate) fn load_joins<S: TxnStore<C, P, A, K> + ?Sized>(
        &mut self,
        store: &S,
        key: &Blake2b256Hash,
        channel: &C,
    ) -> Result<&JoinEntry<C>, SpaceTxnError> {
        if !self.joins.contains_key(key) {
            let groups = store.joins(channel, key)?;
            let mut keys = Vec::with_capacity(groups.len());
            for group in &groups {
                let group_key = group_identity(group)?;
                require_canonical(&group_key)?;
                keys.push(group_key);
            }
            self.joins.insert(key.clone(), JoinEntry { groups, keys });
        }
        self.joins
            .get(key)
            .ok_or(SpaceTxnError::Inconsistent("staged joins are not loaded"))
    }

    /// Puts `datum` first in the list of `key`, as the hot store does. An
    /// unread entry keeps it in staging order (decision 163).
    pub(crate) fn put_datum(
        &mut self,
        key: &Blake2b256Hash,
        datum: Datum<A>,
    ) -> Result<(), SpaceTxnError> {
        match self.data.get_mut(key) {
            Some(DataEntry::Unread { added }) => {
                added.push(Arc::new(datum));
                Ok(())
            }
            Some(DataEntry::Read { records }) => {
                records.insert(0, Arc::new(datum));
                Ok(())
            }
            None => Err(SpaceTxnError::Inconsistent("staged data is not loaded")),
        }
    }

    /// Positions of the records that `candidates` bind, in the lists before
    /// the fire (`claim_positions`). `keys[i]` is the key of candidate `i`.
    pub(crate) fn claim_positions(
        &self,
        keys: &[Blake2b256Hash],
        candidates: &[ConsumeCandidate<C, A>],
    ) -> Result<Vec<Option<usize>>, SpaceTxnError> {
        claim_positions(
            candidates,
            keys,
            |key| self.records(key),
            SpaceTxnError::Inconsistent("a bound record is absent from the view"),
        )
    }

    /// Added by decision 124 (plan v4 C3g bullet 4, ruling D-2): readies a
    /// consume fire of `candidates` over the group `group` of `channels` for
    /// the staging. It gives the positions of the bound records and the COMM
    /// of the fire.
    pub(crate) fn ready_fire<B, S>(
        &mut self,
        backend: &B,
        store: &S,
        group: &[Blake2b256Hash],
        channels: &[C],
        candidates: &[ConsumeCandidate<C, A>],
        source: (&Consume, &BTreeSet<i32>),
    ) -> Result<(Vec<Option<usize>>, COMM), SpaceTxnError>
    where
        B: TxnBackend<C, P, A, K>,
        S: TxnStore<C, P, A, K> + ?Sized,
    {
        check_lined_up(group, candidates)?;
        if candidates.iter().any(|candidate| candidate.datum_index < 0) {
            return Err(SpaceTxnError::InvalidOperation(
                "a consume fire binds only stored records",
            ));
        }
        for (channel_key, channel) in group.iter().zip(channels) {
            self.load_data(store, channel_key, channel)?;
        }
        self.check_stored_candidates(group, candidates)?;
        let positions = self.claim_positions(group, candidates)?;
        let counters = self.comm_counters(backend, candidates, None)?;
        let (consume, peeks) = source;
        let comm = COMM::new(candidates, consume.clone(), peeks.clone(), |produces| {
            lookup_counters(&counters, produces)
        });
        Ok((positions, comm))
    }

    /// Removes the records of `removed` (`(candidate, position)` pairs, the
    /// positions in the lists before the fire), highest position first so
    /// that each position still holds its record, and returns their effects.
    /// `keys[i]` is the key of candidate `i`.
    pub(crate) fn remove_records(
        &mut self,
        keys: &[Blake2b256Hash],
        candidates: &[ConsumeCandidate<C, A>],
        removed: &[(usize, usize)],
    ) -> Result<Vec<StoreEffect>, SpaceTxnError> {
        let absent = SpaceTxnError::Inconsistent("a bound record is absent from the view");
        let mut ordered: Vec<&(usize, usize)> = removed.iter().collect();
        ordered.sort_by_key(|(_, position)| Reverse(*position));
        let mut effects = Vec::with_capacity(ordered.len());
        for (candidate, position) in ordered {
            let (Some(key), Some(candidate)) = (keys.get(*candidate), candidates.get(*candidate))
            else {
                return Err(absent);
            };
            let records = match self.data.get_mut(key) {
                Some(DataEntry::Read { records }) => records,
                Some(DataEntry::Unread { .. }) | None => {
                    return Err(SpaceTxnError::Inconsistent("staged data is not loaded"));
                }
            };
            if *position >= records.len() {
                return Err(absent);
            }
            records.remove(*position);
            effects.push(StoreEffect::RemoveDatum(candidate.datum.source.clone()));
        }
        Ok(effects)
    }

    /// Puts `continuation` first in the list of the group `key`, as the hot
    /// store of the host does. The hot store keeps two equal continuations,
    /// so the view keeps them too. An unread entry keeps them in staging
    /// order (decision 163).
    pub(crate) fn put_continuation(
        &mut self,
        key: &[Blake2b256Hash],
        continuation: WaitingContinuation<P, K>,
    ) -> Result<(), SpaceTxnError> {
        match self.conts.get_mut(key) {
            Some(ContinuationEntry::Unread { added }) => {
                added.push(Arc::new(continuation));
                Ok(())
            }
            Some(ContinuationEntry::Read { waiting }) => {
                waiting.insert(0, Arc::new(continuation));
                Ok(())
            }
            None => Err(SpaceTxnError::Inconsistent("staged continuations are not loaded")),
        }
    }

    /// Removes the first continuation byte-equal to `continuation` and returns
    /// its position.
    pub(crate) fn remove_continuation(
        &mut self,
        key: &[Blake2b256Hash],
        continuation: &WaitingContinuation<P, K>,
    ) -> Result<usize, SpaceTxnError> {
        let waiting = match self.conts.get_mut(key) {
            Some(ContinuationEntry::Read { waiting }) => waiting,
            Some(ContinuationEntry::Unread { .. }) | None => {
                return Err(SpaceTxnError::Inconsistent("staged continuations are not loaded"));
            }
        };
        match first_equal_continuation(waiting, continuation)? {
            Some(position) => {
                waiting.remove(position);
                Ok(position)
            }
            None => {
                Err(SpaceTxnError::Inconsistent("the fired continuation is absent from the view"))
            }
        }
    }

    /// Returns `false` when the joins of `key` already hold the group.
    pub(crate) fn put_join(
        &mut self,
        key: &Blake2b256Hash,
        group_key: &[Blake2b256Hash],
        group: &[C],
    ) -> Result<bool, SpaceTxnError> {
        let entry = self
            .joins
            .get_mut(key)
            .ok_or(SpaceTxnError::Inconsistent("staged joins are not loaded"))?;
        match entry
            .keys
            .iter()
            .any(|joined| joined.as_slice() == group_key)
        {
            true => Ok(false),
            false => {
                entry.groups.insert(0, group.to_vec());
                entry.keys.insert(0, group_key.to_vec());
                Ok(true)
            }
        }
    }

    /// Removes the group `group_key` from the joins of `key` only if the
    /// group has no waiting continuation. Returns whether it removed it.
    pub(crate) fn remove_join(
        &mut self,
        key: &Blake2b256Hash,
        group_key: &[Blake2b256Hash],
    ) -> Result<bool, SpaceTxnError> {
        let waiting = self
            .waiting(group_key)
            .ok_or(SpaceTxnError::Inconsistent("staged continuations are not loaded"))?;
        if !waiting.is_empty() {
            return Ok(false);
        }
        let entry = self
            .joins
            .get_mut(key)
            .ok_or(SpaceTxnError::Inconsistent("staged joins are not loaded"))?;
        match entry
            .keys
            .iter()
            .position(|joined| joined.as_slice() == group_key)
        {
            Some(position) => {
                entry.groups.remove(position);
                entry.keys.remove(position);
                Ok(true)
            }
            None => Ok(false),
        }
    }

    /// Whether the view loaded a data, join or continuation entry of a
    /// channel whose key is not `key` (rule R0 of the replay design).
    pub(crate) fn loaded_beyond(&self, key: &Blake2b256Hash) -> bool {
        self.data.keys().any(|loaded| loaded != key) ||
            self.joins.keys().any(|loaded| loaded != key) ||
            self.conts
                .keys()
                .any(|group| group.iter().any(|loaded| loaded != key))
    }

    /// Staged counter: `host + delta(produce)`.
    pub(crate) fn staged_count(&self, host: i32, produce: &Produce) -> Result<i32, SpaceTxnError> {
        host.checked_add(self.count_delta.get(produce).copied().unwrap_or(0))
            .ok_or(SpaceTxnError::CounterOverflow)
    }

    /// Added by decision 124 (plan v4 C3g bullet 4, ruling D-2): the staged
    /// counter of `produce`, from the counter `backend` gives.
    fn view_counter<B: TxnBackend<C, P, A, K>>(
        &self,
        backend: &B,
        produce: &Produce,
    ) -> Result<i32, SpaceTxnError> {
        self.staged_count(backend.host_counter(produce), produce)
    }

    /// Added by decision 124 (plan v4 C3g bullet 4, ruling D-2): the counters
    /// of the COMM's produces, the staged counter of each produce plus one for
    /// the produce being fired when it is not persistent (`incoming`). The body
    /// of `TxnCore::comm_counters` moved here.
    fn comm_counters<B: TxnBackend<C, P, A, K>>(
        &self,
        backend: &B,
        candidates: &[ConsumeCandidate<C, A>],
        incoming: Option<&Produce>,
    ) -> Result<BTreeMap<Produce, i32>, SpaceTxnError> {
        let mut counters = BTreeMap::new();
        for candidate in candidates {
            let produce = &candidate.datum.source;
            if counters.contains_key(produce) {
                continue;
            }
            let staged = self.view_counter(backend, produce)?;
            let count = match incoming {
                Some(source) if source == produce => staged
                    .checked_add(1)
                    .ok_or(SpaceTxnError::CounterOverflow)?,
                _ => staged,
            };
            counters.insert(produce.clone(), count);
        }
        Ok(counters)
    }

    /// Added by decision 124 (plan v4 C3g bullet 4, ruling D-2): every stored
    /// candidate binds the record at its index in the view, and a
    /// non-persistent record binds once per COMM (FR-1'). `keys[i]` is the key
    /// of candidate `i`. The body of `TxnCore::check_stored_candidates` moved
    /// here.
    fn check_stored_candidates(
        &self,
        keys: &[Blake2b256Hash],
        candidates: &[ConsumeCandidate<C, A>],
    ) -> Result<(), SpaceTxnError> {
        let mut bound: BTreeSet<(&Blake2b256Hash, usize)> = BTreeSet::new();
        for (candidate, key) in candidates.iter().zip(keys) {
            let Ok(position) = usize::try_from(candidate.datum_index) else {
                continue;
            };
            let records = self
                .records(key)
                .ok_or(SpaceTxnError::Inconsistent("staged data is not loaded"))?;
            let record = records
                .get(position)
                .ok_or(SpaceTxnError::NotInView("a stored candidate index"))?;
            if record_bytes(&**record)? != record_bytes(&stored_record(candidate))? {
                return Err(SpaceTxnError::NotInView("a stored candidate record"));
            }
            if !candidate.datum.persist && !bound.insert((key, position)) {
                return Err(SpaceTxnError::NotInView("a non-persistent record bound twice"));
            }
        }
        Ok(())
    }

    /// Added by decision 124 (plan v4 C3g bullet 4, ruling D-2): the view
    /// effects of a produce-triggered fire, in the host order, and the
    /// position of the removed continuation. The body of
    /// `TxnCore::apply_fire_to_view` moved here.
    fn apply_fire_to_view(
        &mut self,
        group: &[Blake2b256Hash],
        continuation: &WaitingContinuation<P, K>,
        candidates: &[ConsumeCandidate<C, A>],
        removed: &[(usize, usize)],
    ) -> Result<(Vec<StoreEffect>, Option<usize>), SpaceTxnError> {
        let mut effects = Vec::with_capacity(removed.len() + group.len() + 1);
        let continuation_position = match continuation.persist {
            true => None,
            false => {
                let position = self.remove_continuation(group, continuation)?;
                effects.push(StoreEffect::RemoveContinuation {
                    group: group.to_vec(),
                    source: continuation.source.clone(),
                });
                Some(position)
            }
        };
        effects.extend(self.remove_records(group, candidates, removed)?);
        for channel_key in group {
            if self.remove_join(channel_key, group)? {
                effects.push(StoreEffect::RemoveJoin {
                    channel: channel_key.clone(),
                    group: group.to_vec(),
                });
            }
        }
        Ok((effects, continuation_position))
    }

    /// Added by decision 124 (plan v4 C3g bullet 4, ruling D-2): the view
    /// effects of a park. Every park puts its continuation.
    fn park_in_view(
        &mut self,
        group: &[Blake2b256Hash],
        channels: &[C],
        waiting: WaitingContinuation<P, K>,
    ) -> Result<Vec<StoreEffect>, SpaceTxnError> {
        let source = waiting.source.clone();
        let mut effects = Vec::with_capacity(group.len() + 1);
        self.put_continuation(group, waiting)?;
        effects.push(StoreEffect::PutContinuation {
            group: group.to_vec(),
            source,
        });
        for channel_key in group {
            if self.put_join(channel_key, group, channels)? {
                effects.push(StoreEffect::PutJoin {
                    channel: channel_key.clone(),
                    group: group.to_vec(),
                });
            }
        }
        Ok(effects)
    }
}

/// One entry that a staged operation changes, keyed by store identity. The
/// view records these staged effects as it stages the operation, and commit
/// correlates them with the operation's events (FR-7').
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum StoreEffect {
    PutDatum(Produce),
    RemoveDatum(Produce),
    PutContinuation {
        group: Vec<Blake2b256Hash>,
        source: Consume,
    },
    RemoveContinuation {
        group: Vec<Blake2b256Hash>,
        source: Consume,
    },
    PutJoin {
        channel: Blake2b256Hash,
        group: Vec<Blake2b256Hash>,
    },
    RemoveJoin {
        channel: Blake2b256Hash,
        group: Vec<Blake2b256Hash>,
    },
}

/// Correlation of one operation's staged effects with its events, in every
/// build profile: a stored datum has its Produce event, a removed datum has
/// a COMM that lists its source, a parked continuation has its Consume
/// event, a removed continuation has a COMM of its consume, every join
/// change has the matching continuation change, and every COMM follows its
/// trigger event. The cost is O(effects × events) per operation.
pub(crate) fn check_event_correlation(
    op: usize,
    effects: &[StoreEffect],
    events: &[Event],
) -> Result<(), SpaceTxnError> {
    let produce_event = |source: &Produce| {
        events.iter().any(
            |event| matches!(event, Event::IoEvent(IOEvent::Produce(produce)) if produce == source),
        )
    };
    let consume_event = |source: &Consume| {
        events.iter().any(
            |event| matches!(event, Event::IoEvent(IOEvent::Consume(consume)) if consume == source),
        )
    };
    let comm_with_produce = |source: &Produce| {
        events
            .iter()
            .any(|event| matches!(event, Event::Comm(comm) if comm.produces.contains(source)))
    };
    let comm_with_consume = |source: &Consume| {
        events
            .iter()
            .any(|event| matches!(event, Event::Comm(comm) if comm.consume == *source))
    };
    let continuation_put = |group: &Vec<Blake2b256Hash>| {
        effects.iter().any(
            |effect| matches!(effect, StoreEffect::PutContinuation { group: put, .. } if put == group),
        )
    };
    let continuation_removed = |group: &Vec<Blake2b256Hash>| {
        effects.iter().any(
            |effect| matches!(effect, StoreEffect::RemoveContinuation { group: removed, .. } if removed == group),
        )
    };
    for effect in effects {
        let (covered, rule) = match effect {
            StoreEffect::PutDatum(source) => {
                (produce_event(source), "stored datum without its produce event")
            }
            StoreEffect::RemoveDatum(source) => {
                (comm_with_produce(source), "removed datum without a COMM that lists it")
            }
            StoreEffect::PutContinuation { source, .. } => {
                (consume_event(source), "parked continuation without its consume event")
            }
            StoreEffect::RemoveContinuation { source, .. } => {
                (comm_with_consume(source), "removed continuation without its COMM")
            }
            StoreEffect::PutJoin { group, .. } => {
                (continuation_put(group), "join added without a parked continuation")
            }
            StoreEffect::RemoveJoin { group, .. } => {
                (continuation_removed(group), "join removed without a removed continuation")
            }
        };
        if !covered {
            return Err(SpaceTxnError::EventCoverage { op, rule });
        }
    }
    for (position, event) in events.iter().enumerate() {
        if let Event::Comm(comm) = event {
            let triggered = events.iter().take(position).any(|earlier| match earlier {
                Event::IoEvent(IOEvent::Consume(consume)) => *consume == comm.consume,
                Event::IoEvent(IOEvent::Produce(produce)) => comm.produces.contains(produce),
                Event::Comm(_) => false,
            });
            if !triggered {
                return Err(SpaceTxnError::EventCoverage {
                    op,
                    rule: "COMM precedes its trigger event",
                });
            }
        }
    }
    Ok(())
}

/// A staged fire of a produce: the fired join and its key, its continuation,
/// the candidates, and the staged COMM. `removed` holds the
/// `(candidate, position)` pairs of the records that the fire removes, and
/// `continuation_position` the position of a removed (non-persistent)
/// continuation, both in the staged lists before the fire.
pub(crate) struct StagedFire<C, P: Clone, A: Clone, K: Clone> {
    pub(crate) channels: Vec<C>,
    pub(crate) group: Vec<Blake2b256Hash>,
    pub(crate) continuation: WaitingContinuation<P, K>,
    pub(crate) candidates: Vec<ConsumeCandidate<C, A>>,
    pub(crate) comm: COMM,
    pub(crate) removed: Vec<(usize, usize)>,
    pub(crate) continuation_position: Option<usize>,
}

/// A staged produce. `size` is the size of `data` that the matcher of the
/// host measures, so the commit stores the record that the host stores.
pub(crate) struct StagedProduce<C, P: Clone, A: Clone, K: Clone> {
    pub(crate) source: Produce,
    pub(crate) channel: C,
    pub(crate) data: A,
    pub(crate) persist: bool,
    pub(crate) size: usize,
    pub(crate) joins_at_start: Vec<Vec<C>>,
    pub(crate) fire: Option<StagedFire<C, P, A, K>>,
}

/// A staged fire of a consume: the key of its group, the candidates, and the
/// staged COMM. `removed` holds the `(candidate, position)` pairs of the
/// records that the fire removes, in the staged lists before the fire.
pub(crate) struct StagedConsumeFire<C, A: Clone> {
    pub(crate) group: Vec<Blake2b256Hash>,
    pub(crate) candidates: Vec<ConsumeCandidate<C, A>>,
    pub(crate) comm: COMM,
    pub(crate) removed: Vec<(usize, usize)>,
}

/// A staged consume. `pattern_sizes` and `guard_size` are the sizes that the
/// matcher of the host measures, so the commit parks the continuation that
/// the host parks.
pub(crate) struct StagedConsume<C, P: Clone, A: Clone, K: Clone> {
    pub(crate) source: Consume,
    pub(crate) channels: Vec<C>,
    pub(crate) patterns: Vec<P>,
    pub(crate) continuation: K,
    pub(crate) persist: bool,
    pub(crate) peeks: BTreeSet<i32>,
    pub(crate) pattern_sizes: Vec<usize>,
    pub(crate) guard_size: Option<GuardSize>,
    pub(crate) fire: Option<StagedConsumeFire<C, A>>,
}

pub(crate) enum StagedOperation<C, P: Clone, A: Clone, K: Clone> {
    Produce(StagedProduce<C, P, A, K>),
    Consume(StagedConsume<C, P, A, K>),
}

impl<C, P: Clone, A: Clone, K: Clone> StagedOperation<C, P, A, K> {
    /// The view of the operation that the charges read.
    pub(crate) fn view(&self) -> SpaceOpView<'_, C, P, A, K> {
        match self {
            StagedOperation::Produce(produce) => SpaceOpView::Produce {
                source: &produce.source,
                channel: &produce.channel,
                data: &produce.data,
                persist: produce.persist,
            },
            StagedOperation::Consume(consume) => SpaceOpView::Consume {
                source: &consume.source,
                channels: &consume.channels,
                patterns: &consume.patterns,
                continuation: &consume.continuation,
                persist: consume.persist,
                peeks: &consume.peeks,
            },
        }
    }
}

// A staged operation with its staged effects (FR-7'), whether it is its
// job's own ([`SpaceProduce::own`]), and its recorded row in rigged replay.
pub(crate) struct Staged<C, P: Clone, A: Clone, K: Clone> {
    operation: StagedOperation<C, P, A, K>,
    effects: Vec<StoreEffect>,
    own: bool,
    slot: Option<RecordedRow>,
}

/// The context of the commit of one staged operation (step 7 of a space job
/// in the replay design). `index` is the position of the operation in its
/// transaction. `charges` charges the issue and the result of its host
/// operation. `works` holds the search works of the operation in play
/// (C1.5). `wakers` collects the wakers of the jobs that the rows of the
/// operation make ready in rigged replay. They run after the stripes of the
/// transaction drop.
pub(crate) struct OpCtx<'a, C, P, A, K> {
    pub(crate) index: usize,
    pub(crate) charges: Option<&'a mut (dyn SpaceOpCharges<C, P, A, K> + 'static)>,
    pub(crate) works: Vec<SearchWork>,
    pub(crate) wakers: &'a mut Vec<ReplayWaker>,
}

impl<C, P, A, K> OpCtx<'_, C, P, A, K> {
    /// Charges the issue of the operation `op`. The charges skip the issue
    /// that step 1 of the job charged.
    pub(crate) fn issue(&mut self, op: SpaceOpView<'_, C, P, A, K>) -> Result<(), SpaceTxnError> {
        match self.charges.as_deref_mut() {
            Some(charges) => charges.issue(self.index, op),
            None => Ok(()),
        }
    }

    /// Charges the result of the operation `op`, whose receipt is `receipt`.
    pub(crate) fn result(
        &mut self,
        op: SpaceOpView<'_, C, P, A, K>,
        receipt: &SpaceOpReceipt<C, P, A, K>,
    ) -> Result<(), SpaceTxnError> {
        match self.charges.as_deref_mut() {
            Some(charges) => charges.result(self.index, op, receipt),
            None => Ok(()),
        }
    }
}

/// The notes and the events of the staged operations `operations` for
/// `search_charge::walk_work` (C1.5), with the end of the events of each
/// operation. A produce notes its channel and the size of its datum. A
/// consume notes each of its channels by its own hash, as the consume of
/// `ReplayRSpace` notes them, because `Consume::create` sorts the channel
/// hashes of the source. A consume also notes the sizes of its receive. The
/// events of an operation are its IO event and then its COMM, if it fires.
/// Legacy replay walks the same notes and events for the log of the
/// transaction.
pub(crate) fn walk_inputs<C, P, A, K>(
    operations: &[&StagedOperation<C, P, A, K>],
) -> (TermOperations<C>, Vec<Event>, Vec<usize>)
where
    C: Clone + Serialize,
    P: Clone,
    A: Clone,
    K: Clone,
{
    let mut term = TermOperations {
        channels: HashMap::new(),
        receives: HashMap::new(),
        data_sizes: HashMap::new(),
    };
    let mut events = Vec::with_capacity(2 * operations.len());
    let mut ends = Vec::with_capacity(operations.len());
    for operation in operations {
        match operation {
            StagedOperation::Produce(produce) => {
                term.channels
                    .entry(produce.source.channel_hash.clone())
                    .or_insert_with(|| produce.channel.clone());
                term.data_sizes
                    .entry(produce.source.hash.clone())
                    .or_insert(produce.size);
                events.push(Event::IoEvent(IOEvent::Produce(produce.source.clone())));
                if let Some(fire) = &produce.fire {
                    events.push(Event::Comm(fire.comm.clone()));
                }
            }
            StagedOperation::Consume(consume) => {
                for channel in &consume.channels {
                    term.channels
                        .entry(hash(channel))
                        .or_insert_with(|| channel.clone());
                }
                term.receives
                    .entry(consume.source.hash.clone())
                    .or_insert_with(|| ReceiveNote {
                        channels: consume.channels.clone(),
                        pattern_sizes: consume.pattern_sizes.clone(),
                        guard_size: consume.guard_size,
                    });
                events.push(Event::IoEvent(IOEvent::Consume(consume.source.clone())));
                if let Some(fire) = &consume.fire {
                    events.push(Event::Comm(fire.comm.clone()));
                }
            }
        }
        ends.push(events.len());
    }
    (term, events, ends)
}

/// One host mode. Each child module (`rspace/space_play.rs`,
/// `replay_rspace/space_replay.rs`) implements `apply_op` in the call order
/// of its host operation.
pub(crate) trait TxnBackend<C, P, A, K>: Send + Sync + 'static
where
    C: Clone + Hash + Eq,
    P: Clone,
    A: Clone,
    K: Clone,
{
    /// The store that the host reads and changes. A commit compares the
    /// store with the store of its parent order, so it lives as long as the
    /// program (`admit_parent`).
    type Store: TxnStore<C, P, A, K> + 'static;

    /// The host's current store.
    fn store(&self) -> Arc<Self::Store>;

    /// The injected matcher of the host. The staging measures the sizes of
    /// the records with it, as the host does.
    fn matcher(&self) -> Arc<Box<dyn Match<P, A, K>>>;

    /// The host produce counter (play: `produce_counters`; replay:
    /// `get_produce_count`).
    fn host_counter(&self, produce: &Produce) -> i32;

    /// Applies the staged operation `operation` to `store` in the call order
    /// of its host operation, and reports the events that it logged. `slot`
    /// is the recorded row of the operation in rigged replay. `ctx` charges
    /// the operation and collects the wakers of its rows.
    fn apply_op(
        &self,
        store: &Self::Store,
        operation: StagedOperation<C, P, A, K>,
        slot: Option<&RecordedRow>,
        ctx: &mut OpCtx<'_, C, P, A, K>,
        events: &mut Vec<Event>,
    ) -> Result<SpaceOpReceipt<C, P, A, K>, SpaceTxnError>;

    /// The search works of the staged operations `operations`, one list for
    /// each operation, over `store` before the first operation (C1.5). Play
    /// charges them. The commit asks for them only when the transaction prices
    /// its searches ([`SpaceOpCharges::prices_searches`]). The rigged modes
    /// charge no search, because legacy
    /// replay prices the searches of play from its log. So the default
    /// gives no work.
    fn search_works(
        &self,
        store: &Self::Store,
        operations: &[&StagedOperation<C, P, A, K>],
    ) -> Result<Vec<Vec<SearchWork>>, SpaceTxnError> {
        let _ = store;
        Ok(operations.iter().map(|_| Vec::new()).collect())
    }

    /// CHECK-READY of the replay design for the job `job`, whose lock-key
    /// set is `keys`. Rigged replay gives the first row of the job when every
    /// position below it is used on each channel of `keys`. Otherwise it
    /// fails with [`SpaceTxnError::NotReady`] and the ticket of the job. Play
    /// records its own log, so it has no first row to wait for.
    fn check_ready(
        &self,
        job: JobKey,
        keys: &[Blake2b256Hash],
    ) -> Result<Option<usize>, SpaceTxnError> {
        let _ = (job, keys);
        Ok(None)
    }

    /// The recorded row of the staged operation `source` in rigged replay
    /// (rule R3 of the replay design). The row is the next position of the
    /// projection of the log on `keys`: after position `after`, or at the
    /// first row `base` of the job when `after` is `None`. Play has no
    /// recorded rows, so the default fails.
    fn recorded_row(
        &self,
        source: RSpaceOperationSource<'_>,
        after: Option<usize>,
        base: usize,
        keys: &[Blake2b256Hash],
    ) -> Result<Option<RecordedRow>, SpaceTxnError> {
        let _ = (source, after, base, keys);
        Err(SpaceTxnError::InvalidOperation("this host mode has no recorded rows"))
    }

    /// The order in which play tries the candidates of one pick: the indices
    /// `order` in the random order of the host. The rigged modes follow the
    /// recorded rows, so the default fails.
    fn play_order(&self, order: Vec<usize>) -> Result<Vec<usize>, SpaceTxnError> {
        let _ = order;
        Err(SpaceTxnError::InvalidOperation("only play orders the candidates of a pick"))
    }

    /// Keeps the cut ticket `ticket` of a job whose record ended at a row
    /// that is not a normal end (rule R3 of the replay design). The ticket
    /// makes the replay of a successful deploy fail. Play has no record to
    /// cut, so the default fails.
    fn cut(&self, ticket: ReplayTicket) -> Result<(), SpaceTxnError> {
        let _ = ticket;
        Err(SpaceTxnError::InvalidOperation("only rigged replay cuts a record"))
    }

    /// COMMIT-ROW of the IO row `at` of the operation `op`, whose record
    /// ended at its COMM row (step 7 of a space job in the replay design).
    /// The row logs the event of the operation with its notes, and it applies
    /// no store and no fire. On an honest log, play logged that event and
    /// then ran out of phlo at its search charge, so legacy replay prices
    /// that search from the notes (C1.5). Play has no record, so the default
    /// fails.
    fn commit_io_row(
        &self,
        op: SpaceOpView<'_, C, P, A, K>,
        at: usize,
        ctx: &mut OpCtx<'_, C, P, A, K>,
    ) -> Result<(), SpaceTxnError> {
        let _ = (op, at, ctx);
        Err(SpaceTxnError::InvalidOperation("only rigged replay commits the row of a cut"))
    }

    /// Added by decision 94: phase B over the channel hashes `hashes`, in one
    /// sorted call, as the host takes phase B
    /// (`striped_locks::acquire_locks`).
    fn lock_phase_b(
        &self,
        hashes: &[u64],
    ) -> impl std::future::Future<Output = Result<ChannelLockGuard, SpaceTxnError>> + Send;
}

/// The cursor of a rigged replay transaction over the projection of the log
/// on its lock keys (rule R3 of the replay design). Each position is a
/// position of the rigged log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReplayCursor {
    /// The transaction staged no operation. The next stage call takes the
    /// row at the first row of the job.
    Unread,
    /// The transaction staged only its leading anchor, whose row ends at
    /// this position (rule CR-5).
    Anchored(usize),
    /// The last staged operation follows the row that ends at this position.
    Following(usize),
    /// The transaction follows no row. The first row of the job is a stored
    /// leading anchor, and the record holds no later row of the job (rules R6
    /// and R7). The staging goes on, so an error of the last staging of play
    /// repeats (R7). Every later operation has no recorded COMM, so replay
    /// fires no candidate pair (rule R5).
    Free,
    /// The record ended. A stage call found no row that fits its operation
    /// (rule CR-6).
    Ended,
}

/// The cursor and the slot that a stage call takes when it stages its
/// operation.
#[derive(Clone, Debug)]
struct CursorStep {
    cursor: ReplayCursor,
    slot: Option<RecordedRow>,
}

// The operation of the stage call that ended the record. A cut charges its
// issue (the end rule of the replay design).
enum EndedOp<C, P, A, K> {
    Produce {
        source: Produce,
        channel: C,
        data: A,
        persist: bool,
    },
    Consume {
        source: Consume,
        channels: Vec<C>,
        patterns: Vec<P>,
        continuation: K,
        persist: bool,
        peeks: BTreeSet<i32>,
    },
}

impl<C, P, A, K> EndedOp<C, P, A, K> {
    fn view(&self) -> SpaceOpView<'_, C, P, A, K> {
        match self {
            EndedOp::Produce {
                source,
                channel,
                data,
                persist,
            } => SpaceOpView::Produce {
                source,
                channel,
                data,
                persist: *persist,
            },
            EndedOp::Consume {
                source,
                channels,
                patterns,
                continuation,
                persist,
                peeks,
            } => SpaceOpView::Consume {
                source,
                channels,
                patterns,
                continuation,
                persist: *persist,
                peeks,
            },
        }
    }
}

pub(crate) struct TxnCore<S, C, P, A, K>
where
    C: Clone + Hash + Eq,
    P: Clone,
    A: Clone,
    K: Clone,
{
    mode: SpaceMode,
    store: Arc<S>,
    installed: BTreeSet<Blake2b256Hash>,
    // Added by decision 94: the own lock keys, which phase A holds from the
    // begin on. Phase B takes them with the keys of a join scope.
    lock_keys: Vec<C>,
    coverage: LockCoverage,
    // Added by decision 92: the footprint key of a space transaction, `S(sid)`
    // ([`SpaceTxn::set_footprint_key`]). It marks the transaction of a space
    // job, whose first operation must be its job's own.
    footprint_key: Option<C>,
    view: TxnView<C, P, A, K>,
    staged: Vec<Staged<C, P, A, K>>,
    // The cursor of rigged replay (rule R3 of the replay design).
    cursor: ReplayCursor,
    // The last lookup of `recorded_comms` and its source. The next stage
    // call of that source takes its row, so the lookup runs once for each
    // operation.
    pending: Option<(OpSource, Option<RecordedRow>)>,
    // The own first operation that the job declared (rule R0).
    declared: Option<OpSource>,
    // The first staged operation is the marked leading anchor (rule CR-5).
    leading_anchor: bool,
    // The job and its first row, which CHECK-READY located in rigged replay.
    ready: Option<(JobKey, usize)>,
    // The operation of the stage call that ended the record.
    ended: Option<EndedOp<C, P, A, K>>,
    // The IO position of the row of `ended`, when the log holds the event of
    // that operation at its row and the record ended at its COMM row.
    ended_io: Option<usize>,
    // The charges of the host operations ([`SpaceTxn::set_charges`]).
    charges: Option<Box<dyn SpaceOpCharges<C, P, A, K>>>,
    finished: bool,
}

impl<S, C, P, A, K> TxnCore<S, C, P, A, K>
where
    S: TxnStore<C, P, A, K>,
    C: Clone + Debug + Serialize + Hash + Eq + Send + Sync + 'static,
    P: Clone + Debug + Serialize + Send + Sync + 'static,
    A: Clone + Debug + Serialize + Send + Sync + 'static,
    K: Clone + Debug + Serialize + Send + Sync + 'static,
{
    fn ensure_open(&self) -> Result<(), SpaceTxnError> {
        match self.finished {
            true => Err(SpaceTxnError::Finished),
            false => Ok(()),
        }
    }

    fn admit(&self, key: &Blake2b256Hash) -> Result<(), SpaceTxnError> {
        match self.installed.contains(key) {
            true => Err(SpaceTxnError::InstalledChannel),
            false => Ok(()),
        }
    }

    // Arity, canonical order, lock coverage and the installed guard of a
    // staged group, in that order and before any hot-store access.
    fn admit_group(
        &self,
        channels: &[C],
        patterns: usize,
    ) -> Result<Vec<Blake2b256Hash>, SpaceTxnError> {
        check_arity(channels, patterns)?;
        let key = canonical_group_key(channels)?;
        for channel_key in &key {
            self.coverage.require(channel_key)?;
        }
        for channel_key in &key {
            self.admit(channel_key)?;
        }
        Ok(key)
    }

    fn read_data(&mut self, channel: &C) -> Result<&[Arc<Datum<A>>], SpaceTxnError> {
        self.ensure_open()?;
        let key = channel_key(channel)?;
        self.admit(&key)?;
        self.view.load_data(&*self.store, &key, channel)
    }

    fn read_continuations(
        &mut self,
        channels: &[C],
    ) -> Result<&[Arc<WaitingContinuation<P, K>>], SpaceTxnError> {
        self.ensure_open()?;
        let key = canonical_group_key(channels)?;
        for channel_key in &key {
            self.admit(channel_key)?;
        }
        self.view.load_continuations(&*self.store, &key, channels)
    }

    fn read_joins(&mut self, channel: &C) -> Result<&[Vec<C>], SpaceTxnError> {
        self.ensure_open()?;
        let key = channel_key(channel)?;
        self.admit(&key)?;
        self.view
            .load_joins(&*self.store, &key, channel)
            .map(|entry| entry.groups.as_slice())
    }

    // The staged increment of a non-persistent produce: the new delta
    // `δ(src) + 1`. The host counter after the operation, the staged counter
    // plus one, must also fit, because the host increments it unchecked.
    fn next_delta<B: TxnBackend<C, P, A, K>>(
        &self,
        backend: &B,
        source: &Produce,
        persist: bool,
    ) -> Result<Option<i32>, SpaceTxnError> {
        match persist {
            true => Ok(None),
            false => {
                self.view
                    .view_counter(backend, source)?
                    .checked_add(1)
                    .ok_or(SpaceTxnError::CounterOverflow)?;
                self.view
                    .count_delta
                    .get(source)
                    .copied()
                    .unwrap_or(0)
                    .checked_add(1)
                    .map(Some)
                    .ok_or(SpaceTxnError::CounterOverflow)
            }
        }
    }

    // The recorded row of the operation `source` at the cursor (rule R3 of
    // the replay design). The cursor `Unread` takes the row at the first row
    // of the job. The cursors `Anchored(q)` and `Following(q)` take the next
    // row after position q on the lock keys. The cursors `Free` and `Ended`
    // follow no row. Play, and a transaction before CHECK-READY, have no
    // rows. The lookup reserves nothing and never waits.
    fn lookup<B: TxnBackend<C, P, A, K>>(
        &self,
        backend: &B,
        source: RSpaceOperationSource<'_>,
    ) -> Result<Option<RecordedRow>, SpaceTxnError> {
        let after = match self.cursor {
            ReplayCursor::Unread => None,
            ReplayCursor::Anchored(last) | ReplayCursor::Following(last) => Some(last),
            ReplayCursor::Free | ReplayCursor::Ended => return Ok(None),
        };
        match (self.mode, &self.ready) {
            (SpaceMode::Replay | SpaceMode::Reporting, Some((_, base))) => {
                backend.recorded_row(source, after, *base, self.coverage.keys())
            }
            (SpaceMode::Replay | SpaceMode::Reporting, None) | (SpaceMode::Play, _) => Ok(None),
        }
    }

    // The recorded row of `source` for `recorded_comms`. The call reuses the
    // pending lookup of the same source, and a new lookup becomes the
    // pending lookup. A failed lookup gives `None` and records nothing, so
    // the next stage call looks up again and fails with the error.
    fn pending_row<B: TxnBackend<C, P, A, K>>(
        &mut self,
        backend: &B,
        source: RSpaceOperationSource<'_>,
    ) -> Option<RecordedRow> {
        match &self.pending {
            Some((pending, row)) if same_source(pending, source) => row.clone(),
            Some(_) | None => {
                let row = self.lookup(backend, source).ok()?;
                self.pending = Some((owned_source(source), row.clone()));
                row
            }
        }
    }

    // The pending lookup of `recorded_comms` when it has the source
    // `source`, and otherwise a new lookup. Either way the pending lookup is
    // spent.
    fn take_row<B: TxnBackend<C, P, A, K>>(
        &mut self,
        backend: &B,
        source: RSpaceOperationSource<'_>,
    ) -> Result<Option<RecordedRow>, SpaceTxnError> {
        match self.pending.take() {
            Some((pending, row)) if same_source(&pending, source) => Ok(row),
            Some(_) | None => self.lookup(backend, source),
        }
    }

    // The cursor step of a stage call of `source`, whose staged outcome
    // fires when `fires` holds (rules R3, R6 and R7 of the replay design).
    // Only the rigged modes follow rows.
    // - The cursors `Unread`, `Anchored` and `Following` take the row of the
    //   operation. A staged outcome that agrees with the row follows it: a store or
    //   a park with a stored row, and a fire with a matched row.
    // - Only a stored leading anchor makes the cursor `Free`
    //   (`mark_leading_anchor`, rules R6 and R7).
    // - Any other miss or disagreement ends the record. The cursor becomes `Ended`,
    //   and the call fails with `RecordEnded`. A disagreement ends the record at
    //   the COMM row, so the core keeps the IO position of the row for the cut
    //   (step 7 of a space job).
    // - The cursor `Free` follows no row. The cursor `Ended` fails with
    //   `RecordEnded`.
    fn cursor_step<B: TxnBackend<C, P, A, K>>(
        &mut self,
        backend: &B,
        source: RSpaceOperationSource<'_>,
        fires: bool,
    ) -> Result<CursorStep, SpaceTxnError> {
        match (self.mode, self.cursor) {
            (SpaceMode::Play, cursor) => {
                return Ok(CursorStep { cursor, slot: None });
            }
            (SpaceMode::Replay | SpaceMode::Reporting, ReplayCursor::Ended) => {
                return Err(SpaceTxnError::RecordEnded);
            }
            (SpaceMode::Replay | SpaceMode::Reporting, ReplayCursor::Free) => {
                return Ok(CursorStep {
                    cursor: ReplayCursor::Free,
                    slot: None,
                });
            }
            (
                SpaceMode::Replay | SpaceMode::Reporting,
                ReplayCursor::Unread | ReplayCursor::Anchored(_) | ReplayCursor::Following(_),
            ) => {}
        }
        match (self.take_row(backend, source)?, fires) {
            (
                Some(
                    row @ RecordedRow {
                        outcome: RowOutcome::Stored,
                        ..
                    },
                ),
                false,
            ) |
            (
                Some(
                    row @ RecordedRow {
                        outcome: RowOutcome::Matched { .. },
                        ..
                    },
                ),
                true,
            ) => Ok(CursorStep {
                cursor: ReplayCursor::Following(row.last()),
                slot: Some(row),
            }),
            (Some(row), _) => {
                self.cursor = ReplayCursor::Ended;
                self.ended_io = Some(row.at);
                Err(SpaceTxnError::RecordEnded)
            }
            (None, _) => {
                self.cursor = ReplayCursor::Ended;
                Err(SpaceTxnError::RecordEnded)
            }
        }
    }

    // A staged operation takes its cursor step and keeps its slot.
    fn take_step(&mut self, step: CursorStep) -> Option<RecordedRow> {
        self.cursor = step.cursor;
        step.slot
    }

    // The stage call of the operation `ended` answered `RecordEnded`. The
    // first such operation is the operation at which the record ended, so
    // the core keeps it for the issue charge of a cut.
    fn keep_ended(&mut self, ended: EndedOp<C, P, A, K>) {
        if self.ended.is_none() {
            self.ended = Some(ended);
        }
    }

    // Loads a fired group: the data and the join groups of every channel and
    // the group's continuations.
    fn load_group(&mut self, key: &[Blake2b256Hash], channels: &[C]) -> Result<(), SpaceTxnError> {
        let store = &*self.store;
        for (channel_key, channel) in key.iter().zip(channels) {
            self.view.load_data(store, channel_key, channel)?;
            self.view.load_joins(store, channel_key, channel)?;
        }
        self.view.load_continuations(store, key, channels)?;
        Ok(())
    }

    // A view mutation that fails after validation leaves the view unusable,
    // so the transaction is closed before the error is returned.
    fn poison(&mut self, error: SpaceTxnError) -> SpaceTxnError {
        self.finished = true;
        error
    }

    // Validation order: the produce channel's lock (phase A) and installed
    // guard; for a fire, the fired group (arity, canonical order, phase-B
    // locks, installed guard) and its candidates. Then the hot-store reads:
    // the channel's join groups (canonical, every channel locked in phase
    // B), and for a fire the fired group. A store reads no record of the
    // channel (decision 163).
    // Changed by decision 94: every lock check is a check of the exact phase B
    // keys.
    fn stage_produce<B: TxnBackend<C, P, A, K>>(
        &mut self,
        backend: &B,
        op: SpaceProduce<C, P, A, K>,
    ) -> Result<StagedOp, SpaceTxnError> {
        self.ensure_open()?;
        let SpaceProduce {
            channel,
            data,
            persist,
            outcome,
            own,
        } = op;
        let key = channel_key(&channel)?;
        self.coverage.require(&key)?;
        self.admit(&key)?;
        let source = Produce::create(&channel, &data, persist);
        let size = backend.matcher().data_size(&data);
        let fired = match outcome {
            ProduceOutcome::Store => None,
            ProduceOutcome::Fire {
                channels,
                continuation,
                data: mut candidates,
            } => {
                let group = self.admit_group(&channels, continuation.patterns.len())?;
                if !group.contains(&key) {
                    return Err(SpaceTxnError::InvalidOperation(
                        "the produce channel is not a channel of the fired join",
                    ));
                }
                check_peeks(channels.len(), &continuation.peeks)?;
                check_lined_up(&group, &candidates)?;
                check_incoming(&candidates, &key, &source, &data, persist)?;
                candidates
                    .iter_mut()
                    .filter(|candidate| candidate.datum_index == -1)
                    .for_each(|candidate| candidate.datum.size = size);
                Some((group, channels, continuation, candidates))
            }
        };
        let joins_at_start = {
            let entry = self.view.load_joins(&*self.store, &key, &channel)?;
            for group_key in &entry.keys {
                for joined_key in group_key {
                    self.coverage.require(joined_key)?;
                }
            }
            entry.groups.clone()
        };
        self.view.touch_data(&key);
        // The cursor step of the produce (rules R3, R6 and R7 of the replay
        // design). A record end stages nothing.
        let step = match self.cursor_step(
            backend,
            RSpaceOperationSource::Produce(&source),
            fired.is_some(),
        ) {
            Ok(step) => step,
            Err(SpaceTxnError::RecordEnded) => {
                self.keep_ended(EndedOp::Produce {
                    source,
                    channel,
                    data,
                    persist,
                });
                return Err(SpaceTxnError::RecordEnded);
            }
            Err(error) => return Err(error),
        };
        let index = self.staged.len();
        match fired {
            None => {
                let delta = self.next_delta(backend, &source, persist)?;
                let record = Datum {
                    a: data.clone(),
                    persist,
                    source: source.clone(),
                    size,
                };
                if let Err(error) = self.view.put_datum(&key, record) {
                    return Err(self.poison(error));
                }
                if let Some(delta) = delta {
                    self.view.count_delta.insert(source.clone(), delta);
                }
                let slot = self.take_step(step);
                self.staged.push(Staged {
                    own,
                    operation: StagedOperation::Produce(StagedProduce {
                        source: source.clone(),
                        channel,
                        data,
                        persist,
                        size,
                        joins_at_start,
                        fire: None,
                    }),
                    effects: vec![StoreEffect::PutDatum(source.clone())],
                    slot,
                });
                Ok(StagedOp {
                    index,
                    source: OpSource::Produce(source),
                    comm: None,
                })
            }
            Some((group, channels, continuation, candidates)) => {
                self.load_group(&group, &channels)?;
                let waiting = self
                    .view
                    .waiting(&group)
                    .ok_or(SpaceTxnError::Inconsistent("staged continuations are not loaded"))?;
                if first_equal_continuation(waiting, &continuation)?.is_none() {
                    return Err(SpaceTxnError::NotInView("the waiting continuation"));
                }
                self.view.check_stored_candidates(&group, &candidates)?;
                let positions = self.view.claim_positions(&group, &candidates)?;
                let incoming = match persist {
                    true => None,
                    false => Some(&source),
                };
                let counters = self.view.comm_counters(backend, &candidates, incoming)?;
                let comm = COMM::new(
                    &candidates,
                    continuation.source.clone(),
                    continuation.peeks.clone(),
                    |produces| lookup_counters(&counters, produces),
                );
                let delta = self.next_delta(backend, &source, persist)?;
                let removed = removed_records(&candidates, &positions);
                let applied =
                    self.view
                        .apply_fire_to_view(&group, &continuation, &candidates, &removed);
                let (effects, continuation_position) = match applied {
                    Ok(applied) => applied,
                    Err(error) => return Err(self.poison(error)),
                };
                if let Some(delta) = delta {
                    self.view.count_delta.insert(source.clone(), delta);
                }
                let slot = self.take_step(step);
                self.staged.push(Staged {
                    own,
                    operation: StagedOperation::Produce(StagedProduce {
                        source: source.clone(),
                        channel,
                        data,
                        persist,
                        size,
                        joins_at_start,
                        fire: Some(StagedFire {
                            channels,
                            group,
                            continuation,
                            candidates,
                            comm: comm.clone(),
                            removed,
                            continuation_position,
                        }),
                    }),
                    effects,
                    slot,
                });
                Ok(StagedOp {
                    index,
                    source: OpSource::Produce(source),
                    comm: Some(comm),
                })
            }
        }
    }

    // Validation order: arity, canonical order, both lock phases of every
    // channel, the installed guard, and the peeks rule; then the outcome.
    // Changed by decision 94: the lock check is a check of the exact phase B
    // keys.
    fn stage_consume<B: TxnBackend<C, P, A, K>>(
        &mut self,
        backend: &B,
        op: SpaceConsume<C, P, A, K>,
    ) -> Result<StagedOp, SpaceTxnError> {
        self.ensure_open()?;
        let SpaceConsume {
            channels,
            patterns,
            continuation,
            persist,
            peeks,
            outcome,
            own,
        } = op;
        let group = self.admit_group(&channels, patterns.len())?;
        check_peeks(channels.len(), &peeks)?;
        let source = Consume::create(&channels, &patterns, &continuation, persist);
        let matcher = backend.matcher();
        let pattern_sizes: Vec<usize> = patterns
            .iter()
            .map(|pattern| matcher.pattern_size(pattern))
            .collect();
        let guard_size = matcher.guard_size(&continuation);
        // The cursor step of the consume (rules R3, R6 and R7 of the replay
        // design). A record end stages nothing.
        let fires = matches!(outcome, ConsumeOutcome::Fire { .. });
        let step = match self.cursor_step(backend, RSpaceOperationSource::Consume(&source), fires) {
            Ok(step) => step,
            Err(SpaceTxnError::RecordEnded) => {
                self.keep_ended(EndedOp::Consume {
                    source,
                    channels,
                    patterns,
                    continuation,
                    persist,
                    peeks,
                });
                return Err(SpaceTxnError::RecordEnded);
            }
            Err(error) => return Err(error),
        };
        let index = self.staged.len();
        match outcome {
            ConsumeOutcome::Park => {
                {
                    let store = &*self.store;
                    self.view.touch_continuations(&group);
                    for (channel_key, channel) in group.iter().zip(&channels) {
                        self.view.load_joins(store, channel_key, channel)?;
                    }
                }
                let waiting = WaitingContinuation {
                    patterns: patterns.clone(),
                    continuation: continuation.clone(),
                    persist,
                    peeks: peeks.clone(),
                    source: source.clone(),
                    pattern_sizes: pattern_sizes.clone(),
                    guard_size,
                };
                let effects = match self.view.park_in_view(&group, &channels, waiting) {
                    Ok(effects) => effects,
                    Err(error) => return Err(self.poison(error)),
                };
                let slot = self.take_step(step);
                self.staged.push(Staged {
                    own,
                    operation: StagedOperation::Consume(StagedConsume {
                        source: source.clone(),
                        channels,
                        patterns,
                        continuation,
                        persist,
                        peeks,
                        pattern_sizes,
                        guard_size,
                        fire: None,
                    }),
                    effects,
                    slot,
                });
                Ok(StagedOp {
                    index,
                    source: OpSource::Consume(source),
                    comm: None,
                })
            }
            ConsumeOutcome::Fire { data: candidates } => {
                let (positions, comm) = self.view.ready_fire(
                    backend,
                    &*self.store,
                    &group,
                    &channels,
                    &candidates,
                    (&source, &peeks),
                )?;
                let removed = removed_records(&candidates, &positions);
                let effects = match self.view.remove_records(&group, &candidates, &removed) {
                    Ok(effects) => effects,
                    Err(error) => return Err(self.poison(error)),
                };
                let slot = self.take_step(step);
                self.staged.push(Staged {
                    own,
                    operation: StagedOperation::Consume(StagedConsume {
                        source: source.clone(),
                        channels,
                        patterns,
                        continuation,
                        persist,
                        peeks,
                        pattern_sizes,
                        guard_size,
                        fire: Some(StagedConsumeFire {
                            group,
                            candidates,
                            comm: comm.clone(),
                            removed,
                        }),
                    }),
                    effects,
                    slot,
                });
                Ok(StagedOp {
                    index,
                    source: OpSource::Consume(source),
                    comm: Some(comm),
                })
            }
        }
    }
}

// Added by decision 102 (plan v4 C3b): the owned identity of the source
// `source`.
fn owned_source(source: RSpaceOperationSource<'_>) -> OpSource {
    match source {
        RSpaceOperationSource::Produce(produce) => OpSource::Produce(produce.clone()),
        RSpaceOperationSource::Consume(consume) => OpSource::Consume(consume.clone()),
    }
}

// Added by decision 102 (plan v4 C3b): whether `owned` is the identity of the
// source `source`.
fn same_source(owned: &OpSource, source: RSpaceOperationSource<'_>) -> bool {
    match (owned, source) {
        (OpSource::Produce(owned), RSpaceOperationSource::Produce(produce)) => owned == produce,
        (OpSource::Consume(owned), RSpaceOperationSource::Consume(consume)) => owned == consume,
        (OpSource::Produce(_), RSpaceOperationSource::Consume(_)) |
        (OpSource::Consume(_), RSpaceOperationSource::Produce(_)) => false,
    }
}

fn check_arity<C>(channels: &[C], patterns: usize) -> Result<(), SpaceTxnError> {
    match (channels.is_empty(), channels.len() == patterns) {
        (true, _) => Err(SpaceTxnError::InvalidOperation("channels must not be empty")),
        (false, false) => {
            Err(SpaceTxnError::InvalidOperation("channels and patterns differ in length"))
        }
        (false, true) => Ok(()),
    }
}

// `candidates[i]` binds the channel with key `group[i]`.
fn check_lined_up<C: Serialize, A: Clone>(
    group: &[Blake2b256Hash],
    candidates: &[ConsumeCandidate<C, A>],
) -> Result<(), SpaceTxnError> {
    let misaligned =
        SpaceTxnError::InvalidOperation("the candidates do not line up with the channels");
    if candidates.len() != group.len() {
        return Err(misaligned);
    }
    for (candidate, key) in candidates.iter().zip(group) {
        if channel_key(&candidate.channel)? != *key {
            return Err(misaligned);
        }
    }
    Ok(())
}

// The incoming candidate carries the produced record: its channel, source,
// original data and persistence. Changed by decision 103 (decision 118, U3
// (i) of decision 122): a produce fire has exactly one, or two or more when
// the datum is persistent (CR-11). Each one carries the channel of the
// produce, so each lies in the fired collection.
fn check_incoming<C: Serialize, A: Clone + Serialize>(
    candidates: &[ConsumeCandidate<C, A>],
    key: &Blake2b256Hash,
    source: &Produce,
    data: &A,
    persist: bool,
) -> Result<(), SpaceTxnError> {
    let source_bytes = record_bytes(source)?;
    let data_bytes = record_bytes(data)?;
    let mut incoming = 0usize;
    for candidate in candidates {
        match candidate.datum_index {
            -1 => {
                let carries = channel_key(&candidate.channel)? == *key &&
                    candidate.datum.persist == persist &&
                    record_bytes(&candidate.datum.source)? == source_bytes &&
                    record_bytes(&*candidate.removed_datum)? == data_bytes;
                if !carries {
                    return Err(SpaceTxnError::InvalidOperation(
                        "the incoming candidate does not carry the produced record",
                    ));
                }
                incoming += 1;
            }
            index if index < -1 => {
                return Err(SpaceTxnError::InvalidOperation("a candidate index is below -1"));
            }
            _ => {}
        }
    }
    match (incoming, persist) {
        (1, _) | (2.., true) => Ok(()),
        _ => Err(SpaceTxnError::InvalidOperation(
            "a produce fire needs one incoming candidate, or more of a persistent datum in its \
             collection",
        )),
    }
}

fn lookup_counters(
    counters: &BTreeMap<Produce, i32>,
    produces: &[Produce],
) -> BTreeMap<Produce, i32> {
    produces
        .iter()
        .map(|produce| (produce.clone(), counters.get(produce).copied().unwrap_or(0)))
        .collect()
}

/// A non-persistent produce increments the host counter without a check, so
/// commit refuses it before any effect when the counter is full.
pub(crate) fn counter_room(host: i32) -> Result<(), SpaceTxnError> {
    host.checked_add(1)
        .map(|_| ())
        .ok_or(SpaceTxnError::CounterOverflow)
}

/// The COMM of a staged fire from the live host counters, before any effect
/// of its operation. `counters` reads the host counters of the listed
/// produces. A listed non-persistent incoming produce counts once more,
/// because the host logs the produce, which steps its counter, before it
/// builds the COMM (section 3.6 of the substrate design). It must equal the
/// staged COMM.
pub(crate) fn live_comm<C, A: Clone>(
    candidates: &[ConsumeCandidate<C, A>],
    consume: &Consume,
    peeks: &BTreeSet<i32>,
    incoming: Option<&Produce>,
    counters: impl Fn(&[Produce]) -> BTreeMap<Produce, i32>,
    staged: &COMM,
) -> Result<COMM, SpaceTxnError> {
    let overflow = std::cell::Cell::new(false);
    let comm = COMM::new(candidates, consume.clone(), peeks.clone(), |produces| {
        let mut live = counters(produces);
        if let Some(count) = incoming.and_then(|produce| live.get_mut(produce)) {
            match count.checked_add(1) {
                Some(next) => *count = next,
                None => overflow.set(true),
            }
        }
        live
    });
    match (overflow.get(), comm == *staged) {
        (true, _) => Err(SpaceTxnError::CounterOverflow),
        (false, true) => Ok(comm),
        (false, false) => {
            Err(SpaceTxnError::Inconsistent("the COMM recomputed at commit differs from staging"))
        }
    }
}

/// Positions of the bound records in the live store (`claim_positions`):
/// the first byte-equal record not claimed by an earlier candidate. `keys[i]`
/// is the key of candidate `i`. The incoming candidate keeps `-1`.
pub(crate) fn committed_candidates<S, C, P, A, K>(
    store: &S,
    candidates: &[ConsumeCandidate<C, A>],
    keys: &[Blake2b256Hash],
) -> Result<Vec<ConsumeCandidate<C, A>>, SpaceTxnError>
where
    S: TxnStore<C, P, A, K> + ?Sized,
    C: Clone + Hash + Eq + Serialize,
    P: Clone,
    A: Clone + Serialize,
    K: Clone,
{
    let mut live: BTreeMap<&Blake2b256Hash, Vec<Arc<Datum<A>>>> = BTreeMap::new();
    for (candidate, key) in candidates.iter().zip(keys) {
        if candidate.datum_index >= 0 && !live.contains_key(key) {
            live.insert(key, store.data(&candidate.channel, key)?);
        }
    }
    let positions = claim_positions(
        candidates,
        keys,
        |key| live.get(key).map(Vec::as_slice),
        SpaceTxnError::Inconsistent("a bound record is absent from the hot store"),
    )?;
    let mut committed = Vec::with_capacity(candidates.len());
    for (candidate, position) in candidates.iter().zip(positions) {
        let mut candidate = candidate.clone();
        if let Some(position) = position {
            candidate.datum_index = i32::try_from(position)
                .map_err(|_| SpaceTxnError::Inconsistent("a record index exceeds i32"))?;
        }
        committed.push(candidate);
    }
    Ok(committed)
}

// FR-7': a live position located by the commit must equal the position of
// the entry in the staged view before the operation.
fn check_staged_position(live: Option<usize>, staged: usize) -> Result<(), SpaceTxnError> {
    match live == Some(staged) {
        true => Ok(()),
        false => {
            Err(SpaceTxnError::Inconsistent("the committed state differs from the staged view"))
        }
    }
}

/// The state check of FR-7' for the records that an operation removes:
/// before any effect, each one sits at the position where the staged view
/// held it. `committed` holds the live positions, `removed` the staged
/// `(candidate, position)` pairs.
pub(crate) fn check_removed_records<C, A: Clone>(
    committed: &[ConsumeCandidate<C, A>],
    removed: &[(usize, usize)],
) -> Result<(), SpaceTxnError> {
    for (candidate, position) in removed {
        let live = committed
            .get(*candidate)
            .and_then(|candidate| usize::try_from(candidate.datum_index).ok());
        check_staged_position(live, *position)?;
    }
    Ok(())
}

/// Index of the fired continuation in the live store, by bincode equality.
/// The comparison reads the shared continuations of the store. `keys` are
/// the channel keys of the group `channels`. The hot store keeps equal
/// continuations, so the entry at the staged position `staged` is the fired
/// one when it is equal. Otherwise the index is the first equal entry.
pub(crate) fn committed_continuation_index<S, C, P, A, K>(
    store: &S,
    channels: &[C],
    keys: &[Blake2b256Hash],
    continuation: &WaitingContinuation<P, K>,
    staged: usize,
) -> Result<i32, SpaceTxnError>
where
    S: TxnStore<C, P, A, K> + ?Sized,
    C: Clone + Hash + Eq + Serialize,
    P: Clone + Serialize,
    A: Clone,
    K: Clone + Serialize,
{
    let waiting = store.continuations(channels, keys)?;
    let at_staged = match waiting.get(staged) {
        Some(entry) => record_bytes(&**entry)? == record_bytes(continuation)?,
        None => false,
    };
    let position = match at_staged {
        true => staged,
        false => first_equal_continuation(&waiting, continuation)?.ok_or(
            SpaceTxnError::Inconsistent("the fired continuation is absent from the hot store"),
        )?,
    };
    i32::try_from(position)
        .map_err(|_| SpaceTxnError::Inconsistent("a continuation index exceeds i32"))
}

/// A staged produce fire located in the live store before any effect of its
/// operation: the COMM recomputed from the live counters, the index of a
/// non-persistent continuation, and the positions of the bound records. The
/// removed continuation and records sit where the staged view held them.
pub(crate) struct ReadyFire<C, P: Clone, A: Clone, K: Clone> {
    pub(crate) fire: StagedFire<C, P, A, K>,
    pub(crate) comm: COMM,
    pub(crate) continuation_index: Option<i32>,
    pub(crate) committed: Vec<ConsumeCandidate<C, A>>,
}

pub(crate) fn ready_produce_fire<S, C, P, A, K>(
    store: &S,
    fire: StagedFire<C, P, A, K>,
    incoming: Option<&Produce>,
    counters: impl Fn(&[Produce]) -> BTreeMap<Produce, i32>,
) -> Result<ReadyFire<C, P, A, K>, SpaceTxnError>
where
    S: TxnStore<C, P, A, K> + ?Sized,
    C: Clone + Hash + Eq + Serialize,
    P: Clone + Serialize,
    A: Clone + Serialize,
    K: Clone + Serialize,
{
    let comm = live_comm(
        &fire.candidates,
        &fire.continuation.source,
        &fire.continuation.peeks,
        incoming,
        counters,
        &fire.comm,
    )?;
    let continuation_index = match fire.continuation_position {
        None => None,
        Some(position) => {
            let live = committed_continuation_index(
                store,
                &fire.channels,
                &fire.group,
                &fire.continuation,
                position,
            )?;
            check_staged_position(usize::try_from(live).ok(), position)?;
            Some(live)
        }
    };
    let committed = committed_candidates(store, &fire.candidates, &fire.group)?;
    check_removed_records(&committed, &fire.removed)?;
    Ok(ReadyFire {
        fire,
        comm,
        continuation_index,
        committed,
    })
}

/// A staged consume fire located in the live store before any effect of
/// its operation. The removed records sit where the staged view held them.
pub(crate) struct ReadyConsumeFire<C, A: Clone> {
    pub(crate) fire: StagedConsumeFire<C, A>,
    pub(crate) comm: COMM,
    pub(crate) committed: Vec<ConsumeCandidate<C, A>>,
}

pub(crate) fn ready_consume_fire<S, C, P, A, K>(
    store: &S,
    fire: StagedConsumeFire<C, A>,
    consume: &Consume,
    peeks: &BTreeSet<i32>,
    counters: impl Fn(&[Produce]) -> BTreeMap<Produce, i32>,
) -> Result<ReadyConsumeFire<C, A>, SpaceTxnError>
where
    S: TxnStore<C, P, A, K> + ?Sized,
    C: Clone + Hash + Eq + Serialize,
    P: Clone,
    A: Clone + Serialize,
    K: Clone,
{
    let comm = live_comm(&fire.candidates, consume, peeks, None, counters, &fire.comm)?;
    let committed = committed_candidates(store, &fire.candidates, &fire.group)?;
    check_removed_records(&committed, &fire.removed)?;
    Ok(ReadyConsumeFire {
        fire,
        comm,
        committed,
    })
}

/// A staged produce whose fire, if any, is located in the live store.
pub(crate) struct ReadyProduce<C, P: Clone, A: Clone, K: Clone> {
    pub(crate) source: Produce,
    pub(crate) channel: C,
    pub(crate) data: A,
    pub(crate) persist: bool,
    pub(crate) size: usize,
    pub(crate) fire: Option<ReadyFire<C, P, A, K>>,
}

impl<C, P: Clone, A: Clone, K: Clone> ReadyProduce<C, P, A, K> {
    /// The view of the produce that the charges read.
    pub(crate) fn view(&self) -> SpaceOpView<'_, C, P, A, K> {
        SpaceOpView::Produce {
            source: &self.source,
            channel: &self.channel,
            data: &self.data,
            persist: self.persist,
        }
    }
}

/// Read-only commit checks of a staged produce, before any effect of the
/// operation: the channel's join groups are the ones staged against, a
/// non-persistent produce has counter room (`host_counter` is its live host
/// counter), and a fire is located in the live store with its COMM
/// recomputed from `counters`. The channel hash of the source is the store
/// identity of the channel, so the join read computes no key.
pub(crate) fn ready_produce<S, C, P, A, K>(
    store: &S,
    produce: StagedProduce<C, P, A, K>,
    host_counter: i32,
    counters: impl Fn(&[Produce]) -> BTreeMap<Produce, i32>,
) -> Result<ReadyProduce<C, P, A, K>, SpaceTxnError>
where
    S: TxnStore<C, P, A, K> + ?Sized,
    C: Clone + Hash + Eq + Serialize,
    P: Clone + Serialize,
    A: Clone + Serialize,
    K: Clone + Serialize,
{
    let StagedProduce {
        source,
        channel,
        data,
        persist,
        size,
        joins_at_start,
        fire,
    } = produce;
    let joins = store.joins(&channel, &source.channel_hash)?;
    if record_bytes(&joins)? != record_bytes(&joins_at_start)? {
        return Err(SpaceTxnError::Inconsistent("the join groups changed since staging"));
    }
    if !persist {
        counter_room(host_counter)?;
    }
    let fire = match fire {
        None => None,
        Some(fire) => {
            let incoming = match persist {
                true => None,
                false => Some(&source),
            };
            Some(ready_produce_fire(store, fire, incoming, counters)?)
        }
    };
    Ok(ReadyProduce {
        source,
        channel,
        data,
        persist,
        size,
        fire,
    })
}

/// A staged consume whose fire, if any, is located in the live store.
pub(crate) struct ReadyConsume<C, P: Clone, A: Clone, K: Clone> {
    pub(crate) source: Consume,
    pub(crate) channels: Vec<C>,
    pub(crate) patterns: Vec<P>,
    pub(crate) continuation: K,
    pub(crate) persist: bool,
    pub(crate) peeks: BTreeSet<i32>,
    pub(crate) pattern_sizes: Vec<usize>,
    pub(crate) guard_size: Option<GuardSize>,
    pub(crate) fire: Option<ReadyConsumeFire<C, A>>,
}

impl<C, P: Clone, A: Clone, K: Clone> ReadyConsume<C, P, A, K> {
    /// The view of the consume that the charges read.
    pub(crate) fn view(&self) -> SpaceOpView<'_, C, P, A, K> {
        SpaceOpView::Consume {
            source: &self.source,
            channels: &self.channels,
            patterns: &self.patterns,
            continuation: &self.continuation,
            persist: self.persist,
            peeks: &self.peeks,
        }
    }
}

/// Read-only commit checks of a staged consume, before any effect of the
/// operation: a fire is located in the live store with its COMM recomputed
/// from `counters`.
pub(crate) fn ready_consume<S, C, P, A, K>(
    store: &S,
    consume: StagedConsume<C, P, A, K>,
    counters: impl Fn(&[Produce]) -> BTreeMap<Produce, i32>,
) -> Result<ReadyConsume<C, P, A, K>, SpaceTxnError>
where
    S: TxnStore<C, P, A, K> + ?Sized,
    C: Clone + Hash + Eq + Serialize,
    P: Clone,
    A: Clone + Serialize,
    K: Clone,
{
    let StagedConsume {
        source,
        channels,
        patterns,
        continuation,
        persist,
        peeks,
        pattern_sizes,
        guard_size,
        fire,
    } = consume;
    let fire = match fire {
        None => None,
        Some(fire) => Some(ready_consume_fire(store, fire, &source, &peeks, counters)?),
    };
    Ok(ReadyConsume {
        source,
        channels,
        patterns,
        continuation,
        persist,
        peeks,
        pattern_sizes,
        guard_size,
        fire,
    })
}

/// Receipt of a fire from the host's `wrap_result`, whose result `i` belongs
/// to candidate `i` of the `candidates` candidates of the fire. Each result
/// keeps the flag of the host, so a non-persistent result tells the agent that
/// the fire removed or spent its datum (decision 45, Rule E).
pub(crate) fn fired_receipt<C, P, A, K>(
    comm: COMM,
    wrapped: MaybeConsumeResult<C, P, A, K>,
    candidates: usize,
    produce: Option<Produce>,
) -> Result<SpaceOpReceipt<C, P, A, K>, SpaceTxnError> {
    match wrapped {
        Some((continuation, results)) => {
            if results.len() != candidates {
                return Err(SpaceTxnError::Inconsistent(
                    "the host fire results do not line up with the candidates",
                ));
            }
            Ok(SpaceOpReceipt::Fired {
                comm,
                continuation,
                results,
                produce,
            })
        }
        None => Err(SpaceTxnError::Inconsistent("the host returned no fire result")),
    }
}

// The store steps of the host, `store_data`, `remove_matched_datum_and_join`,
// `store_waiting_continuation` and `store_persistent_data`, are private to
// ops_produce.rs and ops_consume.rs. So they are re-stated here over the
// public `HotStore` API, statement for statement. The two removal steps
// remove the highest index first, as the staged view does, so each index
// still names its record when one fire removes two records of one channel
// (risk R2 of the substrate design). Both rigged replay hosts remove
// records through the same two steps.

// ops_produce.rs `store_data`.
pub(crate) fn store_data<C, P, A, K>(store: &dyn HotStore<C, P, A, K>, channel: &C, datum: Datum<A>)
where
    C: Clone + Hash + Eq,
    P: Clone,
    A: Clone,
    K: Clone,
{
    store.put_datum(channel, datum);
}

// ops_produce.rs `remove_matched_datum_and_join`, highest index first.
pub(crate) fn remove_matched_datum_and_join<C, P, A, K>(
    store: &dyn HotStore<C, P, A, K>,
    channels: &[C],
    data_candidates: &[ConsumeCandidate<C, A>],
) where
    C: Clone + Hash + Eq,
    P: Clone,
    A: Clone,
    K: Clone,
{
    let mut sorted_candidates: Vec<_> = data_candidates.iter().collect();
    sorted_candidates.sort_by_key(|candidate| Reverse(candidate.datum_index));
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

// ops_consume.rs `store_waiting_continuation`.
pub(crate) fn store_waiting_continuation<C, P, A, K>(
    store: &dyn HotStore<C, P, A, K>,
    channels: Vec<C>,
    wc: WaitingContinuation<P, K>,
) where
    C: Clone + Hash + Eq,
    P: Clone,
    A: Clone,
    K: Clone,
{
    let _ = store.put_continuation(&channels, wc);
    for channel in channels.iter() {
        store.put_join(channel, &channels);
    }
}

// ops_consume.rs `store_persistent_data`, highest index first.
pub(crate) fn store_persistent_data<C, P, A, K>(
    store: &dyn HotStore<C, P, A, K>,
    data_candidates: &[ConsumeCandidate<C, A>],
) where
    C: Clone + Hash + Eq,
    P: Clone,
    A: Clone,
    K: Clone,
{
    let mut sorted_candidates: Vec<_> = data_candidates.iter().collect();
    sorted_candidates.sort_by_key(|candidate| Reverse(candidate.datum_index));
    for consume_candidate in sorted_candidates {
        if !consume_candidate.datum.persist {
            let _ = store.remove_datum(&consume_candidate.channel, consume_candidate.datum_index);
        }
    }
}

// Commits the staged operation `staged` under the order
// `sub_order(parent, ctx.index)` and correlates its staged effects with the
// events that it logged. The state check of the entries that it removes
// runs in `apply_op` (`ready_produce`, `ready_consume`) before any of its
// effects. Both checks cost O(changed entries) and run in every build
// profile, so debug and release commit identical results (FR-7').
async fn commit_operation<B, C, P, A, K>(
    backend: &B,
    store: &B::Store,
    parent: Option<&OperationOrder>,
    staged: Staged<C, P, A, K>,
    ctx: &mut OpCtx<'_, C, P, A, K>,
) -> Result<SpaceOpReceipt<C, P, A, K>, SpaceTxnError>
where
    B: TxnBackend<C, P, A, K>,
    C: Clone + Hash + Eq + Send + Sync,
    P: Clone + Send + Sync,
    A: Clone + Send + Sync,
    K: Clone + Send + Sync,
{
    let index = ctx.index;
    let Staged {
        operation,
        effects,
        own: _,
        slot,
    } = staged;
    let apply = async move {
        let mut events = Vec::with_capacity(2);
        let receipt = backend.apply_op(store, operation, slot.as_ref(), ctx, &mut events)?;
        check_event_correlation(index, &effects, &events)?;
        Ok(receipt)
    };
    match parent {
        Some(parent) => operation_context::scope(sub_order(parent, index), apply).await,
        None => apply.await,
    }
}

// Whether the staged operation `operation` is the operation `declared` that
// its job declared (rule R0 of the replay design).
fn is_declared<C, P: Clone, A: Clone, K: Clone>(
    declared: Option<&OpSource>,
    operation: &StagedOperation<C, P, A, K>,
) -> bool {
    match (declared, operation) {
        (Some(OpSource::Produce(declared)), StagedOperation::Produce(produce)) => {
            *declared == produce.source
        }
        (Some(OpSource::Consume(declared)), StagedOperation::Consume(consume)) => {
            *declared == consume.source
        }
        (Some(OpSource::Produce(_)), StagedOperation::Consume(_)) |
        (Some(OpSource::Consume(_)), StagedOperation::Produce(_)) |
        (None, _) => false,
    }
}

// Applies the staged operations of `core` in order (step 7 of a space job in
// the replay design). A commit under a parent order that already committed
// in this root evaluation fails before any effect. Then operation `i` runs
// under `sub_order(parent, i)`. Without an operation context the commit is
// not tracked and emits no sub-orders. A failure of operation `i` leaves
// operations `0..i` applied, as the equivalent host program would.
//
// The first operation of a space job is its job's own: the marked leading
// anchor, or the operation that its job declared (rule R0). In play the
// commit charges the search works of each operation (C1.5).
//
// In rigged replay the end rule of the replay design applies. Let k be the
// first staged operation without a row, or the operation at which the
// record ended. Without k the whole transaction commits. The record ends
// normally after the first operation when k is 1, the first operation is
// the marked leading anchor, its row is stored, and it parked (rules R6
// and R7). After such an anchor the cursor is `Free`, so k is 1 whenever
// the staging went on past the anchor.
// Otherwise the operations before k commit, and the issue of operation k is
// charged. When the record of k ended at its COMM row, the IO row of k also
// commits, with no store and no fire (step 7 of a space job). Then the job
// keeps a cut ticket (`RecordCut`). An issue charge that fails keeps its
// error (rule R3).
async fn commit_staged<B, C, P, A, K>(
    backend: &B,
    core: &mut TxnCore<B::Store, C, P, A, K>,
    registration: &TxnRegistration,
    wakers: &mut Vec<ReplayWaker>,
) -> Result<SpaceTxnReceipt<C, P, A, K>, SpaceTxnError>
where
    B: TxnBackend<C, P, A, K>,
    C: Clone + Debug + Serialize + Hash + Eq + Send + Sync + 'static,
    P: Clone + Debug + Serialize + Send + Sync + 'static,
    A: Clone + Debug + Serialize + Send + Sync + 'static,
    K: Clone + Debug + Serialize + Send + Sync + 'static,
{
    let store = Arc::clone(&core.store);
    if !Arc::ptr_eq(&store, &backend.store()) {
        return Err(SpaceTxnError::StoreSwapped);
    }
    let staged = std::mem::take(&mut core.staged);
    let rigged = core.mode.is_rigged();
    let end = match rigged {
        false => None,
        true => staged
            .iter()
            .position(|entry| entry.slot.is_none())
            .or_else(|| core.ended.as_ref().map(|_| staged.len())),
    };
    let committed = end.unwrap_or(staged.len());
    if rigged && core.ready.is_none() && (committed > 0 || end.is_some()) {
        return Err(SpaceTxnError::InvalidOperation(
            "a rigged replay transaction commits after CHECK-READY",
        ));
    }
    if core.footprint_key.is_some() && end != Some(0) {
        let own_first = staged.first().is_some_and(|first| {
            first.own &&
                (core.leading_anchor || is_declared(core.declared.as_ref(), &first.operation))
        });
        if !own_first {
            return Err(SpaceTxnError::InvalidOperation(
                "the first operation of a space transaction is not its job's own",
            ));
        }
    }
    let parent = operation_context::current();
    if let Some(parent) = &parent {
        registration.admit_parent(parent, &store)?;
    }
    let parent = parent.as_ref();
    let prices_searches = core
        .charges
        .as_deref()
        .is_some_and(|charges| charges.prices_searches());
    let mut works = match prices_searches {
        true => {
            let operations: Vec<&StagedOperation<C, P, A, K>> = staged
                .iter()
                .take(committed)
                .map(|entry| &entry.operation)
                .collect();
            backend.search_works(&*store, &operations)?
        }
        false => Vec::new(),
    }
    .into_iter();
    let first_stored = matches!(
        staged.first().and_then(|entry| entry.slot.as_ref()),
        Some(RecordedRow {
            outcome: RowOutcome::Stored,
            ..
        })
    );
    let mut ops = Vec::with_capacity(committed);
    let mut rows = staged.into_iter();
    for (index, entry) in rows.by_ref().take(committed).enumerate() {
        let mut ctx = OpCtx {
            index,
            charges: core.charges.as_deref_mut(),
            works: works.next().unwrap_or_default(),
            wakers: &mut *wakers,
        };
        let receipt = commit_operation(backend, &*store, parent, entry, &mut ctx).await?;
        ops.push(receipt);
    }
    let Some(end) = end else {
        return Ok(SpaceTxnReceipt { ops });
    };
    let normal = end == 1 &&
        core.leading_anchor &&
        first_stored &&
        matches!(ops.first(), Some(SpaceOpReceipt::Parked { .. }));
    if normal {
        return Ok(SpaceTxnReceipt { ops });
    }
    let ended = rows.next();
    let view = match (&ended, core.ended.as_ref()) {
        (Some(entry), _) => entry.operation.view(),
        (None, Some(ended)) => ended.view(),
        (None, None) => {
            return Err(SpaceTxnError::Inconsistent("the record ended at no operation"));
        }
    };
    if let Some(charges) = core.charges.as_deref_mut() {
        charges.issue(end, view)?;
    }
    if let (None, Some(op), Some(at)) = (&ended, core.ended.as_ref(), core.ended_io) {
        let mut ctx = OpCtx {
            index: end,
            charges: None,
            works: Vec::new(),
            wakers: &mut *wakers,
        };
        backend.commit_io_row(op.view(), at, &mut ctx)?;
    }
    let (job, base) = core
        .ready
        .clone()
        .ok_or(SpaceTxnError::Inconsistent("a cut record has no first row"))?;
    backend.cut(ReplayTicket {
        job,
        position: Some(base),
        missing: Vec::new(),
    })?;
    Err(SpaceTxnError::RecordCut)
}

// What an open transaction holds: the striped locks of `begin` and its
// registration with the handle. The fields drop in order: the locks, then
// the registration.
struct HeldTxn {
    _phase_a: ChannelLockGuard,
    phase_b: Option<ChannelLockGuard>,
    registration: TxnRegistration,
}

/// Added by decision 90 (item 3.10, and decision 91 SQ-4): the striped locks
/// and the registration of a committed transaction
/// ([`SpaceTxn::commit_holding`]), with the wakers of the jobs that its rows
/// made ready in rigged replay. The commit has applied its operations, and
/// no other transaction can take a stripe of the transaction until the hold
/// drops. While the hold lives, the task still holds an open transaction of
/// its handle, so it begins no other transaction of that handle. When the
/// hold drops, the locks and the registration drop first, and then each
/// waker runs (AFTER-COMMIT of the replay design).
pub struct TxnHold {
    held: Option<HeldTxn>,
    wakers: Vec<ReplayWaker>,
}

impl TxnHold {
    /// The hold of a transaction that holds no lock.
    pub fn released() -> Self {
        Self {
            held: None,
            wakers: Vec::new(),
        }
    }
}

impl Drop for TxnHold {
    fn drop(&mut self) {
        drop(self.held.take());
        for waker in self.wakers.drain(..) {
            waker();
        }
    }
}

/// The transaction of every host mode: a staging core, the mode's backend,
/// and what `begin` holds until commit, a fail-closed error, or drop.
pub(crate) struct HostTxn<B, C, P, A, K>
where
    B: TxnBackend<C, P, A, K>,
    C: Clone + Hash + Eq,
    P: Clone,
    A: Clone,
    K: Clone,
{
    core: TxnCore<B::Store, C, P, A, K>,
    backend: B,
    held: Option<HeldTxn>,
}

impl<B, C, P, A, K> HostTxn<B, C, P, A, K>
where
    B: TxnBackend<C, P, A, K>,
    C: Clone + Hash + Eq,
    P: Clone,
    A: Clone,
    K: Clone,
{
    /// A transaction of `backend` over `store`, the current store of its
    /// host.
    ///
    /// Changed by decision 94: the transaction holds phase A (`phase_a`) over
    /// its own lock keys `lock_keys`. It covers no channel until
    /// [`SpaceTxn::lock_phase_b`] takes phase B.
    pub(crate) fn new(
        mode: SpaceMode,
        backend: B,
        store: Arc<B::Store>,
        installed: BTreeSet<Blake2b256Hash>,
        lock_keys: Vec<C>,
        phase_a: ChannelLockGuard,
        registration: TxnRegistration,
    ) -> Self {
        Self {
            core: TxnCore {
                mode,
                store,
                installed,
                lock_keys,
                coverage: LockCoverage::default(),
                footprint_key: None,
                view: TxnView::default(),
                staged: Vec::new(),
                cursor: ReplayCursor::Unread,
                pending: None,
                declared: None,
                leading_anchor: false,
                ready: None,
                ended: None,
                ended_io: None,
                charges: None,
                finished: false,
            },
            backend,
            held: Some(HeldTxn {
                _phase_a: phase_a,
                phase_b: None,
                registration,
            }),
        }
    }

    // A transaction that failed closed releases its locks and its
    // registration at once.
    fn release_if_finished(&mut self) {
        if self.core.finished {
            self.held = None;
        }
    }
}

#[async_trait]
impl<B, C, P, A, K> SpaceTxn<C, P, A, K> for HostTxn<B, C, P, A, K>
where
    B: TxnBackend<C, P, A, K>,
    C: Clone + Debug + Serialize + Hash + Eq + Send + Sync + 'static,
    P: Clone + Debug + Serialize + Send + Sync + 'static,
    A: Clone + Debug + Serialize + Send + Sync + 'static,
    K: Clone + Debug + Serialize + Send + Sync + 'static,
{
    fn mode(&self) -> SpaceMode { self.core.mode }

    fn data(&mut self, channel: &C) -> Result<&[Arc<Datum<A>>], SpaceTxnError> {
        self.core.read_data(channel)
    }

    fn continuations(
        &mut self,
        channels: &[C],
    ) -> Result<&[Arc<WaitingContinuation<P, K>>], SpaceTxnError> {
        self.core.read_continuations(channels)
    }

    fn joins(&mut self, channel: &C) -> Result<&[Vec<C>], SpaceTxnError> {
        self.core.read_joins(channel)
    }

    fn produce_counters(
        &mut self,
        produces: &[Produce],
    ) -> Result<BTreeMap<Produce, i32>, SpaceTxnError> {
        let mut counters = BTreeMap::new();
        for produce in produces {
            let count = self.core.view.view_counter(&self.backend, produce)?;
            counters.insert(produce.clone(), count);
        }
        Ok(counters)
    }

    // The recorded row of `source` at the cursor (rules CR-4 and CR-5). A
    // stored row names no COMM, and a matched row names its COMM. No row
    // gives `None`. The cursor `Free` names no COMM for any operation, because
    // the record of the job holds no later row (rule R5).
    fn recorded_comms(&mut self, source: RSpaceOperationSource<'_>) -> Option<Vec<COMM>> {
        match (self.core.mode, self.core.cursor) {
            (SpaceMode::Play, _) => None,
            (SpaceMode::Replay | SpaceMode::Reporting, ReplayCursor::Free) => Some(Vec::new()),
            (
                SpaceMode::Replay | SpaceMode::Reporting,
                ReplayCursor::Unread |
                ReplayCursor::Anchored(_) |
                ReplayCursor::Following(_) |
                ReplayCursor::Ended,
            ) => match self.core.pending_row(&self.backend, source)?.outcome {
                RowOutcome::Stored => Some(Vec::new()),
                RowOutcome::Matched { comm, .. } => Some(vec![comm]),
            },
        }
    }

    // The replay admission of rule R5 of the replay design: the COMM names
    // the source of the record. A persistent record is admitted. For another
    // record, the repetition that the COMM records equals the staged counter
    // of its source, plus one for the incoming produce.
    fn admits(
        &mut self,
        comm: &COMM,
        datum: &Datum<A>,
        incoming: bool,
    ) -> Result<bool, SpaceTxnError> {
        match self.core.mode {
            SpaceMode::Play => Ok(true),
            SpaceMode::Replay | SpaceMode::Reporting => {
                if !comm.produces.contains(&datum.source) {
                    return Ok(false);
                }
                if datum.persist {
                    return Ok(true);
                }
                let recorded = comm.times_repeated.get(&datum.source).copied().unwrap_or(0);
                let staged = self.core.view.view_counter(&self.backend, &datum.source)?;
                let expected = match incoming {
                    true => staged
                        .checked_add(1)
                        .ok_or(SpaceTxnError::CounterOverflow)?,
                    false => staged,
                };
                Ok(expected == recorded)
            }
        }
    }

    fn produce(&mut self, op: SpaceProduce<C, P, A, K>) -> Result<StagedOp, SpaceTxnError> {
        let staged = self.core.stage_produce(&self.backend, op);
        self.release_if_finished();
        staged
    }

    fn consume(&mut self, op: SpaceConsume<C, P, A, K>) -> Result<StagedOp, SpaceTxnError> {
        let staged = self.core.stage_consume(&self.backend, op);
        self.release_if_finished();
        staged
    }

    // Added by decision 94: phase B over the own lock keys and the scope keys,
    // in one sorted call of the backend. The coverage holds the exact keys.
    async fn lock_phase_b(&mut self, scope_keys: &[C]) -> Result<(), SpaceTxnError> {
        self.core.ensure_open()?;
        let held = self.held.as_mut().ok_or(SpaceTxnError::Finished)?;
        if held.phase_b.is_some() {
            return Err(SpaceTxnError::InvalidOperation("the transaction already holds phase B"));
        }
        let mut keys = Vec::with_capacity(self.core.lock_keys.len() + scope_keys.len());
        keys.extend(self.core.lock_keys.iter().cloned());
        keys.extend(scope_keys.iter().cloned());
        let coverage = LockCoverage::of(&keys)?;
        let hashes: Vec<u64> = keys.iter().map(striped_locks::channel_hash).collect();
        let guard = self.backend.lock_phase_b(&hashes).await?;
        held.phase_b = Some(guard);
        self.core.coverage = coverage;
        Ok(())
    }

    // Added by decision 92: the footprint key is one of the own lock keys, so
    // both phases hold it.
    fn set_footprint_key(&mut self, key: C) -> Result<(), SpaceTxnError> {
        self.core.ensure_open()?;
        if self.core.footprint_key.is_some() {
            return Err(SpaceTxnError::InvalidOperation("the footprint key is already set"));
        }
        let wanted = channel_key(&key)?;
        for lock_key in &self.core.lock_keys {
            if channel_key(lock_key)? == wanted {
                self.core.footprint_key = Some(key);
                return Ok(());
            }
        }
        Err(SpaceTxnError::InvalidOperation("the footprint key is not an own lock key"))
    }

    // Rule R0 of the replay design: the declaration comes before the view
    // reads a channel other than the config channel `config`.
    fn declare_own(&mut self, source: OpSource, config: &C) -> Result<(), SpaceTxnError> {
        self.core.ensure_open()?;
        if self.core.declared.is_some() {
            return Err(SpaceTxnError::InvalidOperation(
                "the job already declared its own operation",
            ));
        }
        let config = channel_key(config)?;
        if self.core.view.loaded_beyond(&config) {
            return Err(SpaceTxnError::InvalidOperation(
                "the job declares its own operation after a read other than its config",
            ));
        }
        self.core.declared = Some(source);
        Ok(())
    }

    // CHECK-READY of the replay design. The lock-key set of the job is the
    // coverage of phase B. The job key holds the anchor `anchor` and the
    // declared operation.
    fn check_ready(&mut self, anchor: Option<&Consume>) -> Result<(), SpaceTxnError> {
        self.core.ensure_open()?;
        match self.core.mode {
            SpaceMode::Play => return Ok(()),
            SpaceMode::Replay | SpaceMode::Reporting => {}
        }
        if !self
            .held
            .as_ref()
            .is_some_and(|held| held.phase_b.is_some())
        {
            return Err(SpaceTxnError::InvalidOperation("CHECK-READY runs after phase B"));
        }
        let job = JobKey {
            anchor: anchor.map(|consume| consume.hash.clone()),
            declared: self
                .core
                .declared
                .as_ref()
                .map(|source| source.hash().clone()),
        };
        if job.anchor.is_none() && job.declared.is_none() {
            return Err(SpaceTxnError::InvalidOperation(
                "CHECK-READY needs the anchor or the declared operation of the job",
            ));
        }
        match self
            .backend
            .check_ready(job.clone(), self.core.coverage.keys())?
        {
            Some(base) => {
                self.core.ready = Some((job, base));
                Ok(())
            }
            None => Err(SpaceTxnError::Inconsistent("rigged replay located no first row")),
        }
    }

    fn play_order(&mut self, order: Vec<usize>) -> Result<Vec<usize>, SpaceTxnError> {
        self.core.ensure_open()?;
        self.backend.play_order(order)
    }

    fn set_charges(&mut self, charges: Box<dyn SpaceOpCharges<C, P, A, K>>) {
        self.core.charges = Some(charges);
    }

    // The COMMs of the staged fires, in staged order. A produce fire reads
    // the continuation of its waiter, and a consume fire its own
    // continuation.
    fn staged_comms(&self) -> Vec<StagedComm<'_, A, K>> {
        let mut comms = Vec::<StagedComm<'_, A, K>>::with_capacity(self.core.staged.len());
        comms.extend(
            self.core
                .staged
                .iter()
                .enumerate()
                .filter_map(|(index, entry)| match &entry.operation {
                    StagedOperation::Produce(produce) => {
                        produce.fire.as_ref().map(|fire| StagedComm {
                            index,
                            continuation: &fire.continuation.continuation,
                            removed: fire
                                .candidates
                                .iter()
                                .map(|candidate| &*candidate.removed_datum)
                                .collect(),
                            channels: fire.channels.len(),
                            comm: &fire.comm,
                        })
                    }
                    StagedOperation::Consume(consume) => {
                        consume.fire.as_ref().map(|fire| StagedComm {
                            index,
                            continuation: &consume.continuation,
                            removed: fire
                                .candidates
                                .iter()
                                .map(|candidate| &*candidate.removed_datum)
                                .collect(),
                            channels: consume.channels.len(),
                            comm: &fire.comm,
                        })
                    }
                }),
        );
        comms
    }

    // Added by decision 92: the staged view starts again from the store, which
    // the locks keep unchanged. The cursor starts again at the first row of
    // the job, so the next stage call takes that row.
    fn discard_staged(&mut self) -> Result<(), SpaceTxnError> {
        self.core.ensure_open()?;
        self.core.staged.clear();
        self.core.view = TxnView::default();
        self.core.cursor = ReplayCursor::Unread;
        self.core.pending = None;
        self.core.leading_anchor = false;
        self.core.ended = None;
        self.core.ended_io = None;
        Ok(())
    }

    // Rule CR-5: the only staged operation is the leading anchor. In rigged
    // replay the cursor that follows a matched row of the anchor becomes
    // `Anchored`. The cursor that follows a stored row of the anchor becomes
    // `Free`, because the record of the job ends after that row (rules R6 and
    // R7).
    fn mark_leading_anchor(&mut self) {
        if self.core.staged.len() == 1 {
            self.core.leading_anchor = true;
            let stored = matches!(
                self.core
                    .staged
                    .first()
                    .and_then(|entry| entry.slot.as_ref()),
                Some(RecordedRow {
                    outcome: RowOutcome::Stored,
                    ..
                })
            );
            match (self.core.cursor, stored) {
                (ReplayCursor::Following(_), true) => self.core.cursor = ReplayCursor::Free,
                (ReplayCursor::Following(last), false) => {
                    self.core.cursor = ReplayCursor::Anchored(last)
                }
                (
                    ReplayCursor::Unread |
                    ReplayCursor::Anchored(_) |
                    ReplayCursor::Free |
                    ReplayCursor::Ended,
                    _,
                ) => {}
            }
        }
    }

    async fn commit(&mut self) -> Result<SpaceTxnReceipt<C, P, A, K>, SpaceTxnError> {
        self.commit_holding().await.map(|(receipt, hold)| {
            drop(hold);
            receipt
        })
    }

    // Added by decision 90 (item 3.10, and decision 91 SQ-4): a failed commit
    // drops its hold on the error path, so it releases its stripes at once
    // and then runs the wakers of the rows that it committed. A successful
    // commit returns the hold.
    async fn commit_holding(
        &mut self,
    ) -> Result<(SpaceTxnReceipt<C, P, A, K>, TxnHold), SpaceTxnError> {
        self.core.ensure_open()?;
        let held = self.held.take().ok_or(SpaceTxnError::Finished)?;
        self.core.finished = true;
        self.core.view.count_delta.clear();
        let mut wakers = Vec::new();
        let committed =
            commit_staged(&self.backend, &mut self.core, &held.registration, &mut wakers).await;
        let hold = TxnHold {
            held: Some(held),
            wakers,
        };
        match committed {
            Ok(receipt) => Ok((receipt, hold)),
            Err(error) => {
                drop(hold);
                Err(error)
            }
        }
    }
}

/// Records in `channel`'s data leaf at the history root (the outer frame).
pub(crate) fn root_leaf_records<C, P, A, K>(
    reader: &dyn HistoryReader<Blake2b256Hash, C, P, A, K>,
    channel: &C,
) -> Result<u64, SpaceTxnError>
where
    C: Clone + Serialize,
    P: Clone,
    A: Clone,
    K: Clone,
{
    let records = reader
        .get_data_proj_binary(&channel_key(channel)?)
        .map_err(RSpaceError::from)?;
    Ok(records.len() as u64)
}

/// Distinct swept channels by key; the first value given for a key wins.
pub(crate) fn sweep_channels<C: Clone + Serialize>(
    channels: &[C],
) -> Result<BTreeMap<Blake2b256Hash, C>, SpaceTxnError> {
    let mut swept = BTreeMap::new();
    for channel in channels {
        swept
            .entry(channel_key(channel)?)
            .or_insert_with(|| channel.clone());
    }
    Ok(swept)
}

/// The groups that the validation of a volatile sweep checks, by group key:
/// the group of each swept channel, and every join group of a swept channel.
pub(crate) type SweptGroups<C> = BTreeMap<Vec<Blake2b256Hash>, Vec<C>>;

/// The read-only validation of a volatile sweep: no channel is installed,
/// every stored join group of a swept channel is canonical and holds only
/// swept channels, and no swept key has a leaf at the history root. Every
/// mode validates with it before any effect.
///
/// Changed by the base change to ca-canary (owner ruling B10): the data-only
/// sweep removes no group, so the validation returns no swept groups.
pub(crate) fn plan_sweep<S, C, P, A, K>(
    store: &S,
    reader: &dyn HistoryReader<Blake2b256Hash, C, P, A, K>,
    installed: &BTreeSet<Blake2b256Hash>,
    channels: &BTreeMap<Blake2b256Hash, C>,
) -> Result<(), SpaceTxnError>
where
    S: TxnStore<C, P, A, K> + ?Sized,
    C: Clone + Serialize + Hash + Eq,
    P: Clone,
    A: Clone,
    K: Clone,
{
    if channels.keys().any(|key| installed.contains(key)) {
        return Err(SpaceTxnError::InstalledChannel);
    }
    let mut groups: SweptGroups<C> = BTreeMap::new();
    for (key, channel) in channels {
        groups.insert(vec![key.clone()], vec![channel.clone()]);
        for group in store.joins(channel, key)? {
            let group_key = group_identity(&group)?;
            require_canonical(&group_key)?;
            groups.insert(group_key, group);
        }
    }
    if groups
        .keys()
        .any(|group| group.iter().any(|key| !channels.contains_key(key)))
    {
        return Err(SpaceTxnError::SweepCrossesDurable);
    }
    for key in channels.keys() {
        let persisted = !reader
            .get_data_proj_binary(key)
            .map_err(RSpaceError::from)?
            .is_empty() ||
            !reader
                .get_joins_proj_binary(key)
                .map_err(RSpaceError::from)?
                .is_empty();
        if persisted {
            return Err(SpaceTxnError::SweepTouchesPersisted);
        }
    }
    for group_key in groups.keys() {
        let persisted = !reader
            .get_continuations_proj_binary(&hash_from_hashes(group_key))
            .map_err(RSpaceError::from)?
            .is_empty();
        if persisted {
            return Err(SpaceTxnError::SweepTouchesPersisted);
        }
    }
    Ok(())
}

/// The residue check of a volatile sweep: after its effects, every swept
/// channel holds no data.
pub(crate) fn check_swept<S, C, P, A, K>(
    store: &S,
    channels: &BTreeMap<Blake2b256Hash, C>,
) -> Result<(), SpaceTxnError>
where
    S: TxnStore<C, P, A, K> + ?Sized,
    C: Clone + Hash + Eq,
    P: Clone,
    A: Clone,
    K: Clone,
{
    let residue = SpaceTxnError::Inconsistent("the volatile sweep left residue");
    for (key, channel) in channels {
        if !store.data(channel, key)?.is_empty() {
            return Err(residue);
        }
    }
    // Turned off by the base change to ca-canary (owner ruling B10, the
    // data-only sweep): join entries and waiting continuations stay, so they
    // are no residue.
    // for (key, channel) in channels {
    //     if !store.joins(channel, key)?.is_empty() {
    //         return Err(residue);
    //     }
    // }
    // for (group_key, group) in groups {
    //     if !store.continuations(group, group_key)?.is_empty() {
    //         return Err(residue);
    //     }
    // }
    Ok(())
}

/// The volatile sweep of a hot store, in play, replay and reporting. The
/// validation of [`plan_sweep`] runs first. Then the data of each swept
/// channel is removed through the hot store, so its data key ends empty.
/// The report counts the swept channels and the removed records.
///
/// Changed by the base change to ca-canary (owner ruling B10): the sweep is
/// the data-only sweep of ca-canary (`rspace/ops_sweep.rs`). Waiting
/// continuations and join entries stay. The merger of ca-canary looks up the
/// join record of each logged consume in the pre-state or the post-state
/// (`merger/state_change.rs`). Without that record, the merge fails.
pub(crate) fn sweep_volatile_channels<C, P, A, K>(
    hot: &dyn HotStore<C, P, A, K>,
    reader: &dyn HistoryReader<Blake2b256Hash, C, P, A, K>,
    installed: &BTreeSet<Blake2b256Hash>,
    channels: &BTreeMap<Blake2b256Hash, C>,
) -> Result<SweepReport, SpaceTxnError>
where
    C: Clone + Serialize + Hash + Eq + 'static,
    P: Clone + 'static,
    A: Clone + 'static,
    K: Clone + 'static,
{
    plan_sweep(hot, reader, installed, channels)?;
    let mut report = SweepReport {
        channels: channels.len(),
        ..SweepReport::default()
    };
    // Turned off by the base change to ca-canary (owner ruling B10, the
    // data-only sweep): the removal of the waiting continuations of the swept
    // groups and of the join entries of the swept channels. The merger of
    // ca-canary needs the join record of each logged consume.
    // for group in groups.values() {
    //     let waiting = hot.get_continuations_arc(group).len();
    //     for index in (0..waiting).rev() {
    //         let index = i32::try_from(index).map_err(|_| {
    //             SpaceTxnError::Inconsistent(
    //                 "a continuation index exceeds i32",
    //             )
    //         })?;
    //         hot.remove_continuation(group, index).ok_or(
    //             SpaceTxnError::Inconsistent(
    //                 "a swept continuation could not be removed",
    //             ),
    //         )?;
    //         report.continuations += 1;
    //         on_continuation_removed();
    //     }
    // }
    // for channel in channels.values() {
    //     let joined = hot.get_joins(channel);
    //     for group in &joined {
    //         hot.remove_join(channel, group);
    //     }
    //     let removed = joined
    //         .len()
    //         .checked_sub(hot.get_joins(channel).len())
    //         .ok_or(SpaceTxnError::Inconsistent(
    //             "the volatile sweep added a join",
    //         ))?;
    //     report.joins += removed;
    // }
    for channel in channels.values() {
        let records = hot.get_data_arc(channel).len();
        for index in (0..records).rev() {
            let index = i32::try_from(index)
                .map_err(|_| SpaceTxnError::Inconsistent("a record index exceeds i32"))?;
            hot.remove_datum(channel, index)?;
            report.data += 1;
        }
    }
    check_swept(hot, channels)?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use std::cmp::Ordering;
    use std::task::Poll;

    use super::*;
    use crate::rspace::hashing::stable_hash_provider::{hash, hash_from_vec};

    fn wk(
        channels: &[&str],
        continuation: &str,
        peeks: BTreeSet<i32>,
    ) -> WaitingContinuation<String, String> {
        let channels: Vec<String> = channels.iter().map(|c| c.to_string()).collect();
        let patterns = vec!["_".to_string(); channels.len()];
        let pattern_sizes = vec![1; channels.len()];
        WaitingContinuation::create(
            &channels,
            &patterns,
            &continuation.to_string(),
            false,
            peeks,
            pattern_sizes,
            None,
        )
    }

    fn parent(prefix: Vec<(u64, u64)>) -> OperationOrder {
        OperationOrder {
            session: [7; 32],
            path: CausalPath::from(prefix),
        }
    }

    fn names(values: &[&str]) -> Vec<String> { values.iter().map(|v| v.to_string()).collect() }

    // The channels of `values` sorted into canonical order.
    fn canonical(values: &[&str]) -> Vec<String> {
        let mut channels = names(values);
        channels.sort_by_key(hash);
        channels
    }

    // The reference order of DR-75: the indices of `values` sorted by source
    // hash, then by the digest of the candidate, then by index. It digests
    // every candidate. So it checks that the canonical order, which digests
    // only the members of a tie run, gives the same order.
    fn reference_order<D: CandidateSource + Serialize>(values: &[D]) -> Vec<usize> {
        let mut keyed = Vec::with_capacity(values.len());
        keyed.extend(
            values.iter().enumerate().map(|(index, value)| {
                (value.source_hash().clone(), candidate_digest(value), index)
            }),
        );
        keyed.sort_unstable();
        keyed.into_iter().map(|(_, _, index)| index).collect()
    }

    // A record whose source produce has the hash `[source; 32]` on the
    // channel hash `[0; 32]`.
    fn datum_with_source(a: Vec<u8>, source: u8, persist: bool) -> Datum<Vec<u8>> {
        let size = a.len();
        Datum {
            a,
            persist,
            source: Produce::new(
                Blake2b256Hash(vec![0; 32]),
                Blake2b256Hash(vec![source; 32]),
                persist,
            ),
            size,
        }
    }

    // Records over a small source domain, so tie runs of equal source hashes
    // occur often. The members of a tie run differ in payload, persistence,
    // or the output that `Produce.hash` omits.
    fn candidate_strategy() -> impl proptest::strategy::Strategy<Value = Vec<Datum<Vec<u8>>>> {
        use proptest::prelude::*;
        prop::collection::vec(
            (0u8..3, any::<bool>(), prop::collection::vec(any::<u8>(), 0..6), any::<bool>()),
            0..24,
        )
        .prop_map(|rows| {
            rows.into_iter()
                .map(|(source, persist, payload, nondeterministic)| {
                    let mut datum = datum_with_source(payload.clone(), source, persist);
                    if nondeterministic {
                        datum.source = datum.source.mark_as_non_deterministic(vec![payload]);
                    }
                    datum
                })
                .collect()
        })
    }

    proptest::proptest! {
        // DR-75 (decision 41): the order of a space agent is the reference
        // order, also with tie runs of equal source hashes. The order of the
        // stored records and one more record is the order of the list that
        // holds the record last.
        #[test]
        fn canonical_data_order_is_the_reference_order(data in candidate_strategy()) {
            proptest::prop_assert_eq!(canonical_data_order(&data), reference_order(&data));
            if let Some((extra, stored)) = data.split_last() {
                proptest::prop_assert_eq!(
                    canonical_data_order_with(stored, extra),
                    reference_order(&data)
                );
            }
        }
    }

    // The last two waiters have one source consume, because the source does
    // not hold the peeks. So they form a tie run that the digest settles.
    #[test]
    fn canonical_continuation_order_is_the_reference_order() {
        let waiters = vec![
            wk(&["a"], "k3", BTreeSet::new()),
            wk(&["a"], "k1", BTreeSet::new()),
            wk(&["a"], "k2", BTreeSet::from([0])),
            wk(&["a"], "k2", BTreeSet::new()),
        ];
        assert_eq!(waiters[2].source.hash, waiters[3].source.hash);
        assert_eq!(canonical_continuation_order(&waiters), reference_order(&waiters));
        assert_eq!(
            canonical_continuation_order(&[] as &[WaitingContinuation<String, String>]),
            Vec::<usize>::new()
        );
    }

    // A sub-order sorts after its parent operation and before the parent's
    // next step, and consecutive sub-orders are increasing.
    #[test]
    fn sub_order_sorts_between_parent_and_next_step() {
        let participant = vec![(3, 1), (0, 0)];
        let mut operation = participant.clone();
        operation.push((5, 0));
        let mut next_step = participant.clone();
        next_step.push((6, 0));
        let mut next_split = participant;
        next_split.push((6, 1));
        let operation = parent(operation);
        let mut previous = operation.clone();
        for index in 0..8 {
            let sub = sub_order(&operation, index);
            assert_eq!(previous.cmp(&sub), Ordering::Less, "sub-order {}", index);
            assert_eq!(sub.cmp(&parent(next_step.clone())), Ordering::Less);
            assert_eq!(sub.cmp(&parent(next_split.clone())), Ordering::Less);
            assert_eq!(sub.session, operation.session);
            assert_eq!(sub.path.to_vec().len(), operation.path.to_vec().len() + 1);
            previous = sub;
        }
    }

    // No ReductionContext order (tags 0 and 1 only) equals a sub-order: the
    // last segment of a sub-order carries tag 2.
    #[test]
    fn sub_order_never_equals_a_reduction_path() {
        let operation = parent(vec![(1, 0), (2, 1), (0, 0), (4, 0)]);
        for index in 0..4u64 {
            let sub = sub_order(&operation, index as usize);
            let segments = sub.path.to_vec();
            assert_eq!(segments.last(), Some(&(index, SUB_OPERATION_TAG)));
            for tag in [0u64, 1u64] {
                let mut reduction = operation.path.to_vec();
                reduction.push((index, tag));
                assert_ne!(sub, parent(reduction));
            }
            assert_ne!(sub, operation);
        }
    }

    // The view puts each continuation first and keeps equal continuations,
    // as the hot store of the host does. A group that the view did not load
    // fails closed.
    #[test]
    fn view_put_continuation_keeps_equal_continuations_newest_first() {
        let mut view: TxnView<String, String, String, String> = TxnView::default();
        let group = names(&["a"]);
        let key = group_identity(&group).expect("group key");
        view.conts.insert(key.clone(), ContinuationEntry::Read {
            waiting: Vec::new(),
        });
        let first = wk(&["a"], "k", BTreeSet::new());
        assert_eq!(view.put_continuation(&key, first.clone()), Ok(()));
        assert_eq!(view.put_continuation(&key, first.clone()), Ok(()));
        let peeking = wk(&["a"], "k", BTreeSet::from([0]));
        assert_eq!(view.put_continuation(&key, peeking.clone()), Ok(()));
        assert_eq!(
            view.waiting(&key).map(|waiting| owned_list(waiting)),
            Some(vec![peeking, first.clone(), first])
        );
        let unloaded = group_identity(&names(&["b"])).expect("group key");
        assert_eq!(
            view.put_continuation(&unloaded, wk(&["b"], "k", BTreeSet::new())),
            Err(SpaceTxnError::Inconsistent("staged continuations are not loaded"))
        );
    }

    // A join entry is removed only when its continuation list is empty.
    #[test]
    fn view_remove_join_requires_empty_continuations() {
        let mut view: TxnView<String, String, String, String> = TxnView::default();
        let group = canonical(&["a", "b"]);
        let group_key = group_identity(&group).expect("group key");
        let a = channel_key(&"a".to_string()).expect("key a");
        let b = channel_key(&"b".to_string()).expect("key b");
        let waiting = wk(&["a", "b"], "k", BTreeSet::new());
        view.conts
            .insert(group_key.clone(), ContinuationEntry::Read {
                waiting: vec![Arc::new(waiting.clone())],
            });
        view.joins.insert(a.clone(), JoinEntry {
            groups: vec![group.clone()],
            keys: vec![group_key.clone()],
        });
        assert_eq!(view.remove_join(&a, &group_key), Ok(false));
        assert_eq!(view.joins.get(&a).map(|entry| entry.groups.clone()), Some(vec![group.clone()]));
        assert_eq!(view.remove_continuation(&group_key, &waiting), Ok(0));
        assert_eq!(view.remove_join(&a, &group_key), Ok(true));
        assert_eq!(view.joins.get(&a).map(|entry| entry.groups.len()), Some(0));
        assert_eq!(view.remove_join(&a, &group_key), Ok(false));
        assert_eq!(
            view.remove_join(&b, &group_key),
            Err(SpaceTxnError::Inconsistent("staged joins are not loaded"))
        );
    }

    fn owned_list<T: Clone>(shared: &[Arc<T>]) -> Vec<T> {
        shared.iter().map(|entry| (**entry).clone()).collect()
    }

    // A store of fixed lists that counts its reads. A failing store fails
    // every data and continuation read.
    struct CountingStore {
        data: Vec<Arc<Datum<String>>>,
        waiting: Vec<Arc<WaitingContinuation<String, String>>>,
        fails: bool,
        data_reads: std::sync::atomic::AtomicUsize,
        continuation_reads: std::sync::atomic::AtomicUsize,
    }

    impl CountingStore {
        fn new(
            data: Vec<Arc<Datum<String>>>,
            waiting: Vec<Arc<WaitingContinuation<String, String>>>,
            fails: bool,
        ) -> Self {
            Self {
                data,
                waiting,
                fails,
                data_reads: std::sync::atomic::AtomicUsize::new(0),
                continuation_reads: std::sync::atomic::AtomicUsize::new(0),
            }
        }

        fn reads(&self) -> (usize, usize) {
            (
                self.data_reads.load(std::sync::atomic::Ordering::SeqCst),
                self.continuation_reads
                    .load(std::sync::atomic::Ordering::SeqCst),
            )
        }
    }

    impl TxnStore<String, String, String, String> for CountingStore {
        fn data(
            &self,
            _channel: &String,
            _key: &Blake2b256Hash,
        ) -> Result<Vec<Arc<Datum<String>>>, SpaceTxnError> {
            self.data_reads
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            match self.fails {
                true => Err(SpaceTxnError::Inconsistent("the store read failed")),
                false => Ok(self.data.clone()),
            }
        }

        fn continuations(
            &self,
            _channels: &[String],
            _keys: &[Blake2b256Hash],
        ) -> Result<Vec<Arc<WaitingContinuation<String, String>>>, SpaceTxnError> {
            self.continuation_reads
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            match self.fails {
                true => Err(SpaceTxnError::Inconsistent("the store read failed")),
                false => Ok(self.waiting.clone()),
            }
        }

        fn joins(
            &self,
            _channel: &String,
            _key: &Blake2b256Hash,
        ) -> Result<Vec<Vec<String>>, SpaceTxnError> {
            Ok(Vec::new())
        }
    }

    // Decision 163: a store on an unread list reads no record of the store.
    // The first read lists the stored records newest first, then the records
    // of the store, which the view shares. A later read reads nothing.
    #[test]
    fn view_reads_the_data_of_the_store_at_the_first_read_only() {
        let stored = Arc::new(record("a", "s", false));
        let store = CountingStore::new(vec![Arc::clone(&stored)], Vec::new(), false);
        let mut view: TxnView<String, String, String, String> = TxnView::default();
        let channel = "a".to_string();
        let a = channel_key(&channel).expect("key a");
        view.touch_data(&a);
        let first = record("a", "x", false);
        let second = record("a", "y", false);
        assert_eq!(view.put_datum(&a, first.clone()), Ok(()));
        assert_eq!(view.put_datum(&a, second.clone()), Ok(()));
        assert_eq!(store.reads(), (0, 0));
        assert_eq!(view.records(&a), None);
        let loaded = owned_list(view.load_data(&store, &a, &channel).expect("read a"));
        assert_eq!(loaded, vec![second.clone(), first.clone(), (*stored).clone()]);
        let shared = view.records(&a).expect("a is read");
        assert!(Arc::ptr_eq(&shared[2], &stored));
        let third = record("a", "z", false);
        assert_eq!(view.put_datum(&a, third.clone()), Ok(()));
        let reread = owned_list(view.load_data(&store, &a, &channel).expect("read a again"));
        assert_eq!(reread, vec![third, second, first, (*stored).clone()]);
        assert_eq!(store.reads(), (1, 0));
    }

    // Decision 163: a park on an unread group reads no continuation of the
    // store. The first read lists the parks newest first, then the shared
    // continuations of the store.
    #[test]
    fn view_reads_the_continuations_of_the_store_at_the_first_read_only() {
        let channels = names(&["a"]);
        let key = group_identity(&channels).expect("group key");
        let stored = Arc::new(wk(&["a"], "s", BTreeSet::new()));
        let store = CountingStore::new(Vec::new(), vec![Arc::clone(&stored)], false);
        let mut view: TxnView<String, String, String, String> = TxnView::default();
        view.touch_continuations(&key);
        let first = wk(&["a"], "x", BTreeSet::new());
        let second = wk(&["a"], "y", BTreeSet::new());
        assert_eq!(view.put_continuation(&key, first.clone()), Ok(()));
        assert_eq!(view.put_continuation(&key, second.clone()), Ok(()));
        assert_eq!(store.reads(), (0, 0));
        assert_eq!(view.waiting(&key), None);
        assert_eq!(
            view.remove_continuation(&key, &first),
            Err(SpaceTxnError::Inconsistent("staged continuations are not loaded"))
        );
        let loaded = owned_list(
            view.load_continuations(&store, &key, &channels)
                .expect("read the group"),
        );
        assert_eq!(loaded, vec![second, first.clone(), (*stored).clone()]);
        assert!(Arc::ptr_eq(&view.waiting(&key).expect("the group is read")[2], &stored));
        assert_eq!(view.remove_continuation(&key, &first), Ok(1));
        assert_eq!(store.reads(), (0, 1));
    }

    // Decision 163: a failed first read keeps the unread entry and its
    // records, so the view changes nothing.
    #[test]
    fn view_keeps_the_unread_entries_after_a_failed_read() {
        let store = CountingStore::new(Vec::new(), Vec::new(), true);
        let mut view: TxnView<String, String, String, String> = TxnView::default();
        let channel = "a".to_string();
        let a = channel_key(&channel).expect("key a");
        view.touch_data(&a);
        let stored = record("a", "x", false);
        assert_eq!(view.put_datum(&a, stored.clone()), Ok(()));
        assert!(view.load_data(&store, &a, &channel).is_err());
        let group = names(&["a"]);
        let key = group_identity(&group).expect("group key");
        view.touch_continuations(&key);
        let parked = wk(&["a"], "x", BTreeSet::new());
        assert_eq!(view.put_continuation(&key, parked.clone()), Ok(()));
        assert!(view.load_continuations(&store, &key, &group).is_err());
        assert_eq!(store.reads(), (1, 1));
        let readable = CountingStore::new(Vec::new(), Vec::new(), false);
        let loaded = owned_list(view.load_data(&readable, &a, &channel).expect("read a"));
        assert_eq!(loaded, vec![stored]);
        let waiting = owned_list(
            view.load_continuations(&readable, &key, &group)
                .expect("read the group"),
        );
        assert_eq!(waiting, vec![parked]);
    }

    // Negative control: a stored datum without its Produce event is rejected.
    #[test]
    fn correlation_rejects_datum_without_produce_event() {
        let source = Produce::create(&"a", &"x", false);
        let effects = vec![StoreEffect::PutDatum(source.clone())];
        assert_eq!(
            check_event_correlation(3, &effects, &[]),
            Err(SpaceTxnError::EventCoverage {
                op: 3,
                rule: "stored datum without its produce event",
            })
        );
        let events = vec![Event::IoEvent(IOEvent::Produce(source))];
        assert_eq!(check_event_correlation(3, &effects, &events), Ok(()));
    }

    // Negative control: a COMM logged before its trigger event is rejected.
    #[test]
    fn correlation_rejects_comm_before_trigger() {
        let channels = vec!["a".to_string()];
        let consume = Consume::create(&channels, &vec!["_".to_string()], &"k".to_string(), false);
        let produce = Produce::create(&"a", &"x", false);
        let comm = COMM {
            consume: consume.clone(),
            produces: vec![produce.clone()],
            peeks: BTreeSet::new(),
            times_repeated: BTreeMap::from([(produce.clone(), 1)]),
        };
        let effects = vec![StoreEffect::RemoveDatum(produce)];
        let early =
            vec![Event::Comm(comm.clone()), Event::IoEvent(IOEvent::Consume(consume.clone()))];
        assert_eq!(
            check_event_correlation(0, &effects, &early),
            Err(SpaceTxnError::EventCoverage {
                op: 0,
                rule: "COMM precedes its trigger event",
            })
        );
        let ordered = vec![Event::IoEvent(IOEvent::Consume(consume)), Event::Comm(comm)];
        assert_eq!(check_event_correlation(0, &effects, &ordered), Ok(()));
    }

    // Peeks are either empty or cover every bind; anything else is a mixed
    // arrow join.
    #[test]
    fn peeks_rule_accepts_only_empty_or_all_binds() {
        assert_eq!(check_peeks(2, &BTreeSet::new()), Ok(()));
        assert_eq!(check_peeks(2, &BTreeSet::from([0, 1])), Ok(()));
        assert_eq!(check_peeks(1, &BTreeSet::from([0])), Ok(()));
        for peeks in [BTreeSet::from([0]), BTreeSet::from([1]), BTreeSet::from([0, 2])] {
            assert_eq!(
                check_peeks(2, &peeks),
                Err(SpaceTxnError::MixedArrowJoin {
                    binds: 2,
                    peeks: peeks.clone()
                })
            );
        }
    }

    // The store identity is `stable_hash_provider::hash`, and the key of a
    // canonical group addresses the history leaf that `hash_from_vec`
    // addresses.
    #[test]
    fn space_store_handle_channel_key_is_stable_hash() {
        for channel in ["a", "b", "v1", "", "a longer channel name"] {
            let channel = channel.to_string();
            assert_eq!(channel_key(&channel), Ok(hash(&channel)));
        }
        let group = canonical(&["a", "b", "c", "d"]);
        let key = canonical_group_key(&group).expect("a canonical group");
        assert_eq!(hash_from_hashes(&key), hash_from_vec(&group));
        assert!(key.windows(2).all(|pair| pair[0] < pair[1]));
    }

    // FR-1': a sorted group is canonical, also when it repeats a channel;
    // every other order, a repeat out of order included, is rejected. One
    // channel is always canonical.
    #[test]
    fn space_store_handle_canonical_group_rules() {
        let sorted = canonical(&["a", "b", "c"]);
        assert!(canonical_group_key(&sorted).is_ok());
        assert!(canonical_group_key(&names(&["a"])).is_ok());
        let mut reversed = sorted.clone();
        reversed.reverse();
        assert_eq!(canonical_group_key(&reversed), Err(SpaceTxnError::NonCanonicalChannelOrder));
        let mut rotated = sorted.clone();
        rotated.rotate_left(1);
        assert_eq!(canonical_group_key(&rotated), Err(SpaceTxnError::NonCanonicalChannelOrder));
        for repeats in [
            vec![sorted[0].clone(), sorted[0].clone()],
            vec![sorted[0].clone(), sorted[0].clone(), sorted[1].clone()],
            vec![sorted[0].clone(), sorted[1].clone(), sorted[1].clone(), sorted[2].clone()],
            vec![sorted[2].clone(), sorted[2].clone(), sorted[2].clone()],
        ] {
            let key = canonical_group_key(&repeats).expect("a sorted group with a repeat");
            assert_eq!(key.len(), repeats.len());
            assert!(key.windows(2).all(|pair| pair[0] <= pair[1]));
        }
        let unsorted_repeat = vec![sorted[0].clone(), sorted[1].clone(), sorted[0].clone()];
        assert_eq!(
            canonical_group_key(&unsorted_repeat),
            Err(SpaceTxnError::NonCanonicalChannelOrder)
        );
        let repeat_after_larger = vec![sorted[1].clone(), sorted[0].clone(), sorted[0].clone()];
        assert_eq!(
            canonical_group_key(&repeat_after_larger),
            Err(SpaceTxnError::NonCanonicalChannelOrder)
        );
        assert_eq!(
            canonical_group_key::<String>(&[]),
            Err(SpaceTxnError::InvalidOperation("channels must not be empty"))
        );
    }

    // All permutations of `values`, with repeats when `values` repeats.
    fn permutations(values: &[String]) -> Vec<Vec<String>> {
        match values.len() {
            0 => vec![Vec::new()],
            length => {
                let mut all = Vec::new();
                for index in 0..length {
                    let mut rest = values.to_vec();
                    let first = rest.remove(index);
                    for mut tail in permutations(&rest) {
                        tail.insert(0, first.clone());
                        all.push(tail);
                    }
                }
                all
            }
        }
    }

    // FR-1': of all orders of a channel multiset, exactly one is canonical,
    // and it is the multiset sorted by channel hash. So the hot store never
    // holds one multiset under two keys.
    #[test]
    fn space_store_handle_sorted_order_is_the_unique_canonical_order() {
        let multisets = [
            names(&["a"]),
            names(&["a", "a"]),
            names(&["a", "b"]),
            names(&["a", "a", "b"]),
            names(&["a", "b", "b"]),
            names(&["a", "b", "c"]),
            names(&["a", "a", "a"]),
            names(&["a", "a", "b", "b"]),
            names(&["a", "b", "c", "c"]),
            names(&["d", "c", "b", "a"]),
        ];
        for multiset in multisets {
            let orders: BTreeSet<Vec<String>> = permutations(&multiset).into_iter().collect();
            let accepted: Vec<&Vec<String>> = orders
                .iter()
                .filter(|order| canonical_group_key(order).is_ok())
                .collect();
            let mut sorted = multiset.clone();
            sorted.sort_by_key(hash);
            assert_eq!(accepted, vec![&sorted], "multiset {:?}", multiset);
            for order in orders.iter().filter(|order| **order != sorted) {
                assert_eq!(
                    canonical_group_key(order),
                    Err(SpaceTxnError::NonCanonicalChannelOrder),
                    "order {:?}",
                    order
                );
            }
        }
    }

    // Added by decision 94: the coverage holds exactly the channel keys of
    // phase B (`JoinScopeLock.tla`, `Covered`, and the control
    // `CoverageByHostUseUnsafe`). While the lock of "a" is held, a channel
    // that shares its stripe blocks on the lock, and the coverage still does
    // not hold the channel. The empty coverage holds no channel.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_store_handle_lock_coverage_holds_the_exact_phase_b_keys() {
        let stripes = striped_locks::new_striped_locks();
        let keys = names(&["a", "b"]);
        let hashes: Vec<u64> = keys.iter().map(striped_locks::channel_hash).collect();
        let coverage = LockCoverage::of(&keys).expect("the coverage of the phase B keys");
        let _held = striped_locks::acquire_locks(&stripes, &hashes).await;
        let key_of = |channel: &String| channel_key(channel).expect("the channel key");
        for key in &keys {
            assert_eq!(coverage.require(&key_of(key)), Ok(()), "key {}", key);
        }
        let shares_stripe = |channel: &String| {
            (striped_locks::channel_hash(channel) as usize) % stripes.len() ==
                (hashes[0] as usize) % stripes.len()
        };
        let sibling = (0..1_000_000)
            .map(|index| format!("probe-{}", index))
            .find(|channel| shares_stripe(channel))
            .expect("a channel that shares the stripe of a");
        let sibling_hashes = [striped_locks::channel_hash(&sibling)];
        let mut acquire = Box::pin(striped_locks::acquire_locks(&stripes, &sibling_hashes));
        assert!(
            matches!(futures::poll!(&mut acquire), Poll::Pending),
            "the sibling blocks on the stripe of a"
        );
        assert_eq!(coverage.require(&key_of(&sibling)), Err(SpaceTxnError::UnlockedChannel));
        let empty = LockCoverage::default();
        assert_eq!(empty.require(&key_of(&keys[0])), Err(SpaceTxnError::UnlockedChannel));
    }

    fn store_identity(store: &Arc<String>) -> StoreIdentity {
        let weak = Arc::downgrade(store);
        let store: StoreIdentity = weak;
        store
    }

    // The parent set admits one commit per path in a session and resets on
    // a new session.
    #[test]
    fn space_store_handle_committed_parents_track_one_session() {
        let store = Arc::new(String::from("store"));
        let mut parents = CommittedParents::default();
        let first = parent(vec![(0, 0)]);
        let second = parent(vec![(1, 0)]);
        assert_eq!(parents.admit(&first, store_identity(&store)), Ok(()));
        assert_eq!(parents.admit(&second, store_identity(&store)), Ok(()));
        assert_eq!(
            parents.admit(&first, store_identity(&store)),
            Err(SpaceTxnError::ParentOrderReused)
        );
        let other_session = OperationOrder {
            session: [8; 32],
            path: first.path.clone(),
        };
        assert_eq!(parents.admit(&other_session, store_identity(&store)), Ok(()));
        assert_eq!(parents.paths.len(), 1);
        assert_eq!(parents.admit(&first, store_identity(&store)), Ok(()));
        assert_eq!(parents.admit(&second, store_identity(&store)), Ok(()));
    }

    // FR-5': the parent set also resets at the start of a root evaluation
    // and when a commit runs against another hot store; without either, a
    // second commit under one parent fails. A dropped store whose identity
    // the set still records cannot be mistaken for a new store, because the
    // weak reference keeps its allocation.
    #[test]
    fn space_store_handle_committed_parents_reset_by_scope_and_store() {
        let first_store = Arc::new(String::from("first store"));
        let mut parents = CommittedParents::default();
        let order = parent(vec![(2, 0)]);
        assert_eq!(parents.admit(&order, store_identity(&first_store)), Ok(()));
        assert_eq!(
            parents.admit(&order, store_identity(&first_store)),
            Err(SpaceTxnError::ParentOrderReused)
        );
        parents.reset();
        assert_eq!(parents.paths.len(), 0);
        assert_eq!(parents.admit(&order, store_identity(&first_store)), Ok(()));

        let second_store = Arc::new(String::from("second store"));
        assert_eq!(parents.admit(&order, store_identity(&second_store)), Ok(()));
        assert_eq!(
            parents.admit(&order, store_identity(&second_store)),
            Err(SpaceTxnError::ParentOrderReused)
        );
        assert_eq!(parents.admit(&order, store_identity(&first_store)), Ok(()));

        let recorded = store_identity(&first_store);
        drop(first_store);
        let third_store = Arc::new(String::from("third store"));
        assert!(!Weak::ptr_eq(&recorded, &store_identity(&third_store)));
        assert_eq!(parents.admit(&order, recorded), Err(SpaceTxnError::ParentOrderReused));
        assert_eq!(parents.admit(&order, store_identity(&third_store)), Ok(()));
    }

    // One context holds at most one registration; dropping it frees the
    // context, and another task registers on its own.
    #[tokio::test]
    async fn space_store_handle_registration_refuses_nested_context() {
        let state = Arc::new(HandleState::default());
        let first = TxnRegistration::register(&state).expect("register");
        assert!(matches!(TxnRegistration::register(&state), Err(SpaceTxnError::NestedTransaction)));
        let spawned_state = Arc::clone(&state);
        let other_task =
            tokio::spawn(async move { TxnRegistration::register(&spawned_state).map(drop) })
                .await
                .expect("join the other task");
        assert_eq!(other_task, Ok(()));
        drop(first);
        assert_eq!(state.open.lock().expect("open transactions lock").len(), 0);
        let again = TxnRegistration::register(&state).expect("register after the drop");
        drop(again);
    }

    fn record(channel: &str, value: &str, persist: bool) -> Datum<String> {
        Datum {
            a: value.to_string(),
            persist,
            source: Produce::create(&channel.to_string(), &value.to_string(), persist),
            size: value.len(),
        }
    }

    // The staged view and the commit locate bound records with one rule: the
    // first byte-equal record that no earlier non-persistent candidate
    // claimed, per channel. A persistent record can bind twice; the incoming
    // candidate has no position (FR-1', FR-7').
    #[test]
    fn space_store_handle_claim_positions_skip_claimed_records() {
        let a = channel_key(&"a".to_string()).expect("key a");
        let b = channel_key(&"b".to_string()).expect("key b");
        let x = record("a", "x", false);
        let y = record("a", "y", false);
        let p = record("a", "p", true);
        let z = record("b", "z", false);
        let lists: BTreeMap<Blake2b256Hash, Vec<Datum<String>>> = BTreeMap::from([
            (a.clone(), vec![y.clone(), x.clone(), p.clone(), x.clone()]),
            (b.clone(), vec![z.clone()]),
        ]);
        let bind = |channel: &str, stored: &Datum<String>, index: i32| {
            bind_candidate(channel.to_string(), stored, stored.a.clone(), index)
        };
        let incoming = incoming_candidate(
            "b".to_string(),
            Produce::create(&"b".to_string(), &"q".to_string(), false),
            "q".to_string(),
            false,
            "q".to_string(),
        );
        let candidates = vec![
            bind("a", &x, 3),
            bind("a", &x, 1),
            bind("a", &p, 2),
            bind("a", &p, 2),
            incoming,
            bind("b", &z, 0),
        ];
        let keys = vec![a.clone(), a.clone(), a.clone(), a.clone(), b.clone(), b.clone()];
        let absent = SpaceTxnError::Inconsistent("absent");
        let positions = claim_positions(
            &candidates,
            &keys,
            |key| lists.get(key).map(Vec::as_slice),
            absent.clone(),
        )
        .expect("claim the positions");
        assert_eq!(positions, vec![Some(1), Some(3), Some(2), Some(2), None, Some(0)]);
        assert_eq!(removed_records(&candidates, &positions), vec![(0, 1), (1, 3), (5, 0)]);

        let third_x = vec![bind("a", &x, 1), bind("a", &x, 3), bind("a", &x, 1)];
        assert_eq!(
            claim_positions(
                &third_x,
                &keys[..3],
                |key| lists.get(key).map(Vec::as_slice),
                absent.clone()
            ),
            Err(absent)
        );
    }

    // Decision 45 (Rule E): the receipt of a fire keeps the flag of the host's
    // `wrap_result` for every result, also for a peek fire, because the fire
    // removes its stored non-persistent records as the host does. Results
    // that do not line up with the candidates fail closed.
    #[test]
    fn space_store_handle_receipt_keeps_the_host_flags() {
        let candidates = [
            bind_candidate("a".to_string(), &record("a", "x", false), "x".to_string(), 0),
            incoming_candidate(
                "b".to_string(),
                Produce::create(&"b".to_string(), &"y".to_string(), false),
                "y".to_string(),
                false,
                "y".to_string(),
            ),
            bind_candidate("c".to_string(), &record("c", "p", true), "p".to_string(), 1),
        ];
        let continuation = ContResult {
            continuation: "k".to_string().into(),
            persistent: false,
            channels: names(&["a", "b", "c"]),
            patterns: names(&["_", "_", "_"]),
            peek: true,
        };
        let results: Vec<RSpaceResult<String, String>> = candidates
            .iter()
            .map(|candidate| RSpaceResult {
                channel: candidate.channel.clone(),
                matched_datum: candidate.datum.a.clone(),
                removed_datum: candidate.removed_datum.clone(),
                persistent: candidate.datum.persist,
            })
            .collect();
        let comm = COMM {
            consume: Consume::create(
                &names(&["a", "b", "c"]),
                &names(&["_", "_", "_"]),
                &"k".to_string(),
                false,
            ),
            produces: candidates
                .iter()
                .map(|candidate| candidate.datum.source.clone())
                .collect(),
            peeks: BTreeSet::from([0, 1, 2]),
            times_repeated: BTreeMap::new(),
        };
        let flags = |fired: usize| -> Result<Vec<bool>, SpaceTxnError> {
            let wrapped = Some((continuation.clone(), results.clone()));
            match fired_receipt::<String, String, String, String>(
                comm.clone(),
                wrapped,
                fired,
                None,
            )? {
                SpaceOpReceipt::Fired { results, .. } => {
                    Ok(results.iter().map(|result| result.persistent).collect())
                }
                _ => Err(SpaceTxnError::Inconsistent("not a fire receipt")),
            }
        };
        assert_eq!(flags(candidates.len()), Ok(vec![false, false, true]));
        assert_eq!(
            flags(2),
            Err(SpaceTxnError::Inconsistent(
                "the host fire results do not line up with the candidates"
            ))
        );
        assert_eq!(
            fired_receipt::<String, String, String, String>(comm, None, 0, None),
            Err(SpaceTxnError::Inconsistent("the host returned no fire result"))
        );
    }
}
