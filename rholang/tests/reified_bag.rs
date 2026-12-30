//! The bag discipline of the native spaces (P5a): the agent `GenericSpace<HashMapOuter,
//! BagDiscipline>` runs directly over an in-memory play space and its replay space (P5 design
//! v3, A.7 and A.12).
//!
//! The example tests are the bag tests of the P5 design v2 (section 2.8.4) with the changes of
//! v3 A.12: `peek_keeps_record` became `space_disciplines_bag_peek_restores_record`, and the
//! suite adds `peek_restore_fires_guarded_waiter`, `legacy_charges_equal_host` and
//! `persistent_reissue_keeps_identity`. Decision 89 adds
//! `persistent_twin_binds_the_canonical_record`. Decision 90 (decision 69) retires
//! `legacy_charges_equal_host` with Option P, and `observer_calls_equal_host` keeps its host
//! differential over the observer calls. Decision 102 renames
//! `persistent_twin_binds_the_canonical_record` to `persistent_twin_binds_the_pick`. Cost
//! mapping C5 renames `observer_calls_equal_host` to `charges_equal_host`. That test compares
//! the rows and the charges with the host program.
//!
//! The property tests check the invariants of the formal model on the agent. Each property
//! names its headline in `DataCollection.v` or `ContinuationCollection.v`:
//!
//! | Headline | Property |
//! |---|---|
//! | F1 `bag_visit_order_canonical` | `prop_bag_visit_order_canonical` |
//! | F2 `bag_consume_first_spatial_match` | `prop_bag_consume_first_spatial_match` |
//! | F3 `bag_multiplicity_preserved` | `prop_bag_multiplicity_preserved` |
//! | F4 `bag_removal_keeps_equal_duplicate` | `prop_bag_removal_keeps_equal_duplicate` |
//! | F5 `bag_persistent_match_not_removed` | `prop_bag_persistent_match_not_removed` |
//! | `bag_peek_restore_is_host_second_send` | `prop_bag_charges_equal_host` |
//! | F12 `waiter_removal_by_record_identity` | `prop_bag_waiter_removal_by_record_identity` |
//! | F13 `pattern_equality_removal_can_remove_another_waiter` | `prop_bag_equal_pattern_waiters_stay_distinct` |
//! | F14 `park_always_adds` | `prop_bag_park_always_adds` |
//! | F15 `waiter_visit_order_canonical` | `prop_bag_waiter_visit_order_canonical` |
//! | F16 `head_waiter_unique` | `prop_head_waiter_unique` |
//!
//! Play picks at random among the candidates of each search (decision 102, rule CR-1). Each test
//! of a pick checks that its outcome is in the allowed set. A coverage set checks that each
//! allowed outcome occurs over [`PICK_RUNS`] runs on fresh rigs. A setup that needs one outcome of
//! a pick tries fresh rigs, or retries from a checkpoint, until the outcome occurs
//! ([`PARK_TRIES`]). The doc of each test gives the miss bound of its probabilistic assertions.
//! F1 and F15 are claims on the replay order (rule CR-4). The replay of a recorded play log takes
//! the candidates of the recorded COMM first (`spaces/generic.rs`, the test
//! `space_pick_helpers_put_the_named_candidates_first_in_replay`). Changed by decision 90 (C6,
//! step D): each case of F1 and F15 keeps only its play half. `space_disciplines_bag_replay_equal`
//! replays the random picks of play from the play log. The unit test
//! `space_pick_helpers_shuffle_in_play_and_keep_dr75_in_the_restage` of `spaces/generic.rs` checks
//! that the restage of R-A keeps the DR-75 order. The model of F3 and the host differential follow
//! the picks of the agent.
//!
//! The host differential runs the equivalent host program on a charged host
//! (`support/charged_host.rs`). This is an in-memory RSpace under `ChargingRSpace` with a cost
//! manager of its own. The program makes the host call of each operation, and the calls that the
//! reducer makes after a fire. These are the re-produce of a persistent send, the re-consume of a
//! persistent receive, and `produce_peeks`. The host space stores the same record bytes on the
//! same channel, and its matcher matches the payload of a record without its envelope.
//!
//! Host play picks at random among candidates (DR-129). So before each host call, the program
//! pins the host to the pick of the agent. It reads the pick from the row of the same host
//! operation of the agent. The COMM of a send names the waiter that the send fires. The COMM of a
//! receive names the record that the receive binds. Without a COMM, the program checks that the
//! plans allow the store or the park.
//!
//! The agent and the program then give the same rows of the event log (cost mapping C5). They
//! also give the same charges in comparable form (`support/row_charges.rs`). So they make the
//! same COMMs, with the same fires and the same stores. A pin names a record by its bytes only.
//! So the program makes a consume again until it binds the record with the persist flag of the
//! agent (decision 89).

#[path = "support/mod.rs"]
mod support;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::tagged_continuation::TaggedCont;
use models::rhoapi::var::VarInstance;
use models::rhoapi::{
    BindPattern, EEq, EVar, Expr, ListParWithRandom, Par, SealRecordProto, TaggedContinuation, Var,
};
use models::rust::space_factory_urn::{SpaceFactoryUrn, SpaceInner, SpaceOuter};
use models::rust::utils::new_gbool_par;
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::test_runner::TestCaseError;
use rholang::rust::interpreter::accounting::costs::{search_cost, searches_cost, Cost};
use rholang::rust::interpreter::accounting::{membrane, CostManager};
use rholang::rust::interpreter::matcher::r#match::Matcher;
use rholang::rust::interpreter::reified::costs::{ReissueCause, FIRE_ROUND_CAP};
use rholang::rust::interpreter::spaces::agent::{
    ConsumeOp, OpOrigin, ProduceOp, SpaceEnv, SpaceOp, SpaceOutcome, SpaceReissue,
};
use rholang::rust::interpreter::spaces::disciplines::bag::BagDiscipline;
use rholang::rust::interpreter::spaces::disciplines::queue::QueueDiscipline;
use rholang::rust::interpreter::spaces::errors::SpaceError;
use rholang::rust::interpreter::spaces::generic::GenericSpace;
use rholang::rust::interpreter::spaces::namespace::{Durability, NativeSpace, SID_LEN};
use rholang::rust::interpreter::spaces::outer::hashmap::HashMapOuter;
use rholang::rust::interpreter::spaces::record;
use rholang::rust::interpreter::spaces::types::qualifier::SpaceQualifier;
use rspace_plus_plus::rspace::checkpoint::Checkpoint;
use rspace_plus_plus::rspace::errors::RSpaceError;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::hashing::stable_hash_provider;
use rspace_plus_plus::rspace::r#match::Match;
use rspace_plus_plus::rspace::rspace_interface::ISpace;
use rspace_plus_plus::rspace::space_store_handle::{ParkOutcome, SpaceTxnError};
use rspace_plus_plus::rspace::trace::event::{Consume, Event, IOEvent, Produce, COMM};
use support::agent::{
    any, body_name, budget, config_of, counter, counter_channel, create, creation, data_channel,
    env_over, exactly, fired, int, play, play_and_replay, receive_on, records_on, run, send_on,
    space_counter_channel, string, ParRSpace,
};
use support::certify::AMPLE_LIMIT;
use support::charged_host::{
    charged_host, drawn_consume, ChargedHost, HostIssue, ParResult, WaiterPin,
};
use support::props::{check, pure_config, tokio_runtime};
use support::row_charges::{agent_evidence, Evidence};

// ─── The rig ─────────────────────────────────────────────────────────────────────────────

/// The bag agent.
type Bag = GenericSpace<HashMapOuter, BagDiscipline>;

/// The queue agent, for the head-only contrast of F16.
type Queue = GenericSpace<HashMapOuter, QueueDiscipline>;

/// The space of every rig.
const SPACE: NativeSpace = NativeSpace {
    sid: [21; SID_LEN],
    durability: Durability::Durable,
};

/// The family `hashmap:bag`.
fn bag_family() -> SpaceFactoryUrn {
    SpaceFactoryUrn {
        outer: SpaceOuter::HashMap,
        inner: SpaceInner::Bag,
    }
}

/// The channel of the collection of every rig.
fn channel() -> Par { string("rrs-bag") }

/// The data channel `D(sid,k)` of the collection.
fn data() -> Par { data_channel(SPACE, &channel()) }

/// A bag space over a fresh in-memory play space.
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
        let config = config_of(SPACE, "hashmap", "bag", SpaceQualifier::Default);
        create(&Bag::default(), &env, creation(SPACE, config, bag_family())).await;
        host.take_event_log().await;
        Rig { host, env }
    }

    async fn run(&self, op: SpaceOp) -> Result<SpaceOutcome, SpaceError> {
        run(&Bag::default(), &self.env, op).await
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
            assert_eq!(record.ord, 0, "every record of a bag has the ord 0");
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
            assert_eq!(parked.ord, 0, "every waiter of a bag has the ord 0");
            body_name(&parked.continuation)
        })
        .collect();
    names.sort();
    names
}

/// The events of a log as labels: `produce`, `consume`, `comm` or `comm peek`, each with `D`
/// for the data channel of the collection and `other` for any other channel.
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

// ─── Operations and the canonical order ───────────────────────────────────────────────────

/// A send of `value` whose random state comes from `salt`.
fn salted(value: i64, salt: u64, persistent: bool) -> ProduceOp {
    let mut op = send_on(SPACE, &channel(), value, persistent);
    op.data.random_state =
        Blake2b512Random::create_from_bytes(format!("rrs-bag-send {value} {salt}").as_bytes())
            .to_bytes();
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
        format!("rrs-bag-receive {} {salt}", body_name(&parked_body(&op))).as_bytes(),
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

// ─── Random picks and the replay order (decision 102, rules CR-1 and CR-4) ─────────────────

/// Added by decision 102 (plan v2 pins): the runs of a play test of a random pick, each on a
/// fresh rig. An outcome with a chance of `p` or more is missing from all runs with a chance of
/// `(1 - p)^64` or less. So one of two outcomes with a chance of 1/2 each is missing with a chance
/// of `2·2^-64 = 2^-63`. One of three outcomes with a chance of 1/3 each is missing with a chance
/// of `3·(2/3)^64`, which is less than `2·10^-11`.
const PICK_RUNS: usize = 64;

/// Added by decision 102 (plan v2 pins, decision 37): the tries of a setup that needs one outcome
/// of a pick ([`parked_by_a_refused_pick`], [`parked_from_a_checkpoint`]). A pick of this suite has
/// at most six candidates, so each try gets an allowed outcome with a chance of 1/6 or more. So
/// all tries miss the outcome with a chance of `(5/6)^128`, which is less than `8·10^-11`. An
/// outcome with a chance of 1/2 is missing from all tries with a chance of `2^-128`.
const PARK_TRIES: usize = 128;

/// Added by decision 102 (plan v2 pins): the runs of each generated program of
/// `prop_bag_multiplicity_preserved`, each on a fresh rig, so that the model meets more picks of
/// the agent.
const CASE_RUNS: usize = 4;

/// Added by decision 102 (plan v2 pins, decision 37): a fresh rig that stores `stored` and holds
/// the guarded receive `waiter` as a waiter. Play picks the record of a receive at random and
/// checks the guard once, on the pick. So the receive parks when its pick is a record that the
/// guard refuses. Otherwise it makes the fire `fire`, which is the other allowed outcome, and the
/// next try starts on a fresh rig. A try of this suite parks with a chance of 1/2, so all
/// [`PARK_TRIES`] tries fire with a chance of `2^-128`.
async fn parked_by_a_refused_pick(
    stored: &[ProduceOp],
    waiter: &ConsumeOp,
    fire: &(String, Vec<Par>),
) -> Rig {
    for _ in 0..PARK_TRIES {
        let rig = Rig::new().await;
        for send in stored {
            rig.send(send.clone()).await;
        }
        let outcome = rig.receive(waiter.clone()).await;
        let fires = fired(&outcome);
        match fires.as_slice() {
            [] => {
                assert_eq!(
                    rig.waiters().await,
                    vec![body_name(&parked_body(waiter))],
                    "the receive parks"
                );
                return rig;
            }
            [only] => assert_eq!(only, fire, "the other allowed outcome of the pick"),
            more => panic!("a receive fires once or parks: {more:?}"),
        }
    }
    panic!("no try of {PARK_TRIES} picks a record that the guard refuses");
}

/// Added by decision 102 (plan v2 pins, decision 37): makes the guarded receive `waiter` park on
/// `rig`. Each try takes a checkpoint and runs the receive. When the receive fires, the try resets
/// the rig to the checkpoint, and the next try runs the receive again. A try of this suite parks
/// with a chance of 1/2, so all [`PARK_TRIES`] tries fire with a chance of `2^-128`.
async fn parked_from_a_checkpoint(rig: &Rig, waiter: &ConsumeOp) {
    for _ in 0..PARK_TRIES {
        let checkpoint = rig
            .host
            .create_checkpoint()
            .await
            .expect("a checkpoint before the receive")
            .root;
        match rig.receive(waiter.clone()).await.fires.as_slice() {
            [] => return,
            _ => rig
                .host
                .reset(&checkpoint)
                .await
                .expect("the reset to the checkpoint before the receive"),
        }
    }
    panic!("no try of {PARK_TRIES} picks a record that the guard refuses");
}

/// Added by decision 102 (rule CR-4): the source hashes of the records and of the waiters of the
/// collection, in the list order of the store.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Listed {
    records: Vec<Blake2b256Hash>,
    waiters: Vec<Blake2b256Hash>,
}

