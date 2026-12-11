//! The VectorDB discipline of the native spaces (P6, design v3 4.2-4.6; decisions 54, 60 and 66;
//! the families `hashmap:vectordb` and `vector:vectordb`).
//!
//! A VectorDB collection keeps records with vectors, and a receive selects records by
//! similarity. Every decision is exact (decision 54): the numeric core of
//! `interpreter::tensor` scores each record with exact rationals, and the selection order is the
//! better score first. Changed by decision 102 (rules CR-1, CR-3 and CR-4, Q-102-1 and
//! Q-102-2): the records of equal scores, a read without a query and the waiter of a send come
//! in the pick order of the operation. The waiter of the cascade keeps the canonical order of
//! DR-75 (decision 124). Play shuffles the canonical order of DR-75 once for each search, and
//! replay puts first the candidates that the recorded row names. The members and the ties of a
//! list keep the canonical order of DR-75. The collection has no counter, so every record has
//! the `ord` 0 (M-1), and a re-issued element keeps its record and its identity (decision 43).
//!
//! This module holds every VectorDB rule. The driver of this module runs the operations of a
//! collection without a join group, and the join engine (`spaces::join`) runs the others. Both run
//! the same functions: [`vdb_config`], [`query_of`], [`policy_query`], [`vdb_record`],
//! [`eligible`], [`flight_eligibility`], [`single_data`], [`list_data`], [`list_selection`],
//! [`retire_list_members`] and [`lift_record`]. Changed by decision 148: both also run the steps
//! [`QueryWindow::policy_of_query`] and [`QueryWindow::list_offer`], the default steps of the
//! trait.
//!
//! **Records (design v3 4.3).** A datum record keeps envelope version 1 and fills the embedding
//! slot: the `embedding` param of the send, or else the payload itself when it is exactly one
//! non-empty list of numbers (decision 66). A numeric list of the wrong length fails with
//! `DimensionMismatch`, and a non-finite element with `NonFiniteValue`. Any other payload has no
//! vector, and it is never eligible for a query with a vector. The `capacity` of the space bounds
//! the records of each collection (`CapacityExceeded`), and nothing bounds the waiters. A parked
//! waiter keeps its query in its policy slot: the map of the named params, with the query vector
//! under `q`.
//!
//! **Queries (design v3 4.4).** A receive with a query `(q; named)` has the metric `metric` or
//! the metric of the space. Without `q`, the keys `ids`, `metric`, `radius`, `scores` and
//! `threshold` fail with `QueryNeedsVector`, and the receive reads the records in its pick order
//! (changed by decision 102, Q-102-2). The eligible
//! records `E` are the records whose score is defined, that pass the bound
//! (`threshold` on a similarity, `radius` on a distance) and whose id is in `ids`. A record id
//! is the hash of its source produce. Single mode binds the first record of `E` whose value the
//! pattern binds. List mode (`k` or `results = "all"`) binds ONE value: the list of the first
//! `min(k, |E|)` payload values, each `[score, value]` with `scores = true`.
//!
//! ```text
//! RECEIVE-VDB(K)                                       ▷ changed by decision 102 and 101
//!   loop
//!     single: r ← the first record of E(K) whose value the pattern of K binds; E(K) is in
//!             score order, and the ties of a score keep the pick order of K
//!     list:   L ← the first min(k, |E(K)|) records of E(K), ties in DR-75 order; the
//!             pattern binds the list of L
//!     plain:  r ← the first record in the pick order of K whose payload the pattern binds
//!     none, or the guard of K refuses (one check, decision 37): park K with its query, stop
//!     the fire may not be staged (rules R5 and R7): park K with its query, stop    ▷ D18
//!     fire K over [D] with the first member, which carries the value of the bind
//!     K does not peek: K_retire for each other non-persistent member of L, in list order
//!     K peeks: the first member, when it is not persistent, is owed a second send (Rule E)
//!     Done: stop. Continue: loop. Reissue(c): K re-issues
//!   TAIL
//!
//! OFFER-VDB(x)
//!   loop
//!     W ← the first waiter, in the pick order of x, that x fires:            ▷ decision 102
//!         plain:  the pattern of W binds x and the guard admits
//!         single: x ∈ E(W), the pattern binds the value of x, the guard admits
//!         list:   x ∈ L(W, R + x), the pattern binds the list, the guard admits
//!     none: store x (CapacityExceeded on a full collection), stop
//!     the fire may not be staged (rules R5 and R7): store x, stop                 ▷ D18
//!     fire W with x over [D]
//!     list and W does not peek: K_retire for each other non-persistent member of the list
//!     Done: stop. Continue: offer x to the next waiter (decision 30). Reissue(c): x re-issues
//!
//! TAIL                                      ▷ the DRAIN-AND-CASCADE of the join engine
//!   loop
//!     owed second sends: at the cap stop; else OFFER-VDB of the next one; continue
//!     no removal since the last search: done
//!     W ← the first parked list waiter, in canonical order, whose list L(W, R) is not empty,
//!         binds its pattern and passes its guard; none: done
//!     at the cap: stop
//!     lift the first member v of L when v is not persistent (K_lift)
//!     the re-offer of v to W may not be staged (rules R5 and R7): land a lifted v
//!         again, done                                                             ▷ D18
//!     re-offer v to W, and retire the other non-persistent members when W does not peek; a
//!     lifted v that a peek waiter did not spend is an owed second send (decision 30)
//!   stop: one settle job carries the owed second sends and the re-issue of the operation
//! ```
//!
//! A single-mode waiter needs no cascade: a removal makes no other record eligible for it, and
//! it does not change the binding of a record. A waiter refused by its guard on a better record
//! can later fire with a worse one (decision 37, until P12).
//!
//! **Settle jobs.** A transaction stops at the round cap (I-21) or at a divergent pair of the
//! cascade (A10). It then re-issues one `SettleOp` whose cascade state holds the owed second
//! sends and the re-issue of the operation (arbitration A7). A settle with a cascade state always
//! runs in the join engine (`join::classify`), which offers the second sends first, then
//! cascades, then re-issues the operation. A second send keeps its record, so it keeps its vector
//! and its id.

use std::borrow::Borrow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::{
    BindPattern, EList, Expr, ListParWithRandom, Par, SealRecordProto, TaggedContinuation,
};
use models::rust::reified::validation::{
    K_KEY, METRIC_KEY, RADIUS_KEY, RESULTS_ALL, RESULTS_KEY, THRESHOLD_KEY,
};
// Added by decision 145 (registry seams): the constructor qualifier that the creation rule
// checks.
use models::rust::space_factory_urn::SpaceQualifier;
use num_traits::{One, Signed};
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::internal::Datum;
// Added by decision 102 (plan v4 C5.2): a pick names the operation that picks.
use rspace_plus_plus::rspace::space_store_handle::RSpaceOperationSource;
use rspace_plus_plus::rspace::space_store_handle::{
    canonical_continuation_order, canonical_data_order_with,
};
use rspace_plus_plus::rspace::trace::event::{Consume, Produce};
use serde::Serialize;

// Added by decision 138: the trait of the query window and the shared retire of a list fire.
// Changed by decision 148: the shared functions of the value of a list too.
use super::query::{list_of, one_value, payload_value, retire_list_members, QueryWindow};
use super::queue::QueueDiscipline;
use super::scan::{located, retire_continuation, stored_candidate, view_index, Member};
// Added by decision 128 (kind routing): the VectorDB discipline keeps its names for the types of
// a similarity selection (`disciplines::similarity`). Changed by decision 138: the types that
// name no vector are the types of the query window (`disciplines::query`).
pub use super::similarity::{
    Eligible, EligibleOrder, Flight, ListFire, Mode, SimilarityConfig as VdbConfig,
    SimilarityQuery as VdbQuery, ID_LEN, QUERY_VECTOR_KEY,
};
use crate::rust::interpreter::matcher::r#match::data_size;
use crate::rust::interpreter::reified::costs::{FireStep, ReissueCause, FIRE_ROUND_CAP};
use crate::rust::interpreter::spaces::agent::{
    CascadeState, CommitCapture, ConsumeOp, PendingProduce, ProduceOp, QueryParams, SettleOp,
    SpaceOp, SpaceReissue,
};
use crate::rust::interpreter::spaces::anchor::FirstRow;
use crate::rust::interpreter::spaces::errors::SpaceError;
// Changed by decision 145 (registry seams): the discipline brings the value rules of its params
// and the creation rule of a mirror.
use crate::rust::interpreter::spaces::factory::defaults::{
    ParamCheck, ParamRule, CAPACITY_PARAM, DIMENSIONS_PARAM, MAX_CAPACITY, MAX_DIMENSIONS,
    METRIC_PARAM, MIRROR_PARAM,
};
// Changed by decision 102 (plan v4 C7.22): a fire names the datum that it offers.
use crate::rust::interpreter::spaces::generic::{
    open_plan, peek_set, Cx, Discipline, Issuer, JoinWindow, OfferFire, Offered, OpView, Ordered,
    ParCandidate, ParDatum, ParWaiter, ReceiveFire as StoredFire, Side, SideBound, StoreView,
};
// Added by decision 145 (registry seams): the derived `mirror` entry of the `config` reply.
use crate::rust::interpreter::spaces::mirror;
// Added by decision 138: the commit capture of a space with a mirror.
use crate::rust::interpreter::spaces::mirror::MirrorCapture;
// Changed by decision 145 (registry seams): the derived config entries name the space.
use crate::rust::interpreter::spaces::namespace::{NativeSpace, RandomPurpose};
use crate::rust::interpreter::spaces::record::{self, sole_expr, WaiterPolicy};
use crate::rust::interpreter::spaces::settle::{
    lift_pattern, reissued_without_order, settle_operation,
};
use crate::rust::interpreter::spaces::types::config::SpaceConfig;
use crate::rust::interpreter::tensor::exact::{self, Bound, Candidate, Metric, Query, Score};
use crate::rust::interpreter::tensor::num::{self, Exact, ExactVector, Number};

/// The send param that gives the vector of a record (P6, decision 56).
pub const EMBEDDING_PARAM: &str = "embedding";

/// The query param that delivers the score of each record with its value.
pub const SCORES_KEY: &str = "scores";

/// The query param that keeps only the records whose ids it lists.
pub const IDS_KEY: &str = "ids";

/// The keys of a query that need a query vector, in bytewise order.
const VECTOR_KEYS: [&str; 5] = [IDS_KEY, METRIC_KEY, RADIUS_KEY, SCORES_KEY, THRESHOLD_KEY];

/// The template of the lift pattern: one remainder that binds the whole record, as the settle
/// and the join engine bind it.
static LIFT_PATTERN: LazyLock<BindPattern> = LazyLock::new(lift_pattern);

/// The VectorDB discipline.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct VectorDbDiscipline;

/// Added by decision 145 (registry seams): the value rule of the constructor param `capacity`,
/// from the rule table (`ParamRule::Capacity`).
fn capacity_rule(value: &Par) -> Option<Par> { ParamRule::Capacity.canonical(value) }

