//! Added by decision 138: the query window of the join engine.
//!
//! A discipline whose receives select records by a query has the window `JoinWindow::Query`. Its
//! `Discipline::Window` implements [`QueryWindow`], which holds the steps of the window. The kind
//! gives its config, its key, its query and its rank as the associated types of the trait. The
//! join engine then names no space kind (decision 126). A discipline without the window has
//! [`NoQueryWindow`], whose steps fail closed.
//!
//! The module also holds the types that the steps share, and the four guards of a list fire:
//! `list_pairs`, `members_admit`, `member_failures` and [`retire_list_members`]. The guards are
//! functions and not steps, so a kind cannot weaken them.

use std::collections::BTreeMap;
use std::convert::Infallible;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::{BindPattern, CostAuthority, ListParWithRandom, Par, TaggedContinuation};
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::rspace_interface::RSpaceOperationSource;
use rspace_plus_plus::rspace::space_store_handle::{RowItemRule, SpaceTxnError};
use rspace_plus_plus::rspace::trace::event::{Consume, Produce};

use super::scan::{
    located, retire_continuation, stored_candidate, view_index, Member, RETIRE_PATTERN,
};
use crate::rust::interpreter::spaces::agent::QueryParams;
use crate::rust::interpreter::spaces::errors::SpaceError;
use crate::rust::interpreter::spaces::generic::{
    Cx, Discipline, ParCandidate, ParDatum, ParRowRequest, StoreView,
};
use crate::rust::interpreter::spaces::namespace::RandomPurpose;
use crate::rust::interpreter::spaces::record::WaiterPolicy;
use crate::rust::interpreter::spaces::types::config::SpaceConfig;

/// The key of the positional value of a query in the policy of a parked waiter.
pub const POSITIONAL_QUERY_KEY: &str = "q";

/// The error of a step of a discipline without the query window.
pub const NO_QUERY_WINDOW: &str = "the discipline has no query window";

/// The error of a query bind in a space without the query window.
pub const BIND_OUTSIDE_WINDOW: &str = "a query bind outside a query window";

/// The error of a list waiter in a space without the query window.
pub const LIST_OUTSIDE_WINDOW: &str = "a list waiter outside a query window";

/// The error of a record of the query window that the engine would build without the params of
/// its send: the record holds the key of the send.
pub const RECORD_FROM_SEND_PARAMS: &str =
    "a record of a query window is built from the params of its send";

/// The mode of a query: one record, or a list of `k` records (`None` for all of them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// One record.
    Single,
    /// The list of the first `k` eligible records, or of all of them for `None`.
    List(Option<usize>),
}

/// An element in flight as a selection sees it: its record, its payload, the identity of its
/// produce, its persistence and its key. The key has the type `K` of the kind (decision 138).
pub struct Flight<'a, K> {
    /// The record: the envelope with its key, then the payload.
    pub record: &'a ListParWithRandom,
    /// The payload of the record.
    pub payload: &'a ListParWithRandom,
    /// The identity of the produce of the record.
    pub source: &'a Produce,
    /// True for a persistent element.
    pub persist: bool,
    /// The key of the record, or `None`.
    pub key: Option<&'a K>,
}

/// An eligible record: its index in the staged view of its channel, or `None` for the element
/// in flight, and its rank (`None` for a query that ranks no record). The rank has the type `R`
/// of the kind (decision 138).
pub struct Eligible<R> {
    /// The index in the staged view, or `None` for the element in flight.
    pub index: Option<usize>,
    /// The rank, or `None` for a query that ranks no record.
    pub rank: Option<R>,
}

/// Added by decision 102 (plan v4 C5.2, rules CR-1, CR-3 and CR-4): the order in which the
/// selection (`QueryWindow::eligible`) reads the records. A query that ranks records then puts
/// them in the order of their ranks.
#[derive(Clone, Copy, Debug)]
pub enum EligibleOrder<'s> {
    /// The canonical order of DR-75. A list keeps it for its members and its ties (Q-102-1),
    /// and so does a join bind on a collection that the join names more than once (E1).
    Canonical,
    /// The order of a pick of the operation `source` (`Cx::pick_data_order`): a single-mode
    /// query, and a join bind on a collection that the join names once. The ties of a rank
    /// keep the pick order. Play shuffles them, and replay puts the named record first.
    Pick(RSpaceOperationSource<'s>),
}

