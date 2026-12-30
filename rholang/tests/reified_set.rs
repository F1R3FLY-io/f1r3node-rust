//! The set discipline of the native spaces (P5a, P5 design v3, A.7 and A.12). The agent
//! `GenericSpace<HashMapOuter, SetDiscipline>` runs directly over an in-memory play space and its
//! replay space.
//!
//! The example tests are the set tests of the P5 design v2 (section 2.8.4) with the changes of
//! v3 A.12. `peek_retires_nothing` became `space_set_discipline_peek_restores_representative`.
//! The suite adds `peek_restore_reoffer_retires_class`, `members_in_canonical_order`,
//! `legacy_charges_equal_host`, `persistent_reissue_keeps_identity` and
//! `deep_term_is_a_member`. Decision 89 adds `persistent_twin_peek_binds_the_canonical_record`
//! and `persistent_twin_retire_binds_the_member`. Decision 90 (decision 69) retires
//! `legacy_charges_equal_host` with Option P, and `observer_calls_equal_host` keeps its host
//! differential over the observer calls.
//! Decision 102 renames `persistent_twin_peek_binds_the_canonical_record` to
//! `persistent_twin_peek_binds_the_pick`. Cost mapping C5 renames `observer_calls_equal_host` to
//! `charges_equal_host`. That test compares the rows and the charges with the host program.
//!
//! The property tests check the headlines of `SetDiscipline.v` and the invariant V6 of
//! `GenericRSpace.tla` on the agent:
//!
//! | Headline or invariant | Property |
//! |---|---|
//! | F6 `set_key_injective` | `prop_set_key_injective` |
//! | F7 `set_view_dedups_equal_pars` | `prop_set_view_dedups_equal_pars` |
//! | F8 `set_consume_retires_class` | `prop_set_consume_retires_class` |
//! | F9 `set_retire_comm_lines_up` | `prop_set_retire_comm_lines_up` |
//! | F10 `set_produce_fire_retires_stored_class` | `prop_set_produce_fire_retires_stored_class` |
//! | `set_peek_restores_representative_only` | `prop_set_peek_restores_representative_only` |
//! | `set_membership_full_compare_on_equal_hash` | `prop_set_membership_full_compare_on_equal_hash` |
//! | V6 `SetClassRetired` | `prop_set_class_retired_any_schedule` |
//! | Host differential (cost mapping C5) | `prop_set_charges_equal_host` |
//!
//! Play picks at random among the candidates of each search (decision 102, rule CR-1). A receive
//! that does not peek binds over `[D]` the first member in DR-75 order of the class of its pick.
//! One K_retire over `[D]` then retires each other stored member that is not persistent (decision
//! 101, rule CR-13). A test of a pick runs [`PICK_RUNS`] times on fresh rigs. Its assertions hold
//! under every pick, and a coverage set checks that each allowed pick occurs. A test that needs
//! one pick tries fresh rigs until the pick occurs ([`parked_by_a_refused_pick`]). The model of V6
//! and the host differential follow the picks of the agent.
//!
//! The host differential runs the equivalent host program on a charged host
//! (`support/charged_host.rs`). This is an in-memory RSpace under `ChargingRSpace` with a cost
//! manager of its own. The program makes the host call of each staged operation of the agent. It
//! also makes the calls of the reducer after a fire: the re-produce of a persistent send, the
//! re-consume of a persistent receive, and `produce_peeks`. A fire of a receive is the host consume
//! over `[D]` of the record that the agent binds. A K_retire is the host consume of the retire
//! continuation over `[D]`.
//!
//! The host matcher matches the payload of a record without its envelope, as the agent does. Host
//! play picks at random among candidates (DR-129). So before each host call, the program pins the
//! host to the pick of the agent. It reads the pick from the row of the same host operation of the
//! agent. The COMM of a send names the waiter that the send fires. The COMM of a receive names the
//! record that the receive binds.
//!
//! Without a COMM, the program checks that the plans allow the store or the park. The agent and
//! the program then give the same rows of the event log (cost mapping C5). They also give the same
//! charges in comparable form (`support/row_charges.rs`). So they make the same COMMs, with the
//! same fires and the same stores. A pin names a record by its bytes only. So the program makes a
//! consume again until it binds a record with the persist flag of the agent (decision 89).

#[path = "support/mod.rs"]
mod support;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::tagged_continuation::TaggedCont;
use models::rhoapi::var::VarInstance;
use models::rhoapi::{
    BindPattern, EEq, EList, EVar, Expr, ListParWithRandom, Par, SealRecordProto,
    TaggedContinuation, Var,
};
use models::rust::rholang::sorter::par_sort_matcher::ParSortMatcher;
use models::rust::rholang::sorter::sortable::Sortable;
use models::rust::space_factory_urn::{SpaceFactoryUrn, SpaceInner, SpaceOuter};
use models::rust::utils::new_gbool_par;
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::test_runner::TestCaseError;
use rholang::rust::interpreter::accounting::CostManager;
use rholang::rust::interpreter::matcher::r#match::Matcher;
use rholang::rust::interpreter::nesting::MAX_NESTING_DEPTH;
use rholang::rust::interpreter::reified::costs::{ReissueCause, FIRE_ROUND_CAP};
use rholang::rust::interpreter::spaces::agent::{
    ConsumeOp, ProduceOp, SpaceEnv, SpaceOp, SpaceOutcome, SpaceReissue,
};
use rholang::rust::interpreter::spaces::disciplines::scan::{retire_continuation, retire_pattern};
use rholang::rust::interpreter::spaces::disciplines::set::{set_key, SetDiscipline, LENGTH_BYTES};
use rholang::rust::interpreter::spaces::errors::SpaceError;
use rholang::rust::interpreter::spaces::generic::GenericSpace;
use rholang::rust::interpreter::spaces::namespace::{
    Durability, NativeSpace, RandomPurpose, SID_LEN,
};
use rholang::rust::interpreter::spaces::outer::hashmap::HashMapOuter;
use rholang::rust::interpreter::spaces::record;
use rholang::rust::interpreter::spaces::types::qualifier::SpaceQualifier;
use rspace_plus_plus::rspace::checkpoint::Checkpoint;
use rspace_plus_plus::rspace::errors::RSpaceError;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::hashing::stable_hash_provider;
use rspace_plus_plus::rspace::internal::Datum;
use rspace_plus_plus::rspace::r#match::Match;
use rspace_plus_plus::rspace::rspace_interface::ISpace;
use rspace_plus_plus::rspace::space_store_handle::{
    canonical_data_order, ParkOutcome, SpaceTxnError,
};
use rspace_plus_plus::rspace::trace::event::{Consume, Event, IOEvent, Produce, COMM};
use support::agent::{
    any, body_name, budget, config_of, counter, counter_channel, create, creation, data_channel,
    env_over, exactly, fired, int, play, play_and_replay, receive_on, run, send_on,
    space_counter_channel, string, values_on, ParRSpace,
};
use support::charged_host::{
    charged_host, drawn_consume, ChargedHost, HostIssue, ParResult, WaiterPin, TWIN_RUNS,
};
use support::props::{check, pure_config, tokio_runtime};
use support::replay_order;
use support::row_charges::{agent_evidence, Evidence};

// ─── The rig ─────────────────────────────────────────────────────────────────────────────

/// The set agent.
type Set = GenericSpace<HashMapOuter, SetDiscipline>;

/// The space of every rig.
const SPACE: NativeSpace = NativeSpace {
    sid: [23; SID_LEN],
    durability: Durability::Durable,
};

/// The family `hashmap:set`.
fn set_family() -> SpaceFactoryUrn {
    SpaceFactoryUrn {
        outer: SpaceOuter::HashMap,
        inner: SpaceInner::Set,
    }
}

/// The channel of the collection of every rig.
fn channel() -> Par { string("rrs-set") }

/// The data channel `D(sid,k)` of the collection.
fn data() -> Par { data_channel(SPACE, &channel()) }

/// A set space over a fresh in-memory play space.
struct Rig {
    host: ParRSpace,
    env: SpaceEnv,
}

impl Rig {
    /// A rig whose operations charge the phlo budget of the suite.
    async fn new() -> Rig { Rig::with_budget(&budget()).await }

    /// A rig whose operations charge `budget`.
    async fn with_budget(budget: &CostManager) -> Rig { Rig::over(play().await, budget).await }

    /// A rig over `host`, a fresh space, whose operations charge `budget`.
    async fn over(host: ParRSpace, budget: &CostManager) -> Rig {
        let env = env_over(host.clone(), budget);
        let config = config_of(SPACE, "hashmap", "set", SpaceQualifier::Default);
        create(&Set::default(), &env, creation(SPACE, config, set_family())).await;
        host.take_event_log().await;
        Rig { host, env }
    }

    async fn run(&self, op: SpaceOp) -> Result<SpaceOutcome, SpaceError> {
        run(&Set::default(), &self.env, op).await
    }

    async fn send(&self, op: ProduceOp) -> SpaceOutcome {
        self.run(SpaceOp::Produce(op))
            .await
            .expect("the send commits")
    }

    async fn receive(&self, op: ConsumeOp) -> SpaceOutcome {
        self.run(SpaceOp::Consume(op))
            .await
            .expect("the receive commits")
    }

    /// The values of the records of the collection with their persist flags, sorted.
    async fn values(&self) -> Vec<(i64, bool)> { values_of(&self.host).await }

    /// The body names of the waiting continuations of the collection, sorted.
    async fn waiters(&self) -> Vec<String> { waiter_names(&self.host).await }

    /// The stored records of the collection.
    async fn records(&self) -> Vec<Datum<ListParWithRandom>> { self.host.get_data(&data()).await }

    /// The events since the last call.
    async fn log(&self) -> Vec<Event> { self.host.take_event_log().await }
}

/// The value of a payload of one number.
fn value_of(pars: &[Par]) -> i64 {
    match pars {
        [Par { exprs, .. }] => match exprs.as_slice() {
            [Expr {
                expr_instance: Some(ExprInstance::GInt(value)),
            }] => *value,
            _ => panic!("a payload of one number: {pars:?}"),
        },
        _ => panic!("a payload of one number: {pars:?}"),
    }
}

/// The value of the payload of a stored record.
fn record_value(record: &ListParWithRandom) -> i64 {
    value_of(
        &record::unwrap_datum(record)
            .expect("a datum record")
            .datum
            .pars,
    )
}

/// The values of the records of the collection on `space`, with their persist flags, sorted.
async fn values_of(
    space: &impl ISpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>,
) -> Vec<(i64, bool)> {
    let mut values: Vec<(i64, bool)> = space
        .get_data(&data())
        .await
        .iter()
        .map(|datum| {
            let record = record::unwrap_datum(&datum.a).expect("a datum record");
            assert_eq!(record.ord, 0, "every record of a set has the ord 0");
            (value_of(&record.datum.pars), datum.persist)
        })
        .collect();
    values.sort();
    values
}

/// The body names of the waiting continuations of the collection on `space`, sorted.
async fn waiter_names(
    space: &impl ISpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>,
) -> Vec<String> {
    let mut names: Vec<String> = space
        .get_waiting_continuations(vec![data()])
        .await
        .iter()
        .map(|waiter| {
            let parked =
                record::unwrap_continuation(&waiter.continuation).expect("a continuation record");
            assert_eq!(parked.ord, 0, "every waiter of a set has the ord 0");
            body_name(&parked.continuation)
        })
        .collect();
    names.sort();
    names
}

/// The events of a log as labels: `produce`, `consume`, `comm` or `comm peek`. Each label
/// names each channel of its event: `D` for the data channel of the collection, and `other` for
/// any other channel.
fn labels(log: &[Event]) -> Vec<String> {
    let data = stable_hash_provider::hash(&data());
    let on = |hash: &Blake2b256Hash| match *hash == data {
        true => "D",
        false => "other",
    };
    log.iter()
        .map(|event| match event {
            Event::IoEvent(IOEvent::Produce(produce)) => {
                format!("produce {}", on(&produce.channel_hash))
            }
            Event::IoEvent(IOEvent::Consume(consume)) => {
                let names: Vec<&str> = consume.channel_hashes.iter().map(on).collect();
                format!("consume {}", names.join(","))
            }
            Event::Comm(comm) => {
                let names: Vec<&str> = comm.consume.channel_hashes.iter().map(on).collect();
                match comm.peeks.is_empty() {
                    true => format!("comm {}", names.join(",")),
                    false => format!("comm {} peek", names.join(",")),
                }
            }
        })
        .collect()
}

/// The produce events of a log.
fn produces(log: &[Event]) -> Vec<Produce> {
    log.iter()
        .filter_map(|event| match event {
            Event::IoEvent(IOEvent::Produce(produce)) => Some(produce.clone()),
            _ => None,
        })
        .collect()
}

/// The consume events of a log.
fn consumes(log: &[Event]) -> Vec<Consume> {
    log.iter()
        .filter_map(|event| match event {
            Event::IoEvent(IOEvent::Consume(consume)) => Some(consume.clone()),
            _ => None,
        })
        .collect()
}

/// The COMM events of a log.
fn comms(log: &[Event]) -> Vec<COMM> {
    log.iter()
        .filter_map(|event| match event {
            Event::Comm(comm) => Some(comm.clone()),
            _ => None,
        })
        .collect()
}

/// A delivery of `values` to the body `name`.
fn delivery(name: &str, values: &[i64]) -> (String, Vec<Par>) {
    (
        name.to_string(),
        values.iter().map(|value| int(*value)).collect(),
    )
}

/// The record that the one result of the fire `index` of `outcome` removed.
fn removed(outcome: &SpaceOutcome, index: usize) -> ListParWithRandom {
    match outcome.fires.get(index).map(|fire| fire.results.as_slice()) {
        Some([result]) => (*result.removed_datum).clone(),
        other => panic!("fire {index} has one result: {other:?}"),
    }
}

// ─── Operations and the canonical order ───────────────────────────────────────────────────

/// A send of `value` whose random state comes from `salt`.
fn salted(value: i64, salt: u64, persistent: bool) -> ProduceOp {
    let mut op = send_on(SPACE, &channel(), value, persistent);
    op.data.random_state =
        Blake2b512Random::create_from_bytes(format!("rrs-set-send {value} {salt}").as_bytes())
            .to_bytes();
    op
}

/// A send of the payload `pars` whose random state comes from `salt`.
fn send_pars(pars: Vec<Par>, salt: u64) -> ProduceOp {
    let mut op = salted(0, salt, false);
    op.data.random_state =
        Blake2b512Random::create_from_bytes(format!("rrs-set-pars {pars:?} {salt}").as_bytes())
            .to_bytes();
    op.data.pars = pars;
    op
}

/// A plain receive whose body is the string `name`.
fn receiving(name: &str, pattern: BindPattern) -> ConsumeOp {
    receive_on(SPACE, &channel(), name, pattern)
}

/// `op` with the guard `guard`.
fn guarded(op: ConsumeOp, guard: Par) -> ConsumeOp {
    ConsumeOp {
        guard: Some(guard),
        ..op
    }
}

/// `op` as a peek (`<<-`).
fn peeking(op: ConsumeOp) -> ConsumeOp { ConsumeOp { peek: true, ..op } }

/// `op` as a persistent receive (`<=`).
fn persisting(op: ConsumeOp) -> ConsumeOp {
    ConsumeOp {
        persistent: true,
        ..op
    }
}

/// `op` with the random state of its body taken from `salt`. The body stays the same.
fn resalted(op: ConsumeOp, salt: u64) -> ConsumeOp {
    let mut op = op;
    op.body.random_state = Blake2b512Random::create_from_bytes(
        format!("rrs-set-receive {} {salt}", body_name(&parked_body(&op))).as_bytes(),
    )
    .to_bytes();
    op
}

/// The guard `x == value` over the one bound value `x`.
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

/// The guard that refuses every match.
fn refusing() -> Par { new_gbool_par(false, Vec::new(), false) }

/// The guard that admits every match.
fn admitting() -> Par { new_gbool_par(true, Vec::new(), false) }

/// The pattern that matches exactly the payload `pars`.
fn literal(pars: Vec<Par>) -> BindPattern {
    BindPattern {
        patterns: pars,
        remainder: None,
        free_count: 0,
    }
}

/// The source hash of the record of `op`: the key of the canonical order of the records.
fn record_hash(op: &ProduceOp) -> Blake2b256Hash {
    Produce::create(&data(), &record::wrap_datum(0, &op.data), op.persistent).hash
}

/// The continuation of `op` as the program gives it.
fn parked_body(op: &ConsumeOp) -> TaggedContinuation {
    TaggedContinuation {
        tagged_cont: Some(TaggedCont::ParBody(op.body.clone())),
        guard: op.guard.clone(),
        seal: op.seal.clone(),
    }
}

/// The parked continuation of `op`: the continuation inside the envelope with the ord 0.
fn parked(op: &ConsumeOp) -> TaggedContinuation {
    record::wrap_continuation(0, &parked_body(op)).expect("a receive has a body")
}

/// The source hash of the waiter of `op`: the key of the canonical order of the waiters.
fn waiter_hash(op: &ConsumeOp) -> Blake2b256Hash {
    Consume::create(
        &vec![data()],
        &vec![op.pattern.clone()],
        &parked(op),
        op.persistent,
    )
    .hash
}

/// Sends of `(value, persistent)` whose records follow each other in canonical order. The
/// salts are searched in a fixed order, so every run makes the same sends.
fn ordered_sends(entries: &[(i64, bool)]) -> Vec<ProduceOp> {
    let mut sends: Vec<ProduceOp> = Vec::with_capacity(entries.len());
    let mut salt = 0;
    for (value, persistent) in entries {
        loop {
            salt += 1;
            let candidate = salted(*value, salt, *persistent);
            if sends
                .last()
                .is_none_or(|last| record_hash(last) < record_hash(&candidate))
            {
                sends.push(candidate);
                break;
            }
        }
    }
    sends
}

/// The receives `ops` with their random states salted so that their waiters follow each other
/// in canonical order. The salts are searched in a fixed order.
fn ordered_receives(ops: Vec<ConsumeOp>) -> Vec<ConsumeOp> {
    let mut receives: Vec<ConsumeOp> = Vec::with_capacity(ops.len());
    let mut salt = 0;
    for op in ops {
        loop {
            salt += 1;
            let candidate = resalted(op.clone(), salt);
            if receives
                .last()
                .is_none_or(|last| waiter_hash(last) < waiter_hash(&candidate))
            {
                receives.push(candidate);
                break;
            }
        }
    }
    receives
}

/// A seal with the owner bytes `byte` (cost mapping C1.3).
fn seal(byte: u8) -> SealRecordProto {
    SealRecordProto {
        owner: vec![byte; 32],
        kind: 1,
        origin: None,
    }
}