/// Added by decision 145 (registry seams): the value rule of the constructor param
/// `dimensions`, from the rule table (`ParamRule::Dimensions`).
fn dimensions_rule(value: &Par) -> Option<Par> { ParamRule::Dimensions.canonical(value) }

/// Added by decision 145 (registry seams): the value rule of the constructor param `metric`,
/// from the rule table (`ParamRule::Metric`).
fn metric_rule(value: &Par) -> Option<Par> { ParamRule::Metric.canonical(value) }

/// Added by decision 145 (registry seams): the value rule of the constructor param `mirror`,
/// from the rule table (`ParamRule::Mirror`).
fn mirror_rule(value: &Par) -> Option<Par> { ParamRule::Mirror.canonical(value) }

/// Gate 9 (P6, design v3 4.2): a `mirror` needs the `default` qualifier and a metric that
/// ChromaDB indexes. The params are canonical, so `metric` is one of the six names.
/// Changed by decision 145 (registry seams): the gate is with the VectorDB discipline, whose
/// creation rule calls it (`Discipline::check_creation`).
fn check_mirror(
    qualifier: SpaceQualifier,
    params: &BTreeMap<String, Par>,
) -> Result<(), SpaceError> {
    if !params.contains_key(MIRROR_PARAM) {
        return Ok(());
    }
    let metric = match params.get(METRIC_PARAM) {
        Some(value) => match sole_expr(value) {
            Some(ExprInstance::GString(name)) => Metric::parse(name),
            _ => None,
        },
        None => Some(Metric::Cosine),
    };
    match (qualifier, metric) {
        (SpaceQualifier::Default, Some(Metric::Cosine | Metric::Dot | Metric::Euclidean)) => Ok(()),
        (
            SpaceQualifier::Default | SpaceQualifier::Temp | SpaceQualifier::Seq,
            Some(
                Metric::Cosine
                | Metric::Dot
                | Metric::Euclidean
                | Metric::Manhattan
                | Metric::Hamming
                | Metric::Jaccard,
            )
            | None,
        ) => Err(SpaceError::InvalidParam {
            key: MIRROR_PARAM.to_string(),
        }),
    }
}

impl Discipline for VectorDbDiscipline {
    const NAME: &'static str = "vectordb";
    const USES_COUNTER: bool = false;
    const SEND_PARAMS: &'static [&'static str] = &[EMBEDDING_PARAM];
    const QUERY_PARAMS: &'static [&'static str] = &[
        IDS_KEY,
        K_KEY,
        METRIC_KEY,
        RADIUS_KEY,
        RESULTS_KEY,
        SCORES_KEY,
        THRESHOLD_KEY,
    ];
    const JOIN_WINDOW: JoinWindow = JoinWindow::Query;
    /// Added by decision 102 (plan v4 C4.3, rule CR-1): a VectorDB picks at random in play:
    /// a tie of equal best scores, a read without a query and some waiters.
    const RANDOM_PICKS: bool = true;
    /// Added by decision 138: the VectorDB discipline gives the steps of its query window itself
    /// (`impl QueryWindow for VectorDbDiscipline`).
    type Window = Self;

    /// Added by decision 145 (registry seams): the VectorDB discipline brings the value rules of
    /// its params `capacity`, `dimensions`, `metric` and `mirror` (P6). The shared constructor
    /// then names no param of the discipline.
    fn param_rule(key: &str) -> Option<ParamCheck> {
        match key {
            CAPACITY_PARAM => Some(capacity_rule),
            DIMENSIONS_PARAM => Some(dimensions_rule),
            METRIC_PARAM => Some(metric_rule),
            MIRROR_PARAM => Some(mirror_rule),
            _ => None,
        }
    }

    /// The `capacity` of the space bounds the records of each collection (design v3 4.3), with
    /// `CapacityExceeded`. Nothing bounds the waiters.
    fn bound(&self, config: &SpaceConfig, side: Side) -> Result<Option<SideBound>, SpaceError> {
        match side {
            Side::Data => Ok(Some(SideBound::Records(vdb_config(config)?.capacity))),
            Side::Waiters => Ok(None),
        }
    }

    /// The entry with the least `(ord, bincode bytes)`, as for the queue. Only the head driver
    /// asks for a head, and a VectorDB collection does not use the head driver.
    fn head<T: Serialize>(
        &self,
        side: Side,
        entries: &[Ordered<'_, T>],
    ) -> Result<Option<usize>, SpaceError> {
        QueueDiscipline.head(side, entries)
    }

    /// Every entry can meet an incoming element. Only the head driver asks.
    fn reaches_head(&self, _side: Side, _queued: usize) -> bool { true }

    /// The lesser order interacts first, as for the queue. Only the head driver asks.
    fn precedes(&self, side: Side, ord: i64, head: i64) -> Result<bool, SpaceError> {
        QueueDiscipline.precedes(side, ord, head)
    }

    /// Checks the `embedding` param of a send and the query of a receive before any staging:
    /// the vector of the space dimension, the ranges, the exclusive pairs and the metric rules
    /// (design v3 4.4).
    fn check_values(
        &self,
        config: &SpaceConfig,
        params: &BTreeMap<String, Par>,
        query: Option<&QueryParams>,
    ) -> Result<(), SpaceError> {
        let cfg = vdb_config(config)?;
        if let Some(embedding) = lookup(params, EMBEDDING_PARAM) {
            num::vector_of(embedding, Some(cfg.dimensions))
                .map_err(|error| SpaceError::of_number(error, EMBEDDING_PARAM))?;
        }
        match query {
            Some(query) => query_of(&cfg, query).map(|_| ()),
            None => Ok(()),
        }
    }

    /// Checks the embedding of the record of a send before CHECK-READY, as [`vdb_record`] reads
    /// it: the `embedding` param, or else the payload when it is one list of numbers.
    ///
    /// Added by the base change to ca-canary (step 2 of R.4 of the replay design): a send
    /// declares no first row, so it stages its anchor first. A malformed payload vector then
    /// fails before the anchor, as a malformed `embedding` param does, and its failure needs no
    /// record (rule R6).
    fn check_datum(
        &self,
        config: &SpaceConfig,
        params: &BTreeMap<String, Par>,
        data: &ListParWithRandom,
    ) -> Result<(), SpaceError> {
        let cfg = vdb_config(config)?;
        embedding_vector(&cfg, record_embedding(params, data)).map(|_| ())
    }

    /// OFFER-VDB of the datum of `op`, then the tail (see the module documentation).
    fn offer(
        &self,
        cx: &mut Cx<'_, '_>,
        op: ProduceOp,
        _ord: i64,
    ) -> Result<Option<SpaceReissue>, SpaceError> {
        offer_plan(self, cx, op)
    }

    /// RECEIVE-VDB of the continuation of `op`, then the tail (see the module documentation).
    fn receive(
        &self,
        cx: &mut Cx<'_, '_>,
        op: ConsumeOp,
        _ord: i64,
    ) -> Result<Option<SpaceReissue>, SpaceError> {
        receive_plan(self, cx, op)
    }

    /// A restore outside a plan of this driver: OFFER-VDB of the record, then the tail. The
    /// engine calls `Discipline::restore` only from the head driver, which a VectorDB collection
    /// does not use. The restore has no operation to carry its re-issue, so a restore that must
    /// stop fails with `Inconsistent` (as `scan::restore`). Rule R6 (ruling B9) commits the
    /// operations that it staged before the error. Its lifts take the random state and the seal
    /// of the record.
    fn restore(
        &self,
        cx: &mut Cx<'_, '_>,
        record: ListParWithRandom,
    ) -> Result<Option<SpaceReissue>, SpaceError> {
        let cfg = vdb_config(cx.config())?;
        let origin = Origin::of(&record.random_state, record.seal.as_ref());
        let mut tail = Tail::new();
        tail.owe(record);
        match run_tail(cx, &cfg, &mut tail, &origin)? {
            None => Ok(None),
            Some(_) => Err(SpaceError::Inconsistent(
                "a restore outside a receive cannot re-issue its record",
            )),
        }
    }

    /// Added by decision D9 (rule R0): the own first operation of a VectorDB receive
    /// (`first_row_of`). A send declares nothing, so a send into a full collection commits its
    /// anchor alone (rule R6).
    fn declared(
        &self,
        config: &SpaceConfig,
        data: &Par,
        op: &SpaceOp,
    ) -> Result<Option<FirstRow>, SpaceError> {
        Ok(first_row_of(config, data, op))
    }

    /// Added by decision 138: the mirror capture of a space with the param `mirror` and a metric
    /// that the mirror supports (`MirrorCapture::of`). Every other space has no capture.
    fn commit_capture(config: &SpaceConfig) -> Option<Box<dyn CommitCapture>> {
        let capture = MirrorCapture::of(config);
        match capture.is_active() {
            true => Some(Box::new(capture)),
            false => None,
        }
    }

    /// Added by decision 145 (registry seams): the creation rule of the VectorDB discipline is
    /// gate 9 of the constructor, the rule of a mirror (`check_mirror`). So the shared
    /// constructor names no mirror (decision 126).
    fn check_creation(
        qualifier: SpaceQualifier,
        params: &BTreeMap<String, Par>,
    ) -> Result<(), SpaceError> {
        check_mirror(qualifier, params)
    }

    /// Added by decision 145 (registry seams): the derived entry `mirror` of the `config` reply
    /// of a space with a mirror (`mirror::config_entry`, decision 74). A space without a mirror
    /// has no derived entry.
    fn config_entries(space: NativeSpace, config: &SpaceConfig) -> Vec<(&'static str, Par)> {
        mirror::config_entry(space, config).into_iter().collect()
    }
}

/// Added by decision 128 (kind routing): the steps of the window of the VectorDB discipline. Each
/// one calls the function of this module with the same arguments. Changed by decision 138: the
/// window is the query window, and its steps are the trait `QueryWindow`. The steps `record_ord`
/// and `mode` are new. They read the envelope of a record and the mode of a query for the join
/// engine, which names neither. Changed by decision 148: the steps `policy_of_query` and
/// `list_offer` take the default bodies of the trait.
impl QueryWindow for VectorDbDiscipline {
    type Config = VdbConfig;
    type Key = ExactVector;
    type Query = VdbQuery;
    type Rank = Score;

    fn config(config: &SpaceConfig) -> Result<VdbConfig, SpaceError> { vdb_config(config) }

    fn record(
        cfg: &VdbConfig,
        params: &BTreeMap<String, Par>,
        data: &ListParWithRandom,
    ) -> Result<(ListParWithRandom, Option<ExactVector>), SpaceError> {
        vdb_record(cfg, params, data)
    }

    fn record_key(
        record: &ListParWithRandom,
        cfg: &VdbConfig,
    ) -> Result<Option<ExactVector>, SpaceError> {
        self::record_vector(record, cfg)
    }

    fn record_ord(record: &ListParWithRandom) -> Result<i64, SpaceError> {
        Ok(record::vdb_datum_slots(record)?.0)
    }

    fn payload(record: &ListParWithRandom) -> Result<ListParWithRandom, SpaceError> {
        payload_of(record)
    }