/// A list that a list-mode bind binds: the values that the pattern binds, and the members of
/// the list in delivery order, each with its index in the staged view, or `None` for the element
/// in flight.
pub struct ListFire {
    /// The values that the pattern binds.
    pub matched: ListParWithRandom,
    /// The members of the list in delivery order: the stored record and its index, or `None`
    /// for the element in flight.
    pub members: Vec<Option<(ParDatum, usize)>>,
}

impl ListFire {
    /// Added by decision 124 (plan v4 C7.9, ruling RADD 1.7): the values that the pattern binds
    /// and the stored members of the list in list order, without the place of the element: the
    /// form that the staging guard and the list retires read.
    pub fn into_stored(self) -> (ListParWithRandom, Vec<ParDatum>) {
        let mut others = Vec::<ParDatum>::with_capacity(self.members.len());
        others.extend(self.members.into_iter().flatten().map(|(record, _)| record));
        (self.matched, others)
    }
}

/// Added by decision 138: the steps of the query window of a discipline. The join engine calls
/// them through `Discipline::Window` for a discipline with `JoinWindow::Query`. Each step is
/// required, because `Discipline` cannot require a group of functions from one kind alone
/// (decision 134).
pub trait QueryWindow {
    /// The params of a space of the window. The engine reads them once from the config of the
    /// space.
    type Config: Clone;

    /// The key of a record, by which a query selects it. A row search keeps the key of its
    /// element, so the key is `Send`, `Sync` and `'static`.
    type Key: Clone + Send + Sync + 'static;

    /// A checked query of a receive.
    type Query;

    /// The rank of an eligible record under a query.
    type Rank;

    /// The params of a space with the config `config`.
    fn config(config: &SpaceConfig) -> Result<Self::Config, SpaceError>;

    /// The record of a send with the params `params` and the data `data`, and its key.
    fn record(
        cfg: &Self::Config,
        params: &BTreeMap<String, Par>,
        data: &ListParWithRandom,
    ) -> Result<(ListParWithRandom, Option<Self::Key>), SpaceError>;

    /// The key of the stored record `record`.
    fn record_key(
        record: &ListParWithRandom,
        cfg: &Self::Config,
    ) -> Result<Option<Self::Key>, SpaceError>;

    /// The order of the stored record `record`: the `ord` of its envelope. The engine reads the
    /// order through this step, so it names no envelope of a kind.
    fn record_ord(record: &ListParWithRandom) -> Result<i64, SpaceError>;

    /// The payload of the stored record `record`.
    fn payload(record: &ListParWithRandom) -> Result<ListParWithRandom, SpaceError>;

    /// True for a list-mode query.
    fn is_list_query(query: &QueryParams) -> bool;

    /// The waiter policy of a receive with the query `query`.
    fn policy_of_query(query: Option<&QueryParams>) -> WaiterPolicy;

    /// The checked query of the waiter policy `policy`, or `None` for a policy without a query.
    fn policy_query(
        cfg: &Self::Config,
        policy: &WaiterPolicy,
    ) -> Result<Option<Self::Query>, SpaceError>;

    /// The mode of the checked query `query`. The engine reads the mode through this step, so it
    /// names no field of the query of a kind.
    fn mode(query: &Self::Query) -> Mode;

    /// The eligible records of `query` on `channel` in selection order, over the store view
    /// `view`.
    fn eligible<V: StoreView>(
        view: &mut V,
        cfg: &Self::Config,
        query: &Self::Query,
        channel: &Par,
        flight: Option<&Flight<'_, Self::Key>>,
        order: EligibleOrder<'_>,
    ) -> Result<Vec<Eligible<Self::Rank>>, SpaceError>;

    /// The eligibility of the element in flight `flight`, with its rank.
    fn flight_eligibility(
        query: &Self::Query,
        flight: &Flight<'_, Self::Key>,
    ) -> Result<Option<Option<Self::Rank>>, SpaceError>;

    /// The data that a single-mode bind binds.
    fn single_data(
        query: &Self::Query,
        payload: &ListParWithRandom,
        rank: Option<&Self::Rank>,
    ) -> Result<ListParWithRandom, SpaceError>;

    /// The list that a list-mode bind binds, or `None`, over the store view `view`.
    fn list_selection<V: StoreView>(
        view: &mut V,
        cfg: &Self::Config,
        query: &Self::Query,
        k: Option<usize>,
        pattern: &BindPattern,
        channel: &Par,
        flight: Option<&Flight<'_, Self::Key>>,
    ) -> Result<Option<ListFire>, SpaceError>;