/// The consume of K_retire of the stored record `member` after a fire of the element `element`,
/// a datum record. Its retire continuation has the source hash of the member as its body. It
/// has the random state of the element under `RandomPurpose::Retire` and the seal of the element:
/// for the datum of a send, the stored seal of the send (cost mapping C1.3).
fn retire_consume(element: &ListParWithRandom, member: &Blake2b256Hash) -> Consume {
    let random = RandomPurpose::Retire.derive(&Blake2b512Random::from_bytes(&element.random_state));
    Consume::create(
        &vec![data()],
        &vec![retire_pattern()],
        &retire_continuation(member, &random, element.seal.clone()),
        false,
    )
}

/// Added by decision 101 (rule CR-13): the consume of K_retire of the stored record `member`
/// after the fire of the receive `receive`, which does not peek. Its retire continuation has the
/// source hash of the member as its body. It has the random state of the body of the receive
/// under `RandomPurpose::Retire` and the stored seal of the receive (`class_of` in
/// `disciplines/scan.rs`).
fn receive_retire_consume(receive: &ConsumeOp, member: &Blake2b256Hash) -> Consume {
    let random =
        RandomPurpose::Retire.derive(&Blake2b512Random::from_bytes(&receive.body.random_state));
    Consume::create(
        &vec![data()],
        &vec![retire_pattern()],
        &retire_continuation(member, &random, receive.stored.clone()),
        false,
    )
}

/// The set key of the payload of a stored record.
fn key_of_record(record: &ListParWithRandom) -> Vec<u8> {
    set_key(
        &record::unwrap_datum(record)
            .expect("a datum record")
            .datum
            .pars,
    )
    .expect("a key")
}

/// The records of the collection on `space` in canonical order.
async fn canonical_records(
    space: &impl ISpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>,
) -> Vec<Datum<ListParWithRandom>> {
    let records = space.get_data(&data()).await;
    canonical_data_order(&records)
        .into_iter()
        .map(|index| records[index].clone())
        .collect()
}

// ─── Random picks (decision 102, rule CR-1) ───────────────────────────────────────────────

/// Added by decision 102 (rule CR-1): the runs of a play test of a random pick, each on a fresh
/// rig. A pick of two candidates keeps one order in all runs with probability 2^-63.
const PICK_RUNS: usize = 64;

/// Added by decision 102 (rule CR-1, decision 37): the fresh rigs that
/// [`parked_by_a_refused_pick`] tries. Each try of [`class_setup`] parks with probability 1/6 or
/// more, because it stores at most six records and the guard refuses at least one of them. Each
/// try of an example parks with probability 1/4 or more. So no try parks with probability
/// (5/6)^128, about 7·10^-11, or less.
const PARK_TRIES: usize = 128;

/// Added by decision 102 (rule CR-1): a rig over a play space that stores records and holds a
/// guarded receive as a waiter ([`parked_by_a_refused_pick`]). It keeps the rig and the outcomes
/// of the sends and of the receive, in order. The event log of the play space holds every event
/// after the creation of the space.
struct Parked {
    rig: Rig,
    outcomes: Vec<SpaceOutcome>,
}

/// Added by decision 102 (rule CR-1, decision 37): a fresh rig that stores `stored` and holds the
/// guarded receive `waiter` as a waiter. Play picks the record of a receive at random and checks
/// the guard once, on the class of the pick. So the receive parks when its pick meets a record
/// that the guard refuses, and it fires otherwise. A fire is the other allowed outcome, and the
/// next try starts on a fresh rig. The function is `parked_by_a_refused_pick` of
/// `disciplines/scan.rs`, but the event log stays. So a checkpoint of a caller holds the sends
/// and the park.
async fn parked_by_a_refused_pick(stored: &[ProduceOp], waiter: &ConsumeOp) -> Parked {
    for _ in 0..PARK_TRIES {
        let budget = budget();
        let play = play().await;
        let rig = Rig::over(play, &budget).await;
        rig.host
            .create_checkpoint()
            .await
            .expect("a checkpoint after the creation");
        let mut outcomes = Vec::with_capacity(stored.len() + 1);
        for send in stored {
            outcomes.push(rig.send(send.clone()).await);
        }
        let outcome = rig.receive(waiter.clone()).await;
        match outcome.fires.len() {
            0 => {
                assert_eq!(
                    rig.waiters().await,
                    vec![body_name(&parked_body(waiter))],
                    "the receive parks"
                );
                outcomes.push(outcome);
                return Parked { rig, outcomes };
            }
            1 => continue,
            _ => panic!("a receive fires once or parks: {:?}", outcome.fires),
        }
    }
    panic!("no try of {PARK_TRIES} picks a record that the guard refuses");
}

// ─── The model (SetDiscipline.v) ──────────────────────────────────────────────────────────

/// The pattern of a generated receive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pat {
    /// One free variable: every value.
    Any,
    /// One literal: the value itself.
    Lit(i64),
}

impl Pat {
    fn fits(self, value: i64) -> bool {
        match self {
            Pat::Any => true,
            Pat::Lit(literal) => literal == value,
        }
    }

    fn pattern(self) -> BindPattern {
        match self {
            Pat::Any => any(),
            Pat::Lit(literal) => exactly(literal),
        }
    }

    /// The values that the pattern binds from `value`.
    fn bound(self, value: i64) -> Vec<Par> {
        match self {
            Pat::Any => vec![int(value)],
            Pat::Lit(_) => Vec::new(),
        }
    }
}

/// The guard of a generated receive. A guard over the bound value goes only with
/// [`Pat::Any`], so the bound value is the matched value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Guard {
    Free,
    Admit,
    Refuse,
    Equals(i64),
}

impl Guard {
    fn admits(self, value: i64) -> bool {
        match self {
            Guard::Free | Guard::Admit => true,
            Guard::Refuse => false,
            Guard::Equals(expected) => expected == value,
        }
    }

    fn par(self) -> Option<Par> {
        match self {
            Guard::Free => None,
            Guard::Admit => Some(admitting()),
            Guard::Refuse => Some(refusing()),
            Guard::Equals(expected) => Some(equals(expected)),
        }
    }
}

/// A generated operation on the collection.
#[derive(Clone, Debug, PartialEq, Eq)]
enum SetOp {
    Send {
        value: i64,
        salt: u64,
        persistent: bool,
    },
    Receive {
        name: u64,
        pat: Pat,
        guard: Guard,
        persistent: bool,
        peek: bool,
    },
}

impl SetOp {
    fn space_op(&self) -> SpaceOp {
        match *self {
            SetOp::Send {
                value,
                salt,
                persistent,
            } => SpaceOp::Produce(salted(value, salt, persistent)),
            SetOp::Receive {
                name,
                pat,
                guard,
                persistent,
                peek,
            } => SpaceOp::Consume(ConsumeOp {
                persistent,
                peek,
                guard: guard.par(),
                ..receiving(&format!("w{name}"), pat.pattern())
            }),
        }
    }
}

/// A record of the model: its value, its persist flag and its source hash.
#[derive(Clone, Debug)]
struct ModelRecord {
    value: i64,
    persist: bool,
    hash: Blake2b256Hash,
}

/// A waiter of the model.
#[derive(Clone, Debug)]
struct ModelWaiter {
    name: String,
    pat: Pat,
    guard: Guard,
    persist: bool,
    peek: bool,
    hash: Blake2b256Hash,
}

/// What one operation does in the model: its fires, its K_retire COMMs and the classes of its
/// fires that do not peek.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Predicted {
    fires: Vec<(String, Vec<Par>)>,
    retired: usize,
    classes: BTreeSet<i64>,
    // Added by decision 101 (rule CR-13): the K_retire COMMs of the fires of sends and of second
    // sends. `retired` also counts the K_retire COMMs of receives.
    offer_retired: usize,
}

/// Added by decision 102 (rule CR-1): one fire of the agent as the model reads it: the body name
/// of the fired continuation and the source hash of the record that the fire binds.
#[derive(Clone, Debug)]
struct AgentFire {
    name: String,
    hash: Blake2b256Hash,
}

/// Added by decision 102 (rule CR-1): the fires of the agent in `outcome`, in staging order. A
/// fire of a set binds one record (decision 101, rule CR-13). Its source hash is the hash of the
/// produce of the record that the fire removed or bound, with the persist flag of the result.
fn agent_fires(outcome: &SpaceOutcome) -> Result<Vec<AgentFire>, TestCaseError> {
    let mut fires = Vec::with_capacity(outcome.fires.len());
    for fire in &outcome.fires {
        let [result] = fire.results.as_slice() else {
            return Err(failure(format!("a set fire binds one record: {fire:?}")));
        };
        fires.push(AgentFire {
            name: body_name(&fire.continuation),
            hash: Produce::create(&data(), &result.removed_datum, result.persistent).hash,
        });
    }
    Ok(fires)
}

/// Added by decision 102 (rule CR-1): the fires of the agent that the model has not met yet.
type Picks<'a> = std::iter::Peekable<std::slice::Iter<'a, AgentFire>>;

/// The executable model of a set collection: the plans of `SetDiscipline.v` over values. The
/// class of a value is the value, because every generated payload is one number. Play picks at
/// random (decision 102, rule CR-1). So the model follows the agent: it reads each choice of the
/// agent from its fires ([`AgentFire`]), checks that the plans allow the choice, and applies it.
/// A consume checks the guard once, on the class of its pick (decision 37), and it parks when the
/// guard refuses. A consume that does not peek binds the first member of the class in DR-75
/// order, and K_retire retires the other non-persistent members (decision 101, rule CR-13). A
/// produce fires a waiter whose pattern binds the datum and whose guard admits it. The datum is
/// stored only when no waiter does. A fire of a waiter that does not peek retires the stored
/// non-persistent members of the class of the datum (decision 37). A peek of a non-persistent
/// record removes it and offers it again (decision 45, Rule E). The generators never make a
/// divergent pair.
///
/// Changed by decision 102 (rule CR-1) and decision 101 (rule CR-13). The text before: "The
/// candidates of each side are visited by source hash (decision 41). A consume checks the guard
/// once on its first spatial match (decision 37). It binds the whole class unless it peeks (F3).
/// A produce skips a waiter whose guard refuses."
#[derive(Clone, Debug, Default)]
struct SetModel {
    records: Vec<ModelRecord>,
    waiters: Vec<ModelWaiter>,
}

impl SetModel {
    /// Applies `op` with the choices that the agent made in its fires `fires`, and returns what
    /// the operation does. It fails when the plans do not allow a choice of the agent, or when
    /// the agent makes a fire that the plans do not make.
    fn apply(&mut self, op: &SetOp, fires: &[AgentFire]) -> Result<Predicted, TestCaseError> {
        let mut out = Predicted::default();
        let mut picks = fires.iter().peekable();
        match (op, op.space_op()) {
            (
                SetOp::Send {
                    value, persistent, ..
                },
                SpaceOp::Produce(send),
            ) => self.offer(
                *value,
                *persistent,
                record_hash(&send),
                &mut picks,
                &mut out,
            )?,
            (
                SetOp::Receive {
                    pat,
                    guard,
                    persistent,
                    peek,
                    ..
                },
                SpaceOp::Consume(receive),
            ) => {
                let waiter = ModelWaiter {
                    name: body_name(&parked_body(&receive)),
                    pat: *pat,
                    guard: *guard,
                    persist: *persistent,
                    peek: *peek,
                    hash: waiter_hash(&receive),
                };
                self.receive(waiter, &mut picks, &mut out)?
            }
            _ => panic!("an operation and its space operation disagree"),
        }
        prop_assert!(
            picks.next().is_none(),
            "the agent makes a fire that the plans do not make"
        );
        Ok(out)
    }

    /// RETIRE-CLASS of `value`: removes the stored non-persistent members of the class and
    /// returns their count.
    fn retire_class(&mut self, value: i64) -> usize {
        let before = self.records.len();
        self.records
            .retain(|record| record.value != value || record.persist);
        before - self.records.len()
    }

    /// OFFER-SCAN: while a waiter fits the datum and its guard admits it, the next fire of the
    /// agent must fire such a waiter with the datum. The datum fires again while it is not spent,
    /// and it is stored when no waiter takes it. A fire of a waiter that does not peek retires
    /// the class of the datum.
    fn offer(
        &mut self,
        value: i64,
        persist: bool,
        hash: Blake2b256Hash,
        fires: &mut Picks<'_>,
        out: &mut Predicted,
    ) -> Result<(), TestCaseError> {
        loop {
            let admitting = self
                .waiters
                .iter()
                .any(|waiter| waiter.pat.fits(value) && waiter.guard.admits(value));
            if !admitting {
                self.records.push(ModelRecord {
                    value,
                    persist,
                    hash,
                });
                return Ok(());
            }
            let fire = fires
                .next()
                .ok_or_else(|| failure(format!("a waiter takes {value}, so the datum fires")))?;
            prop_assert_eq!(&fire.hash, &hash, "the fire binds the datum");
            let index = self
                .waiters
                .iter()
                .position(|waiter| waiter.name == fire.name)
                .ok_or_else(|| failure(format!("the fired waiter {} waits", fire.name)))?;
            let waiter = self.waiters[index].clone();
            prop_assert!(
                waiter.pat.fits(value) && waiter.guard.admits(value),
                "the fired waiter {} takes {}",
                waiter.name,
                value
            );
            out.fires
                .push((waiter.name.clone(), waiter.pat.bound(value)));
            if !waiter.persist {
                self.waiters.remove(index);
            }
            if !waiter.peek {
                out.classes.insert(value);
                let retired = self.retire_class(value);
                out.retired += retired;
                out.offer_retired += retired;
            }
            let spent = !persist && !waiter.peek;
            prop_assert!(
                spent || !waiter.persist,
                "the generators never make a divergent pair"
            );
            if spent {
                return Ok(());
            }
        }
    }

    /// RECEIVE-SCAN: the next fire of the agent is the fire of the receive when it names the
    /// receive. Its record fits the pattern, and the guard admits it. A receive that does not
    /// peek binds the first member of its class in DR-75 order, and K_retire retires the other
    /// non-persistent members (decision 101, rule CR-13). A peeked non-persistent record is
    /// removed and offered again (Rule E). Without its fire the receive parks. The plans allow a
    /// park when no record fits or a record that fits is refused. The pick can meet such a
    /// record, and the guard is checked once (decision 37).
    fn receive(
        &mut self,
        waiter: ModelWaiter,
        fires: &mut Picks<'_>,
        out: &mut Predicted,
    ) -> Result<(), TestCaseError> {
        loop {
            let Some(fire) = fires.next_if(|fire| fire.name == waiter.name) else {
                let fitting: Vec<i64> = self
                    .records
                    .iter()
                    .map(|record| record.value)
                    .filter(|value| waiter.pat.fits(*value))
                    .collect();
                prop_assert!(
                    fitting.is_empty() || fitting.iter().any(|value| !waiter.guard.admits(*value)),
                    "{} parks, so no record fits or a record that fits is refused",
                    waiter.name
                );
                if !self.waiters.iter().any(|parked| parked.hash == waiter.hash) {
                    self.waiters.push(waiter);
                }
                return Ok(());
            };
            let index = self
                .records
                .iter()
                .position(|record| record.hash == fire.hash)
                .ok_or_else(|| failure(format!("{} binds a stored record", waiter.name)))?;
            let record = self.records[index].clone();
            prop_assert!(
                waiter.pat.fits(record.value) && waiter.guard.admits(record.value),
                "{} binds a record that fits and is admitted",
                waiter.name
            );
            out.fires
                .push((waiter.name.clone(), waiter.pat.bound(record.value)));
            let class_stays = match waiter.peek {
                true => {
                    if !record.persist {
                        self.records.remove(index);
                        self.offer(record.value, false, record.hash.clone(), fires, out)?;
                    }
                    true
                }
                false => {
                    let first = self
                        .records
                        .iter()
                        .filter(|member| member.value == record.value)
                        .map(|member| member.hash.clone())
                        .min();
                    prop_assert_eq!(
                        Some(record.hash.clone()),
                        first,
                        "{} binds the first member of its class in DR-75 order",
                        waiter.name
                    );
                    out.classes.insert(record.value);
                    let stays = self
                        .records
                        .iter()
                        .any(|member| member.value == record.value && member.persist);
                    if !record.persist {
                        self.records.remove(index);
                    }
                    out.retired += self.retire_class(record.value);
                    stays
                }
            };
            let spent = !waiter.persist;
            prop_assert!(
                spent || !class_stays,
                "the generators never make a divergent pair"
            );
            if spent {
                return Ok(());
            }
        }
    }

    /// The values of the records with their persist flags, sorted.
    fn values(&self) -> Vec<(i64, bool)> {
        let mut values: Vec<(i64, bool)> = self
            .records
            .iter()
            .map(|record| (record.value, record.persist))
            .collect();
        values.sort();
        values
    }

    /// The names of the waiters, sorted.
    fn waiter_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .waiters
            .iter()
            .map(|waiter| waiter.name.clone())
            .collect();
        names.sort();
        names
    }
}

// ─── Generators ───────────────────────────────────────────────────────────────────────────

/// Which side may be persistent. Persistent sends and persistent receives never meet, so a
/// generated program never makes a divergent pair, and its fire chains stay below the cap.
#[derive(Clone, Copy, Debug)]
enum Mode {
    PersistentSends,
    PersistentReceives,
}

fn arb_pat() -> BoxedStrategy<Pat> {
    prop_oneof![2 => Just(Pat::Any), 1 => (0i64..4).prop_map(Pat::Lit)].boxed()
}

/// A guard for `pat`. A guard over the bound value goes only with [`Pat::Any`].
fn arb_guard(pat: Pat) -> BoxedStrategy<Guard> {
    match pat {
        Pat::Any => prop_oneof![
            4 => Just(Guard::Free),
            1 => Just(Guard::Admit),
            1 => Just(Guard::Refuse),
            3 => (0i64..4).prop_map(Guard::Equals),
        ]
        .boxed(),
        Pat::Lit(_) => prop_oneof![
            4 => Just(Guard::Free),
            1 => Just(Guard::Admit),
            1 => Just(Guard::Refuse),
        ]
        .boxed(),
    }
}

/// One operation of a program of `mode`. Few values and few salts make classes of several
/// members. The receive names are filled in by [`arb_program`].
fn arb_op(mode: Mode) -> BoxedStrategy<SetOp> {
    let persistent = |weight_true: u32| prop_oneof![3 => Just(false), weight_true => Just(true)];
    let send =
        (0i64..4, 0u64..4, persistent(1)).prop_map(move |(value, salt, persistent)| SetOp::Send {
            value,
            salt,
            persistent: persistent && matches!(mode, Mode::PersistentSends),
        });
    let receive = (arb_pat(), 0u8..4)
        .prop_flat_map(|(pat, kind)| (Just(pat), arb_guard(pat), Just(kind)))
        .prop_map(move |(pat, guard, kind)| SetOp::Receive {
            name: 0,
            pat,
            guard,
            persistent: kind == 1 && matches!(mode, Mode::PersistentReceives),
            peek: kind == 2,
        });
    prop_oneof![3 => send, 2 => receive].boxed()
}