    fn is_list_query(query: &QueryParams) -> bool { self::is_list_query(query) }

    fn policy_query(
        cfg: &VdbConfig,
        policy: &WaiterPolicy,
    ) -> Result<Option<VdbQuery>, SpaceError> {
        self::policy_query(cfg, policy)
    }

    fn mode(query: &VdbQuery) -> Mode { query.mode }

    fn eligible<V: StoreView>(
        view: &mut V,
        cfg: &VdbConfig,
        query: &VdbQuery,
        channel: &Par,
        flight: Option<&Flight<'_>>,
        order: EligibleOrder<'_>,
    ) -> Result<Vec<Eligible>, SpaceError> {
        self::eligible(view, cfg, query, channel, flight, order)
    }

    fn flight_eligibility(
        query: &VdbQuery,
        flight: &Flight<'_>,
    ) -> Result<Option<Option<Score>>, SpaceError> {
        self::flight_eligibility(query, flight)
    }

    fn single_data(
        query: &VdbQuery,
        payload: &ListParWithRandom,
        score: Option<&Score>,
    ) -> Result<ListParWithRandom, SpaceError> {
        self::single_data(query, payload, score)
    }

    fn list_selection<V: StoreView>(
        view: &mut V,
        cfg: &VdbConfig,
        query: &VdbQuery,
        k: Option<usize>,
        pattern: &BindPattern,
        channel: &Par,
        flight: Option<&Flight<'_>>,
    ) -> Result<Option<ListFire>, SpaceError> {
        self::list_selection(view, cfg, query, k, pattern, channel, flight)
    }
}

// ── The config ───────────────────────────────────────────────────────────────

/// The params of the VectorDB space with the config `config`. The factory stored canonical
/// params, so a malformed param is `Inconsistent`.
pub fn vdb_config(config: &SpaceConfig) -> Result<VdbConfig, SpaceError> {
    let capacity = config_count(config, CAPACITY_PARAM, MAX_CAPACITY)?;
    let dimensions = config_count(config, DIMENSIONS_PARAM, MAX_DIMENSIONS)?;
    let metric = match lookup(&config.params, METRIC_PARAM) {
        None => Metric::Cosine,
        Some(value) => metric_of(value).ok_or(SpaceError::Inconsistent(
            "the metric of a VectorDB config is not a metric",
        ))?,
    };
    Ok(VdbConfig {
        capacity,
        dimensions,
        metric,
    })
}

/// The value of `key` in `map`.
fn lookup<'m>(map: &'m BTreeMap<String, Par>, key: &str) -> Option<&'m Par> { map.get(key) }

/// A count param of a config: a `GInt` in `[1, max]`.
fn config_count(config: &SpaceConfig, key: &str, max: i64) -> Result<usize, SpaceError> {
    let malformed = SpaceError::Inconsistent("a VectorDB config lacks a valid count");
    match lookup(&config.params, key) {
        Some(value) => match (sole_expr(value), value.connective_used) {
            (Some(ExprInstance::GInt(count)), false) if (1..=max).contains(count) => {
                usize::try_from(*count).map_err(|_| malformed)
            }
            _ => Err(malformed),
        },
        None => Err(malformed),
    }
}

/// The metric that a `GString` names, or `None`.
fn metric_of(value: &Par) -> Option<Metric> {
    match (sole_expr(value), value.connective_used) {
        (Some(ExprInstance::GString(name)), false) => Metric::parse(name),
        _ => None,
    }
}

// ── The query ────────────────────────────────────────────────────────────────

/// The checked query of the receive query `query`: its payload holds the query vector, or
/// nothing.
pub fn query_of(cfg: &VdbConfig, query: &QueryParams) -> Result<VdbQuery, SpaceError> {
    let vector = match query.payload.as_slice() {
        [] => None,
        [vector] => Some(vector),
        _ => return Err(SpaceError::PositionalParamsUnsupported),
    };
    parse_query(cfg, vector, &query.named)
}

/// True when the receive query `query` is in list mode: it names `k` or `results`. A join bind
/// in list mode fails with `ListModeInJoin` (decision 66).
pub fn is_list_query(query: &QueryParams) -> bool {
    lookup(&query.named, K_KEY).is_some() || lookup(&query.named, RESULTS_KEY).is_some()
}

/// Checks a query with the query vector `vector` and the named params `named`, in a fixed order
/// so that a query with several faults reports one code: the keys that need a vector, the
/// metric, the vector, the bound, the mode, `scores` and `ids`. `named` may hold the key `q` of
/// a policy map, which this function does not read.
fn parse_query(
    cfg: &VdbConfig,
    vector: Option<&Par>,
    named: &BTreeMap<String, Par>,
) -> Result<VdbQuery, SpaceError> {
    if vector.is_none() {
        for key in VECTOR_KEYS {
            if lookup(named, key).is_some() {
                return Err(SpaceError::QueryNeedsVector {
                    key: key.to_string(),
                });
            }
        }
    }
    let metric = match lookup(named, METRIC_KEY) {
        None => cfg.metric,
        Some(value) => metric_of(value).ok_or(SpaceError::InvalidParam {
            key: METRIC_KEY.to_string(),
        })?,
    };
    let exact = match vector {
        None => None,
        Some(par) => {
            let vector = num::vector_of(par, Some(cfg.dimensions))
                .map_err(|error| SpaceError::of_number(error, QUERY_VECTOR_KEY))?;
            match Query::new(vector, metric)
                .map_err(|error| SpaceError::of_number(error, QUERY_VECTOR_KEY))?
            {
                Some(query) => Some(query),
                None => return Err(SpaceError::ZeroQueryVector),
            }
        }
    };
    let bound = match (lookup(named, THRESHOLD_KEY), lookup(named, RADIUS_KEY)) {
        (Some(_), Some(_)) => return Err(SpaceError::ConflictingParams),
        (Some(value), None) => {
            let threshold = exact_number(value, THRESHOLD_KEY)?;
            if threshold.is_negative() || threshold > Exact::one() {
                return Err(SpaceError::InvalidParam {
                    key: THRESHOLD_KEY.to_string(),
                });
            }
            if !metric.is_similarity() {
                return Err(SpaceError::ThresholdNeedsSimilarity);
            }
            Some(Bound::Threshold(threshold))
        }
        (None, Some(value)) => {
            let radius = exact_number(value, RADIUS_KEY)?;
            if radius.is_negative() {
                return Err(SpaceError::InvalidParam {
                    key: RADIUS_KEY.to_string(),
                });
            }
            if metric.is_similarity() {
                return Err(SpaceError::RadiusNeedsDistance);
            }
            Some(Bound::Radius(radius))
        }
        (None, None) => None,
    };
    let mode = match (lookup(named, K_KEY), lookup(named, RESULTS_KEY)) {
        (Some(_), Some(_)) => {
            return Err(SpaceError::InvalidParam {
                key: RESULTS_KEY.to_string(),
            })
        }
        (Some(value), None) => Mode::List(Some(k_of(cfg, value)?)),
        (None, Some(value)) => match (sole_expr(value), value.connective_used) {
            (Some(ExprInstance::GString(all)), false) if all == RESULTS_ALL => Mode::List(None),
            _ => {
                return Err(SpaceError::InvalidParam {
                    key: RESULTS_KEY.to_string(),
                })
            }
        },
        (None, None) => Mode::Single,
    };
    let scores = match lookup(named, SCORES_KEY) {
        None => false,
        Some(value) => match (sole_expr(value), value.connective_used) {
            (Some(ExprInstance::GBool(flag)), false) => *flag,
            _ => {
                return Err(SpaceError::InvalidParam {
                    key: SCORES_KEY.to_string(),
                })
            }
        },
    };
    let ids = match lookup(named, IDS_KEY) {
        None => None,
        Some(value) => Some(ids_of(value)?),
    };
    Ok(VdbQuery {
        exact,
        bound,
        mode,
        scores,
        ids,
    })
}

/// The exact value of the number `value` of the param `key`. A value that is not a finite
/// number is an invalid value of its param.
fn exact_number(value: &Par, key: &str) -> Result<Exact, SpaceError> {
    let invalid = |_| SpaceError::InvalidParam {
        key: key.to_string(),
    };
    match num::number_of(value).map_err(invalid)? {
        Number::Dyadic(form) => Ok(form.value()),
        Number::Rational(value) => Ok(value),
    }
}

/// The `k` of a list-mode query: a `GInt` in `[1, capacity]`.
fn k_of(cfg: &VdbConfig, value: &Par) -> Result<usize, SpaceError> {
    let invalid = || SpaceError::InvalidParam {
        key: K_KEY.to_string(),
    };
    match (sole_expr(value), value.connective_used) {
        (Some(ExprInstance::GInt(k)), false) if *k >= 1 => match usize::try_from(*k) {
            Ok(k) if k <= cfg.capacity => Ok(k),
            Ok(_) | Err(_) => Err(invalid()),
        },
        _ => Err(invalid()),
    }
}

/// The ids of an `ids` param: a list of 32-byte byte arrays, sorted and without duplicates.
fn ids_of(value: &Par) -> Result<Vec<[u8; ID_LEN]>, SpaceError> {
    let invalid = || SpaceError::InvalidParam {
        key: IDS_KEY.to_string(),
    };
    let elements = match (sole_expr(value), value.connective_used) {
        (
            Some(ExprInstance::EListBody(EList {
                ps,
                remainder: None,
                ..
            })),
            false,
        ) => ps,
        _ => return Err(invalid()),
    };
    let mut ids: BTreeSet<[u8; ID_LEN]> = BTreeSet::new();
    for element in elements {
        let id: [u8; ID_LEN] = match (sole_expr(element), element.connective_used) {
            (Some(ExprInstance::GByteArray(bytes)), false) => {
                bytes.as_slice().try_into().map_err(|_| invalid())?
            }
            _ => return Err(invalid()),
        };
        if !ids.contains(&id) {
            ids.insert(id);
        }
    }
    let mut sorted = Vec::<[u8; ID_LEN]>::with_capacity(ids.len());
    sorted.extend(ids);
    Ok(sorted)
}

/// True when `ids` holds the id `hash`.
fn holds_id(ids: &[[u8; ID_LEN]], hash: &Blake2b256Hash) -> bool {
    ids.binary_search_by(|id| id.as_slice().cmp(hash.0.as_slice()))
        .is_ok()
}

/// The query of the policy `policy` of a parked waiter or of a join slot, or `None` for a waiter
/// without a query.
pub fn policy_query(
    cfg: &VdbConfig,
    policy: &WaiterPolicy,
) -> Result<Option<VdbQuery>, SpaceError> {
    match policy {
        WaiterPolicy::None => Ok(None),
        WaiterPolicy::Query(map) => {
            let vector = lookup(map, QUERY_VECTOR_KEY);
            parse_query(cfg, vector, map).map(Some)
        }
        WaiterPolicy::Level(_) => Err(SpaceError::Inconsistent(
            "a waiter of a VectorDB collection has a priority level",
        )),
    }
}

// ── Records ──────────────────────────────────────────────────────────────────