    /// The list that the element in flight `flight` completes for a list-mode waiter, or `None`,
    /// over the store view `view`.
    fn list_offer<V: StoreView>(
        view: &mut V,
        cfg: &Self::Config,
        query: &Self::Query,
        k: Option<usize>,
        pattern: &BindPattern,
        channel: &Par,
        flight: &Flight<'_, Self::Key>,
    ) -> Result<Option<ListFire>, SpaceError>;
}

/// Added by decision 138: the window of a discipline without the query window. Each associated
/// type has no value, so such a discipline has no config and no query. Each step fails closed: a
/// step with a config or a query cannot run, and each other step fails with [`NO_QUERY_WINDOW`].
pub enum NoQueryWindow {}

impl QueryWindow for NoQueryWindow {
    type Config = Infallible;
    type Key = Infallible;
    type Query = Infallible;
    type Rank = Infallible;

    fn config(_config: &SpaceConfig) -> Result<Self::Config, SpaceError> {
        Err(SpaceError::Inconsistent(NO_QUERY_WINDOW))
    }

    fn record(
        cfg: &Self::Config,
        _params: &BTreeMap<String, Par>,
        _data: &ListParWithRandom,
    ) -> Result<(ListParWithRandom, Option<Self::Key>), SpaceError> {
        match *cfg {}
    }

    fn record_key(
        _record: &ListParWithRandom,
        cfg: &Self::Config,
    ) -> Result<Option<Self::Key>, SpaceError> {
        match *cfg {}
    }

    fn record_ord(_record: &ListParWithRandom) -> Result<i64, SpaceError> {
        Err(SpaceError::Inconsistent(NO_QUERY_WINDOW))
    }

    fn payload(_record: &ListParWithRandom) -> Result<ListParWithRandom, SpaceError> {
        Err(SpaceError::Inconsistent(NO_QUERY_WINDOW))
    }

    fn is_list_query(_query: &QueryParams) -> bool { false }

    fn policy_of_query(_query: Option<&QueryParams>) -> WaiterPolicy { WaiterPolicy::None }

    fn policy_query(
        cfg: &Self::Config,
        _policy: &WaiterPolicy,
    ) -> Result<Option<Self::Query>, SpaceError> {
        match *cfg {}
    }

    fn mode(query: &Self::Query) -> Mode { match *query {} }

    fn eligible<V: StoreView>(
        _view: &mut V,
        cfg: &Self::Config,
        _query: &Self::Query,
        _channel: &Par,
        _flight: Option<&Flight<'_, Self::Key>>,
        _order: EligibleOrder<'_>,
    ) -> Result<Vec<Eligible<Self::Rank>>, SpaceError> {
        match *cfg {}
    }

    fn flight_eligibility(
        query: &Self::Query,
        _flight: &Flight<'_, Self::Key>,
    ) -> Result<Option<Option<Self::Rank>>, SpaceError> {
        match *query {}
    }

    fn single_data(
        query: &Self::Query,
        _payload: &ListParWithRandom,
        _rank: Option<&Self::Rank>,
    ) -> Result<ListParWithRandom, SpaceError> {
        match *query {}
    }

    fn list_selection<V: StoreView>(
        _view: &mut V,
        cfg: &Self::Config,
        _query: &Self::Query,
        _k: Option<usize>,
        _pattern: &BindPattern,
        _channel: &Par,
        _flight: Option<&Flight<'_, Self::Key>>,
    ) -> Result<Option<ListFire>, SpaceError> {
        match *cfg {}
    }

    fn list_offer<V: StoreView>(
        _view: &mut V,
        cfg: &Self::Config,
        _query: &Self::Query,
        _k: Option<usize>,
        _pattern: &BindPattern,
        _channel: &Par,
        _flight: &Flight<'_, Self::Key>,
    ) -> Result<Option<ListFire>, SpaceError> {
        match *cfg {}
    }
}

/// Added by decision 124 (plan v4 C7.9, ruling RADD 1.7, C4v2 B.4): the record and the payload
/// of each member of a list in list order, with the element `element` at its place (`None`), for
/// the item test of the members (`members_admit`). Changed by decision 138: the guard is shared,
/// and it reads the payload of a stored member through the window `W`.
pub(crate) fn list_pairs<W: QueryWindow>(
    members: &[Option<(ParDatum, usize)>],
    element: Option<(&ParDatum, &ListParWithRandom)>,
) -> Result<Vec<(ParDatum, ListParWithRandom)>, SpaceError> {
    let mut pairs = Vec::<(ParDatum, ListParWithRandom)>::with_capacity(members.len());
    for member in members {
        match (member, element) {
            (Some((stored, _)), _) => pairs.push((stored.clone(), W::payload(&stored.a)?)),
            (None, Some((datum, payload))) => pairs.push((datum.clone(), payload.clone())),
            (None, None) => {
                return Err(SpaceError::Inconsistent(
                    "a list holds an element in flight, but none is in flight",
                ))
            }
        }
    }
    Ok(pairs)
}