/// Names each receive of `ops` by its position.
fn named(ops: Vec<SetOp>) -> Vec<SetOp> {
    ops.into_iter()
        .enumerate()
        .map(|(index, op)| match op {
            SetOp::Receive {
                pat,
                guard,
                persistent,
                peek,
                ..
            } => SetOp::Receive {
                name: u64::try_from(index).expect("a small index"),
                pat,
                guard,
                persistent,
                peek,
            },
            send => send,
        })
        .collect()
}

/// A program of up to `max` operations. Every receive has a name of its own, and sends may
/// repeat a record (the salts are few), so a class can hold equal records.
fn arb_program(max: usize) -> BoxedStrategy<Vec<SetOp>> {
    prop_oneof![Just(Mode::PersistentSends), Just(Mode::PersistentReceives)]
        .prop_flat_map(move |mode| vec(arb_op(mode), 1..=max))
        .prop_map(named)
        .boxed()
}

/// A program that builds the scenarios of decision 37 and of Rule E. It stores records with
/// classes of several members. Guarded waiters park when their pick meets a refused record. Then
/// come more sends, peeks that remove a record and send it again, and receives that take whole
/// classes. A later send or a second send fires a parked waiter and retires its class.
///
/// Changed by decision 102 (rule CR-1). The text before: "Guarded waiters meet a refused record
/// first and park."
fn arb_class_program() -> BoxedStrategy<Vec<SetOp>> {
    (
        vec((0i64..3, 0u64..4), 2..7),
        vec((0i64..3, proptest::bool::ANY), 1..4),
        vec(
            prop_oneof![2 => (0i64..3).prop_map(Pat::Lit), 1 => Just(Pat::Any)],
            0..3,
        ),
        vec((0i64..3, 0u64..3), 1..4),
        vec(
            prop_oneof![2 => (0i64..3).prop_map(Pat::Lit), 1 => Just(Pat::Any)],
            0..3,
        ),
    )
        .prop_map(|(records, waiters, peeks, tail, takes)| {
            let mut ops = Vec::with_capacity(
                records.len() + waiters.len() + peeks.len() + tail.len() + takes.len(),
            );
            for (value, salt) in records {
                ops.push(SetOp::Send {
                    value,
                    salt,
                    persistent: false,
                });
            }
            for (value, peek) in waiters {
                ops.push(SetOp::Receive {
                    name: 0,
                    pat: Pat::Any,
                    guard: Guard::Equals(value),
                    persistent: false,
                    peek,
                });
            }
            for (value, salt) in tail {
                ops.push(SetOp::Send {
                    value,
                    salt: salt + 10,
                    persistent: false,
                });
            }
            for pat in peeks {
                ops.push(SetOp::Receive {
                    name: 0,
                    pat,
                    guard: Guard::Free,
                    persistent: false,
                    peek: true,
                });
            }
            for pat in takes {
                ops.push(SetOp::Receive {
                    name: 0,
                    pat,
                    guard: Guard::Free,
                    persistent: false,
                    peek: false,
                });
            }
            named(ops)
        })
        .boxed()
}

/// A general program or a program of the class scenarios.
fn arb_any_program() -> BoxedStrategy<Vec<SetOp>> {
    prop_oneof![1 => arb_program(12), 2 => arb_class_program()].boxed()
}

// ─── The host differential ────────────────────────────────────────────────────────────────

/// Added by decision 102 (plan v2 section 5): what [`compare_with_host`] compared besides the
/// rows, the charges, the fires and the stores.
#[derive(Debug, Default)]
struct Compared {
    /// The K_retire consumes after the fires of receives that do not peek (rule CR-13).
    receive_retires: usize,
    /// The persist flag of the record that each fire of a receive binds, in order.
    receive_binds: Vec<bool>,
}

/// Added by decision 102 (plan v2 section 5): the rows of the agent that the host program has not
/// met yet. A row is one host operation (cost mapping C1.1).
///
/// Changed by cost mapping C5: a receipt is a row of the event log of the agent.
type Receipts<'a> = std::slice::Iter<'a, Vec<Event>>;

/// Added by decision 102 (plan v2 section 5): the next row of the agent.
fn next_receipt<'a>(receipts: &mut Receipts<'a>) -> Result<&'a [Event], TestCaseError> {
    receipts
        .next()
        .map(Vec::as_slice)
        .ok_or_else(|| failure("the host program makes more calls than the agent makes rows"))
}

/// Added by decision 102 (plan v2 section 5): the stored records of `host` that the pattern of
/// `receive` binds and whose bound values its guard refuses. The receive of the agent parked, so
/// its pick met such a record or no record binds its pattern (decision 37). The function fails
/// when records bind and the guard refuses none of them.
async fn refused_records(
    host: &impl ISpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>,
    receive: &ConsumeOp,
) -> Result<Vec<ListParWithRandom>, TestCaseError> {
    let records = host.get_data(&data()).await;
    let mut refused = Vec::with_capacity(records.len());
    let mut bound = 0;
    for stored in &records {
        let payload = record::unwrap_datum(&stored.a)
            .expect("a datum record")
            .datum;
        if let Some(matched) = Matcher.get(&receive.pattern, &payload) {
            bound += 1;
            if !Matcher.check_commit(&parked(receive), std::slice::from_ref(&matched)) {
                refused.push(stored.a.clone());
            }
        }
    }
    prop_assert!(
        bound == 0 || !refused.is_empty(),
        "the receive of the agent parks, so no record binds its pattern or its guard refuses one"
    );
    Ok(refused)
}

/// One call of a host program.
enum HostCall {
    /// A produce of `record` on the data channel. A K_retire after its fire carries `retire_seal`.
    Send {
        record: Box<ListParWithRandom>,
        persist: bool,
        issue: HostIssue,
        retire_seal: Option<SealRecordProto>,
    },
    /// The consume of a receive.
    Receive {
        receive: Box<ConsumeOp>,
        issue: HostIssue,
    },
}

/// The fire of a host call as `fired` reports a fire of the agent: the body name and the values
/// that the first result binds. A fire of a set binds one record (decision 101, rule CR-13).
fn host_fire(continuation: &TaggedContinuation, results: &[ParResult]) -> (String, Vec<Par>) {
    let original = record::unwrap_continuation(continuation).expect("a continuation record");
    (
        body_name(&original.continuation),
        results
            .first()
            .map(|result| result.matched_datum.pars.clone())
            .unwrap_or_default(),
    )
}

/// The host program of RETIRE-CLASS of the class `key` after a fire. It makes one host consume of
/// the retire continuation over `[D]` for each stored non-persistent member of the class, in DR-75
/// order. Each consume has the random state `random` and the seal `seal` (decision 101, rule
/// CR-13). Each consume takes the next row of `receipts`, which must bind the same member, and it
/// is pinned to its member. The function adds the evidence of each consume to `evidence`, and it
/// returns the number of consumes.
///
/// Changed by cost mapping C5: each consume gives its row and its charges. The K_retire carries
/// the seal of cost mapping C1.3.
async fn host_retire(
    host: &ChargedHost<impl ISpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>,
    receipts: &mut Receipts<'_>,
    key: &[u8],
    random: &Blake2b512Random,
    seal: Option<SealRecordProto>,
    evidence: &mut Evidence,
) -> Result<usize, TestCaseError> {
    let members: Vec<Datum<ListParWithRandom>> = canonical_records(&host.space)
        .await
        .into_iter()
        .filter(|stored| !stored.persist && key_of_record(&stored.a).as_slice() == key)
        .collect();
    for member in &members {
        let receipt = next_receipt(receipts)?;
        let bound = host
            .record_of_row(&data(), receipt)
            .await
            .map_err(TestCaseError::fail)?;
        prop_assert_eq!(
            bound,
            Some((member.a.clone(), false)),
            "the K_retire of the agent binds the next member in DR-75 order"
        );
        host.pin(Some(vec![member.a.clone()]), WaiterPin::Any);
        let continuation = retire_continuation(&member.source.hash, random, seal.clone());
        // A persistent record with the bytes of the member can take the retire, so the consume is
        // drawn until it binds a non-persistent record (decision 89).
        let run = drawn_consume(host, &[false], || {
            host.consume(
                vec![data()],
                vec![retire_pattern()],
                continuation.clone(),
                false,
                false,
                HostIssue::First,
            )
        })
        .await
        .map_err(TestCaseError::fail)?;
        host.open();
        prop_assert!(run.fired.is_some(), "the host retire binds its member");
        evidence.append(run.evidence);
    }
    Ok(members.len())
}

/// Runs the host program of `op` on the charged host `host`. The program makes the host call of
/// each staged operation of the agent, then the calls of the reducer after each fire. A fire of a
/// receive is a consume over `[D]` of the record that the agent binds. The K_retire consumes of
/// its class follow unless it peeks (decision 101, rule CR-13). The K_retire consumes of the class
/// of a datum follow a fire of a waiter that does not peek.
///
/// A persistent send produces again, and a persistent receive consumes again
/// (`HostIssue::Reissue`). A fire of a peek sends each removed non-persistent record again
/// (`produce_peeks`, `HostIssue::Restore`). A K_retire after a send carries the seal of the datum
/// of the send. After a second send, it carries the seal of the call whose fire removed the record
/// (`scan::restore_scan`).
///
/// Each call takes the next row of `receipts`: the row of the same host operation of the agent
/// (cost mapping C1.1). The program pins the call to the pick that the row names (plan v2 section
/// 5). It also checks that the plans allow each pick:
///
/// - A send that fires nothing meets no waiter that binds its record and admits it.
/// - A receive that parks meets no record, or a record that its guard refuses.
/// - A fire of a receive that does not peek binds the first member of its class in DR-75 order.
///
/// The program returns the evidence of its calls and the fires, in order. It adds the K_retire
/// consumes of receives and the persist flags of the bound records to `compared`.
///
/// Changed by cost mapping C5: the program runs on a charged host, and each call gives its row
/// and its charges.
async fn host_program(
    host: &ChargedHost<impl ISpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>,
    op: &SpaceOp,
    receipts: &mut Receipts<'_>,
    compared: &mut Compared,
) -> Result<(Evidence, Vec<(String, Vec<Par>)>), TestCaseError> {
    let mut calls = VecDeque::from([match op {
        SpaceOp::Produce(send) => HostCall::Send {
            record: Box::new(record::wrap_datum(0, &send.data)),
            persist: send.persistent,
            issue: HostIssue::First,
            retire_seal: send.data.seal.clone(),
        },
        SpaceOp::Consume(receive) => HostCall::Receive {
            receive: Box::new(receive.clone()),
            issue: HostIssue::First,
        },
        SpaceOp::Settle(_) => panic!("a set issues no settle"),
        SpaceOp::Join(_) => panic!("the set programs of this suite issue no join"),
    }]);
    let mut evidence = Evidence::default();
    let mut fires = Vec::new();
    while let Some(call) = calls.pop_front() {
        let receipt = next_receipt(receipts)?;
        let (again, reproduced, restore_seal) = match call {
            HostCall::Send {
                record,
                persist,
                issue,
                retire_seal,
            } => {
                // The produce fires the waiter that the COMM of the agent fires, or no waiter.
                let choice = host
                    .waiter_of_row(vec![data()], receipt)
                    .await
                    .map_err(TestCaseError::fail)?;
                if choice == WaiterPin::Nothing {
                    prop_assert_eq!(
                        host.waiter_choice(&data(), &record).await,
                        WaiterPin::Nothing,
                        "the agent stores the record, so no waiter binds it and admits it"
                    );
                }
                host.pin(None, choice);
                let run = host
                    .produce(data(), (*record).clone(), persist, issue)
                    .await;
                host.open();
                evidence.append(run.evidence);
                let mut again = None;
                if let Some((continuation, results)) = &run.fired {
                    fires.push(host_fire(&continuation.continuation, results));
                    if !continuation.peek {
                        let random = RandomPurpose::Retire
                            .derive(&Blake2b512Random::from_bytes(&record.random_state));
                        host_retire(
                            host,
                            receipts,
                            &key_of_record(&record),
                            &random,
                            retire_seal.clone(),
                            &mut evidence,
                        )
                        .await?;
                    }
                    if persist {
                        again = Some(HostCall::Send {
                            record,
                            persist,
                            issue: HostIssue::Reissue,
                            retire_seal: retire_seal.clone(),
                        });
                    }
                }
                (again, run.reproduced, retire_seal)
            }
            HostCall::Receive { receive, issue } => match host
                .record_of_row(&data(), receipt)
                .await
                .map_err(TestCaseError::fail)?
            {
                None => {
                    // The receive of the agent parks. The host receive meets only records that
                    // its guard refuses.
                    let refused = refused_records(&host.space, &receive).await?;
                    host.pin(Some(refused), WaiterPin::Any);
                    let run = host
                        .consume(
                            vec![data()],
                            vec![receive.pattern.clone()],
                            parked(&receive),
                            receive.persistent,
                            receive.peek,
                            issue,
                        )
                        .await;
                    host.open();
                    prop_assert!(run.fired.is_none(), "the host receive parks");
                    evidence.append(run.evidence);
                    (None, Vec::new(), None)
                }
                Some((bound, persistent)) => {
                    let key = key_of_record(&bound);
                    if !receive.peek {
                        let first = canonical_records(&host.space)
                            .await
                            .into_iter()
                            .find(|stored| key_of_record(&stored.a) == key)
                            .map(|stored| (stored.a, stored.persist));
                        prop_assert_eq!(
                            first,
                            Some((bound.clone(), persistent)),
                            "the fire binds the first member of its class in DR-75 order"
                        );
                    }
                    host.pin(Some(vec![bound]), WaiterPin::Any);
                    let run = drawn_consume(host, &[persistent], || {
                        host.consume(
                            vec![data()],
                            vec![receive.pattern.clone()],
                            parked(&receive),
                            receive.persistent,
                            receive.peek,
                            issue,
                        )
                    })
                    .await
                    .map_err(TestCaseError::fail)?;
                    host.open();
                    let Some((continuation, results)) = &run.fired else {
                        return Err(failure("the host fire binds the record of the agent"));
                    };
                    fires.push(host_fire(&continuation.continuation, results));
                    evidence.append(run.evidence);
                    compared.receive_binds.push(persistent);
                    if !receive.peek {
                        let random = RandomPurpose::Retire
                            .derive(&Blake2b512Random::from_bytes(&receive.body.random_state));
                        compared.receive_retires += host_retire(
                            host,
                            receipts,
                            &key,
                            &random,
                            receive.stored.clone(),
                            &mut evidence,
                        )
                        .await?;
                    }
                    let restore_seal = receive.stored.clone();
                    let again = match receive.persistent {
                        true => Some(HostCall::Receive {
                            receive,
                            issue: HostIssue::Reissue,
                        }),
                        false => None,
                    };
                    (again, run.reproduced, restore_seal)
                }
            },
        };
        let mut next: Vec<HostCall> = reproduced
            .into_iter()
            .map(|(_, record)| HostCall::Send {
                record: Box::new(record),
                persist: false,
                issue: HostIssue::Restore,
                retire_seal: restore_seal.clone(),
            })
            .collect();
        next.extend(again);
        for call in next.into_iter().rev() {
            calls.push_front(call);
        }
    }
    Ok((evidence, fires))
}

/// The records and the waiting continuations on the data channel of `space`, each as its
/// bincode bytes, sorted. Two stores with equal views hold the same entries.
async fn store_bytes(
    space: &impl ISpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>,
) -> (Vec<Vec<u8>>, Vec<Vec<u8>>) {
    let mut records: Vec<Vec<u8>> = space
        .get_data(&data())
        .await
        .iter()
        .map(|datum| bincode::serialize(datum).expect("a record serializes"))
        .collect();
    records.sort();
    let mut waiters: Vec<Vec<u8>> = space
        .get_waiting_continuations(vec![data()])
        .await
        .iter()
        .map(|waiter| bincode::serialize(waiter).expect("a waiter serializes"))
        .collect();
    waiters.sort();
    (records, waiters)
}

/// Compares the agent and the host program of the operations `ops`, operation by operation (cost
/// mapping C5). The comparison covers the rows of the event logs, the charges in comparable form
/// and the fires. At the end it covers the stores. Equal rows give equal COMMs.
///
/// The host program pins each call to the pick of the agent. It reads the pick from the agent row
/// of the same host operation (plan v2 section 5). So the comparison stays exact under every
/// pick. The function returns what it compared ([`Compared`]).
///
/// Changed by cost mapping C5: the comparison reads the event logs and the charges of the two cost
/// managers.
async fn compare_with_host(ops: &[SpaceOp]) -> Result<Compared, TestCaseError> {
    let rig = Rig::new().await;
    let host = charged_host().await;
    let mut compared = Compared::default();
    for (index, op) in ops.iter().enumerate() {
        let (outcome, agent) =
            agent_evidence(&rig.host, &Set::default(), &rig.env, op.clone()).await;
        let outcome = outcome
            .map_err(|error| TestCaseError::fail(format!("operation {index} fails: {error}")))?;
        let receipts = agent.rows();
        let mut unread = receipts.iter();
        let (host_evidence, host_fires) =
            host_program(&host, op, &mut unread, &mut compared).await?;
        prop_assert!(
            unread.next().is_none(),
            "the host program makes every operation of the agent: {:?}",
            op
        );
        prop_assert!(!receipts.is_empty(), "operation {} logs rows", index);
        prop_assert_eq!(
            &receipts,
            &host_evidence.rows(),
            "the rows of operation {}: {:?}",
            index,
            op
        );
        prop_assert_eq!(
            agent.comparable(),
            host_evidence.comparable(),
            "the charges of operation {}: {:?}",
            index,
            op
        );
        prop_assert_eq!(
            fired(&outcome),
            host_fires,
            "the fires of operation {}",
            index
        );
        prop_assert_eq!(&outcome.reissue, &None, "operation {} re-issues", index);
    }
    prop_assert_eq!(store_bytes(&rig.host).await, store_bytes(&host.space).await);
    Ok(compared)
}

// ─── Example tests ────────────────────────────────────────────────────────────────────────

/// The store keeps every record (F5). Two sends of one value with two random states and two
/// byte-identical sends store four records, each with the `ord` 0. The set has no counter. The
/// view removes the duplicates, and the store does not.
#[tokio::test]
async fn space_set_discipline_duplicates_stay_distinct_records() {
    let rig = Rig::new().await;
    let twin = salted(5, 1, false);
    rig.send(twin.clone()).await;
    rig.send(twin.clone()).await;
    rig.send(salted(5, 2, false)).await;
    rig.send(salted(6, 1, false)).await;
    let log = rig.log().await;
    assert_eq!(labels(&log), vec![
        "produce D",
        "produce D",
        "produce D",
        "produce D"
    ]);
    let stored = produces(&log);
    assert_eq!(stored[0], stored[1], "two equal sends have one identity");
    assert_ne!(
        stored[0], stored[2],
        "another random state, another identity"
    );
    assert_eq!(rig.values().await, vec![
        (5, false),
        (5, false),
        (5, false),
        (6, false)
    ]);
    assert!(counter(&rig.host, &counter_channel(SPACE, &channel()))
        .await
        .is_empty());
    assert_eq!(
        counter(&rig.host, &space_counter_channel(SPACE)).await,
        vec![0]
    );
    assert!(
        labels(&log).iter().all(|label| label.ends_with(" D")),
        "no event touches a counter"
    );
}