/// The record of a send with the params `params` and the data `data`, and its vector (design v3
/// 4.3): the vector is the `embedding` param, or else the payload itself when it is exactly one
/// non-empty list of numbers, or none.
pub fn vdb_record(
    cfg: &VdbConfig,
    params: &BTreeMap<String, Par>,
    data: &ListParWithRandom,
) -> Result<(ListParWithRandom, Option<ExactVector>), SpaceError> {
    let embedding = record_embedding(params, data);
    let vector = embedding_vector(cfg, embedding)?;
    let record = record::wrap_vdb_datum(0, embedding, data)?;
    Ok((record, vector))
}

/// The embedding of the record of a send with the named params `params` and the datum `data`:
/// the `embedding` param, or else the payload when it is exactly one non-empty list of numbers
/// (decision 66). Any other send has no embedding.
///
/// Added by the base change to ca-canary: [`vdb_record`] and `check_datum` read the embedding
/// the same way.
fn record_embedding<'a>(
    params: &'a BTreeMap<String, Par>,
    data: &'a ListParWithRandom,
) -> Option<&'a Par> {
    match lookup(params, EMBEDDING_PARAM) {
        Some(embedding) => Some(embedding),
        None => match data.pars.as_slice() {
            [single] if is_numeric_list(single) => Some(single),
            _ => None,
        },
    }
}

/// The vector of the embedding `embedding` under `cfg`. A vector of the wrong length fails with
/// `DimensionMismatch`, and a non-finite element with `NonFiniteValue`.
///
/// Added by the base change to ca-canary: [`vdb_record`] and `check_datum` check the embedding
/// the same way.
fn embedding_vector(
    cfg: &VdbConfig,
    embedding: Option<&Par>,
) -> Result<Option<ExactVector>, SpaceError> {
    match embedding {
        Some(par) => num::vector_of(par, Some(cfg.dimensions))
            .map(Some)
            .map_err(|error| SpaceError::of_number(error, EMBEDDING_PARAM)),
        None => Ok(None),
    }
}

/// True when `par` is one non-empty list of numbers.
fn is_numeric_list(par: &Par) -> bool {
    match (sole_expr(par), par.connective_used) {
        (
            Some(ExprInstance::EListBody(EList {
                ps,
                remainder: None,
                ..
            })),
            false,
        ) => !ps.is_empty() && ps.iter().all(num::is_number),
        _ => false,
    }
}

/// The vector of a stored record, or `None` for a record without one.
pub fn record_vector(
    record: &ListParWithRandom,
    cfg: &VdbConfig,
) -> Result<Option<ExactVector>, SpaceError> {
    match record::vdb_datum_slots(record)?.1 {
        Some(embedding) => num::vector_of(embedding, Some(cfg.dimensions))
            .map(Some)
            .map_err(|error| SpaceError::of_number(error, EMBEDDING_PARAM)),
        None => Ok(None),
    }
}

/// The payload of a stored record: the datum as the program sent it.
pub fn payload_of(record: &ListParWithRandom) -> Result<ListParWithRandom, SpaceError> {
    Ok(record::unwrap_vdb_datum(record)?.datum)
}

// ── Delivered values ─────────────────────────────────────────────────────────

/// `[score, value]` with the delivered score `score` (RN_53 of the exact score).
fn scored(score: f64, value: Par) -> Par {
    let mut exprs = Vec::<Expr>::with_capacity(1);
    exprs.push(Expr {
        expr_instance: Some(ExprInstance::GDouble(score.to_bits())),
    });
    let mut pair = Vec::<Par>::with_capacity(2);
    pair.push(Par {
        exprs,
        ..Par::default()
    });
    pair.push(value);
    list_of(pair)
}

/// The delivered score of `score` for the query `query`.
fn delivered_score(score: &Score, query: &Query) -> Result<f64, SpaceError> {
    exact::delivered(score, query).map_err(|error| SpaceError::of_number(error, SCORES_KEY))
}

/// The data that a single-mode bind sees for a record with the payload `payload` and the score
/// `score`: the payload itself, or `[score, value]` with `scores = true` (design v3 4.4).
pub fn single_data(
    query: &VdbQuery,
    payload: &ListParWithRandom,
    score: Option<&Score>,
) -> Result<ListParWithRandom, SpaceError> {
    match (query.scores, &query.exact, score) {
        (true, Some(exact), Some(score)) => {
            let value = payload_value(payload);
            let delivered = delivered_score(score, exact)?;
            Ok(ListParWithRandom {
                pars: one_value(scored(delivered, value)),
                random_state: payload.random_state.clone(),
                seal: payload.seal.clone(),
            })
        }
        _ => Ok(payload.clone()),
    }
}

/// A member of a list: its payload and its score.
pub struct ListMember<'p> {
    /// The payload of the member.
    pub payload: &'p ListParWithRandom,
    /// The score of the member, or `None` for a query without a vector.
    pub score: Option<&'p Score>,
}

/// The data that a list-mode bind sees: ONE value, the list of the values of `members` in
/// delivery order, each `[score, value]` with `scores = true`. Its random state merges the random
/// states of the members in delivery order, and one member keeps its own (arbitration A11). The
/// list carries no seal.
pub fn list_data(
    query: &VdbQuery,
    members: &[ListMember<'_>],
) -> Result<ListParWithRandom, SpaceError> {
    // Changed by decision 148: the shared function of the query window builds the list. This
    // function gives the payload of a member and adds the score to its value.
    super::query::list_data(
        members,
        |member| member.payload,
        |member, value| match (query.scores, &query.exact, member.score) {
            (true, Some(exact), Some(score)) => Ok(scored(delivered_score(score, exact)?, value)),
            _ => Ok(value),
        },
    )
}

// ── Selection ────────────────────────────────────────────────────────────────

/// The eligible records of `query` on `channel` in selection order (design v3 4.4): the stored
/// records, and the element `flight` when it is given. A query with a vector orders by the better
/// score, then by `order`. A query without one keeps `order`. Changed by decision 102 (plan v4
/// C5.2): the order is an argument.
pub fn eligible<V: StoreView>(
    view: &mut V,
    cfg: &VdbConfig,
    query: &VdbQuery,
    channel: &Par,
    flight: Option<&Flight<'_>>,
    order: EligibleOrder<'_>,
) -> Result<Vec<Eligible>, SpaceError> {
    let order = match (flight, order) {
        // Added by decision 102 (plan v4 C5.7): kept DR-75, because a list and a repeated join
        // collection keep one deterministic order (Q-102-1, E1).
        (None, EligibleOrder::Canonical) => view.canonical_data_order(channel)?,
        (None, EligibleOrder::Pick(source)) => view.pick_data_order(channel, source)?,
        (Some(flight), order) => {
            let extra = Datum {
                a: flight.record.clone(),
                persist: flight.persist,
                source: flight.source.clone(),
                size: data_size(flight.record),
            };
            match order {
                // Added by decision 102 (plan v4 C5.7): kept DR-75, because a list and a repeated
                // join collection keep one deterministic order (Q-102-1, E1).
                EligibleOrder::Canonical => {
                    let records = view.data_on(channel)?;
                    canonical_data_order_with(records, &extra)
                }
                EligibleOrder::Pick(source) => {
                    view.pick_data_order_with(channel, &extra, source)?
                }
            }
        }
    };
    let records = view.data_on(channel)?;
    eligible_in(records, &order, cfg, query, flight)
}

/// Added by decision 124 (plan v4 C7.9, ruling B-1): the eligible records of `query` among
/// `records` in the order `order`, with the element `flight` at the index `records.len()`. It is
/// the body of [`eligible`].
fn eligible_in<W: Borrow<ParDatum>>(
    records: &[W],
    order: &[usize],
    cfg: &VdbConfig,
    query: &VdbQuery,
    flight: Option<&Flight<'_>>,
) -> Result<Vec<Eligible>, SpaceError> {
    let stored = records.len();
    let mut entries = Vec::<Eligible>::with_capacity(order.len());
    for &index in order {
        let in_flight = match (flight, index == stored) {
            (Some(flight), true) => Some(flight),
            _ => None,
        };
        let record = match in_flight {
            Some(_) => None,
            None => Some(records.get(index).map(Borrow::borrow).ok_or(
                SpaceError::Inconsistent("a canonical index is outside the records"),
            )?),
        };
        if let Some(ids) = &query.ids {
            let held = match (in_flight, record) {
                (Some(flight), _) => holds_id(ids, &flight.source.hash),
                (None, Some(record)) => holds_id(ids, &record.source.hash),
                (None, None) => false,
            };
            if !held {
                continue;
            }
        }
        let score = match &query.exact {
            None => None,
            Some(exact) => {
                let score = match (in_flight, record) {
                    (Some(flight), _) => match flight.key {
                        Some(vector) => score_of(exact, vector, query)?,
                        None => None,
                    },
                    (None, Some(record)) => match record_vector(&record.a, cfg)? {
                        Some(vector) => score_of(exact, &vector, query)?,
                        None => None,
                    },
                    (None, None) => None,
                };
                let Some(score) = score else {
                    continue;
                };
                Some(score)
            }
        };
        entries.push(Eligible {
            index: in_flight.is_none().then_some(index),
            rank: score,
        });
    }
    match query.exact {
        None => Ok(entries),
        Some(_) => ranked(entries),
    }
}

/// Added by decision 124 (plan v4 C7.9, ruling B-1): LIST of the list-mode query `query` with
/// the length `k` over the eligible records `entries` of `records`: the list value that the
/// pattern binds and the members in delivery order, or None for an empty list. It is the body of
/// [`list_selection`] before its bind.
fn list_window<W: Borrow<ParDatum>>(
    records: &[W],
    entries: &[Eligible],
    k: Option<usize>,
    query: &VdbQuery,
    flight: Option<&Flight<'_>>,
) -> Result<Option<(ListParWithRandom, Vec<Option<(ParDatum, usize)>>)>, SpaceError> {
    let length = k.map_or(entries.len(), |k| k.min(entries.len()));
    if length == 0 {
        return Ok(None);
    }
    let list = entries.get(..length).ok_or(SpaceError::Inconsistent(
        "a list is longer than its eligible records",
    ))?;
    let mut members = Vec::<Option<(ParDatum, usize)>>::with_capacity(length);
    let mut payloads = Vec::<ListParWithRandom>::with_capacity(length);
    for entry in list {
        match entry.index {
            Some(index) => {
                let record = records
                    .get(index)
                    .map(Borrow::borrow)
                    .ok_or(SpaceError::Inconsistent(
                        "a canonical index is outside the records",
                    ))?
                    .clone();
                payloads.push(payload_of(&record.a)?);
                members.push(Some((record, index)));
            }
            None => {
                let flight = flight.ok_or(SpaceError::Inconsistent(
                    "a list holds an element in flight, but none is in flight",
                ))?;
                payloads.push(flight.payload.clone());
                members.push(None);
            }
        }
    }
    let mut views = Vec::<ListMember<'_>>::with_capacity(length);
    views.extend(
        list.iter()
            .zip(&payloads)
            .map(|(entry, payload)| ListMember {
                payload,
                score: entry.rank.as_ref(),
            }),
    );
    let data = list_data(query, &views)?;
    Ok(Some((data, members)))
}

/// The score of `vector` for the query `exact` when it is defined and passes the bound of
/// `query`, or `None`.
fn score_of(
    exact: &Query,
    vector: &ExactVector,
    query: &VdbQuery,
) -> Result<Option<Score>, SpaceError> {
    let Some(score) = exact::score(exact, vector)
        .map_err(|error| SpaceError::of_number(error, QUERY_VECTOR_KEY))?
    else {
        return Ok(None);
    };
    match &query.bound {
        None => Ok(Some(score)),
        Some(bound) => {
            let within = exact::within(&score, bound, exact)
                .map_err(|error| SpaceError::of_number(error, QUERY_VECTOR_KEY))?
                .ok_or(SpaceError::Inconsistent(
                    "a bound does not fit the metric of its query",
                ))?;
            Ok(within.then_some(score))
        }
    }
}

/// The eligibility of the element `flight` for the single-mode query `query`: `None` when it is
/// not eligible, and otherwise its score (`None` for a query without a vector).
pub fn flight_eligibility(
    query: &VdbQuery,
    flight: &Flight<'_>,
) -> Result<Option<Option<Score>>, SpaceError> {
    if let Some(ids) = &query.ids {
        if !holds_id(ids, &flight.source.hash) {
            return Ok(None);
        }
    }
    match &query.exact {
        None => Ok(Some(None)),
        Some(exact) => match flight.key {
            None => Ok(None),
            Some(vector) => Ok(score_of(exact, vector, query)?.map(Some)),
        },
    }
}

/// `entries` in the selection order of their scores, ties in their current order
/// (`tensor::exact::rank`): the order of [`eligible`]. Changed by decision 102 (plan v4 C5.2).
fn ranked(entries: Vec<Eligible>) -> Result<Vec<Eligible>, SpaceError> {
    let mut indices = Vec::<Option<usize>>::with_capacity(entries.len());
    let mut candidates = Vec::<Candidate>::with_capacity(entries.len());
    for (position, entry) in entries.into_iter().enumerate() {
        let score = entry.rank.ok_or(SpaceError::Inconsistent(
            "a record of a query with a vector has no score",
        ))?;
        indices.push(entry.index);
        candidates.push(Candidate {
            score,
            rank: position,
        });
    }
    exact::rank(&mut candidates).map_err(|error| SpaceError::of_number(error, QUERY_VECTOR_KEY))?;
    let mut sorted = Vec::<Eligible>::with_capacity(candidates.len());
    for candidate in candidates {
        let index = *indices.get(candidate.rank).ok_or(SpaceError::Inconsistent(
            "a ranked candidate lost its record",
        ))?;
        sorted.push(Eligible {
            index,
            rank: Some(candidate.score),
        });
    }
    Ok(sorted)
}

/// The record at `index` of the staged view of `channel`.
fn stored_at<'v>(
    cx: &'v mut Cx<'_, '_>,
    channel: &Par,
    index: usize,
) -> Result<&'v ParDatum, SpaceError> {
    cx.data_on(channel)?
        .get(index)
        .map(|record| &**record)
        .ok_or(SpaceError::Inconsistent(
            "a canonical index is outside the staged view",
        ))
}

