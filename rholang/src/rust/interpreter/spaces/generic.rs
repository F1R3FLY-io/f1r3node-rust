//! The generic native space (P4 design B.4, P5 design v3 A.3): an outer store and a discipline
//! over the substrate.
//!
//! [`GenericSpace<S, D>`](GenericSpace) runs the collection operations of the family whose outer
//! store is `S` and whose inner collection is `D`. The
//! [`FamilyAgent`](super::families::FamilyAgent) reads the config of a space once and sends each
//! operation to the `GenericSpace` of the family that the config names (P5 design v3, A.3.4).
//!
//! A collection operation runs in one transaction:
//! 1. `begin_phase_a` with the lock keys `[C(sid), S(sid), S(sid,k), D(sid,k)]`: every channel
//!    of its collection that the operation can touch (readiness review S2).
//! 2. Read the config record on `C(sid)`. Without it the operation fails with `DanglingName` for
//!    a space name and with `DanglingHandle` for every other channel.
//! 3. Check the family of the config (`FamilyUnavailable`). Then classify the operation under
//!    phase A ([`FamilySpace::classify`]): a collection whose data channel holds no join group
//!    other than `[D(sid,k)]` takes phase B over its own keys and runs the steps below. Every
//!    other operation, a join and a settle with a cascade take phase B over the own keys and the
//!    keys of the join closure, and then run in the join engine of P5c (`spaces::join`,
//!    [`prepare_collection_op`]).
//! 4. Before any staging, check the routed key with the outer store (`OuterStore::check_key`),
//!    and the payload of a send or the pattern of a receive (`OuterStore::check_payload`,
//!    `OuterStore::check_patterns`: the unit rules of a HashSet store, P7 HS-2 and HS-3).
//!    Then check the named params and the query with the schema of `D`: the keys
//!    (`UnknownParam`), a query that `D` does not take (`QuerySpecUnsupported`), and the values
//!    (`Discipline::check_values`).
//! 5. Bump the collection counter when `D` uses one (`counter::bump`). The value before the bump
//!    is the `ord` of the operation. A re-issued persistent operation keeps the `ord` of its
//!    first round instead (`operation_ord`, decision 43). Without a counter, every `ord` is 0.
//! 6. Plan and stage the operation: `D::offer` for a produce, `D::receive` for a consume, and
//!    `D::settle_job` for a settle. The default plans are the head driver of this module
//!    ([`offer_head`], [`receive_head`]), which the queue uses (decision 11).
//! 7. The job commits the transaction exactly once (`Prepared::commit`). A produce and a consume
//!    stage at least a store, a park or a fire, so their commits are never empty (readiness
//!    review S3). Rule R0 of the replay design: the transaction stages its anchor first
//!    (`spaces::anchor`). A plan that declared its own first operation (`Discipline::declared`)
//!    stages that operation first instead. Before CHECK-READY, the job charges the issue of that
//!    first row (step 1 of R.4).
//!
//!    A staging error after CHECK-READY commits the staged operations, or the stored first row
//!    when nothing is staged, and then fails (rule R6, [`run_plan`]). In play under the v6 meter,
//!    the commit first holds the needs of the COMMs of the transaction. A refused hold excludes
//!    the last fire of the program and stages again. When no such fire is left, the job stores
//!    its anchor only (rule R7).
//! 8. The receipts become the `SpaceOutcome`: the fired continuations without their envelopes,
//!    in staging order, and the re-issue. A counter fire, a retirement and a lift are never
//!    dispatched.
//!
//! The produce plan of the head driver is the `OFFER` of the substrate design (decision 30):
//!
//! ```text
//! if the datum does not reach the head of the records: stage Store, stop    ▷ its FIFO place
//! loop:
//!     W ← the head waiter, or stage Store and stop
//!     if W does not match the payload, or its guard refuses: stage Store, stop   ▷ W blocks
//!     if the fire with W is excluded (rules R5 and R7): stage Store, stop       ▷ W blocks
//!     stage Fire(datum, W)
//!     after_fire(datum spent, W stays):
//!         Done: stop
//!         Continue: offer the datum to the next head waiter (the re-offer)
//!         Reissue(cause): re-issue the produce as a new Intent::Space, stop
//! ```
//!
//! The datum is spent when it is not persistent and `W` does not peek, and `W` stays when it is
//! persistent. The consume plan is symmetric: the continuation waits behind earlier waiters, then
//! meets the head records one by one. It is spent when it is not persistent, and the head stays
//! when it is persistent or the consume peeks. A peek fire removes a non-persistent head record,
//! as the host COMM does. The discipline then stores the same record again right after the fire
//! (`Discipline::restore`), as the host reducer's `produce_peeks` does (decision 45, Rule E). The
//! re-store charges as `produce_peeks` restores a datum (cost mapping C1.1), and it bumps no
//! counter. A divergent pair re-issues after one round (A10), and a chain re-issues after
//! `FIRE_ROUND_CAP` rounds (I-21).
//! Each round makes at most two matcher calls, and the bump makes one more. A store or a
//! park on a side that holds `D::CAPACITY` entries fails with `CellOccupied` (F15). The check
//! runs after the bump, and after a fire that leaves the element of the operation in flight. So
//! the job commits its anchor, the bump and that fire, and then it fails (rule R6 of the replay
//! design, ruling B9).
//!
//! A re-issued persistent operation keeps the `ord` of its first round (decision 43), so its
//! record, its identity and its place stay the same in every round. Each round still bumps the
//! counter. Other operations can run between two rounds, so the element re-enters at its place
//! ([`Cx::at_head`]): at the head when its side is empty or its `ord` precedes the head of its
//! side (`Discipline::precedes`), and otherwise stored or parked behind the head, with no fire.
//! A fresh operation and a re-issued datum that is not persistent take the `ord` of their bump,
//! so they reach the head only of an empty side. While a persistent element is in flight, the
//! heads can match only when the element precedes the head of its side, and every completed
//! deploy ends with no element in flight (`HeadOnlyDisciplines.v`, `HeadOnlyDiscipline.tla`).
//!
//! The plans read the staged view, so play and replay stage the same operations: the heads come
//! from the `ord` of the envelopes, never from the list order of the store. A plan reaches the
//! transaction only through [`Cx`]. Each staging primitive of `Cx` stages its operation and
//! records the class of its row (cost mapping C1.1). The commit charges each row as the host
//! operation of its class. Before a fire, a plan asks [`Cx::excludes`]: rigged replay stages
//! only the fires of the record (rule R5), and play skips the fires that rule R7 excluded.
//! Changed by decision 90 (decision 69): the legacy chain of decision 45 (Option P) is gone.
//!
//! An operation copies only the head that it meets, and a fire that ends the loop moves its
//! values instead of copying them. The outcome after the commit only moves values out of its
//! receipt.

use std::borrow::Borrow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use async_trait::async_trait;
use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::{BindPattern, ListParWithRandom, Par, SealRecordProto, TaggedContinuation};
use rspace_plus_plus::rspace::errors::RSpaceError;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::internal::{ConsumeCandidate, Datum, WaitingContinuation};
use rspace_plus_plus::rspace::space_store_handle::{
    canonical_continuation_order, canonical_data_order, canonical_data_order_with,
    incoming_candidate, ConsumeOutcome, ProduceOutcome, RSpaceOperationSource, SpaceConsume,
    SpaceMode, SpaceOpReceipt, SpaceProduce, SpaceTxnError,
};
// Changed by decision 102 (plan v4 C5.1, C5.6): a receive names the consume that it stages.
use rspace_plus_plus::rspace::trace::event::{Consume, Produce, COMM};
use serde::Serialize;

use super::agent::{
    AllocOp, Allocated, Allocation, CommitCapture, ConsumeOp, JoinOp, OpOrigin, ParSpaceReceipt,
    ParSpaceTxn, Prepared, ProduceOp, QueryParams, SettleOp, SpaceAgent, SpaceCreation, SpaceEnv,
    SpaceFire, SpaceOp, SpaceOutcome, SpaceReissue,
};
use super::anchor::{self, FirstRow, SpaceJob};
use super::counter::{self, BumpContext, CounterChannels, CounterOp};
// Added by decision 128 (kind routing): the types of the windows whose steps a discipline gives.
use super::disciplines::lanes::{Lane, Level};
// Added by decision 138: the query window of a discipline.
use super::disciplines::query::QueryWindow;
use super::ephemeral::{ClaimRole, SeqClaims, SeqSnapshot};
use super::errors::SpaceError;
use super::factory::defaults::suggestion;
use super::join::{self, JoinRoute, JoinScope};
use super::matching::SpaceMatcher;
use super::namespace::{self, CollectionKey, NativeSpace, RandomPurpose, ReifiedId};
use super::record;
use super::settle::reissued_operation;
use super::theory::{self, SpaceTheory, TheoryCommitLease};
use super::types::config::SpaceConfig;
use crate::rust::interpreter::accounting::membrane::MembraneMeter;
use crate::rust::interpreter::errors::InterpreterError;
use crate::rust::interpreter::reified::charges::{hold_comms, play_meter, JobCharges, RowClass};
use crate::rust::interpreter::reified::costs::{
    FireRounds, FireStep, ReissueCause, FIRE_ROUND_CAP,
};

/// A record of a collection in the staged view.
pub type ParDatum = Datum<ListParWithRandom>;

/// A waiting continuation of a collection in the staged view.
pub type ParWaiter = WaitingContinuation<BindPattern, TaggedContinuation>;

/// A candidate of a staged fire.
pub type ParCandidate = ConsumeCandidate<Par, ListParWithRandom>;

/// Added by decision 124 (plan v4 C7.9, ruling OP-J of RDOJ 1): the reads of a search over the
/// store of one space, in the form of `PrefixView`. The staging reads its staged view through
/// `Cx`. It is the trait form of the reader closures of the base search (base
/// `ops_produce.rs:237-247`).
pub trait StoreView {
    /// The records of `channel`, shared with the store (decision 163).
    fn data_on(&mut self, channel: &Par) -> Result<&[Arc<ParDatum>], SpaceError>;

    /// The waiters of the group of `channel` alone, shared with the store.
    fn waiters_on(&mut self, channel: &Par) -> Result<&[Arc<ParWaiter>], SpaceError>;

    /// The join groups that name `channel`.
    fn joins_on(&mut self, channel: &Par) -> Result<&[Vec<Par>], SpaceError>;

    /// The waiters of the join group `group`, shared with the store.
    fn group_waiters(&mut self, group: &[Par]) -> Result<&[Arc<ParWaiter>], SpaceError>;

    /// The indices of the records of `channel` in the canonical order of DR-75.
    fn canonical_data_order(&mut self, channel: &Par) -> Result<Vec<usize>, SpaceError>;

    /// The indices of the records of `channel` in the pick order of the role, for the operation
    /// `source`.
    fn pick_data_order(
        &mut self,
        channel: &Par,
        source: RSpaceOperationSource<'_>,
    ) -> Result<Vec<usize>, SpaceError>;

    /// As [`StoreView::pick_data_order`], with the record `extra` at the index after the records.
    fn pick_data_order_with(
        &mut self,
        channel: &Par,
        extra: &ParDatum,
        source: RSpaceOperationSource<'_>,
    ) -> Result<Vec<usize>, SpaceError>;

    /// The spatial match of `pattern` against `data`, or `None`.
    fn bind(&self, pattern: &BindPattern, data: &ListParWithRandom) -> Option<ListParWithRandom>;

    /// True when the space has a theory.
    fn has_theory(&self) -> bool;

    /// The guard of `continuation` over `matched`, then the theory on each datum of `stored`.
    fn admits_all(
        &mut self,
        continuation: &TaggedContinuation,
        matched: &[ListParWithRandom],
        stored: &[StoredMatch<'_>],
    ) -> Result<bool, SpaceError>;

    /// The guard of `continuation` over the values `matched` of a list, then the theory on each
    /// stored member of `members` (P7, TH-6). `stored` gives the record of a stored member, or
    /// `None` for the element in flight.
    fn admits_records<T>(
        &mut self,
        continuation: &TaggedContinuation,
        matched: &ListParWithRandom,
        members: &[T],
        stored: impl Fn(&T) -> Option<&ListParWithRandom>,
        payload_of: fn(&ListParWithRandom) -> Result<ListParWithRandom, SpaceError>,
    ) -> Result<bool, SpaceError>;

    /// The theory of the space on each datum of `stored`. It holds without a theory.
    fn theory_admits(&self, stored: &[StoredMatch<'_>]) -> Result<bool, SpaceError>;

    /// Rules R5 and R7 of the replay design: true when the plan may not stage the fire of the
    /// consume `consume` with the produces `produces`, in COMM order, for the operation
    /// `incoming` ([`Cx::excludes`]). A site asks after every check that can refuse or fail the
    /// fire, as the host matcher holds a COMM only after the match (`check_commit`).
    fn excludes(
        &mut self,
        incoming: RSpaceOperationSource<'_>,
        consume: &Consume,
        produces: &[&Produce],
    ) -> bool;

    /// Added by decision 124 (plan v4 C7.11, ruling RADD 1.4): the data channel of the collection
    /// of a head row. A view of a join scope has none, so it fails with `Inconsistent`.
    fn data_channel(&self) -> Result<&Par, SpaceError>;

    /// Added by decision 124 (plan v4 C7.11, ruling RADD 1.4): the records of the collection of a
    /// head row, as [`StoreView::data_on`] of its data channel reads them.
    fn data(&mut self) -> Result<&[Arc<ParDatum>], SpaceError>;

    /// Added by decision 124 (plan v4 C7.11, ruling RADD 1.4): the waiters of the group of the
    /// collection of a head row alone, as [`StoreView::waiters_on`] of its data channel reads them.
    fn waiters(&mut self) -> Result<&[Arc<ParWaiter>], SpaceError>;
}

/// Added by decision 124 (plan v4 C7.9, ruling OP-J of RDOJ 1): the staging reads its staged
/// view. Each read is the `Cx` read of the same name.
impl StoreView for Cx<'_, '_> {
    fn data_on(&mut self, channel: &Par) -> Result<&[Arc<ParDatum>], SpaceError> {
        Cx::data_on(self, channel)
    }

    fn waiters_on(&mut self, channel: &Par) -> Result<&[Arc<ParWaiter>], SpaceError> {
        Cx::waiters_on(self, channel)
    }

    fn joins_on(&mut self, channel: &Par) -> Result<&[Vec<Par>], SpaceError> {
        Cx::joins_on(self, channel)
    }

    fn group_waiters(&mut self, group: &[Par]) -> Result<&[Arc<ParWaiter>], SpaceError> {
        Cx::group_waiters(self, group)
    }

    fn canonical_data_order(&mut self, channel: &Par) -> Result<Vec<usize>, SpaceError> {
        Cx::canonical_data_order(self, channel)
    }

    fn pick_data_order(
        &mut self,
        channel: &Par,
        source: RSpaceOperationSource<'_>,
    ) -> Result<Vec<usize>, SpaceError> {
        Cx::pick_data_order(self, channel, source)
    }

    fn pick_data_order_with(
        &mut self,
        channel: &Par,
        extra: &ParDatum,
        source: RSpaceOperationSource<'_>,
    ) -> Result<Vec<usize>, SpaceError> {
        Cx::pick_data_order_with(self, channel, extra, source)
    }

    fn bind(&self, pattern: &BindPattern, data: &ListParWithRandom) -> Option<ListParWithRandom> {
        Cx::bind(self, pattern, data)
    }

    fn has_theory(&self) -> bool { Cx::has_theory(self) }

    fn admits_all(
        &mut self,
        continuation: &TaggedContinuation,
        matched: &[ListParWithRandom],
        stored: &[StoredMatch<'_>],
    ) -> Result<bool, SpaceError> {
        Cx::admits_all(self, continuation, matched, stored)
    }

    fn admits_records<T>(
        &mut self,
        continuation: &TaggedContinuation,
        matched: &ListParWithRandom,
        members: &[T],
        stored: impl Fn(&T) -> Option<&ListParWithRandom>,
        payload_of: fn(&ListParWithRandom) -> Result<ListParWithRandom, SpaceError>,
    ) -> Result<bool, SpaceError> {
        Cx::admits_records(self, continuation, matched, members, stored, payload_of)
    }

    fn theory_admits(&self, stored: &[StoredMatch<'_>]) -> Result<bool, SpaceError> {
        Cx::theory_admits(self, stored)
    }

    fn excludes(
        &mut self,
        incoming: RSpaceOperationSource<'_>,
        consume: &Consume,
        produces: &[&Produce],
    ) -> bool {
        Cx::excludes(self, incoming, consume, produces)
    }

    // Added by decision 124 (plan v4 C7.11, ruling RADD 1.4): the reads of the settle views.
    fn data_channel(&self) -> Result<&Par, SpaceError> { Ok(Cx::data_channel(self)) }

    fn data(&mut self) -> Result<&[Arc<ParDatum>], SpaceError> { Cx::data(self) }

    fn waiters(&mut self) -> Result<&[Arc<ParWaiter>], SpaceError> { Cx::waiters(self) }
}

/// The outer store of a family: how a channel names a collection, and where the records and the
/// counter of a collection live.
pub trait OuterStore: Default + Send + Sync + 'static {
    /// The `outer` name of the family in the config record.
    const NAME: &'static str;

    /// CLASSIFY of a collection operation of the store (joins plan section 4.1). The keyed stores
    /// use the keyed classification. A store with a join source of its own routes its operations
    /// to the join engine over its own scope (joins plan section 9).
    fn classify<D: Discipline>(
        agent: &GenericSpace<Self, D>,
        opened: &mut CollectionTxn,
        op: &SpaceOp,
    ) -> Result<JoinRoute, SpaceError> {
        join::classify(agent, opened, op)
    }

    /// RUN-JOIN of a collection operation of the store (joins plan section 4.2). The keyed stores
    /// run the engine with the keyed source. A store with a join source of its own runs the
    /// engine with that source (joins plan section 9).
    fn run_join<D: Discipline>(
        agent: &GenericSpace<Self, D>,
        env: &SpaceEnv,
        opened: CollectionTxn,
        scope: JoinScope,
        op: SpaceOp,
    ) -> Result<Prepared<SpaceOutcome>, SpaceError> {
        join::run_join(agent, env, opened, scope, op)
    }

    /// Rule R0 of the replay design: the own first operation that the collection operation `op`
    /// in the open transaction `opened` declares, or `None`. The keyed stores take the
    /// declaration of the discipline on the data channel of the collection
    /// (`Discipline::declared`). A store with a join source of its own declares nothing, so its
    /// transactions stage their anchor first.
    fn first_row<D: Discipline>(
        agent: &GenericSpace<Self, D>,
        opened: &CollectionTxn,
        op: &SpaceOp,
    ) -> Result<Option<FirstRow>, SpaceError> {
        agent
            .discipline()
            .declared(&opened.config, opened.channels.data(), op)
    }

    /// True when the store allocates index names (P5d, F11). A store without an allocator
    /// answers every allocation with [`Allocation::Baseline`] and does no work for it.
    const ALLOCATOR: bool = false;

    /// Added by decision 127 (kind registry): the qualifiers that a space of this store can
    /// have. A store that takes only some of the qualifiers overrides this default.
    const QUALIFIERS: &'static [models::rust::space_factory_urn::SpaceQualifier] =
        &models::rust::space_factory_urn::SpaceQualifier::ALL;

    /// Added by decision 127 (kind registry): the value rule of the constructor param `key` that
    /// this store brings, or `None`. Changed by decision 145 (registry seams): no built-in table
    /// stands behind it, so a key without a rule of its family fails the constructor.
    fn param_rule(_key: &str) -> Option<super::factory::defaults::ParamCheck> { None }

    /// The key of the collection that `channel` names. Routing computes the same key.
    fn key(&self, channel: &Par) -> Result<CollectionKey, SpaceError> {
        CollectionKey::of_channel(channel)
    }

    /// Checks the routed key `key` of the collection that `channel` names, under the config
    /// `config` of the space, before any staging. An Array or a Vector space accepts only its own
    /// index names below its size (`NotAnIndexName`, F8). The default accepts every key and does
    /// no work.
    fn check_key(
        &self,
        _config: &SpaceConfig,
        _channel: &Par,
        _key: &CollectionKey,
    ) -> Result<(), SpaceError> {
        Ok(())
    }

    /// Checks the payload `data` of a send to a collection of the store, before any staging. A
    /// HashSet collection holds units, so the HashSet store accepts only the empty payload
    /// (`PayloadNotEmpty`, P7 HS-2). The default accepts every payload and does no work.
    fn check_payload(&self, _data: &ListParWithRandom) -> Result<(), SpaceError> { Ok(()) }

    /// Checks the pattern `pattern` of a receive bind on a collection of the store, before any
    /// staging. A HashSet receive takes a unit, so the HashSet store accepts only the empty
    /// pattern list, with no binder and no remainder (`PatternNotEmpty`, P7 HS-3). The default
    /// accepts every pattern and does no work.
    fn check_patterns(&self, _pattern: &BindPattern) -> Result<(), SpaceError> { Ok(()) }

    /// The channel of the records and waiting continuations of the collection `key`.
    fn data_channel(&self, space: NativeSpace, key: &CollectionKey) -> Par {
        namespace::gprivate(namespace::data_channel(space, key))
    }

    /// The counter channel of the collection `key`.
    fn counter_channel(&self, space: NativeSpace, key: &CollectionKey) -> Par {
        namespace::gprivate(namespace::collection_counter(space, key))
    }

    /// The non-persistent records that the creation of `space` stages after the space counter,
    /// with their channels: for example the allocator `A(sid) = 0` of an Array or a Vector space
    /// (P5d). `random` is the random state of the factory call, and `seal` is its stored seal,
    /// which each record carries (cost mapping C1.3). The channels join the lock keys of the
    /// creation. The default stages none.
    fn creation_records(
        &self,
        _space: NativeSpace,
        _random: &Blake2b512Random,
        _seal: Option<&SealRecordProto>,
    ) -> Result<Vec<(Par, ListParWithRandom)>, SpaceError> {
        Ok(Vec::new())
    }

    /// Checks the config `config` of the space before an allocation, before CHECK-READY. An
    /// Array space requires a valid shape. The default accepts every config and does no work.
    ///
    /// Added by the base change to ca-canary (step 2 of R.4 of the replay design): a check that
    /// reads only the config and the input runs before CHECK-READY, so its failure needs no
    /// record (rule R6).
    fn check_allocation(&self, _config: &SpaceConfig) -> Result<(), SpaceError> { Ok(()) }

    /// Stages the allocation of `op.count` index names in `cx` and returns them in order (P5d,
    /// F11). Only a store with [`OuterStore::ALLOCATOR`] is asked, so the default fails with
    /// `Inconsistent`.
    fn allocate(
        &self,
        _cx: &mut AllocCx<'_>,
        _config: &SpaceConfig,
        _op: &AllocOp,
    ) -> Result<Vec<u64>, SpaceError> {
        Err(SpaceError::Inconsistent("the outer store has no allocator"))
    }

    /// A fresh name of `space` for the handle method `gensym`. `random` is the random state of
    /// the call.
    fn gensym(&self, space: NativeSpace, random: &Blake2b512Random) -> Result<Par, SpaceError> {
        let mut tail = [0u8; 32];
        for (byte, value) in tail
            .iter_mut()
            .zip(RandomPurpose::Gensym.derive(random).next())
        {
            *byte = value as u8;
        }
        Ok(namespace::gprivate(namespace::name_id(
            space,
            namespace::NameTail::Random(tail),
        )))
    }
}

/// One side of a collection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    /// The records.
    Data,
    /// The waiting continuations.
    Waiters,
}

/// An entry of one side of a collection with the `ord` of its envelope.
#[derive(Clone, Copy, Debug)]
pub struct Ordered<'a, T> {
    /// The order of the entry.
    pub ord: i64,
    /// The entry.
    pub entry: &'a T,
}

/// The entries of a collection that a bind of a join can bind (P5c, joins plan section 3.2). A
/// join with `m` binds on one collection binds `m` entries of its window. A non-persistent entry
/// binds one position, and a persistent entry can bind several (decision 118).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum JoinWindow {
    /// The first `m` entries of the head order of the records: the queue, the stack and the cell
    /// (decision 11).
    Head,
    /// For each level, the first `m` records of the level that the lane of the bind sees: the
    /// priority queue (decision 38).
    Lanes,
    /// Every stored record, in the pick order of the operation when the group names the collection
    /// once and the discipline picks at random, and in the canonical order of DR-75 otherwise.
    Scan,
    /// Every stored record, in the order of `Scan`. A bind claims the whole class of the record
    /// that it binds.
    Classes,
    /// For each bind, the records that its query makes eligible, in its selection order: the
    /// query window (P6, design v3 4.6). A bind without a query sees every record in the order
    /// of `Scan`. Changed by decision 138: the steps of the window are the `QueryWindow` of the
    /// discipline (`Discipline::Window`), so the variant names no space kind.
    Query,
}

/// The bound of one side of a collection (F15, P6): the most entries of the side, and the error
/// of a store or a park beyond it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideBound {
    /// The bound of a cell (F15): a store or a park beyond it fails with `CellOccupied`.
    Cell(usize),
    /// The record bound of a collection (P6): a store beyond it fails with `CapacityExceeded`.
    Records(usize),
}

impl SideBound {
    /// The most entries of the side.
    pub fn limit(&self) -> usize {
        match self {
            SideBound::Cell(limit) | SideBound::Records(limit) => *limit,
        }
    }

    /// The error of a store or a park on a full side.
    pub fn full(&self) -> SpaceError {
        match self {
            SideBound::Cell(_) => SpaceError::CellOccupied,
            SideBound::Records(_) => SpaceError::CapacityExceeded,
        }
    }
}

/// Added by decision 128 (kind routing): the error of a lanes step of a discipline without the
/// lanes window.
const NO_LANES: &str = "the discipline has no lanes window";

/// The inner collection of a family: the order in which the entries of a collection interact,
/// and the plans of its operations (P5 design v3, A.3.3).
///
/// The plans have defaults: the head driver of this module for `offer` and `receive`, a plain
/// re-store for `restore`, no settle, no capacity and no query params. A discipline overrides
/// the defaults that its rules change. A plan stages only through [`Cx`].
pub trait Discipline: Default + Send + Sync + 'static {
    /// The `inner` name of the family in the config record.
    const NAME: &'static str;

    /// True when every operation bumps the collection counter (M-1, decision 31).
    const USES_COUNTER: bool;

    /// The named send params of the discipline.
    const SEND_PARAMS: &'static [&'static str];

    /// The named query params of a receive, for example `priority` on a priority queue (P5b).
    /// A discipline without query params rejects every query with `QuerySpecUnsupported`.
    const QUERY_PARAMS: &'static [&'static str] = &[];

    /// Added by decision 127 (kind registry): the value rule of the constructor param `key` that
    /// this discipline brings, or `None`. It comes before the rule of the outer store. Changed by
    /// decision 145 (registry seams): no built-in table stands behind the two rules.
    fn param_rule(_key: &str) -> Option<super::factory::defaults::ParamCheck> { None }

    /// The most entries of each side of a collection, or `None` for no bound. A cell holds one
    /// record and one waiter (F15).
    const CAPACITY: Option<usize> = None;

    /// The bound of `side` of a collection of a space with the config `config`, or `None` for
    /// no bound (P6, design v3 4.0). The default is [`Discipline::CAPACITY`] on both sides,
    /// whose excess is `CellOccupied` (F15), and it reads nothing. A VectorDB space bounds the
    /// records of each collection by its `capacity`.
    fn bound(&self, _config: &SpaceConfig, _side: Side) -> Result<Option<SideBound>, SpaceError> {
        Ok(Self::CAPACITY.map(SideBound::Cell))
    }

    /// The window of a join bind on a collection of the discipline (P5c). The default is the
    /// head window of the head-only disciplines.
    const JOIN_WINDOW: JoinWindow = JoinWindow::Head;

    /// Added by decision 138: the query window of the discipline, which holds the steps of
    /// `JoinWindow::Query` ([`QueryWindow`]). The kind gives its config, its key, its query and
    /// its rank through it, so the join engine names no space kind (decision 126). A discipline
    /// without the window sets `NoQueryWindow`, whose steps fail closed.
    type Window: QueryWindow;

    /// Added by decision 142: true when every operation of the discipline runs in the join
    /// engine (`join::classify`). A discipline with the query window then writes the steps of
    /// its window and no plan of its own. The default is false, and no built-in discipline sets
    /// it.
    const ENGINE_ROUTE: bool = false;

    /// Added by decision 102 (plan v4 C4.3, rules CR-1 and CR-14): true when a plan of the
    /// discipline can pick at random in play: the bag, the set and the VectorDB. Only such a
    /// plan can need the restage of R-A, so the transaction keeps a spare copy of its operation
    /// only for it. The head-order disciplines keep the default, false (CR-2).
    const RANDOM_PICKS: bool = false;

    /// Added by decision 124 (plan v4 C7.11, rule CR-31, ruling RADD2 1.4): true when the
    /// discipline settles after its plan (P5b). Row 6 of C4v2 B.6 re-issues a settle job only
    /// for such a discipline. Every other discipline keeps the default, false, because its
    /// `settle_job` fails with `Inconsistent`.
    const SETTLES: bool = false;

    /// The head of one side: the entry that interacts next, or `None` for an empty side. The
    /// result depends on the entry set only, not on the order of `entries`.
    fn head<T: Serialize>(
        &self,
        side: Side,
        entries: &[Ordered<'_, T>],
    ) -> Result<Option<usize>, SpaceError>;

    /// True when a fresh element of `side` becomes the head of its side, which holds `queued`
    /// entries. A re-issued persistent element uses [`Discipline::precedes`] instead.
    fn reaches_head(&self, side: Side, queued: usize) -> bool;

    /// True when an element of `side` with the order `ord` interacts before the head of the side,
    /// whose order is `head` (decision 43). The two orders differ. A re-issued persistent element
    /// re-enters at the head exactly when its side is empty or this holds.
    fn precedes(&self, side: Side, ord: i64, head: i64) -> Result<bool, SpaceError>;

    /// Checks the values of the named params `params` of a send, and of the query `query` of a
    /// receive, under the config `config`, before the bump. The keys are already checked against
    /// the schema of the discipline. The default accepts every value.
    fn check_values(
        &self,
        _config: &SpaceConfig,
        _params: &BTreeMap<String, Par>,
        _query: Option<&QueryParams>,
    ) -> Result<(), SpaceError> {
        Ok(())
    }

    /// Checks the datum `data` of a send with the named params `params` under the config
    /// `config`, before the bump and before CHECK-READY. The default accepts every datum.
    ///
    /// Added by the base change to ca-canary (step 2 of R.4 of the replay design): a check that
    /// reads only the config and the input runs before CHECK-READY, so its failure needs no
    /// record (rule R6). A discipline whose record depends on the payload checks it here.
    fn check_datum(
        &self,
        _config: &SpaceConfig,
        _params: &BTreeMap<String, Par>,
        _data: &ListParWithRandom,
    ) -> Result<(), SpaceError> {
        Ok(())
    }

    /// The produce plan of the datum of `op` with the order `ord`. The default is the head
    /// driver [`offer_head`].
    fn offer(
        &self,
        cx: &mut Cx<'_, '_>,
        op: ProduceOp,
        ord: i64,
    ) -> Result<Option<SpaceReissue>, SpaceError> {
        offer_head(self, cx, op, ord)
    }

    /// The consume plan of the continuation of `op` with the order `ord`. The default is the
    /// head driver [`receive_head`].
    fn receive(
        &self,
        cx: &mut Cx<'_, '_>,
        op: ConsumeOp,
        ord: i64,
    ) -> Result<Option<SpaceReissue>, SpaceError> {
        receive_head(self, cx, op, ord)
    }

    /// Stores again the non-persistent record `record` that a consume-side peek fire removed
    /// (decision 45, Rule E). The record bytes, the channel and `persist = false` fix the
    /// produce identity, so the record alone determines it, as for the host's second send. The
    /// default is a plain store that charges as `produce_peeks` restores a datum
    /// ([`Issuer::Removed`]), with no counter bump. It is exact for a head-only discipline,
    /// because a peek receive fires only when no waiter is queued.
    fn restore(
        &self,
        cx: &mut Cx<'_, '_>,
        record: ListParWithRandom,
    ) -> Result<Option<SpaceReissue>, SpaceError> {
        cx.restore(record)?;
        Ok(None)
    }

    /// Rule R0 of the replay design: the own first operation that the plan of `op` stages, on
    /// the data channel `data` of a space with the config `config`, or `None`. A declared plan
    /// stages no anchor when its first operation is the declared one. Before any other first
    /// operation, [`Cx`] stages the anchor. A plan declares its element only when a staging
    /// without fires of the program stages no COMM, so rule R7 always has a fire to exclude.
    /// The default declares nothing, so each transaction of the discipline stages its anchor
    /// first.
    fn declared(
        &self,
        _config: &SpaceConfig,
        _data: &Par,
        _op: &SpaceOp,
    ) -> Result<Option<FirstRow>, SpaceError> {
        Ok(None)
    }

    /// The fires that the discipline owes before the plan of the operation `op`. The default
    /// owes none.
    fn settle_before(
        &self,
        _cx: &mut Cx<'_, '_>,
        _op: OpView<'_>,
    ) -> Result<Option<SpaceReissue>, SpaceError> {
        Ok(None)
    }

    /// The fires that the discipline owes after the plan of the operation `op` (P5b, F2). The
    /// default owes none.
    fn settle_after(
        &self,
        _cx: &mut Cx<'_, '_>,
        _op: OpView<'_>,
    ) -> Result<Option<SpaceReissue>, SpaceError> {
        Ok(None)
    }

    /// The plan of a re-issued settle (P5b). A discipline without a settle rule never issues
    /// one, so the default fails with `Inconsistent`.
    fn settle_job(
        &self,
        _cx: &mut Cx<'_, '_>,
        _op: SettleOp,
    ) -> Result<Option<SpaceReissue>, SpaceError> {
        Err(SpaceError::Inconsistent("the discipline has no settle"))
    }

    /// The class of the payload `payload` in a join window (P5c). `None` makes each record a
    /// class of its own, as every discipline but the set does. The set gives its F5 class key.
    /// The default does no work.
    fn join_class_key(&self, _payload: &[Par]) -> Result<Option<Vec<u8>>, SpaceError> { Ok(None) }

    /// Added by decision 138: the commit capture of a plan over the space of `config`, or `None`
    /// for a space without one ([`CommitCapture`]). The plan records its staged stores in it, and
    /// the finish takes the effect of the commit from it. A discipline whose kind derives a value
    /// from its commits overrides it, so the shared code names no space kind (decision 126). The
    /// default has no capture and reads nothing.
    fn commit_capture(_config: &SpaceConfig) -> Option<Box<dyn CommitCapture>> { None }

    /// Added by decision 145 (registry seams): the creation rule of the discipline, which is gate
    /// 9 of `FactoryConstructor::validate`. It checks the qualifier `qualifier` with the canonical
    /// params `params` of a new space, after each param passed its value rule. A discipline whose
    /// kind limits a combination overrides it, so the constructor names no space kind (decision
    /// 126). The default accepts every creation.
    fn check_creation(
        _qualifier: models::rust::space_factory_urn::SpaceQualifier,
        _params: &BTreeMap<String, Par>,
    ) -> Result<(), SpaceError> {
        Ok(())
    }

    /// Added by decision 145 (registry seams): the derived entries of the `config` reply of the
    /// space `space` with the config `config`. Each entry is a key with its value. The handle
    /// method `config` appends them after the stored entries. A discipline whose kind shows a
    /// derived value overrides it, so the handle names no space kind (decision 126). The default
    /// gives no entry.
    fn config_entries(_space: NativeSpace, _config: &SpaceConfig) -> Vec<(&'static str, Par)> {
        Vec::new()
    }

    // Added by decision 128 (kind routing): the steps of the lanes window (decision 38). The join
    // engine calls a step only for a discipline with its window (`JoinSource::Discipline`), so
    // the defaults fail closed. Changed by decision 138: the steps of the query window are the
    // trait `QueryWindow` of `Discipline::Window`.

    /// The level of a send with the named params `params`.
    fn send_level(_params: &BTreeMap<String, Par>) -> Result<Level, SpaceError> {
        Err(SpaceError::Inconsistent(NO_LANES))
    }

    /// The lane of a receive with the query `query`.
    fn receive_lane(_query: &Option<QueryParams>) -> Result<Lane, SpaceError> {
        Err(SpaceError::Inconsistent(NO_LANES))
    }
}

/// The operation around which a settle hook runs (P5b): a borrowed view. A hook copies only
/// the fields that it uses, for example to build the `SettleOp` of a re-issue.
#[derive(Clone, Copy, Debug)]
pub enum OpView<'a> {
    /// A produce.
    Produce(&'a ProduceOp),
    /// A consume.
    Consume(&'a ConsumeOp),
}

/// The steps of a family after the dispatch (P5 design v3, A.3.4). The family agent opens the
/// transaction of an operation and reads the config once. The agent of the family that the
/// config names then runs the operation in that transaction.
pub trait FamilySpace: SpaceAgent {
    /// Classifies the operation `op` in the open transaction `opened` (P5c, joins plan section
    /// 4.1): `Single` when the data channel of its collection holds no join group other than
    /// its own, and otherwise `Join` with the closure of its collections and the lock keys of
    /// that closure. A join and a settle with a cascade are always `Join`. The reads are not
    /// lock-checked, and the classification stages nothing.
    fn classify(&self, opened: &mut CollectionTxn, op: &SpaceOp) -> Result<JoinRoute, SpaceError>;

    /// Rule R0 of the replay design: the own first operation that the operation `op` in the
    /// open transaction `opened` declares, or `None` (`OuterStore::first_row`). The caller
    /// declares it before the classification reads the joins (`SpaceTxn::declare_own`).
    fn first_row(
        &self,
        opened: &CollectionTxn,
        op: &SpaceOp,
    ) -> Result<Option<FirstRow>, SpaceError>;

    /// Steps 3 to 8 of the collection operation `op` in the open transaction `opened`, whose
    /// config names the family of this agent (`RUN-WITH`).
    fn run_with(
        &self,
        env: &SpaceEnv,
        opened: CollectionTxn,
        op: SpaceOp,
    ) -> Result<Prepared<SpaceOutcome>, SpaceError>;

    /// The join engine (P5c) for the operation `op` in the open transaction `opened`, whose
    /// lock keys cover the closure `scope`.
    fn run_join(
        &self,
        env: &SpaceEnv,
        opened: CollectionTxn,
        scope: JoinScope,
        op: SpaceOp,
    ) -> Result<Prepared<SpaceOutcome>, SpaceError>;

    /// The allocation of `op` in the open transaction `opened`, whose config names the family of
    /// this agent (P5d, F11).
    fn run_allocate(
        &self,
        env: &SpaceEnv,
        opened: AllocationTxn,
        op: &AllocOp,
    ) -> Result<Allocation, SpaceError>;

    /// Added by decision D28 (cost mapping C1.4): step 1 of R.4 for the allocation `op`, whose
    /// config names the family of this agent, at its deferral under a firing: the issue of the
    /// anchor of its job, the first row of `run_allocate`. An outer store without an allocator
    /// stages nothing, so it charges nothing. When the job runs, it charges nothing more for that
    /// row (`JobCharges::charge_first`).
    fn charge_allocation_first_row(&self, env: &SpaceEnv, op: &AllocOp) -> Result<(), SpaceError>;
}

/// The native space agent of the family `S:D`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct GenericSpace<S, D> {
    outer: S,
    discipline: D,
}

impl<S, D> GenericSpace<S, D> {
    /// The agent of the outer store `outer` and the discipline `discipline`.
    pub const fn new(outer: S, discipline: D) -> Self { Self { outer, discipline } }

    /// The outer store of the family.
    pub(crate) fn outer(&self) -> &S { &self.outer }

    /// The discipline of the family.
    pub(crate) fn discipline(&self) -> &D { &self.discipline }
}

/// The channels of one collection operation, in the order of its lock keys: the config channel
/// `C(sid)`, the space counter `S(sid)`, the collection counter `S(sid,k)` and the data channel
/// `D(sid,k)`.
#[derive(Clone, Debug, PartialEq)]
pub struct CollectionChannels {
    keys: [Par; 4],
}

impl CollectionChannels {
    /// The channels of the collection `key` of `space` in the outer store `outer`.
    pub fn new<S: OuterStore>(outer: &S, space: NativeSpace, key: &CollectionKey) -> Self {
        Self {
            keys: [
                namespace::gprivate(namespace::config_channel(space)),
                namespace::gprivate(namespace::space_counter(space)),
                outer.counter_channel(space, key),
                outer.data_channel(space, key),
            ],
        }
    }

    /// The config channel `C(sid)`.
    pub fn config(&self) -> &Par {
        let [config, _, _, _] = &self.keys;
        config
    }

    /// The space counter `S(sid)`.
    pub fn space_counter(&self) -> &Par {
        let [_, space_counter, _, _] = &self.keys;
        space_counter
    }

    /// The collection counter `S(sid,k)`.
    pub fn counter(&self) -> &Par {
        let [_, _, counter, _] = &self.keys;
        counter
    }

    /// The data channel `D(sid,k)`.
    pub fn data(&self) -> &Par {
        let [_, _, _, data] = &self.keys;
        data
    }

    /// The lock keys of a collection operation: every channel that it can touch (readiness
    /// review S2). The space counter is a lock key, because the first operation on a collection
    /// consumes it.
    pub fn lock_keys(&self) -> &[Par; 4] { &self.keys }

    fn counters(&self) -> CounterChannels<'_> {
        CounterChannels {
            space: self.space_counter(),
            collection: self.counter(),
        }
    }
}

/// The kind of a staged operation, to check its receipt and to build the outcome. The staged
/// list holds one byte for each operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Staged {
    /// A take or a put of a counter.
    Counter(CounterOp),
    /// A produce that stores its record.
    Store,
    /// A consume that parks its continuation.
    Park,
    /// A fire of a continuation of the program. The outcome dispatches every result of its
    /// receipt.
    Fire,
    /// A fire of a continuation of the program whose outcome dispatches only the first results
    /// of its receipt. Their count is the next entry of the prefix list of the plan: a consume
    /// over `[D; n]` that retires the other members of a set class binds only the first (F3).
    FirePrefix,
    /// A consume fire that retires a stored member of a set class (P5a, F3). It is never
    /// dispatched.
    Retire,
    /// A consume fire that lifts a stored record out of its collection during a settle (P5b,
    /// F2). It is never dispatched.
    Lift,
    /// A fire of a waiter with two or more binds (P5c). Its continuation record has the slots
    /// of version 2, and the outcome dispatches every result of its receipt in the bind order of
    /// the receive.
    JoinFire,
    /// Added by decision 92: the anchor of the transaction, a consume fire on `C(sid)` that
    /// leaves the config record in place (`spaces::anchor`). It is never dispatched.
    Anchor,
}

/// Added by decision 102 (plan v4 C4.2, rules CR-1 and CR-14): the order of the pick helpers
/// of [`Cx`] in play.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PickMode {
    /// A pick shuffles the DR-75 order of its candidates once (CR-1).
    Random,
    /// A pick keeps the DR-75 order: the restage of R-A (CR-14).
    Canonical,
}

/// What the plans of one operation share.
struct Plan<'a> {
    data: &'a Par,
    /// The config of the space, read once at the begin of the operation. A VectorDB plan
    /// reads its metric and its `capacity` from it (P6, design v3 4.0).
    config: &'a SpaceConfig,
    matcher: &'a SpaceMatcher,
    staged: Vec<Staged>,
    /// The class of each staged row, in staging order (cost mapping C1.1). The commit charges
    /// each row as the host operation of its class.
    classes: Vec<RowClass>,
    /// The dispatched counts of the `FirePrefix` fires, in staging order. A head-only plan
    /// stages none, so the list never allocates for it.
    prefixes: Vec<usize>,
    /// The value of the collection counter before the bump of this round, or `None` for a
    /// discipline without a counter.
    bumped: Option<i64>,
    /// The fires of this transaction, its settles included (I-21). Every fire loop of the
    /// transaction counts on it, so one transaction makes at most `FIRE_ROUND_CAP` fires.
    rounds: FireRounds,
    /// Changed by decision 138: the commit capture of the transaction, or `None` for a space
    /// whose discipline has none (`Discipline::commit_capture`). It records the staged stores,
    /// and after the commit it gives the effect of the transaction, with no error path.
    capture: Option<Box<dyn CommitCapture>>,
    /// The claims of a program job on a `seq` space (P7, SQ-3), or `None`. The job opens them
    /// after CHECK-READY. Every staging primitive of [`Cx`] claims the channels that it uses,
    /// and the job stores the claims of its committed rows after the commit (SQ-4).
    seq: Option<SeqClaims>,
    /// The checker of the theory of the space, or `None` (P7, TH-6). The config read resolved
    /// it, so the plan reads nothing more for it.
    theory: Option<Arc<dyn SpaceTheory>>,
    /// Changed by decision 124 (L6): the leases of the transaction, in order (P7, TH-9): those of
    /// the admission, then one for each proven stored datum of each fire, at the fire. Two or
    /// more fail the transaction with `NestedCommitGuard` after its staging. The transaction then
    /// commits its staged operations, and the job raises the error (rule R6, ruling B9).
    leases: Vec<Box<dyn TheoryCommitLease>>,
    /// Added by decision 92: the job of the transaction. Each staging primitive of [`Cx`]
    /// compares the random state of its operation with the job for the own flag of its row, which
    /// the commit check of decision 92 reads.
    job: &'a SpaceJob,
    /// Rule R0 of the replay design: the hash of the source of the declared own first operation,
    /// or `None` for a plan that stages its anchor first.
    declared: Option<Blake2b256Hash>,
    /// The class of the first own row of the operation ([`first_class`]).
    first_class: RowClass,
    /// The class of each later own row of an element that fired, by the hash of its source
    /// (cost mapping C1.1).
    element_classes: BTreeMap<Blake2b256Hash, RowClass>,
    /// Rule R7 of the replay design: the fires whose hold an earlier staging of the transaction
    /// refused. Each later staging of the transaction skips them.
    excluded: Vec<FireIdentity>,
    /// Added by decision 102 (plan v4 C4.2, rule CR-14): true when a pick of the staging
    /// shuffled two or more candidates. Only then can a failure of the staging depend on the
    /// pick, so only then does R-A restage.
    picked: bool,
    /// Added by decision 102 (plan v4 C4.2): the order of the pick helpers in play. It is
    /// `Random` for the first staging and `Canonical` for the restage of R-A.
    order: PickMode,
}

impl Plan<'_> {
    /// Added by decision 102 (plan v4 C4.3, rule CR-14): true when R-A restages after the
    /// staging failed with `error` in the mode `mode`: in play, after a pick that shuffled two
    /// or more candidates, with a positional error or `SeqConcurrent` (U5). The restage itself
    /// keeps the DR-75 order and sets no pick flag, so it never restages again.
    fn restages(&self, mode: SpaceMode, error: &SpaceError) -> bool {
        match (mode, self.picked) {
            (SpaceMode::Play, true) => {
                error.is_positional() || matches!(error, SpaceError::SeqConcurrent { .. })
            }
            (SpaceMode::Play, false) | (SpaceMode::Replay | SpaceMode::Reporting, _) => false,
        }
    }

    /// Added by decision 102 (plan v4 C4.3, rule CR-14): resets the plan for the restage of
    /// R-A or of rule R7 after the transaction discarded its staged operations (steps 2, 3, 4
    /// and 6). The staged list, the row classes, the classes of the elements, the prefixes, the
    /// bump, the fire count, the commit capture and the pick flag start again. The leases and
    /// the seq claims go back to `restart`. The excluded fires stay (rule R7). The pick helpers
    /// then keep the DR-75 order.
    fn restart(&mut self, restart: &Restart) {
        self.staged.clear();
        self.classes.clear();
        self.element_classes.clear();
        self.prefixes.clear();
        self.bumped = None;
        self.rounds = FireRounds::new();
        if let Some(capture) = self.capture.as_mut() {
            capture.restart();
        }
        self.leases.truncate(restart.leases);
        self.picked = false;
        self.order = PickMode::Canonical;
        if let (Some(claims), Some(snapshot)) = (self.seq.as_mut(), restart.seq.as_ref()) {
            claims.rewind(snapshot);
        }
    }

    /// Appends the row `kind` with the class `class` to the staged list. A row that is not an
    /// anchor takes the open seq claims (rule CR-24).
    fn push_row(&mut self, kind: Staged, class: RowClass) {
        let anchor = matches!(kind, Staged::Anchor);
        self.staged.push(kind);
        self.classes.push(class);
        match (anchor, self.seq.as_mut()) {
            (true, _) | (false, None) => {}
            (false, Some(seq)) => seq.close_row(self.staged.len() - 1),
        }
    }
}

/// Added by decision 102 (plan v4 C4.3, rule CR-14, F6): where a restage of R-A or of rule R7
/// starts: the count of the leases that the admission of the operation gave, and the seq claims
/// of the job after the claims of its own channels.
struct Restart {
    leases: usize,
    seq: Option<SeqSnapshot>,
}

impl Restart {
    /// The start of a restage of the plan `plan`, taken before its first staging.
    fn of(plan: &Plan<'_>) -> Self {
        Self {
            leases: plan.leases.len(),
            seq: plan.seq.as_ref().map(SeqClaims::snapshot),
        }
    }
}

/// Rule R7 of the replay design: the identity of a fire, the source hashes of its consume and
/// of its produces in COMM order. The repeat counts of a COMM do not take part.
#[derive(Clone, Debug, PartialEq, Eq)]
struct FireIdentity {
    consume: Blake2b256Hash,
    produces: Vec<Blake2b256Hash>,
}

impl FireIdentity {
    /// The identity of the fire of the COMM `comm`.
    fn of(comm: &COMM) -> Self {
        let mut produces = Vec::<Blake2b256Hash>::with_capacity(comm.produces.len());
        produces.extend(comm.produces.iter().map(|produce| produce.hash.clone()));
        Self {
            consume: comm.consume.hash.clone(),
            produces,
        }
    }

    /// True when the fire of the consume `consume` with the produces `produces` has this
    /// identity.
    fn is(&self, consume: &Consume, produces: &[&Produce]) -> bool {
        self.consume == consume.hash
            && self.produces.len() == produces.len()
            && self
                .produces
                .iter()
                .zip(produces)
                .all(|(hash, produce)| *hash == produce.hash)
    }
}

/// Rule R5 of the replay design: true when the recorded COMM `comm` is the fire of the consume
/// `consume` with the produces `produces`, in COMM order. The repeat counts do not take part.
fn records_fire(comm: &COMM, consume: &Consume, produces: &[&Produce]) -> bool {
    comm.consume.hash == consume.hash
        && comm.produces.len() == produces.len()
        && comm
            .produces
            .iter()
            .zip(produces)
            .all(|(recorded, produce)| recorded.hash == produce.hash)
}

/// Who issues the record of a store or of a produce-side fire (cost mapping C1.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Issuer {
    /// The plan of the operation: its element, or a record that the job stores itself.
    Plan,
    /// The removal of a stored record that the transaction issues again, as the store held it:
    /// a restore of Rule E, a second send, a re-offer of a lifted record, or a land. The row
    /// charges as `produce_peeks` restores a datum ([`RowClass::Restore`]).
    Removed,
}

/// A stored datum that a match binds (P7, TH-6): its payload as its send carried it, and the
/// values that the pattern of its bind captures. The theory of the space checks each stored
/// datum of a match after the guard admitted the match.
#[derive(Clone, Copy, Debug)]
pub struct StoredMatch<'a> {
    /// The payload of the stored datum, without its envelope.
    pub payload: &'a ListParWithRandom,
    /// The values that the pattern of its bind captures.
    pub captures: &'a ListParWithRandom,
}

/// Where the datum of a match is (P7, TH-6): a record of the store, or a datum in flight (the
/// datum of a send, or a record that a cascade, a re-offer or a second send carries). The theory
/// checks only stored data at a match: a datum in flight was admitted when it was sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Held {
    /// A record of the store.
    Stored,
    /// A datum in flight.
    InFlight,
}

/// Added by decision 102 (plan v4 C7.22, rule CR-19 case 3, F22): the datum that a produce-side
/// fire offers. A cascade re-offer of a stored persistent record keeps the source of that record.
/// Every re-offer of the record has that source, also a re-offer by a job of another chain, so
/// the row of such a re-offer is not unique to its job (`SpaceJob::owns_first_reoffer`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offered {
    /// A datum in flight: the element of an operation, a second send, a restored record, or a
    /// record that a lift removed.
    InFlight,
    /// A stored persistent record that a cascade offers again. The record stays stored.
    StoredPersistent,
}

/// A produce-side fire: the head waiter that the datum fires, and the values that it binds.
pub struct OfferFire {
    /// True for a persistent send.
    pub persistent: bool,
    /// The waiter that the datum fires.
    pub waiter: ParWaiter,
    /// The values that the waiter binds.
    pub matched: ListParWithRandom,
    /// Added by decision 102 (plan v4 C7.22): the datum that the fire offers.
    pub offered: Offered,
}

/// A consume-side fire of one record: the record (the plan's own copy), the values that it
/// binds, and its index in the staged view of its channel.
pub struct ReceiveFire {
    /// The fired record.
    pub head: ParDatum,
    /// The values that the record binds.
    pub matched: ListParWithRandom,
    /// The index of the record in the staged view of its channel.
    pub view_index: i32,
}

/// The view and the staging primitives of one collection operation (P5 design v3, A.3.3). A
/// plan reads the staged view and stages only through these methods, so every staged row
/// records its class (cost mapping C1.1). `Cx` exposes no raw transaction. Changed by decision
/// 90 (decision 69): the legacy chain of decision 45 (Option P) is gone.
pub struct Cx<'c, 'p> {
    txn: &'c mut ParSpaceTxn,
    plan: &'c mut Plan<'p>,
}

impl<'p> Cx<'_, 'p> {
    /// The data channel `D(sid,k)` of the collection of the operation.
    pub fn data_channel(&self) -> &'p Par { self.plan.data }

    /// The config of the space of the operation (P6, design v3 4.0). It is the config that the
    /// begin of the operation read once, so a plan only borrows it.
    pub fn config(&self) -> &'p SpaceConfig { self.plan.config }

    /// The value of the collection counter before the bump of this round, or `None` for a
    /// discipline without a counter. Each round bumps the counter, so the value differs in every
    /// round, also for a re-issued persistent operation that keeps its first-round order
    /// (decision 43). The body of a `K_lift` continuation needs it (P5b).
    pub fn bumped(&self) -> Option<i64> { self.plan.bumped }

    /// The fires of the transaction so far (I-21). The settle before the plan, the plan and the
    /// settle after it count on this one `FireRounds`, so the transaction makes at most
    /// `FIRE_ROUND_CAP` fires.
    pub fn rounds(&mut self) -> &mut FireRounds { &mut self.plan.rounds }

    /// The records of the collection in the staged view, shared with the store (decision 163).
    pub fn data(&mut self) -> Result<&[Arc<ParDatum>], SpaceError> {
        let channel = self.plan.data;
        self.data_on(channel)
    }

    /// The waiting continuations of the collection in the staged view, shared with the store.
    pub fn waiters(&mut self) -> Result<&[Arc<ParWaiter>], SpaceError> {
        let channel = self.plan.data;
        self.waiters_on(channel)
    }

    /// The records of `channel` in the staged view. The lock keys of the operation must hold
    /// `channel`.
    pub fn data_on(&mut self, channel: &Par) -> Result<&[Arc<ParDatum>], SpaceError> {
        Ok(self.txn.data(channel)?)
    }

    /// The waiting continuations of `channel` in the staged view. The lock keys of the operation
    /// must hold `channel`.
    pub fn waiters_on(&mut self, channel: &Par) -> Result<&[Arc<ParWaiter>], SpaceError> {
        Ok(self.txn.continuations(std::slice::from_ref(channel))?)
    }

    /// The indices of the records of `channel` in the canonical order of DR-75, the base of the
    /// replay order (decision 102). Changed by decision 102 (plan v4 C4.1): the text before was
    /// "(decision 41)".
    /// Added by decision 102 (plan v4 C5.7): kept DR-75, because it defines the order.
    pub fn canonical_data_order(&mut self, channel: &Par) -> Result<Vec<usize>, SpaceError> {
        Ok(canonical_data_order(self.txn.data(channel)?))
    }

    /// The indices of the waiting continuations of `channel` in the canonical order of DR-75,
    /// the base of the replay order (decision 102).
    /// Added by decision 102 (plan v4 C5.7): kept DR-75, because it defines the order.
    pub fn canonical_waiter_order(&mut self, channel: &Par) -> Result<Vec<usize>, SpaceError> {
        Ok(canonical_continuation_order(
            self.txn.continuations(std::slice::from_ref(channel))?,
        ))
    }

    /// Added by decision 102 (plan v4 C4.1, rules CR-1 and CR-4): the indices of the records of
    /// `channel` in the order of a pick of the operation `source`. Play shuffles the DR-75 order
    /// once, or keeps it in the restage of R-A. Replay puts first the records that the recorded
    /// row names, in DR-75 order, and then the other records in DR-75 order.
    pub fn pick_data_order(
        &mut self,
        channel: &Par,
        source: RSpaceOperationSource<'_>,
    ) -> Result<Vec<usize>, SpaceError> {
        let order = self.canonical_data_order(channel)?;
        self.pick_order(order, source, |txn, comm, index| {
            let datum = match txn.data(channel)?.get(index) {
                Some(datum) if comm.produces.contains(&datum.source) => datum.clone(),
                Some(_) => return Ok(false),
                None => return Err(SpaceError::Inconsistent(PICK_OUTSIDE_VIEW)),
            };
            names_record(txn, comm, &datum, source)
        })
    }

    /// Added by decision 102 (plan v4 C4.1): [`Cx::pick_data_order`] of the records of
    /// `channel` and the record in flight `extra`, which has the index of the count of the
    /// records (`canonical_data_order_with`). A VectorDB offer ranks its datum among the stored
    /// records with it.
    pub fn pick_data_order_with(
        &mut self,
        channel: &Par,
        extra: &ParDatum,
        source: RSpaceOperationSource<'_>,
    ) -> Result<Vec<usize>, SpaceError> {
        let order = canonical_data_order_with(self.txn.data(channel)?, extra);
        self.pick_order(order, source, |txn, comm, index| {
            let datum = match txn.data(channel)?.get(index) {
                Some(datum) if comm.produces.contains(&datum.source) => datum.clone(),
                Some(_) => return Ok(false),
                None if comm.produces.contains(&extra.source) => {
                    return names_record(txn, comm, extra, source)
                }
                None => return Ok(false),
            };
            names_record(txn, comm, &datum, source)
        })
    }

    /// Added by decision 102 (plan v4 C4.1, rules CR-1 and CR-4): the indices of the waiting
    /// continuations of `channel` in the order of a pick of the operation `source`. Replay puts
    /// first the waiter whose source is the consume of the recorded COMM.
    pub fn pick_waiter_order(
        &mut self,
        channel: &Par,
        source: RSpaceOperationSource<'_>,
    ) -> Result<Vec<usize>, SpaceError> {
        let order = self.canonical_waiter_order(channel)?;
        self.pick_order(order, source, |txn, comm, index| {
            names_waiter(txn, comm, std::slice::from_ref(channel), index)
        })
    }

    /// Rules R5 and R7 of the replay design: true when the plan may not stage the fire of the
    /// consume `consume` with the produces `produces`, in COMM order, for the operation
    /// `incoming`. Play skips a fire whose hold an earlier staging of the transaction refused
    /// (rule R7). Rigged replay stages a fire only when the recorded row of `incoming` holds its
    /// COMM (rule R5). A site asks after every check that can refuse or fail the fire. So replay
    /// runs each check of play, and it meets each error of play at the same place (rule R6).
    pub fn excludes(
        &mut self,
        incoming: RSpaceOperationSource<'_>,
        consume: &Consume,
        produces: &[&Produce],
    ) -> bool {
        match self.txn.mode() {
            SpaceMode::Play => self
                .plan
                .excluded
                .iter()
                .any(|fire| fire.is(consume, produces)),
            SpaceMode::Replay | SpaceMode::Reporting => match self.txn.recorded_comms(incoming) {
                Some(comms) => !comms
                    .iter()
                    .any(|comm| records_fire(comm, consume, produces)),
                None => true,
            },
        }
    }

    /// Added by decision 102 (plan v4 C4.1): the pick order of the DR-75 order `order` of the
    /// operation `source`, by the mode of the transaction. In play the `Random` order shuffles
    /// `order` once with the base play order, and it sets the pick flag when two or more
    /// candidates take part (CR-1, CR-14). The `Canonical` order keeps `order`. In replay a
    /// candidate that `named` names for a recorded COMM of `source` comes first, and the
    /// partition keeps the DR-75 order on both sides (CR-4). A Stored row, or no row, names no
    /// candidate.
    fn pick_order(
        &mut self,
        order: Vec<usize>,
        source: RSpaceOperationSource<'_>,
        named: impl Fn(&mut ParSpaceTxn, &COMM, usize) -> Result<bool, SpaceError>,
    ) -> Result<Vec<usize>, SpaceError> {
        match (self.txn.mode(), self.plan.order) {
            (SpaceMode::Play, PickMode::Random) => {
                if order.len() >= 2 {
                    self.plan.picked = true;
                }
                Ok(self.txn.play_order(order)?)
            }
            (SpaceMode::Play, PickMode::Canonical) => Ok(order),
            (SpaceMode::Replay | SpaceMode::Reporting, _) => {
                let comms = match self.txn.recorded_comms(source) {
                    Some(comms) if !comms.is_empty() => comms,
                    Some(_) | None => return Ok(order),
                };
                let mut ordered = Vec::<usize>::with_capacity(order.len());
                let mut rest = Vec::<usize>::with_capacity(order.len());
                for index in order {
                    let mut hit = false;
                    for comm in &comms {
                        if named(self.txn, comm, index)? {
                            hit = true;
                            break;
                        }
                    }
                    match hit {
                        true => ordered.push(index),
                        false => rest.push(index),
                    }
                }
                ordered.append(&mut rest);
                Ok(ordered)
            }
        }
    }

    /// The spatial match of `pattern` against `data`.
    pub fn bind(
        &self,
        pattern: &BindPattern,
        data: &ListParWithRandom,
    ) -> Option<ListParWithRandom> {
        self.plan.matcher.bind(pattern, data)
    }

    /// True when the space has a theory (P7, TH-6). A site that must read a stored payload for
    /// the theory reads it only then, so a space without a theory does no work for it.
    pub fn has_theory(&self) -> bool { self.plan.theory.is_some() }

    /// The `where` guard of `continuation` over `matched` (decision 37), and then the check of
    /// the theory of the space on each datum of `stored` (P7, TH-6). A refusal of
    /// either is a guard refusal.
    pub fn admits(
        &mut self,
        continuation: &TaggedContinuation,
        matched: &ListParWithRandom,
        stored: &[StoredMatch<'_>],
    ) -> Result<bool, SpaceError> {
        match self.plan.matcher.admits(continuation, matched) {
            true => self.theory_admits(stored),
            false => Ok(false),
        }
    }

    /// The `where` guard of `continuation` over the values `matched` of every bind, in bind
    /// order (decision 37: once, after every bind matched), and then the check of the theory of
    /// the space on each datum of `stored` (P7, TH-6).
    pub fn admits_all(
        &mut self,
        continuation: &TaggedContinuation,
        matched: &[ListParWithRandom],
        stored: &[StoredMatch<'_>],
    ) -> Result<bool, SpaceError> {
        match self.plan.matcher.admits_all(continuation, matched) {
            true => self.theory_admits(stored),
            false => Ok(false),
        }
    }

    /// The `where` guard of `continuation` over `matched` (decision 37), and then the check of
    /// the theory of the space on each stored record of `members`, with the values
    /// `matched` as the captures of each (P7, TH-6: each stored member of a list). `stored` gives
    /// the record of a stored member, or `None` for the element in flight, which its send
    /// admitted. The decode of each payload (`payload_of`) and its buffer happen only for a space
    /// with a theory and only after the guard admitted the match, so a
    /// space without a theory does no work for them.
    pub fn admits_records<T>(
        &mut self,
        continuation: &TaggedContinuation,
        matched: &ListParWithRandom,
        members: &[T],
        stored: impl Fn(&T) -> Option<&ListParWithRandom>,
        payload_of: fn(&ListParWithRandom) -> Result<ListParWithRandom, SpaceError>,
    ) -> Result<bool, SpaceError> {
        match self.plan.matcher.admits(continuation, matched) {
            false => Ok(false),
            true => {
                let theory = self.plan.theory.as_deref();
                members_theory_admits(theory, matched, members, stored, payload_of)
            }
        }
    }

    /// The spatial match of `pattern` against `data`, then the guard, then the check of the
    /// theory on `data` when it is `held` in the store (P7, TH-6): `None` when one refuses.
    pub fn matches(
        &mut self,
        pattern: &BindPattern,
        data: &ListParWithRandom,
        continuation: &TaggedContinuation,
        held: Held,
    ) -> Result<Option<ListParWithRandom>, SpaceError> {
        let Some(matched) = self.plan.matcher.bind(pattern, data) else {
            return Ok(None);
        };
        let admitted = match held {
            Held::Stored => self.admits(continuation, &matched, &[StoredMatch {
                payload: data,
                captures: &matched,
            }])?,
            Held::InFlight => self.admits(continuation, &matched, &[])?,
        };
        Ok(admitted.then_some(matched))
    }

    /// TH-6: the check of the theory of the space on each datum of `stored`, in order. A verdict
    /// that is not `Proven` refuses the match. Changed by decision 124 (L6): the check reserves
    /// nothing (`Cx::lease_stored`). The text before: "and a `Proven` verdict adds its lease to
    /// the transaction (TH-9)". A space without a theory admits every match and does no work.
    pub(crate) fn theory_admits(&self, stored: &[StoredMatch<'_>]) -> Result<bool, SpaceError> {
        theory_admits_with(self.plan.theory.as_deref(), stored)
    }

    /// Added by decision 124 (L6, CR30 D-b): the fire that commits
    /// takes one lease for each of the `count` stored data that its check proved (TH-9). Call it
    /// once, after the last place that can drop the fire. `commit_lease` may give `None`, so the
    /// vector reserves nothing.
    pub fn lease_stored(&mut self, count: usize) {
        let Some(theory) = &self.plan.theory else {
            return;
        };
        for _ in 0..count {
            self.plan.leases.extend(theory.commit_lease());
        }
    }

    /// The head of the entries of one side: its index in `entries` and its order. The scan
    /// decodes each envelope (`ord_of`), and it copies nothing. The entries may be the shared
    /// entries of the staged view (decision 163).
    pub(crate) fn scan_head<D: Discipline, T: Serialize, W: Borrow<T>>(
        discipline: &D,
        side: Side,
        entries: &[W],
        ord_of: fn(&T) -> Result<i64, SpaceError>,
    ) -> Result<Option<(usize, i64)>, SpaceError> {
        let mut ordered = Vec::<Ordered<'_, T>>::with_capacity(entries.len());
        for entry in entries {
            let entry = entry.borrow();
            ordered.push(Ordered {
                ord: ord_of(entry)?,
                entry,
            });
        }
        let head = discipline.head(side, &ordered)?;
        Ok(head.and_then(|index| ordered.get(index).map(|entry| (index, entry.ord))))
    }

    /// The head waiting continuation of the collection in the staged view. The scan decodes each
    /// envelope, and only the head is copied.
    pub fn head_waiter<D: Discipline>(
        &mut self,
        discipline: &D,
    ) -> Result<Option<ParWaiter>, SpaceError> {
        let waiters = self
            .txn
            .continuations(std::slice::from_ref(self.plan.data))?;
        head_waiter_of(discipline, waiters)
    }

    /// The head record of the collection in the staged view, with its index in the view. The
    /// scan decodes each envelope, and only the head is copied.
    pub fn head_datum<D: Discipline>(
        &mut self,
        discipline: &D,
    ) -> Result<Option<(usize, ParDatum)>, SpaceError> {
        let records = self.txn.data(self.plan.data)?;
        let head = Self::scan_head(discipline, Side::Data, records, datum_ord)?;
        match head.and_then(|(index, _)| records.get(index).map(|datum| (index, datum))) {
            Some((index, datum)) => Ok(Some((index, (**datum).clone()))),
            None => Ok(None),
        }
    }

    /// The order of the head of `side` of the collection in the staged view, or `None` for an
    /// empty side. The scan copies nothing.
    pub fn head_ord<D: Discipline>(
        &mut self,
        discipline: &D,
        side: Side,
    ) -> Result<Option<i64>, SpaceError> {
        let data = self.plan.data;
        let head = match side {
            Side::Data => Self::scan_head(discipline, side, self.txn.data(data)?, datum_ord)?,
            Side::Waiters => Self::scan_head(
                discipline,
                side,
                self.txn.continuations(std::slice::from_ref(data))?,
                waiter_ord,
            )?,
        };
        Ok(head.map(|(_, ord)| ord))
    }

    /// The number of entries of `side` of the collection in the staged view.
    pub fn side_len(&mut self, side: Side) -> Result<usize, SpaceError> {
        let data = self.plan.data;
        Ok(match side {
            Side::Data => self.txn.data(data)?.len(),
            Side::Waiters => self.txn.continuations(std::slice::from_ref(data))?.len(),
        })
    }

    /// True when the element of an operation reaches the head of `side` of the collection. A
    /// fresh element (`reissued` is `None`) joins the tail, so it reaches the head only of an
    /// empty side. A re-issued persistent element with the first-round order `reissued`
    /// re-enters at its place (decision 43): at the head when its side is empty or its order
    /// precedes the order of the head. An element in flight is stored nowhere, so a stored entry
    /// with its order is `Inconsistent`.
    pub fn at_head<D: Discipline>(
        &mut self,
        discipline: &D,
        side: Side,
        reissued: Option<i64>,
    ) -> Result<bool, SpaceError> {
        let Some(ord) = reissued else {
            let queued = self.side_len(side)?;
            return Ok(discipline.reaches_head(side, queued));
        };
        let Some(head) = self.head_ord(discipline, side)? else {
            return Ok(true);
        };
        match ord == head {
            true => Err(SpaceError::Inconsistent(
                "a re-issued element shares its order with a stored entry",
            )),
            false => discipline.precedes(side, ord, head),
        }
    }

    /// Fails when `side` of the collection already holds the most entries of its bound: a cell
    /// holds one record and one waiter (F15, `CellOccupied`), and a VectorDB space bounds the
    /// records of each collection by its `capacity` (P6, `CapacityExceeded`). The check reads
    /// the size of the side and stages nothing. Decision 158 decides what the job then commits
    /// before it raises the error. A side without a bound does no work.
    pub fn check_capacity<D: Discipline>(&mut self, side: Side) -> Result<(), SpaceError> {
        let Some(bound) = D::default().bound(self.plan.config, side)? else {
            return Ok(());
        };
        let held = self.side_len(side)?;
        match held >= bound.limit() {
            true => Err(bound.full()),
            false => Ok(()),
        }
    }

    /// The one-channel group of `channel`.
    fn channel_list(&self, channel: &Par) -> Vec<Par> {
        let mut channels = Vec::<Par>::with_capacity(1);
        channels.push(channel.clone());
        channels
    }

    /// The one-pattern list of `pattern`.
    fn pattern_list(&self, pattern: &BindPattern) -> Vec<BindPattern> {
        let mut patterns = Vec::<BindPattern>::with_capacity(1);
        patterns.push(pattern.clone());
        patterns
    }

    /// Appends the row `kind` with the class `class` to the staged list ([`Plan::push_row`]).
    fn push_row(&mut self, kind: Staged, class: RowClass) { self.plan.push_row(kind, class) }

    /// Rule R0 of the replay design: stages the anchor of the transaction before an operation
    /// that is not the declared one, when the plan declared its own first operation and nothing
    /// is staged. The operation is the declared one when it is the job's own (`own`) and the
    /// source hash that `source` gives is the declared hash. A re-offer of a stored persistent
    /// record is never the job's own, so as a first operation it stages the anchor first, also
    /// when its source is the declared one (rule CR-19 case 3, F22). A plan without a declaration
    /// staged its anchor before the plan ran ([`run_plan`]). `source` runs only when it decides.
    fn anchor_before(
        &mut self,
        own: bool,
        source: impl FnOnce() -> Blake2b256Hash,
    ) -> Result<(), SpaceError> {
        let first = match (&self.plan.declared, self.plan.staged.is_empty(), own) {
            (Some(declared), true, true) => *declared != source(),
            (Some(_), true, false) => true,
            (Some(_), false, _) | (None, _, _) => false,
        };
        match first {
            true => stage_anchor(self.txn, self.plan),
            false => Ok(()),
        }
    }

    /// The class of a row that the plan issues itself (cost mapping C1.1): the class of its
    /// element for an own row, and a host row otherwise.
    fn plan_class(&self, own: bool, source: &Blake2b256Hash) -> RowClass {
        match own {
            true => self
                .plan
                .element_classes
                .get(source)
                .copied()
                .unwrap_or(self.plan.first_class),
            false => RowClass::Host,
        }
    }

    /// Records the own fire of the element with the source hash `source` (cost mapping C1.1).
    /// Each later row of the element issues it again: a persistent element as `reissue_produce`
    /// and `reissue_consume` do, and a non-persistent element as `produce_peeks` restores a
    /// datum. A fire that is not the job's own records nothing.
    fn note_fire(&mut self, own: bool, source: &Blake2b256Hash, persist: bool) {
        match own {
            false => {}
            true => {
                let class = match persist {
                    true => RowClass::Reissue,
                    false => RowClass::Restore,
                };
                self.plan.element_classes.insert(source.clone(), class);
            }
        }
    }

    /// Claims `channel` in the role `role` for a program job on a `seq` space (P7, SQ-3). Every
    /// other job claims nothing. A refused claim aborts the deploy with `SeqConcurrent` before
    /// the primitive stages anything.
    fn claim(&mut self, channel: &Par, role: ClaimRole) -> Result<(), SpaceError> {
        match self.plan.seq.as_mut() {
            Some(seq) => seq.claim(channel, role),
            None => Ok(()),
        }
    }

    /// Checks the claims of a fire over the waiter channels `channels` and the data channels of
    /// `candidates`, as the fire takes them (SQ-3, QF-15), and takes none of them. For a program
    /// job on a `seq` space, a refused claim fails with `SeqConcurrent`. Every other job checks
    /// nothing.
    ///
    /// Added by the base change to ca-canary (rule R6 of the replay design): a claim is a check
    /// that can fail a fire, so a site runs it before the exclusion check of the fire
    /// ([`Cx::excludes`]). Rigged replay then meets each refusal of play at the same place, also
    /// for a fire that its record does not hold.
    pub fn check_fire_claims(
        &self,
        channels: &[Par],
        candidates: &[ParCandidate],
    ) -> Result<(), SpaceError> {
        let Some(seq) = self.plan.seq.as_ref() else {
            return Ok(());
        };
        for channel in channels {
            seq.check(channel, ClaimRole::Waiter)?;
        }
        for candidate in candidates {
            seq.check(&candidate.channel, ClaimRole::Data)?;
        }
        Ok(())
    }

    /// Stages the store of `record` on the data channel of the collection, issued by the plan.
    pub fn store(&mut self, record: ListParWithRandom, persist: bool) -> Result<(), SpaceError> {
        let channel = self.plan.data;
        self.store_on(channel, record, persist, Issuer::Plan)
    }

    /// Stages the store of `record` on `channel`, issued by `issuer`: a record of the
    /// collection, a PathMap marker (P5e), or a re-store of a removed record (decision 45,
    /// Rule E).
    pub fn store_on(
        &mut self,
        channel: &Par,
        record: ListParWithRandom,
        persist: bool,
        issuer: Issuer,
    ) -> Result<(), SpaceError> {
        self.claim(channel, ClaimRole::Data)?;
        // Added by decision 92: the anchor goes first, so the capture index below counts it.
        let own = self.plan.job.owns(&record.random_state);
        self.anchor_before(own, || Produce::create(channel, &record, persist).hash)?;
        let index = self.plan.staged.len();
        if let Some(capture) = self.plan.capture.as_mut() {
            capture.store(index, channel, &record, persist);
        }
        let row = self.txn.produce(SpaceProduce {
            channel: channel.clone(),
            data: record,
            persist,
            outcome: ProduceOutcome::Store,
            own,
        })?;
        let class = match issuer {
            Issuer::Plan => self.plan_class(own, row.source.hash()),
            Issuer::Removed => RowClass::Restore,
        };
        self.push_row(Staged::Store, class);
        Ok(())
    }

    /// Stages the park of the continuation of the receive `op` on the data channel of the
    /// collection.
    pub fn park(
        &mut self,
        op: &ConsumeOp,
        continuation: TaggedContinuation,
        peeks: BTreeSet<i32>,
    ) -> Result<(), SpaceError> {
        let channels = self.channel_list(self.plan.data);
        let patterns = self.pattern_list(&op.pattern);
        self.park_on(channels, patterns, continuation, op.persistent, peeks)
    }

    /// Added by decision 102 (plan v4 C5.1, C5.6): the identity of the consume that the receive
    /// `op` with the continuation `continuation` stages on the data channel of the collection.
    /// Its park ([`Cx::park`]) and its one-bind fire have this source. A pick and the exclusion
    /// check of the receive read the recorded row of this source (rules CR-4 and R5).
    pub fn receive_source(&self, op: &ConsumeOp, continuation: &TaggedContinuation) -> Consume {
        Consume::create(
            &self.channel_list(self.plan.data),
            &self.pattern_list(&op.pattern),
            continuation,
            op.persistent,
        )
    }

    /// Stages the park of `continuation` on the channel group `channels` with `patterns`: a
    /// waiter on a prefix (P5e) or on a join (P5c).
    pub fn park_on(
        &mut self,
        channels: Vec<Par>,
        patterns: Vec<BindPattern>,
        continuation: TaggedContinuation,
        persist: bool,
        peeks: BTreeSet<i32>,
    ) -> Result<(), SpaceError> {
        for channel in &channels {
            self.claim(channel, ClaimRole::Waiter)?;
        }
        // Added by decision 92.
        let own = self.plan.job.owns_continuation(&continuation);
        self.anchor_before(own, || {
            Consume::create(&channels, &patterns, &continuation, persist).hash
        })?;
        let staged = SpaceConsume {
            channels,
            patterns,
            continuation,
            persist,
            peeks,
            outcome: ConsumeOutcome::Park,
            own,
        };
        let row = self.txn.consume(staged)?;
        let class = self.plan_class(own, row.source.hash());
        self.push_row(Staged::Park, class);
        Ok(())
    }

    /// Stages the re-store of a record that a consume-side peek removed (decision 45, Rule E) on
    /// the data channel of the collection: the same record bytes, so the same produce identity,
    /// stored again as a non-persistent record, as the host reducer's `produce_peeks` sends a
    /// peeked datum again. The row charges as `produce_peeks` restores a datum
    /// ([`Issuer::Removed`]), and the operation bumps no counter for it.
    pub fn restore(&mut self, record: ListParWithRandom) -> Result<(), SpaceError> {
        let channel = self.plan.data;
        self.restore_on(channel, record)
    }

    /// [`Cx::restore`] on `channel`: a re-stored PathMap marker (P5e) or a record of a join
    /// (P5c).
    pub fn restore_on(
        &mut self,
        channel: &Par,
        record: ListParWithRandom,
    ) -> Result<(), SpaceError> {
        self.store_on(channel, record, false, Issuer::Removed)
    }

    /// Stages a produce-side fire on the data channel of the collection, issued by the plan:
    /// `data` is the record of the staged produce, `removed` the record of the incoming candidate
    /// and `source` the identity of the produce.
    pub fn fire_offer(
        &mut self,
        fire: OfferFire,
        data: ListParWithRandom,
        removed: ListParWithRandom,
        source: Produce,
    ) -> Result<(), SpaceError> {
        let channel = self.plan.data;
        self.fire_offer_on(channel, fire, data, removed, source, Issuer::Plan)
    }

    /// [`Cx::fire_offer`] on `channel`, issued by `issuer`: a re-offer of a lifted or restored
    /// record keeps the identity of that record and charges as a restore (P5b, F2). Added by
    /// decision 102 (plan v4 C7.22): a re-offer of a stored persistent record
    /// ([`Offered::StoredPersistent`]) is not the job's own. It charges as a persistent record
    /// issued again, and as the first operation of a declared plan it stages the anchor first
    /// (rule CR-19 case 3).
    pub fn fire_offer_on(
        &mut self,
        channel: &Par,
        fire: OfferFire,
        data: ListParWithRandom,
        removed: ListParWithRandom,
        source: Produce,
        issuer: Issuer,
    ) -> Result<(), SpaceError> {
        self.claim(channel, ClaimRole::Waiter)?;
        // Added by decision 92: a re-offer of a record keeps the random state of that record.
        // Changed by decision 102 (plan v4 C7.22, F22): a re-offer of a stored persistent record
        // keeps the source of the record, which every re-offer of the record shares, so it is
        // not the job's own.
        let own = self
            .plan
            .job
            .owns_first_reoffer(&data.random_state, fire.offered);
        self.anchor_before(own, || source.hash.clone())?;
        let (offered, persist) = (fire.offered, fire.persistent);
        let channels = self.channel_list(channel);
        let mut candidates = Vec::<ParCandidate>::with_capacity(1);
        candidates.push(incoming_candidate(
            channel.clone(),
            source,
            removed,
            fire.persistent,
            fire.matched,
        ));
        let op = SpaceProduce {
            channel: channel.clone(),
            data,
            persist: fire.persistent,
            outcome: ProduceOutcome::Fire {
                channels,
                continuation: fire.waiter,
                data: candidates,
            },
            own,
        };
        let row = self.txn.produce(op)?;
        let class = match (issuer, offered) {
            (Issuer::Removed, _) => RowClass::Restore,
            (Issuer::Plan, Offered::StoredPersistent) => RowClass::Reissue,
            (Issuer::Plan, Offered::InFlight) => self.plan_class(own, row.source.hash()),
        };
        self.push_row(Staged::Fire, class);
        self.note_fire(own, row.source.hash(), persist);
        Ok(())
    }

    /// Stages a consume-side fire of the receive `op` over one record of the collection, with
    /// the parked continuation `continuation` and the peek set `peeks`. The record is the plan's
    /// own copy, so it moves into the candidate.
    pub fn fire_receive(
        &mut self,
        op: &ConsumeOp,
        fire: ReceiveFire,
        continuation: TaggedContinuation,
        peeks: BTreeSet<i32>,
    ) -> Result<(), SpaceError> {
        let channels = self.channel_list(self.plan.data);
        let patterns = self.pattern_list(&op.pattern);
        let mut candidates = Vec::<ParCandidate>::with_capacity(1);
        candidates.push(receive_candidate(self.plan.data.clone(), fire));
        let own = self.plan.job.owns_continuation(&continuation);
        let staged = SpaceConsume {
            channels,
            patterns,
            continuation,
            persist: op.persistent,
            peeks,
            outcome: ConsumeOutcome::Fire { data: candidates },
            own,
        };
        self.stage_receive_group(staged, 1)
    }

    /// Stages a consume-side fire of `continuation` over the channel group `channels` with the
    /// candidates `candidates`, one for each channel, in group order. The outcome dispatches the
    /// first `binds` results, and a row with fewer binds than candidates stages as `FirePrefix`.
    /// Changed by decision 101 (rule CR-13): a set receive and a VectorDB list receive bind one
    /// member over `[D]`, and `K_retire` rows retire the other members, so no plan of a native
    /// space stages a prefix now.
    #[allow(clippy::too_many_arguments)]
    pub fn fire_receive_group(
        &mut self,
        channels: Vec<Par>,
        patterns: Vec<BindPattern>,
        continuation: TaggedContinuation,
        persist: bool,
        peeks: BTreeSet<i32>,
        candidates: Vec<ParCandidate>,
        binds: usize,
    ) -> Result<(), SpaceError> {
        let own = self.plan.job.owns_continuation(&continuation);
        let staged = SpaceConsume {
            channels,
            patterns,
            continuation,
            persist,
            peeks,
            outcome: ConsumeOutcome::Fire { data: candidates },
            own,
        };
        self.stage_receive_group(staged, binds)
    }

    /// Added by decision 124 (plan v4 C7.9, ruling D-1): the group step of a consume-side fire,
    /// which [`Cx::fire_receive_group`] and [`Cx::fire_receive`] share. It checks the group,
    /// claims its channels, stages the anchor first when the fire is not the job's own, and
    /// stages the fire.
    fn stage_receive_group(
        &mut self,
        staged: SpaceConsume<Par, BindPattern, ListParWithRandom, TaggedContinuation>,
        binds: usize,
    ) -> Result<(), SpaceError> {
        let ConsumeOutcome::Fire { data: candidates } = &staged.outcome else {
            return Err(SpaceError::Inconsistent("a fire group stages no fire"));
        };
        let width = candidates.len();
        if staged.channels.len() != width
            || staged.patterns.len() != width
            || binds == 0
            || binds > width
        {
            return Err(SpaceError::Inconsistent(
                "a fire group does not line up its channels, patterns, candidates and binds",
            ));
        }
        for channel in &staged.channels {
            self.claim(channel, ClaimRole::Waiter)?;
        }
        for candidate in candidates {
            self.claim(&candidate.channel, ClaimRole::Data)?;
        }
        self.anchor_before(staged.own, || {
            Consume::create(
                &staged.channels,
                &staged.patterns,
                &staged.continuation,
                staged.persist,
            )
            .hash
        })?;
        let (own, persist) = (staged.own, staged.persist);
        let row = self.txn.consume(staged)?;
        let class = self.plan_class(own, row.source.hash());
        let kind = match binds == width {
            true => Staged::Fire,
            false => {
                self.plan.prefixes.push(binds);
                Staged::FirePrefix
            }
        };
        self.push_row(kind, class);
        self.note_fire(own, row.source.hash(), persist);
        Ok(())
    }

    /// Stages the retirement of stored members of a set class (P5a, F3): a consume fire of
    /// `continuation` over the channel group `channels` with the stored candidates `candidates`,
    /// one for each channel. The SET discipline builds the `K_retire` shape. The fire is never
    /// dispatched and is not a fire round.
    pub fn retire(
        &mut self,
        channels: Vec<Par>,
        patterns: Vec<BindPattern>,
        continuation: TaggedContinuation,
        candidates: Vec<ParCandidate>,
    ) -> Result<(), SpaceError> {
        self.fire_internal(Staged::Retire, channels, patterns, continuation, candidates)
    }

    /// Stages the lift of a stored record out of its collection during a settle (P5b, F2): a
    /// consume fire of `continuation` over `channels` with the stored candidates `candidates`.
    /// The STACK discipline builds the `K_lift` shape. The fire is never dispatched.
    pub fn lift(
        &mut self,
        channels: Vec<Par>,
        patterns: Vec<BindPattern>,
        continuation: TaggedContinuation,
        candidates: Vec<ParCandidate>,
    ) -> Result<(), SpaceError> {
        self.fire_internal(Staged::Lift, channels, patterns, continuation, candidates)
    }

    /// Stages a non-persistent consume fire that removes stored records and is never
    /// dispatched.
    fn fire_internal(
        &mut self,
        kind: Staged,
        channels: Vec<Par>,
        patterns: Vec<BindPattern>,
        continuation: TaggedContinuation,
        candidates: Vec<ParCandidate>,
    ) -> Result<(), SpaceError> {
        let width = candidates.len();
        match width == 0 || channels.len() != width || patterns.len() != width {
            false => {}
            true => {
                return Err(SpaceError::Inconsistent(
                    "an internal fire does not line up its channels, patterns and candidates",
                ))
            }
        }
        // SQ-3: a retirement or a lift removes stored records, so it claims their data
        // channels. A removed PathMap marker claims nothing.
        for candidate in &candidates {
            self.claim(&candidate.channel, ClaimRole::Data)?;
        }
        // Added by decision 92: a lift of a settle or a plan of the job derives its random state
        // from the job. A retirement derives it from the element that retires the class.
        let own = match kind {
            Staged::Lift => self.plan.job.owns_lift(&continuation),
            _ => self.plan.job.owns_continuation(&continuation),
        };
        // Added by decision 124 (plan v2 C7.5, rule CR-21): a lift peeks its one channel.
        let peeks = match kind {
            Staged::Lift => BTreeSet::from([0]),
            _ => BTreeSet::new(),
        };
        self.anchor_before(own, || {
            Consume::create(&channels, &patterns, &continuation, false).hash
        })?;
        let staged = SpaceConsume {
            channels,
            patterns,
            continuation,
            persist: false,
            peeks,
            outcome: ConsumeOutcome::Fire { data: candidates },
            own,
        };
        self.txn.consume(staged)?;
        self.push_row(kind, RowClass::Host);
        Ok(())
    }

    /// The re-issue of `op` with the cause `cause`: a plan that ends at the round cap (I-21) or
    /// at a divergent pair (A10) runs the rest as a new `Intent::Space`. The finish of the
    /// transaction marks it precharged when it carries a first row that the job charged and did
    /// not commit ([`run_plan`]).
    pub fn reissue(&self, op: SpaceOp, cause: ReissueCause) -> SpaceReissue {
        SpaceReissue {
            op,
            cause,
            precharged: false,
        }
    }

    // ── The primitives of the join engine (P5c) ───────────────────────────────────────────

    /// The join groups of `channel` in the staged view.
    pub fn joins_on(&mut self, channel: &Par) -> Result<&[Vec<Par>], SpaceError> {
        Ok(self.txn.joins(channel)?)
    }

    /// The waiting continuations of the join group `group` in the staged view. The lock keys
    /// of the operation must hold every channel of the group.
    pub fn group_waiters(&mut self, group: &[Par]) -> Result<&[Arc<ParWaiter>], SpaceError> {
        Ok(self.txn.continuations(group)?)
    }

    /// The indices of the waiting continuations of the join group `group` in the canonical
    /// order of DR-75, the base of the replay order (decision 102).
    /// Added by decision 102 (plan v4 C5.7): kept DR-75, because it defines the order.
    pub fn canonical_group_order(&mut self, group: &[Par]) -> Result<Vec<usize>, SpaceError> {
        Ok(canonical_continuation_order(self.txn.continuations(group)?))
    }

    /// Added by decision 102 (plan v4 C4.1, rules CR-1 and CR-4): the indices of the waiting
    /// continuations of the join group `group` in the order of a pick of the operation
    /// `source`, as [`Cx::pick_waiter_order`] gives them for one channel.
    pub fn pick_group_order(
        &mut self,
        group: &[Par],
        source: RSpaceOperationSource<'_>,
    ) -> Result<Vec<usize>, SpaceError> {
        let order = self.canonical_group_order(group)?;
        self.pick_order(order, source, |txn, comm, index| {
            names_waiter(txn, comm, group, index)
        })
    }

    /// Added by decision 124 (LP-1, L5; J1 ruling 3): the positions in `union` in the order of a
    /// pick of the operation `source`. `union` lists the waiters of the join groups `groups` of
    /// one channel as (group position, waiter index) pairs, in the canonical order of DR-75 of
    /// their union. `groups` is in the order of `joins_on`. In play each group gives its waiters
    /// in the order of [`Cx::pick_group_order`], and the groups keep their order, as the base
    /// meets each join group in turn and shuffles its waiters (ops_produce.rs:249-325). A waiter
    /// of a group that `union` does not list is not a candidate. In replay the waiter that a
    /// recorded COMM of `source` names comes first over `union`, and the others keep the order
    /// of `union` (CR-4).
    pub fn pick_union_order(
        &mut self,
        groups: &[Vec<Par>],
        union: &[(usize, usize)],
        source: RSpaceOperationSource<'_>,
    ) -> Result<Vec<usize>, SpaceError> {
        match self.txn.mode() {
            SpaceMode::Play => {
                let mut slots = Vec::<Vec<Option<usize>>>::with_capacity(groups.len());
                for group in groups {
                    let count = self.txn.continuations(group)?.len();
                    slots.push(vec![None; count]);
                }
                for (position, &(group, index)) in union.iter().enumerate() {
                    match slots.get_mut(group).and_then(|slots| slots.get_mut(index)) {
                        Some(slot) => *slot = Some(position),
                        None => return Err(SpaceError::Inconsistent(PICK_OUTSIDE_VIEW)),
                    }
                }
                let mut order = Vec::<usize>::with_capacity(union.len());
                for (group, slots) in groups.iter().zip(&slots) {
                    for index in self.pick_group_order(group, source)? {
                        match slots.get(index) {
                            Some(Some(position)) => order.push(*position),
                            Some(None) => continue,
                            None => return Err(SpaceError::Inconsistent(PICK_OUTSIDE_VIEW)),
                        }
                    }
                }
                Ok(order)
            }
            SpaceMode::Replay | SpaceMode::Reporting => {
                let mut order = Vec::<usize>::with_capacity(union.len());
                order.extend(0..union.len());
                self.pick_order(order, source, |txn, comm, position| {
                    match union
                        .get(position)
                        .and_then(|&(group, index)| Some((groups.get(group)?, index)))
                    {
                        Some((group, index)) => names_waiter(txn, comm, group, index),
                        None => Err(SpaceError::Inconsistent(PICK_OUTSIDE_VIEW)),
                    }
                })
            }
        }
    }

    /// Bumps the counters `counters` of a collection that the transaction touches (decision
    /// 31): the staged operations of the bump of the collection of the operation. The take and
    /// the put carry the stored seal of the job (cost mapping C1.3). It returns the value of the
    /// collection counter before the bump.
    pub fn bump_on(
        &mut self,
        counters: CounterChannels<'_>,
        random: &Blake2b512Random,
    ) -> Result<i64, SpaceError> {
        stage_bump(self.txn, self.plan, counters, random)
    }

    /// Stages a produce-side fire of the group `channels`: the datum `data` on `channel` fires
    /// `waiter` with `candidates`, one for each channel of the group in group order, of which
    /// exactly one is the incoming candidate (`incoming_candidate`). A group of two or more
    /// channels stages a `JoinFire`, and a group of one channel a `Fire`. Added by decision 102
    /// (plan v4 C7.22): `offered` says whether `data` is in flight or a stored persistent record
    /// that a cascade re-offers ([`Cx::fire_offer_on`]).
    #[allow(clippy::too_many_arguments)]
    pub fn fire_offer_group(
        &mut self,
        channel: &Par,
        data: ListParWithRandom,
        persist: bool,
        waiter: ParWaiter,
        channels: Vec<Par>,
        candidates: Vec<ParCandidate>,
        issuer: Issuer,
        offered: Offered,
    ) -> Result<(), SpaceError> {
        let width = candidates.len();
        if width == 0 || channels.len() != width {
            return Err(SpaceError::Inconsistent(
                "a group fire does not line up its channels and candidates",
            ));
        }
        let kind = match width {
            1 => Staged::Fire,
            _ => Staged::JoinFire,
        };
        // Added by decision 91 (QF-15): a group fire uses the channels of the waiter and the
        // channels of its candidates, so it claims them as `fire_offer_on` and
        // `fire_receive_group` do. Without the claims, a send that fires the waiter of a join or
        // of a PathMap prefix under racing evaluation missed a concurrent use of that channel
        // (8 percent of the schedules of `reducer_seq_atomic_guard` for `pathmap:queue`).
        for waiter_channel in &channels {
            self.claim(waiter_channel, ClaimRole::Waiter)?;
        }
        for candidate in &candidates {
            self.claim(&candidate.channel, ClaimRole::Data)?;
        }
        // Added by decision 92.
        // Changed by decision 102 (plan v4 C7.22, F22): as in `fire_offer_on`.
        let own = self
            .plan
            .job
            .owns_first_reoffer(&data.random_state, offered);
        self.anchor_before(own, || Produce::create(channel, &data, persist).hash)?;
        let op = SpaceProduce {
            channel: channel.clone(),
            data,
            persist,
            outcome: ProduceOutcome::Fire {
                channels,
                continuation: waiter,
                data: candidates,
            },
            own,
        };
        let row = self.txn.produce(op)?;
        let class = match (issuer, offered) {
            (Issuer::Removed, _) => RowClass::Restore,
            (Issuer::Plan, Offered::StoredPersistent) => RowClass::Reissue,
            (Issuer::Plan, Offered::InFlight) => self.plan_class(own, row.source.hash()),
        };
        self.push_row(kind, class);
        self.note_fire(own, row.source.hash(), persist);
        Ok(())
    }

    /// Stages a consume-side fire of a join waiter: `continuation`, a record of version 2, over
    /// the group `channels` with `patterns` and the stored candidates `candidates`, one for each
    /// channel in group order. It stages a `JoinFire`.
    pub fn fire_join(
        &mut self,
        channels: Vec<Par>,
        patterns: Vec<BindPattern>,
        continuation: TaggedContinuation,
        persist: bool,
        peeks: BTreeSet<i32>,
        candidates: Vec<ParCandidate>,
    ) -> Result<(), SpaceError> {
        let width = candidates.len();
        if width < 2 || channels.len() != width || patterns.len() != width {
            return Err(SpaceError::Inconsistent(
                "a join fire does not line up its channels, patterns and candidates",
            ));
        }
        // Added by decision 91 (QF-15): a join fire uses the channels of its group and of its
        // candidates, so it claims them as `fire_receive_group` does.
        for channel in &channels {
            self.claim(channel, ClaimRole::Waiter)?;
        }
        for candidate in &candidates {
            self.claim(&candidate.channel, ClaimRole::Data)?;
        }
        // Added by decision 92.
        let own = self.plan.job.owns_continuation(&continuation);
        self.anchor_before(own, || {
            Consume::create(&channels, &patterns, &continuation, persist).hash
        })?;
        let staged = SpaceConsume {
            channels,
            patterns,
            continuation,
            persist,
            peeks,
            outcome: ConsumeOutcome::Fire { data: candidates },
            own,
        };
        let row = self.txn.consume(staged)?;
        let class = self.plan_class(own, row.source.hash());
        self.push_row(Staged::JoinFire, class);
        self.note_fire(own, row.source.hash(), persist);
        Ok(())
    }
}

/// Added by decision 124 (plan v4 C7.9, ruling OP-J of RDOJ 1): the check of the theory
/// `theory` on each datum of `stored` (P7, TH-6). A space without a theory admits every match
/// and does no work. The check reserves nothing.
fn theory_admits_with(
    theory: Option<&dyn SpaceTheory>,
    stored: &[StoredMatch<'_>],
) -> Result<bool, SpaceError> {
    let Some(theory) = theory else {
        return Ok(true);
    };
    for datum in stored {
        match theory
            .check_match(datum.payload, datum.captures)?
            .is_proven()
        {
            true => {}
            false => return Ok(false),
        }
    }
    Ok(true)
}

/// Added by decision 124 (plan v4 C7.9, ruling OP-J of RDOJ 1): the check of the theory `theory`
/// on each stored member of a list (P7, TH-6), with the values `matched` of the list as the
/// captures of each. `stored` gives the record of a stored member, or `None` for the element in
/// flight. A space without a theory decodes nothing.
fn members_theory_admits<T>(
    theory: Option<&dyn SpaceTheory>,
    matched: &ListParWithRandom,
    members: &[T],
    stored: impl Fn(&T) -> Option<&ListParWithRandom>,
    payload_of: fn(&ListParWithRandom) -> Result<ListParWithRandom, SpaceError>,
) -> Result<bool, SpaceError> {
    let Some(_) = theory else {
        return Ok(true);
    };
    let count = members
        .iter()
        .filter(|member| stored(member).is_some())
        .count();
    let mut payloads = Vec::<ListParWithRandom>::with_capacity(count);
    for record in members.iter().filter_map(&stored) {
        payloads.push(payload_of(record)?);
    }
    let mut checks = Vec::<StoredMatch<'_>>::with_capacity(payloads.len());
    checks.extend(payloads.iter().map(|payload| StoredMatch {
        payload,
        captures: matched,
    }));
    theory_admits_with(theory, &checks)
}

/// Rule R0 of the replay design: stages the anchor of the transaction ([`anchor::stage`]) as a
/// host row. In play the anchor fires with the config record. In rigged replay it follows its
/// recorded row.
fn stage_anchor(txn: &mut ParSpaceTxn, plan: &mut Plan<'_>) -> Result<(), SpaceError> {
    anchor::stage(txn, plan.job, plan.matcher)?;
    plan.push_row(Staged::Anchor, RowClass::Host);
    Ok(())
}

/// Stages the bump of the counters `counters`, and lists its staged operations in `plan` as host
/// rows. It returns the value of the collection counter before the bump. The bump of the
/// collection of an operation and the bump of each collection that a join transaction touches
/// stage the same operations. A counter take is never a declared own operation, so a declared
/// plan that staged nothing stages its anchor first (rule R0). The takes and the puts carry the
/// stored seal of the job (cost mapping C1.3).
///
/// Changed by plan v4 errata (V4-19, rule CR-6): the bump lists each operation in `plan` right
/// after its stage call succeeds, as `AllocCx::take` and `AllocCx::put` count theirs. So when a
/// record end of rigged replay stops the bump, `plan.staged` lists the followed prefix.
fn stage_bump(
    txn: &mut ParSpaceTxn,
    plan: &mut Plan<'_>,
    counters: CounterChannels<'_>,
    random: &Blake2b512Random,
) -> Result<i64, SpaceError> {
    match (&plan.declared, plan.staged.is_empty()) {
        (Some(_), false) | (None, _) => {}
        (Some(_), true) => stage_anchor(txn, plan)?,
    }
    let matcher = plan.matcher;
    let job = plan.job;
    let bump = counter::bump(
        txn,
        counters,
        &BumpContext {
            matcher,
            random,
            seal: job.seal.as_ref(),
        },
        // Added by plan v4 errata (V4-19): the staged record of the plan is the sink of the bump.
        &mut |kind| {
            plan.staged.push(Staged::Counter(kind));
            plan.classes.push(RowClass::Host);
        },
    )?;
    Ok(bump.ord)
}

/// The class of the first own row of the operation `op` with the origin `origin` (cost mapping
/// C1.1, decision D17). The first own row of a program operation and of a settle job is a host
/// row. A re-issued operation issues its element again. A persistent produce, a consume and a
/// join charge as `reissue_produce` and `reissue_consume` do. A produce that is not persistent
/// charges as `produce_peeks` restores a datum.
fn first_class(op: &SpaceOp, origin: OpOrigin) -> RowClass {
    match (origin, op) {
        (_, SpaceOp::Settle(_)) | (OpOrigin::Program, _) => RowClass::Host,
        (OpOrigin::Internal, SpaceOp::Produce(produce)) => match produce.persistent {
            true => RowClass::Reissue,
            false => RowClass::Restore,
        },
        (OpOrigin::Internal, SpaceOp::Consume(_) | SpaceOp::Join(_)) => RowClass::Reissue,
    }
}

/// Step 1 of R.4 of the replay design (decision D24): the nesting checks and the issue of the
/// first row of the operation `op`, before CHECK-READY. The first row is the declared own
/// operation `declared`, with the class of the first own row ([`first_class`]). Without a
/// declaration it is the anchor of the job, as a host row. A job that charged its first row
/// charges nothing more (`JobCharges::charge_first`), so a job that resumes after a park
/// charges it once.
fn charge_first_row(
    env: &SpaceEnv,
    op: &SpaceOp,
    declared: Option<&FirstRow>,
) -> Result<(), SpaceError> {
    let charged = match declared {
        Some(row) => env
            .charges
            .charge_first(&env.cost, row.view(), first_class(op, env.origin)),
        None => {
            let anchor = anchor::first_row(&SpaceJob::of(op));
            env.charges
                .charge_first(&env.cost, anchor.view(), RowClass::Host)
        }
    };
    charged.map_err(charge_error)
}

/// The error of a charge of the cost manager, as a host operation raises it.
fn charge_error(error: InterpreterError) -> SpaceError {
    SpaceError::Host(RSpaceError::from(error))
}

/// The job of the allocation `op` (P5d): its space, and the random state and the stored seal of
/// the call.
fn allocation_job(op: &AllocOp) -> SpaceJob {
    SpaceJob {
        space: op.space,
        random_state: op.random_state.clone(),
        seal: op.stored.clone(),
    }
}

/// Step 1 of R.4 for the allocation job `job`: the nesting checks and the issue of its anchor,
/// as a host row. A job that charged its anchor charges nothing more
/// (`JobCharges::charge_first`), so the deferral under a firing and the job charge it once
/// (decision D28).
fn charge_allocation_anchor(env: &SpaceEnv, job: &SpaceJob) -> Result<(), SpaceError> {
    env.charges
        .charge_first(&env.cost, anchor::first_row(job).view(), RowClass::Host)
        .map_err(charge_error)
}

/// The candidate of a consume-side fire of one record on `channel`: the record moves into the
/// candidate, with the values that it binds.
pub(crate) fn receive_candidate(channel: Par, fire: ReceiveFire) -> ParCandidate {
    let ReceiveFire {
        head:
            Datum {
                a,
                persist,
                source,
                size,
            },
        matched,
        view_index,
    } = fire;
    ConsumeCandidate {
        channel,
        datum: Datum {
            a: matched,
            persist,
            source,
            size,
        },
        removed_datum: a.into(),
        datum_index: view_index,
    }
}

/// The peek set of a receive: `{0}` for a peek, or the empty set.
pub fn peek_set(peek: bool) -> BTreeSet<i32> {
    match peek {
        true => BTreeSet::from([0]),
        false => BTreeSet::new(),
    }
}

/// The peek set of a join receive that peeks (P5c): `{0, …, n-1}`, because one arrow covers
/// every bind of a receive.
pub fn peek_set_all(n: usize) -> Result<BTreeSet<i32>, SpaceError> {
    let last = i32::try_from(n)
        .map_err(|_| SpaceError::Inconsistent("a join has more binds than a peek set holds"))?;
    Ok((0..last).collect())
}

/// The error of a missing config record: `DanglingName` for a space name and `DanglingHandle`
/// for every other channel.
fn missing_config(channel: &Par, space: NativeSpace) -> SpaceError {
    match namespace::reified_id_of(channel) {
        Some(ReifiedId::Name(..)) => SpaceError::DanglingName { space: space.sid },
        _ => SpaceError::DanglingHandle { space: space.sid },
    }
}

/// The start of a plan of `op` (I-21): runs the settle that `D` owes before the plan, and then
/// checks the round cap of the transaction. One space transaction makes at most `FIRE_ROUND_CAP`
/// fires, its settles included. When the settle leaves the transaction at the cap, the plan
/// stages nothing, and the operation re-issues as the program issued it, with the order rule of
/// decision 43 (`settle::reissued_operation`).
pub fn open_plan<D: Discipline>(
    discipline: &D,
    cx: &mut Cx<'_, '_>,
    op: OpView<'_>,
) -> Result<Option<SpaceReissue>, SpaceError> {
    if let Some(reissue) = discipline.settle_before(cx, op)? {
        return Ok(Some(reissue));
    }
    if cx.rounds().fired() < FIRE_ROUND_CAP {
        return Ok(None);
    }
    let reissued = reissued_operation(op, cx.bumped());
    Ok(Some(cx.reissue(reissued, ReissueCause::RoundCap)))
}

/// The head driver of the produce plan (decision 11, decision 30): stages the store or the fires
/// of the datum of `op` with the order `ord`, and returns the re-issue. The datum fires only
/// from the head of the records ([`Cx::at_head`]), and otherwise it is stored at its place. A
/// re-issue of a persistent datum carries `ord` (decision 43). A fire that ends the loop moves
/// the record and its source into the staged produce, and a re-issue moves `op`, so only a
/// re-offer copies them. The settle hooks of `D` run before and after the plan. A fire that the
/// plan may not stage ([`Cx::excludes`], rules R5 and R7) stores the datum at its place after
/// the checks of the fire, and the plan ends (decision D18).
pub fn offer_head<D: Discipline>(
    discipline: &D,
    cx: &mut Cx<'_, '_>,
    op: ProduceOp,
    ord: i64,
) -> Result<Option<SpaceReissue>, SpaceError> {
    if let Some(reissue) = open_plan(discipline, cx, OpView::Produce(&op))? {
        return Ok(Some(reissue));
    }
    let record = record::wrap_datum(ord, &op.data);
    if !cx.at_head(discipline, Side::Data, op.reissued_ord)? {
        cx.check_capacity::<D>(Side::Data)?;
        cx.store(record, op.persistent)?;
        return discipline.settle_after(cx, OpView::Produce(&op));
    }
    let source = Produce::create(cx.data_channel(), &record, op.persistent);
    loop {
        let Some(waiter) = cx.head_waiter(discipline)? else {
            cx.check_capacity::<D>(Side::Data)?;
            cx.store(record, op.persistent)?;
            return discipline.settle_after(cx, OpView::Produce(&op));
        };
        let [pattern] = waiter.patterns.as_slice() else {
            return Err(SpaceError::Inconsistent(
                "a waiting continuation of a collection has several binds",
            ));
        };
        let Some(matched) = cx.matches(pattern, &op.data, &waiter.continuation, Held::InFlight)?
        else {
            cx.check_capacity::<D>(Side::Data)?;
            cx.store(record, op.persistent)?;
            return discipline.settle_after(cx, OpView::Produce(&op));
        };
        match cx.excludes(RSpaceOperationSource::Produce(&source), &waiter.source, &[
            &source,
        ]) {
            false => {}
            true => {
                cx.check_capacity::<D>(Side::Data)?;
                cx.store(record, op.persistent)?;
                return discipline.settle_after(cx, OpView::Produce(&op));
            }
        }
        let spent = !op.persistent && waiter.peeks.is_empty();
        let stays = waiter.persist;
        let fire = OfferFire {
            persistent: op.persistent,
            waiter,
            matched,
            // Added by decision 102 (plan v4 C7.22): the datum of the produce is in flight.
            offered: Offered::InFlight,
        };
        let step = cx.rounds().after_fire(spent, stays);
        match step {
            FireStep::Continue => {
                let (data, removed) = (record.clone(), record.clone());
                cx.fire_offer(fire, data, removed, source.clone())?;
            }
            FireStep::Done => {
                let removed = record.clone();
                cx.fire_offer(fire, record, removed, source)?;
                return discipline.settle_after(cx, OpView::Produce(&op));
            }
            FireStep::Reissue(cause) => {
                let removed = record.clone();
                cx.fire_offer(fire, record, removed, source)?;
                return Ok(Some(cx.reissue(
                    SpaceOp::Produce(ProduceOp {
                        reissued_ord: op.persistent.then_some(ord),
                        ..op
                    }),
                    cause,
                )));
            }
        }
    }
}

/// The head driver of the consume plan: stages the park or the fires of the continuation of
/// `op` with the order `ord`, and returns the re-issue. The continuation fires only from the head
/// of the waiters ([`Cx::at_head`]), and otherwise it is parked at its place. A re-issue of a
/// persistent continuation carries `ord` (decision 43). A fire that ends the loop moves the
/// parked continuation and the peek set into the staged consume, and a re-issue moves `op`, so
/// only a re-fire copies them. After a peek fire of a non-persistent record, `D::restore` stores
/// the record again (decision 45, Rule E). The settle hooks of `D` run before and after the plan.
/// A fire that the plan may not stage ([`Cx::excludes`], rules R5 and R7) parks the continuation
/// at its place after the checks of the fire, and the plan ends (decision D18).
pub fn receive_head<D: Discipline>(
    discipline: &D,
    cx: &mut Cx<'_, '_>,
    op: ConsumeOp,
    ord: i64,
) -> Result<Option<SpaceReissue>, SpaceError> {
    if let Some(reissue) = open_plan(discipline, cx, OpView::Consume(&op))? {
        return Ok(Some(reissue));
    }
    let continuation =
        record::wrap_continuation_from_parts(ord, &op.body, &op.guard, op.seal.as_ref())?;
    let peeks = peek_set(op.peek);
    if !cx.at_head(discipline, Side::Waiters, op.reissued_ord)? {
        cx.check_capacity::<D>(Side::Waiters)?;
        cx.park(&op, continuation, peeks)?;
        return discipline.settle_after(cx, OpView::Consume(&op));
    }
    let source = cx.receive_source(&op, &continuation);
    loop {
        let Some((index, head)) = cx.head_datum(discipline)? else {
            cx.check_capacity::<D>(Side::Waiters)?;
            cx.park(&op, continuation, peeks)?;
            return discipline.settle_after(cx, OpView::Consume(&op));
        };
        let payload = record::unwrap_datum(&head.a)?.datum;
        let Some(matched) = cx.matches(&op.pattern, &payload, &continuation, Held::Stored)? else {
            cx.check_capacity::<D>(Side::Waiters)?;
            cx.park(&op, continuation, peeks)?;
            return discipline.settle_after(cx, OpView::Consume(&op));
        };
        match cx.excludes(RSpaceOperationSource::Consume(&source), &source, &[
            &head.source
        ]) {
            false => {}
            true => {
                cx.check_capacity::<D>(Side::Waiters)?;
                cx.park(&op, continuation, peeks)?;
                return discipline.settle_after(cx, OpView::Consume(&op));
            }
        }
        // Added by decision 124 (L6, CR30 D-b): the fire takes the lease of the stored datum
        // that the check proved.
        cx.lease_stored(1);
        let spent = !op.persistent;
        let stays = head.persist || op.peek;
        let view_index = i32::try_from(index)
            .map_err(|_| SpaceError::Inconsistent("a record index exceeds i32"))?;
        // Rule E (decision 45): the peek fire removes a non-persistent record, as the host
        // COMM does, and the record is stored again right after the fire.
        let restored = match op.peek && !head.persist {
            true => Some(head.a.clone()),
            false => None,
        };
        let fire = ReceiveFire {
            head,
            matched,
            view_index,
        };
        let step = cx.rounds().after_fire(spent, stays);
        match step {
            FireStep::Continue => {
                let fired = continuation.clone();
                cx.fire_receive(&op, fire, fired, peeks.clone())?;
                if let Some(reissue) = restore_peeked(discipline, cx, restored)? {
                    return Ok(Some(reissue));
                }
            }
            FireStep::Done => {
                cx.fire_receive(&op, fire, continuation, peeks)?;
                if let Some(reissue) = restore_peeked(discipline, cx, restored)? {
                    return Ok(Some(reissue));
                }
                return discipline.settle_after(cx, OpView::Consume(&op));
            }
            FireStep::Reissue(cause) => {
                cx.fire_receive(&op, fire, continuation, peeks)?;
                if let Some(reissue) = restore_peeked(discipline, cx, restored)? {
                    return Ok(Some(reissue));
                }
                return Ok(Some(cx.reissue(
                    SpaceOp::Consume(ConsumeOp {
                        reissued_ord: op.persistent.then_some(ord),
                        ..op
                    }),
                    cause,
                )));
            }
        }
    }
}

/// Stores again `restored`, the record that a peek fire removed, when there is one.
fn restore_peeked<D: Discipline>(
    discipline: &D,
    cx: &mut Cx<'_, '_>,
    restored: Option<ListParWithRandom>,
) -> Result<Option<SpaceReissue>, SpaceError> {
    match restored {
        Some(record) => discipline.restore(cx, record),
        None => Ok(None),
    }
}

/// The order of a record in the staged view, from the decode of its envelope.
pub(crate) fn datum_ord(datum: &ParDatum) -> Result<i64, SpaceError> {
    record::datum_ord(&datum.a).map_err(SpaceError::from)
}

/// The order of a waiting continuation in the staged view, from the decode of its envelope.
pub(crate) fn waiter_ord(waiter: &ParWaiter) -> Result<i64, SpaceError> {
    record::continuation_ord(&waiter.continuation).map_err(SpaceError::from)
}

/// Added by decision 124 (plan v2 C7.10, plan v4 C7.11, ruling RADD 1.4): the head waiter of
/// `waiters` by `discipline`. The scan decodes each envelope, and only the head is copied. The
/// staged view (`Cx::head_waiter`) and the settle views over a store view read the head through
/// it.
pub(crate) fn head_waiter_of<D: Discipline, W: Borrow<ParWaiter>>(
    discipline: &D,
    waiters: &[W],
) -> Result<Option<ParWaiter>, SpaceError> {
    let head = Cx::scan_head(discipline, Side::Waiters, waiters, waiter_ord)?;
    match head.and_then(|(index, _)| waiters.get(index)) {
        Some(waiter) => Ok(Some(waiter.borrow().clone())),
        None => Ok(None),
    }
}

/// The order of an operation whose bump returned `bumped` (decision 43). With a counter, it is
/// the first-round order `reissued` of a re-issued persistent operation, and `bumped` for every
/// other operation. A bump value is never taken twice, so a first-round order lies in
/// `0..bumped`, and any other value is `Inconsistent`. Without a counter every order is 0, so a
/// re-issued order other than 0 is `Inconsistent`.
pub(crate) fn operation_ord(reissued: Option<i64>, bumped: Option<i64>) -> Result<i64, SpaceError> {
    match (reissued, bumped) {
        (None, Some(bumped)) => Ok(bumped),
        (None, None) => Ok(0),
        (Some(ord), Some(bumped)) => match (0..bumped).contains(&ord) {
            true => Ok(ord),
            false => Err(SpaceError::Inconsistent(
                "a re-issued order is not an order of the counter",
            )),
        },
        (Some(ord), None) => match ord == 0 {
            true => Ok(0),
            false => Err(SpaceError::Inconsistent(
                "a re-issued order of a collection without a counter is not 0",
            )),
        },
    }
}

/// Reads and decodes the config record of `space` on `channel`, and returns the config and the
/// map in the staged view. A missing record fails with `missing()`. The decode reads the
/// envelope, decodes the map strictly (`SpaceConfig::from_par_with_theory`) and compares the
/// space ids.
fn read_space_config<'t>(
    txn: &'t mut ParSpaceTxn,
    channel: &Par,
    space: NativeSpace,
    missing: impl FnOnce() -> SpaceError,
) -> Result<(SpaceConfig, &'t Par), SpaceError> {
    let map = match txn.data(channel)? {
        [] => return Err(missing()),
        [datum] => record::config_map(&datum.a)?,
        _ => return Err(SpaceError::Inconsistent("a space has two config records")),
    };
    let config = SpaceConfig::from_par_with_theory(map)?;
    match config.space_id == space.sid {
        true => Ok((config, map)),
        false => Err(SpaceError::Inconsistent(
            "the config record names another space",
        )),
    }
}

/// The fires that `staged` lists: the fires that the outcome dispatches.
fn fire_count(staged: &[Staged]) -> usize {
    staged
        .iter()
        .filter(|kind| matches!(kind, Staged::Fire | Staged::FirePrefix | Staged::JoinFire))
        .count()
}

/// The outcome of a committed collection operation. It moves each fired continuation out of its
/// receipt and copies nothing. A `FirePrefix` fire keeps the first results of its receipt, as
/// many as the next entry of `prefixes`. A counter operation, a retirement, a lift and an anchor
/// dispatch nothing. The receipt lists each staged operation, because a commit that ends the
/// record of rigged replay early fails ([`finish_plan`] takes the stored anchor alone).
fn outcome(
    receipt: ParSpaceReceipt,
    staged: Vec<Staged>,
    prefixes: Vec<usize>,
    reissue: Option<SpaceReissue>,
) -> Result<SpaceOutcome, SpaceError> {
    match receipt.ops.len() == staged.len() {
        true => {}
        false => {
            return Err(SpaceError::Inconsistent(
                "the receipt does not list the staged operations",
            ))
        }
    }
    let mut fires = Vec::with_capacity(fire_count(&staged));
    let mut prefixes = prefixes.into_iter();
    for (receipt, kind) in receipt.ops.into_iter().zip(staged) {
        match (kind, receipt) {
            (
                Staged::Counter(CounterOp::Take) | Staged::Retire | Staged::Lift | Staged::Anchor,
                SpaceOpReceipt::Fired { .. },
            )
            | (Staged::Counter(CounterOp::Put) | Staged::Store, SpaceOpReceipt::Stored { .. })
            | (Staged::Park, SpaceOpReceipt::Parked { .. }) => {}
            (
                Staged::Fire,
                SpaceOpReceipt::Fired {
                    continuation,
                    results,
                    ..
                },
            ) => fires.push(SpaceFire {
                continuation: record::into_continuation(continuation.continuation.into_owned())?
                    .continuation,
                results,
            }),
            (
                Staged::FirePrefix,
                SpaceOpReceipt::Fired {
                    continuation,
                    mut results,
                    ..
                },
            ) => {
                let binds = prefixes.next().ok_or(SpaceError::Inconsistent(
                    "a prefix fire has no dispatched count",
                ))?;
                if binds > results.len() {
                    return Err(SpaceError::Inconsistent(
                        "a fire dispatches more results than its receipt holds",
                    ));
                }
                results.truncate(binds);
                fires.push(SpaceFire {
                    continuation: record::into_continuation(
                        continuation.continuation.into_owned(),
                    )?
                    .continuation,
                    results,
                })
            }
            (
                Staged::JoinFire,
                SpaceOpReceipt::Fired {
                    continuation,
                    results,
                    ..
                },
            ) => {
                let record::JoinContinuationRecord {
                    slots,
                    continuation,
                } = record::into_join_continuation(continuation.continuation.into_owned())?;
                fires.push(SpaceFire {
                    continuation,
                    results: record::restore_bind_order(&slots, results)?,
                })
            }
            _ => {
                return Err(SpaceError::Inconsistent(
                    "a receipt differs from its staged operation",
                ))
            }
        }
    }
    match prefixes.next() {
        None => Ok(SpaceOutcome {
            fires,
            reissue,
            effect: None,
        }),
        Some(_) => Err(SpaceError::Inconsistent(
            "a dispatched count has no prefix fire",
        )),
    }
}

/// The most operations that one head-only operation stages: the bump, `FIRE_ROUND_CAP` fires,
/// and one store, park or re-store. The staged list starts with this room, so a plan of one
/// head-only operation does not grow it.
const MAX_STAGED: usize = OPEN_BUMP_OPERATIONS + FIRE_ROUND_CAP + 1;

/// The operations of the longest bump (`counter::bump` on a new collection).
const OPEN_BUMP_OPERATIONS: usize = 3;

/// The open transaction and the config of one collection operation after steps 1 and 2.
pub struct CollectionTxn {
    /// The transaction over the lock keys of the collection.
    pub txn: ParSpaceTxn,
    /// The channels of the collection.
    pub channels: CollectionChannels,
    /// The config of the space.
    pub config: SpaceConfig,
    /// Rule R0 of the replay design: the own first operation that the plan declared
    /// ([`prepare_collection_op`]). It is `None` before the declaration, and for a plan that
    /// stages its anchor first.
    pub declared: Option<FirstRow>,
}

/// Steps 1 and 2 of a collection operation on `channel`, the collection `key` of `space`, with
/// the channels of the outer store `outer`: the transaction over the lock keys, and the config,
/// read once.
///
/// Changed by decision 94: the transaction holds phase A only, and [`prepare_collection_op`]
/// takes phase B after the classification.
pub async fn begin_collection<S: OuterStore>(
    outer: &S,
    env: &SpaceEnv,
    space: NativeSpace,
    key: &CollectionKey,
    channel: &Par,
) -> Result<CollectionTxn, SpaceError> {
    let channels = CollectionChannels::new(outer, space, key);
    let mut txn = env.begin_phase_a(channels.lock_keys()).await?;
    let (config, _) = read_space_config(&mut txn, channels.config(), space, || {
        missing_config(channel, space)
    })?;
    Ok(CollectionTxn {
        txn,
        channels,
        config,
        declared: None,
    })
}

/// Runs the collection operation `op` with the family agent `agent` in the open transaction
/// `opened` ("scope, then lock, then plan", joins plan section 4.1). The transaction holds
/// phase A over the own lock keys, and the agent classifies the operation under phase A. A
/// `Single` operation takes phase B over its own keys and runs `run_with`. A `Join` operation
/// takes phase B over its own keys and the lock keys of its closure in one call, and runs the
/// join engine. The other jobs of the space wait at phase A, because every job locks `C(sid)`,
/// so the scope stays current until the commit (decision 94, `JoinScopeLock.tla`). The config
/// of `opened` is read once.
///
/// Rule R0 and step 1 of R.4 of the replay design (decisions D9 and D24): before the
/// classification reads the joins, the transaction declares the own first operation of the plan
/// (`FamilySpace::first_row`, `SpaceTxn::declare_own`). Then the job charges the issue of its
/// first row ([`charge_first_row`]). The checks that read only the config and the input follow
/// (step 2), and CHECK-READY runs after them ([`run_plan`]).
pub async fn prepare_collection_op(
    agent: &dyn FamilySpace,
    env: &SpaceEnv,
    mut opened: CollectionTxn,
    op: SpaceOp,
) -> Result<Prepared<SpaceOutcome>, SpaceError> {
    let declared = agent.first_row(&opened, &op)?;
    match &declared {
        None => {}
        Some(row) => opened
            .txn
            .declare_own(row.source(), opened.channels.config())?,
    }
    charge_first_row(env, &op, declared.as_ref())?;
    opened.declared = declared;
    match agent.classify(&mut opened, &op)? {
        JoinRoute::Single => {
            env.lock_phase_b(&mut opened.txn, &[]).await?;
            agent.run_with(env, opened, op)
        }
        JoinRoute::Join(scope) => {
            env.lock_phase_b(&mut opened.txn, scope.lock_keys()).await?;
            agent.run_join(env, opened, scope, op)
        }
    }
}

/// Added by decision D28: steps 1 and 2 of the operation `op` with the channels of the outer
/// store `outer`. A join opens the transaction of its binds. Every other operation opens the
/// transaction of its collection.
pub async fn begin_operation<S: OuterStore>(
    outer: &S,
    env: &SpaceEnv,
    op: &SpaceOp,
) -> Result<CollectionTxn, SpaceError> {
    match op {
        SpaceOp::Produce(op) => begin_collection(outer, env, op.space, &op.key, &op.channel).await,
        SpaceOp::Consume(op) => begin_collection(outer, env, op.space, &op.key, &op.channel).await,
        SpaceOp::Settle(op) => begin_collection(outer, env, op.space, &op.key, &op.channel).await,
        SpaceOp::Join(op) => begin_join(outer, env, op).await,
    }
}

/// Added by decision D28 (cost mapping C1.4): step 1 of R.4 for the operation `op` in the open
/// transaction `opened`, with the first row that the family agent `agent` declares. The
/// transaction stages nothing, so its drop applies nothing.
pub fn charge_declared_first_row(
    agent: &dyn FamilySpace,
    env: &SpaceEnv,
    opened: &CollectionTxn,
    op: &SpaceOp,
) -> Result<(), SpaceError> {
    let declared = agent.first_row(opened, op)?;
    charge_first_row(env, op, declared.as_ref())
}

/// The theory of a transaction and the leases of its admissions (P7, TH-5, TH-9): the checker
/// that the config read resolved, and the leases that the admission of the values of a send gave.
pub(crate) struct Admission {
    pub(crate) theory: Option<Arc<dyn SpaceTheory>>,
    pub(crate) leases: Vec<Box<dyn TheoryCommitLease>>,
}

impl Admission {
    /// TH-5: the theory of the space of `config`, and the admission of the values of `op` when
    /// `op` is a send. A send of the program and a re-issued send are admitted value by value,
    /// in order, before any staging or bump. A settle job carries only data that was admitted,
    /// so it admits nothing. The first value that is not `Proven` aborts the operation with
    /// `TheoryRefuted` or `TheoryUndetermined`.
    pub(crate) fn of(config: &SpaceConfig, op: &SpaceOp) -> Result<Self, SpaceError> {
        let theory = match &config.theory {
            Some(identity) => Some(theory::resolve(identity)?),
            None => None,
        };
        let leases = match (&theory, op) {
            (Some(theory), SpaceOp::Produce(produce)) => {
                theory::admit_values(theory.as_ref(), &produce.data.pars)?
            }
            (Some(_), SpaceOp::Consume(_) | SpaceOp::Join(_) | SpaceOp::Settle(_)) | (None, _) => {
                Vec::new()
            }
        };
        Ok(Self { theory, leases })
    }
}

/// Added by decision 102 (plan v4 C4.1): the error of a pick order whose index is outside the
/// staged view.
const PICK_OUTSIDE_VIEW: &str = "a pick order names an entry outside the staged view";

/// Added by decision 102 (plan v4 C4.1, rules CR-4 and R13): true when the recorded COMM `comm`
/// names the record `datum` at a pick of the operation `source`. The test is `SpaceTxn::admits`.
/// The record is incoming when `source` is its own produce. Changed by the base change to
/// `ca-canary` (decision 153): `candidate_matches_with` is gone. Before, the test called it.
fn names_record(
    txn: &mut ParSpaceTxn,
    comm: &COMM,
    datum: &ParDatum,
    source: RSpaceOperationSource<'_>,
) -> Result<bool, SpaceError> {
    let incoming =
        matches!(source, RSpaceOperationSource::Produce(produce) if *produce == datum.source);
    Ok(txn.admits(comm, datum, incoming)?)
}

/// Added by decision 102 (plan v4 C4.1, rule CR-4): true when the recorded COMM `comm` names the
/// waiter `index` of the group `group` in the staged view: its source is the consume of `comm`.
fn names_waiter(
    txn: &mut ParSpaceTxn,
    comm: &COMM,
    group: &[Par],
    index: usize,
) -> Result<bool, SpaceError> {
    match txn.continuations(group)?.get(index) {
        Some(waiter) => Ok(waiter.source == comm.consume),
        None => Err(SpaceError::Inconsistent(PICK_OUTSIDE_VIEW)),
    }
}

/// TH-9: a transaction with two or more theory leases fails with `NestedCommitGuard`, because
/// their composition belongs to the guard composition of P12. The check runs after the staging.
/// So the transaction commits its staged operations, and the job then raises the error (rule
/// R6, ruling B9).
fn check_leases(leases: &[Box<dyn TheoryCommitLease>]) -> Result<(), SpaceError> {
    match leases {
        [] | [_] => Ok(()),
        [_, _, ..] => Err(SpaceError::NestedCommitGuard),
    }
}

/// The inputs of [`run_plan`] that the caller computes before CHECK-READY. A family plan
/// (`FamilySpace::run_with`) and the join engine give them.
pub(crate) struct PlanSpec<'a> {
    /// The data channel `D(sid,k)` of the own collection of the operation.
    pub(crate) data: &'a Par,
    /// The config of the space, read once at the begin of the operation.
    pub(crate) config: &'a SpaceConfig,
    /// Rule R0: the own first operation that the plan declared (`CollectionTxn::declared`), or
    /// `None` for a plan that stages its anchor first.
    pub(crate) declared: Option<FirstRow>,
    /// TH-5: the theory of the space and the leases of the admission of the operation.
    pub(crate) admission: Admission,
    /// True when the discipline picks at random (`Discipline::RANDOM_PICKS`).
    pub(crate) random_picks: bool,
    /// True when a side of the own collection has a bound, so a staging can fail with
    /// `CapacityExceeded` after a random pick.
    pub(crate) bounded: bool,
    /// Decision 138: the commit capture of the transaction (`Discipline::commit_capture`), or
    /// `None`.
    pub(crate) capture: Option<Box<dyn CommitCapture>>,
}

/// The plan of one transaction over the open transaction `txn`, for a family plan and for the
/// join engine (P5c). `stage` stages the operation that it gets through [`Cx`], and it returns
/// the re-issue. The steps follow R.4 of the replay design. Before the call, the job charged its
/// first row (step 1), and the caller ran the checks that read only the config and the input
/// (step 2).
///
/// 1. CHECK-READY (step 3). In rigged replay, a job that is not ready fails with `NotReady`
///    before it stages anything, and the runtime parks the job (R.5).
/// 2. The seq claims of a program job open after CHECK-READY (P7, SQ-3, decision D15).
///    `claim_own` claims the own collections. These claims belong to row 0 (rule CR-24).
/// 3. The staging starts with the anchor, unless the plan declared its own first operation and
///    the record of rigged replay does not start with the anchor (rule R0, decision D11). Then
///    [`Cx`] stages the anchor before any other first operation.
/// 4. R-A: in play, a staging that failed after a random pick stages once more in DR-75 order
///    (decision 102, rule CR-14).
/// 5. A record end of rigged replay keeps the staged prefix. The commit then decides the end of
///    the record (rule R3).
/// 6. Rules R6 and R7 ([`hold_staging`]): the transaction commits at least its first row. In
///    play under the v6 meter, a refused hold of the staged COMMs excludes the last fire of the
///    program, and the plan stages again.
///
/// A staging error after CHECK-READY commits the staged operations, and the finish raises the
/// error (rule R6, ruling B9). Otherwise the finish gives the outcome ([`finish_plan`]).
pub(crate) fn run_plan(
    env: &SpaceEnv,
    mut txn: ParSpaceTxn,
    spec: PlanSpec<'_>,
    op: SpaceOp,
    claim_own: impl FnOnce(&mut SeqClaims) -> Result<(), SpaceError>,
    mut stage: impl FnMut(&mut Cx<'_, '_>, SpaceOp) -> Result<Option<SpaceReissue>, SpaceError>,
) -> Result<Prepared<SpaceOutcome>, SpaceError> {
    let PlanSpec {
        data,
        config,
        declared,
        admission,
        random_picks,
        bounded,
        capture,
    } = spec;
    let job = SpaceJob::of(&op);
    let anchor_source = anchor::source(&job);
    txn.check_ready(Some(&anchor_source))?;
    let internal = matches!(op, SpaceOp::Settle(_)) || matches!(env.origin, OpOrigin::Internal);
    let (seq, claimed) = match SeqClaims::open(
        &env.volatile,
        job.space,
        config.qualifier,
        internal,
        &job.random_state,
    ) {
        Ok(Some(mut claims)) => {
            let claimed = claim_own(&mut claims).map(|()| claims.close_row(0));
            (Some(claims), claimed)
        }
        Ok(None) => (None, Ok(())),
        Err(error) => (None, Err(error)),
    };
    let eager = match &declared {
        None => true,
        Some(_) => txn
            .recorded_comms(RSpaceOperationSource::Consume(&anchor_source))
            .is_some(),
    };
    let matcher = SpaceMatcher::new(env);
    let mut plan = Plan {
        data,
        config,
        matcher: &matcher,
        staged: Vec::<Staged>::with_capacity(MAX_STAGED),
        classes: Vec::<RowClass>::with_capacity(MAX_STAGED),
        prefixes: Vec::new(),
        bumped: None,
        rounds: FireRounds::new(),
        capture,
        seq,
        theory: admission.theory,
        leases: admission.leases,
        job: &job,
        declared: declared.as_ref().map(|row| row.hash().clone()),
        first_class: first_class(&op, env.origin),
        element_classes: BTreeMap::new(),
        excluded: Vec::new(),
        picked: false,
        order: PickMode::Random,
    };
    let restart = Restart::of(&plan);
    // Decision 102 (plan v4 C4.3, rule CR-14, U5): R-A can follow only a staging of a
    // discipline that picks at random, on a space where a staging can then fail with
    // `CapacityExceeded` (a bound), `NestedCommitGuard` (a theory) or `SeqConcurrent` (seq
    // claims). Rule R7 can stage again only in play under the v6 meter. Only then does the plan
    // keep a spare copy of the operation.
    let may_restage = random_picks && (bounded || plan.theory.is_some() || plan.seq.is_some());
    let meter = play_meter();
    let spare = (may_restage || meter.is_some()).then(|| op.clone());
    let staging = claimed
        .and_then(|()| stage_from_start(&mut txn, &mut plan, eager, op, &mut stage))
        .and_then(|reissue| check_leases(&plan.leases).map(|()| reissue));
    let staging = match (staging, may_restage) {
        (Err(error), true) if plan.restages(txn.mode(), &error) => restage(
            &mut txn,
            &mut plan,
            &restart,
            eager,
            spare.as_ref(),
            &mut stage,
        ),
        (staging, _) => staging,
    };
    let ended = matches!(
        staging,
        Err(SpaceError::Substrate(SpaceTxnError::RecordEnded))
    );
    let staging = match ended {
        true => check_leases(&plan.leases).map(|()| None),
        false => hold_staging(
            &mut txn,
            &mut plan,
            &restart,
            eager,
            declared.as_ref(),
            spare.as_ref(),
            meter.as_deref(),
            staging,
            &mut stage,
        )?,
    };
    match staging {
        Err(error) => {
            let Plan { classes, .. } = plan;
            Ok(stage_failure(txn, env, classes, error))
        }
        Ok(reissue) => {
            let Plan {
                staged,
                classes,
                prefixes,
                capture,
                seq,
                ..
            } = plan;
            txn.set_charges(Box::new(env.charges.host(&env.cost, classes)));
            let charges = env.charges.clone();
            Ok(Prepared::new(txn, move |receipt| {
                finish_plan(receipt, staged, prefixes, reissue, capture, seq, &charges)
            }))
        }
    }
}

/// One staging of the operation `op` with `stage`, after the anchor when `eager` holds (rule
/// R0, decision D11). The first staging and each restage of R-A and of rule R7 start here.
fn stage_from_start(
    txn: &mut ParSpaceTxn,
    plan: &mut Plan<'_>,
    eager: bool,
    op: SpaceOp,
    stage: &mut impl FnMut(&mut Cx<'_, '_>, SpaceOp) -> Result<Option<SpaceReissue>, SpaceError>,
) -> Result<Option<SpaceReissue>, SpaceError> {
    match eager {
        false => {}
        true => stage_anchor(txn, plan)?,
    }
    stage(&mut Cx { txn, plan }, op)
}

/// A restage of R-A or of rule R7. The transaction discards its staged operations, and the plan
/// starts again from `restart` in DR-75 order ([`Plan::restart`]). Then the spare operation
/// `spare` stages once more from the start ([`stage_from_start`]), and the lease check runs on
/// the restage. A plan without a spare operation never stages again.
fn restage(
    txn: &mut ParSpaceTxn,
    plan: &mut Plan<'_>,
    restart: &Restart,
    eager: bool,
    spare: Option<&SpaceOp>,
    stage: &mut impl FnMut(&mut Cx<'_, '_>, SpaceOp) -> Result<Option<SpaceReissue>, SpaceError>,
) -> Result<Option<SpaceReissue>, SpaceError> {
    let op = spare.cloned().ok_or(SpaceError::Inconsistent(
        "a plan stages again without a spare operation",
    ))?;
    txn.discard_staged()?;
    plan.restart(restart);
    stage_from_start(txn, plan, eager, op, stage)
        .and_then(|reissue| check_leases(&plan.leases).map(|()| reissue))
}

/// Rules R6 and R7 of the replay design (ruling B9, decision D26): the end of the staging
/// `staging` of the plan `plan`, before the commit.
///
/// 1. The transaction commits at least its first row. A staging that failed with nothing staged
///    stores its first row ([`stage_first_stored`], rule R6). A staging that succeeded with
///    nothing staged stages the anchor, which fires.
/// 2. In play under the v6 meter `meter`, the job holds the needs of the staged COMMs, all or
///    nothing ([`hold_comms`], C1.2). A refused hold excludes the last fire of the program, and
///    the plan stages again ([`restage`]). Each restage excludes one more fire, so the loop
///    ends. A fire that the plan stages after its exclusion is `Inconsistent`.
/// 3. A refused hold with no fire of the program left stores the anchor alone (rule R7). The
///    job then ends with the error of its last staging, or with no re-issue.
///
/// The inner result is the staging that the transaction commits. Its error is the error that
/// the job raises after the commit (rule R6). The outer error fails the job before any commit.
#[allow(clippy::too_many_arguments)]
fn hold_staging(
    txn: &mut ParSpaceTxn,
    plan: &mut Plan<'_>,
    restart: &Restart,
    eager: bool,
    declared: Option<&FirstRow>,
    spare: Option<&SpaceOp>,
    meter: Option<&MembraneMeter>,
    staging: Result<Option<SpaceReissue>, SpaceError>,
    stage: &mut impl FnMut(&mut Cx<'_, '_>, SpaceOp) -> Result<Option<SpaceReissue>, SpaceError>,
) -> Result<Result<Option<SpaceReissue>, SpaceError>, SpaceError> {
    let mut staging = staging;
    loop {
        match (&staging, plan.staged.is_empty()) {
            (Err(_), true) => stage_first_stored(txn, plan, declared)?,
            (Ok(_), true) => stage_anchor(txn, plan)?,
            (_, false) => {}
        }
        let Some(meter) = meter else {
            return Ok(staging);
        };
        match hold_comms(meter, &txn.staged_comms()) {
            false => {}
            true => return Ok(staging),
        }
        match last_program_fire(txn, &plan.staged) {
            Some(fire) => {
                match plan.excluded.contains(&fire) {
                    true => {
                        return Err(SpaceError::Inconsistent(
                            "a plan stages a fire that it excluded",
                        ))
                    }
                    false => plan.excluded.push(fire),
                }
                staging = restage(txn, plan, restart, eager, spare, stage);
            }
            None => {
                txn.discard_staged()?;
                plan.restart(restart);
                anchor::stage_stored(txn, plan.job)?;
                plan.push_row(Staged::Anchor, RowClass::Host);
                return Ok(staging.map(|_| None));
            }
        }
    }
}

/// Rule R7: the identity of the last fire of the program that the transaction staged, or `None`.
/// The fires of the program are the staged kinds `Fire`, `FirePrefix` and `JoinFire`.
fn last_program_fire(txn: &ParSpaceTxn, staged: &[Staged]) -> Option<FireIdentity> {
    txn.staged_comms()
        .iter()
        .rev()
        .find(|comm| {
            matches!(
                staged.get(comm.index),
                Some(Staged::Fire | Staged::FirePrefix | Staged::JoinFire)
            )
        })
        .map(|comm| FireIdentity::of(comm.comm))
}

/// Stages the first row `row` as stored, as the job's own operation: a produce that stores its
/// record, or a consume that parks its continuation. It returns the kind of the staged row.
fn stage_stored_row(txn: &mut ParSpaceTxn, row: FirstRow) -> Result<Staged, SpaceError> {
    match row {
        FirstRow::Produce {
            channel,
            data,
            persist,
            ..
        } => {
            txn.produce(SpaceProduce {
                channel,
                data,
                persist,
                outcome: ProduceOutcome::Store,
                own: true,
            })?;
            Ok(Staged::Store)
        }
        FirstRow::Consume {
            channels,
            patterns,
            continuation,
            persist,
            peeks,
            ..
        } => {
            txn.consume(SpaceConsume {
                channels,
                patterns,
                continuation,
                persist,
                peeks,
                outcome: ConsumeOutcome::Park,
                own: true,
            })?;
            Ok(Staged::Park)
        }
    }
}

/// Rule R6 (ruling B9): stores the first row of a transaction whose staging failed with nothing
/// staged. The first row is the declared own operation `declared`, with the class of the first
/// own row. Without a declaration it is the anchor ([`anchor::stage_stored`]).
fn stage_first_stored(
    txn: &mut ParSpaceTxn,
    plan: &mut Plan<'_>,
    declared: Option<&FirstRow>,
) -> Result<(), SpaceError> {
    match declared {
        Some(row) => {
            let kind = stage_stored_row(txn, row.clone())?;
            let class = plan.first_class;
            plan.push_row(kind, class);
        }
        None => {
            anchor::stage_stored(txn, plan.job)?;
            plan.push_row(Staged::Anchor, RowClass::Host);
        }
    }
    Ok(())
}

/// Rule R6 (ruling B9): the transaction of a staging that failed with `error` after
/// CHECK-READY. It commits the operations that the staging staged before the error, as play
/// staged them, with the row classes `classes`. The finish then raises `error` and reads no
/// receipt.
fn stage_failure(
    mut txn: ParSpaceTxn,
    env: &SpaceEnv,
    classes: Vec<RowClass>,
    error: SpaceError,
) -> Prepared<SpaceOutcome> {
    txn.set_charges(Box::new(env.charges.host(&env.cost, classes)));
    Prepared::new(txn, move |_| Err(error))
}

/// The finish of a committed plan (decision D27). A receipt of the stored anchor alone has no
/// effect, no fire and no re-issue. Such a receipt follows rule R7 in play, and the record of
/// such a job in rigged replay. Otherwise the outcome takes the fires of the receipt, the
/// re-issue of the plan and the effect of the commit capture. The re-issue is precharged when
/// the job did not use the charge of its first row (`JobCharges::first_unused`, decision D13).
/// Then the claims of the committed rows hold (SQ-4, rule CR-24).
fn finish_plan(
    receipt: ParSpaceReceipt,
    staged: Vec<Staged>,
    prefixes: Vec<usize>,
    reissue: Option<SpaceReissue>,
    capture: Option<Box<dyn CommitCapture>>,
    seq: Option<SeqClaims>,
    charges: &JobCharges,
) -> Result<SpaceOutcome, SpaceError> {
    let rows = receipt.ops.len();
    let outcome = match (staged.first(), receipt.ops.as_slice()) {
        (Some(Staged::Anchor), [SpaceOpReceipt::Parked { .. }]) => SpaceOutcome::default(),
        _ => {
            let effect = capture
                .as_ref()
                .and_then(|capture| capture.effect(&receipt));
            let reissue = reissue.map(|reissue| SpaceReissue {
                precharged: charges.first_unused(),
                ..reissue
            });
            outcome(receipt, staged, prefixes, reissue)?.with_effect(effect)
        }
    };
    match seq {
        None => {}
        Some(seq) => seq.store(rows),
    }
    Ok(outcome)
}

/// Steps 1 and 2 of the join `op` (P5c): the transaction over the lock keys `[C(sid), S(sid)]`
/// and `[S(sid,k), D(sid,k)]` of each distinct collection `k` of its binds, in ascending key
/// order, and the config, read once. The channels of the result are the channels of the
/// collection of the first bind. A join without a bind is `Inconsistent`. Changed by decision
/// 94: the transaction holds phase A only, and [`prepare_collection_op`] takes phase B.
pub async fn begin_join<S: OuterStore>(
    outer: &S,
    env: &SpaceEnv,
    op: &JoinOp,
) -> Result<CollectionTxn, SpaceError> {
    let Some(first) = op.binds.first() else {
        return Err(SpaceError::Inconsistent("a join has no bind"));
    };
    let channels = CollectionChannels::new(outer, op.space, &first.key);
    let keys = join::distinct_bind_keys(op);
    let length = keys.len() * 2 + 2;
    let mut lock_keys = Vec::<Par>::with_capacity(length);
    lock_keys.push(channels.config().clone());
    lock_keys.push(channels.space_counter().clone());
    for key in keys {
        let collection = join::scoped_collection(outer, op.space, key);
        lock_keys.push(collection.counter);
        lock_keys.push(collection.data);
    }
    let mut txn = env.begin_phase_a(&lock_keys).await?;
    let (config, _) = read_space_config(&mut txn, channels.config(), op.space, || {
        missing_config(&first.channel, op.space)
    })?;
    Ok(CollectionTxn {
        txn,
        channels,
        config,
        declared: None,
    })
}

/// Compares the family of `config` with the family `S:D`. The comparison reads the names of the
/// config and of the family.
pub fn family_matches<S: OuterStore, D: Discipline>(config: &SpaceConfig) -> bool {
    config.is_family(S::NAME, D::NAME)
}

/// The `FamilyUnavailable` error of `config`, with the names of the config and no copy.
pub fn family_unavailable(config: SpaceConfig) -> SpaceError {
    SpaceError::FamilyUnavailable {
        outer: config.outer,
        inner: config.inner,
    }
}

/// The open transaction of an allocation (P5d): the transaction over the config channel, the
/// space counter and the allocator channel `A(sid)` of a space, the allocator channel, and the
/// config.
pub struct AllocationTxn {
    /// The transaction over `[C(sid), S(sid), A(sid)]`.
    pub txn: ParSpaceTxn,
    /// The allocator channel `A(sid)`.
    pub allocator: Par,
    /// The config of the space.
    pub config: SpaceConfig,
}

/// Opens the transaction of an allocation in `space` and reads the config once. Every
/// allocation locks `A(sid)`, because the family is known only after the config read. A missing
/// config fails with `DanglingHandle`. Changed by decision 92 (D1): the allocation also locks
/// `S(sid)`, the footprint key of every transaction of the space ([`SpaceEnv::begin_phase_a`]).
pub async fn begin_allocation(
    env: &SpaceEnv,
    space: NativeSpace,
) -> Result<AllocationTxn, SpaceError> {
    let keys = [
        namespace::gprivate(namespace::config_channel(space)),
        namespace::gprivate(namespace::space_counter(space)),
        namespace::gprivate(namespace::allocator_channel(space)),
    ];
    let mut txn = env.begin(&keys).await?;
    let [config_channel, _, allocator] = keys;
    let (config, _) = read_space_config(&mut txn, &config_channel, space, || {
        SpaceError::DanglingHandle { space: space.sid }
    })?;
    Ok(AllocationTxn {
        txn,
        allocator,
        config,
    })
}

/// Reads the config map of `space` in a transaction that commits nothing. A missing config
/// record fails with `DanglingHandle`. Changed by decision 92 (D1): the read also locks
/// `S(sid)`, the footprint key of every transaction of the space ([`SpaceEnv::begin_phase_a`]).
pub async fn read_config_map(env: &SpaceEnv, space: NativeSpace) -> Result<Par, SpaceError> {
    let keys = [
        namespace::gprivate(namespace::config_channel(space)),
        namespace::gprivate(namespace::space_counter(space)),
    ];
    let mut txn = env.begin(&keys).await?;
    let [channel, _] = &keys;
    let (_, map) = read_space_config(&mut txn, channel, space, || SpaceError::DanglingHandle {
        space: space.sid,
    })?;
    Ok(map.clone())
}

/// Checks each key of `keys` against `schema`. Each comparison reads the key and the schema
/// entry. An unknown key fails with `UnknownParam` and the closest schema key.
fn check_keys<'k>(
    keys: impl Iterator<Item = &'k String>,
    schema: &[&str],
) -> Result<(), SpaceError> {
    for key in keys {
        let mut known = false;
        for entry in schema {
            if key == entry {
                known = true;
                break;
            }
        }
        if !known {
            return Err(SpaceError::UnknownParam {
                key: key.clone(),
                suggestion: suggestion(key, schema).map(str::to_owned),
            });
        }
    }
    Ok(())
}

impl<S: OuterStore, D: Discipline> GenericSpace<S, D> {
    /// Fails with `FamilyUnavailable` unless the config names the family of this agent, and
    /// otherwise returns the config. The error takes the names of the config without a copy.
    fn check_family(&self, config: SpaceConfig) -> Result<SpaceConfig, SpaceError> {
        match family_matches::<S, D>(&config) {
            true => Ok(config),
            false => Err(family_unavailable(config)),
        }
    }

    /// Step 4: the named params `params` of a send and the query `query` of a receive against
    /// the schema of `D`, before any staging. Each key is compared with the schema, and an
    /// unknown key fails with `UnknownParam` and the closest schema key. A query on a discipline
    /// without query params fails with `QuerySpecUnsupported`. Then `D::check_values` checks the
    /// values. An operation without params and without a query does no work there.
    ///
    /// Changed by the base change to ca-canary (step 2 of R.4 of the replay design): `data` is
    /// the datum of a send, and `None` for every other operation. `D::check_datum` checks it
    /// last, so a failed check needs no record (rule R6).
    pub(crate) fn check_params(
        &self,
        config: &SpaceConfig,
        params: &BTreeMap<String, Par>,
        query: Option<&QueryParams>,
        data: Option<&ListParWithRandom>,
    ) -> Result<(), SpaceError> {
        check_keys(params.keys(), D::SEND_PARAMS)?;
        if let Some(query) = query {
            if D::QUERY_PARAMS.is_empty() {
                return Err(SpaceError::QuerySpecUnsupported);
            }
            check_keys(query.named.keys(), D::QUERY_PARAMS)?;
        }
        match params.is_empty() && query.is_none() {
            true => {}
            false => self.discipline.check_values(config, params, query)?,
        }
        match data {
            Some(data) => self.discipline.check_datum(config, params, data),
            None => Ok(()),
        }
    }

    /// Step 5: bumps the collection counter when `D` uses one, and returns the value before the
    /// bump.
    fn bump(
        &self,
        txn: &mut ParSpaceTxn,
        plan: &mut Plan<'_>,
        channels: &CollectionChannels,
        random_state: &[u8],
    ) -> Result<Option<i64>, SpaceError> {
        if !D::USES_COUNTER {
            return Ok(None);
        }
        let random = Blake2b512Random::from_bytes(random_state);
        stage_bump(txn, plan, channels.counters(), &random).map(Some)
    }

    /// Steps 5 and 6: the bump and the plan of the operation `op` in `txn`. It returns the
    /// re-issue of the plan. [`run_plan`] calls it for the first staging and for each restage
    /// of R-A and of rule R7.
    fn stage_op(
        &self,
        txn: &mut ParSpaceTxn,
        plan: &mut Plan<'_>,
        channels: &CollectionChannels,
        op: SpaceOp,
    ) -> Result<Option<SpaceReissue>, SpaceError> {
        match op {
            SpaceOp::Produce(op) => {
                let bumped = self.bump(txn, plan, channels, &op.data.random_state)?;
                plan.bumped = bumped;
                let ord = operation_ord(op.reissued_ord, bumped)?;
                let mut cx = Cx { txn, plan };
                self.discipline.offer(&mut cx, op, ord)
            }
            SpaceOp::Consume(op) => {
                let bumped = self.bump(txn, plan, channels, &op.body.random_state)?;
                plan.bumped = bumped;
                let ord = operation_ord(op.reissued_ord, bumped)?;
                let mut cx = Cx { txn, plan };
                self.discipline.receive(&mut cx, op, ord)
            }
            SpaceOp::Settle(op) => {
                plan.bumped = self.bump(txn, plan, channels, &op.random_state)?;
                let mut cx = Cx { txn, plan };
                self.discipline.settle_job(&mut cx, op)
            }
            SpaceOp::Join(_) => Err(SpaceError::Inconsistent("a join runs in the join engine")),
        }
    }
}

impl<S: OuterStore, D: Discipline> FamilySpace for GenericSpace<S, D> {
    fn classify(&self, opened: &mut CollectionTxn, op: &SpaceOp) -> Result<JoinRoute, SpaceError> {
        S::classify(self, opened, op)
    }

    fn first_row(
        &self,
        opened: &CollectionTxn,
        op: &SpaceOp,
    ) -> Result<Option<FirstRow>, SpaceError> {
        S::first_row(self, opened, op)
    }

    /// Steps 2 to 8 of R.4 for the operation `op` in the open transaction `opened`. The checks
    /// that read only the config and the input run first, before CHECK-READY ([`run_plan`]). So
    /// a failed check needs no record (rule R6). Every check happens before the bump, so a
    /// rejected operation leaves the counter unchanged. A settle bumps the counter, as every
    /// round of an operation does (decision 31, decision 43).
    fn run_with(
        &self,
        env: &SpaceEnv,
        opened: CollectionTxn,
        op: SpaceOp,
    ) -> Result<Prepared<SpaceOutcome>, SpaceError> {
        let CollectionTxn {
            txn,
            channels,
            config,
            declared,
        } = opened;
        let no_params = BTreeMap::new();
        let (channel, key, params, query, data) = match &op {
            SpaceOp::Produce(op) => (&op.channel, &op.key, &op.params, None, Some(&op.data)),
            SpaceOp::Consume(op) => (&op.channel, &op.key, &no_params, op.query.as_ref(), None),
            SpaceOp::Settle(op) => match op.cascade {
                None => (&op.channel, &op.key, &no_params, None, None),
                Some(_) => {
                    return Err(SpaceError::Inconsistent(
                        "a settle with a cascade runs in the join engine",
                    ))
                }
            },
            SpaceOp::Join(_) => {
                return Err(SpaceError::Inconsistent("a join runs in the join engine"))
            }
        };
        self.outer.check_key(&config, channel, key)?;
        match &op {
            SpaceOp::Produce(op) => self.outer.check_payload(&op.data)?,
            SpaceOp::Consume(op) => self.outer.check_patterns(&op.pattern)?,
            SpaceOp::Settle(_) | SpaceOp::Join(_) => {}
        }
        self.check_params(&config, params, query, data)?;
        // TH-5: the theory admits the values of a send before any staging or bump.
        let admission = Admission::of(&config, &op)?;
        // Decision 102 (plan v4 C4.3, rule CR-14, U5): only a discipline that picks at random
        // reads the bound of its data side for R-A.
        let bounded = match D::RANDOM_PICKS {
            true => self.discipline.bound(&config, Side::Data)?.is_some(),
            false => false,
        };
        // SQ-3: a program operation on a `seq` space claims its own collection first, as the
        // home of its datum or as the channel of its waiter. A settle job is internal.
        let role = match &op {
            SpaceOp::Produce(_) => ClaimRole::Data,
            SpaceOp::Consume(_) | SpaceOp::Settle(_) | SpaceOp::Join(_) => ClaimRole::Waiter,
        };
        let data = channels.data();
        let spec = PlanSpec {
            data,
            config: &config,
            declared,
            admission,
            random_picks: D::RANDOM_PICKS,
            bounded,
            capture: D::commit_capture(&config),
        };
        run_plan(
            env,
            txn,
            spec,
            op,
            |claims| claims.claim(data, role),
            |cx, op| self.stage_op(cx.txn, cx.plan, &channels, op),
        )
    }

    fn run_join(
        &self,
        env: &SpaceEnv,
        opened: CollectionTxn,
        scope: JoinScope,
        op: SpaceOp,
    ) -> Result<Prepared<SpaceOutcome>, SpaceError> {
        S::run_join(self, env, opened, scope, op)
    }

    /// A store without an allocator answers `Baseline` with no further work, and the dropped
    /// transaction commits nothing.
    ///
    /// An allocation is an anchored job (rule R0). The job charges the issue of its anchor
    /// before CHECK-READY (step 1 of R.4). The config check of the store follows
    /// ([`OuterStore::check_allocation`], step 2), and a failed check commits nothing. Then the
    /// transaction stages the anchor, and the take and the put of the allocator. A staging error
    /// after CHECK-READY commits the staged
    /// operations, or the stored anchor when nothing is staged, and the finish raises the error
    /// (rule R6, ruling B9). A record end of rigged replay keeps the staged prefix and stages
    /// nothing more, so the commit decides the end of the record (rule R3). In play under the v6
    /// meter, a refused hold of the COMMs of the allocation stores the anchor alone (rule R7). A
    /// receipt of the stored anchor alone gives no name ([`Allocated::Withheld`], decision D20).
    fn run_allocate(
        &self,
        env: &SpaceEnv,
        opened: AllocationTxn,
        op: &AllocOp,
    ) -> Result<Allocation, SpaceError> {
        if !S::ALLOCATOR {
            return Ok(Allocation::Baseline);
        }
        let AllocationTxn {
            mut txn,
            allocator,
            config,
        } = opened;
        let job = allocation_job(op);
        charge_allocation_anchor(env, &job)?;
        self.outer.check_allocation(&config)?;
        txn.check_ready(Some(&anchor::source(&job)))?;
        let matcher = SpaceMatcher::new(env);
        let random = Blake2b512Random::from_bytes(&op.random_state);
        let (allocation, mut staged) = {
            let mut cx = AllocCx {
                txn: &mut txn,
                context: BumpContext {
                    matcher: &matcher,
                    random: &random,
                    seal: op.stored.as_ref(),
                },
                allocator: &allocator,
                staged: 0,
            };
            let allocation = match anchor::stage(cx.txn, &job, &matcher) {
                Ok(()) => {
                    cx.staged += 1;
                    self.outer.allocate(&mut cx, &config, op)
                }
                Err(error) => Err(error),
            };
            (allocation, cx.staged)
        };
        let ended = matches!(
            allocation,
            Err(SpaceError::Substrate(SpaceTxnError::RecordEnded))
        );
        match (&allocation, staged, ended) {
            (Err(_), 0, false) => {
                anchor::stage_stored(&mut txn, &job)?;
                staged = 1;
            }
            (Err(_), _, _) | (Ok(_), _, _) => {}
        }
        match play_meter() {
            None => {}
            Some(meter) => match hold_comms(&meter, &txn.staged_comms()) {
                true => {}
                false => {
                    txn.discard_staged()?;
                    anchor::stage_stored(&mut txn, &job)?;
                    staged = 1;
                }
            },
        }
        txn.set_charges(Box::new(env.charges.host(&env.cost, Vec::new())));
        Ok(Allocation::Indices(Prepared::new(txn, move |receipt| {
            let names = allocation?;
            match receipt.ops.as_slice() {
                [SpaceOpReceipt::Parked { .. }] => Ok(Allocated::Withheld),
                ops => match ops.len() == staged {
                    true => Ok(Allocated::Names(names)),
                    false => Err(SpaceError::Inconsistent(
                        "the receipt of an allocation does not list its staged operations",
                    )),
                },
            }
        })))
    }

    fn charge_allocation_first_row(&self, env: &SpaceEnv, op: &AllocOp) -> Result<(), SpaceError> {
        match S::ALLOCATOR {
            false => Ok(()),
            true => charge_allocation_anchor(env, &allocation_job(op)),
        }
    }
}

/// The view and the staging primitives of an allocation (P5d, F11): the allocator record, and
/// the take and the put of the allocator, with the random states of `RandomPurpose::Allocator`
/// (`counter::take`, `counter::put`).
pub struct AllocCx<'c> {
    txn: &'c mut ParSpaceTxn,
    context: BumpContext<'c>,
    allocator: &'c Par,
    staged: usize,
}

impl AllocCx<'_> {
    /// The allocator channel `A(sid)` of the space.
    pub fn allocator_channel(&self) -> &Par { self.allocator }

    /// The only record of the allocator in the staged view, copied, or `None`. Two records are
    /// `Inconsistent`.
    pub fn allocator_record(&mut self) -> Result<Option<ParDatum>, SpaceError> {
        match self.txn.data(self.allocator)? {
            [] => Ok(None),
            [stored] => Ok(Some((**stored).clone())),
            _ => Err(SpaceError::Inconsistent(
                "a space has two allocator records",
            )),
        }
    }

    /// Consumes the allocator record `stored`, whose value is `value`.
    pub fn take(&mut self, stored: ParDatum, value: i64) -> Result<(), SpaceError> {
        counter::take(
            self.txn,
            self.allocator,
            stored,
            value,
            RandomPurpose::Allocator,
            &self.context,
        )?;
        self.staged += 1;
        Ok(())
    }

    /// Stores the allocator record with the value `value`.
    pub fn put(&mut self, value: i64) -> Result<(), SpaceError> {
        counter::put(
            self.txn,
            self.allocator,
            value,
            RandomPurpose::Allocator,
            &self.context,
        )?;
        self.staged += 1;
        Ok(())
    }
}

#[async_trait]
impl<S: OuterStore, D: Discipline> SpaceAgent for GenericSpace<S, D> {
    async fn prepare_produce(
        &self,
        env: &SpaceEnv,
        op: ProduceOp,
    ) -> Result<Prepared<SpaceOutcome>, SpaceError> {
        let opened = begin_collection(&self.outer, env, op.space, &op.key, &op.channel).await?;
        let config = self.check_family(opened.config)?;
        prepare_collection_op(
            self,
            env,
            CollectionTxn { config, ..opened },
            SpaceOp::Produce(op),
        )
        .await
    }

    async fn prepare_consume(
        &self,
        env: &SpaceEnv,
        op: ConsumeOp,
    ) -> Result<Prepared<SpaceOutcome>, SpaceError> {
        let opened = begin_collection(&self.outer, env, op.space, &op.key, &op.channel).await?;
        let config = self.check_family(opened.config)?;
        prepare_collection_op(
            self,
            env,
            CollectionTxn { config, ..opened },
            SpaceOp::Consume(op),
        )
        .await
    }

    async fn prepare_settle(
        &self,
        env: &SpaceEnv,
        op: SettleOp,
    ) -> Result<Prepared<SpaceOutcome>, SpaceError> {
        let opened = begin_collection(&self.outer, env, op.space, &op.key, &op.channel).await?;
        let config = self.check_family(opened.config)?;
        prepare_collection_op(
            self,
            env,
            CollectionTxn { config, ..opened },
            SpaceOp::Settle(op),
        )
        .await
    }

    async fn prepare_join(
        &self,
        env: &SpaceEnv,
        op: JoinOp,
    ) -> Result<Prepared<SpaceOutcome>, SpaceError> {
        let opened = begin_join(&self.outer, env, &op).await?;
        let config = self.check_family(opened.config)?;
        prepare_collection_op(
            self,
            env,
            CollectionTxn { config, ..opened },
            SpaceOp::Join(op),
        )
        .await
    }

    async fn allocate(&self, env: &SpaceEnv, op: AllocOp) -> Result<Allocation, SpaceError> {
        let opened = begin_allocation(env, op.space).await?;
        let config = self.check_family(opened.config)?;
        self.run_allocate(env, AllocationTxn { config, ..opened }, &op)
    }

    /// Stages the records of a new space (P4 design C.7, steps 4 to 7): the check that `C(sid)`
    /// holds no config (`SpaceAlreadyExists`), the strict decode of the new config, the config
    /// datum, the space counter `S(sid) = 0`, the records of the outer store, and the handle
    /// continuation. The channels of the records of the outer store join the lock keys. Each
    /// record carries the stored seal of the creation (cost mapping C1.3).
    ///
    /// A creation declares its config produce as its own first operation, so it stages no
    /// anchor (rule R0). The job charges the issue of that produce before CHECK-READY (step 1 of
    /// R.4). On an honest log a creation has no predecessor. So a creation that is not ready in
    /// rigged replay fails with `RowDivergence` of its first operation (decision D21). A staging
    /// error after the config produce commits the staged operations, and the finish raises the
    /// error (rule R6, ruling B9). A creation stages only stores and a park, so it holds no COMM
    /// under the v6 meter.
    async fn prepare_create(
        &self,
        env: &SpaceEnv,
        creation: SpaceCreation,
    ) -> Result<Prepared<()>, SpaceError> {
        let space = creation.space;
        let keys = [
            namespace::gprivate(namespace::config_channel(space)),
            namespace::gprivate(namespace::space_counter(space)),
            namespace::gprivate(namespace::handle_channel(space)),
        ];
        let records =
            self.outer
                .creation_records(space, &creation.random, creation.stored.as_ref())?;
        let mut txn = match records.is_empty() {
            true => env.begin(&keys).await?,
            false => {
                let mut locked = Vec::<Par>::with_capacity(keys.len() + records.len());
                for channel in keys
                    .iter()
                    .chain(records.iter().map(|(channel, _)| channel))
                {
                    locked.push(channel.clone());
                }
                env.begin(&locked).await?
            }
        };
        let [config_channel, space_counter, handle] = keys;
        if !txn.data(&config_channel)?.is_empty() {
            return Err(SpaceError::SpaceAlreadyExists);
        }
        let config = SpaceConfig::from_par_with_theory(&creation.config)?;
        if config.space_id != space.sid {
            return Err(SpaceError::Inconsistent(
                "the config of a new space names another space",
            ));
        }
        let qualifier = config.qualifier;
        let volatile = Arc::clone(&env.volatile);
        self.check_family(config)?;
        // Every operation of a creation is the job's own, because its random state derives from
        // the random state of the creation (`Config`, `SpaceCounter`, `Allocator` and `Handle`).
        let first = FirstRow::produce(
            config_channel.clone(),
            record::config_record(
                creation.config,
                &RandomPurpose::Config.derive(&creation.random),
                creation.stored.clone(),
            ),
            true,
        );
        txn.declare_own(first.source(), &config_channel)?;
        env.charges
            .charge_first(&env.cost, first.view(), RowClass::Host)
            .map_err(charge_error)?;
        txn.check_ready(None).map_err(|error| match error {
            SpaceTxnError::NotReady(_) => {
                SpaceError::Substrate(SpaceTxnError::RowDivergence { op: 0 })
            }
            error => SpaceError::from(error),
        })?;
        stage_stored_row(&mut txn, first)?;
        let counter = SpaceProduce {
            channel: space_counter,
            data: record::counter_record(
                0,
                &RandomPurpose::SpaceCounter
                    .derive(&creation.random)
                    .split_byte(1),
                creation.stored.clone(),
            ),
            persist: false,
            outcome: ProduceOutcome::Store,
            own: true,
        };
        let mut staging = txn.produce(counter).map(drop);
        let extra = records.len();
        for (channel, data) in records {
            let staged = SpaceProduce {
                channel,
                data,
                persist: false,
                outcome: ProduceOutcome::Store,
                own: true,
            };
            staging = staging.and_then(|()| txn.produce(staged).map(drop));
        }
        let mut channels = Vec::<Par>::with_capacity(1);
        channels.push(handle);
        let mut patterns = Vec::<BindPattern>::with_capacity(1);
        patterns.push(creation.handle_pattern);
        let handle = SpaceConsume {
            channels,
            patterns,
            continuation: creation.handle_continuation,
            persist: true,
            peeks: BTreeSet::new(),
            outcome: ConsumeOutcome::Park,
            own: true,
        };
        let staging = staging
            .and_then(|()| txn.consume(handle).map(drop))
            .map_err(SpaceError::from);
        txn.set_charges(Box::new(env.charges.host(&env.cost, Vec::new())));
        Ok(Prepared::new(txn, move |receipt| {
            staging?;
            let committed = match receipt.ops.as_slice() {
                [SpaceOpReceipt::Stored { .. }, SpaceOpReceipt::Stored { .. }, stored @ .., SpaceOpReceipt::Parked { .. }] => {
                    stored.len() == extra
                        && stored
                            .iter()
                            .all(|op| matches!(op, SpaceOpReceipt::Stored { .. }))
                }
                _ => false,
            };
            match committed {
                // Decision 83 (VR-2): the job records an ephemeral space as its last step.
                true => {
                    volatile.record_created(space, qualifier);
                    Ok(())
                }
                false => Err(SpaceError::Inconsistent(
                    "a space creation committed other operations",
                )),
            }
        }))
    }

    async fn read_config(&self, env: &SpaceEnv, space: NativeSpace) -> Result<Par, SpaceError> {
        read_config_map(env, space).await
    }

    async fn charge_first_row(&self, env: &SpaceEnv, op: &SpaceOp) -> Result<(), SpaceError> {
        let opened = begin_operation(&self.outer, env, op).await?;
        let config = self.check_family(opened.config)?;
        charge_declared_first_row(self, env, &CollectionTxn { config, ..opened }, op)
    }

    async fn charge_first_allocation_row(
        &self,
        env: &SpaceEnv,
        op: &AllocOp,
    ) -> Result<(), SpaceError> {
        let opened = begin_allocation(env, op.space).await?;
        self.check_family(opened.config)?;
        self.charge_allocation_first_row(env, op)
    }

    fn gensym(&self, space: NativeSpace, random: &Blake2b512Random) -> Result<Par, SpaceError> {
        self.outer.gensym(space, random)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::{Arc, LazyLock};

    use models::rhoapi::expr::ExprInstance;
    use models::rhoapi::tagged_continuation::TaggedCont;
    use models::rhoapi::{Expr, ParWithRandom};
    use models::rust::space_factory_urn::{SpaceFactoryUrn, SpaceInner, SpaceOuter};
    use models::rust::utils::{
        new_freevar_par, new_freevar_var, new_gbool_par, new_gint_par, new_gstring_par,
    };
    use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
    use rspace_plus_plus::rspace::hashing::stable_hash_provider;
    use rspace_plus_plus::rspace::merger::event_log_index::EventLogIndex;
    use rspace_plus_plus::rspace::merger::merging_logic::{self, NumberChannelsDiff};
    use rspace_plus_plus::rspace::operation_context::{self, CausalPath, OperationOrder};
    use rspace_plus_plus::rspace::r#match::Match;
    use rspace_plus_plus::rspace::rspace::RSpace;
    use rspace_plus_plus::rspace::rspace_interface::{ContResult, ISpace, RSpaceResult};
    use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
    use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
    use rspace_plus_plus::rspace::space_store_handle::{
        SpaceStoreHandle, SpaceTxnError, SpaceTxnHost,
    };
    use rspace_plus_plus::rspace::trace::event::{Consume, Event, IOEvent, COMM};

    use super::*;
    use crate::rust::interpreter::accounting::costs::Cost;
    use crate::rust::interpreter::accounting::CostManager;
    use crate::rust::interpreter::matcher::r#match::Matcher;
    use crate::rust::interpreter::reified::costs::{ReissueCause, FIRE_ROUND_CAP};
    use crate::rust::interpreter::spaces::agent::run_op;
    use crate::rust::interpreter::spaces::counter::{counter_continuation, counter_pattern};
    // Added by decision 138: the window of a discipline without the query window.
    use crate::rust::interpreter::spaces::disciplines::query::NoQueryWindow;
    use crate::rust::interpreter::spaces::disciplines::queue::QueueDiscipline;
    use crate::rust::interpreter::spaces::families::FamilyAgent;
    use crate::rust::interpreter::spaces::namespace::{Durability, SID_LEN};
    use crate::rust::interpreter::spaces::outer::hashmap::HashMapOuter;
    use crate::rust::interpreter::spaces::test_support::{named_first, recorded, ScriptedReplay};
    use crate::rust::interpreter::spaces::theory::identity::TheoryIdentity;
    use crate::rust::interpreter::spaces::theory::TheoryUsage;
    use crate::rust::interpreter::spaces::types::qualifier::SpaceQualifier;

    type Queue = GenericSpace<HashMapOuter, QueueDiscipline>;
    type ParRSpace = RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>;

    const SPACE: NativeSpace = NativeSpace {
        sid: [7; SID_LEN],
        durability: Durability::Durable,
    };

    fn cost() -> CostManager { CostManager::new(Cost::create(1_000_000, "queue agent test")) }

    fn env_over<H>(host: H, cost: &CostManager) -> SpaceEnv
    where H: SpaceTxnHost<Par, BindPattern, ListParWithRandom, TaggedContinuation> + 'static {
        SpaceEnv {
            store: SpaceStoreHandle::new(host),
            cost: cost.clone(),
            charges: JobCharges::new(),
            volatile: Default::default(),
            origin: Default::default(),
        }
    }

    async fn play() -> ParRSpace {
        let mut stores = InMemoryStoreManager::new();
        ParRSpace::create(
            stores.r_space_stores().await.expect("in-memory stores"),
            Arc::new(Box::new(Matcher)),
        )
        .expect("an in-memory space")
    }

    fn int(value: i64) -> Par { new_gint_par(value, Vec::new(), false) }

    fn string(value: &str) -> Par { new_gstring_par(value.to_string(), Vec::new(), false) }

    /// A seal with the owner bytes `byte` (cost mapping C1.3).
    fn seal(byte: u8) -> SealRecordProto {
        SealRecordProto {
            owner: vec![byte; 32],
            kind: 1,
            origin: None,
        }
    }

    fn config() -> Par {
        SpaceConfig::new(
            SPACE.sid,
            HashMapOuter::NAME,
            QueueDiscipline::NAME,
            SpaceQualifier::Default,
        )
        .to_par()
    }

    fn handle() -> Par { namespace::gprivate(namespace::handle_channel(SPACE)) }

    fn named(name: &str, guard: Option<Par>) -> TaggedContinuation {
        TaggedContinuation {
            tagged_cont: Some(TaggedCont::ParBody(ParWithRandom {
                body: Some(string(name)),
                random_state: Blake2b512Random::create_from_bytes(name.as_bytes()).to_bytes(),
            })),
            guard,
            seal: None,
        }
    }

    fn creation(config: Par) -> SpaceCreation {
        SpaceCreation {
            space: SPACE,
            config,
            handle_pattern: BindPattern {
                patterns: Vec::new(),
                remainder: Some(new_freevar_var(0)),
                free_count: 1,
            },
            handle_continuation: named("handle", None),
            random: Blake2b512Random::create_from_bytes(b"factory call"),
            stored: None,
            family: SpaceFactoryUrn::HASHMAP_QUEUE,
        }
    }

    async fn create(env: &SpaceEnv, creation: SpaceCreation) {
        Queue::default()
            .prepare_create(env, creation)
            .await
            .expect("the creation stages")
            .commit()
            .await
            .expect("the creation commits");
    }

    struct Fixture {
        space: ParRSpace,
        env: SpaceEnv,
    }

    async fn fixture() -> Fixture {
        let space = play().await;
        let env = env_over(space.clone(), &cost());
        create(&env, creation(config())).await;
        space.take_event_log().await;
        Fixture { space, env }
    }

    fn channel() -> Par { string("queue") }

    fn key_of(channel: &Par) -> CollectionKey { CollectionKey::of_channel(channel).expect("a key") }

    fn channels_of(channel: &Par) -> CollectionChannels {
        CollectionChannels::new(&HashMapOuter, SPACE, &key_of(channel))
    }

    fn channels() -> CollectionChannels { channels_of(&channel()) }

    fn send_on(channel: &Par, value: i64, persistent: bool) -> ProduceOp {
        ProduceOp {
            space: SPACE,
            key: key_of(channel),
            channel: channel.clone(),
            data: ListParWithRandom {
                pars: vec![int(value)],
                random_state: Blake2b512Random::create_from_bytes(
                    format!("send {value} {persistent}").as_bytes(),
                )
                .to_bytes(),
                seal: None,
            },
            persistent,
            params: BTreeMap::new(),
            reissued_ord: None,
        }
    }

    fn send(value: i64) -> ProduceOp { send_on(&channel(), value, false) }

    fn send_forever(value: i64) -> ProduceOp { send_on(&channel(), value, true) }

    fn any() -> BindPattern {
        BindPattern {
            patterns: vec![new_freevar_par(0, Vec::new())],
            remainder: None,
            free_count: 1,
        }
    }

    fn exactly(value: i64) -> BindPattern {
        BindPattern {
            patterns: vec![int(value)],
            remainder: None,
            free_count: 0,
        }
    }

    fn receive_on(channel: &Par, name: &str, pattern: BindPattern) -> ConsumeOp {
        let continuation = named(name, None);
        let body = match continuation.tagged_cont {
            Some(TaggedCont::ParBody(body)) => body,
            Some(TaggedCont::ScalaBodyRef(_)) | None => ParWithRandom::default(),
        };
        ConsumeOp {
            space: SPACE,
            key: key_of(channel),
            channel: channel.clone(),
            pattern,
            body,
            persistent: false,
            peek: false,
            guard: None,
            query: None,
            seal: None,
            stored: None,
            reissued_ord: None,
        }
    }

    fn receive(name: &str, pattern: BindPattern) -> ConsumeOp {
        receive_on(&channel(), name, pattern)
    }

    fn peek(name: &str) -> ConsumeOp {
        ConsumeOp {
            peek: true,
            ..receive(name, any())
        }
    }

    fn receive_forever(name: &str) -> ConsumeOp {
        ConsumeOp {
            persistent: true,
            ..receive(name, any())
        }
    }

    async fn run(env: &SpaceEnv, op: SpaceOp) -> Result<SpaceOutcome, SpaceError> {
        run_op(&Queue::default(), env, op).await
    }

    async fn produce(env: &SpaceEnv, op: ProduceOp) -> SpaceOutcome {
        run(env, SpaceOp::Produce(op))
            .await
            .expect("the produce commits")
    }

    async fn consume(env: &SpaceEnv, op: ConsumeOp) -> SpaceOutcome {
        run(env, SpaceOp::Consume(op))
            .await
            .expect("the consume commits")
    }

    fn body_name(continuation: &TaggedContinuation) -> String {
        match &continuation.tagged_cont {
            Some(TaggedCont::ParBody(ParWithRandom {
                body: Some(body), ..
            })) => match body.exprs.as_slice() {
                [Expr {
                    expr_instance: Some(ExprInstance::GString(name)),
                }] => name.clone(),
                _ => String::new(),
            },
            _ => String::new(),
        }
    }

    fn delivery(name: &str, value: i64) -> (String, Vec<Par>) {
        (name.to_string(), vec![int(value)])
    }

    /// The fire of the waiter `name` whose pattern is a literal, so it binds no value.
    fn literal_delivery(name: &str) -> (String, Vec<Par>) { (name.to_string(), Vec::new()) }

    /// The body name and the bound values of each fire.
    fn fired(outcome: &SpaceOutcome) -> Vec<(String, Vec<Par>)> {
        outcome
            .fires
            .iter()
            .map(|fire| {
                (
                    body_name(&fire.continuation),
                    fire.results
                        .iter()
                        .flat_map(|result| result.matched_datum.pars.clone())
                        .collect(),
                )
            })
            .collect()
    }

    /// The records of a collection as `(ord, payload, persistent)`, by `ord`.
    async fn records_on(space: &ParRSpace, channel: &Par) -> Vec<(i64, Vec<Par>, bool)> {
        let mut records: Vec<_> = space
            .get_data(channels_of(channel).data())
            .await
            .into_iter()
            .map(|datum| {
                let record = record::unwrap_datum(&datum.a).expect("a datum record");
                (record.ord, record.datum.pars, datum.persist)
            })
            .collect();
        records.sort_by_key(|(ord, _, _)| *ord);
        records
    }

    async fn records(space: &ParRSpace) -> Vec<(i64, Vec<Par>, bool)> {
        records_on(space, &channel()).await
    }

    /// The waiting continuations of a collection as `(ord, body, persistent, peek)`, by `ord`.
    async fn waiters_on(space: &ParRSpace, channel: &Par) -> Vec<(i64, String, bool, bool)> {
        let mut waiters: Vec<_> = space
            .get_waiting_continuations(vec![channels_of(channel).data().clone()])
            .await
            .into_iter()
            .map(|waiter| {
                let parked = record::unwrap_continuation(&waiter.continuation)
                    .expect("a continuation record");
                (
                    parked.ord,
                    body_name(&parked.continuation),
                    waiter.persist,
                    !waiter.peeks.is_empty(),
                )
            })
            .collect();
        waiters.sort_by_key(|(ord, ..)| *ord);
        waiters
    }

    async fn waiters(space: &ParRSpace) -> Vec<(i64, String, bool, bool)> {
        waiters_on(space, &channel()).await
    }

    fn waiter(ord: i64, name: &str, persistent: bool, peek: bool) -> (i64, String, bool, bool) {
        (ord, name.to_string(), persistent, peek)
    }

    async fn counter(space: &ParRSpace, channel: &Par) -> Vec<i64> {
        space
            .get_data(channel)
            .await
            .iter()
            .map(|datum| record::counter_value(&datum.a).expect("a counter record"))
            .collect()
    }

    fn name_of(hash: &Blake2b256Hash) -> &'static str {
        let ch = channels();
        let named = [
            ("C", ch.config()),
            ("S", ch.space_counter()),
            ("K", ch.counter()),
            ("D", ch.data()),
            ("H", &handle()),
        ];
        named
            .iter()
            .find(|(_, channel)| stable_hash_provider::hash(channel) == *hash)
            .map(|(name, _)| *name)
            .unwrap_or("?")
    }

    /// The events of a log as `kind channel` labels. A COMM with peeks is marked `peek`.
    fn labels(log: &[Event]) -> Vec<String> {
        log.iter()
            .map(|event| match event {
                Event::IoEvent(IOEvent::Produce(produce)) => {
                    format!("produce {}", name_of(&produce.channel_hash))
                }
                Event::IoEvent(IOEvent::Consume(consume)) => {
                    let names: Vec<&str> = consume.channel_hashes.iter().map(name_of).collect();
                    format!("consume {}", names.join(","))
                }
                Event::Comm(comm) => {
                    let names: Vec<&str> =
                        comm.consume.channel_hashes.iter().map(name_of).collect();
                    match comm.peeks.is_empty() {
                        true => format!("comm {}", names.join(",")),
                        false => format!("comm {} peek", names.join(",")),
                    }
                }
            })
            .collect()
    }

    const BUMP: [&str; 3] = ["consume K", "comm K", "produce K"];

    /// Added by decision 92: the events of an anchor, a consume of the config record that fires.
    const ANCHOR: [&str; 2] = ["consume C", "comm C"];

    /// Added by decision 92: the job of a test plan or of a bare anchor, with the stored seal
    /// `seal`.
    fn job_of(label: &str, seal: Option<SealRecordProto>) -> SpaceJob {
        SpaceJob {
            space: SPACE,
            random_state: Blake2b512Random::create_from_bytes(label.as_bytes()).to_bytes(),
            seal,
        }
    }

    /// Added by decision 92: the job of `staged_plan`.
    fn plan_job() -> SpaceJob { job_of("staged plan job", None) }

    /// The events of a transaction of a counter kind after its first operation: the anchor
    /// (rule R0), the bump of the collection counter, and then `rest`.
    fn bumped(rest: &[&str]) -> Vec<String> {
        ANCHOR
            .iter()
            .chain(BUMP.iter())
            .chain(rest)
            .map(|label| label.to_string())
            .collect()
    }

    #[tokio::test]
    async fn space_queue_creation_stages_the_config_counter_and_handle() {
        let space = play().await;
        let env = env_over(space.clone(), &cost());
        create(&env, creation(config())).await;
        assert_eq!(labels(&space.take_event_log().await), vec![
            "produce C",
            "produce S",
            "consume H"
        ]);
        let ch = channels();
        let config_records = space.get_data(ch.config()).await;
        assert_eq!(config_records.len(), 1);
        assert!(config_records[0].persist);
        assert_eq!(record::config_map(&config_records[0].a), Ok(&config()));
        assert_eq!(
            config_records[0].a.random_state,
            RandomPurpose::Config
                .derive(&creation(config()).random)
                .to_bytes()
        );
        let counters = space.get_data(ch.space_counter()).await;
        assert_eq!(counter(&space, ch.space_counter()).await, vec![0]);
        assert!(!counters[0].persist);
        assert_eq!(
            counters[0].a.random_state,
            RandomPurpose::SpaceCounter
                .derive(&creation(config()).random)
                .split_byte(1)
                .to_bytes()
        );
        let handles = space.get_waiting_continuations(vec![handle()]).await;
        assert_eq!(handles.len(), 1);
        assert!(handles[0].persist);
        assert!(handles[0].peeks.is_empty());
        assert_eq!(handles[0].continuation, named("handle", None));
        assert_eq!(handles[0].patterns, vec![creation(config()).handle_pattern]);
        assert_eq!(
            Queue::default().read_config(&env, SPACE).await,
            Ok(config())
        );

        let again = Queue::default()
            .prepare_create(&env, creation(config()))
            .await;
        assert_eq!(again.err(), Some(SpaceError::SpaceAlreadyExists));
        assert!(space.take_event_log().await.is_empty());
        assert_eq!(space.get_data(ch.config()).await.len(), 1);
    }

    #[tokio::test]
    async fn space_queue_creation_rejects_a_foreign_or_malformed_config() {
        let space = play().await;
        let env = env_over(space.clone(), &cost());
        let bag = SpaceConfig::new(SPACE.sid, "hashmap", "bag", SpaceQualifier::Default).to_par();
        let elsewhere =
            SpaceConfig::new([9; SID_LEN], "hashmap", "queue", SpaceQualifier::Default).to_par();
        for (config, expected) in [
            (bag, SpaceError::FamilyUnavailable {
                outer: "hashmap".to_string(),
                inner: "bag".to_string(),
            }),
            (
                elsewhere,
                SpaceError::Inconsistent("the config of a new space names another space"),
            ),
            (
                int(1),
                SpaceError::Inconsistent("a malformed config record"),
            ),
        ] {
            let prepared = Queue::default()
                .prepare_create(&env, creation(config))
                .await;
            assert_eq!(prepared.err(), Some(expected));
        }
        assert!(space.take_event_log().await.is_empty());
        assert!(space.get_data(channels().config()).await.is_empty());
        assert_eq!(
            Queue::default().read_config(&env, SPACE).await,
            Err(SpaceError::DanglingHandle { space: SPACE.sid })
        );
    }

    /// Decision 83 (P7 design v3, VR-2): the creation job records an ephemeral space in the book
    /// of the evaluation after its commit, inside the job. A durable space records nothing, and
    /// a creation that fails records nothing: a second creation of one space fails with
    /// `SpaceAlreadyExists`, and a config that names another space fails before the commit.
    #[tokio::test]
    async fn prepare_create_records_ephemeral_spaces_after_commit() {
        for (qualifier, durability) in [
            (SpaceQualifier::Seq, Durability::Ephemeral),
            (SpaceQualifier::Temp, Durability::Ephemeral),
            (SpaceQualifier::Default, Durability::Durable),
        ] {
            let space = NativeSpace {
                sid: SPACE.sid,
                durability,
            };
            let env = env_over(play().await, &cost());
            let config = SpaceConfig::new(
                space.sid,
                HashMapOuter::NAME,
                QueueDiscipline::NAME,
                qualifier,
            )
            .to_par();
            let prepared = Queue::default()
                .prepare_create(&env, SpaceCreation {
                    space,
                    ..creation(config.clone())
                })
                .await
                .expect("the creation stages");
            assert_eq!(
                env.volatile.qualifier(&space.sid),
                None,
                "{qualifier:?}: the book holds no space before the commit"
            );
            prepared.commit().await.expect("the creation commits");
            let recorded = match durability {
                Durability::Ephemeral => Some(qualifier),
                Durability::Durable => None,
            };
            assert_eq!(
                env.volatile.qualifier(&space.sid),
                recorded,
                "{qualifier:?}: the book after the commit"
            );
            let seq = match qualifier {
                SpaceQualifier::Seq => BTreeSet::from([space.sid]),
                SpaceQualifier::Temp | SpaceQualifier::Default => BTreeSet::new(),
            };
            assert_eq!(
                env.volatile.seq_spaces(),
                seq,
                "{qualifier:?}: the seq spaces of the book"
            );
            env.volatile.clear();
            let again = Queue::default()
                .prepare_create(&env, SpaceCreation {
                    space,
                    ..creation(config)
                })
                .await;
            assert_eq!(again.err(), Some(SpaceError::SpaceAlreadyExists));
            assert_eq!(
                env.volatile.qualifier(&space.sid),
                None,
                "{qualifier:?}: a second creation records nothing"
            );
        }
        let space = NativeSpace {
            sid: SPACE.sid,
            durability: Durability::Ephemeral,
        };
        let env = env_over(play().await, &cost());
        let elsewhere = SpaceConfig::new(
            [9; SID_LEN],
            HashMapOuter::NAME,
            QueueDiscipline::NAME,
            SpaceQualifier::Seq,
        )
        .to_par();
        let failed = Queue::default()
            .prepare_create(&env, SpaceCreation {
                space,
                ..creation(elsewhere)
            })
            .await;
        assert_eq!(
            failed.err(),
            Some(SpaceError::Inconsistent(
                "the config of a new space names another space"
            ))
        );
        assert_eq!(env.volatile.qualifier(&space.sid), None);
        assert!(
            env.volatile.seq_spaces().is_empty(),
            "a creation that fails before its commit records nothing"
        );
    }

    #[tokio::test]
    async fn space_queue_first_operation_opens_the_collection_counter() {
        let Fixture { space, env } = fixture().await;
        let ch = channels();
        assert_eq!(produce(&env, send(1)).await, SpaceOutcome::default());
        assert_eq!(labels(&space.take_event_log().await), vec![
            "consume C",
            "comm C",
            "consume S",
            "comm S",
            "produce S",
            "produce K",
            "produce D"
        ]);
        assert_eq!(counter(&space, ch.space_counter()).await, vec![1]);
        assert_eq!(counter(&space, ch.counter()).await, vec![1]);
        assert_eq!(records(&space).await, vec![(0, vec![int(1)], false)]);

        produce(&env, send(2)).await;
        assert_eq!(
            labels(&space.take_event_log().await),
            bumped(&["produce D"])
        );
        assert_eq!(counter(&space, ch.counter()).await, vec![2]);
        assert_eq!(counter(&space, ch.space_counter()).await, vec![1]);
        assert_eq!(records(&space).await, vec![
            (0, vec![int(1)], false),
            (1, vec![int(2)], false)
        ]);

        let other = string("other");
        produce(&env, send_on(&other, 3, false)).await;
        assert_eq!(counter(&space, ch.space_counter()).await, vec![2]);
        assert_eq!(counter(&space, channels_of(&other).counter()).await, vec![
            1
        ]);
        assert_eq!(counter(&space, ch.counter()).await, vec![2]);
        assert_eq!(records_on(&space, &other).await, vec![(
            0,
            vec![int(3)],
            false
        )]);
    }

    #[tokio::test]
    async fn space_queue_delivers_records_and_waiters_in_fifo_order() {
        let Fixture { space, env } = fixture().await;
        for value in [1, 2, 3] {
            produce(&env, send(value)).await;
        }
        let mut delivered = Vec::new();
        for name in ["a", "b", "c"] {
            delivered.extend(fired(&consume(&env, receive(name, any())).await));
        }
        assert_eq!(delivered, vec![
            delivery("a", 1),
            delivery("b", 2),
            delivery("c", 3)
        ]);
        assert!(records(&space).await.is_empty());

        for name in ["x", "y", "z"] {
            consume(&env, receive(name, any())).await;
        }
        assert_eq!(waiters(&space).await, vec![
            waiter(6, "x", false, false),
            waiter(7, "y", false, false),
            waiter(8, "z", false, false)
        ]);
        let mut delivered = Vec::new();
        for value in [4, 5, 6] {
            delivered.extend(fired(&produce(&env, send(value)).await));
        }
        assert_eq!(delivered, vec![
            delivery("x", 4),
            delivery("y", 5),
            delivery("z", 6)
        ]);
        assert!(waiters(&space).await.is_empty());
        assert!(records(&space).await.is_empty());
    }

    #[tokio::test]
    async fn space_queue_data_head_blocks_later_records() {
        let Fixture { space, env } = fixture().await;
        produce(&env, send(1)).await;
        produce(&env, send(2)).await;
        space.take_event_log().await;
        let second = ListParWithRandom {
            pars: vec![int(2)],
            ..ListParWithRandom::default()
        };
        assert!(
            SpaceMatcher::new(&env).bind(&exactly(2), &second).is_some(),
            "negative control: a scan of the records would fire the second record"
        );
        let blocked = consume(&env, receive("w", exactly(2))).await;
        assert_eq!(blocked, SpaceOutcome::default());
        assert_eq!(
            labels(&space.take_event_log().await),
            bumped(&["consume D"])
        );
        assert_eq!(records(&space).await.len(), 2);
        assert_eq!(waiters(&space).await, vec![waiter(2, "w", false, false)]);

        let queued = consume(&env, receive("v", exactly(1))).await;
        assert!(
            queued.fires.is_empty(),
            "a receive waits behind the head waiter, although the head record matches it"
        );
        assert_eq!(waiters(&space).await, vec![
            waiter(2, "w", false, false),
            waiter(3, "v", false, false)
        ]);
    }

    #[tokio::test]
    async fn space_queue_waiter_head_blocks_later_waiters() {
        let Fixture { space, env } = fixture().await;
        consume(&env, receive("w1", exactly(1))).await;
        consume(&env, receive("w2", any())).await;
        space.take_event_log().await;
        let sent = send(2);
        assert!(
            SpaceMatcher::new(&env).bind(&any(), &sent.data).is_some(),
            "negative control: a scan of the waiters would fire w2"
        );
        assert_eq!(produce(&env, sent).await, SpaceOutcome::default());
        assert_eq!(
            labels(&space.take_event_log().await),
            bumped(&["produce D"])
        );
        assert_eq!(records(&space).await, vec![(2, vec![int(2)], false)]);
        assert_eq!(waiters(&space).await.len(), 2);

        assert_eq!(produce(&env, send(1)).await, SpaceOutcome::default());
        assert_eq!(
            records(&space).await,
            vec![(2, vec![int(2)], false), (3, vec![int(1)], false)],
            "a send joins the tail of the records, although the head waiter matches it"
        );
    }

    #[tokio::test]
    async fn space_queue_guard_of_the_head_waiter_blocks() {
        let Fixture { space, env } = fixture().await;
        let refusing = ConsumeOp {
            guard: Some(new_gbool_par(false, Vec::new(), false)),
            ..receive("w", any())
        };
        consume(&env, refusing).await;
        consume(&env, receive("v", any())).await;
        assert_eq!(produce(&env, send(1)).await, SpaceOutcome::default());
        assert_eq!(records(&space).await, vec![(2, vec![int(1)], false)]);
        assert_eq!(waiters(&space).await.len(), 2);

        let Fixture { space, env } = fixture().await;
        let admitting = ConsumeOp {
            guard: Some(new_gbool_par(true, Vec::new(), false)),
            ..receive("w", any())
        };
        consume(&env, admitting).await;
        assert_eq!(fired(&produce(&env, send(1)).await), vec![delivery("w", 1)]);
        assert!(records(&space).await.is_empty());
        assert!(waiters(&space).await.is_empty());
    }

    #[tokio::test]
    async fn space_queue_peek_restores_the_head_record() {
        let Fixture { space, env } = fixture().await;
        produce(&env, send(5)).await;
        let stored = data_produces(&space.take_event_log().await);
        assert_eq!(stored.len(), 1);
        let peeked = consume(&env, peek("p")).await;
        assert_eq!(fired(&peeked), vec![delivery("p", 5)]);
        assert!(
            !peeked.fires[0].results[0].persistent,
            "the result keeps the flag of the host"
        );
        assert_eq!(peeked.reissue, None);
        let log = space.take_event_log().await;
        assert_eq!(
            labels(&log),
            bumped(&["consume D", "comm D peek", "produce D"]),
            "the peek fire removes the record, and the re-store produces it again (Rule E)"
        );
        assert_eq!(
            data_produces(&log),
            stored,
            "the re-store has the identity of the first produce"
        );
        assert_eq!(records(&space).await, vec![(0, vec![int(5)], false)]);
        assert!(waiters(&space).await.is_empty());

        assert_eq!(fired(&consume(&env, receive("t", any())).await), vec![
            delivery("t", 5)
        ]);
        assert!(records(&space).await.is_empty());
    }

    /// Cost mapping C1.1 and C1.3: the re-store of a peek produces the record as the store held
    /// it, with the seal of the record. The stored seal of the peek job goes only to the records
    /// that the job stores itself, such as the collection counter.
    #[tokio::test]
    async fn space_queue_peek_restore_keeps_the_seal_of_the_record() {
        let Fixture { space, env } = fixture().await;
        let ch = channels();
        let mut sending = send(5);
        sending.data.seal = Some(seal(2));
        produce(&env, sending).await;
        space.take_event_log().await;
        let peeking = ConsumeOp {
            stored: Some(seal(4)),
            ..peek("p")
        };
        consume(&env, peeking).await;
        let restored = space.get_data(ch.data()).await;
        assert_eq!(restored.len(), 1, "the peek restores the record");
        assert_eq!(
            restored[0].a.seal,
            Some(seal(2)),
            "the re-store keeps the seal of the record, not of the peek"
        );
        assert_eq!(
            space.get_data(ch.counter()).await[0].a.seal,
            Some(seal(4)),
            "the bump of the peek carries the stored seal of its job"
        );
    }

    #[tokio::test]
    async fn space_queue_peek_of_a_persistent_record_restores_nothing() {
        let Fixture { space, env } = fixture().await;
        produce(&env, send_forever(5)).await;
        space.take_event_log().await;
        let peeked = consume(&env, peek("p")).await;
        assert_eq!(fired(&peeked), vec![delivery("p", 5)]);
        assert!(peeked.fires[0].results[0].persistent);
        assert_eq!(
            labels(&space.take_event_log().await),
            bumped(&["consume D", "comm D peek"]),
            "the fire keeps a persistent record, so nothing is stored again"
        );
        assert_eq!(records(&space).await, vec![(0, vec![int(5)], true)]);
    }

    #[tokio::test]
    async fn space_queue_peek_waiter_fire_reoffers_the_datum() {
        let Fixture { space, env } = fixture().await;
        consume(&env, peek("p")).await;
        consume(&env, receive("t", any())).await;
        space.take_event_log().await;
        let outcome = produce(&env, send(3)).await;
        assert_eq!(fired(&outcome), vec![delivery("p", 3), delivery("t", 3)]);
        assert!(
            !outcome.fires[0].results[0].persistent,
            "the incoming datum of a peek fire is not retained"
        );
        let log = space.take_event_log().await;
        assert_eq!(
            labels(&log),
            bumped(&["produce D", "comm D peek", "produce D", "comm D"])
        );
        let send_at = bumped(&[]).len();
        assert_eq!(
            log[send_at],
            log[send_at + 2],
            "the re-offer has the identity of the send"
        );
        assert!(records(&space).await.is_empty());
        assert!(waiters(&space).await.is_empty());

        consume(&env, peek("q")).await;
        space.take_event_log().await;
        let outcome = produce(&env, send(4)).await;
        assert_eq!(fired(&outcome), vec![delivery("q", 4)]);
        assert_eq!(
            labels(&space.take_event_log().await),
            bumped(&["produce D", "comm D peek", "produce D"])
        );
        assert_eq!(records(&space).await, vec![(4, vec![int(4)], false)]);
    }

    #[tokio::test]
    async fn space_queue_persistent_send_fires_each_waiter_then_stores() {
        let Fixture { space, env } = fixture().await;
        consume(&env, receive("w1", any())).await;
        consume(&env, receive("w2", any())).await;
        space.take_event_log().await;
        let outcome = produce(&env, send_forever(4)).await;
        assert_eq!(fired(&outcome), vec![delivery("w1", 4), delivery("w2", 4)]);
        assert_eq!(outcome.reissue, None);
        assert_eq!(
            labels(&space.take_event_log().await),
            bumped(&["produce D", "comm D", "produce D", "comm D", "produce D"])
        );
        assert_eq!(records(&space).await, vec![(2, vec![int(4)], true)]);
        assert!(waiters(&space).await.is_empty());
    }

    #[tokio::test]
    async fn space_queue_persistent_receive_drains_then_parks() {
        let Fixture { space, env } = fixture().await;
        produce(&env, send(1)).await;
        produce(&env, send(2)).await;
        space.take_event_log().await;
        let outcome = consume(&env, receive_forever("r")).await;
        assert_eq!(fired(&outcome), vec![delivery("r", 1), delivery("r", 2)]);
        assert_eq!(outcome.reissue, None);
        assert_eq!(
            labels(&space.take_event_log().await),
            bumped(&["consume D", "comm D", "consume D", "comm D", "consume D"])
        );
        assert!(records(&space).await.is_empty());
        assert_eq!(waiters(&space).await, vec![waiter(2, "r", true, false)]);

        assert_eq!(fired(&produce(&env, send(3)).await), vec![delivery("r", 3)]);
        assert_eq!(waiters(&space).await, vec![waiter(2, "r", true, false)]);
        assert!(records(&space).await.is_empty());
    }

    #[tokio::test]
    async fn space_queue_divergent_pairs_reissue_after_one_round() {
        let Fixture { space, env } = fixture().await;
        consume(&env, receive_forever("r")).await;
        space.take_event_log().await;
        let outcome = produce(&env, send_forever(9)).await;
        assert_eq!(fired(&outcome), vec![delivery("r", 9)]);
        assert_eq!(
            outcome.reissue,
            Some(SpaceReissue {
                op: reissued_send(send_forever(9), 1),
                cause: ReissueCause::DivergentPair,
                precharged: false,
            })
        );
        assert_eq!(
            labels(&space.take_event_log().await),
            bumped(&["produce D", "comm D"])
        );
        assert!(records(&space).await.is_empty());
        assert_eq!(waiters(&space).await, vec![waiter(0, "r", true, false)]);
        let reissue = outcome.reissue.expect("a divergent pair re-issues");
        let again = run(&env, reissue.op).await.expect("the re-issue commits");
        assert_eq!(fired(&again), vec![delivery("r", 9)]);
        assert_eq!(
            again.reissue,
            Some(SpaceReissue {
                op: reissued_send(send_forever(9), 1),
                cause: ReissueCause::DivergentPair,
                precharged: false,
            }),
            "every round keeps the order of the first round"
        );
        assert_eq!(counter(&space, channels().counter()).await, vec![3]);

        let Fixture { space, env } = fixture().await;
        assert_eq!(
            produce(&env, send_forever(8)).await,
            SpaceOutcome::default()
        );
        let outcome = consume(&env, receive_forever("s")).await;
        assert_eq!(fired(&outcome), vec![delivery("s", 8)]);
        assert_eq!(
            outcome.reissue,
            Some(SpaceReissue {
                op: SpaceOp::Consume(ConsumeOp {
                    reissued_ord: Some(1),
                    ..receive_forever("s")
                }),
                cause: ReissueCause::DivergentPair,
                precharged: false,
            })
        );
        assert_eq!(records(&space).await, vec![(0, vec![int(8)], true)]);
        assert!(waiters(&space).await.is_empty());
        let peeked = consume(&env, peek("p")).await;
        assert_eq!(fired(&peeked), vec![delivery("p", 8)]);
        assert_eq!(peeked.reissue, None, "a non-persistent receive is spent");
    }

    #[tokio::test]
    async fn space_queue_round_cap_reissues_the_rest() {
        let Fixture { space, env } = fixture().await;
        let waiting = FIRE_ROUND_CAP + 1;
        for index in 0..waiting {
            consume(&env, receive(&format!("w{index}"), any())).await;
        }
        space.take_event_log().await;
        let outcome = produce(&env, send_forever(1)).await;
        assert_eq!(outcome.fires.len(), FIRE_ROUND_CAP);
        let expected: Vec<_> = (0..FIRE_ROUND_CAP)
            .map(|index| delivery(&format!("w{index}"), 1))
            .collect();
        assert_eq!(fired(&outcome), expected);
        let last = i64::try_from(FIRE_ROUND_CAP).expect("a small cap");
        assert_eq!(
            outcome.reissue,
            Some(SpaceReissue {
                op: reissued_send(send_forever(1), last + 1),
                cause: ReissueCause::RoundCap,
                precharged: false,
            })
        );
        assert_eq!(
            space.take_event_log().await.len(),
            bumped(&[]).len() + 2 * FIRE_ROUND_CAP
        );
        assert!(records(&space).await.is_empty());
        assert_eq!(waiters(&space).await, vec![waiter(
            last,
            &format!("w{FIRE_ROUND_CAP}"),
            false,
            false
        )]);
        let rest = run(
            &env,
            outcome.reissue.expect("the chain re-issues the rest").op,
        )
        .await
        .expect("the re-issue commits");
        assert_eq!(fired(&rest), vec![delivery(
            &format!("w{FIRE_ROUND_CAP}"),
            1
        )]);
        assert_eq!(rest.reissue, None);
        assert_eq!(
            records(&space).await,
            vec![(last + 1, vec![int(1)], true)],
            "the persistent record keeps the order of its first round"
        );

        let Fixture { space, env } = fixture().await;
        for value in 0..=last {
            produce(&env, send(value)).await;
        }
        let outcome = consume(&env, receive_forever("r")).await;
        let expected: Vec<_> = (0..last).map(|value| delivery("r", value)).collect();
        assert_eq!(fired(&outcome), expected);
        assert_eq!(
            outcome.reissue.as_ref().map(|reissue| reissue.cause),
            Some(ReissueCause::RoundCap)
        );
        assert_eq!(records(&space).await, vec![(last, vec![int(last)], false)]);
        assert!(waiters(&space).await.is_empty());
        let rest = run(&env, outcome.reissue.expect("a re-issue").op)
            .await
            .expect("the re-issue commits");
        assert_eq!(fired(&rest), vec![delivery("r", last)]);
        assert!(records(&space).await.is_empty());
        assert_eq!(waiters(&space).await, vec![waiter(
            last + 1,
            "r",
            true,
            false
        )]);
    }

    /// Parks `count` plain waiters `w{first}` .. on the collection. Each takes every value.
    async fn park_plain(env: &SpaceEnv, first: usize, count: usize) {
        for index in first..first + count {
            consume(env, receive(&format!("w{index}"), any())).await;
        }
    }

    /// Parks `count` peek waiters `p0` .. on the collection. Each takes every value.
    async fn park_peeks(env: &SpaceEnv, count: usize) {
        for index in 0..count {
            consume(env, ConsumeOp {
                peek: true,
                ..receive(&format!("p{index}"), any())
            })
            .await;
        }
    }

    /// `FIRE_ROUND_CAP` as an order.
    fn cap() -> i64 { i64::try_from(FIRE_ROUND_CAP).expect("a small cap") }

    /// The re-issue of the persistent send `op` with the first-round order `ord` (decision 43).
    fn reissued_send(op: ProduceOp, ord: i64) -> SpaceOp {
        SpaceOp::Produce(ProduceOp {
            reissued_ord: Some(ord),
            ..op
        })
    }

    /// The produce events of a log on the data channel of the collection.
    fn data_produces(log: &[Event]) -> Vec<Produce> {
        let data = stable_hash_provider::hash(channels().data());
        log.iter()
            .filter_map(|event| match event {
                Event::IoEvent(IOEvent::Produce(produce)) if produce.channel_hash == data => {
                    Some(produce.clone())
                }
                _ => None,
            })
            .collect()
    }

    #[tokio::test]
    async fn space_queue_reissue_keeps_the_first_round_ord_and_identity() {
        let Fixture { space, env } = fixture().await;
        park_plain(&env, 0, FIRE_ROUND_CAP + 1).await;
        let first = cap() + 1;
        space.take_event_log().await;
        let outcome = produce(&env, send_forever(1)).await;
        assert_eq!(
            outcome.reissue,
            Some(SpaceReissue {
                op: reissued_send(send_forever(1), first),
                cause: ReissueCause::RoundCap,
                precharged: false,
            })
        );
        let round_one = data_produces(&space.take_event_log().await);
        assert_eq!(round_one.len(), FIRE_ROUND_CAP);
        let rest = run(&env, outcome.reissue.expect("a re-issue").op)
            .await
            .expect("the re-issue commits");
        assert_eq!(fired(&rest), vec![delivery(
            &format!("w{FIRE_ROUND_CAP}"),
            1
        )]);
        assert_eq!(rest.reissue, None);
        let round_two = data_produces(&space.take_event_log().await);
        assert_eq!(round_two.len(), 2, "the fire and the store");
        assert!(
            round_one
                .iter()
                .chain(&round_two)
                .all(|produce| *produce == round_one[0]),
            "every round stages the same record, so the same identity"
        );
        assert_eq!(records(&space).await, vec![(first, vec![int(1)], true)]);
        assert_eq!(
            counter(&space, channels().counter()).await,
            vec![first + 2],
            "each round bumps the counter"
        );
    }

    #[tokio::test]
    async fn space_queue_reissue_reenters_ahead_of_younger_records() {
        let Fixture { space, env } = fixture().await;
        park_plain(&env, 0, FIRE_ROUND_CAP).await;
        consume(&env, receive("one", exactly(1))).await;
        let first = cap() + 1;
        let outcome = produce(&env, send_forever(1)).await;
        assert_eq!(outcome.fires.len(), FIRE_ROUND_CAP);
        let reissue = outcome.reissue.expect("the cap re-issues the send");
        // A younger datum arrives between the rounds. The head waiter takes only 1, so the datum
        // is stored while the send is in flight.
        assert_eq!(produce(&env, send(7)).await, SpaceOutcome::default());
        assert_eq!(records(&space).await, vec![(
            first + 1,
            vec![int(7)],
            false
        )]);
        let rest = run(&env, reissue.op).await.expect("the re-issue commits");
        assert_eq!(
            fired(&rest),
            vec![literal_delivery("one")],
            "the send re-enters at its place, ahead of 7"
        );
        assert_eq!(rest.reissue, None);
        assert_eq!(records(&space).await, vec![
            (first, vec![int(1)], true),
            (first + 1, vec![int(7)], false)
        ]);
        assert!(waiters(&space).await.is_empty());
    }

    #[tokio::test]
    async fn space_queue_reissue_stores_behind_an_older_reentry() {
        let Fixture { space, env } = fixture().await;
        park_plain(&env, 0, 2 * FIRE_ROUND_CAP).await;
        consume(&env, receive("two", exactly(2))).await;
        let (older_ord, younger_ord) = (2 * cap() + 1, 2 * cap() + 2);
        let older = produce(&env, send_forever(1))
            .await
            .reissue
            .expect("the first send re-issues");
        let younger = produce(&env, send_forever(2))
            .await
            .reissue
            .expect("the second send re-issues");
        assert_eq!(older.op, reissued_send(send_forever(1), older_ord));
        assert_eq!(younger.op, reissued_send(send_forever(2), younger_ord));
        // The older send re-enters first. The head waiter takes only 2, so the older send is
        // stored at the head. The younger send then finds an older record at the head, so it
        // is stored at its place behind that record and fires nothing, although the head
        // waiter takes 2.
        let stored = run(&env, older.op)
            .await
            .expect("the older re-entry commits");
        assert_eq!(stored, SpaceOutcome::default());
        let behind = run(&env, younger.op)
            .await
            .expect("the younger re-entry commits");
        assert_eq!(behind, SpaceOutcome::default());
        assert_eq!(records(&space).await, vec![
            (older_ord, vec![int(1)], true),
            (younger_ord, vec![int(2)], true)
        ]);
        assert_eq!(waiters(&space).await, vec![waiter(
            2 * cap(),
            "two",
            false,
            false
        )]);
    }

    #[tokio::test]
    async fn space_queue_shadowed_pair_resolves_at_reentry() {
        let Fixture { space, env } = fixture().await;
        park_peeks(&env, FIRE_ROUND_CAP).await;
        consume(&env, receive("one", exactly(1))).await;
        let first = cap() + 1;
        let outcome = produce(&env, send_forever(1)).await;
        assert_eq!(outcome.fires.len(), FIRE_ROUND_CAP);
        let reissue = outcome.reissue.expect("the peek waiters reach the cap");
        produce(&env, send(2)).await;
        for index in 0..FIRE_ROUND_CAP {
            consume(&env, receive(&format!("z{index}"), any())).await;
        }
        // Round 2 re-enters ahead of 2. It fires the head waiter and 63 waiters behind it, and
        // it reaches the cap again.
        let outcome = run(&env, reissue.op).await.expect("round 2 commits");
        assert_eq!(outcome.fires.len(), FIRE_ROUND_CAP);
        assert_eq!(fired(&outcome)[0], literal_delivery("one"));
        let reissue = outcome.reissue.expect("round 2 reaches the cap");
        assert_eq!(reissue.op, reissued_send(send_forever(1), first));
        // The heads 2 and z63 match. The send in flight precedes the head record, so it shadows
        // the pair.
        let last = format!("z{}", FIRE_ROUND_CAP - 1);
        assert_eq!(records(&space).await, vec![(
            first + 1,
            vec![int(2)],
            false
        )]);
        assert_eq!(waiters(&space).await, vec![waiter(
            first + 1 + cap(),
            &last,
            false,
            false
        )]);
        // Round 3 re-enters ahead of 2 again, fires z63, and stores the send at its place.
        let outcome = run(&env, reissue.op).await.expect("round 3 commits");
        assert_eq!(fired(&outcome), vec![delivery(&last, 1)]);
        assert_eq!(outcome.reissue, None);
        assert_eq!(records(&space).await, vec![
            (first, vec![int(1)], true),
            (first + 1, vec![int(2)], false)
        ]);
        assert!(waiters(&space).await.is_empty());
    }

    #[tokio::test]
    async fn space_queue_nonpersistent_reissue_takes_a_fresh_ord() {
        let Fixture { space, env } = fixture().await;
        park_peeks(&env, FIRE_ROUND_CAP).await;
        consume(&env, receive("one", exactly(1))).await;
        let outcome = produce(&env, send(1)).await;
        assert_eq!(outcome.fires.len(), FIRE_ROUND_CAP);
        let reissue = outcome.reissue.expect("the peek waiters reach the cap");
        assert_eq!(
            reissue.op,
            SpaceOp::Produce(send(1)),
            "a datum that is not persistent keeps no order"
        );
        produce(&env, send(2)).await;
        consume(&env, receive("z", any())).await;
        // The re-issued datum takes the order of its new bump, so it joins the tail behind 2. A
        // datum that kept its first order would fire the head waiter and leave the matching
        // heads 2 and z with nothing in flight.
        let rest = run(&env, reissue.op).await.expect("the re-issue commits");
        assert_eq!(rest, SpaceOutcome::default());
        assert_eq!(records(&space).await, vec![
            (cap() + 2, vec![int(2)], false),
            (cap() + 4, vec![int(1)], false)
        ]);
        assert_eq!(waiters(&space).await, vec![
            waiter(cap(), "one", false, false),
            waiter(cap() + 3, "z", false, false)
        ]);
    }

    // Disabled by decision 132: the user withdrew plan v2 C7.12, so a re-issued element that
    // is not persistent takes a fresh ord again (decision 43). The test
    // `space_queue_nonpersistent_reissue_takes_a_fresh_ord` pins that rule. This test pinned
    // the rule of C7.12.

    #[tokio::test]
    async fn space_queue_reissued_receive_keeps_its_first_round_ord() {
        let Fixture { space, env } = fixture().await;
        for value in 0..cap() {
            produce(&env, send(value)).await;
        }
        produce(&env, send(100)).await;
        let first = cap() + 1;
        let outcome = consume(&env, receive_forever("r")).await;
        assert_eq!(outcome.fires.len(), FIRE_ROUND_CAP);
        let reissue = outcome.reissue.expect("the drain reaches the cap");
        assert_eq!(
            reissue.op,
            SpaceOp::Consume(ConsumeOp {
                reissued_ord: Some(first),
                ..receive_forever("r")
            })
        );
        // A younger waiter parks behind the record 100 while the receive is in flight.
        consume(&env, receive("young", exactly(7))).await;
        let rest = run(&env, reissue.op).await.expect("the re-issue commits");
        assert_eq!(
            fired(&rest),
            vec![delivery("r", 100)],
            "the receive re-enters ahead of the younger waiter"
        );
        assert_eq!(rest.reissue, None);
        assert!(records(&space).await.is_empty());
        assert_eq!(waiters(&space).await, vec![
            waiter(first, "r", true, false),
            waiter(first + 1, "young", false, false)
        ]);
    }

    #[tokio::test]
    async fn space_queue_reentry_rejects_an_inconsistent_order() {
        let Fixture { space, env } = fixture().await;
        produce(&env, send(5)).await;
        for ord in [-1, 2, i64::MAX] {
            assert_eq!(
                run(&env, reissued_send(send_forever(1), ord)).await,
                Err(SpaceError::Inconsistent(
                    "a re-issued order is not an order of the counter"
                )),
                "the order {ord}"
            );
        }
        assert_eq!(
            run(&env, reissued_send(send_forever(1), 0)).await,
            Err(SpaceError::Inconsistent(
                "a re-issued element shares its order with a stored entry"
            ))
        );
        assert_eq!(
            records(&space).await,
            vec![(0, vec![int(5)], false)],
            "a failed operation stores no record"
        );
        assert_eq!(
            counter(&space, channels().counter()).await,
            vec![5],
            "each of the four failed operations commits its anchor and its bump (ruling B9)"
        );
    }

    #[tokio::test]
    async fn space_queue_every_operation_bumps_the_counter() {
        let Fixture { space, env } = fixture().await;
        let ch = channels();
        produce(&env, send(1)).await;
        assert_eq!(counter(&space, ch.counter()).await, vec![1]);
        space.take_event_log().await;
        let operations = [
            SpaceOp::Consume(peek("p")),
            SpaceOp::Consume(receive("t", any())),
            SpaceOp::Consume(receive("w", exactly(4))),
            SpaceOp::Produce(send(2)),
        ];
        for (index, op) in operations.into_iter().enumerate() {
            run(&env, op).await.expect("the operation commits");
            let log = labels(&space.take_event_log().await);
            let bump = ANCHOR.len()..ANCHOR.len() + BUMP.len();
            assert_eq!(
                &log[..ANCHOR.len()],
                &ANCHOR.map(str::to_string),
                "operation {index}"
            );
            assert_eq!(&log[bump], &BUMP.map(str::to_string), "operation {index}");
            let expected = i64::try_from(index).expect("a small index") + 2;
            assert_eq!(counter(&space, ch.counter()).await, vec![expected]);
        }
        assert_eq!(counter(&space, ch.space_counter()).await, vec![1]);
    }

    #[tokio::test]
    async fn space_queue_dangling_space_fails_closed() {
        let space = play().await;
        let env = env_over(space.clone(), &cost());
        let name = HashMapOuter
            .gensym(SPACE, &Blake2b512Random::create_from_bytes(b"a name"))
            .expect("a name");
        for (op, expected) in [
            (
                SpaceOp::Produce(send_on(&name, 1, false)),
                SpaceError::DanglingName { space: SPACE.sid },
            ),
            (SpaceOp::Produce(send(1)), SpaceError::DanglingHandle {
                space: SPACE.sid,
            }),
            (
                SpaceOp::Consume(receive_on(&name, "w", any())),
                SpaceError::DanglingName { space: SPACE.sid },
            ),
            (
                SpaceOp::Consume(receive("w", any())),
                SpaceError::DanglingHandle { space: SPACE.sid },
            ),
        ] {
            assert_eq!(run(&env, op).await, Err(expected));
        }
        assert_eq!(
            Queue::default().read_config(&env, SPACE).await,
            Err(SpaceError::DanglingHandle { space: SPACE.sid })
        );
        assert!(space.take_event_log().await.is_empty());
        assert!(space.get_data(channels().space_counter()).await.is_empty());
    }

    // Stages `config_records` on `C(sid)` and the space counter 0, outside the agent.
    async fn install(env: &SpaceEnv, config_records: Vec<ListParWithRandom>) {
        let ch = channels();
        let random = Blake2b512Random::create_from_bytes(b"install");
        let mut txn = env
            .store
            .begin(&[ch.config().clone(), ch.space_counter().clone()])
            .await
            .expect("a transaction");
        for data in config_records {
            txn.produce(SpaceProduce {
                channel: ch.config().clone(),
                data,
                persist: true,
                outcome: ProduceOutcome::Store,
                own: false,
            })
            .expect("the config stages");
        }
        txn.produce(SpaceProduce {
            channel: ch.space_counter().clone(),
            data: record::counter_record(0, &random, None),
            persist: false,
            outcome: ProduceOutcome::Store,
            own: false,
        })
        .expect("the counter stages");
        txn.commit().await.expect("the records commit");
    }

    #[tokio::test]
    async fn space_queue_rejects_a_foreign_family_or_a_corrupt_config() {
        let random = Blake2b512Random::create_from_bytes(b"config");
        let bag = SpaceConfig::new(SPACE.sid, "hashmap", "bag", SpaceQualifier::Default).to_par();
        let elsewhere =
            SpaceConfig::new([1; SID_LEN], "hashmap", "queue", SpaceQualifier::Default).to_par();
        let cases = [
            (
                vec![record::config_record(bag, &random, None)],
                SpaceError::FamilyUnavailable {
                    outer: "hashmap".to_string(),
                    inner: "bag".to_string(),
                },
            ),
            (
                vec![record::config_record(elsewhere, &random, None)],
                SpaceError::Inconsistent("the config record names another space"),
            ),
            (
                vec![
                    record::config_record(config(), &random, None),
                    record::config_record(config(), &random.split_byte(1), None),
                ],
                SpaceError::Inconsistent("a space has two config records"),
            ),
            (
                vec![record::counter_record(0, &random, None)],
                SpaceError::Inconsistent("a malformed config record"),
            ),
        ];
        for (config_records, expected) in cases {
            let space = play().await;
            let env = env_over(space.clone(), &cost());
            install(&env, config_records).await;
            space.take_event_log().await;
            assert_eq!(
                run(&env, SpaceOp::Produce(send(1))).await,
                Err(expected.clone())
            );
            assert_eq!(
                run(&env, SpaceOp::Consume(receive("w", any()))).await,
                Err(expected)
            );
            assert!(space.take_event_log().await.is_empty());
        }
    }

    #[tokio::test]
    /// A join group that holds a channel outside the namespace of the space is foreign: the
    /// classification of P5c finds it while it computes the closure, and every operation on the
    /// collection fails with `Inconsistent` before it stages anything (decision 29). The P4
    /// version of this test expected the rejection of every join group.
    async fn space_queue_foreign_join_is_inconsistent() {
        let Fixture { space, env } = fixture().await;
        produce(&env, send(1)).await;
        let ch = channels();
        let mut group = vec![ch.data().clone(), int(5)];
        group.sort_by_key(stable_hash_provider::hash);
        let mut txn = env.store.begin(&group).await.expect("a transaction");
        txn.consume(SpaceConsume {
            channels: group.clone(),
            patterns: vec![any(), any()],
            continuation: named("join", None),
            persist: false,
            peeks: BTreeSet::new(),
            outcome: ConsumeOutcome::Park,
            own: false,
        })
        .expect("the join parks");
        txn.commit().await.expect("the join commits");
        space.take_event_log().await;
        let joined = SpaceError::Inconsistent("a collection channel is part of a foreign join");
        assert_eq!(
            run(&env, SpaceOp::Produce(send(2))).await,
            Err(joined.clone())
        );
        assert_eq!(
            run(&env, SpaceOp::Consume(receive("w", any()))).await,
            Err(joined)
        );
        assert!(space.take_event_log().await.is_empty());
        assert_eq!(records(&space).await, vec![(0, vec![int(1)], false)]);
    }

    #[tokio::test]
    async fn space_queue_reads_stage_nothing_and_never_commit() {
        let Fixture { space, env } = fixture().await;
        let order = OperationOrder {
            session: [3; 32],
            path: CausalPath::from(vec![(0, 0)]),
        };
        let read =
            operation_context::scope(order.clone(), Queue::default().read_config(&env, SPACE))
                .await;
        assert_eq!(read, Ok(config()));
        assert!(space.take_event_log().await.is_empty());
        let first =
            operation_context::scope(order.clone(), run(&env, SpaceOp::Produce(send(1)))).await;
        assert_eq!(
            first,
            Ok(SpaceOutcome::default()),
            "the read claimed no parent order"
        );
        let second = operation_context::scope(order, run(&env, SpaceOp::Produce(send(2)))).await;
        assert_eq!(
            second,
            Err(SpaceError::Substrate(SpaceTxnError::ParentOrderReused)),
            "negative control: a second commit under one parent order is refused"
        );
    }

    #[tokio::test]
    async fn space_queue_names_route_to_their_space() {
        let Fixture { space, env } = fixture().await;
        let random = Blake2b512Random::create_from_bytes(b"gensym call");
        let name = Queue::default()
            .gensym(SPACE, &random)
            .expect("a name of the space");
        assert_eq!(HashMapOuter.gensym(SPACE, &random), Ok(name.clone()));
        produce(&env, send_on(&name, 5, false)).await;
        assert_eq!(records_on(&space, &name).await, vec![(
            0,
            vec![int(5)],
            false
        )]);
        assert_eq!(
            fired(&consume(&env, receive_on(&name, "n", any())).await),
            vec![delivery("n", 5)]
        );
        assert!(records_on(&space, &name).await.is_empty());
    }

    #[tokio::test]
    async fn space_queue_fires_dispatch_the_original_continuation_and_datum() {
        let Fixture { env, .. } = fixture().await;
        let waiting = ConsumeOp {
            guard: Some(new_gbool_par(true, Vec::new(), false)),
            seal: Some(seal(5)),
            ..receive("w", any())
        };
        consume(&env, waiting.clone()).await;
        let sent = send(7);
        let outcome = produce(&env, sent.clone()).await;
        let [fire] = outcome.fires.as_slice() else {
            panic!("one fire: {outcome:?}");
        };
        assert_eq!(fire.continuation, TaggedContinuation {
            tagged_cont: Some(TaggedCont::ParBody(waiting.body.clone())),
            guard: waiting.guard.clone(),
            seal: Some(seal(5)),
        });
        let [result] = fire.results.as_slice() else {
            panic!("one result: {fire:?}");
        };
        assert_eq!(result.matched_datum, sent.data);
        assert_eq!(result.removed_datum, record::wrap_datum(1, &sent.data));
        assert_eq!(result.channel, *channels().data());
        assert!(!result.persistent);

        let stored = send(8);
        produce(&env, stored.clone()).await;
        let outcome = consume(&env, receive("t", any())).await;
        let [fire] = outcome.fires.as_slice() else {
            panic!("one fire: {outcome:?}");
        };
        assert_eq!(fire.continuation, named("t", None));
        assert_eq!(fire.results[0].matched_datum, stored.data);
        assert_eq!(
            fire.results[0].removed_datum,
            record::wrap_datum(2, &stored.data)
        );
    }

    /// Cost mapping C1.3: a record that a space job stores itself carries the stored seal of the
    /// job, and a datum or a parked continuation of the program carries its own seal.
    ///
    /// - The creation stores the config record and the space counter with its stored seal. The
    ///   handle continuation keeps its own seal.
    /// - A send stores its datum with the seal of the datum, which is also the stored seal of its
    ///   job. So its counter records and the continuation of its counter take carry that seal.
    /// - A receive parks its continuation with the seal of the continuation. Its bump carries the
    ///   stored seal of the job.
    #[tokio::test]
    async fn space_queue_records_carry_the_seals_of_their_jobs() {
        let space = play().await;
        let env = env_over(space.clone(), &cost());
        let ch = channels();
        create(&env, SpaceCreation {
            stored: Some(seal(1)),
            ..creation(config())
        })
        .await;
        space.take_event_log().await;
        assert_eq!(space.get_data(ch.config()).await[0].a.seal, Some(seal(1)));
        assert_eq!(
            space.get_data(ch.space_counter()).await[0].a.seal,
            Some(seal(1))
        );
        let handles = space.get_waiting_continuations(vec![handle()]).await;
        assert_eq!(handles[0].continuation.seal, None);

        let mut sending = send(1);
        sending.data.seal = Some(seal(2));
        produce(&env, sending.clone()).await;
        let log = space.take_event_log().await;
        assert_eq!(space.get_data(ch.data()).await[0].a.seal, Some(seal(2)));
        assert_eq!(space.get_data(ch.counter()).await[0].a.seal, Some(seal(2)));
        let opening = Consume::create(
            &vec![ch.space_counter().clone()],
            &vec![counter_pattern()],
            &counter_continuation(
                0,
                &RandomPurpose::SpaceCounter
                    .derive(&Blake2b512Random::from_bytes(&sending.data.random_state))
                    .split_byte(0),
                Some(seal(2)),
            ),
            false,
        );
        assert_eq!(
            log[ANCHOR.len()],
            Event::IoEvent(IOEvent::Consume(opening)),
            "the take of the space counter follows the anchor"
        );

        let parking = ConsumeOp {
            seal: Some(seal(3)),
            stored: Some(seal(4)),
            ..receive("w", exactly(99))
        };
        consume(&env, parking.clone()).await;
        let log = space.take_event_log().await;
        let parked = space
            .get_waiting_continuations(vec![ch.data().clone()])
            .await;
        assert_eq!(parked[0].continuation.seal, Some(seal(3)));
        assert_eq!(space.get_data(ch.counter()).await[0].a.seal, Some(seal(4)));
        let bump = Consume::create(
            &vec![ch.counter().clone()],
            &vec![counter_pattern()],
            &counter_continuation(
                1,
                &RandomPurpose::Counter
                    .derive(&Blake2b512Random::from_bytes(&parking.body.random_state))
                    .split_byte(0),
                Some(seal(4)),
            ),
            false,
        );
        assert_eq!(
            log[ANCHOR.len()],
            Event::IoEvent(IOEvent::Consume(bump)),
            "the bump follows the anchor"
        );
    }

    /// Cost mapping C1.3: the counter records of a creation, the space counter and the
    /// allocator record, carry the stored seal of the creation job.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn creation_counter_records_carry_the_stored_seal() {
        let space = play().await;
        let env = env_over(space.clone(), &cost());
        let ch = channels();
        GenericSpace::<Counted, QueueDiscipline>::default()
            .prepare_create(&env, SpaceCreation {
                stored: Some(seal(1)),
                ..creation(config_of(Counted::NAME, QueueDiscipline::NAME))
            })
            .await
            .expect("the creation stages")
            .commit()
            .await
            .expect("the creation commits");
        assert_eq!(
            space.get_data(ch.space_counter()).await[0].a.seal,
            Some(seal(1))
        );
        let allocator = namespace::gprivate(namespace::allocator_channel(SPACE));
        assert_eq!(space.get_data(&allocator).await[0].a.seal, Some(seal(1)));
    }

    fn script() -> Vec<SpaceOp> {
        let fifo = string("fifo");
        let reoffer = string("reoffer");
        let fan = string("fan");
        let drain = string("drain");
        let divergent = string("divergent");
        let peeking = ConsumeOp {
            peek: true,
            ..receive_on(&fifo, "p", any())
        };
        let peek_waiter = ConsumeOp {
            peek: true,
            ..receive_on(&reoffer, "q", any())
        };
        let draining = ConsumeOp {
            persistent: true,
            ..receive_on(&drain, "r", any())
        };
        let forever = ConsumeOp {
            persistent: true,
            ..receive_on(&divergent, "s", any())
        };
        vec![
            SpaceOp::Produce(send_on(&fifo, 1, false)),
            SpaceOp::Produce(send_on(&fifo, 2, false)),
            SpaceOp::Consume(peeking),
            SpaceOp::Consume(receive_on(&fifo, "a", any())),
            SpaceOp::Consume(receive_on(&fifo, "b", exactly(9))),
            SpaceOp::Consume(peek_waiter),
            SpaceOp::Consume(receive_on(&reoffer, "t", any())),
            SpaceOp::Produce(send_on(&reoffer, 3, false)),
            SpaceOp::Consume(receive_on(&fan, "w1", any())),
            SpaceOp::Consume(receive_on(&fan, "w2", any())),
            SpaceOp::Produce(send_on(&fan, 4, true)),
            SpaceOp::Produce(send_on(&drain, 5, false)),
            SpaceOp::Produce(send_on(&drain, 6, false)),
            SpaceOp::Consume(draining),
            SpaceOp::Produce(send_on(&drain, 7, false)),
            SpaceOp::Consume(forever),
            SpaceOp::Produce(send_on(&divergent, 8, true)),
        ]
    }

    /// Added by decision 93 (decision 111): the operation `op` of [`script`] on the space
    /// `space`, with the seals of the seal test (cost mapping C1.3).
    fn on_space(space: NativeSpace, op: SpaceOp) -> SpaceOp {
        match op {
            SpaceOp::Produce(produce) => {
                let mut produce = ProduceOp { space, ..produce };
                produce.data.seal = Some(seal(2));
                SpaceOp::Produce(produce)
            }
            SpaceOp::Consume(consume) => SpaceOp::Consume(ConsumeOp {
                space,
                seal: Some(seal(3)),
                stored: Some(seal(4)),
                ..consume
            }),
            other @ (SpaceOp::Settle(_) | SpaceOp::Join(_)) => {
                panic!("the script holds only sends and receives: {other:?}")
            }
        }
    }

    /// Added by decision 93 (decision 111): the name of `hash` in a shape, which is the number
    /// of distinct hashes before its first use.
    fn shape_name(names: &mut BTreeMap<Blake2b256Hash, usize>, hash: &Blake2b256Hash) -> usize {
        let next = names.len();
        *names.entry(hash.clone()).or_insert(next)
    }

    /// Added by decision 93 (decision 111): the shape of `produce`, with its hashes named by
    /// `names`.
    fn produce_shape(names: &mut BTreeMap<Blake2b256Hash, usize>, produce: &Produce) -> String {
        let channel = shape_name(names, &produce.channel_hash);
        let hash = shape_name(names, &produce.hash);
        format!(
            "{channel}:{hash} persistent {} deterministic {} failed {} outputs {:?}",
            produce.persistent, produce.is_deterministic, produce.failed, produce.output_value
        )
    }

    /// Added by decision 93 (decision 111): the shape of `consume`, with its hashes named by
    /// `names`.
    fn consume_shape(names: &mut BTreeMap<Blake2b256Hash, usize>, consume: &Consume) -> String {
        let channels: Vec<usize> = consume
            .channel_hashes
            .iter()
            .map(|hash| shape_name(names, hash))
            .collect();
        let hash = shape_name(names, &consume.hash);
        format!("{channels:?}:{hash} persistent {}", consume.persistent)
    }

    /// Added by decision 93 (decision 111): the events of `log`, with each hash named by the
    /// order of its first use. Two logs have one shape when they differ only in their ids
    /// (QF-6).
    fn shape(log: &[Event]) -> Vec<String> {
        let mut names = BTreeMap::new();
        log.iter()
            .map(|event| match event {
                Event::IoEvent(IOEvent::Produce(produce)) => {
                    format!("produce {}", produce_shape(&mut names, produce))
                }
                Event::IoEvent(IOEvent::Consume(consume)) => {
                    format!("consume {}", consume_shape(&mut names, consume))
                }
                Event::Comm(comm) => {
                    let consume = consume_shape(&mut names, &comm.consume);
                    let produces: Vec<String> = comm
                        .produces
                        .iter()
                        .map(|produce| produce_shape(&mut names, produce))
                        .collect();
                    let repeated: Vec<(usize, i32)> = comm
                        .times_repeated
                        .iter()
                        .map(|(produce, times)| (shape_name(&mut names, &produce.hash), *times))
                        .collect();
                    format!(
                        "comm {consume} produces {produces:?} peeks {:?} repeated {repeated:?}",
                        comm.peeks
                    )
                }
            })
            .collect()
    }

    /// Added by decision 93 (decision 111): the log of the creation of a queue with the
    /// qualifier `qualifier` and of the operations of [`script`] on it, each awaited before the
    /// next, and the shape of that log.
    async fn qualifier_run(
        qualifier: SpaceQualifier,
        durability: Durability,
    ) -> (Vec<Event>, Vec<String>) {
        let space = NativeSpace {
            sid: SPACE.sid,
            durability,
        };
        let store = play().await;
        let env = env_over(store.clone(), &cost());
        let config = SpaceConfig::new(
            space.sid,
            HashMapOuter::NAME,
            QueueDiscipline::NAME,
            qualifier,
        )
        .to_par();
        create(&env, SpaceCreation {
            space,
            stored: Some(seal(1)),
            ..creation(config)
        })
        .await;
        for op in script() {
            run(&env, on_space(space, op))
                .await
                .expect("the operation commits");
        }
        let log = store.take_event_log().await;
        let shaped = shape(&log);
        (log, shaped)
    }

    /// Added by decision 93 (decision 111): QF-7 without racing. The creation of a queue and the
    /// operations of [`script`] run one at a time on a `default` queue and on a `temp` queue with
    /// the same space id. The two logs differ in their ids (QF-6), and they have one shape: the
    /// same events. So a temp operation emits the events of a default operation (QF-7).
    #[tokio::test]
    async fn space_temp_operations_emit_the_events_of_default_operations() {
        let (default_log, default) =
            qualifier_run(SpaceQualifier::Default, Durability::Durable).await;
        let (temp_log, temp) = qualifier_run(SpaceQualifier::Temp, Durability::Ephemeral).await;
        assert!(
            default.iter().any(|event| event.starts_with("comm")),
            "the script fires: {default:?}"
        );
        assert_ne!(
            temp_log, default_log,
            "a temp space and a default space have other ids"
        );
        assert_eq!(
            temp, default,
            "a temp operation emits the events of a default operation"
        );
    }

    #[test]
    fn space_queue_collection_lock_keys_cover_every_touched_channel() {
        let ch = channels();
        let key = key_of(&channel());
        assert_eq!(*ch.lock_keys(), [
            ch.config().clone(),
            ch.space_counter().clone(),
            ch.counter().clone(),
            ch.data().clone()
        ]);
        assert_eq!(
            namespace::reified_id_of(ch.config()),
            Some(ReifiedId::Config(SPACE))
        );
        assert_eq!(
            namespace::reified_id_of(ch.space_counter()),
            Some(ReifiedId::SpaceCounter(SPACE))
        );
        assert_eq!(
            namespace::reified_id_of(ch.counter()),
            Some(ReifiedId::CollectionCounter(SPACE, key.as_bytes()))
        );
        assert_eq!(
            namespace::reified_id_of(ch.data()),
            Some(ReifiedId::Data(SPACE, key.as_bytes()))
        );
    }

    #[test]
    fn space_queue_outcome_matches_receipts_to_staged_operations() {
        let stored = SpaceOpReceipt::Stored {
            produce: rspace_plus_plus::rspace::trace::event::Produce::create(
                &int(1),
                &int(2),
                false,
            ),
        };
        let consume_source = Consume::create(&vec![int(1)], &vec![any()], &named("k", None), false);
        let parked = SpaceOpReceipt::Parked {
            consume: consume_source.clone(),
        };
        let fired_with = |continuation: TaggedContinuation| SpaceOpReceipt::Fired {
            comm: COMM {
                consume: consume_source.clone(),
                produces: Vec::new(),
                peeks: BTreeSet::new(),
                times_repeated: BTreeMap::new(),
            },
            continuation: ContResult {
                continuation: continuation.into(),
                persistent: false,
                channels: vec![int(1)],
                patterns: vec![any()],
                peek: false,
            },
            results: Vec::new(),
            produce: None,
        };
        let wrapped = record::wrap_continuation(3, &named("k", None)).expect("a record");
        let receipt = |ops| ParSpaceReceipt { ops };
        assert_eq!(
            outcome(
                receipt(vec![stored.clone()]),
                vec![Staged::Store],
                Vec::new(),
                None
            ),
            Ok(SpaceOutcome::default())
        );
        assert_eq!(
            outcome(
                receipt(vec![
                    fired_with(named("counter", None)),
                    stored.clone(),
                    fired_with(wrapped)
                ]),
                vec![
                    Staged::Counter(CounterOp::Take),
                    Staged::Counter(CounterOp::Put),
                    Staged::Fire
                ],
                Vec::new(),
                None
            ),
            Ok(SpaceOutcome {
                fires: vec![SpaceFire {
                    continuation: named("k", None),
                    results: Vec::new(),
                }],
                reissue: None,
                effect: None,
            })
        );
        let differs = Err(SpaceError::Inconsistent(
            "a receipt differs from its staged operation",
        ));
        assert_eq!(
            outcome(
                receipt(vec![stored.clone()]),
                vec![Staged::Park],
                Vec::new(),
                None
            ),
            differs
        );
        assert_eq!(
            outcome(
                receipt(vec![parked]),
                vec![Staged::Counter(CounterOp::Put)],
                Vec::new(),
                None
            ),
            differs
        );
        assert_eq!(
            outcome(receipt(vec![stored]), vec![Staged::Fire], Vec::new(), None),
            differs
        );
        assert_eq!(
            outcome(receipt(Vec::new()), vec![Staged::Store], Vec::new(), None),
            Err(SpaceError::Inconsistent(
                "the receipt does not list the staged operations"
            ))
        );
        assert_eq!(
            outcome(
                receipt(vec![fired_with(named("bare", None))]),
                vec![Staged::Fire],
                Vec::new(),
                None
            ),
            Err(SpaceError::Inconsistent("a malformed continuation record"))
        );
    }

    /// A head-only test discipline with one slot on each side (F15), and a named send param and
    /// a query param whose values must be non-negative integers. The engine tests of S1 use it.
    /// The CELL and PQ batches own the real disciplines.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    struct Slot;

    impl Discipline for Slot {
        const NAME: &'static str = "slot";
        const USES_COUNTER: bool = true;
        const SEND_PARAMS: &'static [&'static str] = &["priority"];
        const QUERY_PARAMS: &'static [&'static str] = &["priority"];
        const CAPACITY: Option<usize> = Some(1);
        /// Added by decision 138: the test discipline has no query window.
        type Window = NoQueryWindow;

        fn head<T: Serialize>(
            &self,
            side: Side,
            entries: &[Ordered<'_, T>],
        ) -> Result<Option<usize>, SpaceError> {
            QueueDiscipline.head(side, entries)
        }

        fn reaches_head(&self, side: Side, queued: usize) -> bool {
            QueueDiscipline.reaches_head(side, queued)
        }

        fn precedes(&self, side: Side, ord: i64, head: i64) -> Result<bool, SpaceError> {
            QueueDiscipline.precedes(side, ord, head)
        }

        fn check_values(
            &self,
            _config: &SpaceConfig,
            params: &BTreeMap<String, Par>,
            query: Option<&QueryParams>,
        ) -> Result<(), SpaceError> {
            let named = params
                .iter()
                .chain(query.into_iter().flat_map(|query| query.named.iter()));
            for (key, value) in named {
                match value.exprs.as_slice() {
                    [Expr {
                        expr_instance: Some(ExprInstance::GInt(level)),
                    }] if *level >= 0 => {}
                    _ => return Err(SpaceError::InvalidParam { key: key.clone() }),
                }
            }
            Ok(())
        }
    }

    type SlotSpace = GenericSpace<HashMapOuter, Slot>;

    /// What the plans of the probe discipline saw: the counter value of each round, and the
    /// kind of the operation of each settle hook.
    static PROBED: LazyLock<std::sync::Mutex<Vec<(Option<i64>, &'static str)>>> =
        LazyLock::new(|| std::sync::Mutex::new(Vec::new()));

    /// A queue that records what its plans see, for the engine test of `Cx::bumped` and of the
    /// views of the settle hooks.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    struct Probe;

    impl Probe {
        fn record(cx: &Cx<'_, '_>, kind: &'static str) {
            PROBED
                .lock()
                .expect("the probe log is not poisoned")
                .push((cx.bumped(), kind));
        }
    }

    impl Discipline for Probe {
        const NAME: &'static str = "probe";
        const USES_COUNTER: bool = true;
        const SEND_PARAMS: &'static [&'static str] = &[];
        /// Added by decision 138: the test discipline has no query window.
        type Window = NoQueryWindow;

        fn head<T: Serialize>(
            &self,
            side: Side,
            entries: &[Ordered<'_, T>],
        ) -> Result<Option<usize>, SpaceError> {
            QueueDiscipline.head(side, entries)
        }

        fn reaches_head(&self, side: Side, queued: usize) -> bool {
            QueueDiscipline.reaches_head(side, queued)
        }

        fn precedes(&self, side: Side, ord: i64, head: i64) -> Result<bool, SpaceError> {
            QueueDiscipline.precedes(side, ord, head)
        }

        fn settle_before(
            &self,
            cx: &mut Cx<'_, '_>,
            op: OpView<'_>,
        ) -> Result<Option<SpaceReissue>, SpaceError> {
            Probe::record(cx, match op {
                OpView::Produce(_) => "before produce",
                OpView::Consume(_) => "before consume",
            });
            Ok(None)
        }

        fn settle_after(
            &self,
            cx: &mut Cx<'_, '_>,
            op: OpView<'_>,
        ) -> Result<Option<SpaceReissue>, SpaceError> {
            Probe::record(cx, match op {
                OpView::Produce(_) => "after produce",
                OpView::Consume(_) => "after consume",
            });
            Ok(None)
        }
    }

    /// A HashMap store with an allocator: the creation stages `A(sid) = 0`, and an allocation of
    /// `k` names takes the value `n` and puts `n + k`. The engine tests of P5d use it. The ARRAY
    /// batch owns the Array and Vector stores.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    struct Counted;

    impl OuterStore for Counted {
        const NAME: &'static str = "counted";
        const ALLOCATOR: bool = true;

        fn key(&self, channel: &Par) -> Result<CollectionKey, SpaceError> {
            HashMapOuter.key(channel)
        }

        fn data_channel(&self, space: NativeSpace, key: &CollectionKey) -> Par {
            HashMapOuter.data_channel(space, key)
        }

        fn counter_channel(&self, space: NativeSpace, key: &CollectionKey) -> Par {
            HashMapOuter.counter_channel(space, key)
        }

        fn creation_records(
            &self,
            space: NativeSpace,
            random: &Blake2b512Random,
            seal: Option<&SealRecordProto>,
        ) -> Result<Vec<(Par, ListParWithRandom)>, SpaceError> {
            let record = record::counter_record(
                0,
                &RandomPurpose::Allocator.derive(random).split_byte(1),
                seal.cloned(),
            );
            Ok(vec![(
                namespace::gprivate(namespace::allocator_channel(space)),
                record,
            )])
        }

        fn allocate(
            &self,
            cx: &mut AllocCx<'_>,
            _config: &SpaceConfig,
            op: &AllocOp,
        ) -> Result<Vec<u64>, SpaceError> {
            let stored = cx.allocator_record()?.ok_or(SpaceError::Inconsistent(
                "a space without an allocator record",
            ))?;
            let value = record::counter_value(&stored.a)?;
            let count = i64::try_from(op.count).map_err(|_| SpaceError::OutOfNames)?;
            let next = value.checked_add(count).ok_or(SpaceError::OutOfNames)?;
            cx.take(stored, value)?;
            cx.put(next)?;
            Ok((value..next)
                .map(|index| u64::try_from(index).expect("a non-negative index"))
                .collect())
        }

        fn gensym(&self, space: NativeSpace, random: &Blake2b512Random) -> Result<Par, SpaceError> {
            HashMapOuter.gensym(space, random)
        }
    }

    fn config_of(outer: &str, inner: &str) -> Par {
        SpaceConfig::new(SPACE.sid, outer, inner, SpaceQualifier::Default).to_par()
    }

    async fn slot_fixture() -> Fixture {
        let space = play().await;
        let env = env_over(space.clone(), &cost());
        SlotSpace::default()
            .prepare_create(&env, creation(config_of(HashMapOuter::NAME, Slot::NAME)))
            .await
            .expect("the creation stages")
            .commit()
            .await
            .expect("the creation commits");
        space.take_event_log().await;
        Fixture { space, env }
    }

    async fn run_slot(env: &SpaceEnv, op: SpaceOp) -> Result<SpaceOutcome, SpaceError> {
        run_op(&SlotSpace::default(), env, op).await
    }

    fn params(entries: &[(&str, Par)]) -> BTreeMap<String, Par> {
        entries
            .iter()
            .map(|(key, value)| (key.to_string(), value.clone()))
            .collect()
    }

    fn query(entries: &[(&str, Par)]) -> Option<QueryParams> {
        Some(QueryParams {
            payload: Vec::new(),
            named: params(entries),
        })
    }

    fn alloc_op(count: u64) -> AllocOp {
        AllocOp {
            space: SPACE,
            count,
            random_state: Blake2b512Random::create_from_bytes(format!("alloc {count}").as_bytes())
                .to_bytes(),
            stored: None,
        }
    }

    fn wrapped(name: &str) -> TaggedContinuation {
        record::wrap_continuation(0, &named(name, None)).expect("a continuation record")
    }

    /// Stages the anchor of the job of the plan and then `stage`, in a plan of its own over the
    /// collection on `channel()`, and commits it. The plan declares no own first operation, so
    /// it stages its anchor first, as [`run_plan`] does (rule R0). It returns the outcome.
    async fn staged_plan(
        env: &SpaceEnv,
        stage: impl FnOnce(&mut Cx<'_, '_>) -> Result<(), SpaceError>,
    ) -> Result<SpaceOutcome, SpaceError> {
        staged_plan_with(env, None, stage).await
    }

    /// `staged_plan` in a space whose theory is `theory` (P7, TH-6).
    async fn staged_plan_with(
        env: &SpaceEnv,
        theory: Option<Arc<dyn SpaceTheory>>,
        stage: impl FnOnce(&mut Cx<'_, '_>) -> Result<(), SpaceError>,
    ) -> Result<SpaceOutcome, SpaceError> {
        staged_plan_of(env, theory, None, stage).await
    }

    /// `staged_plan_with` of a plan that declared the own first operation `declared`, or
    /// nothing (rule R0). A declared plan sets the footprint key `S(sid)` and declares its own
    /// first operation, as `prepare_collection_op` does, so the commit accepts its first
    /// operation only when it is the leading anchor or the declared one. It stages no anchor
    /// before it runs, and [`Cx`] stages the anchor before any other first operation. A plan
    /// without a declaration stages its anchor first, as [`run_plan`] does.
    async fn staged_plan_of(
        env: &SpaceEnv,
        theory: Option<Arc<dyn SpaceTheory>>,
        declared: Option<&FirstRow>,
        stage: impl FnOnce(&mut Cx<'_, '_>) -> Result<(), SpaceError>,
    ) -> Result<SpaceOutcome, SpaceError> {
        let ch = channels();
        let mut txn = env.store.begin(ch.lock_keys()).await?;
        match declared {
            None => {}
            Some(row) => {
                txn.set_footprint_key(ch.space_counter().clone())?;
                txn.declare_own(row.source(), ch.config())?;
            }
        }
        let matcher = SpaceMatcher::new(env);
        let config = SpaceConfig::new(SPACE.sid, "hashmap", "queue", SpaceQualifier::Default);
        // Added by decision 92: the job of the plan. A staged operation of a test plan has its
        // random state only when the record of the operation is a `record_of` the job.
        let job = plan_job();
        let mut plan = Plan {
            data: ch.data(),
            config: &config,
            matcher: &matcher,
            staged: Vec::with_capacity(MAX_STAGED),
            classes: Vec::with_capacity(MAX_STAGED),
            prefixes: Vec::new(),
            bumped: None,
            rounds: FireRounds::new(),
            capture: None,
            seq: None,
            theory,
            leases: Vec::new(),
            job: &job,
            declared: declared.map(|row| row.hash().clone()),
            first_class: RowClass::Host,
            element_classes: BTreeMap::new(),
            excluded: Vec::new(),
            // Added by decision 102 (plan v4 C4.2).
            picked: false,
            order: PickMode::Random,
        };
        match declared {
            Some(_) => {}
            None => stage_anchor(&mut txn, &mut plan)?,
        }
        stage(&mut Cx {
            txn: &mut txn,
            plan: &mut plan,
        })?;
        let Plan {
            staged, prefixes, ..
        } = plan;
        Prepared::new(txn, move |receipt| outcome(receipt, staged, prefixes, None))
            .commit()
            .await
    }

    /// The candidates of a consume fire over the records of the collection in `cx`, bound by
    /// `any()`, in the order of their `ord`.
    fn candidates_by_ord(cx: &mut Cx<'_, '_>) -> Result<Vec<ParCandidate>, SpaceError> {
        let data = cx.data_channel();
        let mut stored: Vec<(i64, usize, ParDatum)> = cx
            .data()?
            .iter()
            .enumerate()
            .map(|(index, datum)| {
                let ord = record::unwrap_datum(&datum.a).expect("a datum record").ord;
                (ord, index, (**datum).clone())
            })
            .collect();
        stored.sort_by_key(|(ord, ..)| *ord);
        let mut candidates = Vec::with_capacity(stored.len());
        for (_, index, head) in stored {
            let payload = record::unwrap_datum(&head.a).expect("a datum record").datum;
            let matched = cx
                .bind(&any(), &payload)
                .expect("any() binds every payload");
            let view_index = i32::try_from(index).expect("a small index");
            candidates.push(receive_candidate(data.clone(), ReceiveFire {
                head,
                matched,
                view_index,
            }));
        }
        Ok(candidates)
    }

    #[tokio::test]
    async fn space_engine_checks_params_and_queries_before_the_bump() {
        let ch = channels();
        // The queue takes no params and no query.
        let Fixture { space, env } = fixture().await;
        let unknown = ProduceOp {
            params: params(&[("prority", int(1))]),
            ..send(1)
        };
        assert_eq!(
            run(&env, SpaceOp::Produce(unknown)).await,
            Err(SpaceError::UnknownParam {
                key: "prority".to_string(),
                suggestion: None,
            })
        );
        let queried = ConsumeOp {
            query: query(&[]),
            ..receive("w", any())
        };
        assert_eq!(
            run(&env, SpaceOp::Consume(queried)).await,
            Err(SpaceError::QuerySpecUnsupported)
        );
        assert!(space.take_event_log().await.is_empty());
        assert!(counter(&space, ch.counter()).await.is_empty());
        assert_eq!(counter(&space, ch.space_counter()).await, vec![0]);
        produce(&env, send(1)).await;
        assert_eq!(counter(&space, ch.counter()).await, vec![1]);
        // A discipline with params checks the keys and then the values, before the bump.
        let Fixture { space, env } = slot_fixture().await;
        let cases = [
            (
                SpaceOp::Produce(ProduceOp {
                    params: params(&[("prority", int(1))]),
                    ..send(1)
                }),
                SpaceError::UnknownParam {
                    key: "prority".to_string(),
                    suggestion: Some("priority".to_string()),
                },
            ),
            (
                SpaceOp::Produce(ProduceOp {
                    params: params(&[("priority", string("high"))]),
                    ..send(1)
                }),
                SpaceError::InvalidParam {
                    key: "priority".to_string(),
                },
            ),
            (
                SpaceOp::Consume(ConsumeOp {
                    query: query(&[("level", int(1))]),
                    ..receive("w", any())
                }),
                SpaceError::UnknownParam {
                    key: "level".to_string(),
                    suggestion: None,
                },
            ),
            (
                SpaceOp::Consume(ConsumeOp {
                    query: query(&[("priority", int(-1))]),
                    ..receive("w", any())
                }),
                SpaceError::InvalidParam {
                    key: "priority".to_string(),
                },
            ),
        ];
        for (op, expected) in cases {
            assert_eq!(run_slot(&env, op).await, Err(expected));
        }
        assert!(space.take_event_log().await.is_empty());
        assert!(counter(&space, ch.counter()).await.is_empty());
        let accepted = ProduceOp {
            params: params(&[("priority", int(2))]),
            ..send(1)
        };
        run_slot(&env, SpaceOp::Produce(accepted))
            .await
            .expect("an accepted param commits");
        assert_eq!(counter(&space, ch.counter()).await, vec![1]);
    }

    #[tokio::test]
    async fn space_engine_plans_see_the_round_counter_and_the_operation() {
        let space = play().await;
        let env = env_over(space.clone(), &cost());
        let probe = GenericSpace::<HashMapOuter, Probe>::default();
        probe
            .prepare_create(&env, creation(config_of(HashMapOuter::NAME, Probe::NAME)))
            .await
            .expect("the creation stages")
            .commit()
            .await
            .expect("the creation commits");
        PROBED
            .lock()
            .expect("the probe log is not poisoned")
            .clear();
        for op in [
            SpaceOp::Produce(send(1)),
            SpaceOp::Consume(receive("w", any())),
            SpaceOp::Consume(receive("x", any())),
        ] {
            run_op(&probe, &env, op)
                .await
                .expect("the operation commits");
        }
        // Each round bumps the counter once, and each settle hook sees its operation.
        assert_eq!(
            PROBED
                .lock()
                .expect("the probe log is not poisoned")
                .clone(),
            vec![
                (Some(0), "before produce"),
                (Some(0), "after produce"),
                (Some(1), "before consume"),
                (Some(1), "after consume"),
                (Some(2), "before consume"),
                (Some(2), "after consume"),
            ]
        );
        // A plan of its own over a staged view has no bump.
        let Fixture { env, .. } = fixture().await;
        staged_plan(&env, |cx| {
            assert_eq!(cx.bumped(), None);
            Ok(())
        })
        .await
        .expect("an empty plan commits its anchor");
    }

    /// Added by decision 92, changed by ruling B9 (rule R6 of the replay design): a store or a
    /// park on a full side fails with `CellOccupied`, a failure at a position of the state. The
    /// transaction commits the operations that it staged before the failure, the anchor and the
    /// bump, and then fails. Replay follows those rows and meets the same failure. So the
    /// records, the waiters and the config record stay unchanged, and the counter moves by one.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_engine_positional_failure_commits_its_staged_rows() {
        let Fixture { space, env } = slot_fixture().await;
        let ch = channels();
        let config = space.get_data(ch.config()).await;
        let staged = [&ANCHOR[..], &BUMP[..]].concat();
        run_slot(&env, SpaceOp::Produce(send(1)))
            .await
            .expect("the first record stores");
        space.take_event_log().await;
        assert_eq!(
            run_slot(&env, SpaceOp::Produce(send(2))).await,
            Err(SpaceError::CellOccupied)
        );
        assert_eq!(labels(&space.take_event_log().await), owned(&staged));
        assert_eq!(records(&space).await, vec![(0, vec![int(1)], false)]);
        assert_eq!(counter(&space, ch.counter()).await, vec![2]);
        // The waiter side of another collection holds one waiter too.
        let other = string("other");
        let waiting = |name: &str| receive_on(&other, name, exactly(9));
        run_slot(&env, SpaceOp::Consume(waiting("w1")))
            .await
            .expect("the first waiter parks");
        space.take_event_log().await;
        assert_eq!(
            run_slot(&env, SpaceOp::Consume(waiting("w2"))).await,
            Err(SpaceError::CellOccupied)
        );
        // `name_of` names the counter of the default collection only, so the bump of the other
        // collection has the label `?`.
        let other_staged = [&ANCHOR[..], &["consume ?", "comm ?", "produce ?"]].concat();
        assert_eq!(labels(&space.take_event_log().await), owned(&other_staged));
        assert_eq!(waiters_on(&space, &other).await, vec![waiter(
            0, "w1", false, false
        )]);
        assert_eq!(counter(&space, channels_of(&other).counter()).await, vec![
            2
        ]);
        assert_eq!(space.get_data(ch.config()).await, config);
    }

    #[tokio::test]
    async fn space_engine_group_fire_lines_up_and_dispatches_its_prefix() {
        let Fixture { space, env } = fixture().await;
        for value in 1..=3 {
            produce(&env, send(value)).await;
        }
        space.take_event_log().await;
        // A group over `[D; 3]` that binds one result: the outcome dispatches the result of the
        // first candidate, and the fire removes all three records.
        let outcome = staged_plan(&env, |cx| {
            let data = cx.data_channel();
            let candidates = candidates_by_ord(cx)?;
            let width = candidates.len();
            cx.fire_receive_group(
                vec![data.clone(); width],
                vec![any(); width],
                wrapped("k"),
                false,
                BTreeSet::new(),
                candidates,
                1,
            )
        })
        .await
        .expect("the group fire commits");
        assert_eq!(fired(&outcome), vec![delivery("k", 1)]);
        assert!(records(&space).await.is_empty());
        assert_eq!(
            labels(&space.take_event_log().await),
            [&ANCHOR[..], &["consume D,D,D", "comm D,D,D"]].concat()
        );
        // A group that does not line up, or binds no result or too many, stages nothing.
        produce(&env, send(4)).await;
        space.take_event_log().await;
        let misaligned = |binds: usize, extra_channel: bool| {
            let env = &env;
            async move {
                staged_plan(env, |cx| {
                    let data = cx.data_channel();
                    let candidates = candidates_by_ord(cx)?;
                    let width = candidates.len() + usize::from(extra_channel);
                    cx.fire_receive_group(
                        vec![data.clone(); width],
                        vec![any(); candidates.len()],
                        wrapped("k"),
                        false,
                        BTreeSet::new(),
                        candidates,
                        binds,
                    )
                })
                .await
            }
        };
        let rejected = Err(SpaceError::Inconsistent(
            "a fire group does not line up its channels, patterns, candidates and binds",
        ));
        assert_eq!(misaligned(1, true).await, rejected);
        assert_eq!(misaligned(0, false).await, rejected);
        assert_eq!(misaligned(2, false).await, rejected);
        assert!(space.take_event_log().await.is_empty());
        assert_eq!(records(&space).await, vec![(3, vec![int(4)], false)]);
    }

    /// Added by decision 124 (plan v4 C7.9, ruling D-1): [`run_plan`] of a test plan of the
    /// operation `op` on the collection `ch` of the seq space `space`. The job of the plan is the
    /// job of `op`, and the plan opens its seq claims after CHECK-READY. `claim_own` claims the
    /// own collection at row 0. When `random_picks` holds, the discipline picks at random, so
    /// R-A may stage again (decision 102, U5). The prepared transaction commits.
    async fn seq_plan(
        env: &SpaceEnv,
        space: NativeSpace,
        ch: &CollectionChannels,
        op: SpaceOp,
        random_picks: bool,
        claim_own: impl FnOnce(&mut SeqClaims) -> Result<(), SpaceError>,
        mut stage: impl FnMut(&mut Cx<'_, '_>) -> Result<Option<SpaceReissue>, SpaceError>,
    ) -> Result<SpaceOutcome, SpaceError> {
        let config = SpaceConfig::new(space.sid, "hashmap", "queue", SpaceQualifier::Seq);
        let spec = PlanSpec {
            data: ch.data(),
            config: &config,
            declared: None,
            admission: Admission {
                theory: None,
                leases: Vec::new(),
            },
            random_picks,
            bounded: false,
            capture: None,
        };
        let txn = env.store.begin(ch.lock_keys()).await?;
        run_plan(env, txn, spec, op, claim_own, |cx, _| stage(cx))?
            .commit()
            .await
    }

    /// Stores the record `record` on the data channel of `ch` in one committed transaction
    /// outside the agent, with no anchor and no seq claim.
    async fn store_outside(env: &SpaceEnv, ch: &CollectionChannels, record: ListParWithRandom) {
        let mut txn = env
            .store
            .begin(std::slice::from_ref(ch.data()))
            .await
            .expect("a transaction");
        txn.produce(SpaceProduce {
            channel: ch.data().clone(),
            data: record,
            persist: false,
            outcome: ProduceOutcome::Store,
            own: false,
        })
        .expect("the record stages");
        txn.commit().await.expect("the record commits");
    }

    /// Added by decision 102 (U5): a store with the `seq` queue space `seq`, and two records on
    /// the collection of `channel()` in that space, stored outside the agent, so no job claimed a
    /// channel of the space. It returns the fixture and the channels of the collection.
    async fn seq_fixture(seq: NativeSpace) -> (Fixture, CollectionChannels) {
        let space = play().await;
        let env = env_over(space.clone(), &cost());
        let config = SpaceConfig::new(
            seq.sid,
            HashMapOuter::NAME,
            QueueDiscipline::NAME,
            SpaceQualifier::Seq,
        )
        .to_par();
        create(&env, SpaceCreation {
            space: seq,
            ..creation(config)
        })
        .await;
        let ch = CollectionChannels::new(&HashMapOuter, seq, &key_of(&channel()));
        for (ord, value) in [(0, 1), (1, 2)] {
            store_outside(&env, &ch, record::wrap_datum(ord, &send(value).data)).await;
        }
        space.take_event_log().await;
        (Fixture { space, env }, ch)
    }

    /// Added by decision 124 (plan v4 C7.9, ruling D-1): `fire_receive` and a one-channel
    /// `fire_receive_group` with one bind stage the same rows, the same claims and the same
    /// anchor, because both stage through one group step. The collection is on a `seq` space, so
    /// the fire claims its channel, and a later job meets the stored claim.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn fire_receive_stages_as_the_group_step() {
        let space = NativeSpace {
            sid: SPACE.sid,
            durability: Durability::Ephemeral,
        };
        let ch = CollectionChannels::new(&HashMapOuter, space, &key_of(&channel()));
        let op = ConsumeOp {
            space,
            ..receive("k", any())
        };
        let job = SpaceJob::of(&SpaceOp::Consume(op.clone()));
        let mut runs = Vec::with_capacity(2);
        for group in [false, true] {
            let store = play().await;
            let env = env_over(store.clone(), &cost());
            let config = SpaceConfig::new(
                space.sid,
                HashMapOuter::NAME,
                QueueDiscipline::NAME,
                SpaceQualifier::Seq,
            )
            .to_par();
            create(&env, SpaceCreation {
                space,
                ..creation(config)
            })
            .await;
            store_outside(&env, &ch, record_of(&job, 1)).await;
            store.take_event_log().await;
            let mut staged = Vec::<Staged>::new();
            let consume = SpaceOp::Consume(op.clone());
            let outcome = seq_plan(
                &env,
                space,
                &ch,
                consume,
                false,
                |_| Ok(()),
                |cx| {
                    let head = cx
                        .data()?
                        .first()
                        .map(|record| (**record).clone())
                        .expect("the stored record");
                    let payload = record::unwrap_datum(&head.a).expect("a datum record").datum;
                    let matched = cx.bind(&any(), &payload).expect("any() binds");
                    let fire = ReceiveFire {
                        head,
                        matched,
                        view_index: 0,
                    };
                    match group {
                        false => cx.fire_receive(&op, fire, wrapped("k"), BTreeSet::new())?,
                        true => {
                            let data = cx.data_channel();
                            let channels = cx.channel_list(data);
                            let patterns = cx.pattern_list(&op.pattern);
                            let mut candidates = Vec::<ParCandidate>::with_capacity(1);
                            candidates.push(receive_candidate(data.clone(), fire));
                            cx.fire_receive_group(
                                channels,
                                patterns,
                                wrapped("k"),
                                op.persistent,
                                BTreeSet::new(),
                                candidates,
                                1,
                            )?
                        }
                    }
                    staged = cx.plan.staged.clone();
                    Ok(None)
                },
            )
            .await
            .expect("the fire commits");
            let mut later =
                SeqClaims::open(&env.volatile, space, SpaceQualifier::Seq, false, b"later")
                    .expect("a seq job opens its claims")
                    .expect("a program job on a seq space claims");
            let claimed = later.claim(ch.data(), ClaimRole::Data);
            let log = labels(&store.take_event_log().await);
            runs.push((staged, fired(&outcome), log, claimed));
        }
        assert_eq!(runs[0], runs[1], "the rows, the claims and the anchor");
    }

    #[tokio::test]
    async fn space_engine_retire_and_lift_fire_without_dispatch() {
        let Fixture { space, env } = fixture().await;
        produce(&env, send(1)).await;
        produce(&env, send(2)).await;
        space.take_event_log().await;
        for (round, value) in [(0, 1), (1, 2)] {
            let outcome = staged_plan(&env, |cx| {
                let data = cx.data_channel();
                let candidates = candidates_by_ord(cx)?;
                let first = candidates.into_iter().take(1).collect();
                match round {
                    0 => cx.retire(vec![data.clone()], vec![any()], wrapped("retire"), first),
                    _ => cx.lift(vec![data.clone()], vec![any()], wrapped("lift"), first),
                }
            })
            .await
            .expect("the internal fire commits");
            assert!(outcome.fires.is_empty(), "{value}");
            // Added by decision 124 (plan v2 C7.5, rule CR-21): the COMM of a `K_lift` fire peeks
            // its channel, so the lift round gives "comm D peek".
            let comm = match round {
                0 => "comm D",
                _ => "comm D peek",
            };
            assert_eq!(
                labels(&space.take_event_log().await),
                [&ANCHOR[..], &["consume D", comm]].concat()
            );
        }
        assert!(records(&space).await.is_empty());
        // An internal fire with no candidate, or one that does not line up, stages nothing.
        let rejected = Err(SpaceError::Inconsistent(
            "an internal fire does not line up its channels, patterns and candidates",
        ));
        assert_eq!(
            staged_plan(&env, |cx| cx.retire(
                Vec::new(),
                Vec::new(),
                wrapped("r"),
                Vec::new()
            ))
            .await,
            rejected
        );
        produce(&env, send(3)).await;
        space.take_event_log().await;
        assert_eq!(
            staged_plan(&env, |cx| {
                let candidates = candidates_by_ord(cx)?;
                cx.lift(Vec::new(), vec![any()], wrapped("l"), candidates)
            })
            .await,
            rejected
        );
        assert!(space.take_event_log().await.is_empty());
    }

    /// Added by decision 124 (plan v2 C7.5, rule CR-21): the COMM of a `K_lift` fire peeks its
    /// one channel, channel 0.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn lift_comm_peeks_its_channel() {
        let Fixture { space, env } = fixture().await;
        produce(&env, send(1)).await;
        space.take_event_log().await;
        staged_plan(&env, |cx| {
            let data = cx.data_channel();
            let candidates = candidates_by_ord(cx)?;
            cx.lift(vec![data.clone()], vec![any()], wrapped("lift"), candidates)
        })
        .await
        .expect("the lift commits");
        let log = space.take_event_log().await;
        let [.., Event::Comm(comm)] = log.as_slice() else {
            panic!("the lift fires last: {log:?}");
        };
        assert_eq!(comm.peeks, BTreeSet::from([0]));
    }

    #[test]
    fn space_engine_outcome_dispatches_the_prefix_of_a_group_fire() {
        let result = |value: i64| RSpaceResult {
            channel: int(1),
            matched_datum: ListParWithRandom {
                pars: vec![int(value)],
                ..ListParWithRandom::default()
            },
            removed_datum: ListParWithRandom::default().into(),
            persistent: false,
        };
        let fired_with =
            |results: Vec<RSpaceResult<Par, ListParWithRandom>>| SpaceOpReceipt::Fired {
                comm: COMM {
                    consume: Consume::create(&vec![int(1)], &vec![any()], &named("k", None), false),
                    produces: Vec::new(),
                    peeks: BTreeSet::new(),
                    times_repeated: BTreeMap::new(),
                },
                continuation: ContResult {
                    continuation: wrapped("k").into(),
                    persistent: false,
                    channels: vec![int(1); results.len()],
                    patterns: vec![any(); results.len()],
                    peek: false,
                },
                results,
                produce: None,
            };
        let three = || vec![result(1), result(2), result(3)];
        let receipt = |ops| ParSpaceReceipt { ops };
        let dispatched = outcome(
            receipt(vec![fired_with(three())]),
            vec![Staged::FirePrefix],
            vec![1],
            None,
        )
        .expect("a prefix fire");
        assert_eq!(fired(&dispatched), vec![delivery("k", 1)]);
        let all = outcome(
            receipt(vec![fired_with(three())]),
            vec![Staged::Fire],
            Vec::new(),
            None,
        )
        .expect("a fire");
        assert_eq!(fired(&all), vec![("k".to_string(), vec![
            int(1),
            int(2),
            int(3)
        ])]);
        for kind in [Staged::Retire, Staged::Lift] {
            let internal = outcome(
                receipt(vec![fired_with(three())]),
                vec![kind],
                Vec::new(),
                None,
            )
            .expect("an internal fire");
            assert!(internal.fires.is_empty());
        }
        let cases = [
            (
                vec![Staged::FirePrefix],
                Vec::new(),
                "a prefix fire has no dispatched count",
            ),
            (
                vec![Staged::FirePrefix],
                vec![4],
                "a fire dispatches more results than its receipt holds",
            ),
            (
                vec![Staged::Fire],
                vec![1],
                "a dispatched count has no prefix fire",
            ),
        ];
        for (staged, prefixes, message) in cases {
            assert_eq!(
                outcome(receipt(vec![fired_with(three())]), staged, prefixes, None),
                Err(SpaceError::Inconsistent(message))
            );
        }
    }

    // ── The primitives of the join engine (P5c) ─────────────────────────────────────────────

    fn join_slot(bind: usize) -> record::JoinSlot {
        record::JoinSlot {
            ord: 0,
            bind,
            policy: record::WaiterPolicy::None,
        }
    }

    #[test]
    fn space_engine_join_fire_outcome_restores_bind_order() {
        let result = |value: i64| RSpaceResult {
            channel: int(value),
            matched_datum: ListParWithRandom {
                pars: vec![int(value)],
                ..ListParWithRandom::default()
            },
            removed_datum: ListParWithRandom::default().into(),
            persistent: false,
        };
        let fired_with =
            |continuation: TaggedContinuation,
             results: Vec<RSpaceResult<Par, ListParWithRandom>>| {
                SpaceOpReceipt::Fired {
                    comm: COMM {
                        consume: Consume::create(
                            &vec![int(1); results.len()],
                            &vec![any(); results.len()],
                            &named("k", None),
                            false,
                        ),
                        produces: Vec::new(),
                        peeks: BTreeSet::new(),
                        times_repeated: BTreeMap::new(),
                    },
                    continuation: ContResult {
                        continuation: continuation.into(),
                        persistent: false,
                        channels: vec![int(1); results.len()],
                        patterns: vec![any(); results.len()],
                        peek: false,
                    },
                    results,
                    produce: None,
                }
            };
        let receipt = |ops| ParSpaceReceipt { ops };
        // The receipt lists the results in group order, and slot i names the bind of result i:
        // result 10 belongs to bind 2, result 20 to bind 0 and result 30 to bind 1.
        let join = record::wrap_join_continuation(
            &[join_slot(2), join_slot(0), join_slot(1)],
            &named("k", None),
        )
        .expect("a join record");
        let three = || vec![result(10), result(20), result(30)];
        let dispatched = outcome(
            receipt(vec![fired_with(join.clone(), three())]),
            vec![Staged::JoinFire],
            Vec::new(),
            None,
        )
        .expect("a join fire");
        assert_eq!(dispatched.fires.len(), 1);
        assert_eq!(dispatched.fires[0].continuation, named("k", None));
        assert_eq!(fired(&dispatched), vec![("k".to_string(), vec![
            int(20),
            int(30),
            int(10)
        ])]);
        // A join fire decodes a record of version 2 only, and a fire a record of version 1 only.
        let malformed = Err(SpaceError::Inconsistent("a malformed continuation record"));
        assert_eq!(
            outcome(
                receipt(vec![fired_with(wrapped("k"), three())]),
                vec![Staged::JoinFire],
                Vec::new(),
                None,
            ),
            malformed
        );
        assert_eq!(
            outcome(
                receipt(vec![fired_with(join.clone(), three())]),
                vec![Staged::Fire],
                Vec::new(),
                None,
            ),
            malformed
        );
        // A receipt with another number of results than the record has slots is Inconsistent.
        assert_eq!(
            outcome(
                receipt(vec![fired_with(join, vec![result(1), result(2)])]),
                vec![Staged::JoinFire],
                Vec::new(),
                None,
            ),
            Err(SpaceError::Inconsistent(
                "a join fire has not one result for each slot"
            ))
        );
    }

    /// The data channels of the collections `a` and `b` in canonical group order (FR-1'), and the
    /// bind index of each group position, for a receive that binds `a` first and `b` second.
    fn join_group() -> (Vec<Par>, Vec<usize>) {
        let a = channels_of(&string("a")).data().clone();
        let b = channels_of(&string("b")).data().clone();
        match stable_hash_provider::hash(&a) <= stable_hash_provider::hash(&b) {
            true => (vec![a, b], vec![0, 1]),
            false => (vec![b, a], vec![1, 0]),
        }
    }

    /// The join waiter `name` of the receive `for (x <- a & y <- b)`, with a record of version 2.
    fn join_waiter(name: &str, binds: &[usize]) -> TaggedContinuation {
        let slots: Vec<record::JoinSlot> = binds.iter().map(|&bind| join_slot(bind)).collect();
        record::wrap_join_continuation(&slots, &named(name, None)).expect("a join record")
    }

    /// Stages `stage` in a plan of its own with the lock keys `keys`, whose own collection is
    /// the collection of the first data channel of `keys`, and commits it. Changed by decision
    /// 92: the plan also locks `C(sid)` and `S(sid)` when `keys` does not hold them, as
    /// `begin_join` does, because the anchor of the plan consumes `C(sid)`. The plan declares no
    /// own first operation, so it stages its anchor first, as [`run_plan`] does (rule R0).
    async fn staged_group_plan(
        env: &SpaceEnv,
        keys: &[Par],
        stage: impl FnOnce(&mut Cx<'_, '_>) -> Result<(), SpaceError>,
    ) -> Result<SpaceOutcome, SpaceError> {
        let ch = channels();
        let mut lock_keys = Vec::with_capacity(keys.len() + 2);
        for key in [ch.config(), ch.space_counter()] {
            match keys.contains(key) {
                true => {}
                false => lock_keys.push(key.clone()),
            }
        }
        lock_keys.extend_from_slice(keys);
        let mut txn = env.store.begin(&lock_keys).await?;
        let matcher = SpaceMatcher::new(env);
        let config = SpaceConfig::new(SPACE.sid, "hashmap", "queue", SpaceQualifier::Default);
        // Added by decision 92: the job of the plan, as in `staged_plan_with`.
        let job = plan_job();
        let mut plan = Plan {
            data: &keys[0],
            config: &config,
            matcher: &matcher,
            staged: Vec::with_capacity(MAX_STAGED),
            classes: Vec::with_capacity(MAX_STAGED),
            prefixes: Vec::new(),
            bumped: None,
            rounds: FireRounds::new(),
            capture: None,
            seq: None,
            theory: None,
            leases: Vec::new(),
            job: &job,
            declared: None,
            first_class: RowClass::Host,
            element_classes: BTreeMap::new(),
            excluded: Vec::new(),
            // Added by decision 102 (plan v4 C4.2).
            picked: false,
            order: PickMode::Random,
        };
        stage_anchor(&mut txn, &mut plan)?;
        stage(&mut Cx {
            txn: &mut txn,
            plan: &mut plan,
        })?;
        let Plan {
            staged, prefixes, ..
        } = plan;
        Prepared::new(txn, move |receipt| outcome(receipt, staged, prefixes, None))
            .commit()
            .await
    }

    /// The datum record of the payload `value` with the order 0, as a send on `channel` carries
    /// it.
    fn record_on(channel: &Par, value: i64) -> ListParWithRandom {
        record::wrap_datum(0, &send_on(channel, value, false).data)
    }

    #[tokio::test]
    async fn space_engine_join_group_fires_line_up_and_dispatch_in_bind_order() {
        let Fixture { space, env } = fixture().await;
        let (group, binds) = join_group();
        let a = channels_of(&string("a")).data().clone();
        let b = channels_of(&string("b")).data().clone();
        // Park the join waiter `k` on the group, and store 2 on b.
        staged_group_plan(&env, &group, |cx| {
            cx.park_on(
                group.clone(),
                vec![any(), any()],
                join_waiter("k", &binds),
                false,
                BTreeSet::new(),
            )?;
            let record = record_on(&b, 2);
            cx.store_on(&b, record, false, Issuer::Plan)
        })
        .await
        .expect("the park and the store commit");
        // The produce of 1 on a fires the waiter with the incoming datum and the stored record.
        let outcome = staged_group_plan(&env, &group, |cx| {
            let waiter = (*cx.group_waiters(&group)?[0]).clone();
            let stored = (*cx.data_on(&b)?[0]).clone();
            let incoming = record_on(&a, 1);
            let source = Produce::create(&a, &incoming, false);
            let payload = |record: &ListParWithRandom| {
                record::unwrap_datum(record).expect("a datum record").datum
            };
            let incoming_match = cx.bind(&any(), &payload(&incoming)).expect("any() binds");
            let stored_match = cx.bind(&any(), &payload(&stored.a)).expect("any() binds");
            let candidates = group
                .iter()
                .map(|channel| match *channel == a {
                    true => incoming_candidate(
                        a.clone(),
                        source.clone(),
                        incoming.clone(),
                        false,
                        incoming_match.clone(),
                    ),
                    false => receive_candidate(b.clone(), ReceiveFire {
                        head: stored.clone(),
                        matched: stored_match.clone(),
                        view_index: 0,
                    }),
                })
                .collect();
            cx.fire_offer_group(
                &a,
                incoming,
                false,
                waiter,
                group.clone(),
                candidates,
                Issuer::Plan,
                Offered::InFlight,
            )
        })
        .await
        .expect("the group fire commits");
        // The body sees the value of a first and the value of b second, whatever the group order.
        assert_eq!(fired(&outcome), vec![("k".to_string(), vec![
            int(1),
            int(2)
        ])]);
        assert!(space.get_data(&b).await.is_empty());
        assert!(space
            .get_waiting_continuations(group.clone())
            .await
            .is_empty());
        assert!(space.get_joins(a.clone()).await.is_empty());
        // The consume side: store 3 on a and 4 on b, then fire a new join waiter over both.
        staged_group_plan(&env, &group, |cx| {
            for (channel, value) in [(&a, 3), (&b, 4)] {
                let record = record_on(channel, value);
                cx.store_on(channel, record, false, Issuer::Plan)?;
            }
            Ok(())
        })
        .await
        .expect("the stores commit");
        let outcome = staged_group_plan(&env, &group, |cx| {
            let mut candidates = Vec::new();
            for channel in &group {
                let stored = (*cx.data_on(channel)?[0]).clone();
                let payload = record::unwrap_datum(&stored.a)
                    .expect("a datum record")
                    .datum;
                let matched = cx.bind(&any(), &payload).expect("any() binds");
                candidates.push(receive_candidate(channel.clone(), ReceiveFire {
                    head: stored,
                    matched,
                    view_index: 0,
                }));
            }
            cx.fire_join(
                group.clone(),
                vec![any(), any()],
                join_waiter("j", &binds),
                false,
                BTreeSet::new(),
                candidates,
            )
        })
        .await
        .expect("the join fire commits");
        assert_eq!(fired(&outcome), vec![("j".to_string(), vec![
            int(3),
            int(4)
        ])]);
        assert!(space.get_data(&a).await.is_empty());
        // A group fire that does not line up stages nothing.
        space.take_event_log().await;
        let misaligned = staged_group_plan(&env, &group, |cx| {
            cx.fire_join(
                vec![a.clone()],
                vec![any()],
                join_waiter("x", &binds),
                false,
                BTreeSet::new(),
                Vec::new(),
            )
        })
        .await;
        assert_eq!(
            misaligned,
            Err(SpaceError::Inconsistent(
                "a join fire does not line up its channels, patterns and candidates"
            ))
        );
        let misaligned = staged_group_plan(&env, &group, |cx| {
            let patterns = vec![any(), any()];
            let continuation = join_waiter("x", &binds);
            let waiter = ParWaiter {
                pattern_sizes: patterns
                    .iter()
                    .map(|pattern| Matcher.pattern_size(pattern))
                    .collect(),
                guard_size: Matcher.guard_size(&continuation),
                patterns,
                continuation,
                persist: false,
                peeks: BTreeSet::new(),
                source: Consume::create(&group, &vec![any(), any()], &named("x", None), false),
            };
            let incoming = record_on(&a, 5);
            cx.fire_offer_group(
                &a,
                incoming,
                false,
                waiter,
                group.clone(),
                Vec::new(),
                Issuer::Plan,
                Offered::InFlight,
            )
        })
        .await;
        assert_eq!(
            misaligned,
            Err(SpaceError::Inconsistent(
                "a group fire does not line up its channels and candidates"
            ))
        );
        assert!(space.take_event_log().await.is_empty());
    }

    #[tokio::test]
    async fn space_engine_bump_on_stages_the_bump_of_the_collection() {
        let Fixture { space, env } = fixture().await;
        let ch = channels();
        let random = Blake2b512Random::create_from_bytes(b"touch");
        // Two bumps of the queue collection in one plan: the first opens the counter, the second
        // steps it, as the bumps of two operations do.
        staged_group_plan(&env, ch.lock_keys(), |cx| {
            assert_eq!(cx.bump_on(ch.counters(), &random)?, 0);
            assert_eq!(cx.bump_on(ch.counters(), &random.split_byte(1))?, 1);
            Ok(())
        })
        .await
        .expect("the bumps commit");
        assert_eq!(labels(&space.take_event_log().await), vec![
            "consume C",
            "comm C",
            "consume S",
            "comm S",
            "produce S",
            "produce K",
            "consume K",
            "comm K",
            "produce K"
        ]);
        assert_eq!(counter(&space, ch.counter()).await, vec![2]);
        assert_eq!(counter(&space, ch.space_counter()).await, vec![1]);
        // A produce on the collection now takes the next order.
        produce(&env, send(7)).await;
        assert_eq!(records(&space).await, vec![(2, vec![int(7)], false)]);
    }

    #[test]
    fn space_engine_join_peek_set_covers_every_bind() {
        assert_eq!(peek_set_all(3), Ok(BTreeSet::from([0, 1, 2])));
        assert_eq!(peek_set_all(0), Ok(BTreeSet::new()));
        assert_eq!(peek_set_all(1), Ok(peek_set(true)));
    }

    #[test]
    fn space_engine_operation_ord_without_a_counter_is_zero() {
        assert_eq!(operation_ord(None, None), Ok(0));
        assert_eq!(operation_ord(Some(0), None), Ok(0));
        assert_eq!(
            operation_ord(Some(3), None),
            Err(SpaceError::Inconsistent(
                "a re-issued order of a collection without a counter is not 0"
            ))
        );
        assert_eq!(operation_ord(None, Some(5)), Ok(5));
        assert_eq!(operation_ord(Some(2), Some(5)), Ok(2));
        assert_eq!(
            operation_ord(Some(5), Some(5)),
            Err(SpaceError::Inconsistent(
                "a re-issued order is not an order of the counter"
            ))
        );
    }

    #[tokio::test]
    async fn space_engine_allocation_without_an_allocator_is_baseline() {
        let Fixture { space, env } = fixture().await;
        let queue = Queue::default();
        for agent in [&queue as &dyn SpaceAgent, &FamilyAgent] {
            match agent.allocate(&env, alloc_op(2)).await {
                Ok(Allocation::Baseline) => {}
                Ok(Allocation::Indices(_)) => panic!("a HashMap space has no allocator"),
                Err(error) => panic!("the allocation fails: {error}"),
            }
            assert!(space.take_event_log().await.is_empty());
        }
        let allocator = namespace::gprivate(namespace::allocator_channel(SPACE));
        assert!(space.get_data(&allocator).await.is_empty());
        // A space without a config is a dangling handle.
        let empty = play().await;
        let env = env_over(empty.clone(), &cost());
        for agent in [&queue as &dyn SpaceAgent, &FamilyAgent] {
            assert!(matches!(
                agent.allocate(&env, alloc_op(1)).await,
                Err(SpaceError::DanglingHandle { space }) if space == SPACE.sid
            ));
        }
        assert!(empty.take_event_log().await.is_empty());
    }

    #[tokio::test]
    async fn space_engine_allocator_store_creates_and_allocates_its_names() {
        let space = play().await;
        let env = env_over(space.clone(), &cost());
        let agent = GenericSpace::<Counted, QueueDiscipline>::default();
        agent
            .prepare_create(
                &env,
                creation(config_of(Counted::NAME, QueueDiscipline::NAME)),
            )
            .await
            .expect("the creation stages")
            .commit()
            .await
            .expect("the creation commits");
        let allocator = namespace::gprivate(namespace::allocator_channel(SPACE));
        let created = space.take_event_log().await;
        assert_eq!(
            created.len(),
            4,
            "the config, the counter, the allocator and the handle"
        );
        assert_eq!(counter(&space, &allocator).await, vec![0]);
        for (count, expected) in [(3, vec![0, 1, 2]), (2, vec![3, 4])] {
            let indices = match agent
                .allocate(&env, alloc_op(count))
                .await
                .expect("the allocation stages")
            {
                Allocation::Indices(prepared) => {
                    prepared.commit().await.expect("the allocation commits")
                }
                Allocation::Baseline => panic!("the store has an allocator"),
            };
            assert_eq!(indices, Allocated::Names(expected));
            assert_eq!(
                space.take_event_log().await.len(),
                5,
                "the anchor (rule R0), the take of the allocator and the put of its next value"
            );
        }
        assert_eq!(counter(&space, &allocator).await, vec![5]);
    }

    #[tokio::test]
    async fn space_engine_family_agent_runs_a_queue_as_its_own_agent_does() {
        let script = || {
            vec![
                SpaceOp::Produce(send(1)),
                SpaceOp::Consume(peek("p")),
                SpaceOp::Consume(receive("w", any())),
                SpaceOp::Consume(receive("x", exactly(2))),
                SpaceOp::Produce(send(2)),
                SpaceOp::Produce(send_forever(3)),
            ]
        };
        let queue = Queue::default();
        let mut runs = Vec::new();
        for agent in [&queue as &dyn SpaceAgent, &FamilyAgent] {
            let space = play().await;
            let env = env_over(space.clone(), &cost());
            agent
                .prepare_create(&env, creation(config()))
                .await
                .expect("the creation stages")
                .commit()
                .await
                .expect("the creation commits");
            let mut fires = Vec::new();
            for op in script() {
                let outcome = run_op(agent, &env, op)
                    .await
                    .expect("the operation commits");
                fires.push(fired(&outcome));
            }
            runs.push((
                fires,
                labels(&space.take_event_log().await),
                records(&space).await,
                waiters(&space).await,
            ));
        }
        assert_eq!(runs[0], runs[1]);
    }

    /// HS-2 to HS-5 through the family agent (P7 step 3). A send with a payload fails with
    /// `PayloadNotEmpty`, and a receive with a pattern fails with `PatternNotEmpty`. Both fail
    /// before any staging: the store logs no event and holds no record and no waiter. Units then
    /// follow the discipline of the family: the queue takes its oldest unit and the stack its
    /// newest, by the `ord` of the envelopes, the bag counts its units, the set retires every
    /// equal unit at once, and the cell holds one. The factory gives every HashSet space the
    /// qualifier `seq`. The store rules do not depend on the qualifier, so this test uses a
    /// durable config and needs no operation order.
    #[tokio::test]
    async fn space_engine_hashset_families_take_units_only() {
        fn unit(n: i64) -> ProduceOp {
            let sent = send(n);
            ProduceOp {
                data: ListParWithRandom {
                    pars: Vec::new(),
                    ..sent.data.clone()
                },
                ..sent
            }
        }
        fn take(name: &str) -> ConsumeOp {
            receive(name, BindPattern {
                patterns: Vec::new(),
                remainder: None,
                free_count: 0,
            })
        }
        async fn hashset(inner: SpaceInner) -> Fixture {
            let space = play().await;
            let env = env_over(space.clone(), &cost());
            let family = SpaceFactoryUrn {
                outer: SpaceOuter::HashSet,
                inner,
            };
            FamilyAgent
                .prepare_create(&env, SpaceCreation {
                    family,
                    ..creation(config_of("hashset", inner.as_str()))
                })
                .await
                .expect("the creation stages")
                .commit()
                .await
                .expect("the creation commits");
            space.take_event_log().await;
            Fixture { space, env }
        }
        let ords = |records: Vec<(i64, Vec<Par>, bool)>| -> Vec<i64> {
            assert!(
                records.iter().all(|(_, payload, _)| payload.is_empty()),
                "{records:?}"
            );
            records.into_iter().map(|(ord, _, _)| ord).collect()
        };
        for inner in [
            SpaceInner::Bag,
            SpaceInner::Queue,
            SpaceInner::Stack,
            SpaceInner::Set,
            SpaceInner::Cell,
            SpaceInner::PriorityQueue,
        ] {
            let Fixture { space, env } = hashset(inner).await;
            assert_eq!(
                run_op(&FamilyAgent, &env, SpaceOp::Produce(send(1))).await,
                Err(SpaceError::PayloadNotEmpty),
                "{inner:?}"
            );
            for pattern in [any(), exactly(1)] {
                assert_eq!(
                    run_op(&FamilyAgent, &env, SpaceOp::Consume(receive("w", pattern))).await,
                    Err(SpaceError::PatternNotEmpty),
                    "{inner:?}"
                );
            }
            assert!(space.take_event_log().await.is_empty(), "{inner:?}");
            assert!(records(&space).await.is_empty(), "{inner:?}");
            assert!(waiters_on(&space, &channel()).await.is_empty(), "{inner:?}");
            // A unit receive on an empty collection waits, and a unit send fires it.
            let parked = run_op(&FamilyAgent, &env, SpaceOp::Consume(take("t")))
                .await
                .expect("a unit receive parks");
            assert!(parked.fires.is_empty(), "{inner:?}");
            assert_eq!(waiters_on(&space, &channel()).await.len(), 1, "{inner:?}");
            let fired = run_op(&FamilyAgent, &env, SpaceOp::Produce(unit(1)))
                .await
                .expect("a unit send fires the waiter");
            assert_eq!(fired.fires.len(), 1, "{inner:?}");
            assert!(records(&space).await.is_empty(), "{inner:?}");
            assert!(waiters_on(&space, &channel()).await.is_empty(), "{inner:?}");
        }
        // The queue takes its oldest unit, and the stack its newest.
        for (inner, taken) in [(SpaceInner::Queue, 0), (SpaceInner::Stack, 2)] {
            let Fixture { space, env } = hashset(inner).await;
            for n in 0..3 {
                run_op(&FamilyAgent, &env, SpaceOp::Produce(unit(n)))
                    .await
                    .expect("a unit send stores");
            }
            let stored = ords(records(&space).await);
            assert_eq!(stored.len(), 3, "{inner:?}");
            let fired = run_op(&FamilyAgent, &env, SpaceOp::Consume(take("t")))
                .await
                .expect("a unit receive fires");
            assert_eq!(fired.fires.len(), 1, "{inner:?}");
            let mut rest = stored.clone();
            rest.remove(taken);
            assert_eq!(ords(records(&space).await), rest, "{inner:?}");
        }
        // The bag counts its units, and the set keeps one unit class: one receive retires both
        // equal units.
        for (inner, left) in [(SpaceInner::Bag, 1), (SpaceInner::Set, 0)] {
            let Fixture { space, env } = hashset(inner).await;
            for n in 0..2 {
                run_op(&FamilyAgent, &env, SpaceOp::Produce(unit(n)))
                    .await
                    .expect("a unit send stores");
            }
            run_op(&FamilyAgent, &env, SpaceOp::Consume(take("t")))
                .await
                .expect("a unit receive fires");
            assert_eq!(records(&space).await.len(), left, "{inner:?}");
        }
        // The cell holds one unit.
        let Fixture { space, env } = hashset(SpaceInner::Cell).await;
        run_op(&FamilyAgent, &env, SpaceOp::Produce(unit(0)))
            .await
            .expect("the first unit stores");
        space.take_event_log().await;
        assert_eq!(
            run_op(&FamilyAgent, &env, SpaceOp::Produce(unit(1))).await,
            Err(SpaceError::CellOccupied)
        );
        assert_eq!(records(&space).await.len(), 1);
    }

    #[tokio::test]
    async fn space_engine_family_agent_rejects_a_family_that_is_not_wired() {
        let random = Blake2b512Random::create_from_bytes(b"config");
        // The config names no family, so no arm is ever wired for it.
        let unknown = config_of("hashmap", "deque");
        let unavailable = SpaceError::FamilyUnavailable {
            outer: "hashmap".to_string(),
            inner: "deque".to_string(),
        };
        let space = play().await;
        let env = env_over(space.clone(), &cost());
        install(&env, vec![record::config_record(
            unknown.clone(),
            &random,
            None,
        )])
        .await;
        space.take_event_log().await;
        for op in [
            SpaceOp::Produce(send(1)),
            SpaceOp::Consume(receive("w", any())),
        ] {
            assert_eq!(
                run_op(&FamilyAgent, &env, op).await,
                Err(unavailable.clone())
            );
        }
        assert!(matches!(
            FamilyAgent.allocate(&env, alloc_op(1)).await,
            Err(error) if error == unavailable
        ));
        assert!(space.take_event_log().await.is_empty());
        // A creation goes to the agent of the family of its factory, which checks the config.
        let fresh = play().await;
        let env = env_over(fresh.clone(), &cost());
        let unwired_factory = SpaceCreation {
            family: SpaceFactoryUrn {
                outer: SpaceOuter::HashSet,
                inner: SpaceInner::VectorDb,
            },
            ..creation(config())
        };
        assert_eq!(
            FamilyAgent
                .prepare_create(&env, unwired_factory)
                .await
                .err(),
            Some(SpaceError::FamilyUnavailable {
                outer: "hashset".to_string(),
                inner: "vectordb".to_string(),
            })
        );
        let mislabeled = SpaceCreation {
            family: SpaceFactoryUrn::HASHMAP_QUEUE,
            ..creation(unknown)
        };
        assert_eq!(
            FamilyAgent.prepare_create(&env, mislabeled).await.err(),
            Some(unavailable)
        );
        assert!(fresh.take_event_log().await.is_empty());
    }

    // ── The bound of a side (P6, design v3 4.0) ──────────────────────────────────────────────

    #[test]
    fn space_side_bound_defaults_to_the_capacity_of_the_discipline() {
        use crate::rust::interpreter::spaces::disciplines::bag::BagDiscipline;
        use crate::rust::interpreter::spaces::disciplines::cell::CellDiscipline;

        let config = SpaceConfig::new(SPACE.sid, "hashmap", "cell", SpaceQualifier::Default);
        // A cell holds one record and one waiter (F15), and its excess is `CellOccupied`.
        for side in [Side::Data, Side::Waiters] {
            assert_eq!(
                CellDiscipline.bound(&config, side),
                Ok(Some(SideBound::Cell(1)))
            );
            assert_eq!(BagDiscipline.bound(&config, side), Ok(None));
            assert_eq!(QueueDiscipline.bound(&config, side), Ok(None));
        }
        assert_eq!(SideBound::Cell(1).limit(), 1);
        assert_eq!(SideBound::Cell(1).full(), SpaceError::CellOccupied);
        // The record bound of a VectorDB space fails with its own code (P6).
        assert_eq!(SideBound::Records(7).limit(), 7);
        assert_eq!(SideBound::Records(7).full(), SpaceError::CapacityExceeded);
    }

    // ── The theory seam (P7, TH-5, TH-6, TH-8) ───────────────────────────────────────────────

    fn theory_config(identity: Option<TheoryIdentity>) -> SpaceConfig {
        SpaceConfig {
            theory: identity,
            ..SpaceConfig::new(
                SPACE.sid,
                HashMapOuter::NAME,
                QueueDiscipline::NAME,
                SpaceQualifier::Default,
            )
        }
    }

    fn send_values(values: Vec<Par>) -> SpaceOp {
        SpaceOp::Produce(ProduceOp {
            data: ListParWithRandom {
                pars: values,
                ..send(0).data
            },
            ..send(0)
        })
    }

    /// TH-5: the admission of a send checks its values in order. The first value that is not
    /// `Proven` stops it with its index. A theory whose work limit is zero cannot decide a value.
    /// A receive and a space without a theory admit nothing.
    #[test]
    fn theory_admission_checks_each_value_in_order() {
        let nat = theory_config(Some(TheoryIdentity::builtin("Nat")));
        let admission = Admission::of(&nat, &send_values(vec![int(0), int(1), int(2)]))
            .expect("Nat admits three naturals");
        assert!(admission.theory.is_some());
        assert!(admission.leases.is_empty(), "a builtin gives no lease");

        assert_eq!(
            Admission::of(&nat, &send_values(vec![int(0), int(-1), int(2)])).err(),
            Some(SpaceError::TheoryRefuted {
                theory: "Nat".to_string(),
                index: 1,
            })
        );

        let starved = theory_config(Some(TheoryIdentity {
            limit_profile: TheoryUsage::new(0, 0),
            ..TheoryIdentity::builtin("Nat")
        }));
        assert_eq!(
            Admission::of(&starved, &send_values(vec![int(0)])).err(),
            Some(SpaceError::TheoryUndetermined {
                theory: "Nat".to_string(),
                index: 0,
            })
        );

        for (config, op) in [
            (nat.clone(), SpaceOp::Consume(receive("w", any()))),
            (theory_config(None), send_values(vec![int(-1)])),
        ] {
            let admission = Admission::of(&config, &op).expect("nothing to admit");
            assert!(admission.leases.is_empty());
        }
        let unavailable = theory_config(Some(TheoryIdentity::builtin("Real")));
        assert_eq!(
            Admission::of(&unavailable, &send_values(vec![int(0)])).err(),
            Some(SpaceError::TheoryUnavailable("Real".to_string()))
        );
    }

    /// TH-6: after the guard admitted a match, the theory checks each stored datum of the match,
    /// and a datum that it does not prove refuses the match. A refusing guard refuses the match,
    /// and a space without a theory admits every stored datum.
    #[tokio::test]
    async fn theory_match_checks_each_stored_datum() {
        let admitting = named("w", None);
        let refusing = named("w", Some(new_gbool_par(false, Vec::new(), false)));
        let natural = ListParWithRandom {
            pars: vec![int(1)],
            ..ListParWithRandom::default()
        };
        let negative = ListParWithRandom {
            pars: vec![int(-1)],
            ..ListParWithRandom::default()
        };
        fn stored(payload: &ListParWithRandom) -> StoredMatch<'_> {
            StoredMatch {
                payload,
                captures: payload,
            }
        }
        let proven = [stored(&natural), stored(&natural)];
        let refuted = [stored(&natural), stored(&negative)];
        let nat = theory::resolve(&TheoryIdentity::builtin("Nat")).expect("Nat resolves");
        for (theory, checks, expected) in [
            (Some(nat.clone()), &proven[..], true),
            (Some(nat.clone()), &refuted[..], false),
            (Some(nat.clone()), &[][..], true),
            (None, &refuted[..], true),
        ] {
            let Fixture { env, .. } = fixture().await;
            staged_plan_with(&env, theory, |cx| {
                assert_eq!(cx.admits(&admitting, &natural, checks), Ok(expected));
                assert_eq!(cx.admits(&refusing, &natural, checks), Ok(false));
                Ok(())
            })
            .await
            .expect("the plan commits");
        }
    }

    /// Added by decision 124 (L6): a theory check reserves
    /// nothing, and the fire takes one lease for each proven stored datum (TH-9, CR30 D-b).
    #[tokio::test]
    async fn theory_check_takes_no_lease_and_the_fire_takes_one_for_each_stored_datum() {
        use crate::rust::interpreter::spaces::theory::test_theories::{self, TestBehavior};
        fn stored(payload: &ListParWithRandom) -> StoredMatch<'_> {
            StoredMatch {
                payload,
                captures: payload,
            }
        }
        let admitting = named("w", None);
        let natural = ListParWithRandom {
            pars: vec![int(1)],
            ..ListParWithRandom::default()
        };
        let checks = [stored(&natural), stored(&natural)];
        let leasing = Some(test_theories::identity(TestBehavior::Leasing));
        let nat = Some(TheoryIdentity::builtin("Nat"));
        for (identity, leases) in [(leasing, 2), (nat, 0), (None, 0)] {
            let theory = identity.map(|identity| theory::resolve(&identity).expect("it resolves"));
            let Fixture { env, .. } = fixture().await;
            staged_plan_with(&env, theory, |cx| {
                assert_eq!(cx.admits(&admitting, &natural, &checks), Ok(true));
                assert!(cx.plan.leases.is_empty(), "a check reserves nothing");
                cx.lease_stored(checks.len());
                assert_eq!(cx.plan.leases.len(), leases, "the fire takes its leases");
                Ok(())
            })
            .await
            .expect("the plan commits");
        }
    }

    /// TH-5: the admission of a send runs after the config read and the gates, and before any
    /// staging or bump. A send that fails at the params gate fails there, whatever its values.
    /// A send that the theory refutes stages nothing: no record and no event. An admitted send
    /// stores its record.
    #[tokio::test]
    async fn theory_admission_precedes_any_staging() {
        let space = play().await;
        let env = env_over(space.clone(), &cost());
        create(
            &env,
            creation(theory_config(Some(TheoryIdentity::builtin("Nat"))).to_par()),
        )
        .await;
        space.take_event_log().await;
        let unknown = SpaceOp::Produce(ProduceOp {
            params: BTreeMap::from([("zz".to_string(), int(1))]),
            ..send(-1)
        });
        assert!(matches!(
            run_op(&FamilyAgent, &env, unknown).await,
            Err(SpaceError::UnknownParam { .. })
        ));
        assert_eq!(
            run_op(&FamilyAgent, &env, send_values(vec![int(-1)]))
                .await
                .map(|_| ()),
            Err(SpaceError::TheoryRefuted {
                theory: "Nat".to_string(),
                index: 0,
            })
        );
        assert!(
            space.take_event_log().await.is_empty(),
            "a refuted send stages nothing"
        );
        assert!(records(&space).await.is_empty());
        run_op(&FamilyAgent, &env, send_values(vec![int(1)]))
            .await
            .expect("Nat admits a natural");
        assert_eq!(records(&space).await.len(), 1);
    }

    /// TH-6 (`theory_refusal_is_guard_refusal` of Match.v): after the guard, the theory of the
    /// space checks each stored datum of a match, and a verdict that is not `Proven` refuses the
    /// match as a guard refusal does. A datum in flight is never checked. For generated guards,
    /// theories, values and numbers of stored data, `Cx::admits` gives the guard result and the
    /// verdicts of the stored data, conjoined, and `Cx::matches` checks the datum only when it
    /// is held in the store.
    #[test]
    fn prop_theory_refusal_is_guard_refusal() {
        use proptest::prelude::{any as arbitrary, prop_assert_eq, prop_oneof, Just};
        use proptest::test_runner::{Config, RngSeed, TestCaseError, TestRunner};

        use crate::rust::interpreter::spaces::theory::test_theories::{self, TestBehavior};

        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        enum Checker {
            Without,
            Proves,
            Refutes,
            Starved,
        }
        let checkers = prop_oneof![
            Just(Checker::Without),
            Just(Checker::Proves),
            Just(Checker::Refutes),
            Just(Checker::Starved),
        ];
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime");
        let mut runner = TestRunner::new(Config {
            cases: 64,
            rng_seed: RngSeed::Fixed(0x0E0D_2026_1009_0046),
            failure_persistence: None,
            ..Config::default()
        });
        runner
            .run(
                &(checkers, arbitrary::<bool>(), 0usize..3, -2i64..3),
                |(checker, guard, stored, value)| {
                    let theory = match checker {
                        Checker::Without => None,
                        Checker::Proves => Some(test_theories::identity(TestBehavior::RefuteValue)),
                        Checker::Refutes => {
                            Some(test_theories::identity(TestBehavior::RefuteMatch))
                        }
                        Checker::Starved => Some(TheoryIdentity {
                            limit_profile: TheoryUsage::new(0, 0),
                            ..TheoryIdentity::builtin("Nat")
                        }),
                    }
                    .map(|identity| theory::resolve(&identity).expect("the theory resolves"));
                    let proves = matches!(checker, Checker::Without | Checker::Proves);
                    let continuation = named("w", Some(new_gbool_par(guard, Vec::new(), false)));
                    let data = ListParWithRandom {
                        pars: vec![int(value)],
                        ..ListParWithRandom::default()
                    };
                    let records = vec![data.clone(); stored];
                    let mut seen = [false; 3];
                    runtime
                        .block_on(async {
                            let Fixture { env, .. } = fixture().await;
                            staged_plan_with(&env, theory, |cx| {
                                let checks: Vec<StoredMatch<'_>> = records
                                    .iter()
                                    .map(|payload| StoredMatch {
                                        payload,
                                        captures: &data,
                                    })
                                    .collect();
                                seen[0] = cx.admits(&continuation, &data, &checks)?;
                                seen[1] = cx
                                    .matches(&any(), &data, &continuation, Held::Stored)?
                                    .is_some();
                                seen[2] = cx
                                    .matches(&any(), &data, &continuation, Held::InFlight)?
                                    .is_some();
                                Ok(())
                            })
                            .await
                        })
                        .map_err(|error| TestCaseError::fail(format!("{error:?}")))?;
                    prop_assert_eq!(seen[0], guard && (stored == 0 || proves));
                    prop_assert_eq!(seen[1], guard && proves);
                    prop_assert_eq!(seen[2], guard);
                    Ok(())
                },
            )
            .expect("TH-6 holds");
    }

    // ── Anchors and the two-phase lock (decisions 92 and 94) ──────────────────────────────────

    /// The record of a send of `value` whose random state is the random state of `job`.
    fn record_of(job: &SpaceJob, value: i64) -> ListParWithRandom {
        record::wrap_datum(0, &ListParWithRandom {
            random_state: job.random_state.clone(),
            ..send(value).data
        })
    }

    /// Stages the anchor of `job` in a transaction of `env` over `[C(sid), S(sid)]`, and commits
    /// it.
    async fn commit_anchor(env: &SpaceEnv, job: &SpaceJob) -> ParSpaceReceipt {
        let ch = channels();
        let mut txn = env
            .begin(&[ch.config().clone(), ch.space_counter().clone()])
            .await
            .expect("begin over C(sid) and S(sid)");
        let matcher = SpaceMatcher::new(env);
        anchor::stage(&mut txn, job, &matcher).expect("the anchor stages");
        txn.commit()
            .await
            .expect("the anchor is the job's own, so its transaction commits")
    }

    /// The labels `labels` as owned strings.
    fn owned(labels: &[&str]) -> Vec<String> {
        labels.iter().map(|label| label.to_string()).collect()
    }

    /// Decision 92: the anchor of a job is one consume of the persistent config record on
    /// `C(sid)`, with the counter pattern and `K_anchor`. The body of `K_anchor` is `GInt(0)`,
    /// and its random state is `RandomPurpose::Anchor.derive(r).split_byte(0)` of the random
    /// state `r` of the job (D3). It carries the stored seal of the job (cost mapping C1.3). The
    /// anchor fires without peeks and keeps the config record in place. The anchor is its job's
    /// own, so a transaction with the footprint key commits it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_anchor_consumes_the_config_record_and_keeps_it() {
        let space = play().await;
        let env = env_over(space.clone(), &cost());
        create(&env, creation(config())).await;
        space.take_event_log().await;
        let ch = channels();
        let config_records = space.get_data(ch.config()).await;
        let job = job_of("anchored job", Some(seal(3)));
        let receipt = commit_anchor(&env, &job).await;
        assert!(matches!(receipt.ops.as_slice(), [
            SpaceOpReceipt::Fired { .. }
        ]));
        let log = space.take_event_log().await;
        assert_eq!(labels(&log), owned(&ANCHOR));
        let consume = Consume::create(
            &vec![ch.config().clone()],
            &vec![counter_pattern()],
            &counter_continuation(
                0,
                &RandomPurpose::Anchor
                    .derive(&Blake2b512Random::from_bytes(&job.random_state))
                    .split_byte(0),
                Some(seal(3)),
            ),
            false,
        );
        assert_eq!(log[0], Event::IoEvent(IOEvent::Consume(consume.clone())));
        let [_, Event::Comm(comm)] = log.as_slice() else {
            panic!("the anchor fires: {log:?}");
        };
        assert_eq!(comm.consume, consume);
        assert!(comm.peeks.is_empty());
        assert_eq!(comm.produces, vec![config_records[0].source.clone()]);
        assert!(comm.produces[0].persistent);
        assert_eq!(space.get_data(ch.config()).await, config_records);
    }

    /// Decision 92: the anchors of two branches over one pre-state consume the same persistent
    /// config produce. Each COMM puts the config produce into `produces_consumed`. Merge check
    /// #1 skips persistent produces, so the branches merge. Negative control: the same logs
    /// with a linear config produce race on `C(sid)`.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_anchors_of_two_branches_merge() {
        let Fixture { space, env } = fixture().await;
        let ch = channels();
        let config_produce = space.get_data(ch.config()).await[0].source.clone();
        let mut logs = Vec::with_capacity(2);
        for branch in ["left branch", "right branch"] {
            commit_anchor(&env, &job_of(branch, None)).await;
            logs.push(space.take_event_log().await);
        }
        let index = |log: Vec<Event>| {
            EventLogIndex::new(
                log,
                |produce: &Produce| *produce == config_produce,
                |_: &Produce| false,
                NumberChannelsDiff::new(),
            )
        };
        let (left, right) = (index(logs[0].clone()), index(logs[1].clone()));
        for branch in [&left, &right] {
            assert!(branch.produces_consumed.0.contains(&config_produce));
        }
        assert!(merging_logic::conflicts(&left, &right).0.is_empty());
        let linear = |log: &[Event]| -> Vec<Event> {
            log.iter()
                .map(|event| match event {
                    Event::Comm(comm) => Event::Comm(COMM {
                        produces: comm
                            .produces
                            .iter()
                            .map(|produce| Produce {
                                persistent: false,
                                ..produce.clone()
                            })
                            .collect(),
                        ..comm.clone()
                    }),
                    other => other.clone(),
                })
                .collect()
        };
        let raced = merging_logic::conflicts(&index(linear(&logs[0])), &index(linear(&logs[1])));
        assert_eq!(raced.0.into_iter().collect::<Vec<_>>(), vec![
            stable_hash_provider::hash(ch.config())
        ]);
    }

    /// Rule R0 of the replay design: a plan that declared its own first operation stages its
    /// anchor before any other first operation (`Cx::anchor_before`). The anchor goes before a
    /// first store whose record is not the declared one, and a later store stages no second
    /// anchor. A declared plan whose first store is the declared one stages no anchor. A plan
    /// without a declaration stages its anchor first, also before its own store.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_engine_anchor_goes_before_a_shared_first_operation() {
        let Fixture { space, env } = fixture().await;
        let own = record_of(&plan_job(), 3);
        let declared = FirstRow::produce(channels().data().clone(), own.clone(), false);
        staged_plan_of(&env, None, Some(&declared), |cx| {
            cx.store(record::wrap_datum(0, &send(1).data), false)?;
            cx.store(record::wrap_datum(0, &send(2).data), false)
        })
        .await
        .expect("the anchored plan commits");
        assert_eq!(
            labels(&space.take_event_log().await),
            owned(&["consume C", "comm C", "produce D", "produce D"])
        );
        staged_plan_of(&env, None, Some(&declared), |cx| {
            cx.store(own, false)?;
            cx.store(record::wrap_datum(0, &send(4).data), false)
        })
        .await
        .expect("the plan commits");
        assert_eq!(
            labels(&space.take_event_log().await),
            owned(&["produce D", "produce D"])
        );
        staged_plan(&env, |cx| cx.store(record_of(&plan_job(), 5), false))
            .await
            .expect("the plan without a declaration commits");
        assert_eq!(
            labels(&space.take_event_log().await),
            owned(&["consume C", "comm C", "produce D"])
        );
        assert_eq!(records(&space).await.len(), 5);
    }

    /// Added by decision 102 (plan v4 C7.22, rule CR-19 case 3, F22): a produce-side fire that
    /// re-offers a stored persistent record is not the job's own, also when the record carries
    /// the random state of the job and its source is the declared one (rule R0). Every re-offer of
    /// the record has its source. So as the first operation of a declared plan, the re-offer
    /// stages the anchor first. The same fire of a datum in flight with the random state of the
    /// job is the declared own operation, and it stages no anchor. The re-offers leave the stored
    /// persistent record in place.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_engine_anchor_goes_before_an_own_reoffer_of_a_stored_persistent_record() {
        let Fixture { space, env } = fixture().await;
        let record = record_of(&plan_job(), 7);
        staged_plan(&env, |cx| {
            cx.store(record.clone(), true)?;
            let data = cx.data_channel().clone();
            for name in ["k", "j"] {
                cx.park_on(
                    vec![data.clone()],
                    vec![any()],
                    wrapped(name),
                    false,
                    BTreeSet::new(),
                )?;
            }
            Ok(())
        })
        .await
        .expect("the store and the parks commit");
        space.take_event_log().await;
        let declared = FirstRow::produce(channels().data().clone(), record, true);
        for (offered, events) in [
            (
                Offered::StoredPersistent,
                owned(&["consume C", "comm C", "produce D", "comm D"]),
            ),
            (Offered::InFlight, owned(&["produce D", "comm D"])),
        ] {
            let outcome = staged_plan_of(&env, None, Some(&declared), |cx| {
                let waiter = (*cx.waiters()?[0]).clone();
                let stored = (*cx.data()?[0]).clone();
                let payload = record::unwrap_datum(&stored.a)
                    .expect("a datum record")
                    .datum;
                let matched = cx.bind(&any(), &payload).expect("any() binds");
                let fire = OfferFire {
                    persistent: true,
                    waiter,
                    matched,
                    offered,
                };
                let data = stored.a.clone();
                cx.fire_offer(fire, data, stored.a, stored.source)
            })
            .await
            .expect("the re-offer commits");
            let values: Vec<Vec<Par>> = fired(&outcome)
                .into_iter()
                .map(|(_, values)| values)
                .collect();
            assert_eq!(values, vec![vec![int(7)]]);
            assert_eq!(labels(&space.take_event_log().await), events);
        }
        assert_eq!(records(&space).await, vec![(0, vec![int(7)], true)]);
        assert!(waiters(&space).await.is_empty());
    }

    /// Decision 92 and rule R0: a plan of the join engine (`run_plan`) that declares nothing and
    /// stages nothing commits the anchor of its job only, so the transaction has one row that is
    /// unique to its job. Its outcome has no fire and no re-issue.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_engine_empty_plan_commits_the_anchor_only() {
        let Fixture { space, env } = fixture().await;
        let txn = env.begin(channels().lock_keys()).await.expect("begin");
        let outcome = run_test_plan(&env, txn, false, |_| Ok(None))
            .await
            .expect("the anchor commits");
        assert!(outcome.fires.is_empty());
        assert!(outcome.reissue.is_none());
        assert_eq!(labels(&space.take_event_log().await), owned(&ANCHOR));
    }

    /// Rule R6 of the replay design (ruling B9): a failure in a plan of the join engine
    /// (`run_plan`) after CHECK-READY commits the operations that the plan staged before the
    /// failure, and the job then raises the error. A failure at a position of the state, such as
    /// `CellOccupied`, `CapacityExceeded` or `NestedCommitGuard`, and every other failure, such
    /// as `Inconsistent`, take this rule.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_engine_plan_failure_commits_the_staged_operations() {
        for error in [
            SpaceError::CellOccupied,
            SpaceError::CapacityExceeded,
            SpaceError::NestedCommitGuard,
            SpaceError::Inconsistent("a failure of the test plan"),
        ] {
            let Fixture { space, env } = fixture().await;
            let txn = env.begin(channels().lock_keys()).await.expect("begin");
            let result = run_test_plan(&env, txn, false, |cx| {
                cx.store(record_of(&plan_job(), 1), false)?;
                Err(error.clone())
            })
            .await;
            assert_eq!(result.map(|_| ()), Err(error.clone()));
            assert_eq!(
                labels(&space.take_event_log().await),
                owned(&["consume C", "comm C", "produce D"]),
                "{error:?}"
            );
            assert_eq!(
                records(&space).await,
                vec![(0, vec![int(1)], false)],
                "{error:?}"
            );
        }
    }

    // ─── Decision 102 (plan v4 C4): the pick helpers, R-A and the record end ─────────────────

    /// Added by decision 102 (plan v4 C4.1): the picks of one play test. Three candidates keep
    /// the order of the first pick in every later pick with probability (1/6)^63, about 10^-49.
    const PICK_RUNS: usize = 64;

    /// Added by decision 102 (plan v4 C4.3): the runs of the R-A test. Each run restages with
    /// probability 1/2, so no run restages with probability 2^-64.
    const RESTAGE_RUNS: usize = 64;

    /// Added by decision 102 (plan v4 C4): the operation source of a test pick. Play reads no
    /// source, and the scripted replay answers every source alike.
    fn pick_source() -> Produce { Produce::create(&channel(), &int(0), false) }

    /// The operation of a test plan: a send whose job is [`plan_job`].
    fn plan_op() -> SpaceOp {
        let mut sending = send(0);
        sending.data.random_state = plan_job().random_state;
        SpaceOp::Produce(sending)
    }

    /// Added by decision 102 (plan v4 C4): [`run_plan`] of a test plan of the operation
    /// [`plan_op`] on the queue collection, in the transaction `txn`. The plan declares no own
    /// first operation, so it stages its anchor first (rule R0). When `may_restage` holds, the
    /// discipline picks at random on a bounded collection, so R-A may stage again. The prepared
    /// transaction commits.
    async fn run_test_plan(
        env: &SpaceEnv,
        txn: ParSpaceTxn,
        may_restage: bool,
        mut stage: impl FnMut(&mut Cx<'_, '_>) -> Result<Option<SpaceReissue>, SpaceError>,
    ) -> Result<SpaceOutcome, SpaceError> {
        let ch = channels();
        let config = SpaceConfig::new(SPACE.sid, "hashmap", "queue", SpaceQualifier::Default);
        let spec = PlanSpec {
            data: ch.data(),
            config: &config,
            declared: None,
            admission: Admission {
                theory: None,
                leases: Vec::new(),
            },
            random_picks: may_restage,
            bounded: may_restage,
            capture: None,
        };
        run_plan(env, txn, spec, plan_op(), |_| Ok(()), |cx, _| stage(cx))?
            .commit()
            .await
    }

    // Moved by decision 102 (plan v4 C5): `ScriptedReplay` is in `spaces::test_support`, which
    // the tests of the disciplines share.

    /// Added by decision 102 (plan v4 C4): a scripted replay over a new transaction of `env` on
    /// the lock keys of the queue collection.
    async fn scripted(
        env: &SpaceEnv,
        comms: Option<Vec<COMM>>,
        stages: Option<usize>,
    ) -> ParSpaceTxn {
        let inner = env.begin(channels().lock_keys()).await.expect("begin");
        Box::new(ScriptedReplay {
            inner,
            comms,
            stages,
            // Added by decision 102 (plan v4 C5.3): no per-source rows.
            rows: Vec::new(),
        })
    }

    // Moved by decision 102 (plan v4 C5): `recorded` and `named_first` are in
    // `spaces::test_support`, which the tests of the disciplines share.

    /// Added by decision 102 (plan v4 C4.1, rules CR-1 and CR-14): in play a pick shuffles the
    /// DR-75 order of its candidates, and a pick of two or more candidates sets the pick flag. A
    /// pick of one candidate sets no flag. The restage order of R-A keeps the DR-75 order and
    /// sets no flag.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_pick_helpers_shuffle_in_play_and_keep_dr75_in_the_restage() {
        let Fixture { env, .. } = fixture().await;
        let ch = channels();
        let produce_source = pick_source();
        let source = RSpaceOperationSource::Produce(&produce_source);
        produce(&env, send(1)).await;
        let txn = env.begin(ch.lock_keys()).await.expect("begin");
        run_test_plan(&env, txn, false, |cx| {
            assert_eq!(cx.pick_data_order(ch.data(), source)?, vec![0]);
            assert!(!cx.plan.picked, "a pick of one candidate sets no flag");
            Ok(None)
        })
        .await
        .expect("the anchor commits");
        produce(&env, send(2)).await;
        produce(&env, send(3)).await;
        let mut orders = BTreeSet::<Vec<usize>>::new();
        let txn = env.begin(ch.lock_keys()).await.expect("begin");
        run_test_plan(&env, txn, false, |cx| {
            let canonical = cx.canonical_data_order(ch.data())?;
            for _ in 0..PICK_RUNS {
                let order = cx.pick_data_order(ch.data(), source)?;
                let mut sorted = order.clone();
                sorted.sort_unstable();
                assert_eq!(
                    sorted,
                    vec![0, 1, 2],
                    "a pick order holds each candidate once"
                );
                orders.insert(order);
            }
            assert!(cx.plan.picked, "a pick of three candidates sets the flag");
            cx.plan.picked = false;
            cx.plan.order = PickMode::Canonical;
            assert_eq!(cx.pick_data_order(ch.data(), source)?, canonical);
            assert!(!cx.plan.picked, "the restage order sets no flag");
            Ok(None)
        })
        .await
        .expect("the anchor commits");
        assert!(orders.len() >= 2, "the play order is random: {orders:?}");
    }

    /// Added by decision 102 (plan v4 C4.1, rules CR-4 and CR-7): in replay a pick puts first
    /// the candidates that the recorded COMM names, and then the other candidates in DR-75
    /// order. The produces of the COMM name a record, the record in flight included, and its
    /// consume names a waiter. A Stored row and a missing row name nothing, so the pick keeps
    /// the DR-75 order. Replay sets no pick flag.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_pick_helpers_put_the_named_candidates_first_in_replay() {
        let Fixture { space, env } = fixture().await;
        let ch = channels();
        let produce_source = pick_source();
        let source = RSpaceOperationSource::Produce(&produce_source);
        for value in 1..=3 {
            produce(&env, send(value)).await;
        }
        let named_record = space
            .get_data(ch.data())
            .await
            .into_iter()
            .find(|datum| {
                record::unwrap_datum(&datum.a)
                    .expect("a datum record")
                    .datum
                    .pars
                    == vec![int(2)]
            })
            .expect("the record of 2")
            .source;
        let flight = record_of(&plan_job(), 7);
        let size = Matcher.data_size(&flight);
        let extra = ParDatum::create(ch.data(), flight, false, size);
        let recorded_consume = Consume::create(
            &vec![ch.data().clone()],
            &vec![any()],
            &named("x", None),
            false,
        );
        let txn = scripted(
            &env,
            Some(vec![recorded(recorded_consume.clone(), vec![
                named_record.clone()
            ])]),
            None,
        )
        .await;
        run_test_plan(&env, txn, false, |cx| {
            let canonical = cx.canonical_data_order(ch.data())?;
            let index = cx
                .data_on(ch.data())?
                .iter()
                .position(|datum| datum.source == named_record)
                .expect("the named record");
            assert_eq!(
                cx.pick_data_order(ch.data(), source)?,
                named_first(index, &canonical)
            );
            let with_extra = canonical_data_order_with(cx.data_on(ch.data())?, &extra);
            assert_eq!(
                cx.pick_data_order_with(ch.data(), &extra, source)?,
                named_first(index, &with_extra),
                "the record in flight keeps its DR-75 place"
            );
            assert!(!cx.plan.picked, "replay sets no pick flag");
            Ok(None)
        })
        .await
        .expect("the anchor commits");
        let txn = scripted(
            &env,
            Some(vec![recorded(recorded_consume, vec![extra.source.clone()])]),
            None,
        )
        .await;
        run_test_plan(&env, txn, false, |cx| {
            let stored = cx.data_on(ch.data())?.len();
            let with_extra = canonical_data_order_with(cx.data_on(ch.data())?, &extra);
            assert_eq!(
                cx.pick_data_order_with(ch.data(), &extra, source)?,
                named_first(stored, &with_extra),
                "the named record in flight comes first"
            );
            Ok(None)
        })
        .await
        .expect("the anchor commits");
        for comms in [Some(Vec::new()), None] {
            let txn = scripted(&env, comms, None).await;
            run_test_plan(&env, txn, false, |cx| {
                let canonical = cx.canonical_data_order(ch.data())?;
                assert_eq!(cx.pick_data_order(ch.data(), source)?, canonical);
                Ok(None)
            })
            .await
            .expect("the anchor commits");
        }
        let Fixture {
            space: waiting,
            env: waiting_env,
        } = fixture().await;
        for name in ["a", "b", "c"] {
            consume(&waiting_env, receive(name, any())).await;
        }
        let named_waiter = waiting
            .get_waiting_continuations(vec![ch.data().clone()])
            .await
            .into_iter()
            .find(|waiter| {
                let parked = record::unwrap_continuation(&waiter.continuation)
                    .expect("a continuation record");
                body_name(&parked.continuation) == "b"
            })
            .expect("the waiter b")
            .source;
        let txn = scripted(
            &waiting_env,
            Some(vec![recorded(named_waiter.clone(), Vec::new())]),
            None,
        )
        .await;
        run_test_plan(&waiting_env, txn, false, |cx| {
            let canonical = cx.canonical_waiter_order(ch.data())?;
            let index = cx
                .waiters_on(ch.data())?
                .iter()
                .position(|waiter| waiter.source == named_waiter)
                .expect("the named waiter");
            assert_eq!(
                cx.pick_waiter_order(ch.data(), source)?,
                named_first(index, &canonical)
            );
            assert_eq!(
                cx.pick_group_order(std::slice::from_ref(ch.data()), source)?,
                named_first(index, &canonical)
            );
            Ok(None)
        })
        .await
        .expect("the anchor commits");
    }

    /// Added by decision 124 (LP-1, L5; J1 ruling 3): the join groups of `channel` in the order
    /// of `joins_on`, and the union of their waiters as (group position, waiter index) pairs, by
    /// the source hash of each consume, as `union_order` merges the groups (decision 41).
    fn union_of(
        cx: &mut Cx<'_, '_>,
        channel: &Par,
    ) -> Result<(Vec<Vec<Par>>, Vec<(usize, usize)>), SpaceError> {
        let groups: Vec<Vec<Par>> = cx.joins_on(channel)?.to_vec();
        let mut count = 0usize;
        for group in &groups {
            count += cx.group_waiters(group)?.len();
        }
        let mut hashed = Vec::<(Blake2b256Hash, usize, usize)>::with_capacity(count);
        for (position, group) in groups.iter().enumerate() {
            for (index, waiter) in cx.group_waiters(group)?.iter().enumerate() {
                hashed.push((waiter.source.hash.clone(), position, index));
            }
        }
        hashed.sort();
        let mut union = Vec::<(usize, usize)>::with_capacity(count);
        union.extend(
            hashed
                .into_iter()
                .map(|(_, position, index)| (position, index)),
        );
        Ok((groups, union))
    }

    /// Added by decision 124 (LP-1, L5; J1 ruling 3): the entry of `union` at each position of
    /// `order`.
    fn entries_of(union: &[(usize, usize)], order: &[usize]) -> Vec<(usize, usize)> {
        let mut entries = Vec::<(usize, usize)>::with_capacity(order.len());
        for position in order {
            entries.push(*union.get(*position).expect("a position in the union"));
        }
        entries
    }

    /// Added by decision 124 (LP-1, L5; J1 ruling 3): `Cx::pick_union_order` over the two join
    /// groups of the data channel of `a`: `[a]` and the join group of `a` and `b`. In play the
    /// groups keep their `joins_on` order, and each group gives a permutation of its waiters.
    /// The pick flag is set only when a group has two or more waiters, and over `PICK_RUNS`
    /// picks each order of a two-waiter group occurs. Each group of two waiters keeps one order
    /// over `PICK_RUNS` picks with probability 2^-63, so the coverage check misses with
    /// probability at most 2^-62. The restage order of R-A gives each group in DR-75 order, and
    /// the groups in their order. In replay the waiter of the second group that a recorded COMM
    /// names comes first, and the others keep the order of `union`.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn pick_union_order_names_the_recorded_consume_first() {
        let Fixture { env, .. } = fixture().await;
        let ch = channels();
        let produce_source = pick_source();
        let source = RSpaceOperationSource::Produce(&produce_source);
        let (group, binds) = join_group();
        let a = channels_of(&string("a")).data().clone();
        let single = vec![a.clone()];
        let mut keys = Vec::<Par>::with_capacity(ch.lock_keys().len() + group.len());
        keys.extend(ch.lock_keys().iter().cloned());
        keys.extend(group.iter().cloned());
        // One waiter on each group: no group has two waiters, so play picks nothing.
        for (channels, patterns, continuation) in [
            (single.clone(), vec![any()], wrapped("s1")),
            (group.clone(), vec![any(), any()], join_waiter("j1", &binds)),
        ] {
            staged_group_plan(&env, &channels, |cx| {
                cx.park_on(
                    channels.clone(),
                    patterns,
                    continuation,
                    false,
                    BTreeSet::new(),
                )
            })
            .await
            .expect("the park commits");
        }
        let txn = env.begin(&keys).await.expect("begin");
        run_test_plan(&env, txn, false, |cx| {
            let (groups, union) = union_of(cx, &a)?;
            assert_eq!(groups.len(), 2, "a has two join groups");
            let order = cx.pick_union_order(&groups, &union, source)?;
            let entries = entries_of(&union, &order);
            assert_eq!(entries, vec![(0, 0), (1, 0)], "the groups keep their order");
            assert!(
                !cx.plan.picked,
                "no group has two waiters, so play picks nothing"
            );
            Ok(None)
        })
        .await
        .expect("the anchor commits");
        // A second waiter on each group: each group has two waiters.
        for (channels, patterns, continuation) in [
            (single.clone(), vec![any()], wrapped("s2")),
            (group.clone(), vec![any(), any()], join_waiter("j2", &binds)),
        ] {
            staged_group_plan(&env, &channels, |cx| {
                cx.park_on(
                    channels.clone(),
                    patterns,
                    continuation,
                    false,
                    BTreeSet::new(),
                )
            })
            .await
            .expect("the park commits");
        }
        let mut orders = [BTreeSet::<Vec<usize>>::new(), BTreeSet::<Vec<usize>>::new()];
        let txn = env.begin(&keys).await.expect("begin");
        run_test_plan(&env, txn, false, |cx| {
            let (groups, union) = union_of(cx, &a)?;
            let mut all = Vec::<usize>::with_capacity(union.len());
            all.extend(0..union.len());
            for _ in 0..PICK_RUNS {
                let order = cx.pick_union_order(&groups, &union, source)?;
                let mut sorted = order.clone();
                sorted.sort_unstable();
                assert_eq!(sorted, all, "a pick holds each waiter once");
                let entries = entries_of(&union, &order);
                let mut positions = Vec::<usize>::with_capacity(entries.len());
                positions.extend(entries.iter().map(|&(position, _)| position));
                assert_eq!(positions, vec![0, 0, 1, 1], "the groups keep their order");
                for (position, seen) in orders.iter_mut().enumerate() {
                    seen.insert(
                        entries
                            .iter()
                            .filter(|&&(group, _)| group == position)
                            .map(|&(_, index)| index)
                            .collect(),
                    );
                }
            }
            assert!(cx.plan.picked, "a group of two waiters sets the flag");
            cx.plan.picked = false;
            cx.plan.order = PickMode::Canonical;
            let mut restage = Vec::<usize>::with_capacity(union.len());
            for (position, group) in groups.iter().enumerate() {
                for index in cx.canonical_group_order(group)? {
                    restage.push(
                        union
                            .iter()
                            .position(|&entry| entry == (position, index))
                            .expect("a waiter of the union"),
                    );
                }
            }
            assert_eq!(cx.pick_union_order(&groups, &union, source)?, restage);
            assert!(!cx.plan.picked, "the restage order sets no flag");
            Ok(None)
        })
        .await
        .expect("the anchor commits");
        for (position, seen) in orders.iter().enumerate() {
            assert_eq!(
                seen.len(),
                2,
                "group {position} plays each order of its two waiters: {seen:?}"
            );
        }
        // Replay: a recorded COMM names the last waiter of the second group.
        let mut named_consume: Option<Consume> = None;
        let txn = env.begin(&keys).await.expect("begin");
        run_test_plan(&env, txn, false, |cx| {
            let (groups, _) = union_of(cx, &a)?;
            let second = groups.get(1).expect("a second group");
            named_consume = cx
                .group_waiters(second)?
                .last()
                .map(|waiter| waiter.source.clone());
            Ok(None)
        })
        .await
        .expect("the anchor commits");
        let named_consume = named_consume.expect("a waiter of the second group");
        let inner = env.begin(&keys).await.expect("begin");
        let txn: ParSpaceTxn = Box::new(ScriptedReplay {
            inner,
            comms: Some(vec![recorded(named_consume.clone(), Vec::new())]),
            stages: None,
            rows: Vec::new(),
        });
        run_test_plan(&env, txn, false, |cx| {
            let (groups, union) = union_of(cx, &a)?;
            let second = groups.get(1).expect("a second group");
            let index = cx
                .group_waiters(second)?
                .iter()
                .position(|waiter| waiter.source == named_consume)
                .expect("the named waiter");
            let named = union
                .iter()
                .position(|&entry| entry == (1, index))
                .expect("the named waiter in the union");
            let mut base = Vec::<usize>::with_capacity(union.len());
            base.extend(0..union.len());
            assert_eq!(
                cx.pick_union_order(&groups, &union, source)?,
                named_first(named, &base)
            );
            assert!(!cx.plan.picked, "replay sets no pick flag");
            Ok(None)
        })
        .await
        .expect("the anchor commits");
    }

    /// Added by decision 102 (plan v4 C4.3, rule CR-14): R-A. The first staging fails with a
    /// positional error when its pick of two records does not put the DR-75 first record
    /// first. R-A discards that staging and stages again in DR-75 order, which succeeds, so the
    /// transaction commits the DR-75 staging once. No run restages with probability 2^-64.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_engine_r_a_commits_the_dr75_staging_after_a_failed_pick() {
        let ch = channels();
        let produce_source = pick_source();
        let source = RSpaceOperationSource::Produce(&produce_source);
        let mut restaged = 0usize;
        for _ in 0..RESTAGE_RUNS {
            let Fixture { space, env } = fixture().await;
            produce(&env, send(1)).await;
            produce(&env, send(2)).await;
            space.take_event_log().await;
            let mut calls = 0usize;
            let txn = env.begin(ch.lock_keys()).await.expect("begin");
            run_test_plan(&env, txn, true, |cx| {
                calls += 1;
                let canonical = cx.canonical_data_order(ch.data())?;
                let order = cx.pick_data_order(ch.data(), source)?;
                match order.first() == canonical.first() {
                    true => {
                        cx.store(record_of(&plan_job(), 3), false)?;
                        Ok(None)
                    }
                    false => Err(SpaceError::CapacityExceeded),
                }
            })
            .await
            .expect("the DR-75 staging commits");
            assert!(calls <= 2, "R-A restages once");
            restaged += usize::from(calls == 2);
            assert_eq!(
                labels(&space.take_event_log().await),
                owned(&["consume C", "comm C", "produce D"])
            );
            assert_eq!(records(&space).await.len(), 3, "the record is stored once");
        }
        assert!(restaged >= 1, "R-A restaged in no run");
    }

    /// Added by decision 102 (plan v4 C4.3, rule CR-14): a restage that fails again raises the
    /// second error. Rule R6 (ruling B9): the transaction commits the operations of the restage
    /// that it staged before the second error, so the record of the restage is stored once, and
    /// the record of the first staging is not stored.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_engine_r_a_second_failure_commits_the_restage_with_the_second_error() {
        let Fixture { space, env } = fixture().await;
        let ch = channels();
        let produce_source = pick_source();
        let source = RSpaceOperationSource::Produce(&produce_source);
        produce(&env, send(1)).await;
        produce(&env, send(2)).await;
        space.take_event_log().await;
        let mut calls = 0usize;
        let txn = env.begin(ch.lock_keys()).await.expect("begin");
        let result = run_test_plan(&env, txn, true, |cx| {
            calls += 1;
            cx.pick_data_order(ch.data(), source)?;
            cx.store(record_of(&plan_job(), 3), false)?;
            match calls {
                1 => Err(SpaceError::CapacityExceeded),
                _ => Err(SpaceError::CellOccupied),
            }
        })
        .await;
        assert_eq!(result.map(|_| ()), Err(SpaceError::CellOccupied));
        assert_eq!(calls, 2, "R-A restages once");
        assert_eq!(
            labels(&space.take_event_log().await),
            owned(&["consume C", "comm C", "produce D"])
        );
        assert_eq!(records(&space).await.len(), 3);
    }

    /// Added by decision 102 (plan v4 C4.3, rule CR-14 step 7, rule CR-19 case 4): a staging
    /// that began with the anchor (rule R0) begins with the anchor again when R-A restages it
    /// ([`stage_from_start`]).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_engine_r_a_restages_the_anchor_first() {
        let Fixture { space, env } = fixture().await;
        let ch = channels();
        let produce_source = pick_source();
        let source = RSpaceOperationSource::Produce(&produce_source);
        produce(&env, send(1)).await;
        produce(&env, send(2)).await;
        space.take_event_log().await;
        let foreign = record::wrap_datum(0, &send(5).data);
        let mut calls = 0usize;
        let txn = env.begin(ch.lock_keys()).await.expect("begin");
        run_test_plan(&env, txn, true, |cx| {
            calls += 1;
            cx.pick_data_order(ch.data(), source)?;
            cx.store(foreign.clone(), false)?;
            match calls {
                1 => Err(SpaceError::CapacityExceeded),
                _ => Ok(None),
            }
        })
        .await
        .expect("the restage commits");
        assert_eq!(calls, 2, "R-A restages once");
        assert_eq!(
            labels(&space.take_event_log().await),
            owned(&["consume C", "comm C", "produce D"])
        );
    }

    /// Added by decision 102 (plan v4 C4.3, rule CR-14): R-A restages only in play, when the
    /// operation may restage, after a pick that shuffled two or more candidates, with a
    /// positional error or `SeqConcurrent`. Each case misses one condition, so its staging runs
    /// once: the flag is clear, the pick has no candidate, the error is not positional, or the
    /// transaction replays. The error then commits the staged operations, and the job raises it
    /// (rule R6, ruling B9).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_engine_r_a_needs_play_the_flag_a_pick_and_a_positional_error() {
        let Fixture { space, env } = fixture().await;
        let ch = channels();
        let produce_source = pick_source();
        let source = RSpaceOperationSource::Produce(&produce_source);
        produce(&env, send(1)).await;
        produce(&env, send(2)).await;
        space.take_event_log().await;
        let events = owned(&["consume C", "comm C", "produce D"]);
        for (replay, may_restage, shuffles, error) in [
            (false, false, true, SpaceError::CapacityExceeded),
            (false, true, false, SpaceError::CapacityExceeded),
            (
                false,
                true,
                true,
                SpaceError::Inconsistent("a failure of the test plan"),
            ),
            (true, true, true, SpaceError::CapacityExceeded),
        ] {
            let mut calls = 0usize;
            let txn = match replay {
                true => scripted(&env, None, None).await,
                false => env.begin(ch.lock_keys()).await.expect("begin"),
            };
            let result = run_test_plan(&env, txn, may_restage, |cx| {
                calls += 1;
                match shuffles {
                    true => cx.pick_data_order(ch.data(), source)?,
                    false => cx.pick_waiter_order(ch.data(), source)?,
                };
                cx.store(record_of(&plan_job(), 3), false)?;
                Err(error.clone())
            })
            .await;
            assert_eq!(result.map(|_| ()), Err(error.clone()), "{error:?}");
            assert_eq!(calls, 1, "{replay} {may_restage} {shuffles} {error:?}");
            assert_eq!(labels(&space.take_event_log().await), events, "{error:?}");
        }
        assert_eq!(records(&space).await.len(), 6);
    }

    /// Added by decision 102 (plan v4 C4.3, rule CR-14, U5): `SeqConcurrent` after a pick of
    /// two candidates restages too. R-A rewinds the seq claims to the claims after the own
    /// collection, so the claim of the failed staging is never stored, and the own claim and
    /// the claim of the committed restage are.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_engine_r_a_restages_after_seq_concurrent_and_rewinds_the_claims() {
        let seq = NativeSpace {
            sid: [8; SID_LEN],
            durability: Durability::Ephemeral,
        };
        let (Fixture { env, .. }, ch) = seq_fixture(seq).await;
        let produce_source = pick_source();
        let source = RSpaceOperationSource::Produce(&produce_source);
        let claimed = |byte: u8| {
            let key = CollectionKey::from_bytes(vec![byte]).expect("a key");
            namespace::gprivate(namespace::data_channel(seq, &key))
        };
        let (own, picked, restaged) = (claimed(1), claimed(2), claimed(3));
        let op = SpaceOp::Produce(ProduceOp {
            space: seq,
            ..send(3)
        });
        let job = SpaceJob::of(&op);
        let mut calls = 0usize;
        let claim_own = |claims: &mut SeqClaims| claims.claim(&own, ClaimRole::Data);
        seq_plan(&env, seq, &ch, op, true, claim_own, |cx| {
            calls += 1;
            cx.pick_data_order(ch.data(), source)?;
            match calls {
                1 => {
                    cx.claim(&picked, ClaimRole::Data)?;
                    Err(SpaceError::SeqConcurrent { space: seq.sid })
                }
                _ => {
                    cx.claim(&restaged, ClaimRole::Data)?;
                    // Added by decision 124 (plan v4 C7.19, rule CR-24, ruling M-4): the restage
                    // stages one row, which takes the claim.
                    cx.store(record_of(&job, 3), false)?;
                    Ok(None)
                }
            }
        })
        .await
        .expect("the restage commits");
        assert_eq!(calls, 2, "R-A restages once");
        let mut later = SeqClaims::open(&env.volatile, seq, SpaceQualifier::Seq, false, b"later")
            .expect("a seq job opens its claims")
            .expect("a program job on a seq space claims");
        for (channel, stored) in [(&own, true), (&picked, false), (&restaged, true)] {
            let expected = match stored {
                true => Err(SpaceError::SeqConcurrent { space: seq.sid }),
                false => Ok(()),
            };
            assert_eq!(later.claim(channel, ClaimRole::Data), expected, "{stored}");
        }
    }

    /// Added by decision 102 (U5, F18): `SeqConcurrent` after a pick
    /// restages in DR-75 order. The first staging fails when its pick does not put the DR-75
    /// first record first. That chance is 1/2 in each run, so no run restages with a chance of
    /// 2^-64.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_seq_concurrent_after_a_pick_restages_in_dr75_order() {
        let produce_source = pick_source();
        let source = RSpaceOperationSource::Produce(&produce_source);
        let seq = NativeSpace {
            sid: [8; SID_LEN],
            durability: Durability::Ephemeral,
        };
        let own = namespace::gprivate(namespace::data_channel(
            seq,
            &CollectionKey::from_bytes(vec![1]).expect("a key"),
        ));
        let op = SpaceOp::Produce(ProduceOp {
            space: seq,
            ..send(3)
        });
        let job = SpaceJob::of(&op);
        let mut restaged = 0usize;
        for _ in 0..RESTAGE_RUNS {
            let (Fixture { space, env }, ch) = seq_fixture(seq).await;
            let mut calls = 0usize;
            let mut restage = None::<(Vec<usize>, Vec<usize>)>;
            let claim_own = |claims: &mut SeqClaims| claims.claim(&own, ClaimRole::Data);
            seq_plan(&env, seq, &ch, op.clone(), true, claim_own, |cx| {
                calls += 1;
                let canonical = cx.canonical_data_order(ch.data())?;
                let order = cx.pick_data_order(ch.data(), source)?;
                match (calls, order.first() == canonical.first()) {
                    (1, false) => Err(SpaceError::SeqConcurrent { space: seq.sid }),
                    (1, true) => {
                        cx.store(record_of(&job, 3), false)?;
                        Ok(None)
                    }
                    (_, _) => {
                        restage = Some((order, canonical));
                        cx.store(record_of(&job, 3), false)?;
                        Ok(None)
                    }
                }
            })
            .await
            .expect("the DR-75 staging commits");
            match (calls, restage) {
                (1, None) => {}
                (2, Some((order, canonical))) => {
                    assert_eq!(order, canonical, "the restage reads the DR-75 order");
                    restaged += 1;
                }
                (calls, restage) => panic!("R-A restages once: {calls} calls, {restage:?}"),
            }
            assert_eq!(
                space.get_data(ch.data()).await.len(),
                3,
                "the record is stored once"
            );
        }
        assert!(restaged >= 1, "R-A restaged in no run");
    }

    /// Added by decision 102 (plan v4 C4.4, rules CR-6 and CR-5) and rule R3 of the replay
    /// design: in rigged replay a staging that the record ends keeps its staged prefix, and the
    /// re-issue is `None`. The prefix commits when a stage call answers `RecordEnded`: after the
    /// anchor of the plan (rule R0), or after the anchor and the first store.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_engine_record_end_commits_the_followed_prefix() {
        for (stages, events, stored) in [
            (1, &ANCHOR[..], Vec::new()),
            (2, &["consume C", "comm C", "produce D"][..], vec![(
                0,
                vec![int(1)],
                false,
            )]),
        ] {
            let Fixture { space, env } = fixture().await;
            let txn = scripted(&env, None, Some(stages)).await;
            let outcome = run_test_plan(&env, txn, false, |cx| {
                cx.store(record_of(&plan_job(), 1), false)?;
                cx.store(record_of(&plan_job(), 2), false)?;
                Err(SpaceError::Inconsistent(
                    "the record ends before this error",
                ))
            })
            .await
            .expect("the followed prefix commits");
            assert!(outcome.reissue.is_none(), "{stages}");
            assert_eq!(
                labels(&space.take_event_log().await),
                owned(events),
                "{stages}"
            );
            assert_eq!(records(&space).await, stored, "{stages}");
        }
    }

    /// Added by decision 102 (plan v4 C4.4): `run_with` ends its staging at the record end as
    /// `run_plan` does. The anchor and the bump of a send follow their rows, the store answers
    /// `RecordEnded`, and the transaction commits the anchor and the bump alone, with no fire and
    /// no re-issue.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_collection_record_end_commits_the_followed_prefix() {
        let Fixture { space, env } = fixture().await;
        produce(&env, send(1)).await;
        space.take_event_log().await;
        let mut opened =
            begin_collection(&HashMapOuter, &env, SPACE, &key_of(&channel()), &channel())
                .await
                .expect("phase A");
        opened.txn = Box::new(ScriptedReplay {
            inner: opened.txn,
            comms: None,
            stages: Some(3),
            // Added by decision 102 (plan v4 C5.3): no per-source rows.
            rows: Vec::new(),
        });
        let outcome =
            prepare_collection_op(&Queue::default(), &env, opened, SpaceOp::Produce(send(2)))
                .await
                .expect("the operation prepares")
                .commit()
                .await
                .expect("the bump commits");
        assert!(outcome.fires.is_empty());
        assert!(outcome.reissue.is_none());
        assert_eq!(labels(&space.take_event_log().await), bumped(&[]));
        assert_eq!(records(&space).await, vec![(0, vec![int(1)], false)]);
    }

    /// Added by plan v4 errata (V4-19, rule CR-6): UT-1. A record end inside the STEP bump of a
    /// produce or a consume keeps the followed take in the staged record, after the anchor of the
    /// job (rule R0). The transaction commits the anchor and the take, with no fire and no
    /// re-issue.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_collection_record_end_inside_the_step_bump_commits_the_take() {
        let ch = channels();
        for (case, op) in [
            ("produce", SpaceOp::Produce(send(2))),
            ("consume", SpaceOp::Consume(receive("k", any()))),
        ] {
            let Fixture { space, env } = fixture().await;
            produce(&env, send(1)).await;
            space.take_event_log().await;
            let mut opened =
                begin_collection(&HashMapOuter, &env, SPACE, &key_of(&channel()), &channel())
                    .await
                    .expect("phase A");
            opened.txn = Box::new(ScriptedReplay {
                inner: opened.txn,
                comms: None,
                stages: Some(2),
                // Added by decision 102 (plan v4 C5.3): no per-source rows.
                rows: Vec::new(),
            });
            let outcome = prepare_collection_op(&Queue::default(), &env, opened, op)
                .await
                .expect("the operation prepares")
                .commit()
                .await
                .expect("the take commits");
            assert!(outcome.fires.is_empty(), "{case}");
            assert!(outcome.reissue.is_none(), "{case}");
            assert_eq!(
                labels(&space.take_event_log().await),
                owned(&["consume C", "comm C", "consume K", "comm K"]),
                "{case}"
            );
            assert!(counter(&space, ch.counter()).await.is_empty(), "{case}");
            assert_eq!(counter(&space, ch.space_counter()).await, vec![1], "{case}");
            assert_eq!(
                records(&space).await,
                vec![(0, vec![int(1)], false)],
                "{case}"
            );
            assert!(waiters(&space).await.is_empty(), "{case}");
        }
    }

    /// Added by plan v4 errata (V4-19, rule CR-6): UT-2. A record end inside the OPEN bump of the
    /// first operation on a collection keeps the followed prefix of the bump in the staged
    /// record, after the anchor of the job (rule R0): the take of the space counter, or the take
    /// and its put. The transaction commits the anchor and that prefix, with no fire and no
    /// re-issue.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_collection_record_end_inside_the_open_bump_commits_its_prefix() {
        let ch = channels();
        for (stages, events, space_values) in [
            (
                2,
                &["consume C", "comm C", "consume S", "comm S"][..],
                Vec::<i64>::new(),
            ),
            (
                3,
                &["consume C", "comm C", "consume S", "comm S", "produce S"][..],
                vec![1],
            ),
        ] {
            let Fixture { space, env } = fixture().await;
            let mut opened =
                begin_collection(&HashMapOuter, &env, SPACE, &key_of(&channel()), &channel())
                    .await
                    .expect("phase A");
            opened.txn = Box::new(ScriptedReplay {
                inner: opened.txn,
                comms: None,
                stages: Some(stages),
                // Added by decision 102 (plan v4 C5.3): no per-source rows.
                rows: Vec::new(),
            });
            let outcome =
                prepare_collection_op(&Queue::default(), &env, opened, SpaceOp::Produce(send(1)))
                    .await
                    .expect("the operation prepares")
                    .commit()
                    .await
                    .expect("the prefix commits");
            assert!(outcome.fires.is_empty(), "{stages}");
            assert!(outcome.reissue.is_none(), "{stages}");
            assert_eq!(
                labels(&space.take_event_log().await),
                owned(events),
                "{stages}"
            );
            assert_eq!(
                counter(&space, ch.space_counter()).await,
                space_values,
                "{stages}"
            );
            assert!(counter(&space, ch.counter()).await.is_empty(), "{stages}");
            assert!(records(&space).await.is_empty(), "{stages}");
        }
    }

    /// Added by plan v4 errata (V4-19, rule CR-6): UT-3. A record end inside `Cx::bump_on`, the
    /// bump of a join touch and of the PathMap token, keeps the followed prefix of the bump in
    /// the staged record, after the anchor of the plan (rule R0), and the plan commits the
    /// anchor and the prefix: the take of a STEP bump, or the take, or the take and its put, of
    /// an OPEN bump. The sends `sends` run before the plan.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_engine_record_end_inside_bump_on_commits_its_prefix() {
        let ch = channels();
        let random = Blake2b512Random::create_from_bytes(b"touch");
        for (sends, events, space_values, stages) in [
            // STEP: a send opened the collection.
            (
                &[1][..],
                &["consume C", "comm C", "consume K", "comm K"][..],
                vec![1],
                2,
            ),
            // OPEN: the first bump of the collection.
            (
                &[][..],
                &["consume C", "comm C", "consume S", "comm S"][..],
                Vec::<i64>::new(),
                2,
            ),
            (
                &[][..],
                &["consume C", "comm C", "consume S", "comm S", "produce S"][..],
                vec![1],
                3,
            ),
        ] {
            let Fixture { space, env } = fixture().await;
            for value in sends {
                produce(&env, send(*value)).await;
            }
            space.take_event_log().await;
            let txn = scripted(&env, None, Some(stages)).await;
            let outcome = run_test_plan(&env, txn, false, |cx| {
                cx.bump_on(ch.counters(), &random)?;
                Ok(None)
            })
            .await
            .expect("the followed prefix commits");
            let case = format!("{sends:?} {stages}");
            assert!(outcome.fires.is_empty(), "{case}");
            assert!(outcome.reissue.is_none(), "{case}");
            assert_eq!(
                labels(&space.take_event_log().await),
                owned(events),
                "{case}"
            );
            assert_eq!(
                counter(&space, ch.space_counter()).await,
                space_values,
                "{case}"
            );
            assert!(counter(&space, ch.counter()).await.is_empty(), "{case}");
        }
    }

    /// Added by plan v4 errata (V4-19, rule CR-6): UT-4, the latent case. A record end inside a
    /// bump that stages after other operations keeps the followed take of the bump in the staged
    /// record. So the receipt of the prefix has the length of the staged record, and `outcome`
    /// accepts it. The bump stages after a store, or after the bump of another touch.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_engine_record_end_inside_a_later_bump_lists_its_take() {
        let ch = channels();
        let random = Blake2b512Random::create_from_bytes(b"touch");
        for (store_first, stages, events, stored, space_values) in [
            (
                true,
                3,
                &["consume C", "comm C", "produce D", "consume S", "comm S"][..],
                vec![(0, vec![int(1)], false)],
                Vec::<i64>::new(),
            ),
            (
                false,
                5,
                &[
                    "consume C",
                    "comm C",
                    "consume S",
                    "comm S",
                    "produce S",
                    "produce K",
                    "consume K",
                    "comm K",
                ][..],
                Vec::new(),
                vec![1],
            ),
        ] {
            let Fixture { space, env } = fixture().await;
            let txn = scripted(&env, None, Some(stages)).await;
            let outcome = run_test_plan(&env, txn, false, |cx| {
                match store_first {
                    true => {
                        cx.store(record_of(&plan_job(), 1), false)?;
                    }
                    false => {
                        cx.bump_on(ch.counters(), &random)?;
                    }
                }
                cx.bump_on(ch.counters(), &random.split_byte(1))?;
                Ok(None)
            })
            .await
            .expect("the followed prefix commits");
            let case = format!("{store_first} {stages}");
            assert!(outcome.fires.is_empty(), "{case}");
            assert!(outcome.reissue.is_none(), "{case}");
            assert_eq!(
                labels(&space.take_event_log().await),
                owned(events),
                "{case}"
            );
            assert_eq!(records(&space).await, stored, "{case}");
            assert_eq!(
                counter(&space, ch.space_counter()).await,
                space_values,
                "{case}"
            );
            assert!(counter(&space, ch.counter()).await.is_empty(), "{case}");
        }
    }

    /// Decision 94: a collection operation holds phase A over its own keys, `C(sid)` included,
    /// from its classification to its commit. So another job of the space waits at phase A, and
    /// the join scope that the first job reads stays current until its commit
    /// (`JoinScopeLock.tla`). The waiting job runs in a task of its own, because a second
    /// transaction in one task fails with `NestedTransaction`. It runs after the commit.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_collection_phase_a_holds_the_other_jobs_of_the_space() {
        let Fixture { space, env } = fixture().await;
        let opened = begin_collection(&HashMapOuter, &env, SPACE, &key_of(&channel()), &channel())
            .await
            .expect("phase A");
        let other = string("other");
        let waiting_env = env.clone();
        let waiting_op = SpaceOp::Produce(send_on(&other, 7, false));
        let mut waiting = tokio::spawn(async move { run(&waiting_env, waiting_op).await });
        tokio::task::yield_now().await;
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(100), &mut waiting)
                .await
                .is_err(),
            "the other job waits at phase A"
        );
        prepare_collection_op(&Queue::default(), &env, opened, SpaceOp::Produce(send(1)))
            .await
            .expect("the operation prepares")
            .commit()
            .await
            .expect("the operation commits");
        waiting
            .await
            .expect("join the other job")
            .expect("the other job runs after the commit");
        assert_eq!(records(&space).await, vec![(0, vec![int(1)], false)]);
        assert_eq!(records_on(&space, &other).await, vec![(
            0,
            vec![int(7)],
            false
        )]);
    }

    /// Added by decision 124 (plan v4 C7.9, ruling RADD 1.7, form (1)): the guard of a list and
    /// the theory on each stored member give one answer through the staged view: with no
    /// theory, with a theory that refutes a stored member, with a theory and no stored member,
    /// and with a theory that gives a lease.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn admits_records_checks_the_theory_on_each_stored_member() {
        use crate::rust::interpreter::spaces::theory::test_theories::{self, TestBehavior};

        fn payload_of(record: &ListParWithRandom) -> Result<ListParWithRandom, SpaceError> {
            Ok(record.clone())
        }

        let stored = Some(send(1).data);
        let cases = [
            (None, vec![stored.clone(), None], true),
            (
                Some(TestBehavior::RefuteMatch),
                vec![stored.clone(), None],
                false,
            ),
            (Some(TestBehavior::RefuteMatch), vec![None], true),
            (
                Some(TestBehavior::Leasing),
                vec![stored.clone(), None],
                true,
            ),
        ];
        for (behavior, members, admitted) in cases {
            let Fixture { env, .. } = fixture().await;
            let checker = behavior.map(|behavior| {
                theory::resolve(&test_theories::identity(behavior)).expect("it resolves")
            });
            let continuation = wrapped("k");
            let matched = send(3).data;
            let mut staged = None;
            staged_plan_with(&env, checker, |cx| {
                staged = Some(cx.admits_records(
                    &continuation,
                    &matched,
                    &members,
                    |member| member.as_ref(),
                    payload_of,
                )?);
                Ok(())
            })
            .await
            .expect("the plan commits");
            assert_eq!(staged, Some(admitted), "the staging with {behavior:?}");
        }
    }

    /// Added by decision 124 (plan v4 C7.11, rule CR-31, ruling RADD 1.3): every push of a staged
    /// row takes one class, so `staged` and `classes` keep one index for each row of a plan with
    /// an anchor, a fire and counter rows (cost mapping C1.1).
    #[tokio::test]
    async fn push_row_keeps_one_index_for_every_push() {
        let Fixture { env, .. } = fixture().await;
        produce(&env, send(1)).await;
        let ch = channels();
        let random = Blake2b512Random::create_from_bytes(b"push row test");
        let mut seen = None;
        staged_plan(&env, |cx| {
            let data = cx.data_channel();
            let candidates = candidates_by_ord(cx)?;
            cx.fire_receive_group(
                vec![data.clone()],
                vec![any()],
                wrapped("k"),
                false,
                BTreeSet::new(),
                candidates,
                1,
            )?;
            cx.bump_on(ch.counters(), &random)?;
            seen = Some((cx.plan.staged.clone(), cx.plan.classes.clone()));
            Ok(())
        })
        .await
        .expect("the plan commits");
        let (staged, classes) = seen.expect("the plan ran");
        assert_eq!(staged, vec![
            Staged::Anchor,
            Staged::Fire,
            Staged::Counter(CounterOp::Take),
            Staged::Counter(CounterOp::Put),
        ]);
        assert_eq!(classes, vec![RowClass::Host; 4]);
    }
}
