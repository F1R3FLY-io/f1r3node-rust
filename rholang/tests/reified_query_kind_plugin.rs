//! Added by decision 138 (query window, proof kind): a query-selected kind that only this test
//! registers. `PlugRange` is a discipline on the built-in `hashmap` store. A record holds one
//! integer key. A receive selects records by a range `lo..=hi` and by the distance to a point.
//!
//! The kind is the evidence that a new kind of reified space needs no planner code and no edit
//! of a shared file. It gives the constants and the three required functions of `Discipline`,
//! and 12 steps of `QueryWindow`. Changed by decision 148: the steps `policy_of_query` and
//! `list_offer` take the default bodies of the trait. The shared `list_data` of the prelude
//! builds the data of a list. The kind writes no plan. `ENGINE_ROUTE` (decision 142) routes each
//! of its operations to the join engine. The declaration takes the names of this crate from the
//! prelude `spaces::kind`, and the store from the module of the HashMap store.
//!
//! The kind uses each seam of a declaration:
//!
//! | Seam | Use |
//! |---|---|
//! | `Family::channel` | The factory channel, whose URN the names of the family give. |
//! | `Family::aliased` | The alias `rho:space:plugrange`. |
//! | `KindHandler::Plain` | The process `rho:plugrange:rank`. |
//! | `KindHandler::Recorded` | The process `rho:plugrange:published`. |
//! | `Discipline::param_rule` | The rules of `floor`, `ceiling`, `unit` and `publish`. |
//! | `Discipline::check_creation` | The rule that `floor` is not above `ceiling`. |
//! | `Discipline::config_entries` | The entry `domain` of the `config` reply. |
//! | `Discipline::commit_capture` | A capture that counts the publishes of its commits. |
//!
//! The kit run and the tests of the seams come after the declaration
//! (`the_proof_kind_passes_the_kind_kit`, and the three tests under "The seams of the
//! declaration"). The scenarios follow them:
//!
//! | Scenario | Tests |
//! |---|---|
//! | 1. A single-mode query, without and with a waiting join | `a_single_query_takes_the_nearest_record_of_its_range`, `a_single_query_selects_the_same_records_beside_a_waiting_join`, `a_query_selects_no_record_without_a_key`, `a_query_with_a_refused_value_fails_before_any_staging`, `a_join_with_a_refused_query_value_parks_no_waiter` |
//! | 2. A list-mode query that retires its members | `a_list_query_retires_its_members`, `a_send_that_completes_the_list_fires_a_parked_list_query`, `a_take_that_changes_the_list_fires_a_parked_list_query` |
//! | 3. A parked query that a later send fires | `a_parked_query_keeps_its_policy_and_a_later_send_fires_it` |
//! | 4. A join with one query bind, and no list bind in a join | `a_join_takes_one_query_bind`, `a_list_bind_in_a_join_is_refused`, `the_block_join_binds_a_query_over_the_stored_state` |
//! | 5. Play against native replay gives equal rows | `play_and_native_replay_give_equal_rows` |
//! | 6. One publish for each commit in play, none in native replay | `a_commit_publishes_once_in_play_and_never_in_native_replay` |
//! | 7. A query window without steps fails closed | `a_query_window_without_steps_fails_closed` |

#[path = "support/mod.rs"]
mod support;

use std::any::Any;
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use linkme::distributed_slice;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::{BindPattern, Expr, ListParWithRandom, Par};
use models::rust::reified::validation::{K_KEY, RESULTS_ALL, RESULTS_KEY};
use models::rust::space_factory_urn::SpaceQualifier;
use models::rust::utils::{new_gint_par, new_gstring_par};
use rholang::rust::interpreter::accounting::{NativeOperationRecord, NativeOperationSource};
use rholang::rust::interpreter::rho_runtime::RhoRuntime;
use rholang::rust::interpreter::spaces::disciplines::query::NO_QUERY_WINDOW;
use rholang::rust::interpreter::spaces::kind::{
    list_data, CommitCapture, CommitEffect, Discipline, Eligible, EligibleOrder, Family, Flight,
    GenericSpace, InterpreterError, JoinWindow, KindHandler, ListFire, Mode, NativeSpace,
    NoQueryWindow, Ordered, ParDatum, ParSpaceReceipt, ParamCheck, ParamRule, QueryParams,
    QueryWindow, ReifiedRuntime, ServiceFailure, Side, SpaceConfig, SpaceError, SpaceKind,
    SpaceProcess, StoreView, SystemChannel, WaiterPolicy, POSITIONAL_QUERY_KEY, SPACE_KINDS,
};
use rholang::rust::interpreter::spaces::outer::hashmap::HashMapOuter;
use rholang::rust::interpreter::spaces::record::{
    continuation_policy_slots, datum_ord, unwrap_datum, wrap_datum,
};
use rspace_plus_plus::rspace::internal::Datum;
use rspace_plus_plus::rspace::space_store_handle::canonical_data_order_with;
use rspace_plus_plus::rspace::trace::event::{Event, IOEvent};
use serde::Serialize;
use support::blocks::{self, BlockFamily};
use support::family_programs::{space_program, BlockParts, DisciplineProfile, Part, Profiles};
use support::kind_kit;
use support::native::{
    assert_reproduces, certify, is_space_row, native_play, NativeChain, Played, AMPLE_LIMIT,
};
use support::session::{
    comms_on, data_channel, setup_source, with_space, Injections, Session, Space,
};

// ─── The store ─────────────────────────────────────────────────────────────────────────────────

// Added by decision 138 (proof kind): the kind brings no store. Its family runs on the built-in
// `hashmap` store (`HashMapOuter`). The prelude names no built-in store (decision 126), so the
// store comes from its own module.

// ─── The discipline ────────────────────────────────────────────────────────────────────────────

/// Added by decision 138 (proof kind): the constructor param of the least key of a space.
const FLOOR_PARAM: &str = "floor";

/// Added by decision 138 (proof kind): the constructor param of the greatest key of a space.
const CEILING_PARAM: &str = "ceiling";

/// Added by decision 138 (proof kind): the constructor param of the unit of the keys, a text.
const UNIT_PARAM: &str = "unit";

/// Added by decision 138 (proof kind): the optional constructor param of the commit capture, a
/// flag. Only a space with `publish = true` has a capture.
const PUBLISH_PARAM: &str = "publish";

/// Added by decision 138 (proof kind): the query param of the least key of a range.
const LO_KEY: &str = "lo";

/// Added by decision 138 (proof kind): the query param of the greatest key of a range.
const HI_KEY: &str = "hi";

/// Added by decision 138 (proof kind): the key of the derived entry of the `config` reply.
const DOMAIN_ENTRY: &str = "domain";

/// Added by decision 142 (engine route): the error of a head function of the kind. Each operation
/// runs in the join engine, which asks no head of a collection of the query window.
const NO_HEAD_ORDER: &str = "a collection of the query window has no head order";

/// The integer `value` as a par.
fn integer(value: i64) -> Par { new_gint_par(value, Vec::new(), false) }

/// The text `value` as a par.
fn text(value: &str) -> Par { new_gstring_par(value.to_string(), Vec::new(), false) }

/// The integer of `par`, when `par` is exactly one integer in its canonical form. The kind
/// writes this reader itself, because the prelude gives no reader of a par.
fn integer_of(par: &Par) -> Option<i64> {
    match par.exprs.as_slice() {
        [Expr {
            expr_instance: Some(ExprInstance::GInt(value)),
        }] if *par == integer(*value) => Some(*value),
        _ => None,
    }
}

/// The text of `par`, when `par` is exactly one text in its canonical form.
fn text_of(par: &Par) -> Option<&str> {
    match par.exprs.as_slice() {
        [Expr {
            expr_instance: Some(ExprInstance::GString(value)),
        }] if *par == text(value) => Some(value.as_str()),
        _ => None,
    }
}

/// The flag of `par`, when `par` holds one flag.
fn flag_of(par: &Par) -> Option<bool> {
    match par.exprs.as_slice() {
        [Expr {
            expr_instance: Some(ExprInstance::GBool(value)),
        }] => Some(*value),
        _ => None,
    }
}

/// Added by decision 138 (proof kind): the rule of `floor` and of `ceiling`, one integer.
fn bound_rule(value: &Par) -> Option<Par> { integer_of(value).map(integer) }

/// Added by decision 138 (proof kind): the rule of `unit`, one text.
fn unit_rule(value: &Par) -> Option<Par> { text_of(value).map(text) }

/// Added by decision 138 (proof kind): the rule of `publish`, a flag. The prelude gives the rule
/// of a flag (`ParamRule::Cyclic`).
fn publish_rule(value: &Par) -> Option<Par> { ParamRule::Cyclic.canonical(value) }

/// Added by decision 138 (proof kind): the params of a range space. The config owns the text of
/// its unit, so it is `Clone` and not `Copy`. So the kind shows that the engine needs no `Copy`
/// config.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RangeConfig {
    /// The least key of the space.
    floor: i64,
    /// The greatest key of the space.
    ceiling: i64,
    /// The unit of the keys.
    unit: String,
}

impl RangeConfig {
    /// The config of the canonical params `params`. The creation rule and the window read the
    /// params through this one function. A space whose `floor` is above its `ceiling` has no
    /// key, so that pair fails with `InvalidParam`.
    fn of(params: &BTreeMap<String, Par>) -> Result<RangeConfig, SpaceError> {
        let bound = |key: &str| params.get(key).and_then(integer_of);
        let unit = params.get(UNIT_PARAM).and_then(text_of);
        match (bound(FLOOR_PARAM), bound(CEILING_PARAM), unit) {
            (Some(floor), Some(ceiling), Some(unit)) => match floor <= ceiling {
                true => Ok(RangeConfig {
                    floor,
                    ceiling,
                    unit: unit.to_string(),
                }),
                false => Err(SpaceError::InvalidParam {
                    key: CEILING_PARAM.to_string(),
                }),
            },
            _ => Err(SpaceError::Inconsistent(
                "a range space has a malformed param",
            )),
        }
    }