/// The one pattern of a waiter of a collection.
pub fn waiter_pattern(waiter: &ParWaiter) -> Result<&BindPattern, SpaceError> {
    match waiter.patterns.as_slice() {
        [pattern] => Ok(pattern),
        _ => Err(SpaceError::Inconsistent(
            "a waiting continuation of a collection has several binds",
        )),
    }
}

/// LIST of the list-mode query `query` with the length `k` on `channel`: the first `min(k, |E|)`
/// eligible records, with the element `flight` among them when it is given, when the list is not
/// empty and `pattern` binds it. Only the binding is checked, not the guard.
pub fn list_selection<V: StoreView>(
    view: &mut V,
    cfg: &VdbConfig,
    query: &VdbQuery,
    k: Option<usize>,
    pattern: &BindPattern,
    channel: &Par,
    flight: Option<&Flight<'_>>,
) -> Result<Option<ListFire>, SpaceError> {
    let entries = eligible(view, cfg, query, channel, flight, EligibleOrder::Canonical)?;
    let records = view.data_on(channel)?;
    let Some((data, members)) = list_window(records, &entries, k, query, flight)? else {
        return Ok(None);
    };
    Ok(view
        .bind(pattern, &data)
        .map(|matched| ListFire { matched, members }))
}

// ── Retires and lifts ────────────────────────────────────────────────────────

/// Stages the lift of the stored record `lead` of `channel` (P5b, F2): a consume of `K_lift`
/// over `[channel]` that removes it and is never dispatched. A VectorDB collection has no
/// counter, so `K_lift` has the shape of `K_retire` with the source hash of the record, as the
/// join engine lifts a set record. The random state is `random`, the lift random state of the
/// operation. The seal is `seal`, the stored seal of the job (cost mapping C1.3).
pub fn lift_record(
    cx: &mut Cx<'_, '_>,
    channel: &Par,
    lead: &ParDatum,
    random: &Blake2b512Random,
    seal: Option<&SealRecordProto>,
) -> Result<(), SpaceError> {
    let index = located(cx, channel, &lead.source.hash)?;
    let matched = cx
        .bind(&LIFT_PATTERN, &lead.a)
        .ok_or(SpaceError::Inconsistent(
            "a stored record does not match the lift pattern",
        ))?;
    let continuation = retire_continuation(&lead.source.hash, random, seal.cloned());
    let mut channels = Vec::<Par>::with_capacity(1);
    channels.push(channel.clone());
    let mut patterns = Vec::<BindPattern>::with_capacity(1);
    patterns.push((*LIFT_PATTERN).clone());
    let mut candidates = Vec::<ParCandidate>::with_capacity(1);
    candidates.push(stored_candidate(channel.clone(), Member {
        record: lead.clone(),
        matched,
        view_index: view_index(index)?,
    }));
    cx.lift(channels, patterns, continuation, candidates)
}

// ── The driver: the element in flight ────────────────────────────────────────

/// The element in flight of an offer: the datum of a produce, a second send of Rule E, or a
/// lifted record of the cascade.
struct Element {
    /// The record: the envelope with its vector, then the payload.
    record: ListParWithRandom,
    /// The identity of the produce of the record.
    source: Produce,
    /// True for a persistent datum.
    persist: bool,
    /// Who issues the record (decision D17).
    issuer: Issuer,
    /// The stored seal of the job, which the retires after a fire carry (cost mapping C1.3).
    seal: Option<SealRecordProto>,
    /// The payload of the record.
    payload: ListParWithRandom,
    /// The vector of the record, or `None`.
    vector: Option<ExactVector>,
}

impl Element {
    /// The element as a selection sees it.
    fn flight(&self) -> Flight<'_> {
        Flight {
            record: &self.record,
            payload: &self.payload,
            source: &self.source,
            persist: self.persist,
            key: self.vector.as_ref(),
        }
    }

    /// The second send of Rule E of the record `record` (decision 45): not persistent, with the
    /// identity of the record and its vector. It is issued as a removed record (`Issuer::Removed`,
    /// decision D17). Its retires carry `seal`, the stored seal of the job (cost mapping C1.3).
    fn second_send(
        cx: &mut Cx<'_, '_>,
        cfg: &VdbConfig,
        record: ListParWithRandom,
        seal: Option<SealRecordProto>,
    ) -> Result<Element, SpaceError> {
        let payload = payload_of(&record)?;
        let vector = record_vector(&record, cfg)?;
        let source = Produce::create(cx.data_channel(), &record, false);
        Ok(Element {
            record,
            source,
            persist: false,
            issuer: Issuer::Removed,
            seal,
            payload,
            vector,
        })
    }
}

/// The end of an offer.
enum OfferEnd {
    /// The element is stored, or a fire spent it.
    Settled,
    /// The element is still in flight, and it re-issues with this cause.
    Reissue(ReissueCause),
}

/// The lift random state and the stored seal of the job of a plan: its lifts derive their random
/// state from the random state of the operation, and its lifts and retires carry the seal (cost
/// mapping C1.3).
struct Origin {
    lift: Blake2b512Random,
    seal: Option<SealRecordProto>,
}

impl Origin {
    /// The origin with the random state `random_state` and the stored seal `seal`.
    fn of(random_state: &[u8], seal: Option<&SealRecordProto>) -> Self {
        Self {
            lift: RandomPurpose::Lift.derive(&Blake2b512Random::from_bytes(random_state)),
            seal: seal.cloned(),
        }
    }
}

/// The work of the tail of a plan: the owed second sends (a stack: the last pushed runs first),
/// and whether a record left the collection since the last cascade search.
struct Tail {
    work: Vec<ListParWithRandom>,
    removed: bool,
}

impl Tail {
    fn new() -> Self {
        Self {
            work: Vec::new(),
            removed: false,
        }
    }

    /// Owes `record` as the next second send.
    fn owe(&mut self, record: ListParWithRandom) { self.work.push(record); }

    /// The stop of a transaction with the cause `cause`: it owes the second sends of the tail, in
    /// the order in which they run.
    fn stop(&mut self, cause: ReissueCause) -> Stop {
        Stop {
            pending: std::mem::take(&mut self.work).into_iter().rev().collect(),
            cause,
        }
    }
}

/// A stopped transaction: the owed second sends in the order in which they run, and the cause.
struct Stop {
    pending: Vec<ListParWithRandom>,
    cause: ReissueCause,
}

/// Added by decision D9 (rule R0): the own first operation of the plan of `op` on the data
/// channel `data`, under the config `config`. A receive parks or fires its consume over `[data]`
/// with its policy continuation. A staging without fires of the program parks it, so it stages
/// no COMM. A receive whose query does not parse declares nothing, so rule R6 parks no waiter
/// with that query.
///
/// A send declares nothing. A full collection refuses its store with `CapacityExceeded` before
/// any staging, and rule R6 would store a declared record. A settle and a join declare nothing.
fn first_row_of(config: &SpaceConfig, data: &Par, op: &SpaceOp) -> Option<FirstRow> {
    match op {
        SpaceOp::Consume(op) => {
            let cfg = vdb_config(config).ok()?;
            match op.query.as_ref().map(|query| query_of(&cfg, query)) {
                Some(Ok(_)) | None => {}
                Some(Err(_)) => return None,
            }
            let policy = <VectorDbDiscipline as QueryWindow>::policy_of_query(op.query.as_ref());
            let continuation = record::wrap_policy_continuation_from_parts(
                0,
                &policy,
                &op.body,
                &op.guard,
                op.seal.as_ref(),
            )
            .ok()?;
            let mut channels = Vec::<Par>::with_capacity(1);
            channels.push(data.clone());
            let mut patterns = Vec::<BindPattern>::with_capacity(1);
            patterns.push(op.pattern.clone());
            Some(FirstRow::consume(
                channels,
                patterns,
                continuation,
                op.persistent,
                peek_set(op.peek),
            ))
        }
        SpaceOp::Produce(_) | SpaceOp::Settle(_) | SpaceOp::Join(_) => None,
    }
}

