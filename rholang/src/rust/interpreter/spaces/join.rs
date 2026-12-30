//! The join engine of the native spaces (P5c, decision 29, joins plan sections 3 to 5).
//!
//! # What the engine runs
//!
//! The drivers of one collection (`generic::offer_head`, `generic::receive_head`, the scan driver
//! and the settle of a stack or a priority queue) see only the waiters of the group `[D(sid,k)]`
//! of their own collection. The join engine runs every operation that a join can reach:
//!
//! * every receive with two or more binds on one space (`SpaceOp::Join`);
//! * every produce, consume or settle whose collection has a join group other than its own;
//! * every settle with a cascade state (`SettleOp::cascade`).
//!
//! [`classify`] decides the route. An operation on a collection without a join group keeps its
//! driver, unless its discipline sets `Discipline::ENGINE_ROUTE` (decision 142).
//!
//! # Scope, then lock, then plan
//!
//! A produce on a joined collection can fire a waiter whose group holds other collections, and a
//! fire can expose heads on those collections. The substrate checks every staged channel against
//! the lock keys, so the engine locks the closure of the collections that the joins connect:
//!
//! ```text
//! PREPARE(op):
//!   opened ← begin over the own collections of op (phase A); the config is read once
//!   match CLASSIFY(op):                                   ▷ under the phase A lock
//!     Single → lock phase B over no more keys; run_with(opened, op)   ▷ the driver
//!     Join(scope) →
//!       lock phase B over scope.lock_keys, in one sorted call
//!       RUN-JOIN(opened, scope, op)
//! ```
//!
//! Every job of a space locks `C(sid)` in phase A, so no other transaction of the space runs
//! between the read of the scope and the phase B lock (decision 94, `JoinScopeLock.tla`). If a
//! plan staged a channel outside the lock keys, the staging would fail with `UnlockedChannel`,
//! deterministically.
//!
//! # The transaction
//!
//! ```text
//! RUN-JOIN(op, scope):
//!   TOUCH each own collection                      ▷ decision 31: bump its counter once
//!   ords ← the order of the operation on each own collection   ▷ decision 43 for a re-issue
//!   if op is a settle job:                         ▷ it has no plan (joins plan 4.10, step 3)
//!     work ← its pending second sends; every collection is dirty
//!     DRAIN-AND-CASCADE; COMMIT
//!   if the discipline cascades: DRAIN-AND-CASCADE over the scope       ▷ the settle before
//!   if stopped, or the transaction is at the round cap: COMMIT   ▷ the operation re-issues
//!   match op:
//!     Produce → OFFER(its datum)
//!     Consume, Join → RECEIVE(its waiter)
//!   DRAIN-AND-CASCADE
//!   COMMIT
//! ```
//!
//! # Windows and searches (joins plan section 3)
//!
//! A waiter `W` parks on its group `G` (the channels of its binds in canonical order, FR-1').
//! `m_W(c)` is the number of positions of `W` on the collection `c`. A bind on `c` binds an entry
//! of the window of `c` ([`JoinWindow`]): the first `m` entries of the head order (queue, stack,
//! cell), the first `m` records of each level that its lane sees (priority queue), or every record
//! in the canonical order of DR-75 (bag, set). An element in flight takes its place in the window
//! of its collection. The binds of one fire bind distinct records, and a set bind claims its whole
//! class (decision 28).
//!
//! ```text
//! GREEDY(W):                                       ▷ decision 37: no backtracking
//!   for each position i in group order:
//!     σ[i] ← the first unclaimed entry of the window of coll(i) that the lane of i sees and
//!            that the pattern of i binds; none → no fire
//!   the guard of W once, over the bound values in bind order
//! SEARCH-PRODUCE(W, x):                            ▷ decision 28: x binds exactly once
//!   W must be at the head of each head-only collection of its group (decision 11)
//!   for each position p on the collection of x, in group order, where x is in the window:
//!     if the pattern of p binds x: σ[p] ← x; GREEDY over the other positions; done when it fills
//! ```
//!
//! # Rule E and the cascade
//!
//! A peek fire removes the non-persistent records that it binds, as the host COMM does, and the
//! same transaction sends each of them again through OFFER, in receipt order (decision 45, Rule
//! E). The element in flight stays in flight after a peek fire and is offered again, whether or
//! not it is persistent (decision 30, as `generic::offer_head` continues with it). A fire on a
//! head-only collection can expose a pair of heads that matches. On a set, a fire can move a
//! class: a class sits at the place of its first member, and when that member leaves while a
//! persistent member stays, the class takes the place of the persistent member (finding F-JF-1).
//! The cascade fires every pair that a fire exposes, with lift and re-offer (`spaces::settle`),
//! oldest first, for the head-only disciplines and for the set (decision 50). A bag needs no
//! cascade, because a removal exposes nothing on a bag. Every fire counts on the one fire count of
//! the transaction (decision 49). At the cap the transaction stops and re-issues one `SettleOp`
//! that carries the pending second sends, the dirty collections and the re-issue of the operation
//! (`CascadeState`).
//!
//! ```text
//! DRAIN-AND-CASCADE:
//!   loop
//!     if stopped: return
//!     if work is not empty:
//!       if the transaction is at the cap: stop; return      ▷ carry, do not search
//!       OFFER(pop(work)); continue
//!     if the discipline is the bag: return                  ▷ a removal exposes nothing
//!     F ← the oldest fireable head of the least dirty collection (every waiter of a set,
//!         in canonical order); none → return
//!     if the transaction is at the cap: stop; return
//!     LIFT-AND-REOFFER(F)
//! ```
//!
//! # The seam of the PathMap store (W4)
//!
//! The engine reaches the discipline and the windows of a store through the trait
//! [`JoinSource`]. P5c implements it for the keyed stores (HashMap, Array, Vector) with
//! [`KeyedSource`]. The PathMap store adds its own source in W4.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::{BindPattern, ListParWithRandom, Par, SealRecordProto, TaggedContinuation};
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::internal::{ConsumeCandidate, Datum};
use rspace_plus_plus::rspace::space_store_handle::{
    canonical_continuation_order, incoming_candidate, RSpaceOperationSource,
};
use rspace_plus_plus::rspace::trace::event::{Consume, Produce};

use super::agent::{
    CascadeState, ConsumeOp, JoinOp, PendingProduce, Prepared, ProduceOp, SettleOp, SpaceEnv,
    SpaceOp, SpaceOutcome, SpaceReissue,
};
use super::anchor::SpaceJob;
use super::counter::CounterChannels;
use super::disciplines::lanes::{Lane, Level};
// Added by decision 138: the query window and the shared guards of a list fire. The engine calls
// the steps of the window through the discipline of its source.
use super::disciplines::query::{
    retire_list_members, EligibleOrder, Flight, ListFire, Mode, QueryWindow, BIND_OUTSIDE_WINDOW,
    LIST_OUTSIDE_WINDOW, RECORD_FROM_SEND_PARAMS,
};
use super::disciplines::scan::{retire_class_on, retire_continuation, same_class};
use super::ephemeral::{ClaimRole, SeqClaims};
use super::errors::SpaceError;
use super::generic::{
    self, operation_ord, peek_set, peek_set_all, receive_candidate, Admission, CollectionTxn, Cx,
    Discipline, GenericSpace, Issuer, JoinWindow, Offered, Ordered, OuterStore, ParCandidate,
    ParDatum, ParWaiter, PlanSpec, ReceiveFire, Side, SideBound, StoreView, StoredMatch,
};
use super::namespace::{self, CollectionKey, NativeSpace, RandomPurpose, ReifiedId};
use super::record::{self, JoinSlot, WaiterPolicy};
use super::settle::{lift_continuation, lift_pattern, settle_operation};
use super::types::config::SpaceConfig;
use crate::rust::interpreter::reified::costs::{FireStep, ReissueCause, FIRE_ROUND_CAP};
use crate::rust::interpreter::spaces::record::bincode_digest;

// ── Routes and scopes ───────────────────────────────────────────────────────────────────────

/// The route of a collection operation (joins plan section 4.1).
#[derive(Clone, Debug, PartialEq)]
pub enum JoinRoute {
    /// The driver of the collection runs the operation (`FamilySpace::run_with`).
    Single,
    /// The join engine runs the operation over the closure of the scope.
    Join(JoinScope),
}

/// One collection of a join closure: its key, its data channel `D(sid,k)` and its counter
/// channel `S(sid,k)`.
#[derive(Clone, Debug, PartialEq)]
pub struct ScopedCollection {
    /// The key of the collection.
    pub key: CollectionKey,
    /// The data channel `D(sid,k)`: the records, the waiters and the join groups.
    pub data: Par,
    /// The counter channel `S(sid,k)`.
    pub counter: Par,
}

/// The closure of a join operation (joins plan section 4.1): the collections that the join
/// groups connect to the own collections of the operation, and the lock keys of the transaction
/// that runs it.
#[derive(Clone, Debug, PartialEq)]
pub struct JoinScope {
    /// The space of the collections.
    pub space: NativeSpace,
    /// Every collection of the closure, the own collections included, in ascending key order.
    pub collections: Vec<ScopedCollection>,
    /// The own collections of the operation: the collections of its binds in canonical group
    /// order, each once, or the collection of a produce, a consume or a settle.
    pub own: Vec<CollectionKey>,
    /// The positions of the binds in canonical group order: `group[j]` is the bind at group
    /// position `j` (FR-1'). A produce, a consume and a settle have the one position 0.
    group: Vec<usize>,
    /// The space counter `S(sid)`.
    space_counter: Par,
    /// `[C(sid), S(sid)]`, then `[S(sid,k), D(sid,k)]` for each collection in ascending key
    /// order.
    lock_keys: Vec<Par>,
    /// True for the scope of a PathMap operation: its collections are the prefixes `q`, keyed
    /// `[0x49] ‖ prefix_key(q)`, whose index channels `I(q)` hold the waiters and the join
    /// groups.
    prefixes: bool,
}

impl JoinScope {
    /// The scope of an operation of a store with a source of its own (joins plan section 9): the
    /// collections of the closure in ascending key order, the own collections, the bind positions
    /// in canonical group order, the space counter and the lock keys.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        space: NativeSpace,
        collections: Vec<ScopedCollection>,
        own: Vec<CollectionKey>,
        group: Vec<usize>,
        space_counter: Par,
        lock_keys: Vec<Par>,
        prefixes: bool,
    ) -> JoinScope {
        JoinScope {
            space,
            collections,
            own,
            group,
            space_counter,
            lock_keys,
            prefixes,
        }
    }

    /// The lock keys of the transaction that runs the operation.
    pub fn lock_keys(&self) -> &[Par] { &self.lock_keys }

    /// True when every collection of the scope is one of `locked`: a transaction that locked
    /// `locked` covers the closure, so the engine runs in it with no escalation.
    pub fn covers(&self, locked: &[CollectionKey]) -> bool {
        if self.collections.len() > locked.len() {
            return false;
        }
        for collection in &self.collections {
            let mut found = false;
            for key in locked {
                if collection.key == *key {
                    found = true;
                    break;
                }
            }
            if !found {
                return false;
            }
        }
        true
    }

    /// The index of the collection `key` in the scope.
    fn index_of_key(&self, key: &CollectionKey) -> Result<usize, SpaceError> {
        self.collections
            .binary_search_by(|collection| collection.key.cmp(key))
            .map_err(|_| SpaceError::Inconsistent("a collection is outside its join scope"))
    }

    /// The index of the collection whose data channel is `channel`: a data channel of the space,
    /// or in the scope of a PathMap operation an index channel `I(q)` of the space, whose key is
    /// `[0x49] ‖ prefix_key(q)`.
    /// Another channel is `Inconsistent`.
    fn index_of_channel(&self, channel: &Par) -> Result<usize, SpaceError> {
        match namespace::reified_id_of(channel) {
            Some(ReifiedId::PathIndex(owner, tail)) if self.prefixes && owner == self.space => self
                .collections
                .binary_search_by(|collection| match collection.key.as_bytes().split_first() {
                    Some((&PREFIX_KEY_TAG, rest)) => rest.cmp(tail),
                    Some((&first, _)) => first.cmp(&PREFIX_KEY_TAG),
                    None => std::cmp::Ordering::Less,
                })
                .map_err(|_| {
                    SpaceError::Inconsistent("a join group holds a collection outside its scope")
                }),
            Some(ReifiedId::Data(owner, tail)) if !self.prefixes && owner == self.space => self
                .collections
                .binary_search_by(|collection| collection.key.as_bytes().cmp(tail))
                .map_err(|_| {
                    SpaceError::Inconsistent("a join group holds a collection outside its scope")
                }),
            _ => Err(SpaceError::Inconsistent(
                "a collection channel is part of a foreign join",
            )),
        }
    }
}

/// The first byte of the scope key of a PathMap prefix: `[0x49] ‖ prefix_key(q)`, so the key of
/// the prefix `ε` is not empty (joins plan section 9).
pub(crate) const PREFIX_KEY_TAG: u8 = 0x49;

/// The channels of the collection `key` of `space` in the outer store `outer`: the counter and
/// the data channel.
pub(crate) fn scoped_collection<S: OuterStore>(
    outer: &S,
    space: NativeSpace,
    key: CollectionKey,
) -> ScopedCollection {
    ScopedCollection {
        data: outer.data_channel(space, &key),
        counter: outer.counter_channel(space, &key),
        key,
    }
}

/// The distinct collections of the binds of the join `op`, in ascending key order.
pub(crate) fn distinct_bind_keys(op: &JoinOp) -> Vec<CollectionKey> {
    let mut keys: BTreeSet<CollectionKey> = BTreeSet::new();
    for bind in &op.binds {
        if !keys.contains(&bind.key) {
            keys.insert(bind.key.clone());
        }
    }
    let mut ordered = Vec::<CollectionKey>::with_capacity(keys.len());
    ordered.extend(keys);
    ordered
}

/// CLASSIFY (joins plan section 4.1): `Single` for a produce, a consume or a settle without a
/// cascade whose data channel holds no join group other than `[D(sid,k)]`, and otherwise `Join`
/// with the closure. Changed by decision 142: every operation of a discipline with
/// `Discipline::ENGINE_ROUTE` takes `Join`.
pub(crate) fn classify<S: OuterStore, D: Discipline>(
    agent: &GenericSpace<S, D>,
    opened: &mut CollectionTxn,
    op: &SpaceOp,
) -> Result<JoinRoute, SpaceError> {
    let always = D::ENGINE_ROUTE
        || match op {
            SpaceOp::Join(_) => true,
            SpaceOp::Settle(settle) => settle.cascade.is_some(),
            SpaceOp::Produce(_) | SpaceOp::Consume(_) => false,
        };
    if !always {
        let data = opened.channels.data();
        let single = match opened.txn.joins(data)? {
            [] => true,
            [group] => group.as_slice() == std::slice::from_ref(data),
            [_, _, ..] => false,
        };
        if single {
            return Ok(JoinRoute::Single);
        }
    }
    join_scope(agent, opened, op).map(JoinRoute::Join)
}

/// The checks of an operation before any staging: the routed key of each bind with the outer
/// store (`OuterStore::check_key`), the payload of a send and the pattern of each bind with the
/// outer store (`OuterStore::check_payload`, `OuterStore::check_patterns`: the unit rules of a
/// HashSet store, P7 HS-2 and HS-3), and the params and the query with the schema of the
/// discipline. A join needs two or more binds, one arrow, and one carried order for each bind
/// when it carries orders.
fn validate<S: OuterStore, D: Discipline>(
    agent: &GenericSpace<S, D>,
    config: &SpaceConfig,
    op: &SpaceOp,
) -> Result<(), SpaceError> {
    let no_params = BTreeMap::new();
    match op {
        SpaceOp::Produce(op) => {
            agent.outer().check_key(config, &op.channel, &op.key)?;
            agent.outer().check_payload(&op.data)?;
            agent.check_params(config, &op.params, None, Some(&op.data))
        }
        SpaceOp::Consume(op) => {
            agent.outer().check_key(config, &op.channel, &op.key)?;
            agent.outer().check_patterns(&op.pattern)?;
            agent.check_params(config, &no_params, op.query.as_ref(), None)
        }
        SpaceOp::Settle(op) => {
            agent.outer().check_key(config, &op.channel, &op.key)?;
            agent.check_params(config, &no_params, None, None)
        }
        SpaceOp::Join(op) => {
            if op.binds.len() < 2 {
                return Err(SpaceError::Inconsistent("a join has fewer than two binds"));
            }
            if op.persistent && op.peek {
                return Err(SpaceError::Inconsistent("a join is persistent and peeks"));
            }
            if let Some(ords) = &op.reissued_ords {
                if ords.len() != op.binds.len() {
                    return Err(SpaceError::Inconsistent(
                        "a re-issued join has not one order for each bind",
                    ));
                }
            }
            for bind in &op.binds {
                agent.outer().check_key(config, &bind.channel, &bind.key)?;
                agent.outer().check_patterns(&bind.pattern)?;
                agent.check_params(config, &no_params, bind.query.as_ref(), None)?;
                // A list is one value of one bind (decision 66): a query bind of a join is in
                // single mode.
                if let (JoinWindow::Query, Some(query)) = (D::JOIN_WINDOW, &bind.query) {
                    if D::Window::is_list_query(query) {
                        return Err(SpaceError::ListModeInJoin);
                    }
                }
            }
            Ok(())
        }
    }
}

/// The positions of the binds of `op` in canonical group order (FR-1'): ascending by the stable
/// hash of the data channel of the collection of each bind, then by bind index. A produce, a
/// consume and a settle have one position.
fn group_order<S: OuterStore>(outer: &S, op: &SpaceOp) -> Result<Vec<usize>, SpaceError> {
    let SpaceOp::Join(join) = op else {
        let mut group = Vec::<usize>::with_capacity(1);
        group.push(0);
        return Ok(group);
    };
    let mut hashed = Vec::<(Blake2b256Hash, usize)>::with_capacity(join.binds.len());
    for (index, bind) in join.binds.iter().enumerate() {
        let data = outer.data_channel(join.space, &bind.key);
        hashed.push((bincode_digest(&data)?, index));
    }
    hashed.sort();
    let mut group = Vec::<usize>::with_capacity(hashed.len());
    group.extend(hashed.into_iter().map(|(_, index)| index));
    Ok(group)
}

/// JOIN-SCOPE (joins plan section 4.1): the checks of the operation, then the closure of the own
/// collections and the seeds under the join groups of their data channels, and the lock keys of
/// the closure. A group channel that is not a data channel of the space is `Inconsistent`.
fn join_scope<S: OuterStore, D: Discipline>(
    agent: &GenericSpace<S, D>,
    opened: &mut CollectionTxn,
    op: &SpaceOp,
) -> Result<JoinScope, SpaceError> {
    validate(agent, &opened.config, op)?;
    let space = op.space();
    let group = group_order(agent.outer(), op)?;
    let mut own = Vec::<CollectionKey>::with_capacity(group.len());
    let mut seeds: Vec<CollectionKey> = Vec::new();
    match op {
        SpaceOp::Produce(produce) => own.push(produce.key.clone()),
        SpaceOp::Consume(consume) => own.push(consume.key.clone()),
        SpaceOp::Settle(settle) => {
            own.push(settle.key.clone());
            if let Some(cascade) = &settle.cascade {
                let extra = cascade.seeds.len() + cascade.pending.len();
                seeds = Vec::<CollectionKey>::with_capacity(extra);
                for key in &cascade.seeds {
                    seeds.push(key.clone());
                }
                for pending in &cascade.pending {
                    seeds.push(pending.key.clone());
                }
            }
        }
        SpaceOp::Join(join) => {
            for &position in &group {
                let bind = join
                    .binds
                    .get(position)
                    .ok_or(SpaceError::Inconsistent("a group position names no bind"))?;
                let mut seen = false;
                for key in own.iter() {
                    if *key == bind.key {
                        seen = true;
                        break;
                    }
                }
                if !seen {
                    own.push(bind.key.clone());
                }
            }
        }
    }
    let mut todo: BTreeSet<CollectionKey> = BTreeSet::new();
    for key in own.iter().chain(seeds.iter()) {
        if !todo.contains(key) {
            todo.insert(key.clone());
        }
    }
    let mut closure: BTreeMap<CollectionKey, ScopedCollection> = BTreeMap::new();
    while let Some(key) = todo.pop_first() {
        if closure.contains_key(&key) {
            continue;
        }
        let collection = scoped_collection(agent.outer(), space, key.clone());
        let mut reached: Vec<CollectionKey> = Vec::new();
        for group in opened.txn.joins(&collection.data)? {
            for channel in group {
                match namespace::reified_id_of(channel) {
                    Some(ReifiedId::Data(owner, tail)) if owner == space => {
                        let reached_key = CollectionKey::from_bytes(tail.to_vec())
                            .ok_or(SpaceError::Inconsistent("a collection key is empty"))?;
                        reached.push(reached_key);
                    }
                    _ => {
                        return Err(SpaceError::Inconsistent(
                            "a collection channel is part of a foreign join",
                        ))
                    }
                }
            }
        }
        closure.insert(key, collection);
        for reached_key in reached {
            if closure.contains_key(&reached_key) {
                continue;
            }
            if !todo.contains(&reached_key) {
                todo.insert(reached_key);
            }
        }
    }
    let lock_length = closure.len() * 2 + 2;
    let mut lock_keys = Vec::<Par>::with_capacity(lock_length);
    lock_keys.push(opened.channels.config().clone());
    lock_keys.push(opened.channels.space_counter().clone());
    let mut collections = Vec::<ScopedCollection>::with_capacity(closure.len());
    for (_, collection) in closure {
        lock_keys.push(collection.counter.clone());
        lock_keys.push(collection.data.clone());
        collections.push(collection);
    }
    let space_counter = opened.channels.space_counter().clone();
    Ok(JoinScope::new(
        space,
        collections,
        own,
        group,
        space_counter,
        lock_keys,
        false,
    ))
}

/// RUN-JOIN (joins plan section 4.2): the transaction of the join engine for `op` over the
/// closure `scope`, in the open transaction `opened`, whose lock keys cover the closure.
pub(crate) fn run_join<S: OuterStore, D: Discipline>(
    agent: &GenericSpace<S, D>,
    env: &SpaceEnv,
    opened: CollectionTxn,
    scope: JoinScope,
    op: SpaceOp,
) -> Result<Prepared<SpaceOutcome>, SpaceError> {
    let source: KeyedSource<'_, S, D> = KeyedSource {
        outer: std::marker::PhantomData,
        discipline: agent.discipline(),
    };
    run_join_with(env, opened, scope, op, &source)
}

/// RUN-JOIN with the store seam `source` (joins plan section 9): the transaction of the join
/// engine for `op` over the closure `scope`, in the open transaction `opened`, whose lock keys
/// cover the closure. The keyed stores run it with a `KeyedSource`.
pub(crate) fn run_join_with<Src: JoinSource>(
    env: &SpaceEnv,
    opened: CollectionTxn,
    scope: JoinScope,
    op: SpaceOp,
    source: &Src,
) -> Result<Prepared<SpaceOutcome>, SpaceError> {
    let CollectionTxn {
        txn,
        config,
        declared,
        ..
    } = opened;
    let first = scope.own.first().ok_or(SpaceError::Inconsistent(
        "a join scope has no own collection",
    ))?;
    let own_index = scope.index_of_key(first)?;
    let data = &scope
        .collections
        .get(own_index)
        .ok_or(SpaceError::Inconsistent(
            "a collection is outside its join scope",
        ))?
        .data;
    // TH-5: the theory admits the values of a send before any staging or bump.
    let admission = Admission::of(&config, &op)?;
    // Decision 102 (plan v4 C4.3, rule CR-14, U5): only a discipline that picks at random reads
    // the bound of its data side for R-A.
    let random_picks = source.random_picks();
    let bounded = match random_picks {
        true => source.bound(&config, Side::Data)?.is_some(),
        false => false,
    };
    // SQ-3: a send claims the home of its datum. A receive and a join claim their own
    // collections (`claim_own`).
    let home = match &op {
        SpaceOp::Produce(produce) => Some(namespace::gprivate(namespace::data_channel(
            produce.space,
            &produce.key,
        ))),
        SpaceOp::Consume(_) | SpaceOp::Join(_) | SpaceOp::Settle(_) => None,
    };
    let spec = PlanSpec {
        data,
        config: &config,
        declared,
        admission,
        random_picks,
        bounded,
        // Added by decision 138: the discipline of the source gives the commit capture.
        capture: <Src::Discipline as Discipline>::commit_capture(&config),
    };
    // Changed by decision 102 (plan v4 C4.3, rule CR-14) and rule R7: `run_plan` can stage the
    // operation again. Each restage first resets the state that the source keeps for one
    // staging (F6).
    let mut staged = false;
    generic::run_plan(
        env,
        txn,
        spec,
        op,
        |claims| claim_own(claims, &scope, home.as_ref()),
        |cx, op| {
            match staged {
                true => source.restart(),
                false => staged = true,
            }
            let engine = Engine::new(source, &scope, &op, cx.config())?;
            engine.run(cx, op)
        },
    )
}

/// SQ-3 (P7): claims the own channels of a program operation on a `seq` space in row 0 (rule
/// CR-24). A send claims the home `home` of its datum. That is the data channel `D(sid, key)` of
/// its key, or of its path in a PathMap space. A receive or a join claims each own collection as
/// a waiter channel: `D(sid, k)` of a keyed store, `I(sid, q)` of a PathMap prefix. A settle job
/// is internal, so `run_plan` opens no claims for it.
fn claim_own(
    claims: &mut SeqClaims,
    scope: &JoinScope,
    home: Option<&Par>,
) -> Result<(), SpaceError> {
    match home {
        Some(home) => claims.claim(home, ClaimRole::Data),
        None => {
            for key in &scope.own {
                let index = scope.index_of_key(key)?;
                let collection = scope
                    .collections
                    .get(index)
                    .ok_or(SpaceError::Inconsistent(
                        "a collection is outside its join scope",
                    ))?;
                claims.claim(&collection.data, ClaimRole::Waiter)?;
            }
            Ok(())
        }
    }
}

// ── The seam of a store ─────────────────────────────────────────────────────────────────────

/// Where an entry of a window is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EntryAt {
    /// The record at this index of the staged view of the data channel of its collection.
    Stored(usize),
    /// The element in flight.
    Incoming,
}

/// An entry of a window (joins plan section 3.2): where it is, and its level in a priority
/// queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    /// Where the entry is.
    pub at: EntryAt,
    /// The level of the record in a priority queue, and `None` in every other discipline.
    pub level: Option<Level>,
}

/// How an element in flight enters the head order of its side (joins plan section 3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Placement {
    /// A fresh element: the head of its side when `Discipline::reaches_head` says so, else the
    /// tail.
    Fresh,
    /// An element with a carried order: a re-issued persistent element (decision 43) or a second
    /// send. It takes its place by `Discipline::precedes`.
    Carried,
}

/// An element in flight: the datum of a produce, a second send of Rule E, or a record that the
/// cascade lifted or re-offers.
pub(crate) struct Incoming {
    /// The index of its collection in the scope.
    pub coll: usize,
    /// The record: the envelope, then the payload.
    pub record: ListParWithRandom,
    /// The payload without the envelope, for matching.
    pub payload: ListParWithRandom,
    /// The identity of its produce.
    pub source: Produce,
    /// True for a persistent element.
    pub persist: bool,
    /// The order of its envelope.
    pub ord: i64,
    /// Its level in a priority queue.
    pub level: Option<Level>,
    /// How it enters the head order of the records.
    pub placement: Placement,
    /// True for the element of the operation.
    pub own: bool,
    /// True when the element is stored nowhere: a fire that does not spend it leaves it in
    /// flight. A persistent record that the cascade re-offers stays stored, so it is not in
    /// flight.
    pub in_flight: bool,
    /// The depth of the marker that a peek COMM removed, for a second send of a PathMap datum
    /// (joins plan section 9): a store of the element restores that marker instead. A keyed
    /// store always carries `None`.
    pub restore: Option<u8>,
}

impl Incoming {
    /// Added by decision 102 (plan v4 C7.22, rule CR-19 case 3): the datum that a fire of the
    /// element offers. An element in flight is [`Offered::InFlight`]. A persistent record that
    /// the cascade re-offers stays stored, so it is [`Offered::StoredPersistent`], and its fire
    /// is not the job's own (`SpaceJob::owns_first_reoffer`).
    pub(crate) fn offered(&self) -> Offered {
        match self.in_flight {
            true => Offered::InFlight,
            false => Offered::StoredPersistent,
        }
    }

    /// Added by decision D17: who issues the record of a store or of a fire of the element. The
    /// plan issues the element of the operation and a stored persistent record that the cascade
    /// re-offers. A second send and a lifted record are removed records that the transaction
    /// issues again (`Issuer::Removed`).
    pub(crate) fn issuer(&self) -> Issuer {
        match (self.own, self.in_flight) {
            (true, _) | (false, false) => Issuer::Plan,
            (false, true) => Issuer::Removed,
        }
    }
}

/// What a bound entry claims, so that no other bind of the fire binds it (decision 28): one
/// record, or one class of a set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Claim {
    /// The record at `at` of the collection `coll`.
    Record { coll: usize, at: EntryAt },
    /// The class `key` of the collection `coll`, with the hash of the key (DR-90).
    Class {
        coll: usize,
        key: Vec<u8>,
        hash: Blake2b256Hash,
    },
}

/// A stored waiter of a collection: its group and its index in the waiters of the group, with
/// the source hash of its consume, which tells it apart.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WaiterRef {
    /// The channels of its group, in group order.
    pub group: Vec<Par>,
    /// Its index in the waiters of the group in the staged view.
    pub index: usize,
    /// The source hash of its consume.
    pub source: Blake2b256Hash,
}

/// A stored entry of a window as a bind sees it (joins plan section 9).
pub(crate) struct StoredEntry {
    /// The payload of the entry, for matching.
    pub(crate) payload: ListParWithRandom,
    /// True for a persistent entry.
    pub(crate) persist: bool,
    /// What the entry claims (decision 28).
    pub(crate) claim: Claim,
    /// Added by decision 103 (decision 118, rule CR-9): the claim of this record alone. Every
    /// non-persistent entry claims it when it binds, and a non-persistent set member claims its
    /// class too. A persistent entry claims nothing.
    pub(crate) record: Claim,
}

/// The fire sites of the engine that spend stored entries (joins plan section 9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FireSite {
    /// A produce-side fire of the element in flight (OFFER).
    Offer,
    /// A consume-side fire of a join waiter of the operation (RECEIVE).
    Join,
    /// A consume-side fire of a single-bind waiter of the operation (RECEIVE). Changed by
    /// decision 101 (rule CR-13): the fire binds one entry over `[D]`, the first member in DR-75
    /// order of a set class, and RETIRE-SET-BINDS retires the other members of the class after
    /// it.
    Single,
    /// A fire of a stored pair by the cascade (LIFT-AND-REOFFER).
    Cascade,
}

/// Added by decision 102 (plan v4 C5.3, rules CR-1, CR-3 and CR-30 F3): the order of a window.
/// A receive and an offer pick with the source of the operation that their fire stages. The
/// cascade search and the membership test of SEARCH-PRODUCE keep DR-75.
#[derive(Clone, Copy, Debug)]
pub(crate) enum WindowOrder<'s> {
    Canonical,
    Pick(RSpaceOperationSource<'s>),
}

impl<'s> WindowOrder<'s> {
    /// Added by decision 124 (J1 review D4, L4): the order of a search that picks with the
    /// produce `source`, or DR-75 when the source of the windows builds no produce
    /// ([`JoinSource::WINDOWS_READ_ORDER`]).
    fn of_produce(source: Option<&'s Produce>) -> WindowOrder<'s> {
        match source {
            Some(source) => WindowOrder::Pick(RSpaceOperationSource::Produce(source)),
            None => WindowOrder::Canonical,
        }
    }

    /// Added by decision 102 (plan v4 C5.3): the order of the eligible records of a query bind,
    /// with the same name.
    fn eligible(self) -> EligibleOrder<'s> {
        match self {
            WindowOrder::Canonical => EligibleOrder::Canonical,
            WindowOrder::Pick(source) => EligibleOrder::Pick(source),
        }
    }
}