    /// The key of the payload `payload`: its one integer, when it lies in the domain of the
    /// space. Every other payload has no key, so no query selects its record.
    fn key_of(&self, payload: &ListParWithRandom) -> Option<i64> {
        match payload.pars.as_slice() {
            [single] => integer_of(single).filter(|key| (self.floor..=self.ceiling).contains(key)),
            _ => None,
        }
    }

    /// The text of the derived config entry `domain`: the bounds and the unit of the space.
    fn domain(&self) -> String { format!("{}..={} {}", self.floor, self.ceiling, self.unit) }
}

/// Added by decision 138 (proof kind): the effects that the captures of the range spaces derived,
/// in play and in native replay. A capture derives one effect for each committed transaction.
static DERIVED_EFFECTS: AtomicUsize = AtomicUsize::new(0);

/// Added by decision 138 (proof kind): the effects that the runtime published.
static PUBLISHED_COMMITS: AtomicUsize = AtomicUsize::new(0);

/// Added by decision 138 (proof kind): the commit capture of a range space with `publish = true`
/// (`Discipline::commit_capture`). It counts the stores that its plan stages.
#[derive(Debug, Default)]
struct CommitCounter {
    /// The stores that the plan staged since its last restart.
    stores: usize,
}

impl CommitCapture for CommitCounter {
    fn store(
        &mut self,
        _index: usize,
        _channel: &Par,
        _record: &ListParWithRandom,
        _persistent: bool,
    ) {
        self.stores += 1;
    }

    fn restart(&mut self) { self.stores = 0; }

    /// The effect of each committed transaction: the number of its stores. The count of the
    /// derived effects rises in play and in native replay.
    fn effect(&self, _receipt: &ParSpaceReceipt) -> Option<Arc<dyn CommitEffect>> {
        DERIVED_EFFECTS.fetch_add(1, Ordering::SeqCst);
        Some(Arc::new(CountedCommit {
            stores: self.stores,
        }))
    }
}

/// Added by decision 138 (proof kind): the effect of one commit of a range space with a capture.
#[derive(Debug, PartialEq, Eq)]
struct CountedCommit {
    /// The stores that the plan of the commit staged.
    stores: usize,
}

impl CommitEffect for CountedCommit {
    /// Counts one publish. Only play publishes an effect.
    fn publish(self: Arc<Self>) { PUBLISHED_COMMITS.fetch_add(1, Ordering::SeqCst); }

    fn same(&self, other: &dyn CommitEffect) -> bool {
        let other: &dyn Any = other;
        match other.downcast_ref::<CountedCommit>() {
            Some(other) => self == other,
            None => false,
        }
    }
}

/// Added by decision 138 (proof kind): the discipline of the proof kind. A collection holds
/// records with one integer key each, and a receive selects them by a query.
#[derive(Clone, Copy, Debug, Default)]
struct PlugRange;

impl Discipline for PlugRange {
    const NAME: &'static str = "plugrange";
    /// A collection of the kind has no order, so no operation bumps a counter.
    const USES_COUNTER: bool = false;
    /// A send has no named param. The key of a record is its payload.
    const SEND_PARAMS: &'static [&'static str] = &[];
    /// The named params of a query: the two bounds of the range, and the two keys of list mode.
    const QUERY_PARAMS: &'static [&'static str] = &[HI_KEY, K_KEY, LO_KEY, RESULTS_KEY];
    /// A receive selects by a query, so the joins of the kind take the query window.
    const JOIN_WINDOW: JoinWindow = JoinWindow::Query;
    /// Added by decision 138: the discipline gives the steps of its query window itself.
    type Window = Self;
    /// Added by decision 142 (engine route): each operation of the kind runs in the join engine.
    /// So the kind writes the steps of its window and no plan.
    const ENGINE_ROUTE: bool = true;
    /// A read without a point picks among its eligible records at random in play.
    const RANDOM_PICKS: bool = true;

    fn param_rule(key: &str) -> Option<ParamCheck> {
        match key {
            FLOOR_PARAM | CEILING_PARAM => Some(bound_rule),
            UNIT_PARAM => Some(unit_rule),
            PUBLISH_PARAM => Some(publish_rule),
            _ => None,
        }
    }

    /// Fails closed. Only the head driver asks for a head, and the engine route never runs it.
    fn head<T: Serialize>(
        &self,
        _side: Side,
        _entries: &[Ordered<'_, T>],
    ) -> Result<Option<usize>, SpaceError> {
        Err(SpaceError::Inconsistent(NO_HEAD_ORDER))
    }

    /// Every entry can meet an incoming element. Only the head driver asks.
    fn reaches_head(&self, _side: Side, _queued: usize) -> bool { true }

    /// Fails closed, as `head` does.
    fn precedes(&self, _side: Side, _ord: i64, _head: i64) -> Result<bool, SpaceError> {
        Err(SpaceError::Inconsistent(NO_HEAD_ORDER))
    }

    /// Checks the shape of the query of a receive before any staging: a query takes at most one
    /// point. Changed by decision 148: the engine reads the values of each query before a waiter
    /// parks (`QueryWindow::policy_query`). The default policy keeps only the first positional
    /// value, so the kind checks the count here. The function writes no plan.
    fn check_values(
        &self,
        _config: &SpaceConfig,
        _params: &BTreeMap<String, Par>,
        query: Option<&QueryParams>,
    ) -> Result<(), SpaceError> {
        let Some(query) = query else {
            return Ok(());
        };
        match query.payload.as_slice() {
            [] | [_] => Ok(()),
            _ => Err(SpaceError::PositionalParamsUnsupported),
        }
    }

    /// The capture of a space with `publish = true`. Every other space has no capture.
    fn commit_capture(config: &SpaceConfig) -> Option<Box<dyn CommitCapture>> {
        match config.params.get(PUBLISH_PARAM).and_then(flag_of) {
            Some(true) => Some(Box::new(CommitCounter::default())),
            Some(false) | None => None,
        }
    }

    /// The creation rule of the kind: the params make a config, so `floor` is not above
    /// `ceiling`.
    fn check_creation(
        _qualifier: SpaceQualifier,
        params: &BTreeMap<String, Par>,
    ) -> Result<(), SpaceError> {
        RangeConfig::of(params).map(|_| ())
    }

    /// The derived entry `domain` of the `config` reply: the bounds and the unit of the space.
    fn config_entries(_space: NativeSpace, config: &SpaceConfig) -> Vec<(&'static str, Par)> {
        match RangeConfig::of(&config.params) {
            Ok(cfg) => vec![(DOMAIN_ENTRY, text(&cfg.domain()))],
            Err(_) => Vec::new(),
        }
    }
}

// ─── The window ────────────────────────────────────────────────────────────────────────────────

/// Added by decision 138 (proof kind): a checked query of a receive. It selects the records with
/// a key in `lo..=hi`. A query with a point ranks them by the distance of the key to the point.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RangeQuery {
    /// The least key that the query selects.
    lo: i64,
    /// The greatest key that the query selects.
    hi: i64,
    /// The point of the query, or `None` for a query that ranks no record.
    near: Option<i64>,
    /// Single mode, or list mode with the length of the list.
    mode: Mode,
}

impl RangeQuery {
    /// The checked query of the policy map `map`, which holds the named params and the point
    /// under `q`. A missing bound is the bound of the space. An empty range selects no record.
    fn of(cfg: &RangeConfig, map: &BTreeMap<String, Par>) -> Result<RangeQuery, SpaceError> {
        let integer_at = |key: &str| match map.get(key) {
            None => Ok(None),
            Some(value) => match integer_of(value) {
                Some(integer) => Ok(Some(integer)),
                None => Err(SpaceError::InvalidParam {
                    key: key.to_string(),
                }),
            },
        };
        let lo = integer_at(LO_KEY)?.unwrap_or(cfg.floor);
        let hi = integer_at(HI_KEY)?.unwrap_or(cfg.ceiling);
        let near = integer_at(POSITIONAL_QUERY_KEY)?;
        let mode = match (map.get(K_KEY), map.get(RESULTS_KEY)) {
            (None, None) => Mode::Single,
            (Some(length), None) => match integer_of(length).map(usize::try_from) {
                Some(Ok(length)) if length >= 1 => Mode::List(Some(length)),
                _ => {
                    return Err(SpaceError::InvalidParam {
                        key: K_KEY.to_string(),
                    })
                }
            },
            (None, Some(results)) => match text_of(results) {
                Some(RESULTS_ALL) => Mode::List(None),
                _ => {
                    return Err(SpaceError::InvalidParam {
                        key: RESULTS_KEY.to_string(),
                    })
                }
            },
            (Some(_), Some(_)) => {
                return Err(SpaceError::InvalidParam {
                    key: RESULTS_KEY.to_string(),
                })
            }
        };
        Ok(RangeQuery { lo, hi, near, mode })
    }

    /// The eligibility of a record with the key `key`: `None` when the query does not select it,
    /// and otherwise its rank. The rank is `None` for a query without a point.
    fn admits(&self, key: Option<i64>) -> Option<Option<u64>> {
        match key {
            Some(key) if (self.lo..=self.hi).contains(&key) => {
                Some(self.near.map(|near| key.abs_diff(near)))
            }
            Some(_) | None => None,
        }
    }
}

/// Added by decision 138 (proof kind): the steps of the query window of the kind. The join
/// engine calls them for each operation, because the kind takes the engine route. Changed by
/// decision 148: the kind writes 12 steps. The steps `policy_of_query` and `list_offer` take the
/// default bodies of the trait.
impl QueryWindow for PlugRange {
    type Config = RangeConfig;
    type Key = i64;
    type Query = RangeQuery;
    type Rank = u64;