// ── The driver: OFFER-VDB ────────────────────────────────────────────────────

/// The produce plan: OFFER-VDB of the datum of `op`, then the tail. A re-issue of the datum
/// carries no order (decision 43): the record has the `ord` 0, so it keeps its identity.
fn offer_plan(
    discipline: &VectorDbDiscipline,
    cx: &mut Cx<'_, '_>,
    op: ProduceOp,
) -> Result<Option<SpaceReissue>, SpaceError> {
    if let Some(reissue) = open_plan(discipline, cx, OpView::Produce(&op))? {
        return Ok(Some(reissue));
    }
    let cfg = vdb_config(cx.config())?;
    let (record, vector) = vdb_record(&cfg, &op.params, &op.data)?;
    let source = Produce::create(cx.data_channel(), &record, op.persistent);
    let element = Element {
        record,
        source,
        persist: op.persistent,
        issuer: Issuer::Plan,
        seal: op.data.seal.clone(),
        payload: op.data.clone(),
        vector,
    };
    let origin = Origin::of(&op.data.random_state, op.data.seal.as_ref());
    let mut tail = Tail::new();
    let own = match offer_vdb(cx, &cfg, element, &mut tail)? {
        OfferEnd::Settled => None,
        OfferEnd::Reissue(cause) => Some(cause),
    };
    let stop = finish_tail(cx, &cfg, &mut tail, &origin, own)?;
    let settle = stop
        .as_ref()
        .map(|_| settle_operation(OpView::Produce(&op)));
    let resume = own.map(|cause| (reissued_without_order(SpaceOp::Produce(op)), cause));
    Ok(conclude(settle, stop, resume))
}

/// OFFER-VDB of `element` on the fire count of its transaction (I-21). It returns whether the
/// element settled or must re-issue. A retire records its removal in `tail`. A fire that the plan
/// may not stage ([`Cx::excludes`], rules R5 and R7) stores the element after the checks of the
/// fire. Then the offer ends (decision D18).
fn offer_vdb(
    cx: &mut Cx<'_, '_>,
    cfg: &VdbConfig,
    element: Element,
    tail: &mut Tail,
) -> Result<OfferEnd, SpaceError> {
    let data = cx.data_channel();
    loop {
        let Some(target) = first_offer_target(cx, cfg, &element)? else {
            cx.check_capacity::<VectorDbDiscipline>(Side::Data)?;
            cx.store_on(data, element.record, element.persist, element.issuer)?;
            return Ok(OfferEnd::Settled);
        };
        let OfferTarget {
            waiter,
            matched,
            others,
        } = target;
        match cx.excludes(
            RSpaceOperationSource::Produce(&element.source),
            &waiter.source,
            &[&element.source],
        ) {
            false => {}
            true => {
                cx.check_capacity::<VectorDbDiscipline>(Side::Data)?;
                cx.store_on(data, element.record, element.persist, element.issuer)?;
                return Ok(OfferEnd::Settled);
            }
        }
        // Added by decision 124 (L6, CR30 D-b): the fire takes one lease for each stored member
        // of its list.
        cx.lease_stored(others.len());
        let peeks = !waiter.peeks.is_empty();
        let spent = !element.persist && !peeks;
        let stays = waiter.persist;
        let fire = OfferFire {
            persistent: element.persist,
            waiter,
            matched,
            // Added by decision 102 (plan v4 C7.22): the offer offers an element in flight.
            offered: Offered::InFlight,
        };
        let step = cx.rounds().after_fire(spent, stays);
        let staged = element.record.clone();
        let removed = element.record.clone();
        let source = element.source.clone();
        cx.fire_offer_on(data, fire, staged, removed, source, element.issuer)?;
        // A peek waiter takes no datum, so its fire retires nothing (decision 37).
        let retired = match peeks {
            true => false,
            false => {
                let random = Blake2b512Random::from_bytes(&element.record.random_state);
                let seal = element.seal.as_ref();
                retire_list_members::<VectorDbDiscipline>(cx, data, others, &random, seal)?
            }
        };
        tail.removed |= retired;
        match step {
            FireStep::Continue => {}
            FireStep::Done => return Ok(OfferEnd::Settled),
            FireStep::Reissue(cause) => return Ok(OfferEnd::Reissue(cause)),
        }
    }
}

/// A waiter that an offer fires: its copy, the values that it binds, and the other stored
/// members of its list that the fire retires. Changed by decision 102 (decision 119 S4).
struct OfferTarget {
    waiter: ParWaiter,
    matched: ListParWithRandom,
    others: Vec<ParDatum>,
}

/// The first waiter of the collection, in the pick order of `element`, that `element` fires
/// (OFFER-VDB). A guard refusal moves to the next waiter (decision 37). Changed by decision 102
/// (plan v4 C5.2, rules CR-1 and CR-4, Q-102-2).
fn first_offer_target(
    cx: &mut Cx<'_, '_>,
    cfg: &VdbConfig,
    element: &Element,
) -> Result<Option<OfferTarget>, SpaceError> {
    let data = cx.data_channel();
    let order = cx.pick_waiter_order(data, RSpaceOperationSource::Produce(&element.source))?;
    let flight = element.flight();
    for &index in &order {
        let (pattern, policy) = {
            let waiter = waiter_at(cx, index)?;
            let pattern = waiter_pattern(waiter)?.clone();
            let (_, policy) = record::continuation_policy_slots(&waiter.continuation)?;
            (pattern, policy)
        };
        let bound = match policy_query(cfg, &policy)? {
            None => cx
                .bind(&pattern, &element.payload)
                .map(|matched| (matched, Vec::new())),
            Some(query) => match query.mode {
                Mode::Single => match flight_eligibility(&query, &flight)? {
                    None => None,
                    Some(score) => {
                        let data = single_data(&query, &element.payload, score.as_ref())?;
                        cx.bind(&pattern, &data)
                            .map(|matched| (matched, Vec::new()))
                    }
                },
                // Changed by decision 148: OFFER-LIST is the default step of the query window.
                Mode::List(k) => <VectorDbDiscipline as QueryWindow>::list_offer(
                    cx, cfg, &query, k, &pattern, data, &flight,
                )?
                .map(ListFire::into_stored),
            },
        };
        let Some((matched, others)) = bound else {
            continue;
        };
        let waiter = waiter_at(cx, index)?.clone();
        // The theory of the space checks the stored members of a list, and not the element in
        // flight (P7, TH-6).
        if cx.admits_records(
            &waiter.continuation,
            &matched,
            &others,
            |record| Some(&record.a),
            payload_of,
        )? {
            return Ok(Some(OfferTarget {
                waiter,
                matched,
                others,
            }));
        }
    }
    Ok(None)
}

/// The waiting continuation at `index` of the staged view of the collection.
fn waiter_at<V: StoreView>(view: &mut V, index: usize) -> Result<&ParWaiter, SpaceError> {
    view.waiters()?
        .get(index)
        .map(|waiter| &**waiter)
        .ok_or(SpaceError::Inconsistent(
            "a canonical index is outside the staged view",
        ))
}

// ── The driver: RECEIVE-VDB ──────────────────────────────────────────────────

/// The consume plan: RECEIVE-VDB of the continuation of `op`, then the tail. A re-issue moves
/// `op` and carries no order (decision 43). After a peek fire, the first member is owed a second
/// send when it is not persistent (decision 45, Rule E). Changed by decision 101 (rule CR-13).
/// A fire that the plan may not stage ([`Cx::excludes`], rules R5 and R7) parks the continuation
/// after the checks of the fire. Then the fire loop ends, and the tail runs (decision D18).
fn receive_plan(
    discipline: &VectorDbDiscipline,
    cx: &mut Cx<'_, '_>,
    op: ConsumeOp,
) -> Result<Option<SpaceReissue>, SpaceError> {
    if let Some(reissue) = open_plan(discipline, cx, OpView::Consume(&op))? {
        return Ok(Some(reissue));
    }
    let data = cx.data_channel();
    let cfg = vdb_config(cx.config())?;
    let query = match &op.query {
        Some(query) => Some(query_of(&cfg, query)?),
        None => None,
    };
    // Changed by decision 148: the policy is the default step of the query window.
    let policy = <VectorDbDiscipline as QueryWindow>::policy_of_query(op.query.as_ref());
    let continuation = record::wrap_policy_continuation_from_parts(
        0,
        &policy,
        &op.body,
        &op.guard,
        op.seal.as_ref(),
    )?;
    let origin = Origin::of(&op.body.random_state, op.stored.as_ref());
    // Added by decision 102 (plan v4 C5.2 and C5.6): the consume that the receive stages, its
    // park and its one-bind fire alike. Its recorded row orders the picks of replay (CR-4) and
    // decides its fires (rule R5).
    let source = cx.receive_source(&op, &continuation);
    let mut tail = Tail::new();
    let own = loop {
        let found = receive_selection(cx, &cfg, query.as_ref(), &op.pattern, data, &source)?;
        let fire = match found {
            Some(fire)
                if cx.admits_records(
                    &continuation,
                    &fire.matched,
                    &fire.members,
                    |(record, _)| Some(&record.a),
                    payload_of,
                )? =>
            {
                fire
            }
            Some(_) | None => {
                cx.check_capacity::<VectorDbDiscipline>(Side::Waiters)?;
                let peeks = peek_set(op.peek);
                cx.park(&op, continuation, peeks)?;
                break None;
            }
        };
        let Some((first, _)) = fire.members.first() else {
            return Err(SpaceError::Inconsistent("a receive fire has no member"));
        };
        match cx.excludes(RSpaceOperationSource::Consume(&source), &source, &[
            &first.source
        ]) {
            false => {}
            true => {
                cx.check_capacity::<VectorDbDiscipline>(Side::Waiters)?;
                let peeks = peek_set(op.peek);
                cx.park(&op, continuation, peeks)?;
                break None;
            }
        }
        // Added by decision 124 (L6, CR30 D-b): the fire takes one lease for each stored member
        // of its list.
        cx.lease_stored(fire.members.len());
        let spent = !op.persistent;
        let stays = op.peek || fire.members.iter().any(|(record, _)| record.persist);
        // Rule E (decision 45): the peek fire removes the first member when it is not
        // persistent, as the host COMM does, and the transaction sends it again after the fire.
        match (op.peek, fire.members.first()) {
            (true, Some((first, _))) if !first.persist => tail.owe(first.a.clone()),
            (true, _) | (false, _) => {}
        }
        let step = cx.rounds().after_fire(spent, stays);
        tail.removed = true;
        match step {
            FireStep::Continue => fire_members(cx, &op, continuation.clone(), fire)?,
            FireStep::Done => {
                fire_members(cx, &op, continuation, fire)?;
                break None;
            }
            FireStep::Reissue(cause) => {
                fire_members(cx, &op, continuation, fire)?;
                break Some(cause);
            }
        }
    };
    let stop = finish_tail(cx, &cfg, &mut tail, &origin, own)?;
    let settle = stop
        .as_ref()
        .map(|_| settle_operation(OpView::Consume(&op)));
    let resume = own.map(|cause| (reissued_without_order(SpaceOp::Consume(op)), cause));
    Ok(conclude(settle, stop, resume))
}