/// Added by decision 103 (decision 118 E1, rule CR-8, plan v4:1130-1134): `window` with the
/// element in flight first, and the other entries in their order.
pub(crate) fn x_first(window: Vec<Entry>) -> Vec<Entry> {
    let mut ordered = Vec::<Entry>::with_capacity(window.len());
    ordered.extend(
        window
            .iter()
            .filter(|entry| matches!(entry.at, EntryAt::Incoming))
            .copied(),
    );
    ordered.extend(
        window
            .iter()
            .filter(|entry| !matches!(entry.at, EntryAt::Incoming))
            .copied(),
    );
    ordered
}

/// Added by decision 102 (plan v4 C5.3) and decision 124 (LP-1, L5; J1 ruling 3): the waiters
/// `waiters` of the data channel `channel`, which `union_order` gives in the canonical order of
/// DR-75 of the union of its join groups, in the order of a pick of the operation `source`
/// ([`Cx::pick_union_order`]).
pub(crate) fn pick_waiters(
    cx: &mut Cx<'_, '_>,
    channel: &Par,
    waiters: Vec<WaiterRef>,
    source: RSpaceOperationSource<'_>,
) -> Result<Vec<WaiterRef>, SpaceError> {
    let groups: Vec<Vec<Par>> = cx.joins_on(channel)?.to_vec();
    let mut union = Vec::<(usize, usize)>::with_capacity(waiters.len());
    for waiter in &waiters {
        let group = groups
            .iter()
            .position(|group| *group == waiter.group)
            .ok_or(SpaceError::Inconsistent(
                "a waiter names no join group of its channel",
            ))?;
        union.push((group, waiter.index));
    }
    let order = cx.pick_union_order(&groups, &union, source)?;
    let mut slots: Vec<Option<WaiterRef>> = waiters.into_iter().map(Some).collect();
    let mut picked = Vec::<WaiterRef>::with_capacity(order.len());
    for position in order {
        let waiter =
            slots
                .get_mut(position)
                .and_then(Option::take)
                .ok_or(SpaceError::Inconsistent(
                    "a pick names a waiter twice or outside the union",
                ))?;
        picked.push(waiter);
    }
    Ok(picked)
}

/// Marks every collection of `colls` dirty in `dirty`.
pub(crate) fn mark(dirty: &mut [bool], colls: &[usize]) {
    for &coll in colls {
        if let Some(entry) = dirty.get_mut(coll) {
            *entry = true;
        }
    }
}

/// The access of the join engine to a store and its discipline (joins plan section 9). The
/// engine core (the searches, the fires, Rule E, the cascade, the stop and the re-issue) is the
/// same for every store. A source gives the windows, the heads, the waiters and the counters of
/// its collections, and the entries, the elements and the second sends of its records.
pub(crate) trait JoinSource {
    /// Added by decision 128 (kind routing): the discipline of the source. The engine calls the
    /// steps of the window of the source through it.
    type Discipline: Discipline;

    /// The window shape of the discipline.
    fn shape(&self) -> JoinWindow;

    /// The bound of `side` of a collection of a space with the config `config`, or `None` (F15,
    /// P6).
    fn bound(&self, config: &SpaceConfig, side: Side) -> Result<Option<SideBound>, SpaceError>;

    /// Added by decision 102 (plan v4 C4.3): [`Discipline::RANDOM_PICKS`] of the discipline of
    /// the source.
    fn random_picks(&self) -> bool;

    /// Added by decision 124 (J1 review D4, L4): true when the windows of the source read their
    /// [`WindowOrder`], so a search of SEARCH-PRODUCE picks with the produce that its fire
    /// stages. A source whose windows keep DR-75 in both roles answers false. SEARCH-PRODUCE then
    /// builds no produce for the pick and passes [`WindowOrder::Canonical`]. The default is true.
    const WINDOWS_READ_ORDER: bool = true;

    /// Added by decision 102 (plan v4 C4.3, rule CR-14, F6): resets the state that the source
    /// keeps for one staging, before each restage of R-A or of rule R7. The default keeps no
    /// state.
    fn restart(&self) {}

    /// Bumps the counter of the collection `coll` (decision 31) with the random state `random`,
    /// and returns the value before the bump, or `None` for a discipline without a counter. The
    /// take and the put of the bump carry the stored seal of the job (`Cx::bump_on`, cost mapping
    /// C1.3).
    fn touch(
        &self,
        cx: &mut Cx<'_, '_>,
        scope: &JoinScope,
        coll: usize,
        random: &Blake2b512Random,
    ) -> Result<Option<i64>, SpaceError>;

    /// The record of the datum `data` with the order `ord` and the level `level`.
    fn wrap_record(
        &self,
        ord: i64,
        level: Option<Level>,
        data: &ListParWithRandom,
    ) -> Result<ListParWithRandom, SpaceError>;

    /// The order and the level of the record `record`.
    fn record_slots(&self, record: &ListParWithRandom) -> Result<(i64, Option<Level>), SpaceError>;

    /// The payload of the record `record`, for matching.
    fn payload_of(&self, record: &ListParWithRandom) -> Result<ListParWithRandom, SpaceError>;

    /// The slots of a stored waiter whose group has `width` channels: one slot for each group
    /// position.
    fn waiter_slots(&self, waiter: &ParWaiter, width: usize) -> Result<Vec<JoinSlot>, SpaceError>;

    /// The window of `need` binds on the collection `coll` (joins plan section 3.2), with the
    /// element in flight `incoming` at its place when it belongs to `coll`. `pending` are the
    /// second sends that the transaction still owes: a source whose records stay stored while
    /// they are in flight leaves them out of every window (the PathMap source).
    // Added by decision 102 (plan v4 C5.3): eight inputs with `self`.
    #[allow(clippy::too_many_arguments)]
    fn window<V: StoreView>(
        &self,
        view: &mut V,
        scope: &JoinScope,
        coll: usize,
        need: usize,
        incoming: Option<&Incoming>,
        pending: &[Work],
        // Added by decision 102 (plan v4 C5.3): the order of the window.
        order: WindowOrder<'_>,
    ) -> Result<Vec<Entry>, SpaceError>;

    /// The claim of the entry `at` of `coll` with the payload `payload`.
    fn claim(
        &self,
        coll: usize,
        at: EntryAt,
        payload: &ListParWithRandom,
    ) -> Result<Claim, SpaceError>;

    /// The waiters that the element `incoming` meets, in the order in which it meets them: the
    /// head waiter (head-only), the lane heads older first (priority queue), or every waiter in
    /// the canonical order of DR-75 (bag, set).
    fn offer_order(
        &self,
        cx: &mut Cx<'_, '_>,
        scope: &JoinScope,
        incoming: &Incoming,
    ) -> Result<Vec<WaiterRef>, SpaceError>;

    /// The heads of the collection `coll` that a cascade tests, oldest first. A discipline that
    /// scans has none.
    fn cascade_order<V: StoreView>(
        &self,
        view: &mut V,
        scope: &JoinScope,
        coll: usize,
    ) -> Result<Vec<WaiterRef>, SpaceError>;

    /// AT-HEAD (joins plan section 3.3): true when the stored waiter `waiter`, with the slots
    /// `slots`, is the head of the waiters of `coll` in each of its lanes there.
    fn at_head<V: StoreView>(
        &self,
        view: &mut V,
        scope: &JoinScope,
        waiter: &WaiterRef,
        slots: &[JoinSlot],
        colls: &[usize],
        coll: usize,
    ) -> Result<bool, SpaceError>;

    /// AT-HEAD-INCOMING (joins plan section 3.3): true when a waiter that is not stored, with the
    /// slots `slots` over the collections `colls`, reaches the head of the waiters of `coll` in
    /// each of its lanes there. `carried` is the first-round order of a re-issued persistent
    /// waiter (decision 43).
    fn at_head_incoming(
        &self,
        cx: &mut Cx<'_, '_>,
        scope: &JoinScope,
        slots: &[JoinSlot],
        colls: &[usize],
        coll: usize,
        carried: Option<i64>,
    ) -> Result<bool, SpaceError>;

    /// The number of waiters of the collection `coll`, each counted once.
    fn waiter_count(
        &self,
        cx: &mut Cx<'_, '_>,
        scope: &JoinScope,
        coll: usize,
    ) -> Result<usize, SpaceError>;

    /// The class of the payload `payload` in a join window, or `None` when every record is a
    /// class of its own.
    fn class_key(&self, payload: &[Par]) -> Result<Option<Vec<u8>>, SpaceError>;

    /// The stored entry `index` of the window of `coll` as a bind sees it: its payload, its
    /// persistence and its claim. `missing` is the error of an index outside the staged view.
    fn stored_entry<V: StoreView>(
        &self,
        view: &mut V,
        scope: &JoinScope,
        coll: usize,
        index: usize,
        missing: &'static str,
    ) -> Result<StoredEntry, SpaceError>;

    /// The payload of the stored entry `index` of `coll` as its send carried it (P7, TH-6): the
    /// payload that the theory of the space checks after the guard. On a PathMap space it is the
    /// own payload of the datum of the marker, not re-rooted. `missing` is the error of an index
    /// outside the staged view.
    fn stored_payload<V: StoreView>(
        &self,
        view: &mut V,
        scope: &JoinScope,
        coll: usize,
        index: usize,
        missing: &'static str,
    ) -> Result<ListParWithRandom, SpaceError>;

    /// The stored entries of `coll` that a single-bind class fire visits, in canonical order
    /// (F3, F20).
    fn members<V: StoreView>(
        &self,
        view: &mut V,
        scope: &JoinScope,
        coll: usize,
    ) -> Result<Vec<usize>, SpaceError>;

    /// The channel of the produce identity of an element of `coll`.
    fn home<'a>(&'a self, scope: &'a JoinScope, coll: usize) -> Result<&'a Par, SpaceError>;

    /// The element of the stored entry `index` of `coll` that a cascade lifts or re-offers, and
    /// the stored record that the lift removes. `in_flight` is true when the lift removes the
    /// record, so the element is stored nowhere.
    fn stored_element(
        &self,
        cx: &mut Cx<'_, '_>,
        scope: &JoinScope,
        coll: usize,
        index: usize,
        in_flight: bool,
    ) -> Result<(Incoming, ParDatum), SpaceError>;

    /// The second send of Rule E (decision 45) of the stored entry `index` of `coll` that a peek
    /// fire binds as `entry`, or `None` when the entry is persistent.
    fn second_send<V: StoreView>(
        &self,
        view: &mut V,
        scope: &JoinScope,
        coll: usize,
        index: usize,
        entry: &Bound,
    ) -> Result<Option<Work>, SpaceError>;

    /// The identity of the incoming side of a fire of the element `x` at a position on `coll`:
    /// the produce that the fire stages there.
    fn incoming_source<V: StoreView>(
        &self,
        view: &mut V,
        scope: &JoinScope,
        x: &Incoming,
        coll: usize,
    ) -> Result<Produce, SpaceError>;

    /// The data of the incoming side of a fire of the element `x` at a position on `coll`.
    fn incoming_record<V: StoreView>(
        &self,
        view: &mut V,
        scope: &JoinScope,
        x: &Incoming,
        coll: usize,
    ) -> Result<ListParWithRandom, SpaceError>;

    /// True when the element `x` enters the window of `coll`: its own collection, or on a
    /// PathMap space every prefix of its path.
    fn enters(&self, scope: &JoinScope, x: &Incoming, coll: usize) -> Result<bool, SpaceError>;

    /// The payload of the element `x` as a bind on `coll` sees it: its own payload, or on a
    /// PathMap space the payload re-rooted under the suffix of its path below the prefix `coll`.
    fn incoming_payload<'x>(
        &self,
        scope: &JoinScope,
        x: &'x Incoming,
        coll: usize,
    ) -> Result<Cow<'x, ListParWithRandom>, SpaceError>;

    /// True when a refusal by a waiter of the offer order stores the element: the head of a
    /// head-only collection blocks (decision 11). A source whose offer order lists one head for
    /// each of several collections moves on to the next head (the PathMap source).
    fn refusal_blocks(&self) -> bool;

    /// True when every collection of the scope bumps one counter, so a transaction bumps it once
    /// (the token of a PathMap space).
    fn shares_counter(&self) -> bool;

    /// FINISH: the last staging of a transaction before its commit. `changed` is true when the
    /// engine staged a change of state: a store that is not a restore, a park, or the removal of
    /// a stored waiter or of a stored datum that is not persistent. A source adds the changes
    /// that only it stages. A keyed source stages nothing. The PathMap source bumps the token of a
    /// bag or a set space when the transaction changed the state (decision 51).
    fn finish(
        &self,
        cx: &mut Cx<'_, '_>,
        scope: &JoinScope,
        changed: bool,
        random: &Blake2b512Random,
    ) -> Result<(), SpaceError>;

    /// What a fire spends, as `before_fire` records it before the fire moves the bound entries.
    type Spent;

    /// The entries that the side of the element `x` holds, for the capacity check (F15).
    fn held(
        &self,
        cx: &mut Cx<'_, '_>,
        scope: &JoinScope,
        x: &Incoming,
    ) -> Result<usize, SpaceError>;

    /// STORE (joins plan section 4.5): stages the store of the element `x`, and marks in `dirty`
    /// the collections that the store changes. The engine checks the capacity and touches the
    /// collection first. A lifted record that an excluded fire leaves lands again with no check
    /// (decision D18).
    fn land(
        &self,
        cx: &mut Cx<'_, '_>,
        scope: &JoinScope,
        x: Incoming,
        dirty: &mut [bool],
    ) -> Result<(), SpaceError>;

    /// What a fire at `site` spends, recorded before the fire moves its bound entries `bound` on
    /// the positions `colls`. `x` is the element in flight of a produce-side fire. Changed by
    /// decision 101 (rule CR-13): a single-bind fire binds one entry, so its `bound` holds it, and
    /// the `members` argument is retired.
    fn before_fire<V: StoreView>(
        &self,
        view: &mut V,
        scope: &JoinScope,
        site: FireSite,
        colls: &[usize],
        bound: &[Bound],
        x: Option<&Incoming>,
    ) -> Result<Self::Spent, SpaceError>;

    /// Retires after a fire that does not peek what the fire spent, with the random state
    /// `random` and the seal `seal` of its retire continuations, and marks in `dirty` the
    /// collections that the retirement changes. A keyed set retires its bound classes
    /// (RETIRE-SET-BINDS, joins plan section 4.7).
    #[allow(clippy::too_many_arguments)]
    fn retire_spent(
        &self,
        cx: &mut Cx<'_, '_>,
        scope: &JoinScope,
        spent: Self::Spent,
        colls: &[usize],
        random: &Blake2b512Random,
        seal: Option<&SealRecordProto>,
        dirty: &mut [bool],
    ) -> Result<(), SpaceError>;
}

/// The source of the keyed stores (HashMap, Array, Vector) with the discipline `D` (P5c). The
/// scope holds the channels of the collections, so the source needs only the discipline. `S`
/// names the outer store of the family.
pub(crate) struct KeyedSource<'a, S, D> {
    outer: std::marker::PhantomData<&'a S>,
    discipline: &'a D,
}

/// One waiter of a collection with its order and its lanes there.
struct Seat {
    /// The index of its group in the groups of the collection.
    group: usize,
    /// Its index in the waiters of its group.
    index: usize,
    /// The source hash of its consume.
    source: Blake2b256Hash,
    /// Its order in the collection.
    ord: i64,
    /// Its lanes in the collection: one lane for each distinct lane of its positions there, or
    /// the one lane `None` outside a priority queue.
    lanes: Vec<Option<Lane>>,
}

/// The waiters of a collection: the groups of its data channel and one seat for each waiter.
struct Seats {
    groups: Vec<Vec<Par>>,
    seats: Vec<Seat>,
}

impl<S: OuterStore, D: Discipline> KeyedSource<'_, S, D> {
    /// The lane of the slot `slot` in this discipline: `Some` in a priority queue, `None`
    /// otherwise.
    fn lane_of(&self, slot: &JoinSlot) -> Option<Lane> {
        match D::JOIN_WINDOW {
            JoinWindow::Lanes => Some(Lane::of_slot(slot.policy.level())),
            JoinWindow::Head | JoinWindow::Scan | JoinWindow::Classes | JoinWindow::Query => None,
        }
    }

    /// The collection of each channel of `group`.
    fn group_colls(&self, scope: &JoinScope, group: &[Par]) -> Result<Vec<usize>, SpaceError> {
        let mut colls = Vec::<usize>::with_capacity(group.len());
        for channel in group {
            colls.push(scope.index_of_channel(channel)?);
        }
        Ok(colls)
    }

    /// The seats of the waiters of `coll`: each waiter of each join group of its data channel,
    /// with its order and its lanes on `coll`.
    fn seats<V: StoreView>(
        &self,
        view: &mut V,
        scope: &JoinScope,
        coll: usize,
    ) -> Result<Seats, SpaceError> {
        let channel = &collection(scope, coll)?.data;
        let groups: Vec<Vec<Par>> = {
            let joins = view.joins_on(channel)?;
            joins.to_vec()
        };
        let mut seats: Vec<Seat> = Vec::new();
        for (group_index, group) in groups.iter().enumerate() {
            let colls = self.group_colls(scope, group)?;
            let mut positions = Vec::<usize>::with_capacity(colls.len());
            positions.extend(
                colls
                    .iter()
                    .enumerate()
                    .filter(|(_, &other)| other == coll)
                    .map(|(position, _)| position),
            );
            let Some(&first) = positions.first() else {
                return Err(SpaceError::Inconsistent(
                    "a join group of a collection does not hold its channel",
                ));
            };
            let count = view.group_waiters(group)?.len();
            for index in 0..count {
                let (slots, source) = {
                    let waiters = view.group_waiters(group)?;
                    let waiter = waiters.get(index).ok_or(SpaceError::Inconsistent(
                        "a waiter index is outside the staged view",
                    ))?;
                    let slots = self.waiter_slots(waiter, group.len())?;
                    (slots, waiter.source.hash.clone())
                };
                let ord = slot_at(&slots, first)?.ord;
                let mut lanes: Vec<Option<Lane>> = Vec::new();
                for &position in &positions {
                    let slot = slot_at(&slots, position)?;
                    if slot.ord != ord {
                        return Err(SpaceError::Inconsistent(
                            "a waiter has two orders in one collection",
                        ));
                    }
                    let lane = self.lane_of(slot);
                    if !lanes.contains(&lane) {
                        lanes.push(lane);
                    }
                }
                seats.push(Seat {
                    group: group_index,
                    index,
                    source,
                    ord,
                    lanes,
                });
            }
        }
        Ok(Seats { groups, seats })
    }

    /// The head of the seats in the lane `lane` (every seat for `None`): the seat whose order
    /// interacts first by the head rule of the discipline (`head`).
    fn head_seat(&self, seats: &[Seat], lane: Option<Lane>) -> Result<Option<usize>, SpaceError> {
        let mut members = Vec::<usize>::with_capacity(seats.len());
        members.extend(
            seats
                .iter()
                .enumerate()
                .filter(|(_, seat)| lane.is_none() || seat.lanes.contains(&lane))
                .map(|(index, _)| index),
        );
        let mut ordered = Vec::<Ordered<'_, usize>>::with_capacity(members.len());
        for member in &members {
            let seat = seats
                .get(*member)
                .ok_or(SpaceError::Inconsistent("a seat index is outside its list"))?;
            ordered.push(Ordered {
                ord: seat.ord,
                entry: member,
            });
        }
        let head = self.discipline.head(Side::Waiters, &ordered)?;
        Ok(head.and_then(|position| members.get(position).copied()))
    }

    /// The reference of the seat `seat`.
    fn reference(&self, seats: &Seats, seat: usize) -> Result<WaiterRef, SpaceError> {
        let seat = seats
            .seats
            .get(seat)
            .ok_or(SpaceError::Inconsistent("a seat index is outside its list"))?;
        let group = seats
            .groups
            .get(seat.group)
            .ok_or(SpaceError::Inconsistent("a seat names no group"))?;
        Ok(WaiterRef {
            group: group.clone(),
            index: seat.index,
            source: seat.source.clone(),
        })
    }

    /// The lanes of the slots `slots` on the collection `coll` of the positions `colls`, each
    /// once.
    fn lanes_on(&self, slots: &[JoinSlot], colls: &[usize], coll: usize) -> Vec<Option<Lane>> {
        let mut lanes: Vec<Option<Lane>> = Vec::new();
        for (slot, &other) in slots.iter().zip(colls) {
            if other != coll {
                continue;
            }
            let lane = self.lane_of(slot);
            if !lanes.contains(&lane) {
                lanes.push(lane);
            }
        }
        lanes
    }

    /// The order of the place of an element with the order `ord` in a side whose stored orders
    /// are `stored` (joins plan section 3.1): a fresh element is the head when
    /// `Discipline::reaches_head` says so, else the tail. An element with a carried order is
    /// placed after every stored entry that it does not precede. An equal order is
    /// `Inconsistent`.
    fn place(
        &self,
        side: Side,
        placement: Placement,
        ord: i64,
        stored: &[i64],
    ) -> Result<usize, SpaceError> {
        match placement {
            Placement::Fresh => Ok(match self.discipline.reaches_head(side, stored.len()) {
                true => 0,
                false => stored.len(),
            }),
            Placement::Carried => {
                let mut ahead = 0;
                for &other in stored {
                    if other == ord {
                        return Err(SpaceError::Inconsistent(
                            "an element in flight shares its order with a stored entry",
                        ));
                    }
                    if !self.discipline.precedes(side, ord, other)? {
                        ahead += 1;
                    }
                }
                Ok(ahead)
            }
        }
    }

    /// The first `need` entries of `entries` (order, index) in the head order of the discipline:
    /// the head, then the head of the rest, and so on.
    fn head_order(&self, entries: &[(i64, usize)], need: usize) -> Result<Vec<usize>, SpaceError> {
        let rounds = need.min(entries.len());
        let mut taken = Vec::<bool>::with_capacity(entries.len());
        taken.resize(entries.len(), false);
        let mut order = Vec::<usize>::with_capacity(rounds);
        for _ in 0..rounds {
            let mut remaining = Vec::<usize>::with_capacity(entries.len());
            remaining.extend(
                (0..entries.len())
                    .filter(|&position| !taken.get(position).copied().unwrap_or(true)),
            );
            let mut ordered = Vec::<Ordered<'_, usize>>::with_capacity(remaining.len());
            for position in &remaining {
                let (ord, index) = entries.get(*position).ok_or(SpaceError::Inconsistent(
                    "an entry index is outside its list",
                ))?;
                ordered.push(Ordered {
                    ord: *ord,
                    entry: index,
                });
            }
            let Some(head) = self.discipline.head(Side::Data, &ordered)? else {
                break;
            };
            let position = *remaining
                .get(head)
                .ok_or(SpaceError::Inconsistent("a head is outside its list"))?;
            if let Some(mark) = taken.get_mut(position) {
                *mark = true;
            }
            let (_, index) = entries.get(position).ok_or(SpaceError::Inconsistent(
                "an entry index is outside its list",
            ))?;
            order.push(*index);
        }
        Ok(order)
    }

    /// The head window of `need` binds on the records `records` (decision 11): the first `need`
    /// entries of the head order, with `incoming` at its place.
    fn head_window(
        &self,
        records: &[(i64, usize)],
        need: usize,
        incoming: Option<&Incoming>,
    ) -> Result<Vec<Entry>, SpaceError> {
        let order = self.head_order(records, need)?;
        let length = order.len() + 1;
        let mut window = Vec::<Entry>::with_capacity(length);
        window.extend(order.into_iter().map(|index| Entry {
            at: EntryAt::Stored(index),
            level: None,
        }));
        if let Some(x) = incoming {
            let mut ords = Vec::<i64>::with_capacity(records.len());
            ords.extend(records.iter().map(|(ord, _)| *ord));
            let place = self.place(Side::Data, x.placement, x.ord, &ords)?;
            if place < need && place <= window.len() {
                window.insert(place, Entry {
                    at: EntryAt::Incoming,
                    level: None,
                });
                window.truncate(need);
            }
        }
        Ok(window)
    }
}

/// The scoped collection `coll`.
fn collection(scope: &JoinScope, coll: usize) -> Result<&ScopedCollection, SpaceError> {
    scope.collections.get(coll).ok_or(SpaceError::Inconsistent(
        "a collection is outside its join scope",
    ))
}

/// The slot at the group position `position`.
fn slot_at(slots: &[JoinSlot], position: usize) -> Result<&JoinSlot, SpaceError> {
    slots.get(position).ok_or(SpaceError::Inconsistent(
        "a waiter has not one slot for each position",
    ))
}