    fn config(config: &SpaceConfig) -> Result<RangeConfig, SpaceError> {
        RangeConfig::of(&config.params)
    }

    /// The record of a send: the datum envelope with the order 0 around the data. The kind has
    /// no send param, and the key is the payload itself.
    fn record(
        cfg: &RangeConfig,
        _params: &BTreeMap<String, Par>,
        data: &ListParWithRandom,
    ) -> Result<(ListParWithRandom, Option<i64>), SpaceError> {
        Ok((wrap_datum(0, data), cfg.key_of(data)))
    }

    fn record_key(
        record: &ListParWithRandom,
        cfg: &RangeConfig,
    ) -> Result<Option<i64>, SpaceError> {
        Ok(cfg.key_of(&unwrap_datum(record)?.datum))
    }

    fn record_ord(record: &ListParWithRandom) -> Result<i64, SpaceError> { Ok(datum_ord(record)?) }

    fn payload(record: &ListParWithRandom) -> Result<ListParWithRandom, SpaceError> {
        Ok(unwrap_datum(record)?.datum)
    }

    fn is_list_query(query: &QueryParams) -> bool {
        query.named.contains_key(K_KEY) || query.named.contains_key(RESULTS_KEY)
    }

    fn policy_query(
        cfg: &RangeConfig,
        policy: &WaiterPolicy,
    ) -> Result<Option<RangeQuery>, SpaceError> {
        match policy {
            WaiterPolicy::None => Ok(None),
            WaiterPolicy::Query(map) => RangeQuery::of(cfg, map).map(Some),
            WaiterPolicy::Level(_) => Err(SpaceError::Inconsistent(
                "a waiter of a range collection has a priority level",
            )),
        }
    }

    fn mode(query: &RangeQuery) -> Mode { query.mode }

    /// The eligible records of `query` in selection order (rule K2). The base order is the
    /// canonical order or the pick order, with the element in flight at the index after the
    /// stored records. A query with a point sorts by the distance, and its ties keep the base
    /// order. A query without a point keeps the base order.
    fn eligible<V: StoreView>(
        view: &mut V,
        cfg: &RangeConfig,
        query: &RangeQuery,
        channel: &Par,
        flight: Option<&Flight<'_, i64>>,
        order: EligibleOrder<'_>,
    ) -> Result<Vec<Eligible<u64>>, SpaceError> {
        let order = match (flight, order) {
            (None, EligibleOrder::Canonical) => view.canonical_data_order(channel)?,
            (None, EligibleOrder::Pick(source)) => view.pick_data_order(channel, source)?,
            (Some(flight), order) => {
                let extra = Datum {
                    a: flight.record.clone(),
                    persist: flight.persist,
                    source: flight.source.clone(),
                };
                match order {
                    EligibleOrder::Canonical => {
                        canonical_data_order_with(view.data_on(channel)?, &extra)
                    }
                    EligibleOrder::Pick(source) => {
                        view.pick_data_order_with(channel, &extra, source)?
                    }
                }
            }
        };
        let records = view.data_on(channel)?;
        let stored = records.len();
        let mut entries = Vec::<Eligible<u64>>::with_capacity(order.len());
        for index in order {
            let (index, key) = match (flight, index == stored) {
                (Some(flight), true) => (None, flight.key.copied()),
                _ => {
                    let record = records.get(index).ok_or(SpaceError::Inconsistent(
                        "an order index is outside the records",
                    ))?;
                    (Some(index), Self::record_key(&record.a, cfg)?)
                }
            };
            if let Some(rank) = query.admits(key) {
                entries.push(Eligible { index, rank });
            }
        }
        entries.sort_by_key(|entry| entry.rank);
        Ok(entries)
    }

    fn flight_eligibility(
        query: &RangeQuery,
        flight: &Flight<'_, i64>,
    ) -> Result<Option<Option<u64>>, SpaceError> {
        Ok(query.admits(flight.key.copied()))
    }

    /// A single-mode bind binds the payload of its record as the program sent it.
    fn single_data(
        _query: &RangeQuery,
        payload: &ListParWithRandom,
        _rank: Option<&u64>,
    ) -> Result<ListParWithRandom, SpaceError> {
        Ok(payload.clone())
    }

    /// The list of the first `min(k, n)` eligible records in canonical selection order, as one
    /// list value that `pattern` binds. An empty list and a list that the pattern refuses give
    /// `None`. A member is `None` at the place of the element in flight. Changed by decision 148:
    /// the shared `list_data` builds the list value, and the kind adds nothing to a value.
    fn list_selection<V: StoreView>(
        view: &mut V,
        cfg: &RangeConfig,
        query: &RangeQuery,
        k: Option<usize>,
        pattern: &BindPattern,
        channel: &Par,
        flight: Option<&Flight<'_, i64>>,
    ) -> Result<Option<ListFire>, SpaceError> {
        let entries = Self::eligible(view, cfg, query, channel, flight, EligibleOrder::Canonical)?;
        let length = k.map_or(entries.len(), |k| k.min(entries.len()));
        let records = view.data_on(channel)?;
        let mut members = Vec::<Option<(ParDatum, usize)>>::with_capacity(length);
        let mut payloads = Vec::<ListParWithRandom>::with_capacity(length);
        for entry in entries.iter().take(length) {
            match (entry.index, flight) {
                (Some(index), _) => {
                    let record = records
                        .get(index)
                        .ok_or(SpaceError::Inconsistent(
                            "a list index is outside the records",
                        ))?
                        .clone();
                    payloads.push(Self::payload(&record.a)?);
                    members.push(Some((record, index)));
                }
                (None, Some(flight)) => {
                    payloads.push(flight.payload.clone());
                    members.push(None);
                }
                (None, None) => {
                    return Err(SpaceError::Inconsistent(
                        "a list holds an element in flight, but none is in flight",
                    ))
                }
            }
        }
        match payloads.is_empty() {
            true => Ok(None),
            false => {
                let data = list_data(&payloads, |payload| payload, |_, value| Ok(value))?;
                Ok(view
                    .bind(pattern, &data)
                    .map(|matched| ListFire { matched, members }))
            }
        }
    }
}

// ─── The registry ──────────────────────────────────────────────────────────────────────────────

/// Added by decision 138 (proof kind): the agent of the family `hashmap:plugrange`.
static HASHMAP_PLUGRANGE: GenericSpace<HashMapOuter, PlugRange> =
    GenericSpace::new(HashMapOuter, PlugRange);

/// Added by decision 138 (proof kind): the factory channel of the family. `Family::channel`
/// derives its URN from the names of the store and the discipline, so the kind writes no URN.
const PLUGRANGE_FACTORY: SystemChannel = Family::channel::<HashMapOuter, PlugRange>(0x50);

/// Added by decision 138 (proof kind): the alias of the factory (`Family::aliased`).
const PLUGRANGE_ALIAS: &str = "rho:space:plugrange";

/// Added by decision 138 (proof kind): the channel of the plain process of the kind.
const RANGE_RANK: SystemChannel = SystemChannel {
    urn: "rho:plugrange:rank",
    op: 0x51,
    arity: 3,
};

/// Added by decision 138 (proof kind): the channel of the recorded process of the kind.
const RANGE_PUBLISHED: SystemChannel = SystemChannel {
    urn: "rho:plugrange:published",
    op: 0x52,
    arity: 1,
};

/// Added by decision 138 (proof kind): the calls of the handler of `rho:plugrange:rank`.
static RANK_CALLS: AtomicUsize = AtomicUsize::new(0);

/// Added by decision 138 (proof kind): the calls of the service of `rho:plugrange:published`.
static PUBLISHED_CALLS: AtomicUsize = AtomicUsize::new(0);

/// The count `count` as an integer par.
fn count_par(count: usize) -> Par { integer(i64::try_from(count).unwrap_or(i64::MAX)) }

/// Added by decision 138 (proof kind): the handler of `rho:plugrange:rank`, a plain process
/// (`KindHandler::Plain`). `rank!?(key, point)` replies the distance of `key` to `point`, the
/// rank of the window. It replies `Nil` for an argument that is no integer. The handler is
/// deterministic, so play and native replay both run it.
fn range_rank(
    _runtime: Arc<ReifiedRuntime>,
    args: Vec<Par>,
) -> Pin<Box<dyn Future<Output = Result<Vec<Par>, InterpreterError>> + Send>> {
    Box::pin(async move {
        RANK_CALLS.fetch_add(1, Ordering::SeqCst);
        let distance = match args.as_slice() {
            [key, point] => match (integer_of(key), integer_of(point)) {
                (Some(key), Some(point)) => {
                    integer(i64::try_from(key.abs_diff(point)).unwrap_or(i64::MAX))
                }
                _ => Par::default(),
            },
            _ => Par::default(),
        };
        Ok(vec![distance])
    })
}

/// Added by decision 138 (proof kind): the service of `rho:plugrange:published`, a recorded
/// process (`KindHandler::Recorded`). `published!?()` replies the number of published commits.
/// The number is a state of this process and not of the chain. So play records the reply, and
/// native replay delivers the record and never calls the service.
fn published_commits(
    _runtime: Arc<ReifiedRuntime>,
    args: Vec<Par>,
) -> Pin<Box<dyn Future<Output = Result<Vec<Par>, ServiceFailure>> + Send>> {
    Box::pin(async move {
        PUBLISHED_CALLS.fetch_add(1, Ordering::SeqCst);
        match args.as_slice() {
            [] => Ok(vec![count_par(PUBLISHED_COMMITS.load(Ordering::SeqCst))]),
            _ => Err(ServiceFailure::BadArgument),
        }
    })
}