/// The view of a set holds one representative for each class (F7, decision 41). Receives of any
/// value drain the set class by class. Each receive picks a class at random, and its fire binds
/// the first member of that class in DR-75 order (decision 101, rule CR-13). A third receive
/// parks. Over the runs the first receive takes each class (decision 102, rule CR-1).
///
/// Changed by decision 102 (rule CR-1). The text before: "Each fire dispatches the first member
/// of its class in canonical order, and a third receive parks."
#[tokio::test]
async fn space_set_discipline_view_dedups_equal_pars() {
    let mut first_classes = BTreeSet::new();
    for _ in 0..PICK_RUNS {
        let rig = Rig::new().await;
        for (value, salt) in [(1, 1), (1, 2), (2, 1), (2, 2), (2, 3)] {
            rig.send(salted(value, salt, false)).await;
        }
        let mut drained = Vec::with_capacity(2);
        for name in ["a", "b"] {
            let before = canonical_records(&rig.host).await;
            let outcome = rig.receive(receiving(name, any())).await;
            assert_eq!(outcome.fires.len(), 1);
            let bound = removed(&outcome, 0);
            let value = record_value(&bound);
            let first = before
                .iter()
                .find(|stored| record_value(&stored.a) == value)
                .expect("the class of the pick is stored");
            assert_eq!(
                bound, first.a,
                "the fire binds the first member of its class in DR-75 order"
            );
            assert!(
                rig.values()
                    .await
                    .iter()
                    .all(|(stored, _)| *stored != value),
                "the class of {value} leaves the set"
            );
            drained.push(value);
        }
        first_classes.insert(drained[0]);
        drained.sort();
        assert_eq!(drained, vec![1, 2], "one fire for each class");
        assert!(rig.receive(receiving("c", any())).await.fires.is_empty());
        assert_eq!(rig.waiters().await, vec!["c".to_string()]);
    }
    assert_eq!(
        first_classes,
        BTreeSet::from([1, 2]),
        "over the runs the first receive takes each class"
    );
}

/// A receive that does not peek fires one consume over `[D]` with the first equal record in DR-75
/// order, under every pick. One K_retire consume over `[D]` then retires each other equal record.
/// The outcome dispatches one result (F3, F8, F20).
///
/// Changed by decision 101 (rule CR-13) and decision 102 (rule CR-1). The text before: "A receive
/// that does not peek fires one consume over `[D; n]` with every equal record, and the outcome
/// dispatches one result (F3, F8, F20)."
#[tokio::test]
async fn space_set_discipline_consume_retires_all_equal_records() {
    let fours: Vec<ProduceOp> = (1..=3).map(|salt| salted(4, salt, false)).collect();
    let mut members = fours.clone();
    members.sort_by_key(record_hash);
    for _ in 0..PICK_RUNS {
        let rig = Rig::new().await;
        for four in &fours {
            rig.send(four.clone()).await;
        }
        rig.send(salted(5, 1, false)).await;
        rig.log().await;
        let outcome = rig.receive(receiving("k", exactly(4))).await;
        assert_eq!(fired(&outcome), vec![delivery("k", &[])]);
        assert_eq!(outcome.fires[0].results.len(), 1, "one dispatched result");
        assert_eq!(
            removed(&outcome, 0),
            record::wrap_datum(0, &members[0].data),
            "the fire binds the first 4 in DR-75 order"
        );
        assert_eq!(labels(&rig.log().await), vec![
            "consume D",
            "comm D",
            "consume D",
            "comm D",
            "consume D",
            "comm D"
        ]);
        assert_eq!(rig.values().await, vec![(5, false)]);
    }
}

/// The COMMs of a class fire list every member, the first member in DR-75 order first (F9). The
/// fire binds that member, and one K_retire binds each other member (decision 101, rule CR-13).
/// Each consume lists the data channel once, with no peek.
///
/// Changed by decision 101 (rule CR-13). The text before: "The COMM of a class fire lists the
/// produce of every member, the representative first (F9). Its consume lists the data channel
/// once for each member, with no peek."
#[tokio::test]
async fn space_set_discipline_retire_comm_lists_every_member() {
    let members = ordered_sends(&[(3, false), (3, false), (3, false)]);
    let receive = receiving("k", exactly(3));
    let expected: Vec<Vec<Blake2b256Hash>> = members
        .iter()
        .map(|member| vec![record_hash(member)])
        .collect();
    let mut expected_consumes = Vec::with_capacity(members.len());
    expected_consumes.push(Consume::create(
        &vec![data()],
        &vec![receive.pattern.clone()],
        &parked(&receive),
        false,
    ));
    expected_consumes.extend(
        members[1..]
            .iter()
            .map(|member| receive_retire_consume(&receive, &record_hash(member))),
    );
    let data_hash = stable_hash_provider::hash(&data());
    for _ in 0..PICK_RUNS {
        let rig = Rig::new().await;
        for member in &members {
            rig.send(member.clone()).await;
        }
        rig.send(salted(9, 1, false)).await;
        rig.log().await;
        rig.receive(receive.clone()).await;
        let log = rig.log().await;
        let log_comms = comms(&log);
        let listed: Vec<Vec<Blake2b256Hash>> = log_comms
            .iter()
            .map(|comm| {
                comm.produces
                    .iter()
                    .map(|produce| produce.hash.clone())
                    .collect()
            })
            .collect();
        assert_eq!(
            listed, expected,
            "every member, the first in DR-75 order first"
        );
        for comm in &log_comms {
            assert!(comm.peeks.is_empty());
            assert_eq!(comm.consume.channel_hashes, vec![data_hash.clone()]);
        }
        assert_eq!(
            log_comms
                .iter()
                .map(|comm| comm.consume.clone())
                .collect::<Vec<Consume>>(),
            expected_consumes,
            "the fire over [D], then the K_retire consumes of the receive"
        );
        assert_eq!(rig.values().await, vec![(9, false)]);
    }
}

/// A peek binds its pick alone. Its fire removes the record, as the host COMM does, and the same
/// operation sends the record again with its identity and its own seal. No K_retire runs,
/// and the other members of the class stay (decision 45, Rule E). Play picks at random (decision
/// 102, rule CR-1), so over the runs the peek binds each member.
///
/// Changed by decision 102 (rule CR-1). The text before: "A peek binds the representative alone."
#[tokio::test]
async fn space_set_discipline_peek_restores_representative() {
    let mut first = salted(7, 1, false);
    first.data.seal = Some(seal(2));
    let mut second = salted(7, 2, false);
    second.data.seal = Some(seal(3));
    let members = [first, second];
    let mut peeked = BTreeSet::new();
    for _ in 0..PICK_RUNS {
        let rig = Rig::new().await;
        for member in &members {
            rig.send(member.clone()).await;
        }
        rig.log().await;
        let peek = ConsumeOp {
            stored: Some(seal(4)),
            ..peeking(receiving("p", any()))
        };
        let outcome = rig.receive(peek).await;
        assert_eq!(fired(&outcome), vec![delivery("p", &[7])]);
        let picked = removed(&outcome, 0);
        let member = members
            .iter()
            .find(|member| record::wrap_datum(0, &member.data) == picked)
            .expect("the peek binds a member");
        assert_eq!(outcome.reissue, None);
        let log = rig.log().await;
        assert_eq!(labels(&log), vec!["consume D", "comm D peek", "produce D"]);
        assert_eq!(
            produces(&log)[0].hash,
            record_hash(member),
            "the second send has the identity and the seal of the pick, not the seal of the peek"
        );
        assert_eq!(rig.values().await, vec![(7, false), (7, false)]);
        peeked.insert(record_hash(member));
    }
    assert_eq!(
        peeked,
        members.iter().map(record_hash).collect::<BTreeSet<_>>(),
        "over the runs the peek binds each member"
    );
}

/// The second send of a peeked record is offered to the waiters first. When it fires a guarded
/// waiter that does not peek, that fire retires the rest of the class with K_retire (decision 37,
/// decision 45). Play picks at random (decision 102, rule CR-1). So the test starts on a rig
/// where the pick of the waiter met the 1 ([`parked_by_a_refused_pick`]). Over the runs the peek
/// binds each 2.
///
/// Changed by decision 102 (rule CR-1). The text before: "The second send of a peeked
/// representative is offered to the waiters first."
#[tokio::test]
async fn space_set_discipline_peek_restore_reoffer_retires_class() {
    let sends = ordered_sends(&[(1, false), (2, false), (2, false)]);
    let waiter = guarded(receiving("w", any()), equals(2));
    let mut peeked = BTreeSet::new();
    for _ in 0..PICK_RUNS {
        let Parked { rig, .. } = parked_by_a_refused_pick(&sends, &waiter).await;
        rig.log().await;
        let outcome = rig.receive(peeking(receiving("p", exactly(2)))).await;
        assert_eq!(fired(&outcome), vec![
            delivery("p", &[]),
            delivery("w", &[2])
        ]);
        assert_eq!(outcome.reissue, None);
        let picked = removed(&outcome, 0);
        let (pick, other) = match picked == record::wrap_datum(0, &sends[1].data) {
            true => (&sends[1], &sends[2]),
            false => (&sends[2], &sends[1]),
        };
        assert_eq!(
            picked,
            record::wrap_datum(0, &pick.data),
            "the peek binds a 2"
        );
        let log = rig.log().await;
        assert_eq!(labels(&log), vec![
            "consume D",
            "comm D peek",
            "produce D",
            "comm D",
            "consume D",
            "comm D"
        ]);
        assert_eq!(
            produces(&log)[0].hash,
            record_hash(pick),
            "the second send has the identity of the pick"
        );
        assert_eq!(
            consumes(&log)[1],
            retire_consume(&record::wrap_datum(0, &pick.data), &record_hash(other)),
            "the second send of the peeked 2 retires the other 2"
        );
        assert_eq!(rig.values().await, vec![(1, false)]);
        assert!(rig.waiters().await.is_empty());
        peeked.insert(record_hash(pick));
    }
    assert_eq!(
        peeked,
        BTreeSet::from([record_hash(&sends[1]), record_hash(&sends[2])]),
        "over the runs the peek binds each 2"
    );
}

/// The members of a class bind in DR-75 order, whatever the insertion order (decision 41). The
/// fire binds the first member, and the K_retire COMMs of a class follow the DR-75 order. This is
/// true for the K_retire of a receive (decision 101, rule CR-13) and of a send.
///
/// Changed by decision 101 (rule CR-13) and decision 102 (rule CR-1). The text before: "The
/// members of a class bind in canonical order, whatever the insertion order (decision 41). The
/// K_retire COMMs of a class follow the canonical order too."
#[tokio::test]
async fn space_set_discipline_members_in_canonical_order() {
    let members = ordered_sends(&[(3, false), (3, false), (3, false)]);
    let receive = receiving("k", exactly(3));
    let expected_retires: Vec<Consume> = members[1..]
        .iter()
        .map(|member| receive_retire_consume(&receive, &record_hash(member)))
        .collect();
    for _ in 0..PICK_RUNS {
        let rig = Rig::new().await;
        for member in members.iter().rev() {
            rig.send(member.clone()).await;
        }
        rig.log().await;
        let outcome = rig.receive(receive.clone()).await;
        assert_eq!(
            removed(&outcome, 0),
            record::wrap_datum(0, &members[0].data)
        );
        let log = rig.log().await;
        let listed: Vec<Vec<Blake2b256Hash>> = comms(&log)
            .iter()
            .map(|comm| {
                comm.produces
                    .iter()
                    .map(|produce| produce.hash.clone())
                    .collect()
            })
            .collect();
        assert_eq!(
            listed,
            members
                .iter()
                .map(|member| vec![record_hash(member)])
                .collect::<Vec<_>>()
        );
        assert_eq!(
            consumes(&log)[1..].to_vec(),
            expected_retires,
            "the K_retire consumes of the receive, in DR-75 order"
        );
    }

    let stored = ordered_sends(&[(1, false), (3, false), (3, false), (3, false)]);
    let reversed: Vec<ProduceOp> = stored.iter().rev().cloned().collect();
    let Parked { rig, .. } =
        parked_by_a_refused_pick(&reversed, &guarded(receiving("w", any()), equals(3))).await;
    rig.log().await;
    let incoming = salted(3, 1_000, false);
    rig.send(incoming.clone()).await;
    let log = rig.log().await;
    let retired: Vec<Consume> = consumes(&log);
    let element = record::wrap_datum(0, &incoming.data);
    let expected: Vec<Consume> = stored[1..]
        .iter()
        .map(|member| retire_consume(&element, &record_hash(member)))
        .collect();
    assert_eq!(
        retired, expected,
        "one K_retire for each member, in canonical order"
    );
    assert_eq!(rig.values().await, vec![(1, false)]);
}

/// A class with a persistent member stays in the set. The fire binds the first member in DR-75
/// order, the persistent 6, under every pick, and keeps it. The K_retire of the receive retires
/// the other 6, and a later receive finds the class again (CR-9, decision 101 rule CR-13).
///
/// Changed by decision 101 (rule CR-13) and decision 102 (rule CR-1). The text before: "The class
/// fire binds the persistent member with the others and keeps it, and a later receive finds the
/// class again."
#[tokio::test]
async fn space_set_discipline_persistent_member_keeps_class() {
    let sends = ordered_sends(&[(6, true), (6, false)]);
    let receive = receiving("a", exactly(6));
    for _ in 0..PICK_RUNS {
        let rig = Rig::new().await;
        for send in &sends {
            rig.send(send.clone()).await;
        }
        rig.log().await;
        let outcome = rig.receive(receive.clone()).await;
        assert_eq!(fired(&outcome), vec![delivery("a", &[])]);
        assert_eq!(
            removed(&outcome, 0),
            record::wrap_datum(0, &sends[0].data),
            "the fire binds the persistent 6, the first in DR-75 order"
        );
        assert!(outcome.fires[0].results[0].persistent);
        let log = rig.log().await;
        assert_eq!(labels(&log), vec![
            "consume D",
            "comm D",
            "consume D",
            "comm D"
        ]);
        assert_eq!(
            consumes(&log)[1],
            receive_retire_consume(&receive, &record_hash(&sends[1])),
            "the K_retire of the receive retires the other 6"
        );
        assert_eq!(rig.values().await, vec![(6, true)]);
        let outcome = rig.receive(receiving("b", exactly(6))).await;
        assert_eq!(fired(&outcome), vec![delivery("b", &[])]);
        assert!(outcome.fires[0].results[0].persistent);
        assert_eq!(rig.values().await, vec![(6, true)], "the class stays");
    }
}

/// A class fire touches its own class only: the other classes keep every member.
#[tokio::test]
async fn space_set_discipline_distinct_classes_unaffected() {
    let rig = Rig::new().await;
    for (value, salt) in [(1, 1), (1, 2), (2, 1), (2, 2), (3, 1), (3, 2), (3, 3)] {
        rig.send(salted(value, salt, false)).await;
    }
    rig.receive(receiving("k", exactly(2))).await;
    assert_eq!(rig.values().await, vec![
        (1, false),
        (1, false),
        (3, false),
        (3, false),
        (3, false)
    ]);
}

/// The class key depends on the payload only (F5). Two records of one value with other random
/// states and other seals are one class. A receive binds one of them and retires the other
/// (decision 101, rule CR-13).
#[tokio::test]
async fn space_set_discipline_key_ignores_random_state_and_seal() {
    let rig = Rig::new().await;
    let mut first = salted(9, 1, false);
    first.data.seal = Some(seal(1));
    let mut second = salted(9, 2, false);
    second.data.seal = Some(seal(2));
    assert_ne!(first.data, second.data, "two different records");
    assert_eq!(set_key(&first.data.pars), set_key(&second.data.pars));
    rig.send(first).await;
    rig.send(second).await;
    rig.log().await;
    rig.receive(receiving("k", exactly(9))).await;
    assert_eq!(labels(&rig.log().await), vec![
        "consume D",
        "comm D",
        "consume D",
        "comm D"
    ]);
    assert!(rig.values().await.is_empty(), "one class leaves at once");
}

/// The key frames the count of the elements and the length of each element (F5, F6). So
/// payloads that differ in arity, in the order of their elements or in their nesting are other
/// classes.
#[tokio::test]
async fn space_set_discipline_key_length_prefix_no_collision() {
    let pair = vec![int(1), int(2)];
    let key = set_key(&pair).expect("a key");
    let mut expected = 2u64.to_be_bytes().to_vec();
    for element in &pair {
        let bytes = bincode::serialize(&ParSortMatcher::sort_match(element).term)
            .expect("a Par serializes");
        expected.extend_from_slice(&(bytes.len() as u64).to_be_bytes());
        expected.extend_from_slice(&bytes);
    }
    assert_eq!(key, expected, "the count, then each length and its bytes");
    assert_eq!(&key[..LENGTH_BYTES], &2u64.to_be_bytes());
    let nested = Par {
        exprs: vec![Expr {
            expr_instance: Some(ExprInstance::EListBody(EList {
                ps: pair.clone(),
                ..EList::default()
            })),
        }],
        ..Par::default()
    };
    let payloads = [
        pair.clone(),
        vec![int(2), int(1)],
        vec![int(1)],
        vec![int(2)],
        vec![nested.clone()],
    ];
    let keys: BTreeSet<Vec<u8>> = payloads
        .iter()
        .map(|payload| set_key(payload).expect("a key"))
        .collect();
    assert_eq!(
        keys.len(),
        payloads.len(),
        "every payload is a class of its own"
    );

    let rig = Rig::new().await;
    rig.send(send_pars(pair.clone(), 1)).await;
    rig.send(send_pars(pair.clone(), 2)).await;
    for (salt, payload) in payloads.iter().enumerate().skip(1) {
        rig.send(send_pars(payload.clone(), 10 + salt as u64)).await;
    }
    rig.log().await;
    rig.receive(receiving("k", literal(pair.clone()))).await;
    assert_eq!(labels(&rig.log().await), vec![
        "consume D",
        "comm D",
        "consume D",
        "comm D"
    ]);
    let mut left: Vec<Vec<Par>> = rig
        .records()
        .await
        .iter()
        .map(|stored| {
            record::unwrap_datum(&stored.a)
                .expect("a record")
                .datum
                .pars
        })
        .collect();
    left.sort_by_key(|pars| format!("{pars:?}"));
    let mut expected_left: Vec<Vec<Par>> = payloads[1..].to_vec();
    expected_left.sort_by_key(|pars| format!("{pars:?}"));
    assert_eq!(left, expected_left, "only the class of (1, 2) leaves");
}