impl<S: OuterStore, D: Discipline> JoinSource for KeyedSource<'_, S, D> {
    // Added by decision 128 (kind routing).
    type Discipline = D;

    fn shape(&self) -> JoinWindow { D::JOIN_WINDOW }

    fn bound(&self, config: &SpaceConfig, side: Side) -> Result<Option<SideBound>, SpaceError> {
        self.discipline.bound(config, side)
    }

    fn random_picks(&self) -> bool { D::RANDOM_PICKS }

    fn touch(
        &self,
        cx: &mut Cx<'_, '_>,
        scope: &JoinScope,
        coll: usize,
        random: &Blake2b512Random,
    ) -> Result<Option<i64>, SpaceError> {
        if !D::USES_COUNTER {
            return Ok(None);
        }
        let counter = &collection(scope, coll)?.counter;
        let counters = CounterChannels {
            space: &scope.space_counter,
            collection: counter,
        };
        cx.bump_on(counters, random).map(Some)
    }

    fn wrap_record(
        &self,
        ord: i64,
        level: Option<Level>,
        data: &ListParWithRandom,
    ) -> Result<ListParWithRandom, SpaceError> {
        match (D::JOIN_WINDOW, level) {
            (JoinWindow::Lanes, Some(level)) => Ok(record::wrap_pq_datum(ord, level.slot(), data)),
            (JoinWindow::Head | JoinWindow::Scan | JoinWindow::Classes, None) => {
                Ok(record::wrap_datum(ord, data))
            }
            // A record of the query window holds the key of its send (P6, design v3 4.3), so the
            // engine builds it from the params of the send (the record step of the window), never
            // from the data alone.
            (JoinWindow::Query, _) => Err(SpaceError::Inconsistent(RECORD_FROM_SEND_PARAMS)),
            _ => Err(SpaceError::Inconsistent(
                "a record level does not fit its discipline",
            )),
        }
    }

    fn record_slots(&self, record: &ListParWithRandom) -> Result<(i64, Option<Level>), SpaceError> {
        match D::JOIN_WINDOW {
            JoinWindow::Lanes => {
                let (ord, slot) = record::pq_datum_slots(record)?;
                Ok((ord, Some(Level::of_slot(slot))))
            }
            JoinWindow::Head | JoinWindow::Scan | JoinWindow::Classes => {
                Ok((record::datum_ord(record)?, None))
            }
            JoinWindow::Query => Ok((D::Window::record_ord(record)?, None)),
        }
    }

    fn payload_of(&self, record: &ListParWithRandom) -> Result<ListParWithRandom, SpaceError> {
        match D::JOIN_WINDOW {
            JoinWindow::Lanes => Ok(record::unwrap_pq_datum(record)?.datum),
            JoinWindow::Head | JoinWindow::Scan | JoinWindow::Classes => {
                Ok(record::unwrap_datum(record)?.datum)
            }
            JoinWindow::Query => D::Window::payload(record),
        }
    }

    fn waiter_slots(&self, waiter: &ParWaiter, width: usize) -> Result<Vec<JoinSlot>, SpaceError> {
        match width {
            1 => {
                let slot = match D::JOIN_WINDOW {
                    JoinWindow::Lanes => {
                        let (ord, priority) = record::pq_continuation_slots(&waiter.continuation)?;
                        JoinSlot {
                            ord,
                            bind: 0,
                            policy: WaiterPolicy::of_level(priority),
                        }
                    }
                    JoinWindow::Head | JoinWindow::Scan | JoinWindow::Classes => JoinSlot {
                        ord: record::continuation_ord(&waiter.continuation)?,
                        bind: 0,
                        policy: WaiterPolicy::None,
                    },
                    JoinWindow::Query => {
                        let (ord, policy) =
                            record::continuation_policy_slots(&waiter.continuation)?;
                        JoinSlot {
                            ord,
                            bind: 0,
                            policy,
                        }
                    }
                };
                let mut slots = Vec::<JoinSlot>::with_capacity(1);
                slots.push(slot);
                Ok(slots)
            }
            _ => {
                let slots = record::join_continuation_slots(&waiter.continuation)?;
                let lanes_fit = match D::JOIN_WINDOW {
                    JoinWindow::Lanes => true,
                    JoinWindow::Head | JoinWindow::Scan | JoinWindow::Classes => {
                        slots.iter().all(|slot| slot.policy == WaiterPolicy::None)
                    }
                    // A query bind keeps its query map, or Nil without a query.
                    JoinWindow::Query => slots.iter().all(|slot| slot.policy.level().is_none()),
                };
                match (slots.len() == width, lanes_fit) {
                    (true, true) => Ok(slots),
                    _ => Err(SpaceError::Inconsistent(
                        "the slots of a join waiter do not fit its group",
                    )),
                }
            }
        }
    }

    fn window<V: StoreView>(
        &self,
        view: &mut V,
        scope: &JoinScope,
        coll: usize,
        need: usize,
        incoming: Option<&Incoming>,
        _pending: &[Work],
        // Added by decision 102 (plan v4 C5.3): the order of the window.
        order: WindowOrder<'_>,
    ) -> Result<Vec<Entry>, SpaceError> {
        let channel = &collection(scope, coll)?.data;
        let incoming = incoming.filter(|x| x.coll == coll);
        let window = match D::JOIN_WINDOW {
            JoinWindow::Head => {
                let records: Vec<(i64, usize)> = {
                    let stored = view.data_on(channel)?;
                    let mut records = Vec::<(i64, usize)>::with_capacity(stored.len());
                    for (index, datum) in stored.iter().enumerate() {
                        records.push((self.record_slots(&datum.a)?.0, index));
                    }
                    records
                };
                self.head_window(&records, need, incoming)?
            }
            JoinWindow::Lanes => {
                let mut levels: BTreeMap<Level, Vec<(i64, usize)>> = BTreeMap::new();
                {
                    let stored = view.data_on(channel)?;
                    for (index, datum) in stored.iter().enumerate() {
                        let (ord, level) = self.record_slots(&datum.a)?;
                        let level = level.ok_or(SpaceError::Inconsistent(
                            "a record of a priority queue has no level",
                        ))?;
                        levels.entry(level).or_default().push((ord, index));
                    }
                }
                if let Some(x) = incoming {
                    let level = x.level.ok_or(SpaceError::Inconsistent(
                        "an element of a priority queue has no level",
                    ))?;
                    if !levels.contains_key(&level) {
                        levels.insert(level, Vec::new());
                    }
                }
                let mut window = Vec::new();
                for (level, records) in &levels {
                    let in_level = incoming.filter(|x| x.level == Some(*level));
                    let entries = self.head_window(records, need, in_level)?;
                    for entry in entries {
                        window.push(Entry {
                            at: entry.at,
                            level: Some(*level),
                        });
                    }
                }
                window
            }
            // A query bind sees its own eligible records (`Engine::query_bind`). This window of
            // every record is the window of a bind without a query.
            JoinWindow::Scan | JoinWindow::Classes | JoinWindow::Query => {
                // Every stored record is in the window. An element in flight always lies in the
                // window of a scan, so it joins it at the end: no stored record takes its place.
                let order = match (need, order, D::RANDOM_PICKS) {
                    (1, WindowOrder::Pick(source), true) => {
                        view.pick_data_order(channel, source)?
                    }
                    _ => view.canonical_data_order(channel)?,
                };
                let length = order.len() + usize::from(incoming.is_some());
                let mut window = Vec::<Entry>::with_capacity(length);
                window.extend(order.into_iter().map(|index| Entry {
                    at: EntryAt::Stored(index),
                    level: None,
                }));
                if incoming.is_some() {
                    window.push(Entry {
                        at: EntryAt::Incoming,
                        level: None,
                    });
                }
                window
            }
        };
        // Changed by decision 103 (decision 118 E1, rule CR-8): a collection that the group
        // names two or more times puts x first, in every shape.
        match need {
            0 | 1 => Ok(window),
            _ => Ok(x_first(window)),
        }
    }

    fn claim(
        &self,
        coll: usize,
        at: EntryAt,
        payload: &ListParWithRandom,
    ) -> Result<Claim, SpaceError> {
        match D::JOIN_WINDOW {
            JoinWindow::Classes => match self.discipline.join_class_key(&payload.pars)? {
                Some(key) => {
                    let hash = bincode_digest(&key)?;
                    Ok(Claim::Class { coll, key, hash })
                }
                None => Ok(Claim::Record { coll, at }),
            },
            JoinWindow::Head | JoinWindow::Lanes | JoinWindow::Scan | JoinWindow::Query => {
                Ok(Claim::Record { coll, at })
            }
        }
    }

    fn offer_order(
        &self,
        cx: &mut Cx<'_, '_>,
        scope: &JoinScope,
        incoming: &Incoming,
    ) -> Result<Vec<WaiterRef>, SpaceError> {
        match D::JOIN_WINDOW {
            JoinWindow::Head => {
                let seats = self.seats(cx, scope, incoming.coll)?;
                match self.head_seat(&seats.seats, None)? {
                    Some(head) => Ok(vec![self.reference(&seats, head)?]),
                    None => Ok(Vec::new()),
                }
            }
            JoinWindow::Lanes => {
                let level = incoming.level.ok_or(SpaceError::Inconsistent(
                    "an element of a priority queue has no level",
                ))?;
                let seats = self.seats(cx, scope, incoming.coll)?;
                let mut heads: Vec<usize> = Vec::new();
                for lane in level.candidate_lanes().into_iter().flatten() {
                    if let Some(head) = self.head_seat(&seats.seats, Some(lane))? {
                        if !heads.contains(&head) {
                            heads.push(head);
                        }
                    }
                }
                self.oldest_first(&seats, heads)
            }
            JoinWindow::Scan | JoinWindow::Classes | JoinWindow::Query => {
                let order = self.union_order(cx, scope, incoming.coll)?;
                match D::RANDOM_PICKS {
                    true => pick_waiters(
                        cx,
                        &collection(scope, incoming.coll)?.data,
                        order,
                        RSpaceOperationSource::Produce(&incoming.source),
                    ),
                    false => Ok(order),
                }
            }
        }
    }

    fn cascade_order<V: StoreView>(
        &self,
        view: &mut V,
        scope: &JoinScope,
        coll: usize,
    ) -> Result<Vec<WaiterRef>, SpaceError> {
        match D::JOIN_WINDOW {
            JoinWindow::Head => {
                let seats = self.seats(view, scope, coll)?;
                match self.head_seat(&seats.seats, None)? {
                    Some(head) => Ok(vec![self.reference(&seats, head)?]),
                    None => Ok(Vec::new()),
                }
            }
            JoinWindow::Lanes => {
                let seats = self.seats(view, scope, coll)?;
                let mut lanes: Vec<Option<Lane>> = Vec::new();
                for seat in &seats.seats {
                    for lane in &seat.lanes {
                        if !lanes.contains(lane) {
                            lanes.push(*lane);
                        }
                    }
                }
                let mut heads: Vec<usize> = Vec::new();
                for lane in lanes {
                    if let Some(head) = self.head_seat(&seats.seats, lane)? {
                        if !heads.contains(&head) {
                            heads.push(head);
                        }
                    }
                }
                self.oldest_first(&seats, heads)
            }
            // Decision 50: a set cascades over every waiter of the collection, in canonical order,
            // because a class can move when its first member leaves (F-JF-1). A bag needs none.
            // A collection of the query window cascades over its list waiters (decision 66, LM-b),
            // which the engine picks out of every waiter of the collection.
            // Added by decision 102 (plan v4 C5.7): kept DR-75, because the cascade keeps DR-75
            // in both roles (F3, decision 124 L1).
            JoinWindow::Classes | JoinWindow::Query => self.union_order(view, scope, coll),
            JoinWindow::Scan => Ok(Vec::new()),
        }
    }

    fn at_head<V: StoreView>(
        &self,
        view: &mut V,
        scope: &JoinScope,
        waiter: &WaiterRef,
        slots: &[JoinSlot],
        colls: &[usize],
        coll: usize,
    ) -> Result<bool, SpaceError> {
        match D::JOIN_WINDOW {
            JoinWindow::Scan | JoinWindow::Classes | JoinWindow::Query => Ok(true),
            JoinWindow::Head | JoinWindow::Lanes => {
                let seats = self.seats(view, scope, coll)?;
                for lane in self.lanes_on(slots, colls, coll) {
                    let filter = match D::JOIN_WINDOW {
                        JoinWindow::Lanes => lane,
                        JoinWindow::Head
                        | JoinWindow::Scan
                        | JoinWindow::Classes
                        | JoinWindow::Query => None,
                    };
                    let Some(head) = self.head_seat(&seats.seats, filter)? else {
                        return Ok(false);
                    };
                    let seat = seats
                        .seats
                        .get(head)
                        .ok_or(SpaceError::Inconsistent("a seat index is outside its list"))?;
                    if seat.source != waiter.source {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
        }
    }

    fn at_head_incoming(
        &self,
        cx: &mut Cx<'_, '_>,
        scope: &JoinScope,
        slots: &[JoinSlot],
        colls: &[usize],
        coll: usize,
        carried: Option<i64>,
    ) -> Result<bool, SpaceError> {
        match D::JOIN_WINDOW {
            JoinWindow::Scan | JoinWindow::Classes | JoinWindow::Query => Ok(true),
            JoinWindow::Head | JoinWindow::Lanes => {
                let seats = self.seats(cx, scope, coll)?;
                for lane in self.lanes_on(slots, colls, coll) {
                    let filter = match D::JOIN_WINDOW {
                        JoinWindow::Lanes => lane,
                        JoinWindow::Head
                        | JoinWindow::Scan
                        | JoinWindow::Classes
                        | JoinWindow::Query => None,
                    };
                    let reaches = match carried {
                        None => {
                            let queued = seats
                                .seats
                                .iter()
                                .filter(|seat| filter.is_none() || seat.lanes.contains(&filter))
                                .count();
                            self.discipline.reaches_head(Side::Waiters, queued)
                        }
                        Some(ord) => match self.head_seat(&seats.seats, filter)? {
                            None => true,
                            Some(head) => {
                                let head_ord = seats
                                    .seats
                                    .get(head)
                                    .ok_or(SpaceError::Inconsistent(
                                        "a seat index is outside its list",
                                    ))?
                                    .ord;
                                match head_ord == ord {
                                    true => return Err(SpaceError::Inconsistent(
                                        "a re-issued element shares its order with a stored entry",
                                    )),
                                    false => {
                                        self.discipline.precedes(Side::Waiters, ord, head_ord)?
                                    }
                                }
                            }
                        },
                    };
                    if !reaches {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
        }
    }

    fn waiter_count(
        &self,
        cx: &mut Cx<'_, '_>,
        scope: &JoinScope,
        coll: usize,
    ) -> Result<usize, SpaceError> {
        let channel = &collection(scope, coll)?.data;
        let groups: Vec<Vec<Par>> = {
            let joins = cx.joins_on(channel)?;
            joins.to_vec()
        };
        let mut count = 0usize;
        for group in &groups {
            count = count.checked_add(cx.group_waiters(group)?.len()).ok_or(
                SpaceError::Inconsistent("a collection holds too many waiters"),
            )?;
        }
        Ok(count)
    }

    fn class_key(&self, payload: &[Par]) -> Result<Option<Vec<u8>>, SpaceError> {
        self.discipline.join_class_key(payload)
    }

    fn stored_entry<V: StoreView>(
        &self,
        view: &mut V,
        scope: &JoinScope,
        coll: usize,
        index: usize,
        missing: &'static str,
    ) -> Result<StoredEntry, SpaceError> {
        let (payload, persist) = {
            let records = view.data_on(&collection(scope, coll)?.data)?;
            let datum = records
                .get(index)
                .ok_or(SpaceError::Inconsistent(missing))?;
            (self.payload_of(&datum.a)?, datum.persist)
        };
        let claim = self.claim(coll, EntryAt::Stored(index), &payload)?;
        Ok(StoredEntry {
            payload,
            persist,
            claim,
            // Added by decision 103 (decision 118, rule CR-9).
            record: Claim::Record {
                coll,
                at: EntryAt::Stored(index),
            },
        })
    }

    fn stored_payload<V: StoreView>(
        &self,
        view: &mut V,
        scope: &JoinScope,
        coll: usize,
        index: usize,
        missing: &'static str,
    ) -> Result<ListParWithRandom, SpaceError> {
        let records = view.data_on(&collection(scope, coll)?.data)?;
        let datum = records
            .get(index)
            .ok_or(SpaceError::Inconsistent(missing))?;
        self.payload_of(&datum.a)
    }

    fn members<V: StoreView>(
        &self,
        view: &mut V,
        scope: &JoinScope,
        coll: usize,
    ) -> Result<Vec<usize>, SpaceError> {
        // Added by decision 102 (plan v4 C5.7): kept DR-75, because G1 and C5.4 bind the
        // DR-75-first member of a class.
        view.canonical_data_order(&collection(scope, coll)?.data)
    }

    fn home<'a>(&'a self, scope: &'a JoinScope, coll: usize) -> Result<&'a Par, SpaceError> {
        Ok(&collection(scope, coll)?.data)
    }

    fn stored_element(
        &self,
        cx: &mut Cx<'_, '_>,
        scope: &JoinScope,
        coll: usize,
        index: usize,
        in_flight: bool,
    ) -> Result<(Incoming, ParDatum), SpaceError> {
        let datum = {
            let records = cx.data_on(&collection(scope, coll)?.data)?;
            let datum = records.get(index).ok_or(SpaceError::Inconsistent(
                "a bound index is outside the staged view",
            ))?;
            (**datum).clone()
        };
        let (ord, level) = self.record_slots(&datum.a)?;
        let payload = self.payload_of(&datum.a)?;
        let x = Incoming {
            coll,
            record: datum.a.clone(),
            payload,
            source: datum.source.clone(),
            persist: datum.persist,
            ord,
            level,
            placement: Placement::Carried,
            own: false,
            in_flight,
            restore: None,
        };
        Ok((x, datum))
    }

    fn second_send<V: StoreView>(
        &self,
        view: &mut V,
        scope: &JoinScope,
        coll: usize,
        index: usize,
        entry: &Bound,
    ) -> Result<Option<Work>, SpaceError> {
        if entry.persist {
            return Ok(None);
        }
        let record = {
            let records = view.data_on(&collection(scope, coll)?.data)?;
            let datum = records.get(index).ok_or(SpaceError::Inconsistent(
                "a bound index is outside the staged view",
            ))?;
            datum.a.clone()
        };
        Ok(Some(Work {
            coll,
            record,
            persist: false,
            own: false,
            restore: None,
        }))
    }

    fn incoming_source<V: StoreView>(
        &self,
        _view: &mut V,
        _scope: &JoinScope,
        x: &Incoming,
        _coll: usize,
    ) -> Result<Produce, SpaceError> {
        Ok(x.source.clone())
    }

    fn incoming_record<V: StoreView>(
        &self,
        _view: &mut V,
        _scope: &JoinScope,
        x: &Incoming,
        _coll: usize,
    ) -> Result<ListParWithRandom, SpaceError> {
        Ok(x.record.clone())
    }

    fn enters(&self, _scope: &JoinScope, x: &Incoming, coll: usize) -> Result<bool, SpaceError> {
        Ok(coll == x.coll)
    }

    fn incoming_payload<'x>(
        &self,
        _scope: &JoinScope,
        x: &'x Incoming,
        _coll: usize,
    ) -> Result<Cow<'x, ListParWithRandom>, SpaceError> {
        Ok(Cow::Borrowed(&x.payload))
    }

    fn refusal_blocks(&self) -> bool { D::JOIN_WINDOW == JoinWindow::Head }

    fn shares_counter(&self) -> bool { false }

    fn finish(
        &self,
        _cx: &mut Cx<'_, '_>,
        _scope: &JoinScope,
        _changed: bool,
        _random: &Blake2b512Random,
    ) -> Result<(), SpaceError> {
        Ok(())
    }

    type Spent = Vec<Claim>;

    fn held(
        &self,
        cx: &mut Cx<'_, '_>,
        scope: &JoinScope,
        x: &Incoming,
    ) -> Result<usize, SpaceError> {
        Ok(cx.data_on(&collection(scope, x.coll)?.data)?.len())
    }

    fn land(
        &self,
        cx: &mut Cx<'_, '_>,
        scope: &JoinScope,
        x: Incoming,
        dirty: &mut [bool],
    ) -> Result<(), SpaceError> {
        let channel = &collection(scope, x.coll)?.data;
        let issuer = x.issuer();
        cx.store_on(channel, x.record, x.persist, issuer)?;
        mark(dirty, &[x.coll]);
        Ok(())
    }

    fn before_fire<V: StoreView>(
        &self,
        _view: &mut V,
        _scope: &JoinScope,
        site: FireSite,
        _colls: &[usize],
        bound: &[Bound],
        _x: Option<&Incoming>,
    ) -> Result<Vec<Claim>, SpaceError> {
        match site {
            FireSite::Single | FireSite::Offer | FireSite::Join | FireSite::Cascade => {
                Ok(self.class_claims(bound))
            }
        }
    }

    fn retire_spent(
        &self,
        cx: &mut Cx<'_, '_>,
        scope: &JoinScope,
        spent: Vec<Claim>,
        colls: &[usize],
        random: &Blake2b512Random,
        seal: Option<&SealRecordProto>,
        _dirty: &mut [bool],
    ) -> Result<(), SpaceError> {
        if spent.is_empty() {
            return Ok(());
        }
        self.retire_classes(cx, scope, colls, &spent, random, seal)
    }
}

impl<S: OuterStore, D: Discipline> KeyedSource<'_, S, D> {
    /// RETIRE-SET-BINDS (joins plan section 4.7): after a fire of a waiter that does not peek, the
    /// other stored members of each bound set class that are not persistent leave with
    /// single-channel `K_retire` COMMs, in canonical order. `random` is the random state of the
    /// element whose fire retires the classes, and `seal` is the stored seal of the job (cost
    /// mapping C1.3). A discipline without classes retires nothing.
    fn retire_classes(
        &self,
        cx: &mut Cx<'_, '_>,
        scope: &JoinScope,
        colls: &[usize],
        claims: &[Claim],
        random: &Blake2b512Random,
        seal: Option<&SealRecordProto>,
    ) -> Result<(), SpaceError> {
        if D::JOIN_WINDOW != JoinWindow::Classes {
            return Ok(());
        }
        let retire_random = RandomPurpose::Retire.derive(random);
        let mut retired: Vec<Claim> = Vec::new();
        for (claim, &coll) in claims.iter().zip(colls) {
            let Claim::Class { key, hash, .. } = claim else {
                continue;
            };
            if is_claimed(&retired, claim)? {
                continue;
            }
            retired.push(claim.clone());
            retire_class_on(
                cx,
                &collection(scope, coll)?.data,
                key,
                hash,
                &retire_random,
                seal,
                |payload| self.class_key(payload),
            )?;
        }
        Ok(())
    }

    /// The claims of the bound entries `bound`, for RETIRE-SET-BINDS after the fire moved the
    /// entries into its candidates. Only a discipline with classes retires, so the other
    /// disciplines copy nothing.
    fn class_claims(&self, bound: &[Bound]) -> Vec<Claim> {
        if D::JOIN_WINDOW != JoinWindow::Classes {
            return Vec::new();
        }
        let mut claims = Vec::<Claim>::with_capacity(bound.len());
        for entry in bound {
            claims.push(entry.claim.clone());
        }
        claims
    }

    /// Every waiter of the collection `coll`, in the canonical order of DR-75 of the union of its
    /// join groups: a merge of the canonical orders of the groups by the source hash of each
    /// consume (decision 41). Two waiters of distinct groups have distinct consumes, so a tie
    /// across groups is `Inconsistent`.
    fn union_order<V: StoreView>(
        &self,
        view: &mut V,
        scope: &JoinScope,
        coll: usize,
    ) -> Result<Vec<WaiterRef>, SpaceError> {
        let channel = &collection(scope, coll)?.data;
        let groups: Vec<Vec<Par>> = {
            let joins = view.joins_on(channel)?;
            joins.to_vec()
        };
        let mut sequences: Vec<Vec<(Blake2b256Hash, usize)>> = Vec::with_capacity(groups.len());
        for group in &groups {
            // Added by decision 102 (plan v4 C5.7): kept DR-75, because it is the base of the
            // pick in `offer_order`, and `cascade_order` keeps it (F3).
            let order = canonical_continuation_order(view.group_waiters(group)?);
            let waiters = view.group_waiters(group)?;
            let mut sequence = Vec::<(Blake2b256Hash, usize)>::with_capacity(order.len());
            for index in order {
                let waiter = waiters.get(index).ok_or(SpaceError::Inconsistent(
                    "a canonical index is outside the staged view",
                ))?;
                sequence.push((waiter.source.hash.clone(), index));
            }
            sequences.push(sequence);
        }
        // The union of the canonical orders of the groups: a merge by the source hash of
        // each consume. Two waiters of distinct groups have distinct consumes, so a tie
        // across groups is `Inconsistent`.
        let total: usize = sequences.iter().map(Vec::len).sum();
        let mut merged = Vec::<WaiterRef>::with_capacity(total);
        let mut cursors = vec![0usize; sequences.len()];
        for _ in 0..total {
            let mut least: Option<(usize, &Blake2b256Hash)> = None;
            for (group, sequence) in sequences.iter().enumerate() {
                let cursor = cursors.get(group).copied().unwrap_or(usize::MAX);
                let Some((hash, _)) = sequence.get(cursor) else {
                    continue;
                };
                least = match least {
                    None => Some((group, hash)),
                    Some((best, best_hash)) => match hash.cmp(best_hash) {
                        std::cmp::Ordering::Less => Some((group, hash)),
                        std::cmp::Ordering::Greater => Some((best, best_hash)),
                        std::cmp::Ordering::Equal => {
                            return Err(SpaceError::Inconsistent(
                                "two waiters of distinct groups share a consume",
                            ))
                        }
                    },
                };
            }
            let (group, _) = least.ok_or(SpaceError::Inconsistent(
                "a merge of the waiters ran out of waiters",
            ))?;
            let cursor = cursors
                .get_mut(group)
                .ok_or(SpaceError::Inconsistent("a merge cursor is missing"))?;
            let (hash, index) = sequences
                .get(group)
                .and_then(|sequence| sequence.get(*cursor))
                .ok_or(SpaceError::Inconsistent(
                    "a merge cursor is outside its list",
                ))?;
            *cursor += 1;
            let channels = groups
                .get(group)
                .ok_or(SpaceError::Inconsistent("a merge names no group"))?;
            merged.push(WaiterRef {
                group: channels.clone(),
                index: *index,
                source: hash.clone(),
            });
        }
        Ok(merged)
    }

    /// The references of the seats `heads`, in ascending order of the seats (the older first).
    fn oldest_first(
        &self,
        seats: &Seats,
        mut heads: Vec<usize>,
    ) -> Result<Vec<WaiterRef>, SpaceError> {
        let mut keyed = Vec::<(i64, usize)>::with_capacity(heads.len());
        for head in heads.drain(..) {
            let seat = seats
                .seats
                .get(head)
                .ok_or(SpaceError::Inconsistent("a seat index is outside its list"))?;
            keyed.push((seat.ord, head));
        }
        keyed.sort();
        let mut references = Vec::<WaiterRef>::with_capacity(keyed.len());
        for (_, head) in keyed {
            references.push(self.reference(seats, head)?);
        }
        Ok(references)
    }
}

// ── The engine ──────────────────────────────────────────────────────────────────────────────

/// A stored waiter, loaded for a search: where it is, the collection of each position, its slots
/// and its copy.
struct Waiter {
    at: WaiterRef,
    colls: Vec<usize>,
    slots: Vec<JoinSlot>,
    waiting: ParWaiter,
}

/// The waiter of a consume or of a join of the operation, before it fires or parks.
struct NewWaiter {
    /// The channels of its group, in group order.
    group: Vec<Par>,
    /// The collection of each position.
    colls: Vec<usize>,
    /// The slot of each position.
    slots: Vec<JoinSlot>,
    /// The pattern of each position.
    patterns: Vec<BindPattern>,
    /// The continuation record: version 1 for one bind, version 2 for a join.
    continuation: TaggedContinuation,
    /// True for `<=`.
    persist: bool,
    /// The peek set: every position for `<<-`, or empty.
    peeks: BTreeSet<i32>,
    /// The first-round order of each own collection of a re-issued persistent waiter, by scope
    /// index (decision 43).
    carried: Vec<Option<i64>>,
}

/// A bound entry of a search.
#[derive(Clone, Debug)]
pub(crate) struct Bound {
    /// Where the entry is.
    pub(crate) at: EntryAt,
    /// The values that the pattern of its position binds.
    pub(crate) matched: ListParWithRandom,
    /// True for a persistent entry.
    pub(crate) persist: bool,
    /// What the entry claims.
    pub(crate) claim: Claim,
}

/// A second send of Rule E, or the element of the operation, that the transaction still owes.
pub(crate) struct Work {
    /// The index of its collection in the scope.
    pub(crate) coll: usize,
    /// The record: the envelope, then the payload.
    pub(crate) record: ListParWithRandom,
    /// True for a persistent element.
    pub(crate) persist: bool,
    /// True for the element of the operation.
    pub(crate) own: bool,
    /// The depth of the marker that a peek COMM removed, for a second send of a PathMap datum
    /// (joins plan section 9): a store of the element restores that marker instead. A keyed
    /// store always carries `None`.
    pub(crate) restore: Option<u8>,
}

/// A fire that the cascade owes (joins plan section 4.9): a stored pair with one bound entry for
/// each position, or a list waiter of the query window with its list (P6, decision 66, LM-b).
enum Fireable {
    /// A stored pair.
    Pair(Waiter, Vec<Bound>),
    /// A list waiter and the list that it binds.
    List(Waiter, ListFire),
}

/// The state of the element of the operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Own {
    /// The plan has not started: the settle before the plan stopped the transaction.
    NotStarted,
    /// The element is in flight: it re-issues with the operation (decision 43).
    InFlight,
    /// The element is stored, parked or spent.
    Settled,
}

/// The template of the lift pattern.
static LIFT_PATTERN: LazyLock<BindPattern> = LazyLock::new(lift_pattern);

/// Added by decision 138: the query window of the discipline of the join source `Src`
/// (`Discipline::Window`). The engine calls the steps of the window through it. The engine also
/// names the config, the key, the query and the rank of the kind through its associated types.
type Win<Src> = <<Src as JoinSource>::Discipline as Discipline>::Window;

/// The transaction of the join engine.
struct Engine<'r, Src: JoinSource> {
    source: &'r Src,
    scope: &'r JoinScope,
    /// The random state of the operation: its counter continuations take it, and its lifts and
    /// retires derive theirs from it.
    random: Blake2b512Random,
    /// The stored seal of the job (cost mapping C1.3). Each lift and each retire of the engine
    /// carries it.
    seal: Option<SealRecordProto>,
    /// The random state of the lifts, derived once.
    lift_random: Option<Blake2b512Random>,
    /// The bump of each collection of the scope in this transaction: `None` when it is not
    /// touched, `Some(value)` with the value before the bump (or `None` without a counter).
    bumps: Vec<Option<Option<i64>>>,
    /// The bump of the counter that every collection shares, when the source shares one
    /// (`JoinSource::shares_counter`): the transaction bumps it once.
    shared_bump: Option<Option<i64>>,
    /// True when the transaction staged a change of state that the engine sees (`finish`).
    changed: bool,
    /// The collections that the transaction staged on.
    dirty: Vec<bool>,
    /// The second sends that the transaction owes (a stack: the last pushed runs first).
    work: Vec<Work>,
    own: Own,
    own_cause: Option<ReissueCause>,
    own_placement: Placement,
    stop: Option<ReissueCause>,
    /// The order of the operation on each own collection, by scope index.
    ords: Vec<Option<i64>>,
    /// The params of a space of the query window (P6), read once, or `None` for every other
    /// discipline.
    query_config: Option<<Win<Src> as QueryWindow>::Config>,
    /// Added by decision D18: true after a fire site met a fire that the plan may not stage. The
    /// cascade then stops, and the second sends that the transaction owes still run.
    excluded: bool,
}

impl<'r, Src: JoinSource> Engine<'r, Src> {
    fn new(
        source: &'r Src,
        scope: &'r JoinScope,
        op: &SpaceOp,
        config: &SpaceConfig,
    ) -> Result<Self, SpaceError> {
        let query_config = match source.shape() {
            JoinWindow::Query => Some(Win::<Src>::config(config)?),
            JoinWindow::Head | JoinWindow::Lanes | JoinWindow::Scan | JoinWindow::Classes => None,
        };
        // Cost mapping C1.3: the job gives the random state and the stored seal of the operation.
        let SpaceJob {
            random_state, seal, ..
        } = SpaceJob::of(op);
        let width = scope.collections.len();
        let mut bumps = Vec::<Option<Option<i64>>>::with_capacity(width);
        bumps.resize(width, None);
        let mut dirty = Vec::<bool>::with_capacity(width);
        dirty.resize(width, false);
        let mut ords = Vec::<Option<i64>>::with_capacity(width);
        ords.resize(width, None);
        let own_placement = match op {
            SpaceOp::Produce(ProduceOp {
                reissued_ord: Some(_),
                ..
            }) => Placement::Carried,
            SpaceOp::Produce(_) | SpaceOp::Consume(_) | SpaceOp::Settle(_) | SpaceOp::Join(_) => {
                Placement::Fresh
            }
        };
        Ok(Engine {
            source,
            scope,
            random: Blake2b512Random::from_bytes(&random_state),
            seal,
            lift_random: None,
            bumps,
            shared_bump: None,
            changed: false,
            dirty,
            work: Vec::new(),
            own: Own::NotStarted,
            own_cause: None,
            own_placement,
            stop: None,
            ords,
            query_config,
            excluded: false,
        })
    }

    /// True when the discipline cascades: the head-only disciplines (decision 11) and the set
    /// (decision 50). A removal can expose a fire there: a new head, or a set class that moves
    /// when its first member leaves and a persistent member stays (finding F-JF-1). The bag needs
    /// no cascade, because a removal exposes nothing on a bag (`ref_fill_mono` in
    /// `JoinCascade.v`).
    fn cascades(&self) -> bool {
        matches!(
            self.source.shape(),
            JoinWindow::Head | JoinWindow::Lanes | JoinWindow::Classes | JoinWindow::Query
        )
    }