/// Added by decision 138 (proof kind): the registration of the kind. It is the only link of the
/// kind to the shared code: one family with an alias, and two processes.
#[distributed_slice(SPACE_KINDS)]
static PLUGRANGE_KIND: SpaceKind = SpaceKind {
    families: &[Family::new(
        &HASHMAP_PLUGRANGE,
        PLUGRANGE_FACTORY,
        &[CEILING_PARAM, FLOOR_PARAM, PUBLISH_PARAM, UNIT_PARAM],
        &[CEILING_PARAM, FLOOR_PARAM, UNIT_PARAM],
    )
    .aliased(&[PLUGRANGE_ALIAS])],
    processes: &[
        SpaceProcess {
            channel: RANGE_RANK,
            handler: KindHandler::Plain(range_rank),
        },
        SpaceProcess {
            channel: RANGE_PUBLISHED,
            handler: KindHandler::Recorded(published_commits),
        },
    ],
    services: None,
};

/// The family of the proof kind, as the registry holds it.
fn range_family() -> &'static Family {
    PLUGRANGE_KIND
        .families
        .first()
        .expect("the proof kind registers one family")
}

// ─── The rows of the kind kit ──────────────────────────────────────────────────────────────────

/// Added by decision 138 (proof kind): the block parts of the kind. Block 1 leaves two records
/// on `a` and a parked query on `b`. Block 2 takes the record nearest to 2 and fires the parked
/// query. Block 3 joins `d` with the record of `a` nearest to 2.
const RANGE_BLOCKS: BlockParts = BlockParts {
    state: r#"a!(1) | a!(2) | for (@w <- b ~ (; lo=3, hi=9)) { out!(["fired", w]) }"#,
    touch: r#"for (@x <- a ~ (2)) { out!(["take", x]) | a!(x + 10) } | b!(3)"#,
    join: r#"for (@p <- d & @q <- a ~ (2)) { out!(["join", p, q]) } | d!(5)"#,
};

/// Added by decision 138 (proof kind): the row of the proof discipline for the kind kit, over a
/// space of the domain `0..=99`. Its part holds each query shape of one collection. The shapes
/// are a point, a peek, a range, a point with a range over a persistent record, and a list of
/// all records. Each bind of its join has a query of its own. Two takes leave one of the three
/// records of `a`, so the take of the warm and cold check finds a record in each interleaving.
const PLUGRANGE_DISCIPLINE: DisciplineProfile = DisciplineProfile {
    name: PlugRange::NAME,
    params: r#"ceiling=99, floor=0, unit="points""#,
    part: Part {
        source: r#"a!(3) | a!(5) | a!(8) | b!!(4) |
for (@x <- a ~ (5)) { out!(["take", x]) } |
for (@y <<- a) { out!(["peek", y]) } |
for (@z <- a ~ (; lo=0, hi=9)) { out!(["range", z]) } |
for (@w <- b ~ (4; lo=4, hi=4)) { out!(["persistent", w]) } |
for (@all <- b ~ (; results="all")) { out!(["all", all]) }"#,
        certain: &["take", "peek", "range", "persistent", "all"],
        optional: &[],
    },
    join: Part {
        source: r#"for (@p <- c ~ (5) & @q <- d ~ (; lo=0, hi=9)) { out!(["join", p, q]) } |
c!(5) | d!(6)"#,
        certain: &["join"],
        optional: &[],
    },
    again: r#"for (@x <- a) { out!(["again", x]) | a!(x + 10) }"#,
    state: RANGE_BLOCKS.state,
    touch: RANGE_BLOCKS.touch,
    blocks: RANGE_BLOCKS,
    values: ["4", "7"],
    query: " ~ (; lo=0, hi=9)",
    ordered: PlugRange::USES_COUNTER,
};

/// Added by decision 138 (proof kind): the built-in rows with the two discipline rows of this
/// binary. The store of both families is the built-in `hashmap` store, so no store row is new.
fn range_profiles() -> Profiles {
    Profiles::built_in().with(&[], &[&PLUGRANGE_DISCIPLINE, &NO_WINDOW_DISCIPLINE])
}

/// Added by decision 138 (proof kind): the kind kit over the family of the proof kind. The kind
/// gives one discipline row and gets each cross-cutting check with one line (`kind_kit::run`).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_proof_kind_passes_the_kind_kit() {
    let families: Vec<&'static Family> = PLUGRANGE_KIND.families.iter().collect();
    kind_kit::run(&range_profiles(), &families).await;
}

// ─── The seams of the declaration ──────────────────────────────────────────────────────────────

/// The constructor of the range spaces of the scenarios: the domain `0..=99` of points.
const RANGE_CTOR: &str = r#""default"; ceiling=99, floor=0, unit="points""#;

/// A session with one range space and its two names `a` and `b`.
async fn range_session() -> (Session, Space) {
    let mut session = Session::new().await;
    let space = session.setup(PLUGRANGE_FACTORY.urn, RANGE_CTOR).await;
    (session, space)
}

/// The integers of the list `par`, in list order.
fn integers(par: &Par) -> Vec<i64> {
    kind_kit::list(par)
        .expect("the value is one list")
        .iter()
        .map(|value| integer_of(value).expect("the list holds integers"))
        .collect()
}

/// The integers of the list `par`, in ascending order.
fn sorted_integers(par: &Par) -> Vec<i64> {
    let mut values = integers(par);
    values.sort_unstable();
    values
}

/// The keys of the records of the collection of `name`, in ascending order.
async fn stored_keys(session: &Session, space: &Space, name: &Par) -> Vec<i64> {
    let mut keys: Vec<i64> = session
        .records(space.space, name)
        .await
        .iter()
        .map(|(_, payload, _)| match payload.as_slice() {
            [value] => integer_of(value).expect("a record of the scenarios holds one integer"),
            other => panic!("a record of the scenarios holds one value: {other:?}"),
        })
        .collect();
    keys.sort_unstable();
    keys
}

/// Added by decision 138 (proof kind): the seams `Family::channel`, `Family::aliased` and
/// `Discipline::config_entries`. The factory URN derives from the names of the family. A space
/// that the alias creates has the family of the kind, and its `config` reply holds the derived
/// entry `domain`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_alias_creates_a_space_of_the_family_with_its_derived_config_entry() {
    assert_eq!(PLUGRANGE_FACTORY.urn, "rho:space:hashmap:plugrange");
    let family = range_family();
    assert_eq!(family.factory(), PLUGRANGE_FACTORY);
    assert_eq!(family.aliases(), [PLUGRANGE_ALIAS]);
    let mut session = Session::new().await;
    session.setup(PLUGRANGE_ALIAS, RANGE_CTOR).await;
    session
        .run(
            r#"for (space <<- @"rrs-handle") { for (@config <- space!?("config")) {
  @"rrs-range-config"!([config.get("outer"), config.get("inner"), config.get("domain")])
} }"#,
            "rrs-range-config",
        )
        .await;
    let reply = session.sole("rrs-range-config").await;
    let entries: Vec<&str> = kind_kit::list(&reply)
        .expect("the program sends one list")
        .iter()
        .map(|entry| kind_kit::string(entry).expect("each entry is a text"))
        .collect();
    assert_eq!(entries, ["hashmap", "plugrange", "0..=99 points"]);
}

/// Added by decision 138 (proof kind): the seams `Discipline::param_rule` and
/// `Discipline::check_creation`. A value that its param rule refuses fails with `InvalidParam`
/// of its key. A `floor` above the `ceiling` passes both param rules and fails the creation
/// rule. A missing required param fails with `MissingParam`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_param_rules_and_the_creation_rule_check_a_constructor() {
    let invalid = |key: &str| SpaceError::InvalidParam {
        key: key.to_string(),
    };
    let mut session = Session::new().await;
    let none = Injections::new();
    for (ctor, error) in [
        (
            r#""default"; ceiling=1, floor=5, unit="points""#,
            invalid(CEILING_PARAM),
        ),
        (
            r#""default"; ceiling="nine", floor=0, unit="points""#,
            invalid(CEILING_PARAM),
        ),
        (
            r#""default"; ceiling=9, floor=0, unit=7"#,
            invalid(UNIT_PARAM),
        ),
        (
            r#""default"; ceiling=9, floor=0, publish=1, unit="points""#,
            invalid(PUBLISH_PARAM),
        ),
        (
            r#""default"; ceiling=9, unit="points""#,
            SpaceError::MissingParam {
                key: FLOOR_PARAM.to_string(),
            },
        ),
    ] {
        let deploy = session
            .fail_with(
                &setup_source(PLUGRANGE_FACTORY.urn, ctor),
                &format!("rrs-range-ctor {ctor}"),
                &none,
                &[error.code()],
            )
            .await;
        assert_eq!(
            deploy.result.errors,
            [InterpreterError::from(error)],
            "{ctor}"
        );
    }
}

/// Added by decision 138 (proof kind): the seam `KindHandler::Plain`. The process replies the
/// rank of the window. The session certifies its deploy by native replay, so the handler runs
/// one time in play and one time in native replay.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_plain_process_runs_in_play_and_in_native_replay() {
    let mut session = Session::new().await;
    session
        .run(
            &format!(
                r#"new rank(`{urn}`) in {{ for (@distance <- rank!?(8, 5)) {{ @"rrs-range-rank"!(distance) }} }}"#,
                urn = RANGE_RANK.urn
            ),
            "rrs-range-rank",
        )
        .await;
    assert_eq!(session.sole("rrs-range-rank").await, integer(3));
    assert_eq!(RANK_CALLS.load(Ordering::SeqCst), 2);
}

// ─── Scenario 1: a single-mode query ───────────────────────────────────────────────────────────