/// A consume-side fire: the values that the first member binds, and the members in delivery
/// order with their indices in the staged view.
struct ReceiveFire {
    matched: ListParWithRandom,
    members: Vec<(ParDatum, usize)>,
}

/// The fire of a receive with the query `query` and the pattern `pattern` on `channel`: plain
/// (no query), single mode or list mode. Only the binding is checked, not the guard. Changed by
/// decision 102 (plan v4 C5.2, rules CR-1, CR-3 and CR-4, Q-102-1 and Q-102-2): a plain read
/// and the ties of a single-mode score take the pick order of the receive whose consume is
/// `source`. A list keeps the canonical order of DR-75.
fn receive_selection(
    cx: &mut Cx<'_, '_>,
    cfg: &VdbConfig,
    query: Option<&VdbQuery>,
    pattern: &BindPattern,
    channel: &Par,
    // Added by decision 102 (plan v4 C5.2): the consume of the receive names its picks.
    source: &Consume,
) -> Result<Option<ReceiveFire>, SpaceError> {
    match query {
        None => {
            let order = cx.pick_data_order(channel, RSpaceOperationSource::Consume(source))?;
            for &index in &order {
                let payload = payload_of(&stored_at(cx, channel, index)?.a)?;
                if let Some(matched) = cx.bind(pattern, &payload) {
                    let record = stored_at(cx, channel, index)?.clone();
                    return Ok(Some(one_member(matched, record, index)));
                }
            }
            Ok(None)
        }
        Some(query) => match query.mode {
            Mode::Single => {
                let order = EligibleOrder::Pick(RSpaceOperationSource::Consume(source));
                let entries = eligible(cx, cfg, query, channel, None, order)?;
                for entry in &entries {
                    let index = entry.index.ok_or(SpaceError::Inconsistent(
                        "a receive met an element in flight",
                    ))?;
                    let payload = payload_of(&stored_at(cx, channel, index)?.a)?;
                    let data = single_data(query, &payload, entry.rank.as_ref())?;
                    if let Some(matched) = cx.bind(pattern, &data) {
                        let record = stored_at(cx, channel, index)?.clone();
                        return Ok(Some(one_member(matched, record, index)));
                    }
                }
                Ok(None)
            }
            Mode::List(k) => {
                let Some(fire) = list_selection(cx, cfg, query, k, pattern, channel, None)? else {
                    return Ok(None);
                };
                let mut members = Vec::<(ParDatum, usize)>::with_capacity(fire.members.len());
                for member in fire.members {
                    members.push(member.ok_or(SpaceError::Inconsistent(
                        "a receive met an element in flight",
                    ))?);
                }
                Ok(Some(ReceiveFire {
                    matched: fire.matched,
                    members,
                }))
            }
        },
    }
}

/// The fire of one record.
fn one_member(matched: ListParWithRandom, record: ParDatum, index: usize) -> ReceiveFire {
    let mut members = Vec::<(ParDatum, usize)>::with_capacity(1);
    members.push((record, index));
    ReceiveFire { matched, members }
}

/// Stages the consume fire of the receive `op` over its members (decision 101, rule CR-13): one
/// bind over `[D]` of the first member, which carries the values of the bind. A receive that
/// does not peek then retires each other member that is not persistent with `K_retire`, in list
/// order. The retires derive their random state from the receive and carry the stored seal of
/// its job (cost mapping C1.3). A peek binds the first member and retires nothing. Changed by
/// decision 101 (rule CR-13).
fn fire_members(
    cx: &mut Cx<'_, '_>,
    op: &ConsumeOp,
    continuation: TaggedContinuation,
    fire: ReceiveFire,
) -> Result<(), SpaceError> {
    let data = cx.data_channel();
    let ReceiveFire { matched, members } = fire;
    let mut members = members.into_iter();
    let (record, index) = members
        .next()
        .ok_or(SpaceError::Inconsistent("a receive fire has no member"))?;
    cx.fire_receive(
        op,
        StoredFire {
            head: record,
            matched,
            view_index: view_index(index)?,
        },
        continuation,
        peek_set(op.peek),
    )?;
    match op.peek {
        true => Ok(()),
        false => {
            let mut others = Vec::<ParDatum>::with_capacity(members.len());
            others.extend(members.map(|(record, _)| record));
            let random = Blake2b512Random::from_bytes(&op.body.random_state);
            retire_list_members::<VectorDbDiscipline>(
                cx,
                data,
                others,
                &random,
                op.stored.as_ref(),
            )?;
            Ok(())
        }
    }
}

// ── The driver: the tail ─────────────────────────────────────────────────────

/// The tail of a plan whose element ended with `own` (`None` when it settled). A plan that
/// reached the round cap owes its second sends, and a cascade search when a record left the
/// collection. Otherwise the tail runs.
fn finish_tail(
    cx: &mut Cx<'_, '_>,
    cfg: &VdbConfig,
    tail: &mut Tail,
    origin: &Origin,
    own: Option<ReissueCause>,
) -> Result<Option<Stop>, SpaceError> {
    match own {
        Some(ReissueCause::RoundCap) => match tail.work.is_empty() && !tail.removed {
            true => Ok(None),
            false => Ok(Some(tail.stop(ReissueCause::RoundCap))),
        },
        Some(ReissueCause::DivergentPair) | None => run_tail(cx, cfg, tail, origin),
    }
}

/// TAIL (the DRAIN-AND-CASCADE of the join engine): the owed second sends first, then
/// LIST-CASCADE, until no parked list waiter can fire. It returns the stop of the transaction,
/// or `None` when nothing is owed. A cascade re-offer that the plan may not stage
/// ([`Cx::excludes`], rules R5 and R7) lands its lifted record again and leaves its waiter in
/// place. Then the tail ends (decision D18).
fn run_tail(
    cx: &mut Cx<'_, '_>,
    cfg: &VdbConfig,
    tail: &mut Tail,
    origin: &Origin,
) -> Result<Option<Stop>, SpaceError> {
    loop {
        if let Some(record) = tail.work.pop() {
            if cx.rounds().fired() >= FIRE_ROUND_CAP {
                tail.owe(record);
                return Ok(Some(tail.stop(ReissueCause::RoundCap)));
            }
            let kept = record.clone();
            let element = Element::second_send(cx, cfg, record, origin.seal.clone())?;
            if let OfferEnd::Reissue(cause) = offer_vdb(cx, cfg, element, tail)? {
                tail.owe(kept);
                return Ok(Some(tail.stop(cause)));
            }
            continue;
        }
        if !tail.removed {
            return Ok(None);
        }
        let data = cx.data_channel();
        let Some(target) = first_cascade_target(cx, cfg, data)? else {
            tail.removed = false;
            return Ok(None);
        };
        if cx.rounds().fired() >= FIRE_ROUND_CAP {
            return Ok(Some(tail.stop(ReissueCause::RoundCap)));
        }
        match lift_and_reoffer(cx, target, origin, tail)? {
            None => return Ok(None),
            Some(FireStep::Reissue(cause)) => return Ok(Some(tail.stop(cause))),
            Some(FireStep::Done | FireStep::Continue) => {}
        }
    }
}

/// The re-issue at the end of a plan. Without a stop, the operation re-issues when its element
/// is still in flight (`resume`). With a stop, one settle job carries the owed second sends and
/// the re-issue of the operation (arbitration A7). `settle` holds the fields of the settle job
/// (`settle::settle_operation`).
fn conclude(
    settle: Option<SettleOp>,
    stop: Option<Stop>,
    resume: Option<(SpaceOp, ReissueCause)>,
) -> Option<SpaceReissue> {
    let resume = resume.map(|(op, cause)| SpaceReissue {
        op,
        cause,
        precharged: false,
    });
    let (Some(mut settle), Some(stop)) = (settle, stop) else {
        return resume;
    };
    let mut pending = Vec::<PendingProduce>::with_capacity(stop.pending.len());
    for record in stop.pending {
        pending.push(PendingProduce {
            key: settle.key.clone(),
            record,
            persist: false,
            restore: None,
        });
    }
    settle.cascade = Some(Box::new(CascadeState {
        seeds: Vec::new(),
        pending,
        resume: resume.map(Box::new),
    }));
    Some(SpaceReissue {
        op: SpaceOp::Settle(settle),
        cause: stop.cause,
        precharged: false,
    })
}

// ── The driver: LIST-CASCADE ─────────────────────────────────────────────────

/// A parked list waiter that the cascade fires: its copy, the values that it binds, and the
/// members of its list in delivery order.
struct CascadeTarget {
    waiter: ParWaiter,
    matched: ListParWithRandom,
    members: Vec<ParDatum>,
}

/// The first parked list waiter of the collection, in canonical order, whose list `L(W, R)` is
/// not empty, binds its pattern and passes its guard.
fn first_cascade_target<V: StoreView>(
    view: &mut V,
    cfg: &VdbConfig,
    // Added by decision 124 (plan v4 C7.11, ruling RADD 1.2): the data channel of the collection,
    // which no read of the view borrows.
    data: &Par,
) -> Result<Option<CascadeTarget>, SpaceError> {
    // Added by decision 102 (plan v4 C5.7): kept DR-75, because the cascade keeps DR-75 in both
    // roles (F3, decision 124 L1).
    let order = canonical_continuation_order(view.waiters_on(data)?);
    for &index in &order {
        let (pattern, policy) = {
            let waiter = waiter_at(view, index)?;
            let pattern = waiter_pattern(waiter)?.clone();
            let (_, policy) = record::continuation_policy_slots(&waiter.continuation)?;
            (pattern, policy)
        };
        let Some(query) = policy_query(cfg, &policy)? else {
            continue;
        };
        let Mode::List(k) = query.mode else {
            continue;
        };
        let Some(fire) = list_selection(view, cfg, &query, k, &pattern, data, None)? else {
            continue;
        };
        let waiter = waiter_at(view, index)?.clone();
        if !view.admits_records(
            &waiter.continuation,
            &fire.matched,
            &fire.members,
            |member| member.as_ref().map(|(record, _)| &record.a),
            payload_of,
        )? {
            continue;
        }
        let mut members = Vec::<ParDatum>::with_capacity(fire.members.len());
        for member in fire.members {
            let (record, _) = member.ok_or(SpaceError::Inconsistent(
                "a cascade list holds an element in flight",
            ))?;
            members.push(record);
        }
        return Ok(Some(CascadeTarget {
            waiter,
            matched: fire.matched,
            members,
        }));
    }
    Ok(None)
}