/// Added by decision 102 (rule CR-4): the list order of the collection on `space`.
async fn listed(
    space: &impl ISpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>,
) -> Listed {
    Listed {
        records: space
            .get_data(&data())
            .await
            .iter()
            .map(|datum| datum.source.hash.clone())
            .collect(),
        waiters: space
            .get_waiting_continuations(vec![data()])
            .await
            .iter()
            .map(|waiter| waiter.source.hash.clone())
            .collect(),
    }
}

/// Added by decision 102 (rule CR-4): a play of the operations `build` and then `probe` on a
/// fresh rig. It keeps the rig, the list order of the store after `build` and the outcomes of
/// `probe`.
struct PlayedOrder {
    rig: Rig,
    listed: Listed,
    outcomes: Vec<SpaceOutcome>,
}

/// Added by decision 102 (rule CR-4): plays `build` and then `probe` on a fresh rig. The
/// operations of `build` make no fire.
async fn played_order(build: &[SpaceOp], probe: &[SpaceOp]) -> Result<PlayedOrder, TestCaseError> {
    let budget = budget();
    let play = play().await;
    let rig = Rig::over(play, &budget).await;
    rig.host
        .create_checkpoint()
        .await
        .expect("a checkpoint after the creation");
    for op in build {
        let outcome = rig
            .run(op.clone())
            .await
            .map_err(|error| failure(format!("the build fails: {error}")))?;
        prop_assert!(outcome.fires.is_empty(), "the build makes no fire");
    }
    let listed = listed(&rig.host).await;
    let mut outcomes = Vec::with_capacity(probe.len());
    for op in probe {
        outcomes.push(
            rig.run(op.clone())
                .await
                .map_err(|error| failure(format!("the probe fails: {error}")))?,
        );
    }
    // Retired by decision 90 (C6, step D): only the replay of a `PlayedOrder` read the root and
    // the log. `space_disciplines_bag_replay_equal` replays the random picks of play.
    Ok(PlayedOrder {
        rig,
        listed,
        outcomes,
    })
}

// Retired by decision 90 (C6, step D): `ReplayedOrder` and `replayed_order` ran through the rigged
// replay modes. `space_disciplines_bag_replay_equal`,
// `space_pick_helpers_put_the_named_candidates_first_in_replay` and
// `space_rigged_replay_equal_hashmap` check the replay of the picks of play.

/// Added by decision 102 (plan v2 pins): one fire of the agent as the model reads it: the body
/// name of the fired continuation and the source hash of the record that the fire binds.
#[derive(Clone, Debug)]
struct AgentFire {
    name: String,
    hash: Blake2b256Hash,
}

/// Added by decision 102 (plan v2 pins): the fires of the agent in `outcome`, in staging order. A
/// fire of a bag binds one record. Its source hash is the hash of the produce of the record that
/// the fire removed or bound, with the persist flag of the result.
fn agent_fires(outcome: &SpaceOutcome) -> Result<Vec<AgentFire>, TestCaseError> {
    let mut fires = Vec::with_capacity(outcome.fires.len());
    for fire in &outcome.fires {
        let [result] = fire.results.as_slice() else {
            return Err(failure(format!("a bag fire binds one record: {fire:?}")));
        };
        fires.push(AgentFire {
            name: body_name(&fire.continuation),
            hash: Produce::create(&data(), &result.removed_datum, result.persistent).hash,
        });
    }
    Ok(fires)
}

/// Added by decision 102 (plan v2 pins): the fires of the agent that the model has not met yet.
type Picks<'a> = std::iter::Peekable<std::slice::Iter<'a, AgentFire>>;