/// Added by decision 124 (plan v4 C7.9, ruling B-1): the item test of each member of a list
/// (C4v2 B.4): the first member with the values of the bind, each other member with its payload.
pub(crate) fn members_admit(
    request: &ParRowRequest<'_>,
    matched: &ListParWithRandom,
    members: &[(ParDatum, ListParWithRandom)],
) -> Result<bool, SpaceTxnError> {
    let Some(item) = &request.item else {
        return Ok(true);
    };
    for (position, (stored, payload)) in members.iter().enumerate() {
        let value = match position {
            0 => matched,
            _ => payload,
        };
        match item.admits(value, stored.persist)? {
            true => {}
            false => return Ok(false),
        }
    }
    Ok(true)
}

/// Added by decision 124 (plan v4 C7.9, rules CR-20 item 2 and R5, ruling B-1): the pairs of the
/// members of a list that the waiter `waiter` (its consume, its continuation, and whether it
/// persists) may not take, by the item test of [`members_admit`]: the first member with the
/// values of the bind, each other member with its payload. Each pair is the source hash of the
/// member and the hash of the consume.
pub(crate) fn member_failures(
    rule: &dyn RowItemRule<TaggedContinuation, ListParWithRandom>,
    waiter: (&Consume, &TaggedContinuation, bool),
    matched: &ListParWithRandom,
    members: &[(ParDatum, ListParWithRandom)],
    failed: &mut Vec<(Blake2b256Hash, Blake2b256Hash)>,
) -> Result<(), SpaceTxnError> {
    let (consume, continuation, persistent) = waiter;
    for (position, (stored, payload)) in members.iter().enumerate() {
        let value = match position {
            0 => matched,
            _ => payload,
        };
        match rule.admit_item(continuation, persistent, 1, value, stored.persist)? {
            true => {}
            false => failed.push((stored.source.hash.clone(), consume.hash.clone())),
        }
    }
    Ok(())
}

/// Retires the stored members `members` of `channel` that are not persistent: one consume of
/// `K_retire(m)` over `[channel]` with the record `m` for each, in delivery order (the set
/// precedent, F3). The retires derive their random state from `random`, the random state of the
/// element or of the receive that fired, and carry its cost authority `authority`, as the join
/// engine retires (`RandomPurpose::Retire`). A COMM never removes a persistent record, so a
/// persistent member stays. Returns true when a record was retired. Changed by decision 101
/// (rule CR-13): a receive that does not peek retires the other members of its list too, so the
/// random state and the authority are arguments. The text before: "The retires derive their
/// random state from the element `element` that fired and carry its cost authority (as
/// `scan::retiring_of`)." Changed by decision 138: the guard is shared. It stages each retire
/// for the discipline `D`, and it reads the payload of a member through the window of `D`.
pub fn retire_list_members<D: Discipline>(
    cx: &mut Cx<'_, '_>,
    channel: &Par,
    members: Vec<ParDatum>,
    random: &Blake2b512Random,
    authority: Option<&CostAuthority>,
) -> Result<bool, SpaceError> {
    let random = RandomPurpose::Retire.derive(random);
    let mut retired = false;
    // Added by decision 124 (plan v2 C7.6, decision 99): `K_retire` takes the machinery seal.
    // The seal is the same for each member, so it is built once.
    let seal = cx.introduction().seal_of(authority)?;
    for member in members {
        if member.persist {
            continue;
        }
        let index = located(cx, channel, &member.source.hash)?;
        let payload = D::Window::payload(&member.a)?;
        let matched = cx
            .bind(&RETIRE_PATTERN, &payload)
            .ok_or(SpaceError::Inconsistent(
                "a retired member does not bind the retire pattern",
            ))?;
        let continuation = retire_continuation(&member.source.hash, &random, seal.clone());
        let mut channels = Vec::<Par>::with_capacity(1);
        channels.push(channel.clone());
        let mut patterns = Vec::<BindPattern>::with_capacity(1);
        patterns.push((*RETIRE_PATTERN).clone());
        let mut candidates = Vec::<ParCandidate>::with_capacity(1);
        candidates.push(stored_candidate(channel.clone(), Member {
            record: member,
            matched,
            view_index: view_index(index)?,
        }));
        cx.retire::<D>(channels, patterns, continuation, candidates)?;
        retired = true;
    }
    Ok(retired)
}