/// The single-mode queries of scenario 1 over the records 3, 5 and 8 of `a`. A point takes the
/// nearest record, and a range takes the record inside it. A point with a range takes the
/// nearest record of the range. Each expected record is the only candidate of its rank, so no
/// random pick decides a result.
async fn check_single_queries(session: &mut Session, space: &Space, label: &str) {
    session
        .run(
            &with_space("a!(3) | a!(5) | a!(8)"),
            &format!("{label} sends"),
        )
        .await;
    for (query, shape, taken, left) in [
        ("(6)", "point", 5, vec![3, 8]),
        ("(; lo=7, hi=9)", "range", 8, vec![3]),
        ("(9; lo=0, hi=4)", "both", 3, Vec::new()),
    ] {
        let out = format!("{label}-{shape}");
        session
            .run(
                &with_space(&format!(r#"for (@x <- a ~ {query}) {{ @"{out}"!(x) }}"#)),
                &out,
            )
            .await;
        assert_eq!(session.sole(&out).await, integer(taken), "{out}");
        assert_eq!(stored_keys(session, space, &space.a).await, left, "{out}");
    }
}

/// Scenario 1, without a waiting join: a single-mode query selects by the steps of the window.
/// No collection of the space has a join, so the engine route alone brings the operations to the
/// join engine.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_single_query_takes_the_nearest_record_of_its_range() {
    let (mut session, space) = range_session().await;
    check_single_queries(&mut session, &space, "rrs-range-single").await;
}

/// Scenario 1, with a waiting join: a join over `a` and `b` waits during the queries, and its
/// patterns refuse the records of the queries. The queries select the same records. The join
/// still waits after them, and two later sends fire it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_single_query_selects_the_same_records_beside_a_waiting_join() {
    let (mut session, space) = range_session().await;
    session
        .run(
            &with_space(r#"for (@70 <- a & @71 <- b) { @"rrs-range-beside-join"!("join") }"#),
            "rrs-range-beside park",
        )
        .await;
    check_single_queries(&mut session, &space, "rrs-range-beside").await;
    assert!(session.values("rrs-range-beside-join").await.is_empty());
    session
        .run(&with_space("a!(70)"), "rrs-range-beside first")
        .await;
    assert_eq!(stored_keys(&session, &space, &space.a).await, [70]);
    session
        .run(&with_space("b!(71)"), "rrs-range-beside second")
        .await;
    assert_eq!(session.sole("rrs-range-beside-join").await, text("join"));
    assert!(stored_keys(&session, &space, &space.a).await.is_empty());
    assert!(stored_keys(&session, &space, &space.b).await.is_empty());
}

/// Scenario 1, a record without a key. A payload that is no integer of the domain has no key, so
/// `QueryWindow::record` gives `None` for it. The record is stored, and no query selects it,
/// in the store or in flight. A receive without a query still takes it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_query_selects_no_record_without_a_key() {
    let (mut session, space) = range_session().await;
    let data = data_channel(space.space, &space.a);
    session
        .run(&with_space(r#"a!("text")"#), "rrs-range-keyless stored")
        .await;
    session
        .run(
            &with_space(r#"for (@x <- a ~ (; lo=0, hi=99)) { @"rrs-range-keyless-query"!(x) }"#),
            "rrs-range-keyless query",
        )
        .await;
    assert!(session.values("rrs-range-keyless-query").await.is_empty());
    assert_eq!(session.waiters(&data).await.len(), 1);
    session
        .run(&with_space("a!(500)"), "rrs-range-keyless flight")
        .await;
    assert!(session.values("rrs-range-keyless-query").await.is_empty());
    assert_eq!(session.records(space.space, &space.a).await.len(), 2);
    session
        .run(&with_space("a!(7)"), "rrs-range-keyless key")
        .await;
    assert_eq!(session.sole("rrs-range-keyless-query").await, integer(7));
    assert_eq!(session.records(space.space, &space.a).await.len(), 2);
    session
        .run(
            &with_space(r#"for (@x <- a) { @"rrs-range-keyless-plain"!(x) }"#),
            "rrs-range-keyless plain",
        )
        .await;
    let taken = session.sole("rrs-range-keyless-plain").await;
    assert!(
        taken == text("text") || taken == integer(500),
        "a receive without a query takes a record without a key: {taken:?}"
    );
    assert_eq!(session.records(space.space, &space.a).await.len(), 1);
}

/// Scenario 1, the value check of a query. Changed by decision 148: the engine reads the values
/// of each query before a waiter parks (`QueryWindow::policy_query`). So a point or a bound that
/// is no integer fails with `InvalidParam` of its key, also in a bind of a join. The kind checks
/// the count of the points (`Discipline::check_values`), so two points fail with
/// `PositionalParamsUnsupported`. The failed deploy parks no waiter.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_query_with_a_refused_value_fails_before_any_staging() {
    let (mut session, space) = range_session().await;
    let invalid = |key: &str| SpaceError::InvalidParam {
        key: key.to_string(),
    };
    let none = Injections::new();
    for (receive, shape, error) in [
        (
            r#"for (@x <- a ~ ("near")) { Nil }"#,
            "point",
            invalid(POSITIONAL_QUERY_KEY),
        ),
        (
            r#"for (@x <- a ~ (; lo="low")) { Nil }"#,
            "bound",
            invalid(LO_KEY),
        ),
        (
            "for (@x <- a ~ (1, 2;)) { Nil }",
            "points",
            SpaceError::PositionalParamsUnsupported,
        ),
        (
            r#"for (@x <- a ~ (; hi="high") & @y <- b) { Nil }"#,
            "join bind",
            invalid(HI_KEY),
        ),
    ] {
        let deploy = session
            .fail_with(
                &with_space(receive),
                &format!("rrs-range-refused {shape}"),
                &none,
                &[error.code()],
            )
            .await;
        assert_eq!(
            deploy.result.errors,
            [InterpreterError::from(error)],
            "{shape}"
        );
        for name in [&space.a, &space.b] {
            let data = data_channel(space.space, name);
            assert!(session.waiters(&data).await.is_empty(), "{shape}");
        }
    }
}

/// Added by decision 148: scenario 1, a refused query value in a bind of a join. The engine reads
/// the query of each bind of a join before the waiter parks (`QueryWindow::policy_query`). A bad
/// bound fails the deploy with `InvalidParam` of its key, in the first bind and in the second
/// bind. The two binds are the two positions of the group. No waiter parks, and no collection of
/// the join holds a join group. A send on `a` and a send on `b` then succeed, and each one
/// stores its record.
///
/// Without this read, the search reads the query of a position only when the search reaches that
/// position. So a join with a bad query can park, and each later send on its collections then
/// fails.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_join_with_a_refused_query_value_parks_no_waiter() {
    let (mut session, space) = range_session().await;
    let invalid = |key: &str| SpaceError::InvalidParam {
        key: key.to_string(),
    };
    let none = Injections::new();
    for (receive, shape, error) in [
        (
            r#"for (@x <- a ~ (; hi="high") & @y <- b) { Nil }"#,
            "first bind",
            invalid(HI_KEY),
        ),
        (
            r#"for (@x <- a & @y <- b ~ (; lo="low")) { Nil }"#,
            "second bind",
            invalid(LO_KEY),
        ),
    ] {
        let deploy = session
            .fail_with(
                &with_space(receive),
                &format!("rrs-range-join-refused {shape}"),
                &none,
                &[error.code()],
            )
            .await;
        assert_eq!(
            deploy.result.errors,
            [InterpreterError::from(error)],
            "{shape}"
        );
        for name in [&space.a, &space.b] {
            let data = data_channel(space.space, name);
            assert!(session.waiters(&data).await.is_empty(), "{shape}");
            assert!(
                session.play.get_joins(data).await.is_empty(),
                "{shape}: no join group holds the collection"
            );
        }
    }
    session
        .run(&with_space("a!(4)"), "rrs-range-join-refused send a")
        .await;
    assert_eq!(stored_keys(&session, &space, &space.a).await, [4]);
    session
        .run(&with_space("b!(6)"), "rrs-range-join-refused send b")
        .await;
    assert_eq!(stored_keys(&session, &space, &space.a).await, [4]);
    assert_eq!(stored_keys(&session, &space, &space.b).await, [6]);
}

// ─── Scenario 2: a list-mode query ─────────────────────────────────────────────────────────────

/// Scenario 2: a list-mode query binds one list and retires its members through the shared list
/// guards. A list of two takes the two nearest records in rank order, in two COMMs over the data
/// channel. The bind takes the first member, and one retire takes the other member. A list of
/// all records empties the collection. A parked list waiter fires with the element in flight.
/// A persistent member stays in its collection.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_list_query_retires_its_members() {
    let (mut session, space) = range_session().await;
    let data = data_channel(space.space, &space.a);
    session
        .run(
            &with_space("a!(1) | a!(4) | a!(7) | a!(9)"),
            "rrs-range-list sends",
        )
        .await;
    let nearest = session
        .run(
            &with_space(r#"for (@list <- a ~ (5; k=2)) { @"rrs-range-list-nearest"!(list) }"#),
            "rrs-range-list nearest",
        )
        .await;
    assert_eq!(
        integers(&session.sole("rrs-range-list-nearest").await),
        [4, 7],
        "the distances 1 and 2 come first, in rank order"
    );
    assert_eq!(stored_keys(&session, &space, &space.a).await, [1, 9]);
    assert_eq!(comms_on(&nearest.log, &data), 2);
    session
        .run(
            &with_space(r#"for (@list <- a ~ (; results="all")) { @"rrs-range-list-all"!(list) }"#),
            "rrs-range-list all",
        )
        .await;
    assert_eq!(
        sorted_integers(&session.sole("rrs-range-list-all").await),
        [1, 9]
    );
    assert!(stored_keys(&session, &space, &space.a).await.is_empty());
    session
        .run(
            &with_space(
                r#"for (@list <- a ~ (; lo=2, hi=3, k=2)) { @"rrs-range-list-late"!(list) }"#,
            ),
            "rrs-range-list park",
        )
        .await;
    session
        .run(&with_space("a!(7)"), "rrs-range-list outside")
        .await;
    assert!(session.values("rrs-range-list-late").await.is_empty());
    session
        .run(&with_space("a!(2)"), "rrs-range-list inside")
        .await;
    assert_eq!(integers(&session.sole("rrs-range-list-late").await), [2]);
    assert_eq!(stored_keys(&session, &space, &space.a).await, [7]);
    session
        .run(&with_space("b!!(4) | b!(6)"), "rrs-range-list persistent")
        .await;
    session
        .run(
            &with_space(
                r#"for (@list <- b ~ (; results="all")) { @"rrs-range-list-both"!(list) }"#,
            ),
            "rrs-range-list both",
        )
        .await;
    assert_eq!(
        sorted_integers(&session.sole("rrs-range-list-both").await),
        [4, 6]
    );
    let left = session.records(space.space, &space.b).await;
    assert_eq!(
        left.iter()
            .map(|(_, payload, persistent)| (payload.as_slice(), *persistent))
            .collect::<Vec<_>>(),
        [([integer(4)].as_slice(), true)],
        "the retire leaves the persistent member"
    );
}

/// Scenario 2, a list that a later send completes. The built-in window has this case as
/// `space_vectordb_ce1_list_waiter_fires_with_the_incoming_datum`. The pattern wants a list of
/// two, so `list_selection` gives no fire for a list of one. The waiter parks, and the first
/// send is stored. The second send completes the list. The waiter fires with the element in
/// flight, and the retire takes the stored member.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_send_that_completes_the_list_fires_a_parked_list_query() {
    let (mut session, space) = range_session().await;
    let data = data_channel(space.space, &space.a);
    session
        .run(
            &with_space(r#"for (@[x, y] <- a ~ (5; k=2)) { @"rrs-range-pair"!([x, y]) }"#),
            "rrs-range-pair park",
        )
        .await;
    session
        .run(&with_space("a!(4)"), "rrs-range-pair first")
        .await;
    assert!(session.values("rrs-range-pair").await.is_empty());
    assert_eq!(stored_keys(&session, &space, &space.a).await, [4]);
    assert_eq!(session.waiters(&data).await.len(), 1);
    session
        .run(&with_space("a!(7)"), "rrs-range-pair second")
        .await;
    assert_eq!(integers(&session.sole("rrs-range-pair").await), [4, 7]);
    assert!(stored_keys(&session, &space, &space.a).await.is_empty());
    assert!(session.waiters(&data).await.is_empty());
}

/// Scenario 2, a list that a take changes. The built-in window has this case as
/// `space_vectordb_ce2_removal_cascade_fires_the_list_waiter`. The waiter wants the list `[7]`.
/// Its list of one record is `[4]`, so it parks. A point query then takes the record 4. The
/// list of the waiter is now `[7]`, and the engine fires the waiter in the same deploy.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_take_that_changes_the_list_fires_a_parked_list_query() {
    let (mut session, space) = range_session().await;
    let data = data_channel(space.space, &space.a);
    session
        .run(&with_space("a!(4) | a!(7)"), "rrs-range-cascade sends")
        .await;
    session
        .run(
            &with_space(r#"for (@[7] <- a ~ (5; k=1)) { @"rrs-range-cascade"!("fired") }"#),
            "rrs-range-cascade park",
        )
        .await;
    assert!(session.values("rrs-range-cascade").await.is_empty());
    assert_eq!(stored_keys(&session, &space, &space.a).await, [4, 7]);
    assert_eq!(session.waiters(&data).await.len(), 1);
    session
        .run(
            &with_space(r#"for (@x <- a ~ (4)) { @"rrs-range-cascade-take"!(x) }"#),
            "rrs-range-cascade take",
        )
        .await;
    assert_eq!(session.sole("rrs-range-cascade-take").await, integer(4));
    assert_eq!(session.sole("rrs-range-cascade").await, text("fired"));
    assert!(stored_keys(&session, &space, &space.a).await.is_empty());
    assert!(session.waiters(&data).await.is_empty());
}

// ─── Scenario 3: a parked query ────────────────────────────────────────────────────────────────

/// Scenario 3: a query without an eligible record parks, and its waiter keeps the policy of
/// `policy_of_query`. A send outside the range is stored, and the waiter stays. A send inside
/// the range fires the waiter through the flight steps, and its record is never stored.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_parked_query_keeps_its_policy_and_a_later_send_fires_it() {
    let (mut session, space) = range_session().await;
    let data = data_channel(space.space, &space.a);
    session
        .run(
            &with_space(r#"for (@x <- a ~ (5; lo=4, hi=6)) { @"rrs-range-parked"!(x) }"#),
            "rrs-range-parked receive",
        )
        .await;
    let waiters = session.waiters(&data).await;
    let [waiter] = waiters.as_slice() else {
        panic!("the query parks one waiter: {}", waiters.len());
    };
    let (_, policy) = continuation_policy_slots(&waiter.continuation)
        .expect("a parked waiter of the window holds its policy");
    assert_eq!(
        policy,
        WaiterPolicy::Query(Box::new(BTreeMap::from([
            (HI_KEY.to_string(), integer(6)),
            (LO_KEY.to_string(), integer(4)),
            (POSITIONAL_QUERY_KEY.to_string(), integer(5)),
        ])))
    );
    session
        .run(&with_space("a!(9)"), "rrs-range-parked outside")
        .await;
    assert!(session.values("rrs-range-parked").await.is_empty());
    assert_eq!(stored_keys(&session, &space, &space.a).await, [9]);
    assert_eq!(session.waiters(&data).await.len(), 1);
    session
        .run(&with_space("a!(4)"), "rrs-range-parked inside")
        .await;
    assert_eq!(session.sole("rrs-range-parked").await, integer(4));
    assert_eq!(stored_keys(&session, &space, &space.a).await, [9]);
    assert!(session.waiters(&data).await.is_empty());
}

// ─── Scenario 4: joins ─────────────────────────────────────────────────────────────────────────

/// Scenario 4: a join with one query bind. Its bind on `a` takes the record nearest to its
/// point, and its bind on `b` takes the record of `b`. A second join parks, because no record
/// of `a` lies in the range of its bind. A later send inside the range fires it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_join_takes_one_query_bind() {
    let (mut session, space) = range_session().await;
    session
        .run(&with_space("a!(2) | a!(7) | b!(1)"), "rrs-range-join sends")
        .await;
    session
        .run(
            &with_space(r#"for (@p <- a ~ (6) & @q <- b) { @"rrs-range-join-stored"!([p, q]) }"#),
            "rrs-range-join stored",
        )
        .await;
    assert_eq!(integers(&session.sole("rrs-range-join-stored").await), [
        7, 1
    ]);
    assert_eq!(stored_keys(&session, &space, &space.a).await, [2]);
    assert!(stored_keys(&session, &space, &space.b).await.is_empty());
    session
        .run(
            &with_space(
                r#"for (@p <- a ~ (; lo=40, hi=50) & @q <- b) { @"rrs-range-join-parked"!([p, q]) }"#,
            ),
            "rrs-range-join park",
        )
        .await;
    session
        .run(&with_space("b!(3)"), "rrs-range-join plain side")
        .await;
    assert!(session.values("rrs-range-join-parked").await.is_empty());
    session
        .run(&with_space("a!(45)"), "rrs-range-join query side")
        .await;
    assert_eq!(integers(&session.sole("rrs-range-join-parked").await), [
        45, 3
    ]);
    assert_eq!(stored_keys(&session, &space, &space.a).await, [2]);
    assert!(stored_keys(&session, &space, &space.b).await.is_empty());
}

/// Scenario 4: a list bind in a join is refused with `ListModeInJoin`, for a list of `k` records
/// and for a list of all records. The engine asks the window with `QueryWindow::is_list_query`
/// in the checks of the join. The failed deploy parks no waiter on a collection of the join.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_list_bind_in_a_join_is_refused() {
    let (mut session, space) = range_session().await;
    let none = Injections::new();
    for (query, shape) in [("(5; k=2)", "k"), (r#"(; results="all")"#, "results")] {
        let deploy = session
            .fail_with(
                &with_space(&format!("for (@p <- a ~ {query} & @q <- b) {{ Nil }}")),
                &format!("rrs-range-join-list {shape}"),
                &none,
                &["ListModeInJoin"],
            )
            .await;
        assert_eq!(
            deploy.result.errors,
            [InterpreterError::from(SpaceError::ListModeInJoin)],
            "{shape}"
        );
        for name in [&space.a, &space.b] {
            let data = data_channel(space.space, name);
            assert!(session.waiters(&data).await.is_empty(), "{shape}");
        }
    }
}

/// Scenario 4: the join of block 3 of the row (`blocks.join`) over the state of block 1. Block 1
/// creates a space, stores the records 1 and 2 on `a`, and takes its checkpoint. The join then
/// binds `d` and the record of `a` nearest to 2, from the stored state. Each block certifies
/// through native replay.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_block_join_binds_a_query_over_the_stored_state() {
    let profile = range_profiles()
        .of(range_family())
        .expect("the proof family has a profile");
    let family = BlockFamily::of(&profile);
    let mut chain = NativeChain::new().await;
    let creation = space_program(
        &family.urn,
        &family.ctor,
        &format!(
            r#"@"{stash}"!(*space, *a, *b, *c, *d) | {state}"#,
            stash = blocks::stash(&family),
            state = family.state
        ),
    );
    kind_kit::play_clean(&mut chain, &creation, "rrs-range-block-1").await;
    kind_kit::play_clean(
        &mut chain,
        &blocks::with_stash(&family, &family.join),
        "rrs-range-block-3",
    )
    .await;
    let deliveries = chain.values(&blocks::deliveries(&family.label)).await;
    let [delivery] = deliveries.as_slice() else {
        panic!("block 3 delivers one value: {deliveries:?}");
    };
    let [value] = delivery.as_slice() else {
        panic!("the delivery of block 3 holds one value: {delivery:?}");
    };
    let (label, bound) = kind_kit::list(value)
        .and_then(|list| list.split_first())
        .expect("the delivery of block 3 is a list with a label");
    assert_eq!(kind_kit::string(label), Some("join"));
    assert_eq!(bound, [integer(5), integer(2)]);
}

// ─── Scenario 5: play against native replay ────────────────────────────────────────────────────

/// The program of scenario 5, over the names of `space_program`. It holds a point, a list, a
/// parked query that a later send fires, and a join with one query bind. Each label is delivered
/// in each interleaving.
const REPLAY_SHAPES: &str = r#"a!(3) | a!(5) | a!(8) |
for (@x <- a ~ (6)) { out!(["single", x]) } |
for (@list <- a ~ (; lo=0, hi=9, k=2)) { out!(["list", list]) } |
for (@w <- b ~ (; lo=20, hi=29)) { out!(["parked", w]) } | b!(11) | b!(25) |
for (@p <- c ~ (40) & @q <- d) { out!(["join", p, q]) } | c!(41) | d!(1)"#;

/// The least number of space COMMs of a play of [`REPLAY_SHAPES`]: the point, the first member
/// of the list, the parked query and the join. A list of two members adds the COMM of its retire.
const REPLAY_SPACE_COMMS: usize = 4;

/// The operations of a play, as the number of operations for each kind and hash. The kind is
/// true for a produce and false for a consume.
type OperationCounts = BTreeMap<(bool, Vec<u8>), usize>;

/// The produces and the consumes of the event log `log`, with the number of its COMMs.
fn logged_operations(log: &[Event]) -> (OperationCounts, usize) {
    let mut operations = OperationCounts::new();
    let mut comms = 0;
    for event in log {
        match event {
            Event::IoEvent(IOEvent::Produce(produce)) => {
                *operations.entry((true, produce.hash.bytes())).or_insert(0) += 1;
            }
            Event::IoEvent(IOEvent::Consume(consume)) => {
                *operations.entry((false, consume.hash.bytes())).or_insert(0) += 1;
            }
            Event::Comm(_) => comms += 1,
        }
    }
    (operations, comms)
}

/// The operations of the journal rows `journal`, with the number of its COMM records.
fn journal_operations(journal: &[NativeOperationRecord]) -> (OperationCounts, usize) {
    let mut operations = OperationCounts::new();
    for row in journal {
        let key = match &row.source {
            NativeOperationSource::Produce(produce) => (true, produce.hash.to_vec()),
            NativeOperationSource::Consume(consume) => (false, consume.hash.to_vec()),
        };
        *operations.entry(key).or_insert(0) += 1;
    }
    let comms = journal.iter().filter(|row| row.comm.is_some()).count();
    (operations, comms)
}

/// Scenario 5: native play against native replay. The program holds each query shape of the
/// kind. The journal of play holds one row for each produce and each consume of its log, and one
/// COMM record for each COMM. Native replay runs the program again over these rows. Each of its
/// operations must meet its row, so a window step that differs in replay fails the replay.
/// Replay consumes each row, and it gives the errors, the phlo, the byte observation rows and
/// the post-state root of play. So play and native replay give equal rows.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn play_and_native_replay_give_equal_rows() {
    let label = "rrs-range-replay";
    let term = space_program(PLUGRANGE_FACTORY.urn, RANGE_CTOR, REPLAY_SHAPES);
    let played = native_play(&term, AMPLE_LIMIT).await;
    assert!(
        played.result.errors.is_empty(),
        "{label}: native play fails: {:?}",
        played.result.errors
    );
    assert_eq!(kind_kit::labels(&played), [
        "join", "list", "parked", "single"
    ]);
    let journal = kind_kit::journal(&played);
    assert_eq!(
        journal_operations(journal),
        logged_operations(&played.log),
        "{label}: one journal row for each operation of the log, and one record for each COMM"
    );
    let space_comms = journal
        .iter()
        .filter(|row| is_space_row(row) && row.comm.is_some())
        .count();
    assert!(
        space_comms >= REPLAY_SPACE_COMMS,
        "{label}: each query shape fires in the space: {space_comms} space COMMs"
    );
    let certification = certify(&played, &term, AMPLE_LIMIT).await;
    assert_reproduces(label, &played, &certification);
}

// ─── Scenario 6: the commit capture ────────────────────────────────────────────────────────────

/// The constructor of the space of scenario 6: a range space with a commit capture.
const PUBLISHING_CTOR: &str = r#""default"; ceiling=99, floor=0, publish=true, unit="points""#;

/// The collection operations of the program of scenario 6: two sends and two receives. Each one
/// is one transaction and one commit.
const PUBLISHING_COMMITS: usize = 4;

/// The one delivery `[label, …]` of `played`: the values after its label.
fn delivery(played: &Played, label: &str) -> Vec<Par> {
    let found: Vec<Vec<Par>> = played
        .out
        .iter()
        .filter_map(|pars| {
            let [value] = pars.as_slice() else {
                return None;
            };
            let (head, rest) = kind_kit::list(value)?.split_first()?;
            (kind_kit::string(head)? == label).then(|| rest.to_vec())
        })
        .collect();
    match <[Vec<Par>; 1]>::try_from(found) {
        Ok([values]) => values,
        Err(found) => panic!("{label}: {} deliveries", found.len()),
    }
}

/// Scenario 6: one publish for each commit in play, and none in native replay. Each operation of
/// a program runs through `ReifiedRuntime::run_op`, which publishes the effect of a commit only
/// in play. The program makes its four collection operations and then reads the count of the
/// publishes through the recorded process.
///
/// The program runs first on a space without a capture. No commit of that space derives an
/// effect, so nothing is published. It runs then on a space with a capture. Play derives one
/// effect for each commit and publishes each one. Native replay commits the same transactions
/// and derives their effects again, but it publishes none. It delivers the recorded count and
/// never calls the service. This test alone creates a space with a capture and calls the
/// recorded process, so no other test changes the counts.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_commit_publishes_once_in_play_and_never_in_native_replay() {
    let label = "rrs-range-publish";
    let body = format!(
        r#"new published(`{urn}`) in {{
  a!(1) | for (@x <- a ~ (1)) {{
    a!(2) | for (@y <- a ~ (2)) {{
      for (@count <- published!?()) {{ out!(["published", count, x + y]) }}
    }}
  }}
}}"#,
        urn = RANGE_PUBLISHED.urn
    );
    let counts = || {
        (
            DERIVED_EFFECTS.load(Ordering::SeqCst),
            PUBLISHED_COMMITS.load(Ordering::SeqCst),
            PUBLISHED_CALLS.load(Ordering::SeqCst),
        )
    };
    let quiet_term = space_program(PLUGRANGE_FACTORY.urn, RANGE_CTOR, &body);
    let quiet = native_play(&quiet_term, AMPLE_LIMIT).await;
    assert!(
        quiet.result.errors.is_empty(),
        "{label}: the play without a capture fails: {:?}",
        quiet.result.errors
    );
    assert_eq!(delivery(&quiet, "published"), [count_par(0), integer(3)]);
    assert_eq!(
        counts(),
        (0, 0, 1),
        "{label}: a space without a capture derives no effect and publishes nothing"
    );
    let term = space_program(PLUGRANGE_FACTORY.urn, PUBLISHING_CTOR, &body);
    let played = native_play(&term, AMPLE_LIMIT).await;
    assert!(
        played.result.errors.is_empty(),
        "{label}: native play fails: {:?}",
        played.result.errors
    );
    assert_eq!(
        counts(),
        (PUBLISHING_COMMITS, PUBLISHING_COMMITS, 2),
        "{label}: play derives and publishes one effect for each commit"
    );
    assert_eq!(delivery(&played, "published"), [
        count_par(PUBLISHING_COMMITS),
        integer(3)
    ]);
    let certification = certify(&played, &term, AMPLE_LIMIT).await;
    assert_reproduces(label, &played, &certification);
    assert_eq!(
        counts(),
        (2 * PUBLISHING_COMMITS, PUBLISHING_COMMITS, 2),
        "{label}: native replay derives each effect again, publishes none and calls no service"
    );
}