// ─── The model (DataCollection.v and ContinuationCollection.v) ─────────────────────────────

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
enum BagOp {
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

impl BagOp {
    fn space_op(&self) -> SpaceOp {
        match *self {
            BagOp::Send {
                value,
                salt,
                persistent,
            } => SpaceOp::Produce(salted(value, salt, persistent)),
            BagOp::Receive {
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

/// The executable model of a bag collection: the plans of `DataCollection.v` and
/// `ContinuationCollection.v` over values. Play picks at random among the candidates of each
/// search (decision 102, rule CR-1). So the model follows the agent: it reads each pick of the
/// agent from its fires ([`AgentFire`]), checks that the plans allow the pick, and applies it. A
/// consume checks the guard once, on its pick (decision 37), and it parks when the guard refuses.
/// A produce fires a waiter whose pattern binds the datum and whose guard admits it, and the
/// datum is stored only when no waiter takes it. A peek of a non-persistent record removes it and
/// offers it again (decision 45, Rule E). The generators never make a divergent pair.
///
/// Changed by decision 102 (plan v2 pins): the model follows the picks of the agent. The text
/// before: "The candidates of each side are visited by source hash (decision 41). A consume checks
/// the guard once on its first spatial match (decision 37). A produce skips a waiter whose guard
/// refuses."
#[derive(Clone, Debug, Default)]
struct BagModel {
    records: Vec<ModelRecord>,
    waiters: Vec<ModelWaiter>,
}

impl BagModel {
    /// Applies `op` with the picks that the agent made in its fires `fires`, and returns the fires
    /// of the operation, as `fired` reports them. It fails when the plans do not allow a pick of
    /// the agent, or when the agent makes a fire that the plans do not make.
    fn apply(
        &mut self,
        op: &BagOp,
        fires: &[AgentFire],
    ) -> Result<Vec<(String, Vec<Par>)>, TestCaseError> {
        let mut out = Vec::with_capacity(fires.len());
        let mut picks = fires.iter().peekable();
        match (op, op.space_op()) {
            (
                BagOp::Send {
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
                BagOp::Receive {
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

    /// OFFER-SCAN: while a waiter fits the datum and its guard admits it, the next fire of the
    /// agent must fire such a waiter with the datum. The datum fires again while it is not spent,
    /// and it is stored when no waiter takes it.
    fn offer(
        &mut self,
        value: i64,
        persist: bool,
        hash: Blake2b256Hash,
        picks: &mut Picks<'_>,
        out: &mut Vec<(String, Vec<Par>)>,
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
            let fire = picks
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
            out.push((waiter.name.clone(), waiter.pat.bound(value)));
            if !waiter.persist {
                self.waiters.remove(index);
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
    /// receive. Its record fits the pattern, and the guard admits it. A non-persistent record
    /// leaves the store, and a peeked non-persistent record is offered again (Rule E). Without
    /// its fire the receive parks. The plans allow a park when no record fits, or when a record
    /// that fits is refused: the pick can be such a record, and the guard is checked once
    /// (decision 37).
    fn receive(
        &mut self,
        waiter: ModelWaiter,
        picks: &mut Picks<'_>,
        out: &mut Vec<(String, Vec<Par>)>,
    ) -> Result<(), TestCaseError> {
        loop {
            let Some(fire) = picks.next_if(|fire| fire.name == waiter.name) else {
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
            out.push((waiter.name.clone(), waiter.pat.bound(record.value)));
            if !record.persist {
                self.records.remove(index);
            }
            if waiter.peek && !record.persist {
                self.offer(record.value, false, record.hash.clone(), picks, out)?;
            }
            let spent = !waiter.persist;
            prop_assert!(
                spent || !(waiter.peek || record.persist),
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

/// One operation of a program of `mode`. The receive names are filled in by
/// [`arb_program`].
fn arb_op(mode: Mode) -> BoxedStrategy<BagOp> {
    let persistent = |weight_true: u32| prop_oneof![3 => Just(false), weight_true => Just(true)];
    let send =
        (0i64..4, 0u64..3, persistent(1)).prop_map(move |(value, salt, persistent)| BagOp::Send {
            value,
            salt,
            persistent: persistent && matches!(mode, Mode::PersistentSends),
        });
    let receive = (arb_pat(), 0u8..4)
        .prop_flat_map(|(pat, kind)| (Just(pat), arb_guard(pat), Just(kind)))
        .prop_map(move |(pat, guard, kind)| BagOp::Receive {
            name: 0,
            pat,
            guard,
            persistent: kind == 1 && matches!(mode, Mode::PersistentReceives),
            peek: kind == 2,
        });
    prop_oneof![3 => send, 2 => receive].boxed()
}

/// A program of up to `max` operations. Every receive has a name of its own, and sends may
/// repeat a record (the salts are few), so the collection is a multiset.
fn arb_program(max: usize) -> BoxedStrategy<Vec<BagOp>> {
    prop_oneof![Just(Mode::PersistentSends), Just(Mode::PersistentReceives)]
        .prop_flat_map(move |mode| vec(arb_op(mode), 1..=max))
        .prop_map(|ops| {
            ops.into_iter()
                .enumerate()
                .map(|(index, op)| match op {
                    BagOp::Receive {
                        pat,
                        guard,
                        persistent,
                        peek,
                        ..
                    } => BagOp::Receive {
                        name: u64::try_from(index).expect("a small index"),
                        pat,
                        guard,
                        persistent,
                        peek,
                    },
                    send => send,
                })
                .collect()
        })
        .boxed()
}

/// A program that builds the scenario of Rule E (decision 45): stored records, waiters with a
/// guard over the bound value that meet a refused record first and park, then peeks that remove
/// a record and send it again, and a few more sends. The second send of a peeked record can
/// then fire a parked waiter.
fn arb_rule_e_program() -> BoxedStrategy<Vec<BagOp>> {
    (
        vec((0i64..3, 0u64..3), 1..5),
        vec((0i64..3, proptest::bool::ANY), 1..5),
        vec(
            prop_oneof![2 => (0i64..3).prop_map(Pat::Lit), 1 => Just(Pat::Any)],
            1..4,
        ),
        vec((0i64..3, 0u64..3), 0..3),
    )
        .prop_map(|(records, waiters, peeks, tail)| {
            let mut ops =
                Vec::with_capacity(records.len() + waiters.len() + peeks.len() + tail.len());
            let mut name = 0u64;
            for (value, salt) in records {
                ops.push(BagOp::Send {
                    value,
                    salt,
                    persistent: false,
                });
            }
            for (value, peek) in waiters {
                ops.push(BagOp::Receive {
                    name,
                    pat: Pat::Any,
                    guard: Guard::Equals(value),
                    persistent: false,
                    peek,
                });
                name += 1;
            }
            for pat in peeks {
                ops.push(BagOp::Receive {
                    name,
                    pat,
                    guard: Guard::Free,
                    persistent: false,
                    peek: true,
                });
                name += 1;
            }
            for (value, salt) in tail {
                ops.push(BagOp::Send {
                    value,
                    salt: salt + 10,
                    persistent: false,
                });
            }
            ops
        })
        .boxed()
}

/// A general program or a program of the Rule E scenario.
fn arb_any_program() -> BoxedStrategy<Vec<BagOp>> {
    prop_oneof![arb_program(12), arb_rule_e_program()].boxed()
}

// ─── The host differential ────────────────────────────────────────────────────────────────

/// Added by decision 102 (plan v2 section 5): what [`compare_with_host`] compared besides the
/// rows, the charges and the stores.
#[derive(Debug, Default)]
struct Compared {
    /// The persist flag of the record that each fire of a receive binds, in order.
    receive_binds: Vec<bool>,
    /// The fires of each operation of the agent, as `fired` reports them, in order.
    fires: Vec<Vec<(String, Vec<Par>)>>,
    /// Added by C5 of the cost mapping: the comparable charges of each operation, all rounds.
    charges: Vec<Vec<Cost>>,
    /// Added by C5 of the cost mapping: the rounds of each operation.
    rounds: Vec<usize>,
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
/// its pick was such a record, or no record binds its pattern (decision 37). The function fails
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
    /// A produce of `record` on the data channel.
    Send {
        record: ListParWithRandom,
        persist: bool,
        issue: HostIssue,
    },
    /// The consume of a receive.
    Receive {
        receive: Box<ConsumeOp>,
        issue: HostIssue,
    },
}

/// The fire of a host call as `fired` reports a fire: the body name and the bound values.
fn host_fire(continuation: &TaggedContinuation, results: &[ParResult]) -> (String, Vec<Par>) {
    let original = record::unwrap_continuation(continuation).expect("a continuation record");
    (
        body_name(&original.continuation),
        results
            .iter()
            .flat_map(|result| result.matched_datum.pars.clone())
            .collect(),
    )
}

/// Runs the host program of `op` on the charged host `host`. The program makes the host call of
/// the operation, then the calls of the reducer after each fire. A persistent send produces
/// again, and a persistent receive consumes again (`HostIssue::Reissue`). A fire of a peek sends
/// each removed non-persistent record again (`produce_peeks`, `HostIssue::Restore`).
///
/// Each call takes the next row of `receipts`: the row of the same host operation of the agent
/// (cost mapping C1.1). The program pins the call to the pick that the row names (plan v2 section
/// 5, DR-129). It also checks that the plans allow each pick:
///
/// - A send that fires nothing meets no waiter that binds its record and admits it.
/// - A receive that parks meets no record, or a record that its guard refuses.
/// - A fire of a receive binds the record that the row names. The host matcher checks the pattern
///   and the guard of the fire, so the host fire fails when the plans refuse the pick.
///
/// The program returns the evidence of its calls and the fires, in order. It adds the persist
/// flags of the records that the fires of receives bind to `compared`.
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
            record: record::wrap_datum(0, &send.data),
            persist: send.persistent,
            issue: HostIssue::First,
        },
        SpaceOp::Consume(receive) => HostCall::Receive {
            receive: Box::new(receive.clone()),
            issue: HostIssue::First,
        },
        SpaceOp::Settle(_) => panic!("a bag issues no settle"),
        SpaceOp::Join(_) => panic!("the bag programs of this suite issue no join"),
    }]);
    let mut evidence = Evidence::default();
    let mut fires = Vec::new();
    while let Some(call) = calls.pop_front() {
        // Added by decision 102 (plan v2 pins): each host call follows the receipt of the same
        // operation of the agent.
        let receipt = next_receipt(receipts)?;
        let (run, again) = match call {
            HostCall::Send {
                record,
                persist,
                issue,
            } => {
                let waiter = host
                    .waiter_of_row(vec![data()], receipt)
                    .await
                    .map_err(TestCaseError::fail)?;
                if waiter == WaiterPin::Nothing {
                    prop_assert_eq!(
                        host.waiter_choice(&data(), &record).await,
                        WaiterPin::Nothing,
                        "the agent stores the record, so no waiter binds it and admits it"
                    );
                }
                host.pin(None, waiter);
                let run = host.produce(data(), record.clone(), persist, issue).await;
                host.open();
                let again = match (&run.fired, persist) {
                    (Some(_), true) => Some(HostCall::Send {
                        record,
                        persist,
                        issue: HostIssue::Reissue,
                    }),
                    _ => None,
                };
                (run, again)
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
                    (run, None)
                }
                Some((bound, persistent)) => {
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
                    prop_assert!(
                        run.fired.is_some(),
                        "the host fire binds the record of the agent"
                    );
                    compared.receive_binds.push(persistent);
                    let again = match receive.persistent {
                        true => Some(HostCall::Receive {
                            receive,
                            issue: HostIssue::Reissue,
                        }),
                        false => None,
                    };
                    (run, again)
                }
            },
        };
        if let Some((continuation, results)) = &run.fired {
            fires.push(host_fire(&continuation.continuation, results));
        }
        let mut next: Vec<HostCall> = run
            .reproduced
            .into_iter()
            .map(|(_, record)| HostCall::Send {
                record,
                persist: false,
                issue: HostIssue::Restore,
            })
            .collect();
        next.extend(again);
        evidence.append(run.evidence);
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

/// Added by C5 of the cost mapping: the storage rule of a host differential (C5.1).
#[derive(Clone, Copy, Debug)]
enum StorageRule {
    /// Each issue charges its storage, and each removal refunds it.
    Legacy,
    /// The rule of v6 (`CostManager::charge_storage_left_in_space`).
    LeftInSpace,
}

/// The most rounds of one operation in a host differential.
const MAX_DIFFERENTIAL_ROUNDS: usize = 8;

/// Added by C5 of the cost mapping (C5.10): one operation and each round that it re-issues, with
/// the fires and the evidence of all rounds.
struct AgentRounds {
    fires: Vec<(String, Vec<Par>)>,
    evidence: Evidence,
    rounds: usize,
}

/// Added by C5 of the cost mapping (C5.10): runs `op` over `env` and then each round that it
/// re-issues, as the reducer runs a re-issue. A re-issue has the origin `Internal`, and a
/// precharged re-issue runs under `membrane::precharged`.
async fn agent_rounds(
    space: &impl ISpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>,
    env: &SpaceEnv,
    op: SpaceOp,
) -> Result<AgentRounds, String> {
    let agent = Bag::default();
    let (result, mut evidence) = agent_evidence(space, &agent, env, op).await;
    let mut outcome = result.map_err(|error| format!("round 0 fails: {error}"))?;
    let mut fires = fired(&outcome);
    let mut rounds = 1;
    while let Some(SpaceReissue {
        op: reissued,
        precharged,
        ..
    }) = outcome.reissue.take()
    {
        if rounds == MAX_DIFFERENTIAL_ROUNDS {
            return Err(format!("the operation re-issues {rounds} rounds"));
        }
        let internal = SpaceEnv {
            origin: OpOrigin::Internal,
            ..env.clone()
        };
        let round = agent_evidence(space, &agent, &internal, reissued);
        let (result, later) = match precharged {
            true => membrane::precharged(round).await,
            false => round.await,
        };
        outcome = result.map_err(|error| format!("round {rounds} fails: {error}"))?;
        fires.extend(fired(&outcome));
        evidence.append(later);
        rounds += 1;
    }
    Ok(AgentRounds {
        fires,
        evidence,
        rounds,
    })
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
    compare_with_host_over(&Rig::new().await, ops, StorageRule::Legacy).await
}

/// Changed by C5 of the cost mapping (C5.1 and C5.10): the differential over the rig `rig` under
/// the storage rule `rule`. Each operation runs with its re-issued rounds, and the host program
/// follows the rows of all rounds. The function also returns the comparable charges and the
/// rounds of each operation.
async fn compare_with_host_over(
    rig: &Rig,
    ops: &[SpaceOp],
    rule: StorageRule,
) -> Result<Compared, TestCaseError> {
    let host = charged_host().await;
    match rule {
        StorageRule::Legacy => {}
        StorageRule::LeftInSpace => {
            rig.env.cost.charge_storage_left_in_space();
            host.cost.charge_storage_left_in_space();
        }
    }
    let mut compared = Compared {
        receive_binds: Vec::new(),
        fires: Vec::with_capacity(ops.len()),
        charges: Vec::with_capacity(ops.len()),
        rounds: Vec::with_capacity(ops.len()),
    };
    for (index, op) in ops.iter().enumerate() {
        let agent = agent_rounds(&rig.host, &rig.env, op.clone())
            .await
            .map_err(|error| TestCaseError::fail(format!("operation {index}: {error}")))?;
        let receipts = agent.evidence.rows();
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
        let charges = agent.evidence.comparable();
        prop_assert_eq!(
            &charges,
            &host_evidence.comparable(),
            "the charges of operation {}: {:?}",
            index,
            op
        );
        prop_assert_eq!(
            &agent.fires,
            &host_fires,
            "the fires of operation {}",
            index
        );
        compared.charges.push(charges);
        compared.rounds.push(agent.rounds);
        compared.fires.push(agent.fires);
    }
    prop_assert_eq!(store_bytes(&rig.host).await, store_bytes(&host.space).await);
    Ok(compared)
}

// ─── Example tests ────────────────────────────────────────────────────────────────────────

/// Two equal sends store two equal records (the hot store keeps duplicates), and each receive
/// takes exactly one of them (F3, F4).
#[tokio::test]
async fn space_disciplines_bag_duplicate_multiplicity() {
    let rig = Rig::new().await;
    let twin = send_on(SPACE, &channel(), 5, false);
    rig.send(twin.clone()).await;
    rig.send(twin.clone()).await;
    rig.send(salted(6, 1, false)).await;
    let log = rig.log().await;
    assert_eq!(labels(&log), vec!["produce D", "produce D", "produce D"]);
    let stored = produces(&log);
    assert_eq!(
        stored[0], stored[1],
        "the two equal sends have one identity"
    );
    assert_eq!(rig.values().await, vec![(5, false), (5, false), (6, false)]);
    assert_eq!(fired(&rig.receive(receiving("a", exactly(5))).await), vec![
        delivery("a", &[])
    ]);
    assert_eq!(
        rig.values().await,
        vec![(5, false), (6, false)],
        "the removal of one of two equal records keeps the other"
    );
    assert_eq!(fired(&rig.receive(receiving("b", exactly(5))).await), vec![
        delivery("b", &[])
    ]);
    assert_eq!(rig.values().await, vec![(6, false)]);
    assert!(rig
        .receive(receiving("c", exactly(5)))
        .await
        .fires
        .is_empty());
    assert_eq!(rig.waiters().await, vec!["c".to_string()]);
}

/// The choices of the agent do not depend on the list order of the store (F1, F15). Play picks at
/// random among the candidates of each search (decision 102, rule CR-1). Each run on a fresh rig
/// stores the records 3, 1 and 2, and the receives `a`, `b` and `c` take each record once. Each
/// run also parks the waiters `x`, `y` and `z`, and the sends 7, 8 and 9 fire each waiter once.
/// The play store lists its entries newest first. Over [`PICK_RUNS`] runs, `a` takes each of the
/// three records, and the send 7 fires each of the three waiters. One of the three outcomes of
/// `a` is missing with a chance of `3·(2/3)^64`, which is less than `2·10^-11`, and the same
/// bound holds for the send 7. The unit test
/// `space_pick_helpers_shuffle_in_play_and_keep_dr75_in_the_restage` of `spaces/generic.rs`
/// checks that the restage of R-A keeps the DR-75 order, and
/// `space_pick_helpers_put_the_named_candidates_first_in_replay` that replay takes the recorded
/// candidates first. Decision 90 (C6, step D) removed the replay half of this test.
/// `space_disciplines_bag_replay_equal` replays the random picks of play from the play log.
///
/// Changed by decision 102 (plan v2 pins): play picks at random, so the claim on the list order
/// is a claim on the replay order. The text before: "A receive takes the first record in the
/// canonical order of DR-75, and a send fires the first waiter in canonical order: by the source
/// hash, whatever the list order of the store (decision 41, F1, F15)."
#[tokio::test]
async fn space_disciplines_bag_first_match_canonical_order() {
    let sends = ordered_sends(&[(3, false), (1, false), (2, false)]);
    let stores: Vec<SpaceOp> = sends.iter().cloned().map(SpaceOp::Produce).collect();
    // Retired by decision 90 (C6, step D): the replay half ran through the rigged replay modes.
    // `space_disciplines_bag_replay_equal`,
    // `space_pick_helpers_put_the_named_candidates_first_in_replay` and
    // `space_rigged_replay_equal_hashmap` check the replay of the picks of play.
    let takes: Vec<SpaceOp> = ["a", "b", "c"]
        .into_iter()
        .map(|name| SpaceOp::Consume(receiving(name, any())))
        .collect();
    let newest_records: Vec<Blake2b256Hash> = sends.iter().rev().map(record_hash).collect();
    let receives = ordered_receives(vec![
        receiving("x", any()),
        receiving("y", any()),
        receiving("z", any()),
    ]);
    let parks: Vec<SpaceOp> = receives.iter().cloned().map(SpaceOp::Consume).collect();
    // Retired by decision 90 (C6, step D): the replay half ran through the rigged replay modes.
    // `space_disciplines_bag_replay_equal`,
    // `space_pick_helpers_put_the_named_candidates_first_in_replay` and
    // `space_rigged_replay_equal_hashmap` check the replay of the picks of play.
    let offers: Vec<SpaceOp> = [7, 8, 9]
        .into_iter()
        .map(|value| SpaceOp::Produce(salted(value, 1, false)))
        .collect();
    let newest_waiters: Vec<Blake2b256Hash> = receives.iter().rev().map(waiter_hash).collect();
    let mut first_records: BTreeSet<i64> = BTreeSet::new();
    let mut first_waiters: BTreeSet<String> = BTreeSet::new();
    for _ in 0..PICK_RUNS {
        let played = played_order(&stores, &takes)
            .await
            .expect("the play of the records");
        assert_eq!(
            played.listed.records, newest_records,
            "the play store lists the records newest first"
        );
        let delivered: Vec<(String, Vec<Par>)> = played.outcomes.iter().flat_map(fired).collect();
        let names: Vec<&str> = delivered.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, vec!["a", "b", "c"], "each receive takes one record");
        let mut values: Vec<i64> = delivered
            .iter()
            .map(|(_, values)| value_of(values))
            .collect();
        first_records.insert(values[0]);
        values.sort();
        assert_eq!(values, vec![1, 2, 3], "the receives take each record once");
        assert!(played.rig.values().await.is_empty());
        // Retired by decision 90 (C6, step D): the replay half ran through the rigged replay modes.
        // `space_disciplines_bag_replay_equal`,
        // `space_pick_helpers_put_the_named_candidates_first_in_replay` and
        // `space_rigged_replay_equal_hashmap` check the replay of the picks of play.

        let played = played_order(&parks, &offers)
            .await
            .expect("the play of the waiters");
        assert_eq!(
            played.listed.waiters, newest_waiters,
            "the play store lists the waiters newest first"
        );
        let delivered: Vec<(String, Vec<Par>)> = played.outcomes.iter().flat_map(fired).collect();
        let values: Vec<i64> = delivered
            .iter()
            .map(|(_, values)| value_of(values))
            .collect();
        assert_eq!(values, vec![7, 8, 9], "each send fires one waiter");
        let mut names: Vec<String> = delivered.into_iter().map(|(name, _)| name).collect();
        first_waiters.insert(names[0].clone());
        names.sort();
        assert_eq!(
            names,
            vec!["x", "y", "z"],
            "the sends fire each waiter once"
        );
        assert!(played.rig.waiters().await.is_empty());
        // Retired by decision 90 (C6, step D): the replay half ran through the rigged replay modes.
        // `space_disciplines_bag_replay_equal`,
        // `space_pick_helpers_put_the_named_candidates_first_in_replay` and
        // `space_rigged_replay_equal_hashmap` check the replay of the picks of play.
    }
    assert_eq!(
        first_records,
        BTreeSet::from([1, 2, 3]),
        "the receive a takes each record in some run"
    );
    assert_eq!(
        first_waiters,
        BTreeSet::from(["x".to_string(), "y".to_string(), "z".to_string()]),
        "the send 7 fires each waiter in some run"
    );
}

/// A receive checks its guard once, on its pick. A refusal parks it, although another record
/// would pass the guard (decision 37, F2). Play picks the record 1 or the record 2 at random, each
/// with a chance of 1/2 (decision 102, rule CR-1). A pick of 2 fires `w`, which is the other
/// allowed outcome. So the test tries fresh rigs until the pick is 1
/// ([`parked_by_a_refused_pick`]). All [`PARK_TRIES`] tries pick 2 with a chance of `2^-128`.
///
/// Changed by decision 102 (plan v2 pins): play picks at random. The text before: "A receive
/// checks its guard once, on its first spatial match. A refusal parks it, although a later record
/// would pass the guard (decision 37, F2)."
#[tokio::test]
async fn space_disciplines_bag_guard_checked_once_on_first_spatial_match() {
    let sends = ordered_sends(&[(1, false), (2, false)]);
    let rig = parked_by_a_refused_pick(
        &sends,
        &guarded(receiving("w", any()), equals(2)),
        &delivery("w", &[2]),
    )
    .await;
    assert_eq!(rig.waiters().await, vec!["w".to_string()]);
    assert_eq!(rig.values().await, vec![(1, false), (2, false)]);
    assert_eq!(
        fired(&rig.receive(receiving("v", exactly(2))).await),
        vec![delivery("v", &[])],
        "negative control: the record 2 matches a receive that meets it first"
    );
    assert_eq!(rig.values().await, vec![(1, false)]);
}

/// A send skips a waiter whose guard refuses and fires the next waiter in canonical order
/// (decision 37, the produce side).
#[tokio::test]
async fn space_disciplines_bag_produce_guard_refusal_moves_to_next_waiter() {
    let rig = Rig::new().await;
    let receives = ordered_receives(vec![
        guarded(receiving("refuses", any()), equals(7)),
        receiving("takes", any()),
    ]);
    for receive in &receives {
        rig.receive(receive.clone()).await;
    }
    assert_eq!(fired(&rig.send(salted(5, 1, false)).await), vec![delivery(
        "takes",
        &[5]
    )]);
    assert_eq!(rig.waiters().await, vec!["refuses".to_string()]);
    assert_eq!(fired(&rig.send(salted(7, 2, false)).await), vec![delivery(
        "refuses",
        &[7]
    )]);
    assert!(rig.waiters().await.is_empty());
    assert!(rig.values().await.is_empty());
}

/// A peek fire removes the record, as the host COMM does, and the same operation sends the
/// record again with its identity and its own seal (decision 45, Rule E). A persistent record
/// stays, so nothing is sent again.
#[tokio::test]
async fn space_disciplines_bag_peek_restores_record() {
    let rig = Rig::new().await;
    let mut sending = salted(5, 1, false);
    sending.data.seal = Some(seal(2));
    rig.send(sending).await;
    let stored = produces(&rig.log().await);
    let peek = ConsumeOp {
        stored: Some(seal(4)),
        ..peeking(receiving("p", any()))
    };
    let outcome = rig.receive(peek).await;
    assert_eq!(fired(&outcome), vec![delivery("p", &[5])]);
    assert!(
        !outcome.fires[0].results[0].persistent,
        "the flag of the host"
    );
    assert_eq!(outcome.reissue, None);
    let log = rig.log().await;
    assert_eq!(labels(&log), vec!["consume D", "comm D peek", "produce D"]);
    assert_eq!(
        produces(&log),
        stored,
        "the restore has the identity of the record, with the seal of the record, not of the peek"
    );
    assert_eq!(rig.values().await, vec![(5, false)]);

    let rig = Rig::new().await;
    rig.send(salted(6, 1, true)).await;
    rig.log().await;
    let outcome = rig.receive(peeking(receiving("q", any()))).await;
    assert!(outcome.fires[0].results[0].persistent);
    assert_eq!(labels(&rig.log().await), vec!["consume D", "comm D peek"]);
    assert_eq!(rig.values().await, vec![(6, true)]);
}

/// The restore of a peeked record is the host's second send: it is offered to the waiters
/// first, so a guarded waiter that admits the record fires (decision 45, Rule E). The waiter `w`
/// must park first. Play picks the record 1 or the record 2 for `w` at random, each with a chance
/// of 1/2 (decision 102, rule CR-1), and only a pick of 1 parks `w`. So the test tries fresh rigs
/// until `w` parks ([`parked_by_a_refused_pick`]). All [`PARK_TRIES`] tries pick 2 with a chance
/// of `2^-128`. The steps after the park have one allowed outcome each.
#[tokio::test]
async fn space_disciplines_bag_peek_restore_fires_guarded_waiter() {
    let sends = ordered_sends(&[(1, false), (2, false)]);
    let rig = parked_by_a_refused_pick(
        &sends,
        &guarded(receiving("w", any()), equals(2)),
        &delivery("w", &[2]),
    )
    .await;
    assert_eq!(
        rig.waiters().await,
        vec!["w".to_string()],
        "w meets 1 first"
    );
    rig.log().await;
    let outcome = rig.receive(peeking(receiving("p", exactly(2)))).await;
    assert_eq!(fired(&outcome), vec![
        delivery("p", &[]),
        delivery("w", &[2])
    ]);
    assert_eq!(outcome.reissue, None);
    let log = rig.log().await;
    assert_eq!(labels(&log), vec![
        "consume D",
        "comm D peek",
        "produce D",
        "comm D"
    ]);
    assert_eq!(
        produces(&log)[0].hash,
        record_hash(&sends[1]),
        "the second send has the identity of the record"
    );
    assert_eq!(rig.values().await, vec![(1, false)]);
    assert!(rig.waiters().await.is_empty());
}

/// A send fires a peek waiter and keeps its datum in flight: the datum goes to the next waiter,
/// and it is stored when no waiter takes it (decision 30). Play picks the first waiter of the
/// send 3 at random among `p` and `t`, each with a chance of 1/2 (decision 102, rule CR-1). A
/// pick of `t` spends the datum, and `p` stays, which is the other allowed outcome. So the test
/// tries fresh rigs until the pick is `p`. All [`PARK_TRIES`] tries pick `t` with a chance of
/// `2^-128`. The steps after that pick have one allowed outcome each.
#[tokio::test]
async fn space_disciplines_bag_peek_waiter_reoffers_the_datum() {
    let receives = ordered_receives(vec![peeking(receiving("p", any())), receiving("t", any())]);
    let mut picked = None;
    for _ in 0..PARK_TRIES {
        let rig = Rig::new().await;
        for receive in &receives {
            rig.receive(receive.clone()).await;
        }
        rig.log().await;
        let outcome = rig.send(salted(3, 1, false)).await;
        let fires = fired(&outcome);
        match fires.as_slice() {
            [(first, _), _] if first.as_str() == "p" => {
                picked = Some((rig, outcome));
                break;
            }
            [only] => {
                assert_eq!(only, &delivery("t", &[3]), "the pick t spends the datum");
                assert_eq!(rig.waiters().await, vec!["p".to_string()]);
                assert!(rig.values().await.is_empty());
            }
            more => panic!("the send fires p and then t, or t only: {more:?}"),
        }
    }
    let Some((rig, outcome)) = picked else {
        panic!("no try of {PARK_TRIES} picks the peek waiter p first");
    };
    assert_eq!(fired(&outcome), vec![
        delivery("p", &[3]),
        delivery("t", &[3])
    ]);
    assert!(!outcome.fires[0].results[0].persistent);
    let log = rig.log().await;
    assert_eq!(labels(&log), vec![
        "produce D",
        "comm D peek",
        "produce D",
        "comm D"
    ]);
    assert_eq!(log[0], log[2], "the re-offer has the identity of the send");
    assert!(rig.values().await.is_empty());
    assert!(rig.waiters().await.is_empty());

    rig.receive(peeking(receiving("q", any()))).await;
    rig.log().await;
    assert_eq!(fired(&rig.send(salted(4, 1, false)).await), vec![delivery(
        "q",
        &[4]
    )]);
    assert_eq!(labels(&rig.log().await), vec![
        "produce D",
        "comm D peek",
        "produce D"
    ]);
    assert_eq!(rig.values().await, vec![(4, false)]);
}

/// A persistent send fires every waiter that takes it, once each, and is then stored. Play picks
/// the order of the fires at random (decision 102, rule CR-1), so each run on a fresh rig fires
/// `w1` and `w2` in one of the two orders. Over [`PICK_RUNS`] runs both orders occur. One of the
/// two orders is missing with a chance of `2^-63`.
///
/// Changed by decision 102 (plan v2 pins): play picks at random. The text before: "A persistent
/// send fires every waiter that takes it, in canonical order, and is then stored."
#[tokio::test]
async fn space_disciplines_bag_persistent_send_fires_each_waiter_then_stores() {
    let receives = ordered_receives(vec![receiving("w1", any()), receiving("w2", any())]);
    let mut orders: BTreeSet<Vec<String>> = BTreeSet::new();
    for _ in 0..PICK_RUNS {
        let rig = Rig::new().await;
        for receive in &receives {
            rig.receive(receive.clone()).await;
        }
        rig.log().await;
        let outcome = rig.send(salted(4, 1, true)).await;
        let mut fires = fired(&outcome);
        orders.insert(fires.iter().map(|(name, _)| name.clone()).collect());
        fires.sort_by(|left, right| left.0.cmp(&right.0));
        assert_eq!(fires, vec![delivery("w1", &[4]), delivery("w2", &[4])]);
        assert_eq!(outcome.reissue, None);
        assert_eq!(labels(&rig.log().await), vec![
            "produce D",
            "comm D",
            "produce D",
            "comm D",
            "produce D"
        ]);
        assert_eq!(rig.values().await, vec![(4, true)]);
        assert!(rig.waiters().await.is_empty());
    }
    assert_eq!(
        orders,
        BTreeSet::from([vec!["w1".to_string(), "w2".to_string()], vec![
            "w2".to_string(),
            "w1".to_string()
        ],]),
        "the send fires the waiters in both orders"
    );
}

/// A persistent receive drains every record that it binds, in canonical order, and then parks.
#[tokio::test]
async fn space_disciplines_bag_persistent_receive_drains_then_parks() {
    let rig = Rig::new().await;
    for send in ordered_sends(&[(1, false), (2, false)]) {
        rig.send(send).await;
    }
    rig.send(salted(9, 1, false)).await;
    rig.log().await;
    let outcome = rig.receive(persisting(receiving("r", any()))).await;
    let mut delivered: Vec<i64> = fired(&outcome)
        .iter()
        .map(|(_, values)| value_of(values))
        .collect();
    assert_eq!(delivered.len(), 3);
    delivered.sort();
    assert_eq!(delivered, vec![1, 2, 9]);
    assert_eq!(outcome.reissue, None);
    assert_eq!(labels(&rig.log().await), vec![
        "consume D",
        "comm D",
        "consume D",
        "comm D",
        "consume D",
        "comm D",
        "consume D"
    ]);
    assert!(rig.values().await.is_empty());
    assert_eq!(rig.waiters().await, vec!["r".to_string()]);
    assert_eq!(fired(&rig.send(salted(3, 1, false)).await), vec![delivery(
        "r",
        &[3]
    )]);
    assert_eq!(rig.waiters().await, vec!["r".to_string()]);
    assert!(rig.values().await.is_empty());
}

/// At `FIRE_ROUND_CAP` fires, and after one round of a divergent pair, the operation commits
/// its fires and re-issues the rest with no carried order (A10, I-21, decision 43).
#[tokio::test]
async fn space_disciplines_bag_round_cap_and_divergent_pair_reissue() {
    let rig = Rig::new().await;
    for index in 0..=FIRE_ROUND_CAP {
        rig.receive(receiving(&format!("w{index}"), any())).await;
    }
    rig.log().await;
    let forever = salted(1, 1, true);
    let outcome = rig.send(forever.clone()).await;
    assert_eq!(outcome.fires.len(), FIRE_ROUND_CAP);
    assert_eq!(
        outcome.reissue,
        Some(SpaceReissue {
            op: SpaceOp::Produce(ProduceOp {
                reissued_ord: None,
                ..forever.clone()
            }),
            cause: ReissueCause::RoundCap,
            precharged: false,
        })
    );
    assert_eq!(rig.log().await.len(), 2 * FIRE_ROUND_CAP);
    assert!(rig.values().await.is_empty(), "the datum is in flight");
    assert_eq!(rig.waiters().await.len(), 1);
    let rest = rig
        .run(outcome.reissue.expect("the cap re-issues").op)
        .await
        .expect("the re-issue commits");
    assert_eq!(rest.fires.len(), 1);
    assert_eq!(rest.reissue, None);
    assert_eq!(rig.values().await, vec![(1, true)]);
    assert!(rig.waiters().await.is_empty());

    let rig = Rig::new().await;
    rig.receive(persisting(receiving("r", any()))).await;
    let outcome = rig.send(salted(9, 1, true)).await;
    assert_eq!(fired(&outcome), vec![delivery("r", &[9])]);
    assert_eq!(
        outcome.reissue.as_ref().map(|reissue| reissue.cause),
        Some(ReissueCause::DivergentPair)
    );
    assert!(rig.values().await.is_empty());
    assert_eq!(rig.waiters().await, vec!["r".to_string()]);

    let rig = Rig::new().await;
    rig.send(salted(8, 1, true)).await;
    let receive = persisting(receiving("s", any()));
    let outcome = rig.receive(receive.clone()).await;
    assert_eq!(fired(&outcome), vec![delivery("s", &[8])]);
    assert_eq!(
        outcome.reissue,
        Some(SpaceReissue {
            op: SpaceOp::Consume(receive),
            cause: ReissueCause::DivergentPair,
            precharged: false,
        })
    );
    assert_eq!(rig.values().await, vec![(8, true)]);
    assert!(rig.waiters().await.is_empty(), "the receive is in flight");
}

/// A re-issued persistent operation keeps the record and the identity of its first round,
/// because every `ord` of a bag is 0 (decision 43).
#[tokio::test]
async fn space_disciplines_bag_persistent_reissue_keeps_identity() {
    let rig = Rig::new().await;
    for index in 0..=FIRE_ROUND_CAP {
        rig.receive(receiving(&format!("w{index}"), any())).await;
    }
    rig.log().await;
    let forever = salted(1, 1, true);
    let first = rig.send(forever.clone()).await;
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
}

/// The restore of a peek at the round cap re-issues the produce of the payload of the record,
/// which has the identity of the record (decision 45, Rule E, decision 43). The guarded peek
/// waiters must park first. Play picks the record 1 or the record 2 for each of them at random,
/// each with a chance of 1/2 (decision 102, rule CR-1), and only a pick of 1 parks. So each
/// receive retries from a checkpoint until it parks ([`parked_from_a_checkpoint`]). One of the 64
/// receives fails all [`PARK_TRIES`] tries with a chance of `64·2^-128 = 2^-122` or less. The
/// steps after the parks have one allowed outcome each.
///
/// Changed by the base change to ca-canary: the rig takes the budget [`AMPLE_LIMIT`]. Each row
/// of a space job charges as a host operation of ca-canary (cost mapping C1.1), and the reset of
/// a try does not give back its phlo. A failed try of the park of index `i` fires its peek, and
/// the restore of the record 2 fires the `i` parked waiters. So the try spends `368·i + 624` phlo:
/// the issue of the receive (256) and `i + 1` fires (368 each), as measured on 2026-12-09. Five
/// runs spent from 631,901 to 1,072,000 phlo, so the budget of the suite (1,000,000) runs out in
/// some runs. The number of failed tries of each park is geometric with ratio 1/2, and a failed
/// try spends at most `c = 23,808` phlo. So the failed tries spend `10^7` phlo or more with a
/// chance of `2^64·(3/2)^(-10^7/c) < 2^-181` or less (Chernoff bound).
#[tokio::test]
async fn space_disciplines_bag_peek_restore_reissue_keeps_identity() {
    let limit = i64::try_from(AMPLE_LIMIT).expect("the ample limit fits an i64");
    let rig = Rig::with_budget(&CostManager::new(Cost::create(
        limit,
        "rrs bag peek restore",
    )))
    .await;
    let sends = ordered_sends(&[(1, false), (2, false)]);
    for send in &sends {
        rig.send(send.clone()).await;
    }
    for index in 0..FIRE_ROUND_CAP {
        parked_from_a_checkpoint(
            &rig,
            &peeking(guarded(receiving(&format!("p{index}"), any()), equals(2))),
        )
        .await;
    }
    assert_eq!(
        rig.waiters().await.len(),
        FIRE_ROUND_CAP,
        "each meets 1 first"
    );
    rig.log().await;
    let outcome = rig.receive(peeking(receiving("peek", exactly(2)))).await;
    assert_eq!(
        outcome.fires.len(),
        FIRE_ROUND_CAP,
        "the peek and the restore share one cap"
    );
    assert_eq!(
        outcome.reissue,
        Some(SpaceReissue {
            op: SpaceOp::Produce(sends[1].clone()),
            cause: ReissueCause::RoundCap,
            precharged: false,
        }),
        "the restore re-issues the produce of the payload, not persistent, with no order"
    );
    let round_one = produces(&rig.log().await);
    assert_eq!(
        rig.values().await,
        vec![(1, false)],
        "the record is in flight"
    );
    let rest = rig
        .run(outcome.reissue.expect("the cap re-issues").op)
        .await
        .expect("the re-issue commits");
    assert_eq!(rest.fires.len(), 1);
    assert_eq!(rest.reissue, None);
    let round_two = produces(&rig.log().await);
    assert!(
        round_one
            .iter()
            .chain(&round_two)
            .all(|produce| produce.hash == record_hash(&sends[1])),
        "every send of the restored record has its identity"
    );
    assert_eq!(rig.values().await, vec![(1, false), (2, false)]);
    assert!(rig.waiters().await.is_empty());
}

/// A bag has no counter: no event touches a counter, the collection has no counter record, the
/// space counter stays 0, and every entry has the `ord` 0. The peek binds only the record 1, so
/// each step has one allowed outcome under the random picks of play (decision 102, rule CR-1).
#[tokio::test]
async fn space_disciplines_bag_no_counter_events() {
    let rig = Rig::new().await;
    for send in ordered_sends(&[(1, false), (2, true)]) {
        rig.send(send).await;
    }
    rig.receive(peeking(receiving("p", exactly(1)))).await;
    rig.receive(receiving("r", exactly(1))).await;
    rig.receive(receiving("w", exactly(3))).await;
    let log = rig.log().await;
    // Two stores, the peek fire and its restore, one fire, and one park.
    assert_eq!(log.len(), 2 + 3 + 2 + 1);
    assert!(
        labels(&log).iter().all(|label| label.contains(" D")),
        "every event is on the data channel: {:?}",
        labels(&log)
    );
    assert!(counter(&rig.host, &counter_channel(SPACE, &channel()))
        .await
        .is_empty());
    assert_eq!(
        counter(&rig.host, &space_counter_channel(SPACE)).await,
        vec![0]
    );
    assert!(records_on(&rig.host, &data())
        .await
        .iter()
        .all(|(ord, _, _)| *ord == 0));
    assert_eq!(rig.values().await.len(), 1);
    assert_eq!(rig.waiters().await, vec!["w".to_string()]);
}

/// After a checkpoint and a reset, the store holds the records of the history. For each of the
/// four records, a receive that only that record matches makes the same fire after the reset as
/// before it, and it reaches the same root. A receive over `any()` then picks one of the four
/// records at random (decision 102, rule CR-1), and it reaches the root of the removal of its
/// pick. Each step has one allowed outcome or checks membership, so the test has no miss
/// chance. The claim that the choice does not depend on the list order is a claim on the replay
/// order (rule CR-4), which `space_disciplines_bag_first_match_canonical_order` checks.
///
/// Changed by decision 102 (plan v2 pins): play picks at random, so two receives over `any()` can
/// make two choices. The text before: "After a checkpoint and a reset, the store holds the
/// records in the order of the history, and the agent makes the same choice and reaches the same
/// root."
#[tokio::test]
async fn space_disciplines_bag_checkpoint_restart_order_and_root() {
    let rig = Rig::new().await;
    for value in 1..=4 {
        rig.send(salted(value, 1, false)).await;
    }
    let start = rig
        .host
        .create_checkpoint()
        .await
        .expect("a checkpoint")
        .root;
    let mut roots: BTreeMap<i64, Blake2b256Hash> = BTreeMap::new();
    for value in 1..=4 {
        let first = fired(&rig.receive(receiving("a", exactly(value))).await);
        assert_eq!(
            first,
            vec![delivery("a", &[])],
            "a takes the record {value}"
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
        assert_eq!(rig.values().await.len(), 4);
        let again = fired(&rig.receive(receiving("a", exactly(value))).await);
        assert_eq!(
            again, first,
            "the fire after the reset is the fire before it"
        );
        assert_eq!(
            rig.host
                .create_checkpoint()
                .await
                .expect("a checkpoint")
                .root,
            after
        );
        rig.host
            .reset(&start)
            .await
            .expect("the reset to the start");
        roots.insert(value, after);
    }
    let picked = fired(&rig.receive(receiving("a", any())).await);
    let [(name, values)] = picked.as_slice() else {
        panic!("a receive over any() fires once: {picked:?}");
    };
    assert_eq!(name.as_str(), "a");
    let value = value_of(values);
    assert_eq!(
        Some(
            rig.host
                .create_checkpoint()
                .await
                .expect("a checkpoint")
                .root
        ),
        roots.get(&value).cloned(),
        "the pick {value} reaches the root of the removal of its record"
    );
}

/// The script of the replay test. It stores records, equal records among them, and it fires on
/// both sides. It has guard refusals, peeks with their restores, and a restore that fires a
/// guarded waiter. Persistent operations follow, and the last send makes a divergent pair. When
/// the guarded receive `g` parks, the operations make the fires of [`REPLAY_FIRES`].
fn replay_script() -> Vec<SpaceOp> {
    let sends = ordered_sends(&[(1, false), (2, false), (5, false)]);
    vec![
        SpaceOp::Produce(sends[0].clone()),
        SpaceOp::Produce(sends[1].clone()),
        SpaceOp::Produce(sends[2].clone()),
        SpaceOp::Produce(sends[2].clone()),
        SpaceOp::Consume(guarded(receiving("g", any()), equals(2))),
        SpaceOp::Consume(peeking(receiving("p", exactly(2)))),
        SpaceOp::Consume(receiving("a", exactly(5))),
        SpaceOp::Consume(peeking(receiving("q", any()))),
        SpaceOp::Consume(receiving("t", exactly(7))),
        SpaceOp::Consume(guarded(receiving("refuses", any()), refusing())),
        SpaceOp::Produce(salted(7, 1, true)),
        SpaceOp::Consume(persisting(receiving("drain", exactly(5)))),
        SpaceOp::Produce(salted(8, 1, false)),
        SpaceOp::Produce(salted(5, 9, true)),
    ]
}

/// The fires of each operation of [`replay_script`] in a play where the guarded receive `g`
/// parks. The receive `g` parks when its random pick is the record 1 or a record 5. The peek of
/// 2 and its restore fire `p` and `g`. The receive `a` takes one 5. The peek `q` binds a random
/// record and restores it. The persistent 7 fires `t` and stays in the store. The drain takes the
/// other 5 and parks. The last persistent 5 fires the drain as a divergent pair.
const REPLAY_FIRES: [usize; 14] = [0, 0, 0, 0, 0, 2, 1, 1, 0, 0, 1, 1, 0, 1];

/// Runs the replay script on `rig`.
async fn run_replay_script(rig: &Rig) -> Result<Vec<SpaceOutcome>, SpaceError> {
    let script = replay_script();
    let mut outcomes = Vec::with_capacity(script.len());
    for op in script {
        outcomes.push(rig.run(op).await?);
    }
    Ok(outcomes)
}

/// Replay stages the transactions of play: equal outcomes, every recorded COMM paired, and the
/// root of play. A replay without the log applies nothing, and its first job waits on a dormant
/// ticket.
///
/// Restored by the base change to ca-canary (plan M6 step 1) from 6bf10a721.
///
/// Changed: play picks records and waiters at random (decision 102, rule CR-1). So the test plays
/// on fresh spaces until `g` parks, and then the fires of [`REPLAY_FIRES`] hold. Each try parks
/// with a chance of 3/4, so all [`PARK_TRIES`] tries fire with a chance of `2^-256`. Replay
/// follows the picks of play, because it puts the recorded candidates first (rule CR-4).
///
/// Changed: the negative control. A job whose first event has no row in the log gets a dormant
/// ticket and applies nothing (rule R1). `check_replay_data` reports the parked ticket (base edit
/// E4).
#[tokio::test]
async fn space_disciplines_bag_replay_equal() {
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
        match played[4].fires.len() {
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

/// Added by C5 of the cost mapping: the operations of the host differentials of the bag. They are
/// stores, a guarded receive, peeks, persistent receives and sends, and a refusing guard. No
/// persistent receive meets a persistent record, so the host program ends.
fn differential_ops() -> Vec<SpaceOp> {
    let sends = ordered_sends(&[(1, false), (2, false)]);
    vec![
        SpaceOp::Produce(sends[0].clone()),
        SpaceOp::Produce(sends[1].clone()),
        SpaceOp::Consume(guarded(receiving("g", any()), equals(2))),
        SpaceOp::Consume(peeking(receiving("p", exactly(2)))),
        SpaceOp::Consume(peeking(receiving("q", any()))),
        SpaceOp::Consume(receiving("w", exactly(4))),
        SpaceOp::Consume(peeking(receiving("o", exactly(4)))),
        SpaceOp::Produce(salted(4, 1, true)),
        SpaceOp::Consume(receiving("r", exactly(4))),
        SpaceOp::Produce(salted(5, 1, false)),
        SpaceOp::Consume(persisting(receiving("drain", exactly(5)))),
        SpaceOp::Produce(salted(5, 2, false)),
        SpaceOp::Consume(guarded(receiving("refuses", any()), refusing())),
        SpaceOp::Produce(salted(6, 1, false)),
    ]
}

/// The host differential of the bag (cost mapping C5). Each bag operation and its host program
/// give the same rows and the same charges, row by row. The rows include the second send of a
/// peek and its fire (Rule E). The fires and the stores are equal too. Play picks at random
/// (decision 102, rule CR-1), and the host program follows the rows of the agent (plan v2 section
/// 5). So each run checks the picks of that run, and the test runs [`PICK_RUNS`] times on fresh
/// spaces.
///
/// Two picks of the program have two allowed outcomes each, with a chance of 1/2 each. `g` meets
/// 1 and parks, or meets 2 and fires. The persistent 4 fires `w` first or `o` first. Over the runs
/// every outcome of both picks occurs. An outcome is missing with a chance of `4·2^-64 = 2^-62` or
/// less.
///
/// Changed by cost mapping C5: the test compares the rows of the event logs and the charges of the
/// two cost managers.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn space_disciplines_bag_charges_equal_host() {
    let ops = differential_ops();
    let mut guarded_fires: BTreeSet<usize> = BTreeSet::new();
    let mut persistent_orders: BTreeSet<Vec<String>> = BTreeSet::new();
    for _ in 0..PICK_RUNS {
        let compared = compare_with_host(&ops)
            .await
            .unwrap_or_else(|failure| panic!("{failure}"));
        guarded_fires.insert(compared.fires[2].len());
        persistent_orders.insert(
            compared.fires[7]
                .iter()
                .map(|(name, _)| name.clone())
                .collect(),
        );
    }
    assert_eq!(
        guarded_fires,
        BTreeSet::from([0, 1]),
        "g parks on 1 in some run and fires on 2 in another"
    );
    assert_eq!(
        persistent_orders,
        BTreeSet::from([vec!["o".to_string(), "w".to_string()], vec![
            "w".to_string(),
            "o".to_string()
        ],]),
        "the persistent 4 fires w and o in both orders"
    );
}

/// The charges `charges` without the searches. Replay charges no search inline, because legacy
/// replay walks the log for them (cost mapping C5.6).
fn without_searches(charges: &[Cost]) -> Vec<Cost> {
    charges
        .iter()
        .filter(|charge| charge.operation != "search")
        .cloned()
        .collect()
}

/// Added by C5 of the cost mapping (item C5.1). Each bag operation charges what its host program
/// charges in play. It charges the same in rigged replay, except the searches. The check
/// runs under the legacy storage rule and under `LeftInSpace`. Play picks at random (decision
/// 102, rule CR-1), so each rule runs [`PICK_RUNS`] times on fresh spaces.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn space_disciplines_bag_charges_equal_host_in_play_and_replay() {
    let ops = differential_ops();
    for rule in [StorageRule::Legacy, StorageRule::LeftInSpace] {
        for run in 0..PICK_RUNS {
            let (play_space, replay_space) = play_and_replay().await;
            let rig = Rig::over(play_space.clone(), &budget()).await;
            let start = play_space
                .create_checkpoint()
                .await
                .expect("a checkpoint after the creation")
                .root;
            let compared = compare_with_host_over(&rig, &ops, rule)
                .await
                .unwrap_or_else(|failure| panic!("{rule:?} run {run}: {failure}"));
            let log = play_space
                .create_checkpoint()
                .await
                .expect("a checkpoint after play")
                .log;
            replay_space
                .rig_and_reset(start, log)
                .await
                .expect("the replay rigs the play log");
            let replay_budget = budget();
            match rule {
                StorageRule::Legacy => {}
                StorageRule::LeftInSpace => replay_budget.charge_storage_left_in_space(),
            }
            let replay_env = env_over(replay_space.clone(), &replay_budget);
            for (index, op) in ops.iter().enumerate() {
                let replayed = agent_rounds(&replay_space, &replay_env, op.clone())
                    .await
                    .unwrap_or_else(|failure| {
                        panic!("{rule:?} run {run}: operation {index}: {failure}")
                    });
                assert_eq!(
                    replayed.rounds, compared.rounds[index],
                    "{rule:?} run {run}: the rounds of operation {index}"
                );
                assert_eq!(
                    without_searches(&replayed.evidence.comparable()),
                    without_searches(&compared.charges[index]),
                    "{rule:?} run {run}: the charges of operation {index} in replay"
                );
            }
            replay_space
                .check_replay_data()
                .await
                .expect("every recorded event is used");
        }
    }
}

/// Added by C5 of the cost mapping (item C5.6). The search charges of the bag jobs in play equal
/// the walk of legacy replay over the log of play. Rigged replay runs the jobs first, because the
/// walk reads the notes that replay makes of each operation. Each positive search charge of play
/// has one walked search of the same price, and the totals are equal.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn space_disciplines_bag_search_charges_equal_the_replay_walk() {
    let ops = differential_ops();
    let (play_space, replay_space) = play_and_replay().await;
    let rig = Rig::over(play_space.clone(), &budget()).await;
    let start = play_space
        .create_checkpoint()
        .await
        .expect("a checkpoint after the creation")
        .root;
    let mut played: Vec<i64> = Vec::with_capacity(4 * ops.len());
    for op in &ops {
        let rounds = agent_rounds(&rig.host, &rig.env, op.clone())
            .await
            .unwrap_or_else(|failure| panic!("{failure}"));
        played.extend(
            rounds
                .evidence
                .charges
                .iter()
                .filter(|charge| charge.operation == "search" && charge.value > 0)
                .map(|charge| charge.value),
        );
    }
    let log = play_space
        .create_checkpoint()
        .await
        .expect("a checkpoint after play")
        .log;
    replay_space
        .rig_and_reset(start, log.clone())
        .await
        .expect("the replay rigs the play log");
    let pre_state = replay_space.create_soft_checkpoint().await;
    let replay_env = env_over(replay_space.clone(), &budget());
    for (index, op) in ops.iter().enumerate() {
        agent_rounds(&replay_space, &replay_env, op.clone())
            .await
            .unwrap_or_else(|failure| panic!("operation {index} replays: {failure}"));
    }
    let work = replay_space
        .search_work(&pre_state, 0..log.len())
        .await
        .expect("legacy replay walks the log");
    assert_eq!(
        played.iter().sum::<i64>(),
        searches_cost(&work).value,
        "the searches of play cost what the walk prices"
    );
    let mut walked: Vec<i64> = work
        .iter()
        .map(|search| search_cost(*search).value)
        .filter(|value| *value > 0)
        .collect();
    played.sort_unstable();
    walked.sort_unstable();
    assert_eq!(
        played, walked,
        "one walked search for each search charge of play"
    );
    assert!(played.len() >= 2, "the jobs charge searches");
}

/// Added by C5 of the cost mapping: a re-issued round of a bag send charges what the host
/// re-issue charges (item C5.10). `FIRE_ROUND_CAP + 1` waiters take 4. A persistent send of 4
/// fires `FIRE_ROUND_CAP` of them and re-issues. The second round fires the last waiter and
/// stores the record. The host program fires one waiter for each re-issue of its send. The rows
/// and the charges of both rounds equal the host chain.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn space_disciplines_bag_reissued_round_charges_equal_host() {
    let mut ops = Vec::with_capacity(FIRE_ROUND_CAP + 2);
    for index in 0..=FIRE_ROUND_CAP {
        ops.push(SpaceOp::Consume(receiving(
            &format!("w{index}"),
            exactly(4),
        )));
    }
    ops.push(SpaceOp::Produce(salted(4, 1, true)));
    let compared = compare_with_host(&ops)
        .await
        .unwrap_or_else(|failure| panic!("{failure}"));
    assert_eq!(
        compared.rounds.last(),
        Some(&2),
        "the persistent send runs two rounds"
    );
    assert_eq!(
        compared.fires.last().map(Vec::len),
        Some(FIRE_ROUND_CAP + 1),
        "the rounds fire every waiter"
    );
}

/// A persistent record and a non-persistent record with equal bytes have two source hashes, and
/// a receive binds one of them. Play picks at random among the two (decision 102, rule CR-1),
/// each with a chance of 1/2. The host program reads the persist flag of the pick from the
/// receipt of the agent (plan v2 section 5). The pin of the host program names a record only by
/// its bytes, and host play picks between the two at random (DR-129). So the program makes its
/// consume again until it binds the record with the persist flag of the agent (decision 89). All
/// [`support::charged_host::HOST_DRAWS`] draws miss that flag with a chance of `2^-1024`. Over
/// [`PICK_RUNS`] runs the agent binds each of the two records. One of them is missing with a
/// chance of `2^-63`.
///
/// Changed by decision 102 (plan v2 pins): play picks at random, and the test has a new name. The
/// name before: `space_disciplines_bag_persistent_twin_binds_the_canonical_record`. The text
/// before: "A persistent record and a non-persistent record with equal bytes have two source
/// hashes, and a receive binds the first of them in canonical order (decision 41). The pin of the
/// host program names a record only by its bytes, and host play picks between the two at random
/// (DR-129). So the program makes its consume again until it binds the record with the canonical
/// persist flag (decision 89). The test runs the program `TWIN_RUNS` times."
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn space_disciplines_bag_persistent_twin_binds_the_pick() {
    let twin = salted(1, 0, true);
    let record = salted(1, 0, false);
    assert_eq!(twin.data, record.data, "the two records have equal bytes");
    let ops = vec![
        SpaceOp::Produce(twin),
        SpaceOp::Produce(record),
        SpaceOp::Consume(receiving("t", exactly(1))),
    ];
    let mut flags: BTreeSet<bool> = BTreeSet::new();
    for _ in 0..PICK_RUNS {
        let compared = compare_with_host(&ops)
            .await
            .unwrap_or_else(|failure| panic!("{failure}"));
        match compared.receive_binds.as_slice() {
            [persistent] => {
                flags.insert(*persistent);
            }
            other => panic!("the receive binds one record: {other:?}"),
        }
    }
    assert_eq!(
        flags,
        BTreeSet::from([false, true]),
        "the receive binds each of the two records in some run"
    );
}

/// A fire removes exactly the waiter that it fires, by its record identity. Two waiters with
/// equal patterns stay apart, where a removal by pattern equality could take the other one
/// (D10, F12, F13). Play picks the waiter of the first send at random, each with a chance of 1/2
/// (decision 102, rule CR-1). In each run on a fresh rig the first send fires one waiter, the
/// other waiter stays, and the second send fires it. Over [`PICK_RUNS`] runs each waiter fires
/// first. One of them is missing with a chance of `2^-63`.
///
/// Changed by decision 102 (plan v2 pins): play picks at random, so the test checks both picks.
#[tokio::test]
async fn space_disciplines_bag_waiter_removal_by_identity_not_pattern() {
    let receives = ordered_receives(vec![receiving("first", any()), receiving("second", any())]);
    assert_eq!(
        receives[0].pattern, receives[1].pattern,
        "the two waiters have equal patterns"
    );
    let mut first_fires: BTreeSet<String> = BTreeSet::new();
    for _ in 0..PICK_RUNS {
        let rig = Rig::new().await;
        for receive in receives.iter().rev() {
            rig.receive(receive.clone()).await;
        }
        let fires = fired(&rig.send(salted(1, 1, false)).await);
        let (name, other) = match fires.as_slice() {
            [(name, _)] => match name.as_str() {
                "first" => ("first", "second"),
                "second" => ("second", "first"),
                unknown => panic!("an unknown waiter fires: {unknown}"),
            },
            more => panic!("the send fires one waiter: {more:?}"),
        };
        assert_eq!(fires, vec![delivery(name, &[1])]);
        assert_eq!(
            rig.waiters().await,
            vec![other.to_string()],
            "the fire removes only the waiter that it fires"
        );
        assert_eq!(fired(&rig.send(salted(2, 1, false)).await), vec![delivery(
            other,
            &[2]
        )]);
        assert!(rig.waiters().await.is_empty());
        first_fires.insert(name.to_string());
    }
    assert_eq!(
        first_fires,
        BTreeSet::from(["first".to_string(), "second".to_string()]),
        "each waiter fires first in some run"
    );
}

// ─── Property tests: the invariants of DataCollection.v and ContinuationCollection.v ───────

/// A failure of a property case with `message`.
fn failure(message: impl Into<String>) -> TestCaseError { TestCaseError::fail(message.into()) }

/// Added by decision 102 (plan v2 pins): a count of the cases of a property that reached one
/// behavior. A property asserts a least count after its run, so a property that never reaches its
/// behavior fails instead of passing with no evidence.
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

/// The record that the one fire of `outcome` binds, or a failure.
fn fired_record(outcome: &SpaceOutcome) -> Result<ListParWithRandom, TestCaseError> {
    match outcome.fires.as_slice() {
        [fire] => match fire.results.as_slice() {
            [result] => Ok((*result.removed_datum).clone()),
            other => Err(failure(format!("one result: {other:?}"))),
        },
        other => Err(failure(format!("one fire: {other:?}"))),
    }
}

/// Records of distinct values and salts. A pair with one value and one salt is a pair of equal
/// records.
fn arb_records(max: usize) -> BoxedStrategy<Vec<(i64, u64)>> {
    vec((0i64..4, 0u64..1_000), 0..=max).boxed()
}

/// F1 `bag_visit_order_canonical`: receives that take every value drain each record once. Play
/// picks the record of each receive at random (decision 102, rule CR-1). Each case plays the
/// stores in the generated order and then the receives. The drained source hashes are the
/// stored source hashes, each once, and the store ends empty. Each assertion holds for every
/// pick, so the property has no miss chance. Changed by decision 90 (C6, step D): the property
/// keeps only its play half. `space_disciplines_bag_replay_equal` replays the random picks of play.
///
/// Changed by decision 102 (plan v2 pins): play picks at random, so the claim on the insertion
/// order is a claim on the replay order. The text before: "receives that take every value drain
/// the records in the canonical order of their source hashes, for every insertion order (decision
/// 41)."
#[test]
fn prop_bag_visit_order_canonical() {
    let strategy = arb_records(6).prop_filter("at least one record", |records| !records.is_empty());
    check(pure_config(), strategy, |records| {
        tokio_runtime().block_on(visit_order_case(records))
    });
}

async fn visit_order_case(records: Vec<(i64, u64)>) -> Result<(), TestCaseError> {
    let stores = |order: &[(i64, u64)]| -> Vec<SpaceOp> {
        order
            .iter()
            .map(|(value, salt)| SpaceOp::Produce(salted(*value, *salt, false)))
            .collect()
    };
    let generated = stores(&records);
    // Retired by decision 90 (C6, step D): only the replay half read this binding.
    // `space_disciplines_bag_replay_equal` replays the random picks of play.
    let probe: Vec<SpaceOp> = (0..records.len())
        .map(|index| SpaceOp::Consume(receiving(&format!("r{index}"), any())))
        .collect();
    let played = played_order(&generated, &probe).await?;
    let mut drained = Vec::with_capacity(played.outcomes.len());
    for outcome in &played.outcomes {
        drained.push(Produce::create(&data(), &fired_record(outcome)?, false).hash);
    }
    drained.sort();
    let mut stored: Vec<Blake2b256Hash> = records
        .iter()
        .map(|(value, salt)| record_hash(&salted(*value, *salt, false)))
        .collect();
    stored.sort();
    prop_assert_eq!(&drained, &stored, "the receives drain each record once");
    prop_assert!(played.rig.values().await.is_empty());
    // Retired by decision 90 (C6, step D): the replay half ran through the rigged replay modes.
    // `space_disciplines_bag_replay_equal`,
    // `space_pick_helpers_put_the_named_candidates_first_in_replay` and
    // `space_rigged_replay_equal_hashmap` check the replay of the picks of play.
    Ok(())
}

/// F2 `bag_consume_first_spatial_match`: a receive takes a record that its pattern binds, and it
/// checks its guard once, on that record. A refusal parks it, whatever the other records
/// (decision 37). Play picks the record at random among the records that the pattern binds
/// (decision 102, rule CR-1). An allowed outcome is a fire of a record that the pattern binds and
/// the guard admits, or a park when no record binds or the guard refuses a record that binds.
/// Each case runs the receive on fresh rigs, at most [`PARK_TRIES`] times, until every allowed
/// outcome occurs, and each outcome must be allowed. A case stores at most six records, so each
/// allowed outcome has a chance of 1/6 or more in each try. So one of the at most six outcomes of
/// a case is missing with a chance of `6·(5/6)^128`, which is less than `5·10^-10`. For the 64
/// cases that chance is less than `3·10^-8`. The test counts the cases with two or more allowed
/// outcomes, and the cases where the pick decides between a fire and a park.
///
/// Changed by decision 102 (plan v2 pins): play picks at random. The text before: "a receive
/// takes the first record in canonical order that its pattern binds, and it checks its guard
/// once, on that record. A refusal parks it, whatever the later records (decision 37)."
#[test]
fn prop_bag_consume_first_spatial_match() {
    // Added by decision 102 (plan v2 pins).
    let choices = Hits::new();
    let mixed = Hits::new();
    let strategy = (arb_records(6), arb_pat())
        .prop_flat_map(|(records, pat)| (Just(records), Just(pat), arb_guard(pat)));
    check(pure_config(), strategy, |(records, pat, guard)| {
        tokio_runtime().block_on(first_match_case(records, pat, guard, &choices, &mixed))
    });
    choices.assert_at_least(8, "F2 cases with two or more allowed outcomes");
    mixed.assert_at_least(
        2,
        "F2 cases where the pick decides between a fire and a park",
    );
}

async fn first_match_case(
    records: Vec<(i64, u64)>,
    pat: Pat,
    guard: Guard,
    choices: &Hits,
    mixed: &Hits,
) -> Result<(), TestCaseError> {
    let sends: Vec<ProduceOp> = records
        .iter()
        .map(|(value, salt)| salted(*value, *salt, false))
        .collect();
    // The allowed outcomes: `None` for a park, and the source hash of each record that a fire can
    // bind.
    let mut allowed: BTreeSet<Option<Blake2b256Hash>> = BTreeSet::new();
    let mut fitting = 0usize;
    for send in &sends {
        let value = value_of(&send.data.pars);
        match (pat.fits(value), guard.admits(value)) {
            (true, true) => {
                fitting += 1;
                allowed.insert(Some(record_hash(send)));
            }
            (true, false) => {
                fitting += 1;
                allowed.insert(None);
            }
            (false, _) => {}
        }
    }
    if fitting == 0 {
        allowed.insert(None);
    }
    let receive = ConsumeOp {
        guard: guard.par(),
        ..receiving("k", pat.pattern())
    };
    let mut seen: BTreeSet<Option<Blake2b256Hash>> = BTreeSet::new();
    for _ in 0..PARK_TRIES {
        let rig = Rig::new().await;
        for send in &sends {
            rig.send(send.clone()).await;
        }
        let outcome = rig.receive(receive.clone()).await;
        let pick = match outcome.fires.as_slice() {
            [] => {
                prop_assert_eq!(rig.waiters().await, vec!["k".to_string()]);
                prop_assert_eq!(rig.values().await.len(), sends.len());
                None
            }
            [_] => {
                prop_assert!(rig.waiters().await.is_empty());
                prop_assert_eq!(rig.values().await.len() + 1, sends.len());
                Some(Produce::create(&data(), &fired_record(&outcome)?, false).hash)
            }
            more => return Err(failure(format!("a receive fires once or parks: {more:?}"))),
        };
        prop_assert!(
            allowed.contains(&pick),
            "the outcome {:?} is allowed: {:?}",
            pick,
            allowed
        );
        seen.insert(pick);
        if seen.len() == allowed.len() {
            break;
        }
    }
    prop_assert_eq!(
        &seen,
        &allowed,
        "every allowed outcome occurs in {} tries",
        PARK_TRIES
    );
    if allowed.len() >= 2 {
        choices.hit();
    }
    if allowed.len() >= 2 && allowed.contains(&None) {
        mixed.hit();
    }
    Ok(())
}

/// F3 `bag_multiplicity_preserved`: over generated programs, the agent keeps the multiset of the
/// model. A store adds exactly one record, a fire removes exactly the non-persistent records
/// that it binds, and a peek sends its record again (decision 45, Rule E). The fires agree too.
/// Play picks at random (decision 102, rule CR-1), so the model follows the picks of the agent and
/// checks that the plans allow each pick ([`BagModel`]). Each generated program runs
/// [`CASE_RUNS`] times on fresh rigs, so the model meets more picks. Each assertion holds for every
/// pick. The count of the second sends that fire a waiter depends on the picks. Its miss chance is
/// an estimate and not a bound: about 30 programs of the Rule E scenario run 4 times each, and
/// one run reaches such a fire with a chance of about 1/4 or more. So all runs miss with a chance
/// of about `(3/4)^120`, which is about `10^-15`.
///
/// Changed by decision 102 (plan v2 pins): the model follows the picks of the agent, and each
/// program runs [`CASE_RUNS`] times.
#[test]
fn prop_bag_multiplicity_preserved() {
    check(pure_config(), arb_any_program(), |program| {
        let runtime = tokio_runtime();
        for _ in 0..CASE_RUNS {
            runtime.block_on(multiplicity_case(program.clone()))?;
        }
        Ok(())
    });
    assert!(
        REOFFER_FIRES.load(Ordering::Relaxed) > 0,
        "the programs never made a second send that fires a waiter"
    );
}

/// The peeks of `prop_bag_multiplicity_preserved` whose second send fired a waiter.
static REOFFER_FIRES: AtomicUsize = AtomicUsize::new(0);

async fn multiplicity_case(program: Vec<BagOp>) -> Result<(), TestCaseError> {
    let rig = Rig::new().await;
    let mut model = BagModel::default();
    for (index, op) in program.iter().enumerate() {
        let outcome = rig
            .run(op.space_op())
            .await
            .map_err(|error| failure(format!("operation {index} fails: {error}")))?;
        let expected = model.apply(op, &agent_fires(&outcome)?)?;
        if let (BagOp::Receive { peek: true, .. }, 2..) = (op, outcome.fires.len()) {
            REOFFER_FIRES.fetch_add(1, Ordering::Relaxed);
        }
        prop_assert_eq!(
            fired(&outcome),
            expected,
            "the fires of operation {}",
            index
        );
        prop_assert_eq!(&outcome.reissue, &None);
        prop_assert_eq!(
            rig.values().await,
            model.values(),
            "the records after {}",
            index
        );
        prop_assert_eq!(
            rig.waiters().await,
            model.waiter_names(),
            "the waiters after {}",
            index
        );
    }
    Ok(())
}

/// F4 `bag_removal_keeps_equal_duplicate`: of several equal records, each receive removes
/// exactly one, and the others stay.
#[test]
fn prop_bag_removal_keeps_equal_duplicate() {
    let strategy = (0i64..4, 2usize..5, vec((10i64..14, 0u64..1_000), 0..4));
    check(pure_config(), strategy, |(value, copies, others)| {
        tokio_runtime().block_on(duplicate_case(value, copies, others))
    });
}

async fn duplicate_case(
    value: i64,
    copies: usize,
    others: Vec<(i64, u64)>,
) -> Result<(), TestCaseError> {
    let rig = Rig::new().await;
    let twin = salted(value, 0, false);
    for _ in 0..copies {
        rig.send(twin.clone()).await;
    }
    for (other, salt) in &others {
        rig.send(salted(*other, *salt, false)).await;
    }
    let count = |values: &[(i64, bool)]| values.iter().filter(|(v, _)| *v == value).count();
    for left in (0..copies).rev() {
        let outcome = rig
            .receive(receiving(&format!("k{left}"), exactly(value)))
            .await;
        prop_assert_eq!(fired_record(&outcome)?, record::wrap_datum(0, &twin.data));
        let values = rig.values().await;
        prop_assert_eq!(count(&values), left, "one equal record leaves");
        prop_assert_eq!(values.len(), left + others.len());
    }
    Ok(())
}

/// F5 `bag_persistent_match_not_removed`: a fire on a persistent record leaves it, and a peek
/// of it sends nothing again.
#[test]
fn prop_bag_persistent_match_not_removed() {
    let strategy = (
        0i64..4,
        vec(proptest::bool::ANY, 1..6),
        vec((10i64..14, 0u64..1_000), 0..4),
    );
    check(pure_config(), strategy, |(value, peeks, others)| {
        tokio_runtime().block_on(persistent_case(value, peeks, others))
    });
}

async fn persistent_case(
    value: i64,
    peeks: Vec<bool>,
    others: Vec<(i64, u64)>,
) -> Result<(), TestCaseError> {
    let rig = Rig::new().await;
    rig.send(salted(value, 0, true)).await;
    for (other, salt) in &others {
        rig.send(salted(*other, *salt, false)).await;
    }
    let before = rig.values().await;
    rig.log().await;
    for (index, peek) in peeks.into_iter().enumerate() {
        let receive = ConsumeOp {
            peek,
            ..receiving(&format!("k{index}"), exactly(value))
        };
        let outcome = rig.receive(receive).await;
        prop_assert!(outcome.fires.len() == 1 && outcome.fires[0].results[0].persistent);
        prop_assert_eq!(
            rig.values().await,
            before.clone(),
            "the persistent record stays"
        );
        prop_assert!(
            produces(&rig.log().await).is_empty(),
            "nothing is sent again"
        );
    }
    Ok(())
}

/// The host differential of the bag over generated programs (cost mapping C5).
/// `bag_peek_restore_is_host_second_send`: each operation and its host program give the same rows
/// and the same charges. The rows include the second send of each peek and its fires. The fires
/// and the stores are equal too.
///
/// Play picks at random (decision 102, rule CR-1). The host program follows the rows of the agent
/// and checks that the plans allow each pick (plan v2 section 5). Each assertion holds for every
/// pick.
///
/// Changed by cost mapping C5: the test compares the rows of the event logs and the charges of the
/// two cost managers.
#[test]
fn prop_bag_charges_equal_host() {
    check(pure_config(), arb_any_program(), |program| {
        let ops: Vec<SpaceOp> = program.iter().map(BagOp::space_op).collect();
        tokio_runtime()
            .block_on(compare_with_host(&ops))
            .map(|_| ())
    });
}

/// A generated waiter that takes one datum and never re-offers it: plain, not persistent.
fn arb_plain_waiters(max: usize) -> BoxedStrategy<Vec<(Pat, Guard)>> {
    vec(
        arb_pat().prop_flat_map(|pat| (Just(pat), arb_guard(pat))),
        1..=max,
    )
    .boxed()
}

/// The receive of the generated waiter `index`.
fn plain_receive(index: usize, (pat, guard): (Pat, Guard)) -> ConsumeOp {
    ConsumeOp {
        guard: guard.par(),
        ..receiving(&format!("w{index}"), pat.pattern())
    }
}

/// Added by decision 102 (plan v2 pins): the names of the waiters among `waiters` that a send of
/// `value` can fire: each waiter whose pattern fits the value and whose guard admits it (decision
/// 37). Play picks one of them at random (rule CR-1).
fn admitting_waiters(waiters: &[(Pat, Guard)], value: i64) -> Vec<String> {
    waiters
        .iter()
        .enumerate()
        .filter(|(_, (pat, guard))| pat.fits(value) && guard.admits(value))
        .map(|(index, _)| format!("w{index}"))
        .collect()
}

/// F12 `waiter_removal_by_record_identity`: a send fires a waiter that binds and admits its
/// datum, and it removes exactly that waiter, by its identity. Every other waiter stays. The send
/// stores its datum only when no waiter takes it. Play picks the waiter at random among the
/// admitting waiters (decision 102, rule CR-1), so each case checks that the fired waiter is one
/// of them. Each assertion holds for every pick, so the property has no miss chance. The test
/// counts the cases with two or more admitting waiters.
///
/// Changed by decision 102 (plan v2 pins): play picks at random. The text before: "a send fires
/// the first admitting waiter in canonical order and removes exactly that waiter, by its
/// identity. Every other waiter stays."
#[test]
fn prop_bag_waiter_removal_by_record_identity() {
    // Added by decision 102 (plan v2 pins).
    let choices = Hits::new();
    check(
        pure_config(),
        (arb_plain_waiters(6), 0i64..4),
        |(waiters, value)| tokio_runtime().block_on(removal_case(waiters, value, &choices)),
    );
    choices.assert_at_least(16, "F12 cases with two or more admitting waiters");
}

async fn removal_case(
    waiters: Vec<(Pat, Guard)>,
    value: i64,
    choices: &Hits,
) -> Result<(), TestCaseError> {
    let rig = Rig::new().await;
    for (index, waiter) in waiters.iter().enumerate() {
        rig.receive(plain_receive(index, *waiter)).await;
    }
    let mut remaining: Vec<String> = (0..waiters.len())
        .map(|index| format!("w{index}"))
        .collect();
    let admitting = admitting_waiters(&waiters, value);
    let outcome = rig.send(salted(value, 1, false)).await;
    let fired_names: Vec<String> = fired(&outcome).into_iter().map(|(name, _)| name).collect();
    match fired_names.as_slice() {
        [] => {
            prop_assert!(
                admitting.is_empty(),
                "the send stores, so no waiter takes {}: {:?}",
                value,
                admitting
            );
            prop_assert_eq!(rig.values().await, vec![(value, false)]);
        }
        [name] => {
            prop_assert!(
                admitting.contains(name),
                "the fired waiter {} takes {}",
                name,
                value
            );
            remaining.retain(|other| other != name);
            prop_assert!(rig.values().await.is_empty());
        }
        more => {
            return Err(failure(format!(
                "a send fires one waiter or stores: {more:?}"
            )))
        }
    }
    remaining.sort();
    prop_assert_eq!(rig.waiters().await, remaining);
    if admitting.len() >= 2 {
        choices.hit();
    }
    Ok(())
}

/// F13 `pattern_equality_removal_can_remove_another_waiter`, the agent side: waiters with equal
/// patterns and guards stay distinct. Each send fires exactly one of the waiters that remain and
/// removes exactly that waiter, never another waiter with the same pattern. After one send for
/// each waiter, no waiter remains. Play picks the waiter of each send at random among the
/// remaining waiters (decision 102, rule CR-1). Each assertion holds for every pick, so the
/// property has no miss chance.
///
/// Changed by decision 102 (plan v2 pins): play picks at random. The text before: "Each send
/// removes exactly the waiter that it fires, in canonical order, never another waiter with the
/// same pattern."
#[test]
fn prop_bag_equal_pattern_waiters_stay_distinct() {
    let strategy = (
        arb_pat(),
        prop_oneof![Just(Guard::Free), Just(Guard::Admit)],
        2usize..5,
    );
    check(pure_config(), strategy, |(pat, guard, count)| {
        tokio_runtime().block_on(equal_pattern_case(pat, guard, count))
    });
}

async fn equal_pattern_case(pat: Pat, guard: Guard, count: usize) -> Result<(), TestCaseError> {
    let rig = Rig::new().await;
    let waiters = vec![(pat, guard); count];
    for (index, waiter) in waiters.iter().enumerate() {
        rig.receive(plain_receive(index, *waiter)).await;
    }
    let value = match pat {
        Pat::Any => 2,
        Pat::Lit(literal) => literal,
    };
    let mut remaining: Vec<String> = (0..count).map(|index| format!("w{index}")).collect();
    remaining.sort();
    for step in 0..count {
        let outcome = rig
            .send(salted(
                value,
                u64::try_from(step).expect("a small step"),
                false,
            ))
            .await;
        let names: Vec<String> = fired(&outcome).into_iter().map(|(name, _)| name).collect();
        let [name] = names.as_slice() else {
            return Err(failure(format!(
                "the send {step} fires one waiter: {names:?}"
            )));
        };
        let index = remaining
            .iter()
            .position(|other| other == name)
            .ok_or_else(|| failure(format!("the fired waiter {name} remains")))?;
        remaining.remove(index);
        prop_assert_eq!(rig.waiters().await, remaining.clone());
    }
    prop_assert!(rig.waiters().await.is_empty());
    Ok(())
}

/// F14 `park_always_adds`: a park always parks its waiter. A park whose bytes equal a parked
/// waiter parks a second, equal waiter, and a park with another random state parks another
/// waiter.
///
/// Changed by the base change to ca-canary: the hot store of ca-canary keeps every issued
/// continuation, a byte-identical one included (commit c9a4c3245). A fire removes one copy
/// (`TxnView::remove_continuation` in `rspace++`).
#[test]
fn prop_bag_park_always_adds() {
    let strategy = arb_pat().prop_flat_map(|pat| (Just(pat), arb_guard(pat), 0u8..3, 0u64..1_000));
    check(pure_config(), strategy, |(pat, guard, kind, salt)| {
        tokio_runtime().block_on(park_case(pat, guard, kind, salt))
    });
}

/// One case of `prop_bag_park_always_adds`.
async fn park_case(pat: Pat, guard: Guard, kind: u8, salt: u64) -> Result<(), TestCaseError> {
    let rig = Rig::new().await;
    let receive = resalted(
        ConsumeOp {
            persistent: kind == 1,
            peek: kind == 2,
            guard: guard.par(),
            ..receiving("k", pat.pattern())
        },
        salt,
    );
    rig.receive(receive.clone()).await;
    rig.receive(receive.clone()).await;
    prop_assert_eq!(
        rig.waiters().await,
        vec!["k".to_string(), "k".to_string()],
        "the equal park parks a second waiter"
    );
    rig.receive(resalted(receive, salt + 1)).await;
    prop_assert_eq!(
        rig.waiters().await,
        vec!["k".to_string(), "k".to_string(), "k".to_string()],
        "another random state parks another waiter"
    );
    Ok(())
}

/// F15 `waiter_visit_order_canonical`: a send fires a waiter that binds and admits it, or it
/// stores its datum when no waiter does (decision 37). Play picks the waiter at random among the
/// admitting waiters (decision 102, rule CR-1). Each case parks the waiters in the natural order
/// and plays the send. Each assertion holds for every pick, so the property has no miss chance.
/// Changed by decision 90 (C6, step D): the property keeps only its play half.
/// `space_disciplines_bag_replay_equal` replays the random picks of play.
///
/// Changed by decision 102 (plan v2 pins): play picks at random, so the claim on the park order
/// is a claim on the replay order. The text before: "a send fires the first waiter in canonical
/// order that binds and admits it, for every park order (decision 37, decision 41)."
#[test]
fn prop_bag_waiter_visit_order_canonical() {
    let strategy = (arb_plain_waiters(6), 0i64..4);
    check(pure_config(), strategy, |(waiters, value)| {
        tokio_runtime().block_on(waiter_order_case(waiters, value))
    });
}

async fn waiter_order_case(waiters: Vec<(Pat, Guard)>, value: i64) -> Result<(), TestCaseError> {
    let admitting = admitting_waiters(&waiters, value);
    let parks = |indices: &[usize]| -> Vec<SpaceOp> {
        indices
            .iter()
            .map(|index| SpaceOp::Consume(plain_receive(*index, waiters[*index])))
            .collect()
    };
    let natural: Vec<usize> = (0..waiters.len()).collect();
    let natural_parks = parks(&natural);
    // Retired by decision 90 (C6, step D): only the replay half read this binding.
    // `space_disciplines_bag_replay_equal` replays the random picks of play.
    let probe = [SpaceOp::Produce(salted(value, 1, false))];
    let played = played_order(&natural_parks, &probe).await?;
    let names: Vec<String> = played
        .outcomes
        .iter()
        .flat_map(fired)
        .map(|(name, _)| name)
        .collect();
    match names.as_slice() {
        [] => {
            prop_assert!(
                admitting.is_empty(),
                "the send stores, so no waiter takes {}: {:?}",
                value,
                admitting
            );
        }
        [name] => {
            prop_assert!(
                admitting.contains(name),
                "the fired waiter {} takes {}",
                name,
                value
            );
        }
        more => {
            return Err(failure(format!(
                "a send fires one waiter or stores: {more:?}"
            )))
        }
    }
    // Retired by decision 90 (C6, step D): the replay half ran through the rigged replay modes.
    // `space_disciplines_bag_replay_equal`,
    // `space_pick_helpers_put_the_named_candidates_first_in_replay` and
    // `space_rigged_replay_equal_hashmap` check the replay of the picks of play.
    Ok(())
}

/// F16 `head_waiter_unique`, the head-only contrast: on a queue, a send meets only the head
/// waiter. A head that refuses blocks, although a later waiter would take the datum. A bag
/// offers the datum to every waiter (`prop_bag_waiter_visit_order_canonical`).
#[test]
fn prop_head_waiter_unique() {
    check(
        pure_config(),
        (arb_plain_waiters(6), 0i64..4),
        |(waiters, value)| tokio_runtime().block_on(head_waiter_case(waiters, value)),
    );
}

async fn head_waiter_case(waiters: Vec<(Pat, Guard)>, value: i64) -> Result<(), TestCaseError> {
    let host = play().await;
    let env = env_over(host.clone(), &budget());
    let config = config_of(SPACE, "hashmap", "queue", SpaceQualifier::Default);
    create(
        &Queue::default(),
        &env,
        creation(SPACE, config, SpaceFactoryUrn::HASHMAP_QUEUE),
    )
    .await;
    for (index, waiter) in waiters.iter().enumerate() {
        run(
            &Queue::default(),
            &env,
            SpaceOp::Consume(plain_receive(index, *waiter)),
        )
        .await
        .map_err(|error| failure(format!("the park fails: {error}")))?;
    }
    let outcome = run(
        &Queue::default(),
        &env,
        SpaceOp::Produce(salted(value, 1, false)),
    )
    .await
    .map_err(|error| failure(format!("the send fails: {error}")))?;
    let names: Vec<String> = fired(&outcome).into_iter().map(|(name, _)| name).collect();
    let (pat, guard) = waiters[0];
    let expected = match pat.fits(value) && guard.admits(value) {
        true => vec!["w0".to_string()],
        false => Vec::new(),
    };
    prop_assert_eq!(names, expected, "only the head waiter can fire");
    prop_assert!(outcome.fires.len() <= 1);
    Ok(())
}