/// A term at the nesting limit is a member like any other, because the host sorts any depth
/// (DR-131 removed the limit with host work). ca-canary bounds every stored term at
/// [`MAX_NESTING_DEPTH`] levels of `Par` (`nesting::check_nesting`). The envelope of a datum
/// record is a separate `Par` before the payload (`record::wrap_datum`), so a set stores a payload
/// of [`MAX_NESTING_DEPTH`] levels. Each path that computes a set key takes that payload: the
/// store of a send, the retire of a fire, the class receive and the fire of a send of the deep
/// payload. A payload one level deeper fails the nesting check of the first row with
/// `NestingLimitExceeded` (step 1 of R.4 of the replay design, cost mapping C1.1). The check
/// comes before CHECK-READY, so the failed job logs and stores nothing. The encode and the drop of
/// a deep term recurse once for each level, so the test runs on a thread with a large stack.
///
/// Changed by the base change to ca-canary: the deep payload has [`MAX_NESTING_DEPTH`] levels,
/// not 261, and a payload one level deeper fails. The nesting limit of ca-canary is below the old
/// depth limit of the metered sorter (256 levels), so no stored term is deeper than that limit.
#[test]
fn space_set_discipline_deep_term_is_a_member() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| tokio_runtime().block_on(deep_term_member()))
        .expect("a test thread starts")
        .join()
        .expect("the deep-term test passes");
}

/// A list nested `depth` levels deep around the integer 0.
fn nested_list(depth: usize) -> Par {
    let mut par = int(0);
    for _ in 0..depth {
        par = Par {
            exprs: vec![Expr {
                expr_instance: Some(ExprInstance::EListBody(EList {
                    ps: vec![par],
                    ..EList::default()
                })),
            }],
            ..Par::default()
        };
    }
    par
}

/// The body of [`space_set_discipline_deep_term_is_a_member`].
async fn deep_term_member() {
    let deep = send_pars(vec![nested_list(MAX_NESTING_DEPTH - 1)], 1);
    let rig = Rig::new().await;
    rig.send(deep.clone()).await;
    assert_eq!(
        rig.records().await.len(),
        1,
        "the set stores the deep record"
    );
    // A send of 5 fires the waiter for 5, which does not peek, so RETIRE-CLASS reads the key of
    // every stored member candidate, the deep record among them.
    rig.receive(receiving("w", exactly(5))).await;
    let fired = rig.send(send_pars(vec![int(5)], 2)).await;
    assert_eq!(fired.fires.len(), 1, "the send of 5 fires its waiter");
    // The class receive computes the key of the deep record and takes its class.
    let taken = rig.receive(receiving("u", any())).await;
    assert_eq!(
        taken.fires.len(),
        1,
        "the receive takes the class of the deep record"
    );
    assert!(
        rig.records().await.is_empty(),
        "the class of the deep record leaves the set"
    );
    // The send of the deep payload computes the key of its own class before it fires the waiter
    // that parks on the empty set.
    let empty = Rig::new().await;
    empty
        .receive(ConsumeOp {
            pattern: literal(deep.data.pars.clone()),
            ..receiving("d", any())
        })
        .await;
    assert_eq!(empty.waiters().await, vec!["d".to_string()]);
    let delivered = empty.send(send_pars(deep.data.pars.clone(), 3)).await;
    assert_eq!(
        delivered.fires.len(),
        1,
        "the send of the deep payload fires the waiter"
    );
    // A payload one level deeper fails the nesting check of its first row before CHECK-READY.
    let deeper = Rig::new().await;
    assert_eq!(
        deeper
            .run(SpaceOp::Produce(send_pars(
                vec![nested_list(MAX_NESTING_DEPTH)],
                4
            )))
            .await,
        Err(SpaceError::Host(RSpaceError::NestingLimitExceeded {
            limit: MAX_NESTING_DEPTH
        })),
        "a payload one level deeper fails the nesting check"
    );
    assert!(deeper.log().await.is_empty(), "the failed job logs nothing");
    assert!(
        deeper.records().await.is_empty(),
        "the failed job stores nothing"
    );
}

/// The case of readiness review S3 (decision 37). A guarded waiter parks while a stored member
/// passes its guard, because the guard is checked once, on the class of its pick. A later send of
/// an equal member fires the waiter with the incoming member. K_retire then retires the stored
/// member, so the class leaves the set.
///
/// Changed by decision 102 (rule CR-1): play picks at random, so the test starts on a rig where
/// the pick of the waiter met the 1 ([`parked_by_a_refused_pick`]). The text before: "...because
/// the guard is checked once on its first spatial match."
#[tokio::test]
async fn space_set_discipline_guarded_waiter_then_equal_send_retires_class() {
    let waiter = guarded(receiving("w", any()), equals(2));
    let stored = ordered_sends(&[(1, false), (2, false)]);
    let incoming = salted(2, 1_000, false);
    let script = [
        SpaceOp::Produce(stored[0].clone()),
        SpaceOp::Produce(stored[1].clone()),
        SpaceOp::Consume(waiter.clone()),
        SpaceOp::Produce(incoming.clone()),
    ];
    let Parked { rig, mut outcomes } = parked_by_a_refused_pick(&stored, &waiter).await;
    outcomes.push(rig.run(script[3].clone()).await.expect("the script plays"));
    assert!(outcomes[2].fires.is_empty(), "the guard refuses its pick 1");
    assert_eq!(fired(&outcomes[3]), vec![delivery("w", &[2])]);
    assert_eq!(rig.values().await, vec![(1, false)]);
    assert!(rig.waiters().await.is_empty());
    let Checkpoint { log, .. } = rig.host.create_checkpoint().await.expect("a checkpoint");
    let last = &log[log.len() - 4..];
    assert_eq!(labels(last), vec![
        "produce D",
        "comm D",
        "consume D",
        "comm D"
    ]);
    let retire = retire_consume(
        &record::wrap_datum(0, &incoming.data),
        &record_hash(&stored[1]),
    );
    assert_eq!(last[2], Event::IoEvent(IOEvent::Consume(retire.clone())));
    let Event::Comm(comm) = &last[3] else {
        panic!("the retire COMM")
    };
    assert_eq!(comm.consume, retire);
    assert_eq!(
        comm.produces
            .iter()
            .map(|produce| produce.hash.clone())
            .collect::<Vec<_>>(),
        vec![record_hash(&stored[1])],
        "the retire binds the stored 2"
    );
}

/// The shape of RETIRE-CLASS: one K_retire consume over `[D]` for each stored non-persistent
/// member, in canonical order. Each retire has the retire pattern and the source hash of its
/// member as its body. It has the random state of the element under `RandomPurpose::Retire`, the
/// stored seal of the send and no peek. Its COMM binds its member. A persistent member stays, and
/// the retires are not dispatched.
#[tokio::test]
async fn space_set_discipline_produce_fire_retire_events_shape() {
    let stored = ordered_sends(&[(1, false), (2, false), (2, false), (2, true)]);
    // Changed by decision 102 (rule CR-1): the waiter parks on a fresh rig where its pick meets 1.
    let Parked { rig, .. } =
        parked_by_a_refused_pick(&stored, &guarded(receiving("w", any()), equals(2))).await;
    rig.log().await;
    let mut incoming = salted(2, 1_000, false);
    incoming.data.seal = Some(seal(9));
    let outcome = rig.send(incoming.clone()).await;
    assert_eq!(outcome.fires.len(), 1, "the retires are not dispatched");
    let log = rig.log().await;
    assert_eq!(labels(&log), vec![
        "produce D",
        "comm D",
        "consume D",
        "comm D",
        "consume D",
        "comm D"
    ]);
    let element = record::wrap_datum(0, &incoming.data);
    let expected: Vec<Consume> = stored[1..3]
        .iter()
        .map(|member| retire_consume(&element, &record_hash(member)))
        .collect();
    assert_eq!(consumes(&log), expected);
    let retires: Vec<COMM> = comms(&log)[1..].to_vec();
    for (comm, member) in retires.iter().zip(&stored[1..3]) {
        assert!(comm.peeks.is_empty());
        assert!(!comm.consume.persistent);
        assert_eq!(
            comm.produces
                .iter()
                .map(|produce| produce.hash.clone())
                .collect::<Vec<_>>(),
            vec![record_hash(member)]
        );
    }
    let continuation = retire_continuation(
        &record_hash(&stored[1]),
        &RandomPurpose::Retire.derive(&Blake2b512Random::from_bytes(&incoming.data.random_state)),
        Some(seal(9)),
    );
    assert_eq!(continuation.seal, Some(seal(9)));
    assert_eq!(continuation.guard, None);
    assert_eq!(rig.values().await, vec![(1, false), (2, true)]);
}

/// Waiters are equal only when they are byte-identical (F14). Two receives with one pattern and
/// two random states park two waiters. A byte-identical receive parks a third waiter, a copy of
/// the second (F14 `park_always_adds`). A send fires one of the three and removes one copy. Play
/// picks the waiter at random (decision 102, rule CR-1), so over the runs the send fires each of
/// the two identities. A run fires the identity of `receives[1]` with probability 1/3 or more,
/// so all [`PICK_RUNS`] runs miss it with probability at most (2/3)^64, about 5.4·10^-12.
///
/// Changed by decision 102 (rule CR-1). The text before: "A send fires one of them, the first in
/// canonical order."
///
/// Changed by the base change to ca-canary: the hot store of ca-canary keeps every issued
/// continuation, a byte-identical one included (commit c9a4c3245). So the byte-identical receive
/// parks a third waiter, and two waiters remain after the send.
#[tokio::test]
async fn space_set_discipline_equal_receives_stay_two_waiters() {
    let receives = ordered_receives(vec![receiving("w", any()), receiving("w", any())]);
    assert_eq!(receives[0].pattern, receives[1].pattern);
    assert_ne!(waiter_hash(&receives[0]), waiter_hash(&receives[1]));
    let waiters: BTreeSet<Blake2b256Hash> = receives.iter().map(waiter_hash).collect();
    let mut fired_waiters = BTreeSet::new();
    for _ in 0..PICK_RUNS {
        let rig = Rig::new().await;
        rig.receive(receives[1].clone()).await;
        rig.receive(receives[0].clone()).await;
        assert_eq!(rig.waiters().await, vec!["w".to_string(), "w".to_string()]);
        rig.receive(receives[0].clone()).await;
        assert_eq!(
            rig.waiters().await,
            vec!["w".to_string(), "w".to_string(), "w".to_string()],
            "a byte-identical park parks a third waiter"
        );
        rig.log().await;
        rig.send(salted(1, 1, false)).await;
        let log = rig.log().await;
        let [comm] = comms(&log).try_into().expect("one COMM");
        assert!(
            waiters.contains(&comm.consume.hash),
            "the send fires one of the waiters"
        );
        assert_eq!(
            rig.waiters().await,
            vec!["w".to_string(), "w".to_string()],
            "the fire removes one copy"
        );
        fired_waiters.insert(comm.consume.hash.clone());
    }
    assert_eq!(
        fired_waiters, waiters,
        "over the runs the send fires each waiter"
    );
}

/// After a checkpoint and a reset, the store holds the records in the order of the history. The
/// agent makes the same class fire and reaches the same root.
///
/// Added by decision 102 (rule CR-1): the receives take the class of 1. The fire binds the first
/// 1 in DR-75 order under every pick (rule CR-13). A receive of any value picks its class at
/// random, so after the reset its fire can take another class.
#[tokio::test]
async fn space_set_discipline_checkpoint_restart() {
    let first_one = (1..=3)
        .map(|salt| salted(1, salt, false))
        .min_by_key(record_hash)
        .expect("three sends of 1");
    for _ in 0..PICK_RUNS {
        let rig = Rig::new().await;
        for (value, salt) in [(1, 1), (2, 1), (1, 2), (3, 1), (1, 3)] {
            rig.send(salted(value, salt, false)).await;
        }
        let start = rig
            .host
            .create_checkpoint()
            .await
            .expect("a checkpoint")
            .root;
        let first = rig.receive(receiving("a", exactly(1))).await;
        let first_removed = removed(&first, 0);
        assert_eq!(
            first_removed,
            record::wrap_datum(0, &first_one.data),
            "the fire binds the first 1 in DR-75 order"
        );
        let after = rig
            .host
            .create_checkpoint()
            .await
            .expect("a checkpoint")
            .root;
        rig.host
            .reset(&start)
            .await
            .expect("the reset to the start");
        assert_eq!(rig.values().await.len(), 5);
        let again = rig.receive(receiving("a", exactly(1))).await;
        assert_eq!(fired(&again), fired(&first));
        assert_eq!(
            removed(&again, 0),
            first_removed,
            "the choice does not depend on the list order"
        );
        assert_eq!(
            rig.host
                .create_checkpoint()
                .await
                .expect("a checkpoint")
                .root,
            after
        );
    }
}

/// The script of the replay test. It stores the record 1, two records of 2 and two equal records
/// of 5, and it runs a guarded receive `g`. A peek of 2 follows. When `g` parks, the second send
/// of the peek fires `g` and retires the other 2. A receive takes a 5 and retires the other 5, and
/// a peek stores its record again. Then come parks, a persistent send that fires and is stored,
/// and a persistent receive that drains a class and parks. A divergent pair ends the script. When
/// `g` parks, the operations make the fires of [`REPLAY_FIRES`].
fn replay_script() -> Vec<SpaceOp> {
    let sends = ordered_sends(&[(1, false), (2, false), (2, false), (5, false)]);
    vec![
        SpaceOp::Produce(sends[0].clone()),
        SpaceOp::Produce(sends[1].clone()),
        SpaceOp::Produce(sends[2].clone()),
        SpaceOp::Produce(sends[3].clone()),
        SpaceOp::Produce(sends[3].clone()),
        SpaceOp::Consume(guarded(receiving("g", any()), equals(2))),
        SpaceOp::Consume(peeking(receiving("p", exactly(2)))),
        SpaceOp::Consume(receiving("a", exactly(5))),
        SpaceOp::Consume(peeking(receiving("q", any()))),
        SpaceOp::Consume(receiving("t", exactly(7))),
        SpaceOp::Consume(guarded(receiving("refuses", any()), refusing())),
        SpaceOp::Produce(salted(7, 1, true)),
        SpaceOp::Consume(persisting(receiving("drain", exactly(1)))),
        SpaceOp::Produce(salted(1, 9, true)),
    ]
}

/// The fires of each operation of [`replay_script`] in a play where the guarded receive `g`
/// parks. The receive `g` parks when its random pick is the record 1 or a record 5. The peek of a
/// 2 and its second send fire `p` and `g` and retire the other 2. The receive `a` takes a 5 and
/// retires the other 5. The peek `q` takes 1 and stores it again. The persistent 7 fires `t` and
/// is stored. The drain takes 1 and parks, and the last persistent 1 fires the drain as a
/// divergent pair.
const REPLAY_FIRES: [usize; 14] = [0, 0, 0, 0, 0, 0, 2, 1, 1, 0, 0, 1, 1, 1];

/// Runs the replay script on `rig`.
async fn run_replay_script(rig: &Rig) -> Result<Vec<SpaceOutcome>, SpaceError> {
    let script = replay_script();
    let mut outcomes = Vec::with_capacity(script.len());
    for op in script {
        outcomes.push(rig.run(op).await?);
    }
    Ok(outcomes)
}

/// Replay stages the transactions of play: equal outcomes, every recorded COMM paired (the
/// K_retire COMMs included), and the root of play. A replay without the log applies nothing, and
/// its first job waits on a dormant ticket.
///
/// Restored by the base change to ca-canary (plan M6 step 1) from 6bf10a721.
///
/// Changed: play picks records and waiters at random (decision 102, rule CR-1). So the test plays
/// on fresh spaces until `g` parks, and then the fires of [`REPLAY_FIRES`] hold. Each try parks
/// with a chance of 3/5, so all [`PARK_TRIES`] tries fire with a chance of `(2/5)^128`, about
/// `1.2·10^-51`. Replay follows the picks of play, because it puts the recorded candidates first
/// (rule CR-4).
///
/// Changed: a receive fires over `[D]` and retires each other member of its class with a K_retire
/// (decision 101, rule CR-13). So the test finds the K_retire COMM of `a` in the log, in place of
/// a class fire over `[D; 2]`.
///
/// Changed: the negative control. A job whose first event has no row in the log gets a dormant
/// ticket and applies nothing (rule R1). `check_replay_data` reports the parked ticket (base edit
/// E4).
#[tokio::test]
async fn space_set_discipline_replay_equal() {
    let mut kept = None;
    for _ in 0..PARK_TRIES {
        let (play, replay) = play_and_replay().await;
        let play_rig = Rig::over(play.clone(), &budget()).await;
        let start = play
            .create_checkpoint()
            .await
            .expect("a checkpoint after the creation")
            .root;
        let played = run_replay_script(&play_rig)
            .await
            .expect("the script plays");
        match played[5].fires.len() {
            0 => {
                kept = Some((play, replay, start, played));
                break;
            }
            1 => {}
            count => panic!("the guarded receive fires once or parks, not {count} times"),
        }
    }
    let (play, replay, start, played) = kept.expect("one of the tries parks the guarded receive");
    assert_eq!(
        played
            .iter()
            .map(|outcome| outcome.fires.len())
            .collect::<Vec<usize>>(),
        REPLAY_FIRES.to_vec()
    );
    assert_eq!(
        played
            .last()
            .and_then(|outcome| outcome.reissue.as_ref())
            .map(|reissue| reissue.cause),
        Some(ReissueCause::DivergentPair)
    );
    let Checkpoint { root, log } = play.create_checkpoint().await.expect("a checkpoint");
    let sends = ordered_sends(&[(1, false), (2, false), (2, false), (5, false)]);
    let retire = receive_retire_consume(&receiving("a", exactly(5)), &record_hash(&sends[3]));
    assert!(
        log.iter()
            .any(|event| matches!(event, Event::Comm(comm) if comm.consume == retire)),
        "the log holds the K_retire COMM of the receive `a`"
    );
    replay
        .rig_and_reset(start.clone(), log)
        .await
        .expect("the replay rigs the play log");
    let replay_rig = Rig {
        host: play.clone(),
        env: env_over(replay.clone(), &budget()),
    };
    let replayed = run_replay_script(&replay_rig)
        .await
        .expect("the script replays");
    assert_eq!(replayed, played);
    replay
        .check_replay_data()
        .await
        .expect("every recorded COMM is paired");
    assert_eq!(
        replay.create_checkpoint().await.expect("a checkpoint").root,
        root
    );
    replay
        .rig_and_reset(start.clone(), Vec::new())
        .await
        .expect("the replay rigs an empty log");
    let ticket = match replay_rig.run(replay_script().remove(0)).await {
        Err(SpaceError::Substrate(SpaceTxnError::NotReady(ticket))) => ticket,
        other => panic!("negative control: a job without its record waits: {other:?}"),
    };
    let dormant = format!("{ticket:?}");
    assert!(dormant.contains("position: None"), "{dormant}");
    assert_eq!(
        replay.create_checkpoint().await.expect("a checkpoint").root,
        start,
        "the job applies nothing"
    );
    assert!(matches!(
        replay_rig.env.store.park(ticket, Box::new(|| ())),
        Ok(ParkOutcome::Parked)
    ));
    assert_eq!(
        replay.check_replay_data().await,
        Err(RSpaceError::UnusedCommEvent {
            leftover_count: 1,
            leftover: vec![dormant]
        })
    );
}