// ─── Scenario 7: a window that fails closed ────────────────────────────────────────────────────

/// Added by decision 138 (proof kind): the discipline of scenario 7. It names the query window
/// (`JoinWindow::Query`) and gives none of its steps (`NoQueryWindow`).
#[derive(Clone, Copy, Debug, Default)]
struct PlugNoWindow;

impl Discipline for PlugNoWindow {
    const NAME: &'static str = "plugnowindow";
    const USES_COUNTER: bool = false;
    const SEND_PARAMS: &'static [&'static str] = &[];
    const JOIN_WINDOW: JoinWindow = JoinWindow::Query;
    /// Added by decision 138: the window without steps. Each step fails closed.
    type Window = NoQueryWindow;
    /// Added by decision 142 (engine route): each operation runs in the join engine, so each
    /// operation meets the window.
    const ENGINE_ROUTE: bool = true;

    /// Fails closed, as the head functions of `PlugRange` do.
    fn head<T: Serialize>(
        &self,
        _side: Side,
        _entries: &[Ordered<'_, T>],
    ) -> Result<Option<usize>, SpaceError> {
        Err(SpaceError::Inconsistent(NO_HEAD_ORDER))
    }

    fn reaches_head(&self, _side: Side, _queued: usize) -> bool { true }

    fn precedes(&self, _side: Side, _ord: i64, _head: i64) -> Result<bool, SpaceError> {
        Err(SpaceError::Inconsistent(NO_HEAD_ORDER))
    }
}