    /// The data channel of the collection `coll`.
    fn channel(&self, coll: usize) -> Result<&'r Par, SpaceError> {
        Ok(&collection(self.scope, coll)?.data)
    }

    /// TOUCH (joins plan section 4.3): bumps the counter of `coll` once in the transaction,
    /// before its first staging.
    fn touch(&mut self, cx: &mut Cx<'_, '_>, coll: usize) -> Result<(), SpaceError> {
        let slot = self.bumps.get(coll).ok_or(SpaceError::Inconsistent(
            "a collection is outside its join scope",
        ))?;
        if slot.is_some() {
            return Ok(());
        }
        let shares = self.source.shares_counter();
        if let (true, Some(bumped)) = (shares, self.shared_bump) {
            if let Some(slot) = self.bumps.get_mut(coll) {
                *slot = Some(bumped);
            }
            return Ok(());
        }
        let bumped = self.source.touch(cx, self.scope, coll, &self.random)?;
        if let Some(slot) = self.bumps.get_mut(coll) {
            *slot = Some(bumped);
        }
        if shares {
            self.shared_bump = Some(bumped);
        }
        Ok(())
    }

    /// TOUCH of every distinct collection of `colls`, in the order of the scope.
    fn touch_all(&mut self, cx: &mut Cx<'_, '_>, colls: &[usize]) -> Result<(), SpaceError> {
        let mut distinct: Vec<usize> = Vec::new();
        for &coll in colls {
            if !distinct.contains(&coll) {
                distinct.push(coll);
            }
        }
        distinct.sort_unstable();
        for coll in distinct {
            self.touch(cx, coll)?;
        }
        Ok(())
    }

    /// Marks every collection of `colls` dirty.
    fn mark_dirty(&mut self, colls: &[usize]) { mark(&mut self.dirty, colls) }

    /// The bump value of the collection `coll` in this transaction.
    fn bumped(&self, coll: usize) -> Result<Option<i64>, SpaceError> {
        match self.bumps.get(coll) {
            Some(Some(bumped)) => Ok(*bumped),
            Some(None) | None => Err(SpaceError::Inconsistent(
                "a collection is staged on before its touch",
            )),
        }
    }

    /// RUN-JOIN.
    fn run(mut self, cx: &mut Cx<'_, '_>, op: SpaceOp) -> Result<Option<SpaceReissue>, SpaceError> {
        let mut own_colls = Vec::<usize>::with_capacity(self.scope.own.len());
        for key in &self.scope.own {
            own_colls.push(self.scope.index_of_key(key)?);
        }
        for &coll in &own_colls {
            self.touch(cx, coll)?;
        }
        let carried = self.carried_ords(&op, &own_colls)?;
        for (&coll, &carried_ord) in own_colls.iter().zip(&carried) {
            let ord = operation_ord(carried_ord, self.bumped(coll)?)?;
            if let Some(slot) = self.ords.get_mut(coll) {
                *slot = Some(ord);
            }
        }
        // A settle job offers the second sends that it carries first, then cascades over the
        // whole scope: it has no plan, so its drain is its settle before the plan (joins plan
        // section 4.10, step 3). Its pending sends are on the work stack before any fire, so a
        // stop at the cap carries them again.
        let mut op = op;
        if let SpaceOp::Settle(settle) = &mut op {
            self.own = Own::Settled;
            if let Some(cascade) = settle.cascade.as_mut() {
                let pending = std::mem::take(&mut cascade.pending);
                let mut work = Vec::<Work>::with_capacity(pending.len());
                for pending in pending.into_iter().rev() {
                    let coll = self.scope.index_of_key(&pending.key)?;
                    work.push(Work {
                        coll,
                        record: pending.record,
                        persist: pending.persist,
                        own: false,
                        restore: pending.restore,
                    });
                }
                self.work = work;
            }
            self.dirty.iter_mut().for_each(|mark| *mark = true);
            self.drain_and_cascade(cx)?;
            return self.commit(cx, op);
        }
        if self.cascades() {
            self.dirty.iter_mut().for_each(|mark| *mark = true);
            self.drain_and_cascade(cx)?;
            if self.stop.is_some() {
                return self.commit(cx, op);
            }
        }
        self.dirty.iter_mut().for_each(|mark| *mark = false);
        // The plan opens below the round cap (decision 49, as `generic::open_plan`). A settle
        // before the plan that fills the transaction leaves the plan no fire, so the operation
        // re-issues as the program issued it, with the order rule of decision 43.
        if cx.rounds().fired() >= FIRE_ROUND_CAP {
            self.stop = Some(ReissueCause::RoundCap);
            return self.commit(cx, op);
        }
        let op = match op {
            SpaceOp::Produce(produce) => {
                self.own = Own::InFlight;
                let coll = *own_colls
                    .first()
                    .ok_or(SpaceError::Inconsistent("a produce has no collection"))?;
                let x = self.own_datum(cx, &produce, coll)?;
                self.offer(cx, x)?;
                SpaceOp::Produce(produce)
            }
            SpaceOp::Consume(consume) => {
                self.own = Own::InFlight;
                let waiter = self.consume_waiter(&consume, &own_colls, &carried)?;
                self.receive(cx, waiter)?;
                SpaceOp::Consume(consume)
            }
            SpaceOp::Join(join) => {
                self.own = Own::InFlight;
                let waiter = self.join_waiter(&join, &own_colls, &carried)?;
                self.receive(cx, waiter)?;
                SpaceOp::Join(join)
            }
            SpaceOp::Settle(_) => {
                return Err(SpaceError::Inconsistent(
                    "a settle job has no plan: it commits after its drain",
                ))
            }
        };
        self.drain_and_cascade(cx)?;
        self.commit(cx, op)
    }

    /// The first-round order of the operation on each own collection `own_colls` (decision 43),
    /// or `None` for a fresh operation. Repeated binds on one collection must carry one order.
    fn carried_ords(
        &self,
        op: &SpaceOp,
        own_colls: &[usize],
    ) -> Result<Vec<Option<i64>>, SpaceError> {
        let mut carried = Vec::<Option<i64>>::with_capacity(own_colls.len());
        match op {
            SpaceOp::Produce(produce) => carried.push(produce.reissued_ord),
            SpaceOp::Consume(consume) => carried.push(consume.reissued_ord),
            SpaceOp::Settle(_) => carried.push(None),
            SpaceOp::Join(join) => {
                carried.resize(own_colls.len(), None);
                if let Some(ords) = &join.reissued_ords {
                    for (bind, ord) in join.binds.iter().zip(ords) {
                        let coll = self.scope.index_of_key(&bind.key)?;
                        let position = own_colls
                            .iter()
                            .position(|&own| own == coll)
                            .ok_or(SpaceError::Inconsistent("a bind is not an own collection"))?;
                        let slot = carried
                            .get_mut(position)
                            .ok_or(SpaceError::Inconsistent("a carried order has no slot"))?;
                        match slot {
                            None => *slot = Some(*ord),
                            Some(other) if *other == *ord => {}
                            Some(_) => {
                                return Err(SpaceError::Inconsistent(
                                    "two binds of one collection carry two orders",
                                ))
                            }
                        }
                    }
                }
            }
        }
        Ok(carried)
    }

    /// The order of the operation on the own collection `coll`.
    fn ord_on(&self, coll: usize) -> Result<i64, SpaceError> {
        self.ords
            .get(coll)
            .copied()
            .flatten()
            .ok_or(SpaceError::Inconsistent("an own collection has no order"))
    }

    /// The datum of the produce `op` in flight, with the order of its collection `coll`.
    fn own_datum(
        &self,
        cx: &mut Cx<'_, '_>,
        op: &ProduceOp,
        coll: usize,
    ) -> Result<Incoming, SpaceError> {
        let ord = self.ord_on(coll)?;
        let level = match self.source.shape() {
            JoinWindow::Lanes => Some(Src::Discipline::send_level(&op.params)?),
            JoinWindow::Head | JoinWindow::Scan | JoinWindow::Classes | JoinWindow::Query => None,
        };
        let record = match self.source.shape() {
            // The record of a send of the query window holds its key (P6, design v3 4.3).
            JoinWindow::Query => {
                let cfg = Win::<Src>::config(cx.config())?;
                Win::<Src>::record(&cfg, &op.params, &op.data)?.0
            }
            JoinWindow::Head | JoinWindow::Lanes | JoinWindow::Scan | JoinWindow::Classes => {
                self.source.wrap_record(ord, level, &op.data)?
            }
        };
        let source = Produce::create(self.source.home(self.scope, coll)?, &record, op.persistent);
        Ok(Incoming {
            coll,
            payload: op.data.clone(),
            record,
            source,
            persist: op.persistent,
            ord,
            level,
            placement: self.own_placement,
            own: true,
            in_flight: true,
            restore: None,
        })
    }

    /// The waiter of the consume `op` on its own collection: one position, a record of version
    /// 1.
    fn consume_waiter(
        &self,
        op: &ConsumeOp,
        own_colls: &[usize],
        carried: &[Option<i64>],
    ) -> Result<NewWaiter, SpaceError> {
        let coll = *own_colls
            .first()
            .ok_or(SpaceError::Inconsistent("a consume has no collection"))?;
        let ord = self.ord_on(coll)?;
        let lane = match self.source.shape() {
            JoinWindow::Lanes => Some(Src::Discipline::receive_lane(&op.query)?),
            JoinWindow::Head | JoinWindow::Scan | JoinWindow::Classes | JoinWindow::Query => None,
        };
        // A waiter of the query window keeps its query in its policy slot (P6, design v3 4.3).
        let query_policy = match self.source.shape() {
            JoinWindow::Query => Some(Win::<Src>::policy_of_query(op.query.as_ref())),
            JoinWindow::Head | JoinWindow::Lanes | JoinWindow::Scan | JoinWindow::Classes => None,
        };
        let continuation = match (lane, &query_policy) {
            (Some(lane), _) => record::wrap_pq_continuation_from_parts(
                ord,
                lane.slot(),
                &op.body,
                &op.guard,
                op.seal.as_ref(),
            )?,
            (None, Some(policy)) => record::wrap_policy_continuation_from_parts(
                ord,
                policy,
                &op.body,
                &op.guard,
                op.seal.as_ref(),
            )?,
            (None, None) => {
                record::wrap_continuation_from_parts(ord, &op.body, &op.guard, op.seal.as_ref())?
            }
        };
        let mut group = Vec::<Par>::with_capacity(1);
        group.push(self.channel(coll)?.clone());
        let mut colls = Vec::<usize>::with_capacity(1);
        colls.push(coll);
        let mut slots = Vec::<JoinSlot>::with_capacity(1);
        slots.push(JoinSlot {
            ord,
            bind: 0,
            policy: match query_policy {
                Some(policy) => policy,
                None => WaiterPolicy::of_level(lane.and_then(Lane::slot)),
            },
        });
        let mut patterns = Vec::<BindPattern>::with_capacity(1);
        patterns.push(op.pattern.clone());
        let mut carried_by_coll = Vec::<Option<i64>>::with_capacity(self.scope.collections.len());
        carried_by_coll.resize(self.scope.collections.len(), None);
        if let (Some(slot), Some(ord)) = (carried_by_coll.get_mut(coll), carried.first()) {
            *slot = *ord;
        }
        Ok(NewWaiter {
            group,
            colls,
            slots,
            patterns,
            continuation,
            persist: op.persistent,
            peeks: peek_set(op.peek),
            carried: carried_by_coll,
        })
    }

    /// The waiter of the join `op`: its positions in canonical group order, a record of version
    /// 2 with one slot for each position.
    fn join_waiter(
        &self,
        op: &JoinOp,
        own_colls: &[usize],
        carried: &[Option<i64>],
    ) -> Result<NewWaiter, SpaceError> {
        let width = self.scope.group.len();
        let mut group = Vec::<Par>::with_capacity(width);
        let mut colls = Vec::<usize>::with_capacity(width);
        let mut slots = Vec::<JoinSlot>::with_capacity(width);
        let mut patterns = Vec::<BindPattern>::with_capacity(width);
        for &position in &self.scope.group {
            let bind = op
                .binds
                .get(position)
                .ok_or(SpaceError::Inconsistent("a group position names no bind"))?;
            let coll = self.scope.index_of_key(&bind.key)?;
            let lane = match self.source.shape() {
                JoinWindow::Lanes => Some(Src::Discipline::receive_lane(&bind.query)?),
                JoinWindow::Head | JoinWindow::Scan | JoinWindow::Classes | JoinWindow::Query => {
                    None
                }
            };
            // A query bind keeps its query in its slot (P6, design v3 4.6).
            let policy = match self.source.shape() {
                JoinWindow::Query => {
                    let policy = Win::<Src>::policy_of_query(bind.query.as_ref());
                    // Added by decision 148: the engine reads the query of each bind before the
                    // waiter parks, as the lanes window reads its lane. A waiter with a query
                    // that the window refuses would fail each later operation on its collections.
                    let cfg = self
                        .query_config
                        .as_ref()
                        .ok_or(SpaceError::Inconsistent(BIND_OUTSIDE_WINDOW))?;
                    Win::<Src>::policy_query(cfg, &policy)?;
                    policy
                }
                JoinWindow::Head | JoinWindow::Lanes | JoinWindow::Scan | JoinWindow::Classes => {
                    WaiterPolicy::of_level(lane.and_then(Lane::slot))
                }
            };
            group.push(self.channel(coll)?.clone());
            colls.push(coll);
            slots.push(JoinSlot {
                ord: self.ord_on(coll)?,
                bind: position,
                policy,
            });
            patterns.push(bind.pattern.clone());
        }
        let continuation = record::wrap_join_continuation_from_parts(
            &slots,
            &op.body,
            &op.guard,
            op.seal.as_ref(),
        )?;
        let peeks = match op.peek {
            true => peek_set_all(width)?,
            false => BTreeSet::new(),
        };
        let mut carried_by_coll = Vec::<Option<i64>>::with_capacity(self.scope.collections.len());
        carried_by_coll.resize(self.scope.collections.len(), None);
        for (&coll, &ord) in own_colls.iter().zip(carried) {
            if let Some(slot) = carried_by_coll.get_mut(coll) {
                *slot = ord;
            }
        }
        Ok(NewWaiter {
            group,
            colls,
            slots,
            patterns,
            continuation,
            persist: op.persistent,
            peeks,
            carried: carried_by_coll,
        })
    }

    /// Loads the stored waiter `at`: its copy, the collection of each position and its slots.
    fn load<V: StoreView>(&self, view: &mut V, at: WaiterRef) -> Result<Waiter, SpaceError> {
        let mut colls = Vec::<usize>::with_capacity(at.group.len());
        for channel in &at.group {
            colls.push(self.scope.index_of_channel(channel)?);
        }
        let waiting = {
            let waiters = view.group_waiters(&at.group)?;
            let waiter = waiters.get(at.index).ok_or(SpaceError::Inconsistent(
                "a waiter index is outside the staged view",
            ))?;
            (**waiter).clone()
        };
        let slots = self.source.waiter_slots(&waiting, at.group.len())?;
        Ok(Waiter {
            at,
            colls,
            slots,
            waiting,
        })
    }

    /// The lanes of the positions of a waiter with the slots `slots`.
    fn lanes(&self, slots: &[JoinSlot]) -> Vec<Option<Lane>> {
        let mut lanes = Vec::<Option<Lane>>::with_capacity(slots.len());
        lanes.extend(slots.iter().map(|slot| match self.source.shape() {
            JoinWindow::Lanes => Some(Lane::of_slot(slot.policy.level())),
            JoinWindow::Head | JoinWindow::Scan | JoinWindow::Classes | JoinWindow::Query => None,
        }));
        lanes
    }

    /// True when the stored waiter `waiter` is the head of each head-only collection of its
    /// group (decision 11).
    fn all_at_head<V: StoreView>(&self, view: &mut V, waiter: &Waiter) -> Result<bool, SpaceError> {
        let mut checked: Vec<usize> = Vec::new();
        for &coll in &waiter.colls {
            if checked.contains(&coll) {
                continue;
            }
            checked.push(coll);
            if !self.source.at_head(
                view,
                self.scope,
                &waiter.at,
                &waiter.slots,
                &waiter.colls,
                coll,
            )? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The search of the positions `colls` with `patterns`, `lanes` and the slots `slots` (joins
    /// plan sections 3.4 and 3.5). `fixed` binds the element in flight at one position first. It
    /// returns one bound entry for each position, or `None`. A position on a collection of the
    /// query window sees the records that the query of its slot makes eligible (P6, design v3
    /// 4.6).
    /// Added by decision 102 (plan v4 C5.3): the lanes come from `slots`, and `order` gives the
    /// order of each window ([`Engine::window_order`]).
    fn search<V: StoreView>(
        &self,
        view: &mut V,
        colls: &[usize],
        patterns: &[BindPattern],
        slots: &[JoinSlot],
        fixed: Option<(
            usize,
            &Incoming,
            ListParWithRandom,
            Option<&<Win<Src> as QueryWindow>::Key>,
        )>,
        // Added by decision 102 (plan v4 C5.3): the order of the windows.
        order: WindowOrder<'_>,
    ) -> Result<Option<Vec<Bound>>, SpaceError> {
        // Changed by decision 102 (plan v4 C5.3): the lanes come from the slots, so the order
        // fits seven inputs.
        let lanes = self.lanes(slots);
        let width = colls.len();
        if patterns.len() != width || lanes.len() != width {
            return Err(SpaceError::Inconsistent(
                "a waiter has not one pattern and one lane for each position",
            ));
        }
        let mut bound: Vec<Option<Bound>> = Vec::with_capacity(width);
        bound.resize(width, None);
        let mut claimed: Vec<Claim> = Vec::with_capacity(2 * width);
        // Added by decision 103 (decision 118, rule CR-9, K12): each claimed set class that a
        // later position met, with whether the class has a persistent member.
        let mut free: Vec<(Claim, bool)> = Vec::new();
        let incoming = fixed.as_ref().map(|(_, x, _, _)| *x);
        // Added by decision 103 (decision 118, rule CR-9, decision-c6 §4.1): the key of x.
        let x_key = fixed.as_ref().and_then(|(_, _, _, key)| *key);
        // Added by decision 103 (decision 118, rule CR-11, U3 (i)): the collection of the pinned
        // position. A persistent x binds a later position only there.
        let fired = fixed
            .as_ref()
            .and_then(|(position, _, _, _)| colls.get(*position).copied());
        // Added by decision 103 (decision 118, rule CR-9): the claim of x.
        let mut x_claim: Option<Claim> = None;
        if let Some((position, x, matched, _)) = fixed {
            let claim = self.source.claim(x.coll, EntryAt::Incoming, &x.payload)?;
            match x.persist {
                true => {}
                false => claimed.push(claim.clone()),
            }
            x_claim = Some(claim.clone());
            if let Some(slot) = bound.get_mut(position) {
                *slot = Some(Bound {
                    at: EntryAt::Incoming,
                    matched,
                    persist: x.persist,
                    claim,
                });
            }
        }
        // Added by decision 103 (decision 118, rule CR-9): x and its claim.
        let x_entry = incoming.zip(x_claim.as_ref());
        let mut windows: BTreeMap<usize, Vec<Entry>> = BTreeMap::new();
        for position in 0..width {
            if bound.get(position).is_some_and(Option::is_some) {
                continue;
            }
            let coll = *colls
                .get(position)
                .ok_or(SpaceError::Inconsistent("a position has no collection"))?;
            if self.query_config.is_some() {
                let pattern = patterns
                    .get(position)
                    .ok_or(SpaceError::Inconsistent("a position has no pattern"))?;
                let slot = slot_at(slots, position)?;
                // Added by decision 102 (plan v4 C5.3 and C5.5, rule CR-8): the order of the
                // eligible records of the bind.
                let need = colls.iter().filter(|&&other| other == coll).count();
                let pick = Self::window_order(need, order);
                // Added by decision 103 (decision 118, rules CR-8 and CR-9): a persistent x comes
                // first at a later position of its fired collection, through its flight bind.
                let flight = match x_entry {
                    Some((x, claim)) if x.persist && fired == Some(coll) => {
                        let cfg = self
                            .query_config
                            .as_ref()
                            .ok_or(SpaceError::Inconsistent(BIND_OUTSIDE_WINDOW))?;
                        self.query_flight_bind(view, cfg, &slot.policy, pattern, x, x_key)?
                            .map(|matched| Bound {
                                at: EntryAt::Incoming,
                                matched,
                                persist: true,
                                claim: claim.clone(),
                            })
                    }
                    Some(_) | None => None,
                };
                let found = match flight {
                    Some(found) => Some(found),
                    None => self.query_bind(view, coll, &slot.policy, pattern, &claimed, pick)?,
                };
                let Some(found) = found else {
                    return Ok(None);
                };
                match found.persist {
                    true => {}
                    false => claimed.push(found.claim.clone()),
                }
                if let Some(entry) = bound.get_mut(position) {
                    *entry = Some(found);
                }
                continue;
            }
            if !windows.contains_key(&coll) {
                let need = colls.iter().filter(|&&other| other == coll).count();
                // Added by decision 102 (plan v4 C5.3 and C5.5, rule CR-8): the order of the
                // window.
                let pick = Self::window_order(need, order);
                let window = self
                    .source
                    .window(view, self.scope, coll, need, incoming, &self.work, pick)?;
                windows.insert(coll, window);
            }
            let window = windows
                .get(&coll)
                .ok_or(SpaceError::Inconsistent("a window is missing"))?;
            let lane = *lanes
                .get(position)
                .ok_or(SpaceError::Inconsistent("a position has no lane"))?;
            let pattern = patterns
                .get(position)
                .ok_or(SpaceError::Inconsistent("a position has no pattern"))?;
            let mut found: Option<(Bound, Claim)> = None;
            for entry in window.iter() {
                let index = match (entry.at, x_entry) {
                    (EntryAt::Stored(index), _) => index,
                    (EntryAt::Incoming, Some((x, claim))) if x.persist && fired == Some(coll) => {
                        if !visible(lane, entry.level)? {
                            continue;
                        }
                        let payload = self.source.incoming_payload(self.scope, x, coll)?;
                        if let Some(matched) = view.bind(pattern, &payload) {
                            let bound = Bound {
                                at: EntryAt::Incoming,
                                matched,
                                persist: true,
                                claim: claim.clone(),
                            };
                            found = Some((bound, claim.clone()));
                            break;
                        }
                        continue;
                    }
                    (EntryAt::Incoming, _) => continue,
                };
                if !visible(lane, entry.level)? {
                    continue;
                }
                let stored = self.source.stored_entry(
                    view,
                    self.scope,
                    coll,
                    index,
                    "a window index is outside the staged view",
                )?;
                if is_claimed(&claimed, &stored.record)? {
                    continue;
                }
                if !stored.persist
                    && is_claimed(&claimed, &stored.claim)?
                    && !self.class_free(view, coll, window, &stored.claim, x_entry, &mut free)?
                {
                    continue;
                }
                if let Some(matched) = view.bind(pattern, &stored.payload) {
                    found = Some((
                        Bound {
                            at: entry.at,
                            matched,
                            persist: stored.persist,
                            claim: stored.claim,
                        },
                        stored.record,
                    ));
                    break;
                }
            }
            let Some((found, record)) = found else {
                return Ok(None);
            };
            match (found.persist, found.claim == record) {
                (true, _) => {}
                (false, true) => claimed.push(record),
                (false, false) => {
                    claimed.push(found.claim.clone());
                    claimed.push(record);
                }
            }
            if let Some(slot) = bound.get_mut(position) {
                *slot = Some(found);
            }
        }
        Ok(bound.into_iter().collect())
    }

    /// Added by decision 103 (decision 118, rule CR-9, K12): true when the set class `class` has
    /// a persistent member in `window` of `coll`, or is the class of a persistent x in flight.
    /// `free` keeps each answer for the rest of one search.
    fn class_free<V: StoreView>(
        &self,
        view: &mut V,
        coll: usize,
        window: &[Entry],
        class: &Claim,
        x: Option<(&Incoming, &Claim)>,
        free: &mut Vec<(Claim, bool)>,
    ) -> Result<bool, SpaceError> {
        for (known, answer) in free.iter() {
            if is_claimed(std::slice::from_ref(known), class)? {
                return Ok(*answer);
            }
        }
        let mut answer = match x {
            Some((x, claim)) => x.persist && is_claimed(std::slice::from_ref(claim), class)?,
            None => false,
        };
        for entry in window {
            if answer {
                break;
            }
            let EntryAt::Stored(index) = entry.at else {
                continue;
            };
            let stored = self.source.stored_entry(
                view,
                self.scope,
                coll,
                index,
                "a window index is outside the staged view",
            )?;
            answer = stored.persist && is_claimed(std::slice::from_ref(class), &stored.claim)?;
        }
        free.push((class.clone(), answer));
        Ok(answer)
    }

    /// Added by decision 102 (plan v4 C5.3 and C5.5, rule CR-8): the order of the window of a
    /// collection that the group names `need` times. A collection that the group names two or
    /// more times takes one deterministic list (E1). Every other collection takes `order`.
    fn window_order<'s>(need: usize, order: WindowOrder<'s>) -> WindowOrder<'s> {
        match need {
            1 => order,
            _ => WindowOrder::Canonical,
        }
    }

    /// The guard of `continuation` over the values of `bound` in the bind order of `slots`
    /// (decision 37: once, after every bind matched), and then the check of the theory of the
    /// space on each stored entry of `bound`, whose collection `colls` gives at its position
    /// (P7, TH-6). The element in flight was admitted at its send, so it is not checked. The
    /// stored payloads are read only for a space with a theory and only after the guard admitted
    /// the match, so a space without a theory does no work for them.
    fn admits<V: StoreView>(
        &self,
        view: &mut V,
        continuation: &TaggedContinuation,
        slots: &[JoinSlot],
        colls: &[usize],
        bound: &[Bound],
    ) -> Result<bool, SpaceError> {
        let mut by_bind: Vec<Option<usize>> = Vec::with_capacity(bound.len());
        by_bind.resize(bound.len(), None);
        for (position, slot) in slots.iter().enumerate() {
            let place = by_bind.get_mut(slot.bind).ok_or(SpaceError::Inconsistent(
                "a bind index is outside the binds",
            ))?;
            *place = Some(position);
        }
        let mut values = Vec::<ListParWithRandom>::with_capacity(bound.len());
        for position in by_bind {
            let position = position.ok_or(SpaceError::Inconsistent("a bind has no position"))?;
            let entry = bound
                .get(position)
                .ok_or(SpaceError::Inconsistent("a position has no bound entry"))?;
            values.push(entry.matched.clone());
        }
        if !view.admits_all(continuation, &values, &[])? {
            return Ok(false);
        }
        if !view.has_theory() {
            return Ok(true);
        }
        let count = stored_count(bound);
        let mut payloads = Vec::<(ListParWithRandom, usize)>::with_capacity(count);
        for (position, entry) in bound.iter().enumerate() {
            let EntryAt::Stored(index) = entry.at else {
                continue;
            };
            let coll = *colls
                .get(position)
                .ok_or(SpaceError::Inconsistent("a position has no collection"))?;
            let payload = self.source.stored_payload(
                view,
                self.scope,
                coll,
                index,
                "a bound entry is outside the staged view",
            )?;
            payloads.push((payload, position));
        }
        let mut stored = Vec::<StoredMatch<'_>>::with_capacity(payloads.len());
        for (payload, position) in &payloads {
            let entry = bound
                .get(*position)
                .ok_or(SpaceError::Inconsistent("a position has no bound entry"))?;
            stored.push(StoredMatch {
                payload,
                captures: &entry.matched,
            });
        }
        view.theory_admits(&stored)
    }

    /// Added by decision 124 (J1 review D4, L4): the produce that a fire of the element `x` at a
    /// position on `coll` stages, for the pick of a search of SEARCH-PRODUCE. A source whose
    /// windows keep DR-75 ([`JoinSource::WINDOWS_READ_ORDER`] false) gets `None` and builds no
    /// produce.
    fn produce_pick<V: StoreView>(
        &self,
        view: &mut V,
        x: &Incoming,
        coll: usize,
    ) -> Result<Option<Produce>, SpaceError> {
        match Src::WINDOWS_READ_ORDER {
            true => self
                .source
                .incoming_source(view, self.scope, x, coll)
                .map(Some),
            false => Ok(None),
        }
    }

    /// SEARCH-PRODUCE (joins plan section 3.5): the fire of the stored waiter `waiter` with the
    /// element in flight `x` at one position, and the position. The waiter must be the head of
    /// each head-only collection of its group, and `x` must lie in the window of its collection.
    /// Changed by decision 103 (decision 118, rules CR-9 and CR-10): the retry pins `x` at each of
    /// its positions in group order. A persistent `x` is never claimed, so the search can also
    /// bind it at the later positions of the collection of the pinned position, first in each E1
    /// list. A non-persistent `x` is claimed.
    fn search_produce<V: StoreView>(
        &self,
        view: &mut V,
        waiter: &Waiter,
        x: &Incoming,
        x_key: Option<&<Win<Src> as QueryWindow>::Key>,
    ) -> Result<Option<(usize, Vec<Bound>)>, SpaceError> {
        if !self.all_at_head(view, waiter)? {
            return Ok(None);
        }
        let lanes = self.lanes(&waiter.slots);
        // Whether `x` lies in the window of each collection that it enters, computed at the first
        // position on the collection. A keyed element enters its own collection only, so it
        // asks for one window, as the search of P5c always did. The list of the other
        // collections grows when a second collection is entered.
        let mut first: Option<(usize, bool)> = None;
        let mut others: Vec<(usize, bool)> = Vec::new();
        for position in 0..waiter.colls.len() {
            let coll = *waiter
                .colls
                .get(position)
                .ok_or(SpaceError::Inconsistent("a position has no collection"))?;
            if !self.source.enters(self.scope, x, coll)? {
                continue;
            }
            // P6: `x` enters a position of the query window when the query of the position makes
            // it eligible. The position binds the value that its query delivers.
            if let Some(cfg) = &self.query_config {
                let pattern = waiter
                    .waiting
                    .patterns
                    .get(position)
                    .ok_or(SpaceError::Inconsistent("a position has no pattern"))?;
                let slot = slot_at(&waiter.slots, position)?;
                let Some(matched) =
                    self.query_flight_bind(view, cfg, &slot.policy, pattern, x, x_key)?
                else {
                    continue;
                };
                // Added by decision 102 (plan v4 C5.3, rules CR-1 and CR-4): the fire stages this
                // produce, and its COMM lists every bound record, so the search picks with it.
                // Added by decision 124 (J1 review D4, L4): a source whose windows keep DR-75
                // builds no produce, and the search keeps DR-75.
                let source = self.produce_pick(view, x, coll)?;
                if let Some(bound) = self.search(
                    view,
                    &waiter.colls,
                    &waiter.waiting.patterns,
                    &waiter.slots,
                    Some((position, x, matched, x_key)),
                    WindowOrder::of_produce(source.as_ref()),
                )? {
                    return Ok(Some((position, bound)));
                }
                continue;
            }
            let known = match first {
                Some((seen, in_window)) if seen == coll => Some(in_window),
                Some(_) => {
                    let mut known = None;
                    for &(seen, in_window) in &others {
                        if seen == coll {
                            known = Some(in_window);
                            break;
                        }
                    }
                    known
                }
                None => None,
            };
            let in_window = match known {
                Some(in_window) => in_window,
                None => {
                    let need = waiter.colls.iter().filter(|&&other| other == coll).count();
                    let window = self.source.window(
                        view,
                        self.scope,
                        coll,
                        need,
                        Some(x),
                        &self.work,
                        WindowOrder::Canonical,
                    )?;
                    let in_window = window.iter().any(|entry| entry.at == EntryAt::Incoming);
                    match first {
                        None => first = Some((coll, in_window)),
                        Some(_) => others.push((coll, in_window)),
                    }
                    in_window
                }
            };
            if !in_window {
                continue;
            }
            let lane = *lanes
                .get(position)
                .ok_or(SpaceError::Inconsistent("a position has no lane"))?;
            if !visible(lane, x.level)? {
                continue;
            }
            let pattern = waiter
                .waiting
                .patterns
                .get(position)
                .ok_or(SpaceError::Inconsistent("a position has no pattern"))?;
            let payload = self.source.incoming_payload(self.scope, x, coll)?;
            let Some(matched) = view.bind(pattern, &payload) else {
                continue;
            };
            // Added by decision 102 (plan v4 C5.3, rules CR-1 and CR-4): the fire stages this
            // produce, and its COMM lists every bound record, so the search picks with it.
            // Added by decision 124 (J1 review D4, L4): a source whose windows keep DR-75 builds
            // no produce, and the search keeps DR-75.
            let source = self.produce_pick(view, x, coll)?;
            if let Some(bound) = self.search(
                view,
                &waiter.colls,
                &waiter.waiting.patterns,
                &waiter.slots,
                Some((position, x, matched, x_key)),
                WindowOrder::of_produce(source.as_ref()),
            )? {
                return Ok(Some((position, bound)));
            }
        }
        Ok(None)
    }

    /// The first stored record of the collection `coll` of the query window that a bind with the
    /// policy `policy` and the pattern `pattern` binds, skipping the records of `claimed` (P6,
    /// design v3 4.6): in the selection order of the query of the policy, with the value that the
    /// query delivers, or in canonical order without a query. A list-mode bind takes the list
    /// paths of the engine, never this search.
    /// Added by decision 102 (plan v4 C5.3): `order` orders the records of a bind without a
    /// query and the ties of a rank. The bind reads the config of the space itself.
    fn query_bind<V: StoreView>(
        &self,
        view: &mut V,
        coll: usize,
        policy: &WaiterPolicy,
        pattern: &BindPattern,
        claimed: &[Claim],
        // Added by decision 102 (plan v4 C5.3): the order of the records and of the ties.
        order: WindowOrder<'_>,
    ) -> Result<Option<Bound>, SpaceError> {
        // Added by decision 102 (plan v4 C5.3): the config of the space. Changed by decision 138:
        // the bind borrows it, because a `QueryWindow::Config` is `Clone` and not `Copy`.
        let cfg = self
            .query_config
            .as_ref()
            .ok_or(SpaceError::Inconsistent(BIND_OUTSIDE_WINDOW))?;
        let channel = self.channel(coll)?;
        let query = Win::<Src>::policy_query(cfg, policy)?;
        let entries: Vec<(usize, Option<<Win<Src> as QueryWindow>::Rank>)> = match &query {
            None => {
                let order = match order {
                    WindowOrder::Pick(source) => view.pick_data_order(channel, source)?,
                    WindowOrder::Canonical => view.canonical_data_order(channel)?,
                };
                let mut entries =
                    Vec::<(usize, Option<<Win<Src> as QueryWindow>::Rank>)>::with_capacity(
                        order.len(),
                    );
                entries.extend(order.into_iter().map(|index| (index, None)));
                entries
            }
            Some(query) => match Win::<Src>::mode(query) {
                Mode::List(_) => {
                    return Err(SpaceError::Inconsistent(
                        "a list-mode bind reached the search of the engine",
                    ))
                }
                Mode::Single => {
                    let eligible =
                        Win::<Src>::eligible(view, cfg, query, channel, None, order.eligible())?;
                    let mut entries =
                        Vec::<(usize, Option<<Win<Src> as QueryWindow>::Rank>)>::with_capacity(
                            eligible.len(),
                        );
                    for entry in eligible {
                        let index = entry.index.ok_or(SpaceError::Inconsistent(
                            "a search met an element in flight",
                        ))?;
                        entries.push((index, entry.rank));
                    }
                    entries
                }
            },
        };
        for (index, rank) in entries {
            let stored = self.source.stored_entry(
                view,
                self.scope,
                coll,
                index,
                "a window index is outside the staged view",
            )?;
            if is_claimed(claimed, &stored.claim)? {
                continue;
            }
            let data = match &query {
                Some(query) => Cow::Owned(Win::<Src>::single_data(
                    query,
                    &stored.payload,
                    rank.as_ref(),
                )?),
                None => Cow::Borrowed(&stored.payload),
            };
            if let Some(matched) = view.bind(pattern, &data) {
                return Ok(Some(Bound {
                    at: EntryAt::Stored(index),
                    matched,
                    persist: stored.persist,
                    claim: stored.claim,
                }));
            }
        }
        Ok(None)
    }

    /// The values that the element in flight `x`, with the key `x_key`, binds at a position of the
    /// query window with the policy `policy` and the pattern `pattern` (P6, design v3 4.6), or
    /// `None` when the query of the policy does not make it eligible or the pattern refuses its
    /// value.
    fn query_flight_bind<V: StoreView>(
        &self,
        view: &mut V,
        cfg: &<Win<Src> as QueryWindow>::Config,
        policy: &WaiterPolicy,
        pattern: &BindPattern,
        x: &Incoming,
        x_key: Option<&<Win<Src> as QueryWindow>::Key>,
    ) -> Result<Option<ListParWithRandom>, SpaceError> {
        let Some(query) = Win::<Src>::policy_query(cfg, policy)? else {
            return Ok(view.bind(pattern, &x.payload));
        };
        if let Mode::List(_) = Win::<Src>::mode(&query) {
            return Err(SpaceError::Inconsistent(
                "a list-mode bind reached the search of the engine",
            ));
        }
        let flight = Flight {
            record: &x.record,
            payload: &x.payload,
            source: &x.source,
            persist: x.persist,
            key: x_key,
        };
        match Win::<Src>::flight_eligibility(&query, &flight)? {
            None => Ok(None),
            Some(rank) => {
                let data = Win::<Src>::single_data(&query, &x.payload, rank.as_ref())?;
                Ok(view.bind(pattern, &data))
            }
        }
    }

    /// The query and the length of the list of the stored waiter `waiter` when it is a list
    /// waiter of a collection of the query window: one bind whose policy holds a list-mode query
    /// (decision 66, a list waiter always parks on `[D]`). Every other waiter is `None`.
    fn list_waiter(
        &self,
        slots: &[JoinSlot],
    ) -> Result<Option<(<Win<Src> as QueryWindow>::Query, Option<usize>)>, SpaceError> {
        let (Some(cfg), [slot]) = (&self.query_config, slots) else {
            return Ok(None);
        };
        match Win::<Src>::policy_query(cfg, &slot.policy)? {
            Some(query) => match Win::<Src>::mode(&query) {
                Mode::List(k) => Ok(Some((query, k))),
                Mode::Single => Ok(None),
            },
            None => Ok(None),
        }
    }

    /// The candidates of a fire of the group of `colls` from `bound`, in group order: the
    /// incoming candidate of `x` at its position, and a copy of each stored record with the
    /// values that it binds. The indices of `bound` are indices of the staged view at the fire.
    /// A fire builds its candidates before its exclusion check (decision D18).
    fn candidates<V: StoreView>(
        &self,
        view: &mut V,
        colls: &[usize],
        bound: &[Bound],
        x: Option<&Incoming>,
    ) -> Result<Vec<ParCandidate>, SpaceError> {
        let mut candidates = Vec::<ParCandidate>::with_capacity(bound.len());
        for (entry, &coll) in bound.iter().zip(colls) {
            let channel = self.channel(coll)?.clone();
            match entry.at {
                EntryAt::Incoming => {
                    let x = x.ok_or(SpaceError::Inconsistent(
                        "a fire binds an element in flight, but none is in flight",
                    ))?;
                    let source = self.source.incoming_source(view, self.scope, x, coll)?;
                    let record = self.source.incoming_record(view, self.scope, x, coll)?;
                    candidates.push(incoming_candidate(
                        channel,
                        source,
                        record,
                        x.persist,
                        entry.matched.clone(),
                    ));
                }
                EntryAt::Stored(index) => {
                    let head = {
                        let records = view.data_on(self.channel(coll)?)?;
                        let datum = records.get(index).ok_or(SpaceError::Inconsistent(
                            "a bound index is outside the staged view",
                        ))?;
                        (**datum).clone()
                    };
                    let view_index = i32::try_from(index)
                        .map_err(|_| SpaceError::Inconsistent("a record index exceeds i32"))?;
                    candidates.push(receive_candidate(channel, ReceiveFire {
                        head,
                        matched: entry.matched.clone(),
                        view_index,
                    }));
                }
            }
        }
        Ok(candidates)
    }

    /// The second sends of a peek fire (decision 45, Rule E), in receipt order: each stored
    /// record that is not persistent, and the element in flight `x`. They are pushed in reverse,
    /// so the last pushed runs first. The records are copied before the fire removes them. The
    /// entry at `incoming_at` is the element in flight, also when the search found it stored (the
    /// record that the cascade re-offers). An element in flight is sent again whether or not it
    /// is persistent, because it is stored nowhere (decision 30, as `generic::offer_head`
    /// continues with it). Added by decision 103 (decision 118, rule CR-9, C6.5): a persistent `x`
    /// at several positions is sent again once, at `incoming_at`.
    fn second_sends<V: StoreView>(
        &self,
        view: &mut V,
        colls: &[usize],
        bound: &[Bound],
        x: Option<&Incoming>,
        incoming_at: Option<usize>,
    ) -> Result<Vec<Work>, SpaceError> {
        let mut sends = Vec::<Work>::with_capacity(bound.len());
        for (position, (entry, &coll)) in bound.iter().zip(colls).enumerate().rev() {
            let at = match incoming_at == Some(position) {
                true => EntryAt::Incoming,
                false => entry.at,
            };
            match at {
                // Added by decision 103 (decision 118, rule CR-9, C6.5): a persistent x that binds
                // another position of its collection too is sent again once, at `incoming_at`.
                EntryAt::Incoming if incoming_at.is_some_and(|pinned| pinned != position) => {}
                EntryAt::Incoming => {
                    let x = x.ok_or(SpaceError::Inconsistent(
                        "a fire binds an element in flight, but none is in flight",
                    ))?;
                    if x.in_flight {
                        sends.push(Work {
                            coll: x.coll,
                            record: x.record.clone(),
                            persist: x.persist,
                            own: x.own,
                            restore: x.restore,
                        });
                    }
                }
                EntryAt::Stored(index) => {
                    if let Some(send) = self
                        .source
                        .second_send(view, self.scope, coll, index, entry)?
                    {
                        sends.push(send);
                    }
                }
            }
        }
        Ok(sends)
    }

    /// Pushes the second sends `sends` onto the work stack.
    fn push_work(&mut self, sends: Vec<Work>) {
        for send in sends {
            self.work.push(send);
        }
    }

    /// The element of the work item `work` in flight: its slots, its payload and its identity.
    /// The element of the operation keeps the placement of the operation. A second send takes
    /// its place by its carried order.
    fn incoming_of(&self, work: Work) -> Result<Incoming, SpaceError> {
        let (ord, level) = self.source.record_slots(&work.record)?;
        let payload = self.source.payload_of(&work.record)?;
        let source = Produce::create(
            self.source.home(self.scope, work.coll)?,
            &work.record,
            work.persist,
        );
        let placement = match work.own {
            true => self.own_placement,
            false => Placement::Carried,
        };
        Ok(Incoming {
            coll: work.coll,
            record: work.record,
            payload,
            source,
            persist: work.persist,
            ord,
            level,
            placement,
            own: work.own,
            in_flight: true,
            restore: work.restore,
        })
    }

    /// STORE (joins plan section 4.5): the element in flight `x` is stored on its collection,
    /// after the capacity check (F15) and its touch.
    fn store(&mut self, cx: &mut Cx<'_, '_>, x: Incoming) -> Result<(), SpaceError> {
        if let Some(bound) = self.source.bound(cx.config(), Side::Data)? {
            let held = self.source.held(cx, self.scope, &x)?;
            match held >= bound.limit() {
                false => {}
                true => return Err(bound.full()),
            }
        }
        self.touch(cx, x.coll)?;
        let own = x.own;
        if x.restore.is_none() {
            self.changed = true;
        }
        self.source.land(cx, self.scope, x, &mut self.dirty)?;
        if own {
            self.own = Own::Settled;
        }
        Ok(())
    }

    /// OFFER (joins plan section 4.5): the element in flight `x` meets the waiters of its
    /// collection in the order of the source. The first waiter whose search and guard pass
    /// fires. On a head-only collection the head blocks: a refusal stores `x`. Otherwise a refusal
    /// moves on to the next waiter (decisions 37 and 38). A fire that the plan may not stage
    /// (`Cx::excludes`, rules R5 and R7) stores `x` after the checks of the fire. Then the plan
    /// stops (decision D18).
    fn offer(&mut self, cx: &mut Cx<'_, '_>, mut x: Incoming) -> Result<(), SpaceError> {
        // P6: the key of an element of the query window, read once for every waiter that it meets.
        let x_key = match &self.query_config {
            Some(cfg) => Win::<Src>::record_key(&x.record, cfg)?,
            None => None,
        };
        loop {
            let order = self.source.offer_order(cx, self.scope, &x)?;
            let mut fire: Option<(Waiter, usize, Vec<Bound>, Option<Vec<ParDatum>>)> = None;
            for at in order {
                let waiter = self.load(cx, at)?;
                let found = match self.list_waiter(&waiter.slots)? {
                    Some((query, k)) => {
                        match self.offer_list(cx, &waiter, &x, x_key.as_ref(), &query, k)? {
                            None => None,
                            // The theory of the space checks the stored members of the list, and
                            // not the element in flight (P7, TH-6).
                            Some(fire) => match cx.admits_records(
                                &waiter.waiting.continuation,
                                &fire.matched,
                                &fire.members,
                                |member| member.as_ref().map(|(record, _)| &record.a),
                                Win::<Src>::payload,
                            )? {
                                false => None,
                                true => {
                                    let (matched, others) = fire.into_stored();
                                    Some((0, self.list_bound(&x, matched)?, Some(others)))
                                }
                            },
                        }
                    }
                    None => match self.search_produce(cx, &waiter, &x, x_key.as_ref())? {
                        Some((position, bound)) => {
                            match self.admits(
                                cx,
                                &waiter.waiting.continuation,
                                &waiter.slots,
                                &waiter.colls,
                                &bound,
                            )? {
                                true => Some((position, bound, None)),
                                false => None,
                            }
                        }
                        None => None,
                    },
                };
                match found {
                    Some((position, bound, others)) => {
                        fire = Some((waiter, position, bound, others));
                        break;
                    }
                    None => match self.source.refusal_blocks() {
                        true => break,
                        false => continue,
                    },
                }
            }
            let Some((waiter, position, bound, list_others)) = fire else {
                return self.store(cx, x);
            };
            let fired_coll = *waiter
                .colls
                .get(position)
                .ok_or(SpaceError::Inconsistent("a position has no collection"))?;
            self.touch_all(cx, &waiter.colls)?;
            let candidates = self.candidates(cx, &waiter.colls, &bound, Some(&x))?;
            let incoming = candidates
                .get(position)
                .ok_or(SpaceError::Inconsistent("a fire position has no candidate"))?;
            // Decision D18: the exclusion check follows the checks of the fire and its touch.
            match fire_excluded(
                cx,
                RSpaceOperationSource::Produce(&incoming.datum.source),
                &waiter.waiting.source,
                &waiter.at.group,
                &candidates,
            )? {
                false => {}
                true => {
                    self.excluded = true;
                    return self.store(cx, x);
                }
            }
            // Added by decision 124 (L6, CR30 D-b): the fire takes one lease for each stored
            // datum that its check proved: the stored entries of `bound` and the other members
            // of a list (`offer_list`).
            let listed = match &list_others {
                Some(others) => others.len(),
                None => 0,
            };
            cx.lease_stored(stored_count(&bound) + listed);
            let peeks = !waiter.waiting.peeks.is_empty();
            let spent = !x.persist && !peeks;
            let stays = waiter.waiting.persist;
            // A stored waiter that is not persistent leaves. Without a peek, the fire spends the
            // stored entries that are not persistent, and an element that is still stored (a
            // second send or a lifted element of a PathMap space).
            if !stays
                || (!peeks
                    && ((spent && x.restore.is_some())
                        || bound
                            .iter()
                            .any(|entry| matches!(entry.at, EntryAt::Stored(_)) && !entry.persist)))
            {
                self.changed = true;
            }
            let sends = match peeks {
                true => self.second_sends(cx, &waiter.colls, &bound, Some(&x), Some(position))?,
                false => Vec::new(),
            };
            let fired = match peeks {
                true => None,
                // Changed by decision 101 (rule CR-13): the hook takes no members argument.
                false => Some(self.source.before_fire(
                    cx,
                    self.scope,
                    FireSite::Offer,
                    &waiter.colls,
                    &bound,
                    Some(&x),
                )?),
            };
            let colls = waiter.colls.to_vec();
            let channel = self.channel(fired_coll)?;
            let step = cx.rounds().after_fire(spent, stays);
            let group = waiter.at.group.clone();
            let data = self
                .source
                .incoming_record(cx, self.scope, &x, fired_coll)?;
            cx.fire_offer_group(
                channel,
                data,
                x.persist,
                waiter.waiting,
                group,
                candidates,
                // Decision D17: the plan issues the element of the operation. A second send and a
                // lifted record are removed records that the transaction issues again.
                x.issuer(),
                // Added by decision 102 (plan v4 C7.22): the element of an offer is in flight.
                x.offered(),
            )?;
            self.mark_dirty(&colls);
            if peeks {
                self.push_work(sends);
                return Ok(());
            }
            if let Some(fired) = fired {
                let element_random = Blake2b512Random::from_bytes(&x.record.random_state);
                self.source.retire_spent(
                    cx,
                    self.scope,
                    fired,
                    &colls,
                    &element_random,
                    self.seal.as_ref(),
                    &mut self.dirty,
                )?;
            }
            // P6 (decision 66): a list fire retires the other non-persistent members of its list.
            if let Some(others) = list_others {
                let element_random = Blake2b512Random::from_bytes(&x.record.random_state);
                if retire_list_members::<Src::Discipline>(
                    cx,
                    channel,
                    others,
                    &element_random,
                    self.seal.as_ref(),
                )? {
                    self.changed = true;
                    self.mark_dirty(&colls);
                }
            }
            match step {
                FireStep::Done => {
                    if x.own {
                        self.own = Own::Settled;
                    }
                    return Ok(());
                }
                FireStep::Continue => continue,
                FireStep::Reissue(cause) => {
                    match x.own {
                        true => {
                            self.own = Own::InFlight;
                            self.own_cause = Some(cause);
                            if cause == ReissueCause::RoundCap {
                                self.stop = Some(cause);
                            }
                        }
                        false => {
                            // A second send that is still in flight goes back to the work stack,
                            // so it is never lost (decision 49 carries it).
                            let send = Work {
                                coll: x.coll,
                                record: std::mem::take(&mut x.record),
                                persist: x.persist,
                                own: false,
                                restore: x.restore,
                            };
                            self.work.push(send);
                            self.stop = Some(cause);
                        }
                    }
                    return Ok(());
                }
            }
        }
    }

    /// OFFER-LIST (P6, decision 66): the list waiter `waiter`, with the list-mode query `query`
    /// and the length `k`, against the element `x` with the key `x_key`. When `x` is in the list
    /// `L(W, R + x)` and the pattern binds the list, it gives the values that the pattern binds
    /// and the members of the list in list order with the place of `x`. The list arm of `offer`
    /// runs the guard and the claim (`list_bound`).
    fn offer_list<V: StoreView>(
        &self,
        view: &mut V,
        waiter: &Waiter,
        x: &Incoming,
        x_key: Option<&<Win<Src> as QueryWindow>::Key>,
        query: &<Win<Src> as QueryWindow>::Query,
        k: Option<usize>,
    ) -> Result<Option<ListFire>, SpaceError> {
        let cfg = self
            .query_config
            .as_ref()
            .ok_or(SpaceError::Inconsistent(LIST_OUTSIDE_WINDOW))?;
        let coll = *waiter
            .colls
            .first()
            .ok_or(SpaceError::Inconsistent("a list waiter has no collection"))?;
        if coll != x.coll {
            return Ok(None);
        }
        let pattern = waiter
            .waiting
            .patterns
            .first()
            .ok_or(SpaceError::Inconsistent("a list waiter has no pattern"))?;
        let flight = Flight {
            record: &x.record,
            payload: &x.payload,
            source: &x.source,
            persist: x.persist,
            key: x_key,
        };
        let channel = self.channel(coll)?;
        Win::<Src>::list_offer(view, cfg, query, k, pattern, channel, &flight)
    }

    /// The bound entry of the element `x` of a list fire, with the values `matched` of its list:
    /// the claim of the entry, then the entry (the element in flight).
    fn list_bound(
        &self,
        x: &Incoming,
        matched: ListParWithRandom,
    ) -> Result<Vec<Bound>, SpaceError> {
        let claim = self.source.claim(x.coll, EntryAt::Incoming, &x.payload)?;
        let mut bound = Vec::<Bound>::with_capacity(1);
        bound.push(Bound {
            at: EntryAt::Incoming,
            matched,
            persist: x.persist,
            claim,
        });
        Ok(bound)
    }

    /// Added by decision 102 (decision 119 G1, rule CR-12) and decision 101 (rule CR-13): the
    /// one bind of a single-bind consume fire on a set. It is the first member of the class of
    /// `representative` in the canonical order of DR-75, the representative included, with the
    /// values that `pattern` binds in its payload. A record without a class is its own first
    /// member. The members of a class have equal payloads (F17), so the guard that admitted the
    /// representative admits the first member. It returns that entry, whether a member of the
    /// class is persistent, and whether a member is not persistent. Without a peek, the fire
    /// then retires the other members (`before_fire`, RETIRE-SET-BINDS).
    fn class_first<V: StoreView>(
        &self,
        view: &mut V,
        coll: usize,
        pattern: &BindPattern,
        representative: Bound,
    ) -> Result<(Bound, bool, bool), SpaceError> {
        let EntryAt::Stored(rep_index) = representative.at else {
            return Err(SpaceError::Inconsistent(
                "a consume binds an element in flight",
            ));
        };
        if !matches!(representative.claim, Claim::Class { .. }) {
            let persistent = representative.persist;
            return Ok((representative, persistent, !persistent));
        }
        let class = representative.claim.clone();
        let order = self.source.members(view, self.scope, coll)?;
        let mut first: Option<Bound> = None;
        let mut persistent = false;
        let mut spends = false;
        for index in order {
            let stored = self.source.stored_entry(
                view,
                self.scope,
                coll,
                index,
                "a canonical index is outside the staged view",
            )?;
            if !is_claimed(std::slice::from_ref(&class), &stored.claim)? {
                continue;
            }
            persistent = persistent || stored.persist;
            spends = spends || !stored.persist;
            if first.is_some() {
                continue;
            }
            first = Some(match index == rep_index {
                true => representative.clone(),
                false => {
                    let matched =
                        view.bind(pattern, &stored.payload)
                            .ok_or(SpaceError::Inconsistent(
                            "a member of a class does not bind the pattern of its representative",
                        ))?;
                    Bound {
                        at: EntryAt::Stored(index),
                        matched,
                        persist: stored.persist,
                        claim: stored.claim,
                    }
                }
            });
        }
        let first = first.ok_or(SpaceError::Inconsistent(
            "a representative is not a member of its own class",
        ))?;
        Ok((first, persistent, spends))
    }

    /// RECEIVE (joins plan section 4.4): the waiter `w` of the operation fires from the windows
    /// of its collections when it reaches the head of each head-only collection and the search
    /// and the guard pass. Otherwise it parks. A fire that ends the loop moves the continuation,
    /// the group, the patterns and the peek set into the staged consume, and a fire that
    /// continues the loop (a persistent waiter whose partner left) copies them. A fire that the
    /// plan may not stage (`Cx::excludes`, rules R5 and R7) parks the waiter after the checks of
    /// the fire. Then the plan stops (decision D18).
    fn receive(&mut self, cx: &mut Cx<'_, '_>, mut w: NewWaiter) -> Result<(), SpaceError> {
        // Added by decision 102 (plan v4 C5.3 and C5.6): the consume that the waiter stages, its
        // park and its fire alike. Its recorded row orders the picks of replay (CR-4) and decides
        // the exclusion of its fire (rule R5).
        let source = Consume::create(&w.group, &w.patterns, &w.continuation, w.persist);
        // P6 (decision 66): a list-mode receive binds one list from the records of its one bind.
        // Added by decision 148: this read also checks the query values of a waiter with one
        // bind, so the read must stay before the park.
        if let Some((query, k)) = self.list_waiter(&w.slots)? {
            return self.receive_list(cx, w, &query, k, &source);
        }
        let width = w.colls.len();
        loop {
            let mut reaches = true;
            let mut checked: Vec<usize> = Vec::new();
            for &coll in &w.colls {
                if checked.contains(&coll) {
                    continue;
                }
                checked.push(coll);
                let carried = w.carried.get(coll).copied().flatten();
                if !self
                    .source
                    .at_head_incoming(cx, self.scope, &w.slots, &w.colls, coll, carried)?
                {
                    reaches = false;
                    break;
                }
            }
            if !reaches {
                return self.park(cx, w);
            }
            let Some(bound) = self.search(
                cx,
                &w.colls,
                &w.patterns,
                &w.slots,
                None,
                WindowOrder::Pick(RSpaceOperationSource::Consume(&source)),
            )?
            else {
                return self.park(cx, w);
            };
            if !self.admits(cx, &w.continuation, &w.slots, &w.colls, &bound)? {
                return self.park(cx, w);
            }
            // Added by decision 124 (L6, CR30 D-b): the fire takes one lease for each stored
            // datum that its check proved. It takes them after the exclusion check (decision
            // D18).
            let stored = stored_count(&bound);
            let peek = !w.peeks.is_empty();
            let spent = !w.persist;
            match width {
                1 => {
                    let coll = *w
                        .colls
                        .first()
                        .ok_or(SpaceError::Inconsistent("a consume has no collection"))?;
                    let pattern = (w
                        .patterns
                        .first()
                        .ok_or(SpaceError::Inconsistent("a consume has no pattern"))?)
                    .clone();
                    let representative = bound
                        .into_iter()
                        .next()
                        .ok_or(SpaceError::Inconsistent("a consume binds no entry"))?;
                    // A peek binds the representative alone (Rule E sends it again). Changed by
                    // decision 102 (decision 119 G1, rule CR-12) and decision 101 (rule CR-13):
                    // otherwise the fire binds the first member of the class of the
                    // representative in DR-75 order over `[D]`, and RETIRE-SET-BINDS retires the
                    // other members after it.
                    let (first, persistent, spends) = match peek {
                        true => {
                            let persist = representative.persist;
                            (representative, persist, !persist)
                        }
                        false => self.class_first(cx, coll, &pattern, representative)?,
                    };
                    let candidates =
                        self.candidates(cx, &w.colls, std::slice::from_ref(&first), None)?;
                    // Decision D18: the exclusion check follows the checks of the fire.
                    match fire_excluded(
                        cx,
                        RSpaceOperationSource::Consume(&source),
                        &source,
                        std::slice::from_ref(self.channel(coll)?),
                        &candidates,
                    )? {
                        false => {}
                        true => {
                            self.excluded = true;
                            return self.park(cx, w);
                        }
                    }
                    cx.lease_stored(stored);
                    if !peek && spends {
                        self.changed = true;
                    }
                    let sends = match peek {
                        true => self.second_sends(
                            cx,
                            &w.colls,
                            std::slice::from_ref(&first),
                            None,
                            None,
                        )?,
                        false => Vec::new(),
                    };
                    let fired = match peek {
                        true => None,
                        false => Some(self.source.before_fire(
                            cx,
                            self.scope,
                            FireSite::Single,
                            &w.colls,
                            std::slice::from_ref(&first),
                            None,
                        )?),
                    };
                    let step = cx.rounds().after_fire(spent, peek || persistent);
                    let mut channels = Vec::<Par>::with_capacity(1);
                    channels.push(self.channel(coll)?.clone());
                    let mut patterns = Vec::<BindPattern>::with_capacity(1);
                    patterns.push(pattern);
                    let ends = !matches!(step, FireStep::Continue);
                    let (continuation, peeks) = match ends {
                        true => (
                            std::mem::take(&mut w.continuation),
                            std::mem::take(&mut w.peeks),
                        ),
                        false => (w.continuation.clone(), w.peeks.clone()),
                    };
                    cx.fire_receive_group(
                        channels,
                        patterns,
                        continuation,
                        w.persist,
                        peeks,
                        candidates,
                        1,
                    )?;
                    self.mark_dirty(&w.colls);
                    if peek {
                        self.push_work(sends);
                    }
                    if let Some(fired) = fired {
                        self.source.retire_spent(
                            cx,
                            self.scope,
                            fired,
                            &w.colls,
                            &self.random,
                            self.seal.as_ref(),
                            &mut self.dirty,
                        )?;
                    }
                    if !self.after_receive(step) {
                        return Ok(());
                    }
                }
                _ => {
                    let stays = peek || bound.iter().all(|entry| entry.persist);
                    let candidates = self.candidates(cx, &w.colls, &bound, None)?;
                    // Decision D18: the exclusion check follows the checks of the fire.
                    match fire_excluded(
                        cx,
                        RSpaceOperationSource::Consume(&source),
                        &source,
                        &w.group,
                        &candidates,
                    )? {
                        false => {}
                        true => {
                            self.excluded = true;
                            return self.park(cx, w);
                        }
                    }
                    cx.lease_stored(stored);
                    if !stays {
                        self.changed = true;
                    }
                    let sends = match peek {
                        true => self.second_sends(cx, &w.colls, &bound, None, None)?,
                        false => Vec::new(),
                    };
                    let retire = match peek {
                        true => None,
                        // Changed by decision 101 (rule CR-13): the hook takes no members
                        // argument.
                        false => Some(self.source.before_fire(
                            cx,
                            self.scope,
                            FireSite::Join,
                            &w.colls,
                            &bound,
                            None,
                        )?),
                    };
                    let step = cx.rounds().after_fire(spent, stays);
                    let ends = !matches!(step, FireStep::Continue);
                    let (channels, patterns, continuation, peeks) = match ends {
                        true => (
                            std::mem::take(&mut w.group),
                            std::mem::take(&mut w.patterns),
                            std::mem::take(&mut w.continuation),
                            std::mem::take(&mut w.peeks),
                        ),
                        false => (
                            w.group.clone(),
                            w.patterns.clone(),
                            w.continuation.clone(),
                            w.peeks.clone(),
                        ),
                    };
                    cx.fire_join(
                        channels,
                        patterns,
                        continuation,
                        w.persist,
                        peeks,
                        candidates,
                    )?;
                    self.mark_dirty(&w.colls);
                    match retire {
                        None => self.push_work(sends),
                        Some(fired) => {
                            let random = self.random.clone();
                            let seal = self.seal.clone();
                            self.source.retire_spent(
                                cx,
                                self.scope,
                                fired,
                                &w.colls,
                                &random,
                                seal.as_ref(),
                                &mut self.dirty,
                            )?;
                        }
                    }
                    if !self.after_receive(step) {
                        return Ok(());
                    }
                }
            }
        }
    }

    /// RECEIVE-LIST (P6, decision 66): the list-mode waiter `w` of the operation, with the query
    /// `query` and the length `k`, fires when its list `L(W, R)` is not empty, its pattern binds
    /// the list and its guard admits it. Otherwise the waiter parks with its query. Changed by
    /// decision 101 (rule CR-13): the fire binds the first member over `[D]`, with the values of
    /// the list.
    ///
    /// Without a peek, RETIRE-MEMBERS then retires each other member that is not persistent with
    /// one `K_retire` COMM. A peek binds the first member and retires nothing, and the transaction
    /// sends the first member again when it is not persistent (Rule E). A fire that the plan may
    /// not stage parks the waiter, and the plan stops (decision D18).
    fn receive_list(
        &mut self,
        cx: &mut Cx<'_, '_>,
        mut w: NewWaiter,
        query: &<Win<Src> as QueryWindow>::Query,
        k: Option<usize>,
        // Added by decision 102 (plan v4 C5.6): the consume of the waiter, whose recorded row
        // decides the exclusion of its fire (rules R5 and R7).
        source: &Consume,
    ) -> Result<(), SpaceError> {
        let cfg = self
            .query_config
            .clone()
            .ok_or(SpaceError::Inconsistent(LIST_OUTSIDE_WINDOW))?;
        let coll = *w
            .colls
            .first()
            .ok_or(SpaceError::Inconsistent("a consume has no collection"))?;
        let channel = self.channel(coll)?;
        loop {
            let pattern = w
                .patterns
                .first()
                .ok_or(SpaceError::Inconsistent("a consume has no pattern"))?;
            let Some(ListFire { matched, members }) =
                Win::<Src>::list_selection(cx, &cfg, query, k, pattern, channel, None)?
            else {
                return self.park(cx, w);
            };
            if !cx.admits_records(
                &w.continuation,
                &matched,
                &members,
                |member| member.as_ref().map(|(record, _)| &record.a),
                Win::<Src>::payload,
            )? {
                return self.park(cx, w);
            }
            // Added by decision 124 (L6, CR30 D-b): the fire takes one lease for each stored
            // datum that its check proved. It takes them after the exclusion check (decision
            // D18).
            let stored = members.iter().flatten().count();
            let pattern = pattern.clone();
            let width = members.len();
            let mut records = Vec::<(ParDatum, usize)>::with_capacity(width);
            for member in members {
                records.push(member.ok_or(SpaceError::Inconsistent(
                    "a receive met an element in flight",
                ))?);
            }
            let peek = !w.peeks.is_empty();
            // Rule E (decision 45): the second send of the first member when the peek removes
            // it. Changed by decision 101 (rule CR-13): a peek binds the first member only and
            // retires nothing, so it owes one second send at most.
            let mut sends = Vec::<Work>::with_capacity(1);
            match (peek, records.first()) {
                (true, Some((first, _))) if !first.persist => sends.push(Work {
                    coll,
                    record: first.a.clone(),
                    persist: false,
                    own: false,
                    restore: None,
                }),
                (true, _) | (false, _) => {}
            }
            let spent = !w.persist;
            let persistent = records.iter().any(|(record, _)| record.persist);
            // Without a peek, the fire and the retires remove every member that is not
            // persistent.
            let changes = !peek && records.iter().any(|(record, _)| !record.persist);
            let mut records = records.into_iter();
            let (record, index) = records
                .next()
                .ok_or(SpaceError::Inconsistent("a list fire has no member"))?;
            let view_index = i32::try_from(index)
                .map_err(|_| SpaceError::Inconsistent("a record index exceeds i32"))?;
            let mut channels = Vec::<Par>::with_capacity(1);
            channels.push(channel.clone());
            let mut patterns = Vec::<BindPattern>::with_capacity(1);
            patterns.push(pattern);
            let mut candidates = Vec::<ParCandidate>::with_capacity(1);
            candidates.push(receive_candidate(channel.clone(), ReceiveFire {
                head: record,
                matched,
                view_index,
            }));
            // Decision D18: the exclusion check follows the checks of the fire.
            match fire_excluded(
                cx,
                RSpaceOperationSource::Consume(source),
                source,
                &channels,
                &candidates,
            )? {
                false => {}
                true => {
                    self.excluded = true;
                    return self.park(cx, w);
                }
            }
            cx.lease_stored(stored);
            if changes {
                self.changed = true;
            }
            let step = cx.rounds().after_fire(spent, peek || persistent);
            let peeks = peek_set(peek);
            let continuation = match step {
                FireStep::Continue => w.continuation.clone(),
                FireStep::Done | FireStep::Reissue(_) => std::mem::take(&mut w.continuation),
            };
            cx.fire_receive_group(
                channels,
                patterns,
                continuation,
                w.persist,
                peeks,
                candidates,
                1,
            )?;
            // Added by decision 101 (rule CR-13): RETIRE-MEMBERS after a fire that does not
            // peek, with the random state of the operation and the stored seal of the job.
            if !peek {
                let mut others = Vec::<ParDatum>::with_capacity(records.len());
                others.extend(records.map(|(record, _)| record));
                retire_list_members::<Src::Discipline>(
                    cx,
                    channel,
                    others,
                    &self.random,
                    self.seal.as_ref(),
                )?;
            }
            self.mark_dirty(&w.colls);
            self.push_work(sends);
            if !self.after_receive(step) {
                return Ok(());
            }
        }
    }

    /// The state after a consume-side fire of the waiter of the operation. It returns `true`
    /// when the waiter fires again: a persistent waiter whose partner left. A divergent pair and
    /// the round cap leave the waiter in flight, and the round cap stops the transaction.
    fn after_receive(&mut self, step: FireStep) -> bool {
        match step {
            FireStep::Done => {
                self.own = Own::Settled;
                false
            }
            FireStep::Continue => true,
            FireStep::Reissue(cause) => {
                self.own = Own::InFlight;
                self.own_cause = Some(cause);
                if cause == ReissueCause::RoundCap {
                    self.stop = Some(cause);
                }
                false
            }
        }
    }

    /// PARK (joins plan section 4.4): the waiter of the operation parks on its group, after the
    /// capacity check of each of its collections (F15) and their touch.
    fn park(&mut self, cx: &mut Cx<'_, '_>, w: NewWaiter) -> Result<(), SpaceError> {
        if let Some(bound) = self.source.bound(cx.config(), Side::Waiters)? {
            let mut checked = Vec::<usize>::with_capacity(w.colls.len());
            for &coll in &w.colls {
                match checked.contains(&coll) {
                    false => {}
                    true => continue,
                }
                checked.push(coll);
                let held = self.source.waiter_count(cx, self.scope, coll)?;
                match held >= bound.limit() {
                    false => {}
                    true => return Err(bound.full()),
                }
            }
        }
        self.touch_all(cx, &w.colls)?;
        let NewWaiter {
            group,
            patterns,
            continuation,
            persist,
            peeks,
            ..
        } = w;
        cx.park_on(group, patterns, continuation, persist, peeks)?;
        self.changed = true;
        self.own = Own::Settled;
        Ok(())
    }

    /// NEXT-FIRE (joins plan section 4.9): the oldest fireable head of the least dirty
    /// collection, with its search.
    fn next_fire<V: StoreView>(&self, view: &mut V) -> Result<Option<Fireable>, SpaceError> {
        for coll in 0..self.dirty.len() {
            if !self.dirty.get(coll).copied().unwrap_or(false) {
                continue;
            }
            for at in self.source.cascade_order(view, self.scope, coll)? {
                let waiter = self.load(view, at)?;
                // P6 (decision 66, LM-b): a collection of the query window cascades over its list
                // waiters only. A removal never exposes a single-mode waiter (`ref_fill_mono`).
                if self.query_config.is_some() {
                    if let Some(fire) = self.list_cascade_fire(view, &waiter)? {
                        return Ok(Some(Fireable::List(waiter, fire)));
                    }
                    continue;
                }
                if !self.all_at_head(view, &waiter)? {
                    continue;
                }
                let Some(bound) = self.search(
                    view,
                    &waiter.colls,
                    &waiter.waiting.patterns,
                    &waiter.slots,
                    None,
                    // Added by decision 102 (plan v4 C5.3, rule F3): the cascade search keeps
                    // DR-75.
                    WindowOrder::Canonical,
                )?
                else {
                    continue;
                };
                if self.admits(
                    view,
                    &waiter.waiting.continuation,
                    &waiter.slots,
                    &waiter.colls,
                    &bound,
                )? {
                    return Ok(Some(Fireable::Pair(waiter, bound)));
                }
            }
        }
        Ok(None)
    }

    /// The list of the stored list waiter `waiter` of a collection of the query window when the
    /// cascade owes its fire (P6, decision 66, LM-b): the list `L(W, R)` is not empty, the pattern
    /// binds it and the guard admits it. Every other waiter is `None`.
    fn list_cascade_fire<V: StoreView>(
        &self,
        view: &mut V,
        waiter: &Waiter,
    ) -> Result<Option<ListFire>, SpaceError> {
        let Some((query, k)) = self.list_waiter(&waiter.slots)? else {
            return Ok(None);
        };
        let cfg = self
            .query_config
            .as_ref()
            .ok_or(SpaceError::Inconsistent(LIST_OUTSIDE_WINDOW))?;
        let coll = *waiter
            .colls
            .first()
            .ok_or(SpaceError::Inconsistent("a list waiter has no collection"))?;
        let pattern = waiter
            .waiting
            .patterns
            .first()
            .ok_or(SpaceError::Inconsistent("a list waiter has no pattern"))?;
        let channel = self.channel(coll)?;
        let Some(fire) = Win::<Src>::list_selection(view, cfg, &query, k, pattern, channel, None)?
        else {
            return Ok(None);
        };
        match view.admits_records(
            &waiter.waiting.continuation,
            &fire.matched,
            &fire.members,
            |member| member.as_ref().map(|(record, _)| &record.a),
            Win::<Src>::payload,
        )? {
            true => Ok(Some(fire)),
            false => Ok(None),
        }
    }

    /// DRAIN-AND-CASCADE (joins plan section 4.9). After a fire that the plan may not stage, the
    /// cascade stops, and the second sends that the transaction owes still run (decision D18).
    fn drain_and_cascade(&mut self, cx: &mut Cx<'_, '_>) -> Result<(), SpaceError> {
        loop {
            if self.stop.is_some() {
                return Ok(());
            }
            if !self.work.is_empty() {
                if cx.rounds().fired() >= FIRE_ROUND_CAP {
                    self.stop = Some(ReissueCause::RoundCap);
                    return Ok(());
                }
                let Some(work) = self.work.pop() else {
                    return Ok(());
                };
                let x = self.incoming_of(work)?;
                self.offer(cx, x)?;
                continue;
            }
            match (self.excluded, self.cascades()) {
                (false, true) => {}
                (true, _) | (false, false) => return Ok(()),
            }
            let Some(fireable) = self.next_fire(cx)? else {
                return Ok(());
            };
            if cx.rounds().fired() >= FIRE_ROUND_CAP {
                self.stop = Some(ReissueCause::RoundCap);
                return Ok(());
            }
            match fireable {
                Fireable::Pair(waiter, bound) => self.lift_and_reoffer(cx, waiter, bound)?,
                Fireable::List(waiter, fire) => self.lift_and_reoffer_list(cx, waiter, fire)?,
            }
        }
    }

    /// LIFT-AND-REOFFER-LIST (P6, decision 66, LM-b): the first member `v` of the list of the
    /// list waiter `waiter` is lifted out of its collection with `K_lift` when it is not
    /// persistent, and offered again to the waiter, which binds the list `fire`. Without a peek,
    /// the other non-persistent members of the list leave through `K_retire`. A lifted `v` that a
    /// peek waiter did not spend is a second send (decision 30). A persistent `v` stays stored. A
    /// fire that the plan may not stage lands the lifted `v` again, and the plan stops (decision
    /// D18).
    fn lift_and_reoffer_list(
        &mut self,
        cx: &mut Cx<'_, '_>,
        waiter: Waiter,
        fire: ListFire,
    ) -> Result<(), SpaceError> {
        let ListFire { matched, members } = fire;
        let coll = *waiter
            .colls
            .first()
            .ok_or(SpaceError::Inconsistent("a list waiter has no collection"))?;
        let mut records = Vec::<(ParDatum, usize)>::with_capacity(members.len());
        for member in members {
            records.push(member.ok_or(SpaceError::Inconsistent(
                "a cascade list holds an element in flight",
            ))?);
        }
        if records.is_empty() {
            return Err(SpaceError::Inconsistent("a cascade list has no member"));
        }
        // Added by decision 124 (L6, CR30 D-b): the fire takes one lease for each stored datum
        // that its check proved (VJ V11). It takes them after the exclusion check (decision D18).
        let stored = records.len();
        let (lead, lead_index) = records.remove(0);
        self.touch_all(cx, &waiter.colls)?;
        let peeks = !waiter.waiting.peeks.is_empty();
        let changes = !waiter.waiting.persist
            || (!peeks && (!lead.persist || records.iter().any(|(record, _)| !record.persist)));
        let lifted = !lead.persist;
        let (x, datum) = self
            .source
            .stored_element(cx, self.scope, coll, lead_index, lifted)?;
        if lifted {
            let step = i64::try_from(cx.rounds().fired())
                .map_err(|_| SpaceError::Inconsistent("a lift step overflows i64"))?;
            let counter = self.bumped(coll)?;
            self.lift(cx, coll, &datum, lead_index, counter, step)?;
        }
        let spent = !x.persist && !peeks;
        let stays = waiter.waiting.persist;
        let claim = self.source.claim(coll, EntryAt::Incoming, &x.payload)?;
        let mut bound = Vec::<Bound>::with_capacity(1);
        bound.push(Bound {
            at: EntryAt::Incoming,
            matched,
            persist: x.persist,
            claim,
        });
        let candidates = self.candidates(cx, &waiter.colls, &bound, Some(&x))?;
        let incoming = candidates.first().ok_or(SpaceError::Inconsistent(
            "a cascade list fire has no candidate",
        ))?;
        // Decision D18: the exclusion check follows the checks of the fire and the lift.
        match fire_excluded(
            cx,
            RSpaceOperationSource::Produce(&incoming.datum.source),
            &waiter.waiting.source,
            &waiter.at.group,
            &candidates,
        )? {
            false => {}
            true => {
                self.excluded = true;
                return match lifted {
                    true => self.source.land(cx, self.scope, x, &mut self.dirty),
                    false => Ok(()),
                };
            }
        }
        cx.lease_stored(stored);
        if changes {
            self.changed = true;
        }
        let step = cx.rounds().after_fire(spent, stays);
        let colls = waiter.colls.to_vec();
        let group = waiter.at.group.clone();
        let channel = self.channel(coll)?;
        let data = self.source.incoming_record(cx, self.scope, &x, coll)?;
        cx.fire_offer_group(
            channel,
            data,
            x.persist,
            waiter.waiting,
            group,
            candidates,
            // Decision D17: a lifted lead is a removed record that the transaction issues again.
            x.issuer(),
            // Added by decision 102 (plan v4 C7.22, rule CR-19 case 3): a persistent lead stays
            // stored, so its re-offer is not the job's own.
            x.offered(),
        )?;
        self.mark_dirty(&colls);
        match peeks {
            true => {
                if x.in_flight {
                    let send = Work {
                        coll,
                        record: x.record.clone(),
                        persist: x.persist,
                        own: false,
                        restore: None,
                    };
                    self.work.push(send);
                }
            }
            false => {
                let mut others = Vec::<ParDatum>::with_capacity(records.len());
                others.extend(records.into_iter().map(|(record, _)| record));
                let element_random = Blake2b512Random::from_bytes(&x.record.random_state);
                retire_list_members::<Src::Discipline>(
                    cx,
                    channel,
                    others,
                    &element_random,
                    self.seal.as_ref(),
                )?;
            }
        }
        if let FireStep::Reissue(cause) = step {
            self.stop = Some(cause);
        }
        Ok(())
    }

    /// LIFT-AND-REOFFER (joins plan section 4.6): a stored pair fires with both sides stored.
    /// The least group position whose record is not persistent is lifted out of its collection
    /// with `K_lift` and offered again to the waiter, with its identity. A persistent record is
    /// never lifted: its re-offer is a persistent produce with its identity, and it stays stored.
    /// A fire that the plan may not stage lands the lifted record again, and the plan stops
    /// (decision D18).
    fn lift_and_reoffer(
        &mut self,
        cx: &mut Cx<'_, '_>,
        waiter: Waiter,
        bound: Vec<Bound>,
    ) -> Result<(), SpaceError> {
        let lifted = bound.iter().position(|entry| !entry.persist);
        let position = lifted.unwrap_or(0);
        let entry = bound
            .get(position)
            .ok_or(SpaceError::Inconsistent("a cascade fire binds no record"))?;
        let EntryAt::Stored(index) = entry.at else {
            return Err(SpaceError::Inconsistent(
                "a cascade fire binds an element in flight",
            ));
        };
        let coll = *waiter
            .colls
            .get(position)
            .ok_or(SpaceError::Inconsistent("a position has no collection"))?;
        // Added by decision 124 (L6, CR30 D-b): the fire takes one lease for each stored datum
        // that its check proved (VJ V11). It takes them after the exclusion check (decision D18).
        let stored = stored_count(&bound);
        self.touch_all(cx, &waiter.colls)?;
        let peeks = !waiter.waiting.peeks.is_empty();
        // A stored pair fires: a waiter that is not persistent leaves, and without a peek the
        // fire spends the bound entries that are not persistent.
        let changes =
            !waiter.waiting.persist || (!peeks && bound.iter().any(|entry| !entry.persist));
        let (x, datum) =
            self.source
                .stored_element(cx, self.scope, coll, index, lifted.is_some())?;
        // What the fire spends is read before the lift moves the records of `coll`.
        let retiring = match peeks {
            true => None,
            // Changed by decision 101 (rule CR-13): the hook takes no members argument.
            false => Some(self.source.before_fire(
                cx,
                self.scope,
                FireSite::Cascade,
                &waiter.colls,
                &bound,
                Some(&x),
            )?),
        };
        if lifted.is_some() {
            let step = i64::try_from(cx.rounds().fired())
                .map_err(|_| SpaceError::Inconsistent("a lift step overflows i64"))?;
            let counter = self.bumped(coll)?;
            self.lift(cx, coll, &datum, index, counter, step)?;
        }
        // The re-offered record is the element in flight of the fire. The lift removed the record
        // at `index` of `coll`, so each later record of `coll` moved down by one
        // (`SpaceTxn::remove_records`).
        let shift = lifted.map(|_| (coll, index));
        let mut fired = bound;
        for (place, (slot, &slot_coll)) in fired.iter_mut().zip(&waiter.colls).enumerate() {
            slot.at = match (place == position, slot.at, shift) {
                (true, _, _) => EntryAt::Incoming,
                (false, EntryAt::Stored(at), Some((removed_coll, removed)))
                    if slot_coll == removed_coll && at > removed =>
                {
                    EntryAt::Stored(at - 1)
                }
                (false, at, _) => at,
            };
        }
        let spent = !x.persist && !peeks;
        let stays = waiter.waiting.persist;
        let candidates = self.candidates(cx, &waiter.colls, &fired, Some(&x))?;
        let incoming = candidates
            .get(position)
            .ok_or(SpaceError::Inconsistent("a fire position has no candidate"))?;
        // Decision D18: the exclusion check follows the checks of the fire and the lift.
        match fire_excluded(
            cx,
            RSpaceOperationSource::Produce(&incoming.datum.source),
            &waiter.waiting.source,
            &waiter.at.group,
            &candidates,
        )? {
            false => {}
            true => {
                self.excluded = true;
                return match lifted {
                    Some(_) => self.source.land(cx, self.scope, x, &mut self.dirty),
                    None => Ok(()),
                };
            }
        }
        cx.lease_stored(stored);
        if changes {
            self.changed = true;
        }
        let sends = match peeks {
            true => self.second_sends(cx, &waiter.colls, &fired, Some(&x), Some(position))?,
            false => Vec::new(),
        };
        let step = cx.rounds().after_fire(spent, stays);
        let colls = waiter.colls.to_vec();
        let group = waiter.at.group.clone();
        let channel = self.channel(coll)?;
        let data = self.source.incoming_record(cx, self.scope, &x, coll)?;
        cx.fire_offer_group(
            channel,
            data,
            x.persist,
            waiter.waiting,
            group,
            candidates,
            // Decision D17: a lifted record is a removed record that the transaction issues
            // again. The plan issues again a persistent record that it does not lift.
            x.issuer(),
            // Added by decision 102 (plan v4 C7.22, rule CR-19 case 3): a persistent record that
            // the cascade re-offers without a lift stays stored, so its re-offer is not the job's
            // own.
            x.offered(),
        )?;
        self.mark_dirty(&colls);
        match retiring {
            None => self.push_work(sends),
            Some(retiring) => {
                // The re-offered record is the element whose fire retires the bound set classes,
                // as the datum of a produce-side fire is (decision 50).
                let element_random = Blake2b512Random::from_bytes(&x.record.random_state);
                self.source.retire_spent(
                    cx,
                    self.scope,
                    retiring,
                    &colls,
                    &element_random,
                    self.seal.as_ref(),
                    &mut self.dirty,
                )?;
            }
        }
        if let FireStep::Reissue(cause) = step {
            self.stop = Some(cause);
        }
        Ok(())
    }

    /// The lift of the stored record `datum` at the index `index` of the collection `coll`: a
    /// consume fire of `K_lift`, which removes the record and is never dispatched
    /// (`spaces::settle`). A collection with a counter keys `K_lift` by the counter value
    /// `counter` of the transaction and the step `step`, as the settle does. A collection without
    /// a counter (the set, decision 50) keys it by the source hash of the record, as `K_retire` is
    /// keyed (F3), so every lift of a set has an identity of its own also when a re-issue repeats
    /// the random state and the step. `K_lift` carries the stored seal of the job (cost mapping
    /// C1.3).
    fn lift(
        &mut self,
        cx: &mut Cx<'_, '_>,
        coll: usize,
        datum: &ParDatum,
        index: usize,
        counter: Option<i64>,
        step: i64,
    ) -> Result<(), SpaceError> {
        let channel = self.channel(coll)?;
        let matched = cx
            .bind(&LIFT_PATTERN, &datum.a)
            .ok_or(SpaceError::Inconsistent(
                "a stored record does not match the lift pattern",
            ))?;
        let random = self
            .lift_random
            .get_or_insert_with(|| RandomPurpose::Lift.derive(&self.random))
            .clone();
        let continuation = match counter {
            Some(counter) => lift_continuation(counter, step, &random, self.seal.clone()),
            None => retire_continuation(&datum.source.hash, &random, self.seal.clone()),
        };
        let view_index = i32::try_from(index)
            .map_err(|_| SpaceError::Inconsistent("a record index exceeds i32"))?;
        let mut channels = Vec::<Par>::with_capacity(1);
        channels.push(channel.clone());
        let mut patterns = Vec::<BindPattern>::with_capacity(1);
        patterns.push((*LIFT_PATTERN).clone());
        let mut candidates = Vec::<ParCandidate>::with_capacity(1);
        candidates.push(ConsumeCandidate {
            channel: channel.clone(),
            datum: Datum {
                a: matched,
                persist: datum.persist,
                source: datum.source.clone(),
                size: datum.size,
            },
            removed_datum: datum.a.clone().into(),
            datum_index: view_index,
        });
        cx.lift(channels, patterns, continuation, candidates)
    }

    /// COMMIT (joins plan section 4.10): the finish of the source, then the re-issue of the
    /// transaction. A quiescent transaction re-issues the operation when its element is still in
    /// flight. A stopped transaction with owed work re-issues one `SettleOp` with the cascade
    /// state, and otherwise the operation.
    fn commit(
        mut self,
        cx: &mut Cx<'_, '_>,
        op: SpaceOp,
    ) -> Result<Option<SpaceReissue>, SpaceError> {
        self.source
            .finish(cx, self.scope, self.changed, &self.random)?;
        let pending: Vec<Work> = {
            let mut pending = Vec::new();
            for work in std::mem::take(&mut self.work).into_iter().rev() {
                match work.own {
                    true => self.own = Own::InFlight,
                    false => pending.push(work),
                }
            }
            pending
        };
        let owed = !pending.is_empty() || (self.cascades() && self.dirty.iter().any(|&mark| mark));
        let settle_fields = match (&self.stop, owed) {
            (Some(_), true) => Some(self.settle_fields(&op)?),
            (Some(_), false) | (None, _) => None,
        };
        let resume = self.resume(cx, op)?;
        match (self.stop, settle_fields) {
            (None, _) | (Some(_), None) => Ok(resume),
            (Some(cause), Some(mut settle)) => {
                let mut seeds: Vec<CollectionKey> = Vec::new();
                if self.cascades() {
                    for (coll, &mark) in self.dirty.iter().enumerate() {
                        if !mark {
                            continue;
                        }
                        let key = &collection(self.scope, coll)?.key;
                        if *key == settle.key {
                            continue;
                        }
                        seeds.push(key.clone());
                    }
                }
                let mut pending_produces = Vec::<PendingProduce>::with_capacity(pending.len());
                for work in pending {
                    pending_produces.push(PendingProduce {
                        key: collection(self.scope, work.coll)?.key.clone(),
                        record: work.record,
                        persist: work.persist,
                        restore: work.restore,
                    });
                }
                settle.cascade = Some(Box::new(CascadeState {
                    seeds,
                    pending: pending_produces,
                    resume: resume.map(Box::new),
                }));
                Ok(Some(cx.reissue(SpaceOp::Settle(settle), cause)))
            }
        }
    }

    /// The fields of the settle job that continues a stopped transaction of `op`: the space, the
    /// key and the channel of the operation (of the first bind of a join), its random state and
    /// its stored seal.
    fn settle_fields(&self, op: &SpaceOp) -> Result<SettleOp, SpaceError> {
        match op {
            SpaceOp::Produce(produce) => Ok(settle_operation(generic::OpView::Produce(produce))),
            SpaceOp::Consume(consume) => Ok(settle_operation(generic::OpView::Consume(consume))),
            SpaceOp::Settle(settle) => Ok(SettleOp {
                space: settle.space,
                key: settle.key.clone(),
                channel: settle.channel.clone(),
                random_state: settle.random_state.clone(),
                stored: settle.stored.clone(),
                cascade: None,
            }),
            SpaceOp::Join(join) => {
                let first = join
                    .binds
                    .first()
                    .ok_or(SpaceError::Inconsistent("a join has no bind"))?;
                Ok(SettleOp {
                    space: join.space,
                    key: first.key.clone(),
                    channel: first.channel.clone(),
                    random_state: join.body.random_state.clone(),
                    stored: join.stored.clone(),
                    cascade: None,
                })
            }
        }
    }

    /// The re-issue of the operation (decision 43 order): `None` when its element settled. A
    /// produce and a consume keep the order of their first round when they are persistent, and
    /// a join keeps the order of each bind. A settle re-issues the re-issue that it carries.
    fn resume(&self, cx: &Cx<'_, '_>, op: SpaceOp) -> Result<Option<SpaceReissue>, SpaceError> {
        let cause = self
            .own_cause
            .or(self.stop)
            .unwrap_or(ReissueCause::DivergentPair);
        match op {
            SpaceOp::Settle(settle) => Ok(settle
                .cascade
                .and_then(|cascade| cascade.resume)
                .map(|resume| *resume)),
            op => match self.own {
                Own::Settled => Ok(None),
                Own::NotStarted | Own::InFlight => {
                    let reissued = match op {
                        SpaceOp::Produce(produce) => {
                            let coll = self.scope.index_of_key(&produce.key)?;
                            let ord = self.ord_on(coll)?;
                            SpaceOp::Produce(ProduceOp {
                                reissued_ord: produce.persistent.then_some(ord),
                                ..produce
                            })
                        }
                        SpaceOp::Consume(consume) => {
                            let coll = self.scope.index_of_key(&consume.key)?;
                            let ord = self.ord_on(coll)?;
                            SpaceOp::Consume(ConsumeOp {
                                reissued_ord: consume.persistent.then_some(ord),
                                ..consume
                            })
                        }
                        SpaceOp::Join(join) => {
                            let reissued_ords = match join.persistent {
                                true => {
                                    let mut ords = Vec::<i64>::with_capacity(join.binds.len());
                                    for bind in &join.binds {
                                        let coll = self.scope.index_of_key(&bind.key)?;
                                        ords.push(self.ord_on(coll)?);
                                    }
                                    Some(ords)
                                }
                                false => None,
                            };
                            SpaceOp::Join(JoinOp {
                                reissued_ords,
                                ..join
                            })
                        }
                        SpaceOp::Settle(settle) => SpaceOp::Settle(settle),
                    };
                    Ok(Some(cx.reissue(reissued, cause)))
                }
            },
        }
    }
}