/// Added by R.10 of the replay design: twin offers and the retire of their class replay in every
/// order of the five jobs (item A3). Two offers of 5 have one identity, and a third offer of 5 has
/// another. A receive of 5 fires on one member and retires the other two. A later offer of 6
/// stays. Each of the 120 orders shows what play showed for each job.
#[tokio::test]
async fn space_set_twin_offers_and_retire_replay_in_every_order() {
    let twin = salted(5, 1, false);
    let script = vec![
        SpaceOp::Produce(twin.clone()),
        SpaceOp::Produce(salted(5, 2, false)),
        SpaceOp::Produce(twin),
        SpaceOp::Consume(receiving("k", exactly(5))),
        SpaceOp::Produce(salted(6, 1, false)),
    ];
    let (play_space, replay_space) = play_and_replay().await;
    Rig::over(play_space.clone(), &budget()).await;
    let replayed = replay_order::replay_in_orders(
        &Set::default(),
        &play_space,
        &replay_space,
        &script,
        &replay_order::permutations(script.len()),
    )
    .await;
    let receive = replayed
        .shown
        .get(&replay_order::JobId { op: 3, round: 0 })
        .expect("the receive ends");
    assert_eq!(
        receive.0.as_ref().map(fired).expect("the receive commits"),
        vec![delivery("k", &[])]
    );
    let data_hash = stable_hash_provider::hash(&data());
    let data_comms = replayed
        .log
        .iter()
        .filter(|event| match event {
            Event::Comm(comm) => comm.consume.channel_hashes == [data_hash.clone()],
            Event::IoEvent(_) => false,
        })
        .count();
    assert_eq!(data_comms, 3, "one fire and two K_retire COMMs over [D]");
    assert_eq!(values_on(&play_space, &data()).await, vec![6]);
    assert!(
        replayed.drives.iter().any(|drive| drive.parks > 0),
        "an order parks a job"
    );
}

/// A replay whose log lacks a COMM of a set operation does not reproduce play. Without the COMM
/// of a receive, the receive parks, and the next send waits for the K_retire rows of the receive.
/// Without the K_retire COMM of a send, the send keeps the fire before it (D6), and its record
/// ends with a cut ticket. The revert of the soft checkpoint of the deploy restores the state.
/// The full log replays to the root of play.
///
/// Restored by the base change to ca-canary (plan M6 step 1) from 6bf10a721.
///
/// Changed: a receive fires over `[D]` and retires each other member of its class with a K_retire
/// (decision 101, rule CR-13). So the COMM of the receive `k` names the data channel once.
///
/// Changed: replay fires only the recorded COMMs (rule R5). So the receive without its COMM parks,
/// and no `ReplayDivergence` occurs. `check_replay_data` reports three unused events of the log
/// (base edit E4).
///
/// Changed: a job waits while a position below its first row that names one of its lock keys is
/// unused (rule R2). So the send after that receive waits, with a ticket at its first row.
///
/// Changed: a fire whose row is a stored row ends the record of its job (rule R3). So the send
/// without its K_retire COMM ends with `RecordCut`, and `check_replay_data` reports its cut ticket.
///
/// Changed: play picks the record of the guarded receive `w` at random (decision 102, rule CR-1).
/// So the setup plays on fresh spaces until `w` parks. Each try parks with a chance of 3/4, so all
/// [`PARK_TRIES`] tries fire with a chance of `2^-256`.
#[tokio::test]
async fn space_set_discipline_rejected_replay_root_unchanged() {
    let stored = ordered_sends(&[(1, false), (2, false), (2, false), (3, false)]);
    let waiter = guarded(receiving("w", any()), equals(3));
    let mut kept = None;
    for _ in 0..PARK_TRIES {
        let (play, replay) = play_and_replay().await;
        let play_rig = Rig::over(play.clone(), &budget()).await;
        for send in &stored {
            play_rig.send(send.clone()).await;
        }
        match play_rig.receive(waiter.clone()).await.fires.len() {
            0 => {
                kept = Some((play, replay, play_rig));
                break;
            }
            1 => {}
            count => panic!("the guarded receive fires once or parks, not {count} times"),
        }
    }
    let (play, replay, play_rig) = kept.expect("one of the tries parks the guarded receive");
    assert_eq!(play_rig.waiters().await, vec!["w".to_string()], "w parks");
    let start = play.create_checkpoint().await.expect("a checkpoint").root;
    let class_receive = receiving("k", exactly(2));
    let class_fire = play_rig.receive(class_receive.clone()).await;
    assert_eq!(class_fire.fires.len(), 1);
    let incoming = salted(3, 77, false);
    let retiring = play_rig.send(incoming.clone()).await;
    assert_eq!(fired(&retiring), vec![delivery("w", &[3])]);
    let Checkpoint { root, log } = play.create_checkpoint().await.expect("a checkpoint");
    let class_consume = Consume::create(
        &vec![data()],
        &vec![class_receive.pattern.clone()],
        &parked(&class_receive),
        false,
    );
    let retire = retire_consume(
        &record::wrap_datum(0, &incoming.data),
        &record_hash(&stored[3]),
    );
    let without = |dropped: &Consume| -> Vec<Event> {
        log.iter()
            .filter(|event| !matches!(event, Event::Comm(comm) if comm.consume == *dropped))
            .cloned()
            .collect()
    };
    assert_eq!(without(&class_consume).len() + 1, log.len());
    assert_eq!(without(&retire).len() + 1, log.len());
    let incoming_hash = record_hash(&incoming);
    let first_row = |events: &[Event]| -> usize {
        events
            .iter()
            .position(|event| match event {
                Event::IoEvent(IOEvent::Produce(produce)) => produce.hash == incoming_hash,
                _ => false,
            })
            .expect("the log holds the produce of the send")
    };
    let replay_rig = Rig {
        host: play.clone(),
        env: env_over(replay.clone(), &budget()),
    };

    let without_class = without(&class_consume);
    let send_row = first_row(&without_class);
    replay
        .rig_and_reset(start.clone(), without_class)
        .await
        .expect("the replay rigs the log without the COMM of the receive");
    assert_eq!(
        replay_rig
            .run(SpaceOp::Consume(class_receive.clone()))
            .await,
        Ok(SpaceOutcome::default()),
        "the receive without its COMM parks"
    );
    assert_eq!(waiter_names(&replay).await, vec![
        "k".to_string(),
        "w".to_string()
    ]);
    assert!(matches!(
        replay.check_replay_data().await,
        Err(RSpaceError::UnusedCommEvent {
            leftover_count: 3,
            ..
        })
    ));
    match replay_rig.run(SpaceOp::Produce(incoming.clone())).await {
        Err(SpaceError::Substrate(SpaceTxnError::NotReady(ticket))) => {
            let waiting = format!("{ticket:?}");
            assert!(
                waiting.contains(&format!("position: Some({send_row})")),
                "{waiting}"
            );
        }
        other => panic!("the send waits for the K_retire rows of the receive: {other:?}"),
    }

    let without_retire = without(&retire);
    let send_row = first_row(&without_retire);
    replay
        .rig_and_reset(start.clone(), without_retire)
        .await
        .expect("the replay rigs the log without the K_retire COMM");
    replay_rig
        .run(SpaceOp::Consume(class_receive.clone()))
        .await
        .expect("the receive replays");
    let soft = replay.create_soft_checkpoint().await;
    let before = store_bytes(&replay).await;
    match replay_rig.run(SpaceOp::Produce(incoming.clone())).await {
        Err(SpaceError::Substrate(SpaceTxnError::RecordCut)) => {}
        other => panic!("the record of the send ends at its K_retire: {other:?}"),
    }
    assert_ne!(
        store_bytes(&replay).await,
        before,
        "the paired fire of the waiter stays applied (D6)"
    );
    match replay.check_replay_data().await {
        Err(RSpaceError::UnusedCommEvent {
            leftover_count: 1,
            leftover,
        }) => match leftover.as_slice() {
            [cut] => {
                assert!(
                    cut.contains(&format!("position: Some({send_row})")),
                    "{cut}"
                );
                assert!(cut.contains("missing: []"), "{cut}");
            }
            other => panic!("one cut ticket: {other:?}"),
        },
        other => panic!("the cut ticket of the send is left: {other:?}"),
    }
    replay
        .revert_to_soft_checkpoint(soft)
        .await
        .expect("the revert of the deploy");
    assert_eq!(
        store_bytes(&replay).await,
        before,
        "the revert restores the state"
    );

    replay
        .rig_and_reset(start, log)
        .await
        .expect("the replay rigs the full log");
    for op in [SpaceOp::Consume(class_receive), SpaceOp::Produce(incoming)] {
        replay_rig.run(op).await.expect("the full log replays");
    }
    replay
        .check_replay_data()
        .await
        .expect("every recorded COMM is paired");
    assert_eq!(
        replay.create_checkpoint().await.expect("a checkpoint").root,
        root
    );
}

/// Each set operation and its host program give the same rows and the same charges, row by row
/// (Rule E, cost mapping C5). The rows include the fires of receives over `[D]` and the K_retire
/// consumes of receives and of sends. They also include the second send of each peek with its
/// fires. The host program follows each pick of the agent (plan v2 section 5). The receive of the
/// three 4s retires two of them under every pick. The fires and the stores are equal too.
///
/// Changed by cost mapping C5: the test compares the rows of the event logs and the charges of the
/// two cost managers.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn space_set_discipline_charges_equal_host() {
    let sends = ordered_sends(&[(1, false), (2, false), (2, false), (8, false), (8, false)]);
    // The non-persistent 6 comes first in DR-75 order, so the fire of `s` binds it, and the
    // persistent 6 keeps the class (CR-9).
    let sixes = ordered_sends(&[(6, false), (6, true)]);
    // No persistent receive meets a persistent record, so the host program ends.
    let ops = vec![
        SpaceOp::Produce(sends[0].clone()),
        SpaceOp::Produce(sends[3].clone()),
        SpaceOp::Produce(sends[4].clone()),
        SpaceOp::Consume(guarded(receiving("g8", any()), equals(8))),
        SpaceOp::Produce(salted(8, 7, false)),
        SpaceOp::Produce(sends[1].clone()),
        SpaceOp::Produce(sends[2].clone()),
        SpaceOp::Consume(guarded(receiving("g", any()), equals(2))),
        SpaceOp::Consume(peeking(receiving("p", exactly(2)))),
        SpaceOp::Produce(salted(4, 1, false)),
        SpaceOp::Produce(salted(4, 2, false)),
        SpaceOp::Produce(salted(4, 3, false)),
        SpaceOp::Consume(receiving("w", exactly(4))),
        SpaceOp::Consume(peeking(receiving("q", any()))),
        SpaceOp::Consume(receiving("r", exactly(6))),
        SpaceOp::Produce(sixes[1].clone()),
        SpaceOp::Produce(sixes[0].clone()),
        SpaceOp::Consume(receiving("s", exactly(6))),
        SpaceOp::Produce(salted(5, 1, false)),
        SpaceOp::Consume(persisting(receiving("drain", exactly(5)))),
        SpaceOp::Produce(salted(5, 2, false)),
        SpaceOp::Consume(guarded(receiving("refuses", any()), refusing())),
        SpaceOp::Produce(salted(7, 1, false)),
    ];
    for _ in 0..PICK_RUNS {
        let compared = compare_with_host(&ops)
            .await
            .unwrap_or_else(|failure| panic!("{failure}"));
        assert!(
            compared.receive_retires >= 2,
            "the receive of the three 4s retires two of them"
        );
    }
}

/// A persistent record and a non-persistent record with equal bytes are two members of one class
/// with two source hashes. A peek binds its pick, one of them at random (decision 102, rule CR-1).
/// The pin of the host program names a record only by its bytes, and host play picks between the
/// two at random (DR-129). So the program makes its consume again until it binds the record with
/// the persist flag of the pick of the agent (decision 89). The test runs the program
/// [`PICK_RUNS`] times. Over the runs the peek binds each of the two records.
///
/// Changed by decision 102 (rule CR-1). The text before: "A peek binds the first of them in
/// canonical order (decision 41). ... until it binds the record with the canonical persist flag
/// (decision 89). The test runs the program `TWIN_RUNS` times."
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn space_set_discipline_persistent_twin_peek_binds_the_pick() {
    let twin = salted(1, 0, true);
    let member = salted(1, 0, false);
    assert_eq!(twin.data, member.data, "the two members have equal bytes");
    let ops = vec![
        SpaceOp::Produce(twin),
        SpaceOp::Produce(member),
        SpaceOp::Consume(peeking(receiving("p", exactly(1)))),
    ];
    let mut flags = BTreeSet::new();
    for _ in 0..PICK_RUNS {
        let compared = compare_with_host(&ops)
            .await
            .unwrap_or_else(|failure| panic!("{failure}"));
        flags.extend(compared.receive_binds);
    }
    assert_eq!(
        flags,
        BTreeSet::from([false, true]),
        "over the runs the peek binds each of the two records"
    );
}

/// A send or a receive fires a guarded waiter, and K_retire retires the stored non-persistent
/// member of the class (decision 37, decision 101 rule CR-13). A persistent twin of the member has
/// the bytes of the member, so the pin of the retire admits both. The host program makes the
/// retire again until it binds the non-persistent member, and the persistent twin stays (decision
/// 89). The twin comes first in DR-75 order. So when the pick of the waiter meets the class, the
/// fire binds the twin, and the K_retire of the receive retires the member. When the pick meets
/// the 1, the waiter parks, and the later send retires the member. The test runs the program
/// `TWIN_RUNS` times.
///
/// Changed by decision 102 (rule CR-1) and decision 101 (rule CR-13). The text before: "A send
/// fires a guarded waiter, and K_retire retires the stored non-persistent member of its class
/// (decision 37). ... The first record comes before the class in canonical order, so the waiter
/// parks on it."
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn space_set_discipline_persistent_twin_retire_binds_the_member() {
    let (member, twin) = (1..)
        .map(|salt| (salted(2, salt, false), salted(2, salt, true)))
        .find(|(member, twin)| record_hash(twin) < record_hash(member))
        .expect("a salt that orders the twin before the member");
    assert_eq!(twin.data, member.data, "the two members have equal bytes");
    let first = salted(1, 1, false);
    let ops = vec![
        SpaceOp::Produce(first),
        SpaceOp::Produce(member),
        SpaceOp::Produce(twin),
        SpaceOp::Consume(guarded(receiving("w", any()), equals(2))),
        SpaceOp::Produce(salted(2, 1_000, false)),
    ];
    for _ in 0..TWIN_RUNS {
        compare_with_host(&ops)
            .await
            .unwrap_or_else(|failure| panic!("{failure}"));
    }
}

/// A re-issued persistent operation keeps the record and the identity of its first round
/// (decision 43). Every `ord` of a set is 0, and a re-issue carries no order. The test checks
/// the round cap and a divergent pair of a persistent send. It also checks a divergent pair of a
/// persistent receive whose class has a persistent member.
#[tokio::test]
async fn space_set_discipline_persistent_reissue_keeps_identity() {
    let rig = Rig::new().await;
    for index in 0..=FIRE_ROUND_CAP {
        rig.receive(receiving(&format!("w{index}"), any())).await;
    }
    rig.log().await;
    let forever = salted(1, 1, true);
    let first = rig.send(forever.clone()).await;
    assert_eq!(first.fires.len(), FIRE_ROUND_CAP);
    assert_eq!(
        first.reissue,
        Some(SpaceReissue {
            op: SpaceOp::Produce(ProduceOp {
                reissued_ord: None,
                ..forever.clone()
            }),
            cause: ReissueCause::RoundCap,
            precharged: false,
        })
    );
    let round_one = produces(&rig.log().await);
    assert_eq!(round_one.len(), FIRE_ROUND_CAP);
    rig.run(first.reissue.expect("the cap re-issues").op)
        .await
        .expect("the re-issue commits");
    let round_two = produces(&rig.log().await);
    assert_eq!(round_two.len(), 2, "the fire and the store");
    assert!(
        round_one
            .iter()
            .chain(&round_two)
            .all(|produce| produce.hash == record_hash(&forever)),
        "every round stages the same record, so the same identity"
    );
    assert_eq!(rig.values().await, vec![(1, true)]);

    let rig = Rig::new().await;
    rig.receive(persisting(receiving("r", any()))).await;
    rig.log().await;
    let mut next = Some(SpaceOp::Produce(salted(9, 1, true)));
    let mut rounds = Vec::new();
    for _ in 0..3 {
        let op = next.take().expect("a divergent pair re-issues");
        let outcome = rig.run(op).await.expect("the round commits");
        next = outcome.reissue.map(|reissue| reissue.op);
        rounds.push(comms(&rig.log().await));
    }
    assert!(
        rounds
            .iter()
            .all(|round| round.len() == 1 && round[0] == rounds[0][0]),
        "the rounds of a divergent pair repeat one COMM"
    );

    let rig = Rig::new().await;
    rig.send(salted(6, 1, true)).await;
    rig.log().await;
    let receive = persisting(receiving("s", exactly(6)));
    let mut next = Some(SpaceOp::Consume(receive.clone()));
    let mut rounds = Vec::new();
    for _ in 0..3 {
        let op = next.take().expect("a divergent pair re-issues");
        let outcome = rig.run(op).await.expect("the round commits");
        assert_eq!(fired(&outcome), vec![delivery("s", &[])]);
        let reissue = outcome.reissue.expect("the persistent member stays");
        assert_eq!(reissue.cause, ReissueCause::DivergentPair);
        assert_eq!(
            reissue.op,
            SpaceOp::Consume(receive.clone()),
            "no carried order"
        );
        next = Some(reissue.op);
        rounds.push(comms(&rig.log().await));
    }
    assert!(
        rounds
            .iter()
            .all(|round| round.len() == 1 && round[0] == rounds[0][0]),
        "every round of the receive repeats one COMM"
    );
    assert_eq!(rig.values().await, vec![(6, true)]);
    assert!(rig.waiters().await.is_empty(), "the receive is in flight");
}

// ─── Property tests: the headlines of SetDiscipline.v and V6 of GenericRSpace.tla ────────

/// A failure of a property case with `message`.
fn failure(message: impl Into<String>) -> TestCaseError { TestCaseError::fail(message.into()) }

/// A count of the cases of a property that reached one behavior. A property asserts a least
/// count after its run, so a property that never reaches its behavior fails instead of passing
/// with no evidence.
struct Hits(AtomicUsize);