/// Added by decision 138 (proof kind): the agent of the family `hashmap:plugnowindow`.
static HASHMAP_PLUGNOWINDOW: GenericSpace<HashMapOuter, PlugNoWindow> =
    GenericSpace::new(HashMapOuter, PlugNoWindow);

/// Added by decision 138 (proof kind): the factory channel of the family of scenario 7.
const NO_WINDOW_FACTORY: SystemChannel = Family::channel::<HashMapOuter, PlugNoWindow>(0x53);

/// Added by decision 138 (proof kind): the registration of the family of scenario 7. It is a
/// kind of its own, so the families of the proof kind are the families of `PLUGRANGE_KIND`.
#[distributed_slice(SPACE_KINDS)]
static NO_WINDOW_KIND: SpaceKind = SpaceKind {
    families: &[Family::new(
        &HASHMAP_PLUGNOWINDOW,
        NO_WINDOW_FACTORY,
        &[],
        &[],
    )],
    processes: &[],
    services: None,
};

/// Added by decision 138 (proof kind): the row of the discipline of scenario 7. It exists only
/// for `kind_kit::check_registry`, which wants a profile for each registered family. No check
/// plays its texts, because each operation of the family fails closed. So the kit run takes the
/// family of `PlugRange` alone.
const NO_WINDOW_DISCIPLINE: DisciplineProfile = DisciplineProfile {
    name: PlugNoWindow::NAME,
    params: "",
    ..PLUGRANGE_DISCIPLINE
};