/// Added by decision 124 (L6): the number of stored entries of `bound`. The check of a fire
/// proves each one (`Engine::admits`, TH-6), and the fire takes one lease for each (TH-9).
fn stored_count(bound: &[Bound]) -> usize {
    bound
        .iter()
        .filter(|entry| matches!(entry.at, EntryAt::Stored(_)))
        .count()
}

/// Added by decision D18 (rules R5 and R7): true when the plan may not stage the fire of the
/// consume `consume` with the candidates `candidates`. The operation `incoming` is the incoming
/// side of the fire. The produces of the candidates take the order of a COMM: by channel hash,
/// then by hash, then by persistence (`COMM::new`). A site asks after each check that can refuse
/// or fail the fire (`Cx::excludes`).
///
/// Changed by the base change to ca-canary (rule R6 of the replay design): the seq claims of the
/// fire over its waiter channels `channels` and its candidates come first
/// ([`Cx::check_fire_claims`]), because a refused claim fails the fire. A fire of the join
/// engine can use a channel of another collection, such as a PathMap prefix. Rigged replay then
/// raises each `SeqConcurrent` of play at the same place, also for a fire that its record does
/// not hold.
fn fire_excluded(
    cx: &mut Cx<'_, '_>,
    incoming: RSpaceOperationSource<'_>,
    consume: &Consume,
    channels: &[Par],
    candidates: &[ParCandidate],
) -> Result<bool, SpaceError> {
    cx.check_fire_claims(channels, candidates)?;
    let mut produces = Vec::<&Produce>::with_capacity(candidates.len());
    produces.extend(candidates.iter().map(|candidate| &candidate.datum.source));
    produces.sort_by(|a, b| {
        a.channel_hash
            .cmp(&b.channel_hash)
            .then_with(|| a.hash.cmp(&b.hash))
            .then_with(|| a.persistent.cmp(&b.persistent))
    });
    Ok(cx.excludes(incoming, consume, &produces))
}