/// LIFT-AND-REOFFER of a list target: the first member `v` of the list is lifted when it is not
/// persistent (`K_lift`) and offered again to the waiter, which binds the list. Without a peek,
/// the other non-persistent members leave through `K_retire`. A lifted `v` that a peek waiter
/// did not spend stays in flight and is owed as a second send (decision 30). It returns the step
/// of the fire, or `None` when the plan may not stage the re-offer.
///
/// The re-offer of a lifted `v` is issued as a removed record (`Issuer::Removed`, decision D17).
/// The lift and the retires carry the stored seal of the job (cost mapping C1.3). The exclusion
/// check of the re-offer follows the lift, as in the settle driver and the join engine (decision
/// D18). In rigged replay the row of the re-offer follows the row of the lift, so the check then
/// reads the recorded row of the re-offer. An excluded re-offer lands the lifted `v` again.
fn lift_and_reoffer(
    cx: &mut Cx<'_, '_>,
    target: CascadeTarget,
    origin: &Origin,
    tail: &mut Tail,
) -> Result<Option<FireStep>, SpaceError> {
    let data = cx.data_channel();
    let CascadeTarget {
        waiter,
        matched,
        mut members,
    } = target;
    if members.is_empty() {
        return Err(SpaceError::Inconsistent("a cascade list has no member"));
    }
    let stored = members.len();
    let lead = members.remove(0);
    let peeks = !waiter.peeks.is_empty();
    let lifted = !lead.persist;
    if lifted {
        lift_record(cx, data, &lead, &origin.lift, origin.seal.as_ref())?;
    }
    // Decision D18: the exclusion check follows the checks of the fire and the lift.
    match cx.excludes(
        RSpaceOperationSource::Produce(&lead.source),
        &waiter.source,
        &[&lead.source],
    ) {
        false => {}
        true => {
            match lifted {
                false => {}
                true => cx.restore_on(data, lead.a)?,
            }
            return Ok(None);
        }
    }
    // Added by decision 124 (L6, CR30 D-b): the fire takes one lease for each stored member of
    // its list (VJ V11). It takes them after the exclusion check (decision D18).
    cx.lease_stored(stored);
    let issuer = match lifted {
        true => Issuer::Removed,
        false => Issuer::Plan,
    };
    let spent = !lead.persist && !peeks;
    let stays = waiter.persist;
    let fire = OfferFire {
        persistent: lead.persist,
        waiter,
        matched,
        // Added by decision 102 (plan v4 C7.22, rule CR-19 case 3): a persistent lead is never
        // lifted. It stays stored, and its re-offer is not the job's own.
        offered: match lifted {
            true => Offered::InFlight,
            false => Offered::StoredPersistent,
        },
    };
    let step = cx.rounds().after_fire(spent, stays);
    let staged = lead.a.clone();
    let removed = lead.a.clone();
    let source = lead.source.clone();
    cx.fire_offer_on(data, fire, staged, removed, source, issuer)?;
    tail.removed = true;
    match (peeks, lifted) {
        (true, true) => tail.owe(lead.a),
        (true, false) => {}
        (false, _) => {
            let random = Blake2b512Random::from_bytes(&lead.a.random_state);
            retire_list_members::<VectorDbDiscipline>(
                cx,
                data,
                members,
                &random,
                origin.seal.as_ref(),
            )?;
        }
    }
    Ok(Some(step))
}

/// Added by decision 124 (plan v4 C7.11, ruling RADD 1.2): the unit tests of the VectorDB plan.
#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use models::rhoapi::tagged_continuation::TaggedCont;
    use models::rhoapi::ParWithRandom;
    use models::rust::utils::new_gint_par;

    use super::*;
    use crate::rust::interpreter::spaces::generic::StoredMatch;

    /// Added by decision 124 (plan v4 C7.9, ruling RADD 1.7): a number as the value of a send.
    fn int(value: i64) -> Par { new_gint_par(value, Vec::new(), false) }

    /// Added by decision 124 (plan v4 C7.9, ruling RADD 1.7): the channel of the collection.
    fn channel() -> Par { int(100) }

    /// Added by decision 124 (plan v4 C7.9, ruling RADD 1.7): the payload of a send of `value`.
    fn payload(value: i64) -> ListParWithRandom {
        ListParWithRandom {
            pars: vec![int(value)],
            ..Default::default()
        }
    }

    /// Added by decision 124 (plan v4 C7.9, ruling RADD 1.7): the record of `payload` as the
    /// collection stores it, with its source and its size.
    fn stored(payload: &ListParWithRandom) -> ParDatum {
        let record = record::wrap_vdb_datum(0, None, payload).expect("a VectorDB record");
        ParDatum {
            source: Produce::create(&channel(), &record, false),
            size: data_size(&record),
            a: record,
            persist: false,
        }
    }

    /// Added by decision 124 (plan v4 C7.9, ruling RADD 1.7, C4v2 B.4): a list keeps the place of
    /// the element in flight. `into_stored` gives the stored members in order, without the
    /// element.
    #[test]
    fn list_offer_keeps_the_place_of_the_element() {
        let (first, last) = (stored(&payload(1)), stored(&payload(3)));
        let fire = ListFire {
            matched: ListParWithRandom::default(),
            members: vec![Some((first.clone(), 0)), None, Some((last.clone(), 1))],
        };
        assert_eq!(
            fire.into_stored().1,
            vec![first, last],
            "the stored members in order, without the element",
        );
    }

    /// Added by decision 124 (plan v4 C7.11, rule CR-31, ruling RADD 1.2): the config of the
    /// collection of the tests of the tail.
    const CONFIG: VdbConfig = VdbConfig {
        capacity: 8,
        dimensions: 1,
        metric: Metric::Cosine,
    };

    /// Added by decision 124 (plan v4 C7.11, rule CR-31, ruling RADD 1.2): a read of the view that
    /// the cascade pick does not make.
    fn unread<T>() -> Result<T, SpaceError> { Err(SpaceError::Inconsistent("an unexpected read")) }

    /// Added by decision 124 (plan v4 C7.11, rule CR-31, ruling RADD 1.2): a view of one collection
    /// with the waiters `waiters` and the records `records`. Each bind matches, each guard admits
    /// and no fire is excluded, so the cascade pick reads a target when a list waiter has a record.
    struct CollectionView {
        waiters: Vec<Arc<ParWaiter>>,
        records: Vec<Arc<ParDatum>>,
    }

    impl StoreView for CollectionView {
        fn data_on(&mut self, _channel: &Par) -> Result<&[Arc<ParDatum>], SpaceError> {
            Ok(self.records.as_slice())
        }

        fn waiters_on(&mut self, _channel: &Par) -> Result<&[Arc<ParWaiter>], SpaceError> {
            Ok(self.waiters.as_slice())
        }

        fn joins_on(&mut self, _channel: &Par) -> Result<&[Vec<Par>], SpaceError> { unread() }

        fn group_waiters(&mut self, _group: &[Par]) -> Result<&[Arc<ParWaiter>], SpaceError> {
            unread()
        }

        fn canonical_data_order(&mut self, _channel: &Par) -> Result<Vec<usize>, SpaceError> {
            Ok((0..self.records.len()).collect())
        }

        fn pick_data_order(
            &mut self,
            _channel: &Par,
            _source: RSpaceOperationSource<'_>,
        ) -> Result<Vec<usize>, SpaceError> {
            unread()
        }

        fn pick_data_order_with(
            &mut self,
            _channel: &Par,
            _extra: &ParDatum,
            _source: RSpaceOperationSource<'_>,
        ) -> Result<Vec<usize>, SpaceError> {
            unread()
        }

        fn bind(
            &self,
            _pattern: &BindPattern,
            data: &ListParWithRandom,
        ) -> Option<ListParWithRandom> {
            Some(data.clone())
        }

        fn has_theory(&self) -> bool { false }

        fn admits_all(
            &mut self,
            _continuation: &TaggedContinuation,
            _matched: &[ListParWithRandom],
            _stored: &[StoredMatch<'_>],
        ) -> Result<bool, SpaceError> {
            unread()
        }

        fn admits_records<T>(
            &mut self,
            _continuation: &TaggedContinuation,
            _matched: &ListParWithRandom,
            _members: &[T],
            _stored: impl Fn(&T) -> Option<&ListParWithRandom>,
            _payload_of: fn(&ListParWithRandom) -> Result<ListParWithRandom, SpaceError>,
        ) -> Result<bool, SpaceError> {
            Ok(true)
        }

        fn theory_admits(&self, _stored: &[StoredMatch<'_>]) -> Result<bool, SpaceError> {
            unread()
        }

        fn excludes(
            &mut self,
            _incoming: RSpaceOperationSource<'_>,
            _consume: &Consume,
            _produces: &[&Produce],
        ) -> bool {
            false
        }

        fn data_channel(&self) -> Result<&Par, SpaceError> { unread() }

        fn data(&mut self) -> Result<&[Arc<ParDatum>], SpaceError> { unread() }

        fn waiters(&mut self) -> Result<&[Arc<ParWaiter>], SpaceError> {
            Ok(self.waiters.as_slice())
        }
    }

    /// Added by decision 124 (plan v4 C7.11, rule CR-31, ruling RADD 1.2): a parked waiter of a
    /// list of one record, which the cascade of a collection with a record fires.
    fn parked_list_waiter() -> ParWaiter {
        let policy = WaiterPolicy::Query(Box::new(BTreeMap::from([(K_KEY.to_string(), int(1))])));
        let body = TaggedContinuation {
            tagged_cont: Some(TaggedCont::ParBody(ParWithRandom {
                body: Some(Par::default()),
                random_state: Vec::new(),
            })),
            ..Default::default()
        };
        let continuation =
            record::wrap_policy_continuation(0, &policy, &body).expect("a parked continuation");
        let patterns = vec![BindPattern::default()];
        ParWaiter {
            source: Consume::create(&vec![channel()], &patterns, &continuation, false),
            patterns,
            continuation,
            persist: false,
            peeks: BTreeSet::new(),
            pattern_sizes: vec![0],
            guard_size: None,
        }
    }

    /// Added by decision D18 (rule R5): the cascade pick reads the first parked list waiter whose
    /// list is not empty, binds its pattern and passes its guard. A collection without a list
    /// waiter gives no target. A list waiter with a record gives its target.
    #[test]
    fn cascade_pick_reads_a_list_waiter_with_a_record() {
        let mut quiet = CollectionView {
            waiters: Vec::new(),
            records: vec![Arc::new(stored(&payload(1)))],
        };
        match first_cascade_target(&mut quiet, &CONFIG, &channel()) {
            Ok(None) => {}
            Ok(Some(_)) => panic!("a collection without a list waiter gives no target"),
            Err(error) => panic!("the cascade pick reads its view: {error:?}"),
        }
        let mut target = CollectionView {
            waiters: vec![Arc::new(parked_list_waiter())],
            records: vec![Arc::new(stored(&payload(1)))],
        };
        let found = match first_cascade_target(&mut target, &CONFIG, &channel()) {
            Ok(Some(found)) => found,
            Ok(None) => panic!("a list waiter with a record gives its target"),
            Err(error) => panic!("the cascade pick reads its view: {error:?}"),
        };
        assert_eq!(found.waiter, parked_list_waiter());
        assert_eq!(found.members, vec![stored(&payload(1))]);
    }
}