impl Hits {
    /// No hit yet.
    const fn new() -> Self { Self(AtomicUsize::new(0)) }

    /// Records one hit.
    fn hit(&self) { self.0.fetch_add(1, Ordering::Relaxed); }

    /// Fails unless the behavior `what` was reached at least `least` times.
    fn assert_at_least(&self, least: usize, what: &str) {
        let hits = self.0.load(Ordering::Relaxed);
        eprintln!("coverage: {what}: {hits} hits (at least {least})");
        assert!(
            hits >= least,
            "{what}: {hits} hits, expected at least {least}"
        );
    }
}

/// A `Par` with the integer expressions `values`, in this order.
fn exprs_par(values: &[i64]) -> Par {
    Par {
        exprs: values
            .iter()
            .map(|value| Expr {
                expr_instance: Some(ExprInstance::GInt(*value)),
            })
            .collect(),
        ..Par::default()
    }
}

/// A list of the integers `values`.
fn list_par(values: &[i64]) -> Par {
    Par {
        exprs: vec![Expr {
            expr_instance: Some(ExprInstance::EListBody(EList {
                ps: values.iter().map(|value| int(*value)).collect(),
                ..EList::default()
            })),
        }],
        ..Par::default()
    }
}

/// The sorted `Par` of `element`, as the host sorts it.
fn sorted(element: &Par) -> Par { ParSortMatcher::sort_match(element).term }

/// A generated element of a payload: a number, a string, a `Par` of several expressions in a
/// generated order, or a list.
fn arb_element() -> BoxedStrategy<Par> {
    prop_oneof![
        (0i64..3).prop_map(int),
        (0u8..3).prop_map(|value| string(&format!("s{value}"))),
        vec(0i64..3, 2..=3).prop_map(|values| exprs_par(&values)),
        vec(0i64..3, 0..=2).prop_map(|values| list_par(&values)),
    ]
    .boxed()
}

/// `payload` with the expressions of each element in reverse order: the same sorted payload.
fn reordered(payload: &[Par]) -> Vec<Par> {
    payload
        .iter()
        .map(|element| {
            let mut element = element.clone();
            element.exprs.reverse();
            element
        })
        .collect()
}

/// The elements of a set key: its count and the bytes of each element, or `None` when the
/// framing does not hold.
fn parse_key(key: &[u8]) -> Option<Vec<Vec<u8>>> {
    let field = |bytes: &[u8]| -> Option<usize> {
        let array: [u8; LENGTH_BYTES] = bytes.get(..LENGTH_BYTES)?.try_into().ok()?;
        usize::try_from(u64::from_be_bytes(array)).ok()
    };
    let count = field(key)?;
    let mut rest = &key[LENGTH_BYTES..];
    let mut elements = Vec::with_capacity(count);
    for _ in 0..count {
        let length = field(rest)?;
        rest = &rest[LENGTH_BYTES..];
        elements.push(rest.get(..length)?.to_vec());
        rest = &rest[length..];
    }
    match rest.is_empty() {
        true => Some(elements),
        false => None,
    }
}

/// F6 `set_key_injective`: two payloads have equal keys exactly when their sorted elements are
/// equal. The key frames the count and each length around the bincode of each sorted element.
#[test]
fn prop_set_key_injective() {
    let equal = Hits::new();
    let strategy = (vec(arb_element(), 0..4), 0u8..4, vec(arb_element(), 0..4)).prop_map(
        |(payload, kind, other)| {
            let second = match kind {
                0 => reordered(&payload),
                1 => payload.iter().rev().cloned().collect(),
                2 => payload
                    .iter()
                    .take(payload.len().saturating_sub(1))
                    .cloned()
                    .collect(),
                _ => other,
            };
            (payload, second)
        },
    );
    check(pure_config(), strategy, |(first, second)| {
        let key = |payload: &[Par]| set_key(payload).expect("a key");
        let (first_key, second_key) = (key(&first), key(&second));
        let sorted_first: Vec<Par> = first.iter().map(sorted).collect();
        let sorted_second: Vec<Par> = second.iter().map(sorted).collect();
        if sorted_first == sorted_second {
            equal.hit();
        }
        prop_assert_eq!(first_key == second_key, sorted_first == sorted_second);
        for (payload, key) in [(&first, &first_key), (&second, &second_key)] {
            let elements = parse_key(key);
            prop_assert!(elements.is_some(), "the framing holds");
            let expected: Vec<Vec<u8>> = payload
                .iter()
                .map(|element| bincode::serialize(&sorted(element)).expect("a Par serializes"))
                .collect();
            prop_assert_eq!(elements.expect("checked above"), expected);
        }
        Ok(())
    });
    equal.assert_at_least(8, "two payloads with one sorted form");
}

/// Records of generated values and salts. A pair with one value and one salt is a pair of
/// byte-identical records.
fn arb_records(max: usize) -> BoxedStrategy<Vec<(i64, u64)>> {
    vec((0i64..4, 0u64..1_000), 1..=max).boxed()
}

/// F7 `set_view_dedups_equal_pars`: receives of any value drain the set class by class. Each
/// receive picks a class at random. Its fire binds the first member of the class in DR-75 order,
/// and the class leaves at once (decision 101, rule CR-13). The fires are one for each class. The
/// set of the bound members is the same for every insertion order (decision 41).
///
/// Changed by decision 102 (rule CR-1). The text before: "Each fire dispatches the first record
/// in canonical order, the representative of its class, and removes the whole class. The fires
/// are one for each class, and the drain is the same for every insertion order (decision 41)."
#[test]
fn prop_set_view_dedups_equal_pars() {
    let strategy = arb_records(7)
        .prop_flat_map(|records| (Just(records.clone()), Just(records).prop_shuffle()));
    check(pure_config(), strategy, |(records, shuffled)| {
        tokio_runtime().block_on(view_case(records, shuffled))
    });
}

async fn view_case(
    records: Vec<(i64, u64)>,
    shuffled: Vec<(i64, u64)>,
) -> Result<(), TestCaseError> {
    let classes: BTreeSet<i64> = records.iter().map(|(value, _)| *value).collect();
    let mut drains = Vec::with_capacity(2);
    for order in [&records, &shuffled] {
        let rig = Rig::new().await;
        for (value, salt) in order {
            rig.send(salted(*value, *salt, false)).await;
        }
        let mut drained = BTreeSet::new();
        for index in 0.. {
            let before = canonical_records(&rig.host).await;
            let outcome = rig.receive(receiving(&format!("r{index}"), any())).await;
            if before.is_empty() {
                prop_assert!(outcome.fires.is_empty(), "an empty set parks the receive");
                break;
            }
            prop_assert_eq!(outcome.fires.len(), 1);
            let bound = removed(&outcome, 0);
            let value = record_value(&bound);
            let first = before
                .iter()
                .find(|stored| record_value(&stored.a) == value)
                .ok_or_else(|| failure(format!("the class of {value} is stored")))?;
            prop_assert_eq!(
                &bound,
                &first.a,
                "the fire binds the first member of its class in DR-75 order"
            );
            prop_assert!(
                rig.values()
                    .await
                    .iter()
                    .all(|(stored, _)| *stored != value),
                "the class leaves at once"
            );
            drained.insert(first.source.hash.clone());
        }
        prop_assert_eq!(drained.len(), classes.len(), "one fire for each class");
        drains.push(drained);
    }
    prop_assert_eq!(
        &drains[0],
        &drains[1],
        "the insertion order changes nothing"
    );
    Ok(())
}

/// Added by decision 102 (rule CR-1): the runs of each case of
/// [`prop_set_consume_retires_class`], of [`prop_set_class_retired_any_schedule`] and of
/// [`prop_set_charges_equal_host`], each on a fresh rig. Play picks at random, so a case
/// with a class of two or more members meets such a class in more of its runs. The F8 property
/// counts a case once when some run hits. The V6 property and the host differential add up the
/// hits of all runs.
const CASE_RUNS: usize = 4;

/// F8 `set_consume_retires_class`: a receive that does not peek picks at random a record that its
/// pattern binds. It checks its guard once, on the class of its pick, and a refusal parks it. Its
/// fire binds the first member of the class in DR-75 order. One K_retire then binds each other
/// non-persistent member in DR-75 order (decision 101, rule CR-13). The fire and the retires
/// remove every non-persistent member and keep the persistent members and the other classes.
/// Each case runs [`CASE_RUNS`] times.
///
/// Changed by decision 102 (rule CR-1) and decision 101 (rule CR-13). The text before: "a receive
/// that does not peek takes the first record in canonical order that its pattern binds, and it
/// checks its guard once. Its COMM binds every member of the class in canonical order, the
/// representative first."
#[test]
fn prop_set_consume_retires_class() {
    let classes = Hits::new();
    let strategy = (
        vec((0i64..3, 0u64..1_000, proptest::bool::weighted(0.25)), 1..8),
        arb_pat(),
    )
        .prop_flat_map(|(records, pat)| (Just(records), Just(pat), arb_guard(pat)));
    check(pure_config(), strategy, |(records, pat, guard)| {
        tokio_runtime().block_on(consume_case(records, pat, guard, &classes))
    });
    classes.assert_at_least(16, "a class fire of two or more members");
}

async fn consume_case(
    records: Vec<(i64, u64, bool)>,
    pat: Pat,
    guard: Guard,
    classes: &Hits,
) -> Result<(), TestCaseError> {
    let receive = ConsumeOp {
        guard: guard.par(),
        ..receiving("k", pat.pattern())
    };
    let fire_consume = Consume::create(
        &vec![data()],
        &vec![receive.pattern.clone()],
        &parked(&receive),
        false,
    );
    let mut hit = false;
    for _ in 0..CASE_RUNS {
        let rig = Rig::new().await;
        for (value, salt, persistent) in &records {
            rig.send(salted(*value, *salt, *persistent)).await;
        }
        let before = canonical_records(&rig.host).await;
        let values_before = rig.values().await;
        rig.log().await;
        let outcome = rig.receive(receive.clone()).await;
        let log = rig.log().await;
        let fitting: Vec<i64> = before
            .iter()
            .map(|stored| record_value(&stored.a))
            .filter(|value| pat.fits(*value))
            .collect();
        match outcome.fires.as_slice() {
            [] => {
                prop_assert!(
                    fitting.is_empty() || fitting.iter().any(|value| !guard.admits(*value)),
                    "the receive parks, so no record fits or its pick meets a refused record"
                );
                prop_assert_eq!(rig.values().await, values_before);
                prop_assert_eq!(rig.waiters().await, vec!["k".to_string()]);
            }
            [_] => {
                let bound = removed(&outcome, 0);
                let value = record_value(&bound);
                prop_assert!(
                    pat.fits(value) && guard.admits(value),
                    "the fire binds a record that fits and is admitted"
                );
                let members: Vec<&Datum<ListParWithRandom>> = before
                    .iter()
                    .filter(|stored| record_value(&stored.a) == value)
                    .collect();
                let [first, others @ ..] = members.as_slice() else {
                    return Err(failure(format!("the class of {value} is stored")));
                };
                prop_assert_eq!(
                    &bound,
                    &first.a,
                    "the fire binds the first member of its class in DR-75 order"
                );
                hit |= !others.is_empty();
                let retired: Vec<Blake2b256Hash> = others
                    .iter()
                    .filter(|member| !member.persist)
                    .map(|member| member.source.hash.clone())
                    .collect();
                let listed: Vec<Vec<Blake2b256Hash>> = comms(&log)
                    .iter()
                    .map(|comm| {
                        comm.produces
                            .iter()
                            .map(|produce| produce.hash.clone())
                            .collect()
                    })
                    .collect();
                let mut expected = Vec::with_capacity(1 + retired.len());
                expected.push(vec![first.source.hash.clone()]);
                expected.extend(retired.iter().map(|hash| vec![hash.clone()]));
                prop_assert_eq!(
                    listed,
                    expected,
                    "the fire binds the first member, and one K_retire binds each other member"
                );
                let mut expected_consumes = Vec::with_capacity(1 + retired.len());
                expected_consumes.push(fire_consume.clone());
                expected_consumes.extend(
                    retired
                        .iter()
                        .map(|hash| receive_retire_consume(&receive, hash)),
                );
                prop_assert_eq!(consumes(&log), expected_consumes);
                let mut expected_values: Vec<(i64, bool)> = values_before
                    .iter()
                    .filter(|(stored, persistent)| *stored != value || *persistent)
                    .cloned()
                    .collect();
                expected_values.sort();
                prop_assert_eq!(rig.values().await, expected_values);
                prop_assert!(rig.waiters().await.is_empty());
            }
            fires => return Err(failure(format!("a receive fires once or parks: {fires:?}"))),
        }
    }
    if hit {
        classes.hit();
    }
    Ok(())
}

/// Added by decision 101 (rule CR-13): the K_retire consumes that the fire of the receive `op` can
/// stage, one for each stored non-persistent member. Each has the random state of the body of the
/// receive and its stored seal. Another operation stages none.
fn receive_retire_hashes(
    op: &SpaceOp,
    before: &[Datum<ListParWithRandom>],
) -> BTreeSet<Blake2b256Hash> {
    match op {
        SpaceOp::Consume(receive) => before
            .iter()
            .filter(|stored| !stored.persist)
            .map(|member| receive_retire_consume(receive, &member.source.hash).hash)
            .collect(),
        _ => BTreeSet::new(),
    }
}

/// The K_retire consumes that an operation can stage. An element that can fire is the datum of a
/// send or a stored record that a peek sends again. For each such element and each stored
/// non-persistent member, the result holds the consume of the retire continuation.
///
/// Added by decision 101 (rule CR-13): it also holds the K_retire consumes of the fire of a
/// receive ([`receive_retire_hashes`]).
fn possible_retires(op: &SpaceOp, before: &[Datum<ListParWithRandom>]) -> BTreeSet<Blake2b256Hash> {
    let mut elements: Vec<ListParWithRandom> =
        before.iter().map(|stored| stored.a.clone()).collect();
    if let SpaceOp::Produce(send) = op {
        elements.push(record::wrap_datum(0, &send.data));
    }
    let mut retires = BTreeSet::new();
    for element in &elements {
        for member in before.iter().filter(|stored| !stored.persist) {
            retires.insert(retire_consume(element, &member.source.hash).hash);
        }
    }
    // Added by decision 101 (rule CR-13): the K_retire consumes of the fire of a receive.
    retires.extend(receive_retire_hashes(op, before));
    retires
}

/// F9 `set_retire_comm_lines_up`: over generated programs, every COMM of a set binds one record
/// over `[D]`. A fire binds the first member of the class of its pick, and a K_retire binds each
/// other member (decision 101, rule CR-13). A record is never bound more often than it is stored.
/// Every K_retire binds one stored non-persistent member, after the fire of a send, of a second
/// send or of a receive. The outcome dispatches one result for each fire and none for a retire.
///
/// Changed by decision 101 (rule CR-13). The text before: "every COMM of a set lines up one
/// channel with each bound record. Its group is the data channel repeated."
#[test]
fn prop_set_retire_comm_lines_up() {
    let retires = Hits::new();
    let receive_retires = Hits::new();
    check(pure_config(), arb_any_program(), |program| {
        tokio_runtime().block_on(lines_up_case(program, &retires, &receive_retires))
    });
    receive_retires.assert_at_least(16, "a K_retire after the fire of a receive");
    retires.assert_at_least(8, "a K_retire");
}

async fn lines_up_case(
    program: Vec<SetOp>,
    retire_hits: &Hits,
    receive_retire_hits: &Hits,
) -> Result<(), TestCaseError> {
    let rig = Rig::new().await;
    let data_hash = stable_hash_provider::hash(&data());
    for (index, op) in program.iter().enumerate() {
        let space_op = op.space_op();
        let before = rig.records().await;
        let retires = possible_retires(&space_op, &before);
        // Added by decision 101 (rule CR-13).
        let of_receive = receive_retire_hashes(&space_op, &before);
        let outcome = rig
            .run(space_op.clone())
            .await
            .map_err(|error| failure(format!("operation {index} fails: {error}")))?;
        let log = rig.log().await;
        let mut stored: BTreeMap<Blake2b256Hash, usize> = BTreeMap::new();
        for record in &before {
            *stored.entry(record.source.hash.clone()).or_default() += 1;
        }
        let mut dispatched = 0;
        for comm in comms(&log) {
            let width = comm.consume.channel_hashes.len();
            prop_assert_eq!(width, 1, "a set COMM binds one record");
            prop_assert_eq!(width, comm.produces.len(), "one record for each channel");
            prop_assert!(comm
                .consume
                .channel_hashes
                .iter()
                .all(|hash| *hash == data_hash));
            match retires.contains(&comm.consume.hash) {
                true => {
                    retire_hit_check(&comm, &before)?;
                    retire_hits.hit();
                    if of_receive.contains(&comm.consume.hash) {
                        receive_retire_hits.hit();
                    }
                }
                false => dispatched += 1,
            }
            let mut bound: BTreeMap<Blake2b256Hash, usize> = BTreeMap::new();
            for produce in &comm.produces {
                *bound.entry(produce.hash.clone()).or_default() += 1;
            }
            for (hash, count) in bound {
                let available = stored.get(&hash).copied().unwrap_or(0) + 1;
                prop_assert!(count <= available, "a record is bound once for each copy");
            }
        }
        prop_assert_eq!(
            outcome.fires.len(),
            dispatched,
            "a retire is never dispatched"
        );
        prop_assert!(outcome.fires.iter().all(|fire| fire.results.len() == 1));
    }
    Ok(())
}

/// A K_retire COMM binds one stored non-persistent member.
fn retire_hit_check(comm: &COMM, before: &[Datum<ListParWithRandom>]) -> Result<(), TestCaseError> {
    let [produce] = comm.produces.as_slice() else {
        return Err(failure("a K_retire binds one record"));
    };
    prop_assert!(
        before
            .iter()
            .any(|stored| !stored.persist && stored.source.hash == produce.hash),
        "a K_retire binds a stored non-persistent member"
    );
    prop_assert!(comm.peeks.is_empty());
    Ok(())
}

/// The guard values and the peek flags of the guarded waiters of a generated setup. The waiter
/// at index `i` has the body name `g{i}`.
type Waiters = Vec<(i64, bool)>;

/// A generated setup of a set: stored records, a choice of the target class, the peek flag of
/// the target waiter, and more guarded waiters.
#[derive(Clone, Debug)]
struct ClassSetup {
    records: Vec<(i64, u64, bool)>,
    target: usize,
    target_peeks: bool,
    extra: Waiters,
}

fn arb_class_setup() -> BoxedStrategy<ClassSetup> {
    (
        vec((0i64..3, 0u64..1_000, proptest::bool::weighted(0.2)), 2..7),
        0usize..3,
        proptest::bool::weighted(0.25),
        vec((0i64..3, proptest::bool::weighted(0.3)), 0..3),
    )
        .prop_map(|(records, target, target_peeks, extra)| ClassSetup {
            records,
            target,
            target_peeks,
            extra,
        })
        .boxed()
}