/// True when the lane `lane` of a bind sees an entry of the level `level` (decision 38).
fn visible(lane: Option<Lane>, level: Option<Level>) -> Result<bool, SpaceError> {
    match (lane, level) {
        (Some(lane), Some(level)) => Ok(lane.sees(level)),
        (None, None) => Ok(true),
        (Some(_), None) | (None, Some(_)) => Err(SpaceError::Inconsistent(
            "a lane and a level do not belong to one discipline",
        )),
    }
}

/// True when `claim` is one of `claimed`. Two record claims compare their places. Two class
/// claims of one collection compare their keys, the hashes first (DR-90).
fn is_claimed(claimed: &[Claim], claim: &Claim) -> Result<bool, SpaceError> {
    for other in claimed {
        let same = match (other, claim) {
            (Claim::Record { coll, at }, Claim::Record { coll: c, at: a }) => coll == c && at == a,
            (
                Claim::Class { coll, key, hash },
                Claim::Class {
                    coll: c, key: k, ..
                },
            ) => *coll == *c && same_class(key, hash, k)?,
            (Claim::Record { .. }, Claim::Class { .. })
            | (Claim::Class { .. }, Claim::Record { .. }) => false,
        };
        if same {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use models::rhoapi::expr::ExprInstance;
    use models::rhoapi::tagged_continuation::TaggedCont;
    use models::rhoapi::{Expr, ParWithRandom};
    use models::rust::space_factory_urn::{SpaceFactoryUrn, SpaceInner, SpaceOuter};
    use models::rust::utils::{
        new_elist_par, new_freevar_par, new_freevar_var, new_gint_par, new_gstring_par,
    };
    use rspace_plus_plus::rspace::rspace::RSpace;
    use rspace_plus_plus::rspace::rspace_interface::ISpace;
    use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
    use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
    use rspace_plus_plus::rspace::space_store_handle::SpaceStoreHandle;

    use super::*;
    use crate::rust::interpreter::accounting::costs::Cost;
    use crate::rust::interpreter::accounting::CostManager;
    use crate::rust::interpreter::matcher::r#match::Matcher;
    use crate::rust::interpreter::reified::charges::JobCharges;
    use crate::rust::interpreter::spaces::agent::{
        run_op, JoinBind, SpaceAgent, SpaceCreation, SpaceOutcome,
    };
    use crate::rust::interpreter::spaces::families::FamilyAgent;
    use crate::rust::interpreter::spaces::namespace::{Durability, SID_LEN};
    use crate::rust::interpreter::spaces::types::qualifier::SpaceQualifier;

    type ParRSpace = RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>;

    const SPACE: NativeSpace = NativeSpace {
        sid: [11; SID_LEN],
        durability: Durability::Durable,
    };

    fn int(value: i64) -> Par { new_gint_par(value, Vec::new(), false) }

    fn string(value: &str) -> Par { new_gstring_par(value.to_string(), Vec::new(), false) }

    fn key_of(channel: &Par) -> CollectionKey {
        CollectionKey::of_channel(channel).expect("a channel has a key")
    }

    fn data_of(channel: &Par) -> Par {
        namespace::gprivate(namespace::data_channel(SPACE, &key_of(channel)))
    }

    fn named(name: &str) -> TaggedContinuation {
        TaggedContinuation {
            tagged_cont: Some(TaggedCont::ParBody(ParWithRandom {
                body: Some(string(name)),
                random_state: Blake2b512Random::create_from_bytes(name.as_bytes()).to_bytes(),
            })),
            guard: None,
            seal: None,
        }
    }

    fn body_of(name: &str) -> ParWithRandom {
        match named(name).tagged_cont {
            Some(TaggedCont::ParBody(body)) => body,
            Some(TaggedCont::ScalaBodyRef(_)) | None => ParWithRandom::default(),
        }
    }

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

    /// A space of the family `outer:inner` over a fresh play space.
    async fn space_of_outer(outer: SpaceOuter, inner: SpaceInner) -> (ParRSpace, SpaceEnv) {
        let mut stores = InMemoryStoreManager::new();
        let host = ParRSpace::create(
            stores.r_space_stores().await.expect("in-memory stores"),
            Arc::new(Box::new(Matcher)),
        )
        .expect("an in-memory space");
        let env = SpaceEnv {
            store: SpaceStoreHandle::new(host.clone()),
            cost: CostManager::new(Cost::create(10_000_000, "join engine test")),
            charges: JobCharges::new(),
            volatile: Default::default(),
            origin: Default::default(),
        };
        let family = SpaceFactoryUrn::all()
            .find(|urn| urn.outer == outer && urn.inner == inner)
            .expect("a factory family");
        let config = SpaceConfig::new(
            SPACE.sid,
            outer.as_str(),
            inner.as_str(),
            SpaceQualifier::Default,
        )
        .to_par();
        FamilyAgent
            .prepare_create(&env, SpaceCreation {
                space: SPACE,
                config,
                handle_pattern: BindPattern {
                    patterns: Vec::new(),
                    remainder: Some(new_freevar_var(0)),
                    free_count: 1,
                },
                handle_continuation: named("handle"),
                random: Blake2b512Random::create_from_bytes(b"join engine factory"),
                stored: None,
                family,
            })
            .await
            .expect("the creation stages")
            .commit()
            .await
            .expect("the creation commits");
        host.take_event_log().await;
        (host, env)
    }

    /// A space of the family `hashmap:inner` over a fresh play space.
    async fn space_of(inner: SpaceInner) -> (ParRSpace, SpaceEnv) {
        space_of_outer(SpaceOuter::HashMap, inner).await
    }

    fn send(channel: &Par, value: i64, persistent: bool) -> SpaceOp {
        SpaceOp::Produce(ProduceOp {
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
        })
    }

    fn receive(channel: &Par, name: &str, pattern: BindPattern) -> SpaceOp {
        SpaceOp::Consume(ConsumeOp {
            space: SPACE,
            key: key_of(channel),
            channel: channel.clone(),
            pattern,
            body: body_of(name),
            persistent: false,
            peek: false,
            guard: None,
            query: None,
            seal: None,
            stored: None,
            reissued_ord: None,
        })
    }

    fn join(binds: &[(&Par, BindPattern)], name: &str, peek: bool) -> SpaceOp {
        SpaceOp::Join(JoinOp {
            space: SPACE,
            binds: binds
                .iter()
                .map(|(channel, pattern)| JoinBind {
                    key: key_of(channel),
                    channel: (*channel).clone(),
                    pattern: pattern.clone(),
                    query: None,
                })
                .collect(),
            body: body_of(name),
            persistent: false,
            peek,
            guard: None,
            seal: None,
            stored: None,
            reissued_ords: None,
        })
    }

    async fn run(env: &SpaceEnv, op: SpaceOp) -> SpaceOutcome {
        run_op(&FamilyAgent, env, op)
            .await
            .expect("the operation commits")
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

    fn fire(name: &str, values: &[i64]) -> (String, Vec<Par>) {
        (
            name.to_string(),
            values.iter().map(|&value| int(value)).collect(),
        )
    }

    /// The payloads of the records of the collection of `channel`, in the order of the store.
    async fn payloads(host: &ParRSpace, channel: &Par) -> Vec<Vec<Par>> {
        let mut values: Vec<(i64, Vec<Par>)> = host
            .get_data(&data_of(channel))
            .await
            .into_iter()
            .map(|datum| {
                let (ord, _) = record::pq_datum_slots(&datum.a).expect("a datum record");
                let payload = record::unwrap_pq_datum(&datum.a)
                    .expect("a datum record")
                    .datum
                    .pars;
                (ord, payload)
            })
            .collect();
        values.sort_by(|left, right| left.0.cmp(&right.0).then(left.1.len().cmp(&right.1.len())));
        values.into_iter().map(|(_, payload)| payload).collect()
    }

    #[tokio::test]
    async fn space_join_engine_queue_join_parks_then_fires_on_the_second_send() {
        let (host, env) = space_of(SpaceInner::Queue).await;
        let (a, b) = (string("a"), string("b"));
        let parked = run(&env, join(&[(&a, any()), (&b, any())], "j", false)).await;
        assert!(parked.fires.is_empty());
        let stored = run(&env, send(&a, 1, false)).await;
        assert!(stored.fires.is_empty());
        assert_eq!(payloads(&host, &a).await, vec![vec![int(1)]]);
        let outcome = run(&env, send(&b, 2, false)).await;
        assert_eq!(fired(&outcome), vec![fire("j", &[1, 2])]);
        assert!(host.get_data(&data_of(&a)).await.is_empty());
        assert!(host.get_data(&data_of(&b)).await.is_empty());
        assert!(host.get_joins(data_of(&a)).await.is_empty());
        assert!(host.get_joins(data_of(&b)).await.is_empty());
    }

    #[tokio::test]
    async fn space_join_engine_queue_join_fires_from_both_heads() {
        let (host, env) = space_of(SpaceInner::Queue).await;
        let (a, b) = (string("a"), string("b"));
        for (channel, value) in [(&a, 1), (&a, 3), (&b, 2)] {
            run(&env, send(channel, value, false)).await;
        }
        let outcome = run(&env, join(&[(&b, any()), (&a, any())], "j", false)).await;
        // The body sees the binds in bind order: b first, then a. The head of a is 1.
        assert_eq!(fired(&outcome), vec![fire("j", &[2, 1])]);
        assert_eq!(payloads(&host, &a).await, vec![vec![int(3)]]);
        // A head that does not match blocks the join: the head of a is 3, not 5.
        let blocked = run(&env, join(&[(&a, exactly(5)), (&b, any())], "k", false)).await;
        assert!(blocked.fires.is_empty());
        run(&env, send(&b, 4, false)).await;
        assert_eq!(payloads(&host, &b).await, vec![vec![int(4)]]);
    }

    #[tokio::test]
    async fn space_join_engine_cascade_fires_an_exposed_head() {
        let (host, env) = space_of(SpaceInner::Queue).await;
        let (q1, q2) = (string("q1"), string("q2"));
        run(&env, send(&q2, 10, false)).await;
        run(&env, send(&q2, 20, false)).await;
        // W waits on q1 and q2, and V waits behind W on q2 (decision 11).
        run(&env, join(&[(&q1, any()), (&q2, any())], "w", false)).await;
        let behind = run(&env, receive(&q2, "v", any())).await;
        assert!(behind.fires.is_empty());
        // A send on q1 fires W with the head 10 of q2, and the cascade then fires V with 20.
        let outcome = run(&env, send(&q1, 1, false)).await;
        assert_eq!(fired(&outcome), vec![fire("w", &[1, 10]), fire("v", &[20])]);
        assert!(host.get_data(&data_of(&q2)).await.is_empty());
        assert!(host
            .get_waiting_continuations(vec![data_of(&q2)])
            .await
            .is_empty());
    }

    #[tokio::test]
    async fn space_join_engine_peek_join_sends_the_stored_records_again() {
        let (host, env) = space_of(SpaceInner::Bag).await;
        let (a, b) = (string("a"), string("b"));
        run(&env, send(&a, 1, false)).await;
        run(&env, send(&b, 2, false)).await;
        let before_a = host.get_data(&data_of(&a)).await;
        let before_b = host.get_data(&data_of(&b)).await;
        let outcome = run(&env, join(&[(&a, any()), (&b, any())], "p", true)).await;
        assert_eq!(fired(&outcome), vec![fire("p", &[1, 2])]);
        // Rule E: the peek fire removes both records, and the transaction sends them again with
        // their bytes, so with their identities.
        assert_eq!(host.get_data(&data_of(&a)).await, before_a);
        assert_eq!(host.get_data(&data_of(&b)).await, before_b);
    }

    #[tokio::test]
    async fn space_join_engine_repeated_channel_binds_distinct_records() {
        let (host, env) = space_of(SpaceInner::Bag).await;
        let a = string("a");
        run(&env, send(&a, 1, false)).await;
        let parked = run(&env, join(&[(&a, any()), (&a, any())], "d", false)).await;
        assert!(parked.fires.is_empty(), "one record cannot bind two binds");
        let outcome = run(&env, send(&a, 2, false)).await;
        let values = fired(&outcome);
        assert_eq!(values.len(), 1);
        let (_, mut bound) = values.into_iter().next().expect("one fire");
        bound.sort_by_key(|par| format!("{par:?}"));
        let mut expected = vec![int(1), int(2)];
        expected.sort_by_key(|par| format!("{par:?}"));
        assert_eq!(bound, expected);
        assert!(host.get_data(&data_of(&a)).await.is_empty());
    }

    // ── White-box tests of the classification, the scope and the windows ────────────────────

    use crate::rust::interpreter::spaces::disciplines::queue::QueueDiscipline;
    use crate::rust::interpreter::spaces::disciplines::stack::StackDiscipline;
    use crate::rust::interpreter::spaces::generic::begin_collection;
    use crate::rust::interpreter::spaces::outer::hashmap::HashMapOuter;

    type Queue = GenericSpace<HashMapOuter, QueueDiscipline>;

    /// The route of `op` on the collection of `channel`.
    async fn classified(env: &SpaceEnv, channel: &Par, op: &SpaceOp) -> JoinRoute {
        let mut opened = begin_collection(&HashMapOuter, env, SPACE, &key_of(channel), channel)
            .await
            .expect("the collection opens");
        classify(&Queue::default(), &mut opened, op).expect("the operation classifies")
    }

    #[tokio::test]
    async fn space_join_engine_classification_routes_a_collection_without_other_groups_alone() {
        let (_host, env) = space_of(SpaceInner::Queue).await;
        let a = string("a");
        // No join group: the single route.
        assert_eq!(
            classified(&env, &a, &send(&a, 1, false)).await,
            JoinRoute::Single
        );
        // The own group only: the single route.
        run(&env, receive(&a, "w", exactly(9))).await;
        assert_eq!(
            classified(&env, &a, &send(&a, 1, false)).await,
            JoinRoute::Single
        );
    }

    #[tokio::test]
    async fn space_join_engine_scope_closes_over_the_join_groups() {
        let (_host, env) = space_of(SpaceInner::Queue).await;
        let (a, b, c, d) = (string("a"), string("b"), string("c"), string("d"));
        // W1 joins a and b, and W2 joins b and c. A send on a reaches c through b.
        run(&env, join(&[(&a, any()), (&b, exactly(5))], "w1", false)).await;
        run(&env, join(&[(&b, exactly(6)), (&c, any())], "w2", false)).await;
        let route = classified(&env, &a, &send(&a, 1, false)).await;
        let JoinRoute::Join(scope) = route else {
            panic!("a send on a joined collection runs in the join engine");
        };
        let mut keys = vec![key_of(&a), key_of(&b), key_of(&c)];
        keys.sort();
        assert_eq!(
            scope
                .collections
                .iter()
                .map(|collection| collection.key.clone())
                .collect::<Vec<_>>(),
            keys
        );
        assert_eq!(scope.own, vec![key_of(&a)]);
        assert!(!scope.covers(&scope.own));
        assert!(scope.covers(&keys));
        // The lock keys: the config and the space counter, then the counter and the data channel
        // of each collection in ascending key order.
        assert_eq!(scope.lock_keys().len(), 2 + 2 * keys.len());
        for (pair, key) in scope.lock_keys()[2..].chunks(2).zip(&keys) {
            assert_eq!(pair, [
                namespace::gprivate(namespace::collection_counter(SPACE, key)),
                namespace::gprivate(namespace::data_channel(SPACE, key)),
            ]);
        }
        // A collection outside every join keeps the single route.
        let route = classified(&env, &d, &send(&d, 1, false)).await;
        assert_eq!(route, JoinRoute::Single);
        // A join always classifies as a join, with its binds as its own collections.
        let route = classified(&env, &d, &join(&[(&d, any()), (&a, any())], "j", false)).await;
        let JoinRoute::Join(scope) = route else {
            panic!("a join runs in the join engine");
        };
        assert_eq!(scope.own.len(), 2);
        assert_eq!(scope.collections.len(), 4);
    }

    #[test]
    fn space_join_engine_place_follows_the_head_rule() {
        let queue: KeyedSource<'_, HashMapOuter, QueueDiscipline> = KeyedSource {
            outer: std::marker::PhantomData,
            discipline: &QueueDiscipline,
        };
        let stack: KeyedSource<'_, HashMapOuter, StackDiscipline> = KeyedSource {
            outer: std::marker::PhantomData,
            discipline: &StackDiscipline,
        };
        let stored = [2, 5, 8];
        // A fresh element joins the tail of a queue and the top of a stack.
        assert_eq!(queue.place(Side::Data, Placement::Fresh, 9, &stored), Ok(3));
        assert_eq!(queue.place(Side::Data, Placement::Fresh, 9, &[]), Ok(0));
        assert_eq!(stack.place(Side::Data, Placement::Fresh, 9, &stored), Ok(0));
        // A carried order takes its place: behind the lesser orders of a queue, below the
        // greater orders of a stack.
        assert_eq!(
            queue.place(Side::Data, Placement::Carried, 6, &stored),
            Ok(2)
        );
        assert_eq!(
            queue.place(Side::Data, Placement::Carried, 1, &stored),
            Ok(0)
        );
        assert_eq!(
            stack.place(Side::Data, Placement::Carried, 6, &stored),
            Ok(1)
        );
        assert_eq!(
            stack.place(Side::Data, Placement::Carried, 9, &stored),
            Ok(0)
        );
        assert_eq!(
            queue.place(Side::Data, Placement::Carried, 5, &stored),
            Err(SpaceError::Inconsistent(
                "an element in flight shares its order with a stored entry"
            ))
        );
    }

    #[test]
    fn space_join_engine_head_window_places_the_element_in_flight() {
        let queue: KeyedSource<'_, HashMapOuter, QueueDiscipline> = KeyedSource {
            outer: std::marker::PhantomData,
            discipline: &QueueDiscipline,
        };
        // The stored orders 8, 2 and 5 at the indices 0, 1 and 2 of the view.
        let records = [(8, 0), (2, 1), (5, 2)];
        let stored = |index| Entry {
            at: EntryAt::Stored(index),
            level: None,
        };
        let incoming = Entry {
            at: EntryAt::Incoming,
            level: None,
        };
        assert_eq!(
            queue.head_window(&records, 2, None),
            Ok(vec![stored(1), stored(2)])
        );
        assert_eq!(
            queue.head_window(&records, 5, None),
            Ok(vec![stored(1), stored(2), stored(0)])
        );
        let element = |ord, placement| Incoming {
            coll: 0,
            record: ListParWithRandom::default(),
            payload: ListParWithRandom::default(),
            source: Produce::create(&int(0), &ListParWithRandom::default(), false),
            persist: false,
            ord,
            level: None,
            placement,
            own: true,
            in_flight: true,
            restore: None,
        };
        // A fresh element of a queue is at the tail: it is in a window of four entries only.
        assert_eq!(
            queue.head_window(&records, 2, Some(&element(9, Placement::Fresh))),
            Ok(vec![stored(1), stored(2)])
        );
        assert_eq!(
            queue.head_window(&records, 4, Some(&element(9, Placement::Fresh))),
            Ok(vec![stored(1), stored(2), stored(0), incoming])
        );
        // A carried order 3 takes the second place of the head order.
        assert_eq!(
            queue.head_window(&records, 2, Some(&element(3, Placement::Carried))),
            Ok(vec![stored(1), incoming])
        );
    }

    // ── Smoke tests of the other window shapes ───────────────────────────────────────────────

    use crate::rust::interpreter::spaces::agent::QueryParams;

    /// A join with a query `priority = level` on the binds of `levels` (`None`: no query).
    fn join_with_lanes(binds: &[(&Par, BindPattern, Option<i64>)], name: &str) -> SpaceOp {
        SpaceOp::Join(JoinOp {
            space: SPACE,
            binds: binds
                .iter()
                .map(|(channel, pattern, level)| JoinBind {
                    key: key_of(channel),
                    channel: (*channel).clone(),
                    pattern: pattern.clone(),
                    query: level.map(|level| QueryParams {
                        payload: Vec::new(),
                        named: BTreeMap::from([("priority".to_string(), int(level))]),
                    }),
                })
                .collect(),
            body: body_of(name),
            persistent: false,
            peek: false,
            guard: None,
            seal: None,
            stored: None,
            reissued_ords: None,
        })
    }

    /// A send of `value` on `channel` with the param `priority = level`.
    fn send_level(channel: &Par, value: i64, level: i64) -> SpaceOp {
        match send(channel, value, false) {
            SpaceOp::Produce(produce) => SpaceOp::Produce(ProduceOp {
                params: BTreeMap::from([("priority".to_string(), int(level))]),
                ..produce
            }),
            other => other,
        }
    }

    #[tokio::test]
    async fn space_join_engine_priority_lanes_see_their_levels() {
        let (host, env) = space_of(SpaceInner::PriorityQueue).await;
        let (p, q) = (string("p"), string("q"));
        run(&env, send_level(&p, 10, 0)).await;
        run(&env, send_level(&p, 20, 1)).await;
        run(&env, send(&q, 30, false)).await;
        // The lane of level 1 sees the head of level 1 only, and the bind on q sees every level.
        let outcome = run(
            &env,
            join_with_lanes(&[(&p, any(), Some(1)), (&q, any(), None)], "lanes"),
        )
        .await;
        assert_eq!(fired(&outcome), vec![fire("lanes", &[20, 30])]);
        assert_eq!(payloads(&host, &p).await, vec![vec![int(10)]]);
        // An unrestricted bind takes the head of the least level.
        run(&env, send(&q, 40, false)).await;
        let outcome = run(
            &env,
            join_with_lanes(&[(&p, any(), None), (&q, any(), None)], "any"),
        )
        .await;
        assert_eq!(fired(&outcome), vec![fire("any", &[10, 40])]);
    }

    #[tokio::test]
    async fn space_join_engine_set_bind_retires_its_class() {
        let (host, env) = space_of(SpaceInner::Set).await;
        let (s, t) = (string("s"), string("t"));
        for value in [1, 2] {
            run(&env, send(&s, value, false)).await;
        }
        // A second member of the class of 1, with another random state.
        let SpaceOp::Produce(member) = send(&s, 1, false) else {
            panic!("a send is a produce");
        };
        run(
            &env,
            SpaceOp::Produce(ProduceOp {
                data: ListParWithRandom {
                    random_state: Blake2b512Random::create_from_bytes(b"another member").to_bytes(),
                    ..member.data
                },
                ..member
            }),
        )
        .await;
        run(&env, send(&t, 9, false)).await;
        assert_eq!(host.get_data(&data_of(&s)).await.len(), 3);
        let outcome = run(&env, join(&[(&s, exactly(1)), (&t, any())], "j", false)).await;
        assert_eq!(fired(&outcome), vec![fire("j", &[9])]);
        // The fire binds one member of the class of 1 and retires the other one.
        assert_eq!(payloads(&host, &s).await, vec![vec![int(2)]]);
        assert!(host.get_data(&data_of(&t)).await.is_empty());
    }

    #[tokio::test]
    async fn space_join_engine_cell_holds_one_waiter() {
        let (host, env) = space_of(SpaceInner::Cell).await;
        let (c1, c2) = (string("c1"), string("c2"));
        run(&env, send(&c1, 1, false)).await;
        let parked = run(&env, join(&[(&c1, any()), (&c2, any())], "w", false)).await;
        assert!(parked.fires.is_empty());
        // The waiter of the join holds the waiter slot of c1 (F15).
        assert_eq!(
            run_op(
                &FamilyAgent,
                &env,
                join(&[(&c1, any()), (&c2, exactly(7))], "x", false)
            )
            .await,
            Err(SpaceError::CellOccupied)
        );
        let outcome = run(&env, send(&c2, 2, false)).await;
        assert_eq!(fired(&outcome), vec![fire("w", &[1, 2])]);
        assert!(host.get_data(&data_of(&c1)).await.is_empty());
    }

    #[tokio::test]
    async fn space_join_engine_stack_cascade_fires_after_a_pop() {
        let (host, env) = space_of(SpaceInner::Stack).await;
        let (s1, s2) = (string("s1"), string("s2"));
        run(&env, send(&s1, 1, false)).await;
        run(&env, send(&s1, 2, false)).await;
        // W needs 1 on s1, under the top 2: it waits.
        let parked = run(&env, join(&[(&s1, exactly(1)), (&s2, any())], "w", false)).await;
        assert!(parked.fires.is_empty());
        let stored = run(&env, send(&s2, 5, false)).await;
        assert!(stored.fires.is_empty(), "the top of s1 blocks W");
        // A pop of s1 takes 2. Then 1 is the top of s1, and the cascade fires W. The literal
        // pattern of W on s1 binds no value, so W binds 5 only.
        let outcome = run(&env, receive(&s1, "v", any())).await;
        assert_eq!(fired(&outcome), vec![fire("v", &[2]), fire("w", &[5])]);
        assert!(host.get_data(&data_of(&s1)).await.is_empty());
        assert!(host.get_data(&data_of(&s2)).await.is_empty());
    }

    // ── Decision 50: the set cascade (finding F-JF-1) ────────────────────────────────────────

    /// A send of `value` on the set collection `channel` with the random state of `seed`, and the
    /// source hash of its record, which places it in the canonical order of DR-75.
    fn seeded_send(
        channel: &Par,
        value: i64,
        seed: &str,
        persistent: bool,
    ) -> (SpaceOp, Blake2b256Hash) {
        let SpaceOp::Produce(op) = send(channel, value, persistent) else {
            panic!("a send is a produce");
        };
        let op = ProduceOp {
            data: ListParWithRandom {
                random_state: Blake2b512Random::create_from_bytes(seed.as_bytes()).to_bytes(),
                ..op.data
            },
            ..op
        };
        let record = record::wrap_datum(0, &op.data);
        let hash = Produce::create(&data_of(channel), &record, persistent).hash;
        (SpaceOp::Produce(op), hash)
    }

    #[tokio::test]
    async fn space_join_engine_set_cascade_fires_a_waiter_that_a_class_move_exposes() {
        let (host, env) = space_of(SpaceInner::Set).await;
        let s = string("s");
        // The class of 1 has a non-persistent member a1 and a persistent member a2, and b is the
        // class of 2. The canonical order is a1, b, a2.
        let (a1, a1_hash) = seeded_send(&s, 1, "a1", false);
        let (b, b_hash) = (0..)
            .map(|seed| seeded_send(&s, 2, &format!("b{seed}"), false))
            .find(|(_, hash)| *hash > a1_hash)
            .expect("a seed orders b after a1");
        let (a2, a2_hash) = (0..)
            .map(|seed| seeded_send(&s, 1, &format!("a2-{seed}"), true))
            .find(|(_, hash)| *hash > b_hash)
            .expect("a seed orders a2 after b");
        for op in [a1, b, a2] {
            run(&env, op).await;
        }
        host.take_event_log().await;
        // W binds any value and then 1. The first bind takes a1, which claims its record and the
        // class of 1. The class holds the persistent a2, so the second bind takes a2: W fires at
        // its arrival, with no `K_lift` and no `K_retire`.
        let outcome = run(&env, join(&[(&s, any()), (&s, exactly(1))], "w", false)).await;
        assert_eq!(fired(&outcome), vec![fire("w", &[1])]);
        let log = host.take_event_log().await;
        let comms = comms_of(&log);
        let [comm] = comms.as_slice() else {
            panic!("one COMM of W, not {}", comms.len());
        };
        assert_eq!(bound_sources(comm), vec![a1_hash, a2_hash.clone()]);
        // V then fires with a2, which stays. The set keeps b and a2.
        let outcome = run(&env, receive(&s, "v", exactly(1))).await;
        assert_eq!(fired(&outcome), vec![fire("v", &[])]);
        let log = host.take_event_log().await;
        let comms = comms_of(&log);
        let [comm] = comms.as_slice() else {
            panic!("one COMM of V, not {}", comms.len());
        };
        assert_eq!(bound_sources(comm), vec![a2_hash.clone()]);
        let mut stored: Vec<Blake2b256Hash> = dr75_records(&host, &s)
            .await
            .into_iter()
            .map(|(produce, _)| produce.hash)
            .collect();
        stored.sort();
        let mut expected = vec![b_hash, a2_hash];
        expected.sort();
        assert_eq!(stored, expected, "the set keeps b and a2");
        assert!(host
            .get_waiting_continuations(vec![data_of(&s), data_of(&s)])
            .await
            .is_empty());
    }

    // ── Decision 102 (decision 119 G1) and decision 101: the receive of a set ────────────────

    // Added by decision 102 (plan v4 C5.4 and C5.6): the tests of the one-bind fire of a set
    // read the COMMs of the log, guard a waiter and replay from a script.
    use models::rhoapi::var::VarInstance;
    use models::rhoapi::{EEq, EVar, Var};
    // Added by decision 102 (plan v4 C5.3): the pick tests read the DR-75 order of the store.
    use rspace_plus_plus::rspace::space_store_handle::{
        canonical_continuation_order, canonical_data_order,
    };
    use rspace_plus_plus::rspace::trace::event::{Event, COMM};

    use crate::rust::interpreter::spaces::disciplines::bag::BagDiscipline;
    use crate::rust::interpreter::spaces::generic::prepare_collection_op;
    // Changed by decision 102 (plan v4 C5.3): the pick tests replay from per-source rows.
    use crate::rust::interpreter::spaces::test_support::{
        recorded, replaying, replaying_rows, ScriptedRow, ScriptedSource,
    };

    /// Added by decision 102 (rule CR-1): the runs of a play test of a random pick, each on a
    /// fresh space. A pick of two candidates keeps one order in all runs with probability
    /// 2^-63.
    const PICK_RUNS: usize = 64;

    /// Added by decision 101 (rule CR-13): the COMMs of the event log `log`, in log order. The
    /// COMM of an anchor (rule R0 of the replay design) consumes on the config channel `C(sid)`
    /// only. It is not a COMM of the program, so the list leaves it out.
    fn comms_of(log: &[Event]) -> Vec<&COMM> {
        let config = [
            rspace_plus_plus::rspace::hashing::stable_hash_provider::hash(&namespace::gprivate(
                namespace::config_channel(SPACE),
            )),
        ];
        log.iter()
            .filter_map(|event| match event {
                Event::Comm(comm) if comm.consume.channel_hashes != config => Some(comm),
                Event::Comm(_) | Event::IoEvent(_) => None,
            })
            .collect()
    }

    /// Added by decision 101 (rule CR-13): the source hashes of the produces that `comm` binds.
    fn bound_sources(comm: &COMM) -> Vec<Blake2b256Hash> {
        comm.produces
            .iter()
            .map(|produce| produce.hash.clone())
            .collect()
    }

    /// Added by decision 101 (rule CR-13): a peek receive whose body is the string `name`.
    fn peek_receive(channel: &Par, name: &str, pattern: BindPattern) -> SpaceOp {
        let SpaceOp::Consume(op) = receive(channel, name, pattern) else {
            panic!("a receive is a consume");
        };
        SpaceOp::Consume(ConsumeOp { peek: true, ..op })
    }

    /// Added by decision 124 (L3): a join with the guard `guard`.
    fn guarded_join(binds: &[(&Par, BindPattern)], name: &str, guard: Option<Par>) -> SpaceOp {
        let SpaceOp::Join(op) = join(binds, name, false) else {
            panic!("a join is a join");
        };
        SpaceOp::Join(JoinOp { guard, ..op })
    }

    /// Added by decision 102 (plan v4 C5.6): the guard `x == value` over the first bound
    /// variable.
    fn equals(value: i64) -> Par {
        let bound = Par {
            exprs: vec![Expr {
                expr_instance: Some(ExprInstance::EVarBody(EVar {
                    v: Some(Var {
                        var_instance: Some(VarInstance::BoundVar(0)),
                    }),
                })),
            }],
            ..Par::default()
        };
        Par {
            exprs: vec![Expr {
                expr_instance: Some(ExprInstance::EEqBody(EEq {
                    p1: Some(bound),
                    p2: Some(int(value)),
                })),
            }],
            ..Par::default()
        }
    }

    /// Added by decision 124 (L3, J1 ruling 2): a fresh space of the discipline `inner` where the
    /// join `w` over the collections `s` and `t` parks, so an operation on `s` runs in the join
    /// engine. The patterns of `w` refuse every send of these tests. Each send of `stored` is
    /// stored, and the log starts empty.
    async fn joined_space(inner: SpaceInner, stored: &[SpaceOp]) -> (ParRSpace, SpaceEnv) {
        let (host, env) = space_of(inner).await;
        let (s, t) = (string("s"), string("t"));
        let parked = run(
            &env,
            join(&[(&s, exactly(-1)), (&t, exactly(-1))], "w", false),
        )
        .await;
        assert!(parked.fires.is_empty(), "the join parks");
        for op in stored {
            let outcome = run(&env, op.clone()).await;
            assert!(outcome.fires.is_empty(), "the send is stored");
        }
        host.take_event_log().await;
        (host, env)
    }

    /// Added by decision 102 (decision 119 G1) and decision 101 (rule CR-13): a fresh set space
    /// where the join `w` over the collections `s` and `t` parks, so a receive on `s` runs in
    /// the join engine. The patterns of `w` refuse every send of these tests. Each send of
    /// `stored` is stored, and the log starts empty.
    async fn joined_set(stored: &[SpaceOp]) -> (ParRSpace, SpaceEnv) {
        joined_space(SpaceInner::Set, stored).await
    }

    /// Added by decision 124 (L3, J1 ruling 2): runs `op` on the collection of `channel` with the
    /// discipline `D` in a scripted replay whose recorded row is `comms` for every source, and
    /// commits it in the play store.
    async fn run_replaying<D: Discipline>(
        env: &SpaceEnv,
        channel: &Par,
        comms: Option<Vec<COMM>>,
        op: SpaceOp,
    ) -> SpaceOutcome {
        let mut opened = begin_collection(&HashMapOuter, env, SPACE, &key_of(channel), channel)
            .await
            .expect("phase A");
        opened.txn = replaying(opened.txn, comms);
        prepare_collection_op(&GenericSpace::<HashMapOuter, D>::default(), env, opened, op)
            .await
            .expect("the operation stages")
            .commit()
            .await
            .expect("the operation commits")
    }

    /// Added by decision 102 (decision 119 G1, rule CR-12) and decision 101 (rule CR-13): a
    /// single-bind receive on a set collection that a join names runs in the join engine.
    /// Under every pick, its fire binds the first member of the class in DR-75 order over
    /// `[D]`, and one `K_retire` COMM over `[D]` retires each other member, in DR-75 order.
    #[tokio::test]
    async fn space_join_engine_set_receive_binds_the_first_member_and_retires_the_others() {
        let s = string("s");
        let mut stored = Vec::<SpaceOp>::with_capacity(4);
        let mut order = Vec::<Blake2b256Hash>::with_capacity(3);
        for seed in ["m1", "m2", "m3"] {
            let (op, hash) = seeded_send(&s, 1, seed, false);
            stored.push(op);
            order.push(hash);
        }
        stored.push(send(&s, 2, false));
        order.sort();
        let mut expected = Vec::<Vec<Blake2b256Hash>>::with_capacity(order.len());
        expected.extend(order.iter().map(|hash| vec![hash.clone()]));
        for _ in 0..PICK_RUNS {
            let (host, env) = joined_set(&stored).await;
            let outcome = run(&env, receive(&s, "k", exactly(1))).await;
            assert_eq!(fired(&outcome), vec![fire("k", &[])]);
            let log = host.take_event_log().await;
            let comms = comms_of(&log);
            for comm in &comms {
                assert_eq!(comm.consume.channel_hashes.len(), 1, "over [D]");
                assert!(comm.peeks.is_empty(), "no peek");
            }
            let bound: Vec<Vec<Blake2b256Hash>> =
                comms.iter().map(|comm| bound_sources(comm)).collect();
            assert_eq!(
                bound, expected,
                "the fire binds the first member in DR-75 order, then the others retire in DR-75 \
                 order"
            );
            assert_eq!(payloads(&host, &s).await, vec![vec![int(2)]]);
        }
    }

    /// Added by decision 101 (rule CR-13): a peek receive on a set collection that a join names
    /// binds one record over `[D]` and retires nothing. The transaction sends the record again
    /// (Rule E), so every record stays with its identity.
    #[tokio::test]
    async fn space_join_engine_set_peek_binds_one_record_and_retires_nothing() {
        let s = string("s");
        let mut stored = Vec::<SpaceOp>::with_capacity(4);
        for seed in ["m1", "m2", "m3"] {
            stored.push(seeded_send(&s, 1, seed, false).0);
        }
        stored.push(send(&s, 2, false));
        let (host, env) = joined_set(&stored).await;
        let mut before = host.get_data(&data_of(&s)).await;
        before.sort_by(|left, right| left.source.hash.cmp(&right.source.hash));
        let outcome = run(&env, peek_receive(&s, "p", exactly(1))).await;
        assert_eq!(fired(&outcome), vec![fire("p", &[])]);
        let log = host.take_event_log().await;
        let comms = comms_of(&log);
        let [comm] = comms.as_slice() else {
            panic!("one COMM, and no retire: {comms:?}");
        };
        assert_eq!(comm.consume.channel_hashes.len(), 1, "over [D]");
        assert_eq!(comm.produces.len(), 1, "one bind");
        assert!(!comm.peeks.is_empty(), "a peek");
        let mut after = host.get_data(&data_of(&s)).await;
        after.sort_by(|left, right| left.source.hash.cmp(&right.source.hash));
        assert_eq!(after, before);
    }

    /// Rules R5 and R7 (decision D18): a replayed send of the join engine with a Stored row does
    /// not fire. Its search and its guard pass, but the recorded row holds no COMM. So the send
    /// is stored at its place, and the waiter stays. In play the same send fires the waiter. The
    /// send of a bag is the declared first row of its job (rule R0). So the script holds the row
    /// of the send that the play run logged, and no row of the anchor, as such a log does.
    #[tokio::test]
    async fn space_join_engine_offer_stores_an_excluded_fire() {
        let s = string("s");
        let mut played: Option<Produce> = None;
        for replay in [false, true] {
            let (host, env) = joined_space(SpaceInner::Bag, &[]).await;
            let parked = run(&env, receive(&s, "k", any())).await;
            assert!(parked.fires.is_empty(), "the waiter parks");
            host.take_event_log().await;
            let op = send(&s, 1, false);
            let outcome = match replay {
                true => {
                    let rows = vec![ScriptedRow {
                        source: ScriptedSource::Produce(
                            played.clone().expect("the play run logs the send"),
                        ),
                        comms: Some(Vec::new()),
                    }];
                    run_replaying_rows::<HashMapOuter, BagDiscipline>(&env, &s, rows, op).await
                }
                false => run(&env, op).await,
            };
            let log = host.take_event_log().await;
            let waiting = host
                .get_waiting_continuations(vec![data_of(&s)])
                .await
                .len();
            match replay {
                true => {
                    assert!(outcome.fires.is_empty(), "replay excludes the fire");
                    assert_eq!(
                        payloads(&host, &s).await,
                        vec![vec![int(1)]],
                        "the send is stored"
                    );
                    assert_eq!(waiting, 1, "the waiter stays");
                }
                false => {
                    assert_eq!(
                        fired(&outcome),
                        vec![fire("k", &[1])],
                        "play fires the waiter"
                    );
                    assert!(
                        payloads(&host, &s).await.is_empty(),
                        "the fire spends the send"
                    );
                    assert_eq!(waiting, 0, "the fire spends the waiter");
                    played = comms_of(&log)
                        .first()
                        .and_then(|comm| comm.produces.first())
                        .cloned();
                }
            }
        }
    }

    /// Rules R5 and R7 (decision D18): a replayed receive of the join engine with a Stored row
    /// does not fire. Its search and its guard pass, but the recorded row holds no COMM. So the
    /// waiter parks at its place, and the send stays. In play the same receive fires with the
    /// send. The receive of a bag is the declared first row of its job (rule R0). So the script
    /// holds the row of the receive that the play run logged, and no row of the anchor, as such a
    /// log does.
    #[tokio::test]
    async fn space_join_engine_receive_parks_at_an_excluded_fire() {
        let s = string("s");
        let mut played: Option<Consume> = None;
        for replay in [false, true] {
            let (host, env) = joined_space(SpaceInner::Bag, &[send(&s, 1, false)]).await;
            let op = receive(&s, "k", any());
            let outcome = match replay {
                true => {
                    let rows = vec![ScriptedRow {
                        source: ScriptedSource::Consume(
                            played.clone().expect("the play run logs the receive"),
                        ),
                        comms: Some(Vec::new()),
                    }];
                    run_replaying_rows::<HashMapOuter, BagDiscipline>(&env, &s, rows, op).await
                }
                false => run(&env, op).await,
            };
            let log = host.take_event_log().await;
            let waiting = host
                .get_waiting_continuations(vec![data_of(&s)])
                .await
                .len();
            match replay {
                true => {
                    assert!(outcome.fires.is_empty(), "replay excludes the fire");
                    assert_eq!(waiting, 1, "the waiter parks");
                    assert_eq!(
                        payloads(&host, &s).await,
                        vec![vec![int(1)]],
                        "the send stays"
                    );
                }
                false => {
                    assert_eq!(
                        fired(&outcome),
                        vec![fire("k", &[1])],
                        "play fires the waiter"
                    );
                    assert_eq!(waiting, 0, "the fire spends the waiter");
                    assert!(
                        payloads(&host, &s).await.is_empty(),
                        "the fire spends the send"
                    );
                    played = comms_of(&log).first().map(|comm| comm.consume.clone());
                }
            }
        }
    }

    // ── Decision 102 (plan v4 C5.3, rules CR-1, CR-3, CR-4 and F3): the picks of the windows ──

    /// Added by decision 102 (plan v4 C5.3): runs `op` on the collection of `channel` in a
    /// scripted replay, and commits it in the play store. The agent has the discipline `D` and
    /// the outer store `S`. The replay answers from the per-source rows `rows`. The transaction
    /// opens over the HashMap channels, as `FamilyAgent` opens it for every family
    /// (families.rs:836).
    async fn run_replaying_rows<S: OuterStore, D: Discipline>(
        env: &SpaceEnv,
        channel: &Par,
        rows: Vec<ScriptedRow>,
        op: SpaceOp,
    ) -> SpaceOutcome {
        let mut opened = begin_collection(&HashMapOuter, env, SPACE, &key_of(channel), channel)
            .await
            .expect("phase A");
        opened.txn = replaying_rows(opened.txn, rows);
        prepare_collection_op(&GenericSpace::<S, D>::default(), env, opened, op)
            .await
            .expect("the operation stages")
            .commit()
            .await
            .expect("the operation commits")
    }

    /// Added by decision 102 (plan v4 C5.3): the records of the collection of `channel` in the
    /// canonical order of DR-75, each with its produce and its payload.
    async fn dr75_records(host: &ParRSpace, channel: &Par) -> Vec<(Produce, Vec<Par>)> {
        let stored = host.get_data(&data_of(channel)).await;
        let order = canonical_data_order(&stored);
        let mut records = Vec::<(Produce, Vec<Par>)>::with_capacity(order.len());
        for index in order {
            let datum = stored.get(index).expect("a canonical index of the store");
            let payload = record::unwrap_pq_datum(&datum.a)
                .expect("a datum record")
                .datum
                .pars;
            records.push((datum.source.clone(), payload));
        }
        records
    }

    /// Added by decision 102 (plan v4 C5.3): the values of `fires` with the values of each fire
    /// sorted, for a fire whose bind order of one collection the test does not fix.
    fn sorted_values(fires: Vec<(String, Vec<Par>)>) -> Vec<(String, Vec<Par>)> {
        let mut sorted = Vec::<(String, Vec<Par>)>::with_capacity(fires.len());
        for (name, mut values) in fires {
            values.sort_by_key(|par| format!("{par:?}"));
            sorted.push((name, values));
        }
        sorted
    }

    /// Added by decision 102 (plan v4 C5.3, rules CR-1 and CR-4): a receive of need 1 on a bag
    /// with two matching records binds the record that the recorded COMM names, here the
    /// DR-75-second record. The per-source row of the consume of the receive names it. That
    /// consume is the consume of the same receive in play over the same records.
    #[tokio::test]
    async fn space_join_engine_receive_window_names_the_recorded_record_first() {
        let s = string("s");
        let stored = vec![send(&s, 1, false), send(&s, 2, false)];
        let (host, env) = joined_space(SpaceInner::Bag, &stored).await;
        let played = run(&env, receive(&s, "k", any())).await;
        assert_eq!(played.fires.len(), 1, "the receive fires in play");
        let log = host.take_event_log().await;
        let consume = comms_of(&log)
            .first()
            .expect("the fire is a COMM")
            .consume
            .clone();
        let (host, env) = joined_space(SpaceInner::Bag, &stored).await;
        let records = dr75_records(&host, &s).await;
        let [(_, first), (second, second_payload)] = records.as_slice() else {
            panic!("two records: {records:?}");
        };
        let rows = vec![ScriptedRow {
            source: ScriptedSource::Consume(consume.clone()),
            comms: Some(vec![recorded(consume, vec![second.clone()])]),
        }];
        let outcome = run_replaying_rows::<HashMapOuter, BagDiscipline>(
            &env,
            &s,
            rows,
            receive(&s, "k", any()),
        )
        .await;
        assert_eq!(fired(&outcome), vec![(
            "k".to_string(),
            second_payload.clone()
        )]);
        assert_eq!(payloads(&host, &s).await, vec![first.clone()]);
        let log = host.take_event_log().await;
        assert_eq!(
            comms_of(&log).first().map(|comm| bound_sources(comm)),
            Some(vec![second.hash.clone()])
        );
    }

    /// Added by decision 103 (decision 118 E1, rule CR-8): a join that names the bag collection
    /// `s` twice takes one deterministic list, the DR-75 order, in both roles. It binds the two
    /// DR-75-first records in play. In replay a COMM that names the DR-75-third record does not
    /// change the bound pair. Changed by decision D18 (rule R5): the recorded row also holds the
    /// COMM of the fire in play, so replay stages the fire.
    #[tokio::test]
    async fn space_join_engine_repeated_collection_window_keeps_dr75_in_replay() {
        let s = string("s");
        let stored = vec![send(&s, 1, false), send(&s, 2, false), send(&s, 3, false)];
        let mut played: Option<COMM> = None;
        for replay in [false, true] {
            let (host, env) = joined_space(SpaceInner::Bag, &stored).await;
            let records = dr75_records(&host, &s).await;
            let [(_, first), (_, second), (third, third_payload)] = records.as_slice() else {
                panic!("three records: {records:?}");
            };
            let op = join(&[(&s, any()), (&s, any())], "d", false);
            let outcome = match replay {
                true => {
                    let consume =
                        Consume::create(&vec![data_of(&s)], &vec![any()], &named("d"), false);
                    let mut comms = Vec::<COMM>::with_capacity(2);
                    comms.push(recorded(consume, vec![third.clone()]));
                    comms.push(played.clone().expect("the play run records the fire"));
                    run_replaying::<BagDiscipline>(&env, &s, Some(comms), op).await
                }
                false => run(&env, op).await,
            };
            let log = host.take_event_log().await;
            match replay {
                true => {}
                false => {
                    played = comms_of(&log)
                        .into_iter()
                        .find(|comm| comm.produces.len() == 2)
                        .cloned();
                }
            }
            let mut pair = first.clone();
            pair.extend(second.iter().cloned());
            assert_eq!(
                sorted_values(fired(&outcome)),
                sorted_values(vec![("d".to_string(), pair)]),
                "replay {replay}"
            );
            assert_eq!(
                payloads(&host, &s).await,
                vec![third_payload.clone()],
                "replay {replay}"
            );
        }
    }

    /// Added by decision 102 (plan v4 C5.3, rules CR-1 and CR-4): two waiters of a bag can fire
    /// with a send. The per-source row of the produce of the send names the DR-75-second waiter,
    /// and it fires. That produce is the produce of the same send in play after the same parks.
    #[tokio::test]
    async fn space_join_engine_offer_meets_the_named_waiter_first() {
        let s = string("s");
        let names = ["k1", "k2"];
        let (host, env) = joined_space(SpaceInner::Bag, &[]).await;
        for name in names {
            let parked = run(&env, receive(&s, name, any())).await;
            assert!(parked.fires.is_empty(), "the receive parks");
        }
        host.take_event_log().await;
        run(&env, send(&s, 5, false)).await;
        let log = host.take_event_log().await;
        let produce = comms_of(&log)
            .first()
            .and_then(|comm| comm.produces.first())
            .expect("the send fires")
            .clone();
        let (host, env) = joined_space(SpaceInner::Bag, &[]).await;
        let mut consumes = Vec::<(&str, Consume)>::with_capacity(names.len());
        for name in names {
            let parked = run(&env, receive(&s, name, any())).await;
            assert!(parked.fires.is_empty(), "the receive parks");
            let waiting = host.get_waiting_continuations(vec![data_of(&s)]).await;
            let source = waiting
                .into_iter()
                .map(|waiter| waiter.source)
                .find(|source| consumes.iter().all(|(_, known)| known != source))
                .expect("the new waiter");
            consumes.push((name, source));
        }
        host.take_event_log().await;
        let waiting = host.get_waiting_continuations(vec![data_of(&s)]).await;
        let order = canonical_continuation_order(&waiting);
        let second = order
            .get(1)
            .and_then(|index| waiting.get(*index))
            .expect("the DR-75-second waiter")
            .source
            .clone();
        let (name, _) = consumes
            .iter()
            .find(|(_, source)| *source == second)
            .expect("a parked waiter");
        let rows = vec![ScriptedRow {
            source: ScriptedSource::Produce(produce.clone()),
            comms: Some(vec![recorded(second.clone(), vec![produce])]),
        }];
        let outcome =
            run_replaying_rows::<HashMapOuter, BagDiscipline>(&env, &s, rows, send(&s, 5, false))
                .await;
        assert_eq!(fired(&outcome), vec![fire(name, &[5])]);
        let log = host.take_event_log().await;
        assert_eq!(
            comms_of(&log).first().map(|comm| comm.consume.clone()),
            Some(second)
        );
    }

    /// Added by decision 102 (plan v4 C5.3, rules CR-1 and CR-3): in play a receive of need 1 on
    /// a bag picks its record at random. Over `PICK_RUNS` fresh spaces with two matching records,
    /// it binds each record in some run.
    #[tokio::test]
    async fn space_join_engine_play_window_pick_varies() {
        let s = string("s");
        let stored = vec![send(&s, 1, false), send(&s, 2, false)];
        let mut runs = Vec::<Vec<(String, Vec<Par>)>>::with_capacity(PICK_RUNS);
        for _ in 0..PICK_RUNS {
            let (_, env) = joined_space(SpaceInner::Bag, &stored).await;
            runs.push(fired(&run(&env, receive(&s, "k", any())).await));
        }
        for fires in &runs {
            assert!(
                *fires == vec![fire("k", &[1])] || *fires == vec![fire("k", &[2])],
                "the receive binds one record: {fires:?}"
            );
        }
        for value in [1, 2] {
            assert!(
                runs.contains(&vec![fire("k", &[value])]),
                "some run binds {value}"
            );
        }
    }

    /// Added by decision 102 (plan v4 C5.3, rule F3): the cascade search keeps DR-75 in play. The
    /// set collection `s` holds two classes, and the guarded join `w` over `t` and `s` admits
    /// only the DR-75-first record of `s`. A send on `t` offers x to `w`. The offer picks the
    /// window of `s` at random, so in some runs the guard refuses its tuple, and x is stored.
    /// The cascade then searches `w` over the DR-75 window of `s` and fires it after a lift. So
    /// `w` fires with the DR-75-first record in every one of `PICK_RUNS` play runs, and some
    /// runs fire it in the cascade.
    #[tokio::test]
    async fn cascade_search_keeps_dr75_windows() {
        let (s, t) = (string("s"), string("t"));
        let mut cascaded = 0usize;
        for _ in 0..PICK_RUNS {
            let (host, env) = space_of(SpaceInner::Set).await;
            for value in [1, 2] {
                run(&env, send(&s, value, false)).await;
            }
            let records = dr75_records(&host, &s).await;
            let [(_, first), (_, other)] = records.as_slice() else {
                panic!("two records: {records:?}");
            };
            let first_value = match *first == vec![int(1)] {
                true => 1,
                false => 2,
            };
            // The variable of the last bind is 0, so the guard reads the value of s.
            let waiter = guarded_join(&[(&t, any()), (&s, any())], "w", Some(equals(first_value)));
            let parked = run(&env, waiter).await;
            assert!(parked.fires.is_empty(), "t holds no record, so w parks");
            host.take_event_log().await;
            let outcome = run(&env, send(&t, 5, false)).await;
            assert_eq!(fired(&outcome), vec![fire("w", &[5, first_value])]);
            assert_eq!(payloads(&host, &s).await, vec![other.clone()]);
            let log = host.take_event_log().await;
            cascaded += usize::from(comms_of(&log).len() >= 2);
        }
        assert!(
            cascaded >= 1,
            "some run fires w in the cascade, after a lift"
        );
    }

    /// Added by decision 103 (decision 118 E1, rule CR-8): `x_first` moves the element in flight
    /// to the front and keeps the order of the other entries.
    #[test]
    fn space_join_engine_x_first_moves_the_element_in_flight_to_the_front() {
        let stored = |index: usize| Entry {
            at: EntryAt::Stored(index),
            level: None,
        };
        let incoming = Entry {
            at: EntryAt::Incoming,
            level: None,
        };
        assert_eq!(x_first(vec![stored(2), stored(0), incoming]), vec![
            incoming,
            stored(2),
            stored(0)
        ]);
        assert_eq!(x_first(vec![stored(1), incoming, stored(3)]), vec![
            incoming,
            stored(1),
            stored(3)
        ]);
        assert_eq!(x_first(vec![incoming, stored(4)]), vec![
            incoming,
            stored(4)
        ]);
        assert_eq!(x_first(vec![stored(1), stored(3)]), vec![
            stored(1),
            stored(3)
        ]);
        assert_eq!(x_first(Vec::new()), Vec::<Entry>::new());
    }

    // ── Decision 118 (C6, rule (a)): the claims of persistent entries ─────────────────────────

    /// Added by decision 103 (decision 118, rule CR-9): sends of `value` on the set collection
    /// `channel`, one for each persistence of `persists`, whose records follow each other in the
    /// canonical order of DR-75, each with the source hash of its record.
    fn ordered_class(
        channel: &Par,
        value: i64,
        persists: &[bool],
    ) -> Vec<(SpaceOp, Blake2b256Hash)> {
        let mut sends = Vec::<(SpaceOp, Blake2b256Hash)>::with_capacity(persists.len());
        for (member, &persistent) in persists.iter().enumerate() {
            let send = (0..)
                .map(|seed| seeded_send(channel, value, &format!("m{member}-{seed}"), persistent))
                .find(|(_, hash)| sends.last().is_none_or(|(_, last)| last < hash))
                .expect("a seed orders the member after the member before");
            sends.push(send);
        }
        sends
    }

    /// Added by decision 103 (decision 118, rule CR-9): the source hashes of the records of the
    /// collection of `channel`, sorted.
    async fn stored_sources(host: &ParRSpace, channel: &Par) -> Vec<Blake2b256Hash> {
        let mut sources: Vec<Blake2b256Hash> = host
            .get_data(&data_of(channel))
            .await
            .into_iter()
            .map(|datum| datum.source.hash)
            .collect();
        sources.sort();
        sources
    }

    /// Added by decision 103 (decision 118, rule CR-9, decision-c6 §6.13): a later position of
    /// the search skips a non-persistent member of a claimed set class only when the class has no
    /// persistent member. One class holds [a1, a2!!] or [a1, a2, a3!!] in the canonical order of
    /// DR-75. The join [c, c] keeps the DR-75 window (E1), and it binds the window entries
    /// Stored(0) and Stored(1): a1 and a2. No rig of this module builds an engine with its
    /// transaction context, so the test reads the bound entries from the COMM of the fire.
    #[tokio::test]
    async fn search_claimed_class_skips_only_non_persistent_members() {
        for persists in [&[false, true][..], &[false, false, true][..]] {
            let (host, env) = space_of(SpaceInner::Set).await;
            let c = string("c");
            let members = ordered_class(&c, 1, persists);
            for (op, _) in &members {
                run(&env, op.clone()).await;
            }
            let window: Vec<Blake2b256Hash> = dr75_records(&host, &c)
                .await
                .into_iter()
                .map(|(produce, _)| produce.hash)
                .collect();
            let expected: Vec<Blake2b256Hash> =
                members.iter().map(|(_, hash)| hash.clone()).collect();
            assert_eq!(window, expected, "the members follow each other in DR-75");
            host.take_event_log().await;
            let outcome = run(&env, join(&[(&c, any()), (&c, any())], "w", false)).await;
            assert_eq!(fired(&outcome), vec![fire("w", &[1, 1])]);
            let log = host.take_event_log().await;
            let comms = comms_of(&log);
            let [comm] = comms.as_slice() else {
                panic!("one COMM and no K_retire, not {} COMMs", comms.len());
            };
            assert_eq!(
                bound_sources(comm),
                window[..2].to_vec(),
                "the search binds Stored(0) and Stored(1) of the window"
            );
        }
    }

    /// Added by decision 103 (decision 118, rule CR-9, C6.5, decision-c6 §6.13): a peek fire
    /// sends a persistent element in flight again once, also when it binds two positions. The
    /// peek join [(a, any), (b, any), (a, any)] over the stored 2 on b parks. The persistent 1
    /// on a binds both positions of a. The second sends then store 1 once on a and 2 once on b.
    /// The legacy search charge of `ca-canary` cannot price a persistent incoming element at two
    /// positions, so priced play refuses this fire (decision D29). The v6 executor makes searches
    /// free, and the test holds that guard (`CostManager::free_searches`).
    #[tokio::test]
    async fn second_sends_send_a_persistent_incoming_once() {
        let (host, env) = space_of(SpaceInner::Bag).await;
        let _free = env.cost.free_searches();
        let (a, b) = (string("a"), string("b"));
        run(&env, send(&b, 2, false)).await;
        let parked = run(
            &env,
            join(&[(&a, any()), (&b, any()), (&a, any())], "p", true),
        )
        .await;
        assert!(parked.fires.is_empty());
        let before_b = host.get_data(&data_of(&b)).await;
        let outcome = run(&env, send(&a, 1, true)).await;
        assert_eq!(fired(&outcome), vec![fire("p", &[1, 2, 1])]);
        let records = host.get_data(&data_of(&a)).await;
        let [record] = records.as_slice() else {
            panic!("a holds the element once, not {} records", records.len());
        };
        assert!(record.persist, "the element stays persistent");
        assert_eq!(payloads(&host, &a).await, vec![vec![int(1)]]);
        assert_eq!(
            host.get_data(&data_of(&b)).await,
            before_b,
            "b holds its record once, with its identity"
        );
    }

    /// Added by decision 103 (decision 118, rule CR-9, decision-c6 §6.13): a1 and the persistent
    /// a2 hold 1 in one class of a set, in this canonical order. The join [s, s] fires with a1
    /// and a2. The set then holds a2 only, and no `K_retire` occurs.
    #[tokio::test]
    async fn space_join_engine_set_free_class_binds_the_member_and_the_persistent_member() {
        let (host, env) = space_of(SpaceInner::Set).await;
        let s = string("s");
        let members = ordered_class(&s, 1, &[false, true]);
        for (op, _) in &members {
            run(&env, op.clone()).await;
        }
        host.take_event_log().await;
        let outcome = run(&env, join(&[(&s, any()), (&s, any())], "w", false)).await;
        assert_eq!(fired(&outcome), vec![fire("w", &[1, 1])]);
        let log = host.take_event_log().await;
        let comms = comms_of(&log);
        let [comm] = comms.as_slice() else {
            panic!("one COMM and no K_retire, not {} COMMs", comms.len());
        };
        let expected: Vec<Blake2b256Hash> = members.iter().map(|(_, hash)| hash.clone()).collect();
        assert_eq!(bound_sources(comm), expected);
        assert_eq!(stored_sources(&host, &s).await, vec![members[1].1.clone()]);
    }

    /// Added by decision 103 (decision 118, rule CR-9, decision-c6 §6.13): the regression of
    /// F-118-2. The setup of the test before, with a peek join. The fire stages with no
    /// `NotInView`, and its COMM binds a1 and a2. The set then holds a1 and a2, once each.
    #[tokio::test]
    async fn space_join_engine_set_peek_join_on_a_free_class_binds_two_records() {
        let (host, env) = space_of(SpaceInner::Set).await;
        let s = string("s");
        let members = ordered_class(&s, 1, &[false, true]);
        for (op, _) in &members {
            run(&env, op.clone()).await;
        }
        host.take_event_log().await;
        let outcome = run(&env, join(&[(&s, any()), (&s, any())], "p", true)).await;
        assert_eq!(fired(&outcome), vec![fire("p", &[1, 1])]);
        let log = host.take_event_log().await;
        let comms = comms_of(&log);
        let [comm] = comms.as_slice() else {
            panic!("one COMM, not {}", comms.len());
        };
        let mut expected: Vec<Blake2b256Hash> =
            members.iter().map(|(_, hash)| hash.clone()).collect();
        assert_eq!(bound_sources(comm), expected);
        expected.sort();
        assert_eq!(stored_sources(&host, &s).await, expected);
    }

    /// Added by decision 103 (decision 118, rule CR-9, C6.5, decision-c6 §6.13): the peek join
    /// [(a, any), (a, any)] parks on a bag. The persistent send of 1 fires it with [1, 1]. The
    /// element is sent again once, so a then holds it once. The legacy search charge of
    /// `ca-canary` cannot price a persistent incoming element at two positions, so priced play
    /// refuses this fire (decision D29). The v6 executor makes searches free, and the test holds
    /// that guard (`CostManager::free_searches`).
    #[tokio::test]
    async fn space_join_engine_peek_join_sends_a_persistent_element_once() {
        let (host, env) = space_of(SpaceInner::Bag).await;
        let _free = env.cost.free_searches();
        let a = string("a");
        let parked = run(&env, join(&[(&a, any()), (&a, any())], "p", true)).await;
        assert!(parked.fires.is_empty());
        let outcome = run(&env, send(&a, 1, true)).await;
        assert_eq!(fired(&outcome), vec![fire("p", &[1, 1])]);
        let records = host.get_data(&data_of(&a)).await;
        let [record] = records.as_slice() else {
            panic!("a holds the element once, not {} records", records.len());
        };
        assert!(record.persist, "the element stays persistent");
        assert_eq!(payloads(&host, &a).await, vec![vec![int(1)]]);
    }

    // ── Cost mapping C1.3: the seal of a lift ─────────────────────────────────────────────────

    use rspace_plus_plus::rspace::trace::event::IOEvent;

    /// Cost mapping C1.3: the `K_lift` of a cascade lift carries the stored seal of the job, which
    /// is the seal of the datum of a send. The setup is the one of
    /// `space_join_engine_cascade_fires_an_exposed_head`: the send on q1 fires w with the head 10
    /// of q2, and the cascade lifts 20 with the step 1 and the counter value of the bump of q2.
    #[tokio::test]
    async fn join_lift_takes_the_seal() {
        let (host, env) = space_of(SpaceInner::Queue).await;
        let (q1, q2) = (string("q1"), string("q2"));
        run(&env, send(&q2, 10, false)).await;
        run(&env, send(&q2, 20, false)).await;
        run(&env, join(&[(&q1, any()), (&q2, any())], "w", false)).await;
        run(&env, receive(&q2, "v", any())).await;
        let counter_channel =
            namespace::gprivate(namespace::collection_counter(SPACE, &key_of(&q2)));
        let counter = match host.get_data(&counter_channel).await.as_slice() {
            [datum] => record::counter_value(&datum.a).expect("a counter record"),
            other => panic!("the counter channel holds {} records", other.len()),
        };
        let seal = SealRecordProto {
            owner: vec![7; 32],
            kind: 1,
            origin: None,
        };
        let SpaceOp::Produce(op) = send(&q1, 1, false) else {
            panic!("a send is a produce");
        };
        let op = ProduceOp {
            data: ListParWithRandom {
                seal: Some(seal.clone()),
                ..op.data
            },
            ..op
        };
        host.take_event_log().await;
        run(&env, SpaceOp::Produce(op.clone())).await;
        let random =
            RandomPurpose::Lift.derive(&Blake2b512Random::from_bytes(&op.data.random_state));
        let lift = Consume::create(
            &vec![data_of(&q2)],
            &vec![lift_pattern()],
            &lift_continuation(counter, 1, &random, Some(seal)),
            false,
        );
        let log = host.take_event_log().await;
        let lifts: Vec<&Consume> = log
            .iter()
            .filter_map(|event| match event {
                Event::Comm(_) | Event::IoEvent(IOEvent::Produce(_)) => None,
                Event::IoEvent(IOEvent::Consume(consume)) => Some(consume),
            })
            .filter(|consume| consume.channel_hashes == lift.channel_hashes)
            .collect();
        assert_eq!(lifts, vec![&lift], "the K_lift of 20 carries the seal");
    }

    // Disabled by decision 132: the user withdrew plan v2 C7.12, so the resume of the join
    // engine re-issues a send that is not persistent with a fresh ord again (decision 43). This
    // test pinned the rule of C7.12.

    // ── Added by decision 124 (plan v4 C7.9) and decision 138: the list arm and the commit
    // capture of a VectorDB space of the join engine ─────────────────────────────────────────

    /// Added by decision 124: a fresh `hashmap:vectordb` space of two dimensions where the join w
    /// over the collections s and t parks, so a receive on s runs in the join engine, as
    /// `joined_space` builds it for the other disciplines. A VectorDB config needs its params
    /// `capacity` and `dimensions` (`vectordb::vdb_config`), which `space_of_outer` does not set.
    /// The patterns of w refuse every send of the test, and the log starts empty.
    async fn joined_vectordb_space() -> (ParRSpace, SpaceEnv) {
        let mut stores = InMemoryStoreManager::new();
        let host = ParRSpace::create(
            stores.r_space_stores().await.expect("in-memory stores"),
            Arc::new(Box::new(Matcher)),
        )
        .expect("an in-memory space");
        let env = SpaceEnv {
            store: SpaceStoreHandle::new(host.clone()),
            cost: CostManager::new(Cost::create(10_000_000, "join engine test")),
            charges: JobCharges::new(),
            volatile: Default::default(),
            origin: Default::default(),
        };
        let family = SpaceFactoryUrn::all()
            .find(|urn| urn.outer == SpaceOuter::HashMap && urn.inner == SpaceInner::VectorDb)
            .expect("a factory family");
        let mut config = SpaceConfig::new(
            SPACE.sid,
            SpaceOuter::HashMap.as_str(),
            SpaceInner::VectorDb.as_str(),
            SpaceQualifier::Default,
        );
        config.params.insert("capacity".to_string(), int(100));
        config.params.insert("dimensions".to_string(), int(2));
        FamilyAgent
            .prepare_create(&env, SpaceCreation {
                space: SPACE,
                config: config.to_par(),
                handle_pattern: BindPattern {
                    patterns: Vec::new(),
                    remainder: Some(new_freevar_var(0)),
                    free_count: 1,
                },
                handle_continuation: named("handle"),
                random: Blake2b512Random::create_from_bytes(b"join engine factory"),
                stored: None,
                family,
            })
            .await
            .expect("the creation stages")
            .commit()
            .await
            .expect("the creation commits");
        let (s, t) = (string("s"), string("t"));
        let parked = run(
            &env,
            join(&[(&s, exactly(-1)), (&t, exactly(-1))], "w", false),
        )
        .await;
        assert!(parked.fires.is_empty(), "the join parks");
        host.take_event_log().await;
        (host, env)
    }

    /// The list value of the vector `values`.
    fn vector_par(values: [f64; 2]) -> Par {
        let mut elements = Vec::<Par>::with_capacity(values.len());
        for value in values {
            elements.push(Par {
                exprs: vec![Expr {
                    expr_instance: Some(ExprInstance::GDouble(value.to_bits())),
                }],
                ..Par::default()
            });
        }
        new_elist_par(elements, Vec::new(), false, None, Vec::new(), false)
    }

    /// A send of the vector `values` on the VectorDB collection of `channel`, with the identity
    /// of a send of `value`.
    fn vector_send(channel: &Par, values: [f64; 2], value: i64, persistent: bool) -> SpaceOp {
        let SpaceOp::Produce(op) = send(channel, value, persistent) else {
            panic!("a send is a produce");
        };
        SpaceOp::Produce(ProduceOp {
            data: ListParWithRandom {
                pars: vec![vector_par(values)],
                ..op.data
            },
            ..op
        })
    }

    /// A list receive on the VectorDB collection of `channel` with the query `[1, 0]` and the
    /// length 2.
    fn list_receive(channel: &Par, name: &str) -> SpaceOp {
        let SpaceOp::Consume(op) = receive(channel, name, any()) else {
            panic!("a receive is a consume");
        };
        SpaceOp::Consume(ConsumeOp {
            query: Some(QueryParams {
                payload: vec![vector_par([1.0, 0.0])],
                named: BTreeMap::from([("k".to_string(), int(2))]),
            }),
            ..op
        })
    }

    /// Added by decision 124 (plan v4 C7.13, ADD A1.12): a fresh `hashmap:vectordb` space of two
    /// dimensions with the param `mirror`, so each plan over it captures its stores, as
    /// `joined_vectordb_space` builds its space, without a parked join.
    async fn mirrored_vectordb_space() -> (ParRSpace, SpaceEnv) {
        let mut stores = InMemoryStoreManager::new();
        let host = ParRSpace::create(
            stores.r_space_stores().await.expect("in-memory stores"),
            Arc::new(Box::new(Matcher)),
        )
        .expect("an in-memory space");
        let env = SpaceEnv {
            store: SpaceStoreHandle::new(host.clone()),
            cost: CostManager::new(Cost::create(10_000_000, "join engine test")),
            charges: JobCharges::new(),
            volatile: Default::default(),
            origin: Default::default(),
        };
        let family = SpaceFactoryUrn::all()
            .find(|urn| urn.outer == SpaceOuter::HashMap && urn.inner == SpaceInner::VectorDb)
            .expect("a factory family");
        let mut config = SpaceConfig::new(
            SPACE.sid,
            SpaceOuter::HashMap.as_str(),
            SpaceInner::VectorDb.as_str(),
            SpaceQualifier::Default,
        );
        config.params.insert("capacity".to_string(), int(100));
        config.params.insert("dimensions".to_string(), int(2));
        config.params.insert("mirror".to_string(), string("chroma"));
        FamilyAgent
            .prepare_create(&env, SpaceCreation {
                space: SPACE,
                config: config.to_par(),
                handle_pattern: BindPattern {
                    patterns: Vec::new(),
                    remainder: Some(new_freevar_var(0)),
                    free_count: 1,
                },
                handle_continuation: named("handle"),
                random: Blake2b512Random::create_from_bytes(b"join engine factory"),
                stored: None,
                family,
            })
            .await
            .expect("the creation stages")
            .commit()
            .await
            .expect("the creation commits");
        host.take_event_log().await;
        (host, env)
    }

    /// Added by decision 124 (plan v4 C7.13, ADD A1.12): on a mirrored space, a two-channel join
    /// fire of a send commits with no write of the mirror: the element is in flight and its
    /// partner is persistent, so no record leaves the space. The control is the store of the
    /// partner, which writes. The capture of the fire row at its index is private state of
    /// the plan, so the test reads what a commit of the row as a fire writes.
    #[tokio::test]
    async fn join_group_fire_captures_its_datum_in_the_mirror() {
        let (_host, env) = mirrored_vectordb_space().await;
        let (s, t) = (string("s"), string("t"));
        let stored = run(&env, vector_send(&t, [1.0, 1.0], 2, true)).await;
        let Some(_) = stored.effect else {
            panic!("a store of a mirrored space writes to the mirror");
        };
        let parked = run(&env, join(&[(&s, any()), (&t, any())], "k", false)).await;
        assert!(parked.fires.is_empty(), "the join parks on the empty s");
        let outcome = run(&env, vector_send(&s, [1.0, 0.0], 1, false)).await;
        assert_eq!(outcome.fires.len(), 1, "the send fires the join");
        match outcome.effect {
            None => {}
            Some(writes) => panic!("the fire of the join writes to the mirror: {writes:?}"),
        }
    }

    /// Added by decision 124 (plan v4 C7.9, ruling RADD 1.7): a list waiter whose guard refuses
    /// every list stays parked. The list arm of `offer` refuses it after `offer_list` binds the
    /// list, and the send is stored. The guard `x == 99` over the first bound variable refuses
    /// every list.
    #[tokio::test]
    async fn offer_list_guard_runs_in_the_list_arm() {
        let s = string("s");
        let (host, env) = joined_vectordb_space().await;
        let SpaceOp::Consume(waiter) = list_receive(&s, "k") else {
            panic!("a list receive is a consume");
        };
        let guarded = SpaceOp::Consume(ConsumeOp {
            guard: Some(equals(99)),
            ..waiter
        });
        let parked = run(&env, guarded).await;
        assert!(
            parked.fires.is_empty(),
            "the list waiter parks on the empty s"
        );
        let op = vector_send(&s, [1.0, 0.0], 1, false);
        let outcome = run(&env, op).await;
        assert!(outcome.fires.is_empty(), "the guard refuses the list");
        assert_eq!(
            host.get_data(&data_of(&s)).await.len(),
            1,
            "the send is stored"
        );
        let waiting = host
            .get_waiting_continuations(vec![data_of(&s)])
            .await
            .len();
        assert_eq!(waiting, 1, "the list waiter stays");
    }
}