/// Scenario 7: a discipline with `JoinWindow::Query` and `NoQueryWindow` fails closed. Its space
/// is created, and its names are drawn. Each collection operation then takes the engine route.
/// The first step of the engine is `Engine::new`, which reads the config of the window with
/// `QueryWindow::config` before it stages the operation. `NoQueryWindow::config` fails there
/// with `NO_QUERY_WINDOW`. So a send, a receive and a join each abort their deploy with that
/// error, which is the platform failure `Inconsistent`. No record is stored, and no waiter parks.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_query_window_without_steps_fails_closed() {
    let mut session = Session::new().await;
    let space = session.setup(NO_WINDOW_FACTORY.urn, r#""default""#).await;
    let none = Injections::new();
    for (body, shape) in [
        ("a!(1)", "send"),
        ("for (@x <- a) { Nil }", "receive"),
        ("for (@x <- a & @y <- b) { Nil }", "join"),
    ] {
        let deploy = session
            .fail_with(
                &with_space(body),
                &format!("rrs-range-no-window {shape}"),
                &none,
                &["Inconsistent"],
            )
            .await;
        assert_eq!(
            deploy.result.errors,
            [InterpreterError::from(SpaceError::Inconsistent(
                NO_QUERY_WINDOW
            ))],
            "{shape}"
        );
        for name in [&space.a, &space.b] {
            let data = data_channel(space.space, name);
            assert!(session.data(&data).await.is_empty(), "{shape}");
            assert!(session.waiters(&data).await.is_empty(), "{shape}");
        }
    }
}

// ─── The fail-closed rules of a kind process ───────────────────────────────────────────────────

// Added by decision 152 (fail-closed tests): the names that only the two tests below use. The
// tests stand at the end of the file, and so do their imports.
use models::rust::utils::new_gbool_par;
use rholang::rust::interpreter::reified::errors::ReifiedReduceError;
use rholang::rust::interpreter::reified::system_channels::check_persistent_send;
use support::native::OUT;
use support::session::events_touching;

/// Added by decision 152 (fail-closed tests): a persistent send to the plain process of the kind
/// aborts its deploy with `PersistentOpCall` (rule KH-2). `check_persistent_send` refuses the
/// send before its produce. So the log of the deploy holds no event on the op channel, and the
/// op channel holds no datum after the deploy. The handler never runs, and the test reads no
/// call counter. The control is the linear call of the test
/// `the_plain_process_runs_in_play_and_in_native_replay`, which gets its reply.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_persistent_send_to_the_plain_process_aborts_the_deploy() {
    let mut session = Session::new().await;
    let deploy = session
        .fail_with(
            &format!(
                r#"new rank(`{urn}`), ret in {{ rank!!(*ret, 8, 5) }}"#,
                urn = RANGE_RANK.urn
            ),
            "rrs-range-rank persistent",
            &Injections::new(),
            &["PersistentOpCall"],
        )
        .await;
    assert_eq!(deploy.result.errors, [InterpreterError::from(
        ReifiedReduceError::PersistentOpCall
    )]);
    let op_channel = RANGE_RANK.channel();
    assert_eq!(
        check_persistent_send(&op_channel, true),
        Err(ReifiedReduceError::PersistentOpCall)
    );
    assert_eq!(
        events_touching(&deploy.log, &op_channel),
        0,
        "the refused send logs no event on the op channel"
    );
    assert!(
        session.data(&op_channel).await.is_empty(),
        "the op channel holds no datum after the deploy"
    );
}

/// Added by decision 152 (fail-closed tests): the channel of a recorded process that only the
/// test `a_recorded_process_replies_and_replays_a_failure` calls. Its arity is 2: the reply name
/// and one value.
const FAIL_CHECK: SystemChannel = SystemChannel {
    urn: "rho:plugfail:check",
    op: 0x54,
    arity: 2,
};

/// Added by decision 152 (fail-closed tests): the calls of the service of `rho:plugfail:check`.
static FAIL_CHECK_CALLS: AtomicUsize = AtomicUsize::new(0);

/// Added by decision 152 (fail-closed tests): the service of `rho:plugfail:check`, a recorded
/// process (`KindHandler::Recorded`). It counts each call. `check!?(1)` replies `1`. `check!?(3)`
/// fails with `ServiceFailure::Failed`. A call with another argument, as `check!?(2)`, fails with
/// `ServiceFailure::BadArgument`.
fn fail_check(
    _runtime: Arc<ReifiedRuntime>,
    args: Vec<Par>,
) -> Pin<Box<dyn Future<Output = Result<Vec<Par>, ServiceFailure>> + Send>> {
    Box::pin(async move {
        FAIL_CHECK_CALLS.fetch_add(1, Ordering::SeqCst);
        match args.as_slice() {
            [value] => match integer_of(value) {
                Some(1) => Ok(vec![value.clone()]),
                Some(3) => Err(ServiceFailure::Failed),
                Some(_) | None => Err(ServiceFailure::BadArgument),
            },
            _ => Err(ServiceFailure::BadArgument),
        }
    })
}

/// Added by decision 152 (fail-closed tests): the registration of the recorded process
/// `rho:plugfail:check`. It is a kind of its own with no family and no installer. So it needs no
/// profile, and the kit runs do not change.
#[distributed_slice(SPACE_KINDS)]
static FAIL_CHECK_KIND: SpaceKind = SpaceKind {
    families: &[],
    processes: &[SpaceProcess {
        channel: FAIL_CHECK,
        handler: KindHandler::Recorded(fail_check),
    }],
    services: None,
};

/// Added by decision 152 (fail-closed tests): a recorded process replies and replays a failure
/// (rule KH-3). One deploy calls `rho:plugfail:check` three times in native play. The call with
/// the value 1 is the control, and it gets the reply `1`. The call with the value 2 gets the
/// failure reply of `ServiceFailure::BadArgument`. The call with the value 3 gets the failure
/// reply of `ServiceFailure::Failed`. A failure reply is the list `[false, code, message]`, and
/// its message holds the URN of the process and a fixed text.
///
/// Play calls the service one time for each call, so the counter is 3. Native replay reproduces
/// the play, so it delivers each record, the two failure replies included. It never calls the
/// service, so the counter stays 3. Only this test calls the process, so no other test moves the
/// counter.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_recorded_process_replies_and_replays_a_failure() {
    let label = "rrs-fail-check";
    let term = format!(
        r#"new check(`{urn}`) in {{
  for (@reply <- check!?(1)) {{ @"{out}"!(["replied", reply]) }} |
  for (@reply <- check!?(2)) {{ @"{out}"!(["refused", reply]) }} |
  for (@reply <- check!?(3)) {{ @"{out}"!(["failed", reply]) }}
}}"#,
        urn = FAIL_CHECK.urn,
        out = OUT
    );
    let played = native_play(&term, AMPLE_LIMIT).await;
    assert!(
        played.result.errors.is_empty(),
        "{label}: native play fails: {:?}",
        played.result.errors
    );
    assert_eq!(delivery(&played, "replied"), [integer(1)], "{label}");
    for (call, code, message) in [
        (
            "refused",
            "EXT_BAD_ARG",
            "rho:plugfail:check: invalid argument",
        ),
        (
            "failed",
            "EXT_FAILED",
            "rho:plugfail:check: external service failed",
        ),
    ] {
        let entries = match delivery(&played, call).as_slice() {
            [reply] => kind_kit::list(reply)
                .expect("a failure reply is one list")
                .clone(),
            values => panic!("{label}: the call {call} gets one reply: {values:?}"),
        };
        assert_eq!(
            entries,
            [
                new_gbool_par(false, Vec::new(), false),
                text(code),
                text(message)
            ],
            "{label}: {call}"
        );
    }
    assert_eq!(
        FAIL_CHECK_CALLS.load(Ordering::SeqCst),
        3,
        "{label}: play calls the service one time for each call"
    );
    let certification = certify(&played, &term, AMPLE_LIMIT).await;
    assert_reproduces(label, &played, &certification);
    assert_eq!(
        FAIL_CHECK_CALLS.load(Ordering::SeqCst),
        3,
        "{label}: native replay delivers each record and calls no service"
    );
}