/// Stores the records of `setup`, parks a guarded waiter `x == v` for a target value `v`, and
/// parks the extra guarded waiters whose values are not the target. The target is a stored value
/// other than the value of the first record in DR-75 order. So the guard refuses at least one
/// record. The waiter of the target parks on a fresh rig where its pick meets a refused record
/// ([`parked_by_a_refused_pick`], decision 37). An extra waiter picks at random too. It parks, or
/// it takes a class other than the target class. The function returns the rig, all the waiters
/// (the target first) and the target value. When every stored record has one value, the target
/// is a value that no record has.
///
/// Changed by decision 102 (rule CR-1). The text before: "...and parks the extra guarded
/// waiters. The target is a stored value other than the value of the first record in canonical
/// order. So its waiter meets a refused record first and parks (decision 37)."
async fn class_setup(setup: &ClassSetup) -> (Rig, Waiters, i64) {
    let sends: Vec<ProduceOp> = setup
        .records
        .iter()
        .map(|(value, salt, persistent)| salted(*value, *salt, *persistent))
        .collect();
    let first = sends
        .iter()
        .min_by_key(|send| record_hash(send))
        .map(|send| value_of(&send.data.pars))
        .expect("a setup stores two records or more");
    let others: Vec<i64> = sends
        .iter()
        .map(|send| value_of(&send.data.pars))
        .filter(|value| *value != first)
        .collect::<BTreeSet<i64>>()
        .into_iter()
        .collect();
    let target = match others.as_slice() {
        [] => first + 10,
        values => values[setup.target % values.len()],
    };
    let guarded_waiter = |index: usize, value: i64, peek: bool| ConsumeOp {
        peek,
        ..guarded(receiving(&format!("g{index}"), any()), equals(value))
    };
    let Parked { rig, .. } =
        parked_by_a_refused_pick(&sends, &guarded_waiter(0, target, setup.target_peeks)).await;
    let mut waiters = Vec::with_capacity(1 + setup.extra.len());
    waiters.push((target, setup.target_peeks));
    // An extra waiter of the target value could take the target class before the send of the
    // target, because its pick is random too.
    waiters.extend(
        setup
            .extra
            .iter()
            .copied()
            .filter(|(value, _)| *value != target),
    );
    for (index, (value, peek)) in waiters.iter().enumerate().skip(1) {
        rig.receive(guarded_waiter(index, *value, *peek)).await;
    }
    rig.log().await;
    (rig, waiters, target)
}

/// The peek flag of the guarded waiter with the body name `name` in `waiters`.
fn waiter_peeks(waiters: &Waiters, name: &str) -> Result<bool, TestCaseError> {
    let index: usize = name
        .strip_prefix('g')
        .and_then(|index| index.parse().ok())
        .ok_or_else(|| failure(format!("a fired guarded waiter: {name}")))?;
    waiters
        .get(index)
        .map(|(_, peek)| *peek)
        .ok_or_else(|| failure("a known waiter"))
}

/// F10 `set_produce_fire_retires_stored_class`: a send that fires a guarded waiter that does
/// not peek retires the stored non-persistent members of its class, with one K_retire each. The
/// class keeps its persistent members only. A send whose fires all peek retires nothing.
#[test]
fn prop_set_produce_fire_retires_stored_class() {
    let retired = Hits::new();
    let peeked = Hits::new();
    let strategy = (arb_class_setup(), 1_000u64..2_000);
    check(pure_config(), strategy, |(setup, salt)| {
        tokio_runtime().block_on(produce_retire_case(setup, salt, &retired, &peeked))
    });
    retired.assert_at_least(24, "a send that retires a stored member");
    peeked.assert_at_least(4, "a send whose fires all peek");
}

async fn produce_retire_case(
    setup: ClassSetup,
    salt: u64,
    retired: &Hits,
    peeked: &Hits,
) -> Result<(), TestCaseError> {
    let (rig, waiters, value) = class_setup(&setup).await;
    let members_before: Vec<Datum<ListParWithRandom>> = rig
        .records()
        .await
        .into_iter()
        .filter(|stored| record_value(&stored.a) == value)
        .collect();
    let incoming = salted(value, salt, false);
    let outcome = rig.send(incoming.clone()).await;
    let log = rig.log().await;
    let mut non_peek = false;
    for (name, _) in fired(&outcome) {
        non_peek |= !waiter_peeks(&waiters, &name)?;
    }
    let element = record::wrap_datum(0, &incoming.data);
    let retire_hashes: BTreeSet<Blake2b256Hash> = members_before
        .iter()
        .map(|member| retire_consume(&element, &member.source.hash).hash)
        .collect();
    let retire_comms = comms(&log)
        .iter()
        .filter(|comm| retire_hashes.contains(&comm.consume.hash))
        .count();
    let transient = members_before
        .iter()
        .filter(|stored| !stored.persist)
        .count();
    let class_after: Vec<(i64, bool)> = rig
        .values()
        .await
        .into_iter()
        .filter(|(stored, _)| *stored == value)
        .collect();
    match non_peek {
        true => {
            if transient > 0 {
                retired.hit();
            }
            prop_assert_eq!(retire_comms, transient, "one K_retire for each member");
            prop_assert!(
                class_after.iter().all(|(_, persistent)| *persistent),
                "no non-persistent member stays"
            );
        }
        false => {
            if !outcome.fires.is_empty() {
                peeked.hit();
            }
            prop_assert_eq!(retire_comms, 0, "a peek fire retires nothing");
            prop_assert_eq!(
                class_after.len(),
                members_before.len() + 1,
                "the class keeps its members, and the datum is stored"
            );
        }
    }
    Ok(())
}

/// Added by decision 102 (rule CR-1): what the peek of
/// [`prop_set_peek_restores_representative_only`] peeks. `Target` peeks the target class of the
/// setup, and `Pattern` peeks a generated pattern. `Unwaited` sends a 3 first and peeks it. No
/// record and no waiter of the setup has the value 3, so the second send stores the record again.
#[derive(Clone, Copy, Debug)]
enum PeekOf {
    Target,
    Unwaited,
    Pattern(Pat),
}

/// `set_peek_restores_representative_only` (Rule E): a peek binds its pick alone, a random record
/// that its pattern binds (decision 102, rule CR-1). A non-persistent pick is sent again right
/// after the fire, with its identity. Without a later fire the records stay as they were. A
/// K_retire appears only after a fire of the second send on a waiter that does not peek. Then the
/// class keeps its persistent members only. A case peeks the target class, a generated pattern,
/// or a 3 that it sends first and that no waiter takes ([`PeekOf`]).
///
/// Changed by decision 102 (rule CR-1). The text before: "a peek binds the representative alone,
/// the first record in canonical order that its pattern binds."
#[test]
fn prop_set_peek_restores_representative_only() {
    let reoffers = Hits::new();
    let restored = Hits::new();
    let strategy = (arb_class_setup(), prop_oneof![
        3 => Just(PeekOf::Target),
        1 => Just(PeekOf::Unwaited),
        1 => arb_pat().prop_map(PeekOf::Pattern),
    ]);
    check(pure_config(), strategy, |(setup, peek_of)| {
        tokio_runtime().block_on(peek_case(setup, peek_of, &reoffers, &restored))
    });
    reoffers.assert_at_least(
        16,
        "a second send that fires a waiter and retires the class",
    );
    restored.assert_at_least(8, "a second send that stores the record again");
}

async fn peek_case(
    setup: ClassSetup,
    peek_of: PeekOf,
    reoffers: &Hits,
    restored: &Hits,
) -> Result<(), TestCaseError> {
    let (rig, waiters, target) = class_setup(&setup).await;
    let pat = match peek_of {
        PeekOf::Target => Pat::Lit(target),
        PeekOf::Unwaited => {
            rig.send(salted(3, 1, false)).await;
            rig.log().await;
            Pat::Lit(3)
        }
        PeekOf::Pattern(pat) => pat,
    };
    let before = canonical_records(&rig.host).await;
    let values_before = rig.values().await;
    let outcome = rig.receive(peeking(receiving("p", pat.pattern()))).await;
    let log = rig.log().await;
    let Some(fire) = outcome.fires.first() else {
        prop_assert!(
            before
                .iter()
                .all(|stored| !pat.fits(record_value(&stored.a))),
            "a peek without a guard parks only when no record fits"
        );
        prop_assert_eq!(rig.values().await, values_before);
        return Ok(());
    };
    let [result] = fire.results.as_slice() else {
        return Err(failure(format!("the peek binds one record: {fire:?}")));
    };
    let hash = Produce::create(&data(), &result.removed_datum, result.persistent).hash;
    let representative = before
        .iter()
        .find(|stored| stored.source.hash == hash)
        .ok_or_else(|| failure("the peek binds a stored record"))?;
    prop_assert!(
        pat.fits(record_value(&representative.a)),
        "the peek binds a record that fits"
    );
    prop_assert_eq!(&removed(&outcome, 0), &representative.a);
    let Some(Event::Comm(peek_comm)) = log.get(1) else {
        return Err(failure(format!(
            "the peek COMM follows its consume: {log:?}"
        )));
    };
    prop_assert_eq!(
        peek_comm.consume.channel_hashes.len(),
        1,
        "the representative alone"
    );
    prop_assert_eq!(
        peek_comm
            .produces
            .iter()
            .map(|produce| produce.hash.clone())
            .collect::<Vec<_>>(),
        vec![representative.source.hash.clone()]
    );
    prop_assert!(!peek_comm.peeks.is_empty());
    if representative.persist {
        prop_assert_eq!(
            log.len(),
            2,
            "a persistent representative is not sent again"
        );
        prop_assert_eq!(rig.values().await, values_before);
        return Ok(());
    }
    match log.get(2) {
        Some(Event::IoEvent(IOEvent::Produce(second))) => {
            prop_assert_eq!(&second.hash, &representative.source.hash, "the second send");
        }
        other => {
            return Err(failure(format!(
                "the second send follows the peek: {other:?}"
            )))
        }
    }
    let value = record_value(&representative.a);
    let element = representative.a.clone();
    let retire_hashes: BTreeSet<Blake2b256Hash> = before
        .iter()
        .map(|member| retire_consume(&element, &member.source.hash).hash)
        .collect();
    let retire_comms = comms(&log)
        .iter()
        .filter(|comm| retire_hashes.contains(&comm.consume.hash))
        .count();
    let later: Vec<(String, Vec<Par>)> = fired(&outcome).into_iter().skip(1).collect();
    let mut non_peek = false;
    for (name, _) in &later {
        non_peek |= !waiter_peeks(&waiters, name)?;
    }
    match (later.is_empty(), non_peek) {
        (true, _) => {
            restored.hit();
            prop_assert_eq!(retire_comms, 0);
            prop_assert_eq!(
                rig.values().await,
                values_before,
                "the record is stored again"
            );
        }
        (false, true) => {
            reoffers.hit();
            prop_assert!(
                rig.values()
                    .await
                    .iter()
                    .all(|(stored, persistent)| *stored != value || *persistent),
                "the class keeps its persistent members only"
            );
        }
        (false, false) => prop_assert_eq!(retire_comms, 0, "peek fires retire nothing"),
    }
    Ok(())
}

/// `set_membership_full_compare_on_equal_hash` (DR-90): two keys are one class exactly when
/// they are equal, and the hashes of their keys are equal exactly then. The fire of a receive and
/// its K_retire COMMs bind exactly the records whose sorted payloads equal the sorted payload of
/// the bound record. This is true also when their expressions come in other orders (decision 101,
/// rule CR-13). The receive picks its class at random (decision 102, rule CR-1).
///
/// Changed by decision 101 (rule CR-13) and decision 102 (rule CR-1). The text before: "A class
/// fire binds exactly the records whose sorted payloads equal the sorted payload of the
/// representative, also when their expressions come in other orders."
#[test]
fn prop_set_membership_full_compare_on_equal_hash() {
    let permuted = Hits::new();
    let multisets: [&[i64]; 4] = [&[1, 2], &[1, 2, 2], &[2], &[2, 1, 1]];
    let strategy = vec(
        (0usize..4, 0u64..1_000).prop_flat_map(move |(class, salt)| {
            (
                Just(class),
                Just(multisets[class].to_vec()).prop_shuffle(),
                Just(salt),
            )
        }),
        1..7,
    );
    check(pure_config(), strategy, |records| {
        tokio_runtime().block_on(membership_case(records, &permuted))
    });
    permuted.assert_at_least(8, "a class with two expression orders");
}

async fn membership_case(
    records: Vec<(usize, Vec<i64>, u64)>,
    permuted: &Hits,
) -> Result<(), TestCaseError> {
    let payload = |values: &[i64]| vec![exprs_par(values)];
    for (first_class, first, _) in &records {
        for (second_class, second, _) in &records {
            let first_key = set_key(&payload(first)).expect("a key");
            let second_key = set_key(&payload(second)).expect("a key");
            let same = first_class == second_class;
            prop_assert_eq!(first_key == second_key, same);
            let first_hash = record::bincode_digest(&first_key).expect("the hash of a key");
            let second_hash = record::bincode_digest(&second_key).expect("the hash of a key");
            prop_assert_eq!(first_hash == second_hash, same);
            if same && first != second {
                permuted.hit();
            }
        }
    }
    let rig = Rig::new().await;
    for (index, (_, values, salt)) in records.iter().enumerate() {
        rig.send(send_pars(payload(values), *salt + 10_000 * index as u64))
            .await;
    }
    let before = canonical_records(&rig.host).await;
    rig.log().await;
    let outcome = rig.receive(receiving("k", any())).await;
    let bound = removed(&outcome, 0);
    let bound_key = key_of_record(&bound);
    let first = before
        .iter()
        .find(|stored| key_of_record(&stored.a) == bound_key)
        .ok_or_else(|| failure("the fire binds a stored record"))?;
    prop_assert_eq!(
        &bound,
        &first.a,
        "the fire binds the first member of its class in DR-75 order"
    );
    let members: Vec<Blake2b256Hash> = before
        .iter()
        .filter(|stored| key_of_record(&stored.a) == bound_key)
        .map(|stored| stored.source.hash.clone())
        .collect();
    let listed: Vec<Vec<Blake2b256Hash>> = comms(&rig.log().await)
        .iter()
        .map(|comm| {
            comm.produces
                .iter()
                .map(|produce| produce.hash.clone())
                .collect()
        })
        .collect();
    prop_assert_eq!(
        listed,
        members
            .into_iter()
            .map(|hash| vec![hash])
            .collect::<Vec<_>>(),
        "the fire and the K_retire COMMs bind each member once, in DR-75 order"
    );
    Ok(())
}

/// V6 `SetClassRetired` of `GenericRSpace.tla`: over generated programs, the agent makes the
/// fires of the model and keeps its records and waiters. The model follows the picks of the
/// agent, and it checks that the plans allow each pick (decision 102, rule CR-1). Play picks at
/// random, so each program runs [`CASE_RUNS`] times, each on a fresh rig, and the hits of all
/// runs add up (decision 102, rule CR-1). The runs are independent. A sum of four runs below 6
/// needs two runs with at most one hit each. In 41 runs of the 64 cases on one build, no run gave
/// fewer than 4 hits. After every operation, no non-persistent record remains of a class that a
/// fire without a peek took or retired. Every COMM that the outcome does not dispatch is a
/// K_retire of the model.
#[test]
fn prop_set_class_retired_any_schedule() {
    let large = Hits::new();
    let produced = Hits::new();
    check(pure_config(), arb_any_program(), |program| {
        tokio_runtime().block_on(async {
            for _ in 0..CASE_RUNS {
                class_retired_case(program.clone(), &large, &produced).await?;
            }
            Ok(())
        })
    });
    large.assert_at_least(16, "a class of two or more members leaves at once");
    // The dedicated property of F10 carries most of the evidence of produce-side retires.
    produced.assert_at_least(
        6,
        "a fire of a send or of a second send that retires stored members",
    );
}

async fn class_retired_case(
    program: Vec<SetOp>,
    large: &Hits,
    produced: &Hits,
) -> Result<(), TestCaseError> {
    let rig = Rig::new().await;
    let mut model = SetModel::default();
    for (index, op) in program.iter().enumerate() {
        let values_before = rig.values().await;
        let outcome = rig
            .run(op.space_op())
            .await
            .map_err(|error| failure(format!("operation {index} fails: {error}")))?;
        // Changed by decision 102 (rule CR-1): the model follows the picks of the agent.
        let predicted = model.apply(op, &agent_fires(&outcome)?)?;
        let log = rig.log().await;
        prop_assert_eq!(
            fired(&outcome),
            predicted.fires.clone(),
            "the fires of {}",
            index
        );
        prop_assert_eq!(&outcome.reissue, &None);
        prop_assert_eq!(
            comms(&log).len() - outcome.fires.len(),
            predicted.retired,
            "the K_retire COMMs of {}",
            index
        );
        let values = rig.values().await;
        prop_assert_eq!(&values, &model.values(), "the records after {}", index);
        prop_assert_eq!(
            rig.waiters().await,
            model.waiter_names(),
            "the waiters after {}",
            index
        );
        for class in &predicted.classes {
            prop_assert!(
                values
                    .iter()
                    .all(|(stored, persistent)| stored != class || *persistent),
                "the class {} keeps no non-persistent record after {}",
                class,
                index
            );
            let members = values_before
                .iter()
                .filter(|(stored, persistent)| stored == class && !persistent)
                .count();
            if members >= 2 {
                large.hit();
            }
        }
        if predicted.offer_retired > 0 {
            produced.hit();
        }
    }
    Ok(())
}

/// The host differential of the set over generated programs (cost mapping C5). Each set operation
/// and its host program give the same rows and the same charges. The rows include the fires of
/// receives over `[D]` and the K_retire consumes of receives and of sends. They also include the
/// second sends of peeks with their fires. The host program follows each pick of the agent, so
/// every program has its host program. The fires and the stores are equal too.
///
/// Play picks at random, so each program runs [`CASE_RUNS`] times, and the hits of all runs add
/// up (decision 102, rule CR-1). The runs are independent. A sum of four runs below 16 needs a
/// run with at most 3 hits. In 20 runs of the 64 cases on one build, no run gave fewer than 19.
///
/// Changed by cost mapping C5: the test compares the rows of the event logs and the charges of the
/// two cost managers.
#[test]
fn prop_set_charges_equal_host() {
    let receive_retires = Hits::new();
    check(pure_config(), arb_any_program(), |program| {
        let ops: Vec<SpaceOp> = program.iter().map(SetOp::space_op).collect();
        tokio_runtime().block_on(async {
            for _ in 0..CASE_RUNS {
                if compare_with_host(&ops).await?.receive_retires > 0 {
                    receive_retires.hit();
                }
            }
            Ok(())
        })
    });
    receive_retires.assert_at_least(
        16,
        "a program whose differential compares a K_retire of a receive",
    );
}
