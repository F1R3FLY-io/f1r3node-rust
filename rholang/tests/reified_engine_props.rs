//! The properties of the engine of the native spaces (P5a, batch ENGINE-FORMAL).
//!
//! Each property states one invariant of `GenericRSpace.tla` (V1 to V8) or one headline of
//! `Match.v` or `GenericRSpace.v`, and checks it over random scripts of space operations. The
//! scripts run the real agents of the engine spine S1 over an in-memory host store, through the
//! shared agent environment of `support/`.
//!
//! The families under test:
//!
//! * `hashmap:queue`: the head driver of S1 (`QueueDiscipline`).
//! * `hashmap:bag`: the scan driver of A.7 (`BagDiscipline` and `disciplines::scan`).
//! * `hashmap:cell`: the head driver with a capacity of one entry on each side
//!   (`CellDiscipline`).
//! * `hashmap:set`: the scan driver with the F5 class key of the set (`SetDiscipline` of the SET
//!   batch), so equal payloads form one class.
//!
//! A script is a list of sends, receives and re-entries. A re-entry runs the oldest re-issue of
//! an earlier operation, so other operations can run while an element is in flight. Each send
//! and each receive has its own random state and its own seal (cost mapping C1.3). So a test can
//! follow every datum by its random state (its token) and every continuation by its body name.
//!
//! The properties use the fixed seed and the case count of the P5 harness (64 cases).

#[path = "support/mod.rs"]
mod support;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::tagged_continuation::TaggedCont;
use models::rhoapi::var::VarInstance;
use models::rhoapi::{
    BindPattern, EEq, EVar, Expr, ListParWithRandom, Par, ParWithRandom, SealRecordProto,
    TaggedContinuation, Var,
};
use models::rust::space_factory_urn::SpaceFactoryUrn;
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::test_runner::TestCaseError;
// Added by decision 102 (plan v2 pins): a setup that retries a park takes a large phlo limit.
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::accounting::CostManager;
use rholang::rust::interpreter::matcher::r#match::Matcher;
use rholang::rust::interpreter::spaces::agent::{
    ConsumeOp, JoinOp, ProduceOp, SpaceEnv, SpaceOp, SpaceOutcome,
};
use rholang::rust::interpreter::spaces::disciplines::bag::BagDiscipline;
use rholang::rust::interpreter::spaces::disciplines::cell::CellDiscipline;
use rholang::rust::interpreter::spaces::disciplines::queue::QueueDiscipline;
use rholang::rust::interpreter::spaces::disciplines::set::SetDiscipline;
use rholang::rust::interpreter::spaces::errors::SpaceError;
use rholang::rust::interpreter::spaces::generic::{Discipline, GenericSpace, OuterStore};
use rholang::rust::interpreter::spaces::namespace::{
    config_channel, gprivate, Durability, NativeSpace, SID_LEN,
};
use rholang::rust::interpreter::spaces::outer::hashmap::HashMapOuter;
use rholang::rust::interpreter::spaces::record;
use rholang::rust::interpreter::spaces::types::qualifier::SpaceQualifier;
use rspace_plus_plus::rspace::hashing::stable_hash_provider;
use rspace_plus_plus::rspace::internal::Datum;
use rspace_plus_plus::rspace::r#match::Match;
use rspace_plus_plus::rspace::rspace_interface::ISpace;
use rspace_plus_plus::rspace::search_charge::GuardSize;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use rspace_plus_plus::rspace::space_store_handle::canonical_data_order;
use rspace_plus_plus::rspace::trace::event::{Event, IOEvent, Produce};
use support::agent::{
    any, budget, config_of, create, creation, data_channel, env_over, exactly, int, key_of,
    logs_anchors_only, named, run, string, ParRSpace,
};
use support::props::{check, pure_config, tokio_runtime};

/// The space of every script.
const SPACE: NativeSpace = NativeSpace {
    sid: [0x5e; SID_LEN],
    durability: Durability::Durable,
};

/// The longest script of a property.
const SCRIPT_STEPS: usize = 8;

/// Added by decision 102 (plan v2 pins): the most tries of a setup that needs a guarded waiter
/// to park. Play picks the record of a receive at random (rule CR-1), so a guarded waiter parks
/// only when its pick is a record that its guard refuses. Each setup of this file parks with
/// probability 1/2 in each try, so all tries fire with probability 2^-128, about 2.9·10^-39.
const PARK_TRIES: usize = 128;

/// Added by decision 102 (plan v2 pins): the phlo limit of a setup that retries a park. A try
/// that fires spends phlo, and the reset of the space does not refund it. So the setup takes a
/// limit that [`PARK_TRIES`] tries cannot spend.
const PARK_PHLO: i64 = 1_000_000_000_000;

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

// ── The test disciplines ────────────────────────────────────────────────────────────────────

/// A family under test.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Family {
    /// The head driver of S1.
    Queue,
    /// The scan driver without classes.
    Bag,
    /// The head driver with a capacity of one entry on each side.
    Cell,
    /// The scan driver with classes.
    Set,
}

// ── The injected matchers ───────────────────────────────────────────────────────────────────

/// The matcher that the host store injects into the space agents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Injected {
    /// The rholang matcher of the host.
    Real,
    /// A matcher that binds no payload.
    Refusing,
    /// The legacy WildcardMatch: every pattern binds every payload (D6).
    Wildcard,
}

/// A matcher that binds no payload, and checks guards and measures sizes as the host does.
struct RefusingMatcher;

impl Match<BindPattern, ListParWithRandom, TaggedContinuation> for RefusingMatcher {
    fn get(&self, _pattern: &BindPattern, _data: &ListParWithRandom) -> Option<ListParWithRandom> {
        None
    }

    fn check_commit(
        &self,
        continuation: &TaggedContinuation,
        matched: &[ListParWithRandom],
    ) -> bool {
        Matcher.check_commit(continuation, matched)
    }

    fn pattern_size(&self, pattern: &BindPattern) -> usize { Matcher.pattern_size(pattern) }

    fn data_size(&self, data: &ListParWithRandom) -> usize { Matcher.data_size(data) }

    fn guard_size(&self, continuation: &TaggedContinuation) -> Option<GuardSize> {
        Matcher.guard_size(continuation)
    }
}

/// The legacy WildcardMatch: every pattern binds every payload as it is, and the guards and the
/// sizes are those of the host matcher.
struct WildcardMatcher;

impl Match<BindPattern, ListParWithRandom, TaggedContinuation> for WildcardMatcher {
    fn get(&self, _pattern: &BindPattern, data: &ListParWithRandom) -> Option<ListParWithRandom> {
        Some(data.clone())
    }

    fn check_commit(
        &self,
        continuation: &TaggedContinuation,
        matched: &[ListParWithRandom],
    ) -> bool {
        Matcher.check_commit(continuation, matched)
    }

    fn pattern_size(&self, pattern: &BindPattern) -> usize { Matcher.pattern_size(pattern) }

    fn data_size(&self, data: &ListParWithRandom) -> usize { Matcher.data_size(data) }

    fn guard_size(&self, continuation: &TaggedContinuation) -> Option<GuardSize> {
        Matcher.guard_size(continuation)
    }
}

/// A play space over a fresh in-memory store with the matcher `injected`.
async fn host_with(injected: Injected) -> ParRSpace {
    let mut stores = InMemoryStoreManager::new();
    let matcher: Arc<Box<dyn Match<BindPattern, ListParWithRandom, TaggedContinuation>>> =
        match injected {
            Injected::Real => Arc::new(Box::new(Matcher)),
            Injected::Refusing => Arc::new(Box::new(RefusingMatcher)),
            Injected::Wildcard => Arc::new(Box::new(WildcardMatcher)),
        };
    ParRSpace::create(
        stores.r_space_stores().await.expect("in-memory stores"),
        matcher,
    )
    .expect("an in-memory space")
}

// ── Scripts ─────────────────────────────────────────────────────────────────────────────────

/// The pattern and the guard of a receive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wanted {
    /// The pattern of the integer 1, with no guard.
    One,
    /// The pattern of the integer 2, with no guard.
    Two,
    /// The pattern of any value, with no guard.
    Any,
    /// The pattern of any value `x`, with the guard `x == 2`.
    AnyTwo,
}

impl Wanted {
    /// The pattern of the receive.
    fn pattern(self) -> BindPattern {
        match self {
            Wanted::One => exactly(1),
            Wanted::Two => exactly(2),
            Wanted::Any | Wanted::AnyTwo => any(),
        }
    }

    /// The where guard of the receive.
    fn guard(self) -> Option<Par> {
        match self {
            Wanted::AnyTwo => Some(bound_equals(2)),
            Wanted::One | Wanted::Two | Wanted::Any => None,
        }
    }
}

/// The guard `x == value` over the first bound variable.
fn bound_equals(value: i64) -> Par {
    let variable = Par {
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
                p1: Some(variable),
                p2: Some(int(value)),
            })),
        }],
        ..Par::default()
    }
}

/// One step of a script.
#[derive(Clone, Copy, Debug)]
enum Step {
    /// A send of the integer `value` (persistent: `!!`).
    Send { value: i64, persistent: bool },
    /// A receive (persistent: `<=`, peek: `<<-`). A receive never both persists and peeks.
    Receive {
        wanted: Wanted,
        persistent: bool,
        peek: bool,
    },
    /// The next round of the oldest re-issued operation, when one is in flight.
    Reenter,
}

/// A random step.
fn step() -> impl Strategy<Value = Step> {
    let wanted = prop_oneof![
        Just(Wanted::One),
        Just(Wanted::Two),
        Just(Wanted::Any),
        Just(Wanted::AnyTwo),
    ];
    prop_oneof![
        3 => (1i64..=2, prop::bool::weighted(0.25))
            .prop_map(|(value, persistent)| Step::Send { value, persistent }),
        3 => (wanted, prop::bool::weighted(0.25), prop::bool::weighted(0.25)).prop_map(
            |(wanted, persistent, peek)| Step::Receive {
                wanted,
                persistent: persistent && !peek,
                peek,
            }
        ),
        1 => Just(Step::Reenter),
    ]
}

/// A random script.
fn script() -> impl Strategy<Value = Vec<Step>> { vec(step(), 1..=SCRIPT_STEPS) }

/// A random receive that neither persists nor peeks.
fn plain_receive() -> impl Strategy<Value = Step> {
    prop_oneof![
        Just(Wanted::One),
        Just(Wanted::Two),
        Just(Wanted::Any),
        Just(Wanted::AnyTwo),
    ]
    .prop_map(|wanted| Step::Receive {
        wanted,
        persistent: false,
        peek: false,
    })
}

/// A random script that starts with one to three plain receives, so that guarded and unguarded
/// waiters often wait together before the first send.
fn waiting_then_script() -> impl Strategy<Value = Vec<Step>> {
    (vec(plain_receive(), 1..=3), script()).prop_map(|(mut waiting, rest)| {
        waiting.extend(rest);
        waiting
    })
}

/// The seal of the operation of step `index`: a seal with its own owner bytes (cost mapping
/// C1.3), so a test can tell the seals of the steps apart.
fn seal_of(index: usize) -> SealRecordProto {
    SealRecordProto {
        owner: vec![u8::try_from(index % 250).expect("a small index") + 1; 32],
        kind: 1,
        origin: None,
    }
}

/// The token of the datum of step `index`: its random state.
fn token(index: usize) -> Vec<u8> {
    Blake2b512Random::create_from_bytes(format!("rrs engine datum {index}").as_bytes()).to_bytes()
}

/// The body name of the receive of step `index`.
fn receiver(index: usize) -> String { format!("k{index}") }

/// The send of step `index` on `channel`. The datum carries the seal of the send, as `eval_send`
/// stores it.
fn send_op(channel: &Par, index: usize, value: i64, persistent: bool) -> ProduceOp {
    ProduceOp {
        space: SPACE,
        key: key_of(channel),
        channel: channel.clone(),
        data: ListParWithRandom {
            pars: vec![int(value)],
            random_state: token(index),
            seal: Some(seal_of(index)),
        },
        persistent,
        params: BTreeMap::new(),
        reissued_ord: None,
    }
}

/// The receive of step `index` on `channel`, with its own stored seal.
fn receive_op(
    channel: &Par,
    index: usize,
    wanted: Wanted,
    persistent: bool,
    peek: bool,
) -> ConsumeOp {
    let body = match named(&receiver(index), None).tagged_cont {
        Some(TaggedCont::ParBody(body)) => body,
        Some(TaggedCont::ScalaBodyRef(_)) | None => ParWithRandom::default(),
    };
    ConsumeOp {
        space: SPACE,
        key: key_of(channel),
        channel: channel.clone(),
        pattern: wanted.pattern(),
        body,
        persistent,
        peek,
        guard: wanted.guard(),
        query: None,
        seal: None,
        stored: Some(seal_of(index)),
        reissued_ord: None,
    }
}

/// What a script knows about a receive: its pattern, its guard and its flags.
#[derive(Clone, Debug)]
struct Receiver {
    pattern: BindPattern,
    continuation: TaggedContinuation,
    peek: bool,
}

/// What a script knows about a datum: its value, its persistence and its seal.
#[derive(Clone, Debug)]
struct Sent {
    value: i64,
    persistent: bool,
    seal: SealRecordProto,
}

// ── Observations ────────────────────────────────────────────────────────────────────────────

/// A stored record, decoded.
#[derive(Clone, Debug)]
struct Rec {
    raw: Datum<ListParWithRandom>,
    token: Vec<u8>,
    value: i64,
    payload: ListParWithRandom,
}

/// A parked waiter, decoded.
#[derive(Clone, Debug)]
struct Wtr {
    name: String,
    pattern: BindPattern,
    continuation: TaggedContinuation,
    persistent: bool,
}

/// The collection in the store.
#[derive(Clone, Debug)]
struct Snapshot {
    records: Vec<Rec>,
    waiters: Vec<Wtr>,
}

impl Snapshot {
    /// The tokens of the stored records, with their multiplicities.
    fn tokens(&self) -> BTreeMap<Vec<u8>, usize> {
        let mut tokens = BTreeMap::new();
        for record in &self.records {
            *tokens.entry(record.token.clone()).or_insert(0) += 1;
        }
        tokens
    }

    /// The stored record with the token `token`.
    fn record(&self, token: &[u8]) -> Option<&Rec> {
        self.records.iter().find(|record| record.token == token)
    }

    /// The parked waiter with the body name `name`.
    fn waiter(&self, name: &str) -> Option<&Wtr> {
        self.waiters.iter().find(|waiter| waiter.name == name)
    }
}

/// One result of a fire, decoded.
#[derive(Clone, Debug)]
struct Bound {
    token: Vec<u8>,
    value: i64,
    persistent: bool,
    matched: ListParWithRandom,
    payload: ListParWithRandom,
}

/// One fire of an outcome, decoded: the body name of its continuation and its results.
#[derive(Clone, Debug)]
struct Fired {
    name: String,
    results: Vec<Bound>,
}

/// One operation of a script and what it did.
struct Observation {
    /// The operation.
    op: SpaceOp,
    /// The collection before the operation.
    before: Snapshot,
    /// The collection after the operation.
    after: Snapshot,
    /// The outcome or the error.
    result: Result<SpaceOutcome, SpaceError>,
    /// The fires of the outcome, decoded.
    fires: Vec<Fired>,
    /// The events of the operation.
    events: Vec<Event>,
    /// The produces on the data channel in the events of the operation, in event order.
    produced: Vec<Produce>,
    /// The tokens of the re-issued produces that are in flight after the operation.
    in_flight: BTreeSet<Vec<u8>>,
    /// The counter values of the collection after the operation.
    counter: Vec<i64>,
}

/// The run of one script.
struct Trace {
    family: Family,
    observations: Vec<Observation>,
    receivers: BTreeMap<String, Receiver>,
    sent: BTreeMap<Vec<u8>, Sent>,
}

/// The integer of a payload of one integer.
fn value_of(payload: &ListParWithRandom) -> i64 {
    match payload.pars.as_slice() {
        [Par { exprs, .. }] => match exprs.as_slice() {
            [Expr {
                expr_instance: Some(ExprInstance::GInt(value)),
            }] => *value,
            _ => panic!("a payload of the scripts holds one integer"),
        },
        _ => panic!("a payload of the scripts holds one integer"),
    }
}

/// The body name of a continuation that `named` made.
fn name_of(continuation: &TaggedContinuation) -> String { support::agent::body_name(continuation) }

/// Reads the collection on the data channel `data`.
async fn snapshot(host: &ParRSpace, data: &Par) -> Snapshot {
    let records = host
        .get_data(data)
        .await
        .into_iter()
        .map(|raw| {
            let unwrapped = record::unwrap_datum(&raw.a).expect("a datum record");
            Rec {
                token: unwrapped.datum.random_state.clone(),
                value: value_of(&unwrapped.datum),
                payload: unwrapped.datum,
                raw,
            }
        })
        .collect();
    let waiters = host
        .get_waiting_continuations(vec![data.clone()])
        .await
        .into_iter()
        .map(|raw| {
            let continuation = record::unwrap_continuation(&raw.continuation)
                .expect("a continuation record")
                .continuation;
            Wtr {
                name: name_of(&continuation),
                pattern: raw.patterns.first().cloned().expect("one bind"),
                persistent: raw.persist,
                continuation,
            }
        })
        .collect();
    Snapshot { records, waiters }
}

/// The counter values on `channel`.
async fn counter_values(host: &ParRSpace, channel: &Par) -> Vec<i64> {
    host.get_data(channel)
        .await
        .iter()
        .map(|datum| record::counter_value(&datum.a).expect("a counter record"))
        .collect()
}

/// The fires of `outcome`, decoded.
fn decode_fires(outcome: &SpaceOutcome) -> Vec<Fired> {
    outcome
        .fires
        .iter()
        .map(|fire| Fired {
            name: name_of(&fire.continuation),
            results: fire
                .results
                .iter()
                .map(|result| {
                    let removed = record::unwrap_datum(&result.removed_datum)
                        .expect("a fired record")
                        .datum;
                    Bound {
                        token: removed.random_state.clone(),
                        value: value_of(&removed),
                        persistent: result.persistent,
                        matched: result.matched_datum.clone(),
                        payload: removed,
                    }
                })
                .collect(),
        })
        .collect()
}

/// The configuration of a run.
#[derive(Clone, Copy, Debug)]
struct Setup {
    family: Family,
    injected: Injected,
}

/// Runs `script` with the agent of `family` over a fresh host store with the matcher
/// `injected`, and observes every operation.
async fn run_script(setup: Setup, script: &[Step]) -> Trace {
    match setup.family {
        Family::Queue => run_with::<QueueDiscipline>(setup, script).await,
        Family::Bag => run_with::<BagDiscipline>(setup, script).await,
        Family::Cell => run_with::<CellDiscipline>(setup, script).await,
        Family::Set => run_with::<SetDiscipline>(setup, script).await,
    }
}

/// The SpaceOp of `step` at the index `index`, or the next re-issue for a re-entry.
fn op_of(
    step: Step,
    index: usize,
    channel: &Par,
    pending: &mut VecDeque<SpaceOp>,
    receivers: &mut BTreeMap<String, Receiver>,
    sent: &mut BTreeMap<Vec<u8>, Sent>,
) -> Option<SpaceOp> {
    match step {
        Step::Send { value, persistent } => {
            sent.insert(token(index), Sent {
                value,
                persistent,
                seal: seal_of(index),
            });
            Some(SpaceOp::Produce(send_op(channel, index, value, persistent)))
        }
        Step::Receive {
            wanted,
            persistent,
            peek,
        } => {
            receivers.insert(receiver(index), Receiver {
                pattern: wanted.pattern(),
                continuation: named(&receiver(index), wanted.guard()),
                peek,
            });
            Some(SpaceOp::Consume(receive_op(
                channel, index, wanted, persistent, peek,
            )))
        }
        Step::Reenter => pending.pop_front(),
    }
}

/// [`run_script`] for the discipline `D`.
async fn run_with<D: Discipline>(setup: Setup, script: &[Step]) -> Trace {
    let host = host_with(setup.injected).await;
    let budget = budget();
    let env = env_over(host.clone(), &budget);
    let agent = GenericSpace::<HashMapOuter, D>::default();
    let config = config_of(SPACE, HashMapOuter::NAME, D::NAME, SpaceQualifier::Default);
    create(
        &agent,
        &env,
        creation(SPACE, config, SpaceFactoryUrn::HASHMAP_QUEUE),
    )
    .await;
    host.take_event_log().await;
    let channel = string("rrs-engine");
    let data = data_channel(SPACE, &channel);
    let counter = support::agent::counter_channel(SPACE, &channel);
    let data_hash = stable_hash_provider::hash(&data);
    let mut pending = VecDeque::new();
    let mut receivers = BTreeMap::new();
    let mut sent = BTreeMap::new();
    let mut observations = Vec::with_capacity(script.len());
    for (index, step) in script.iter().enumerate() {
        let Some(op) = op_of(
            *step,
            index,
            &channel,
            &mut pending,
            &mut receivers,
            &mut sent,
        ) else {
            continue;
        };
        let before = snapshot(&host, &data).await;
        let result = run(&agent, &env, op.clone()).await;
        let events = host.take_event_log().await;
        let after = snapshot(&host, &data).await;
        let fires = match &result {
            Ok(outcome) => decode_fires(outcome),
            Err(_) => Vec::new(),
        };
        if let Ok(SpaceOutcome {
            reissue: Some(reissue),
            ..
        }) = &result
        {
            pending.push_back(reissue.op.clone());
        }
        let produced = events
            .iter()
            .filter_map(|event| match event {
                Event::IoEvent(IOEvent::Produce(produce)) if produce.channel_hash == data_hash => {
                    Some(produce.clone())
                }
                _ => None,
            })
            .collect();
        let in_flight = pending
            .iter()
            .filter_map(|op| match op {
                SpaceOp::Produce(produce) => Some(produce.data.random_state.clone()),
                SpaceOp::Consume(_) | SpaceOp::Settle(_) | SpaceOp::Join(_) => None,
            })
            .collect();
        observations.push(Observation {
            op,
            before,
            after,
            result,
            fires,
            events,
            produced,
            in_flight,
            counter: counter_values(&host, &counter).await,
        });
    }
    Trace {
        family: setup.family,
        observations,
        receivers,
        sent,
    }
}

/// Runs `script` for each family of `families` with the real matcher, and checks each trace.
fn for_families(
    families: &[Family],
    script: &[Step],
    property: impl Fn(&Trace) -> Result<(), TestCaseError>,
) -> Result<(), TestCaseError> {
    for &family in families {
        let trace = tokio_runtime().block_on(run_script(
            Setup {
                family,
                injected: Injected::Real,
            },
            script,
        ));
        property(&trace).map_err(|error| TestCaseError::fail(format!("{family:?}: {error}")))?;
    }
    Ok(())
}

// ── The oracle of the matcher ───────────────────────────────────────────────────────────────

/// The spatial match of the host matcher.
fn binds(pattern: &BindPattern, payload: &ListParWithRandom) -> Option<ListParWithRandom> {
    Matcher.get(pattern, payload)
}

/// The guard of the host matcher.
fn admits(continuation: &TaggedContinuation, matched: &ListParWithRandom) -> bool {
    Matcher.check_commit(continuation, std::slice::from_ref(matched))
}

/// True when `waiter` binds `payload` spatially and its guard admits the binding.
fn takes(waiter: &Wtr, payload: &ListParWithRandom) -> bool {
    binds(&waiter.pattern, payload).is_some_and(|matched| admits(&waiter.continuation, &matched))
}

/// The receive of `op`, when it is one.
fn receive_name(op: &SpaceOp) -> Option<String> {
    match op {
        SpaceOp::Consume(ConsumeOp { body, .. }) | SpaceOp::Join(JoinOp { body, .. }) => {
            body.body.as_ref().map(|_| {
                name_of(&TaggedContinuation {
                    tagged_cont: Some(TaggedCont::ParBody(body.clone())),
                    guard: None,
                    seal: None,
                })
            })
        }
        SpaceOp::Produce(_) | SpaceOp::Settle(_) => None,
    }
}

/// The token of the datum of `op`, when it is a produce.
fn produce_token(op: &SpaceOp) -> Option<Vec<u8>> {
    match op {
        SpaceOp::Produce(produce) => Some(produce.data.random_state.clone()),
        SpaceOp::Consume(_) | SpaceOp::Settle(_) | SpaceOp::Join(_) => None,
    }
}

/// True when the fire `fire` of the observation `obs` is the fire of the receive of the
/// operation (a consume-side fire).
fn consume_side(obs: &Observation, fire: &Fired) -> bool {
    receive_name(&obs.op).is_some_and(|name| name == fire.name)
}

/// The receiver of a fire.
fn receiver_of<'t>(trace: &'t Trace, fire: &Fired) -> &'t Receiver {
    trace
        .receivers
        .get(&fire.name)
        .expect("every fired continuation is a receive of the script")
}

/// The tokens that a fire spends: the non-persistent results of a fire whose continuation does
/// not peek.
fn spent_by(trace: &Trace, fire: &Fired) -> Vec<Vec<u8>> {
    match receiver_of(trace, fire).peek {
        true => Vec::new(),
        false => fire
            .results
            .iter()
            .filter(|result| !result.persistent)
            .map(|result| result.token.clone())
            .collect(),
    }
}

/// The values of the fires of an operation whose continuation does not peek.
fn non_peek_values(trace: &Trace, obs: &Observation) -> BTreeSet<i64> {
    obs.fires
        .iter()
        .filter(|fire| !receiver_of(trace, fire).peek)
        .flat_map(|fire| fire.results.iter().map(|result| result.value))
        .collect()
}

// ── F17, F18, F19: Match.v ──────────────────────────────────────────────────────────────────

/// True when `events` hold the parked anchor of a job alone: one consume on the config channel
/// `C(sid)` of the space, with no COMM (rule R6, ruling B9).
fn stores_anchor_alone(events: &[Event]) -> bool {
    let config = stable_hash_provider::hash(&gprivate(config_channel(SPACE)));
    match events {
        [Event::IoEvent(IOEvent::Consume(consume))] => {
            consume.channel_hashes == [config] && !consume.persistent
        }
        _ => false,
    }
}

/// F17 (`space_match_is_injected_match`): the engine matches with the injected matcher of its
/// host store. Under the real matcher every fire binds what the host matcher binds. Under a
/// matcher that binds nothing, no operation fires: a bag or a set stores every send and parks
/// every receive. On `ca-canary`, a queue or a cell declares no own operation, so its staging
/// starts with the anchor (rule R0, decision D11). The anchor binds the config record with the
/// same matcher, so each operation of a queue or a cell fails at its anchor. The job then stores
/// its parked anchor alone (rule R6, ruling B9).
#[test]
fn prop_engine_match_is_the_injected_matcher() {
    check(pure_config(), script(), |script| {
        for family in [Family::Queue, Family::Bag, Family::Cell, Family::Set] {
            let real = tokio_runtime().block_on(run_script(
                Setup {
                    family,
                    injected: Injected::Real,
                },
                &script,
            ));
            for obs in &real.observations {
                for fire in &obs.fires {
                    let receiver = receiver_of(&real, fire);
                    for result in fire.results.iter().take(1) {
                        prop_assert_eq!(
                            binds(&receiver.pattern, &result.payload),
                            Some(result.matched.clone()),
                            "{:?}: a fire binds what the injected matcher binds",
                            family
                        );
                    }
                }
            }
            let refusing = tokio_runtime().block_on(run_script(
                Setup {
                    family,
                    injected: Injected::Refusing,
                },
                &script,
            ));
            for obs in &refusing.observations {
                prop_assert!(
                    obs.fires.is_empty(),
                    "{:?}: a refusing matcher fires nothing",
                    family
                );
                match (family, &obs.result) {
                    // The anchor binds the config record with the injected matcher too, so a
                    // family without a declared own operation fails at its anchor.
                    (Family::Queue | Family::Cell, result) => {
                        prop_assert_eq!(
                            result.as_ref().err(),
                            Some(&SpaceError::Inconsistent(
                                "a config record does not match the anchor pattern"
                            ))
                        );
                        prop_assert!(
                            stores_anchor_alone(&obs.events),
                            "the failed job stores its anchor alone"
                        );
                    }
                    (Family::Bag | Family::Set, Ok(outcome)) => {
                        prop_assert!(outcome.reissue.is_none());
                    }
                    (Family::Bag | Family::Set, Err(error)) => {
                        prop_assert!(false, "{:?}: a scan family fails: {:?}", family, error);
                    }
                }
            }
        }
        Ok(())
    });
}

/// The choices of a send under decision 37 for a scan family.
///
/// Changed by decision 102 (plan v2 pins): play visits the waiters in a random pick order (rule
/// CR-1). So the model follows the choice of the agent. Each fire takes a remaining waiter that
/// binds the datum and admits it, and the model removes that waiter when it does not persist. A
/// stored datum has no such waiter. The coverage counts a send that fires while a waiter binds
/// the datum and refuses it, in a state that no choice reached (`pick_free`, [`has_choice`]).
/// The text before: "each fire takes the first remaining waiter, in canonical order, that binds
/// the datum and admits it, and a stored datum has no such waiter."
fn check_offer_choices(
    obs: &Observation,
    payload: &ListParWithRandom,
    pick_free: bool,
    skipped: &Hits,
) -> Result<(), TestCaseError> {
    let mut remaining: Vec<&Wtr> = obs.before.waiters.iter().collect();
    let token = payload.random_state.clone();
    let mut fired = false;
    for fire in obs
        .fires
        .iter()
        .filter(|fire| fire.results.iter().any(|r| r.token == token))
    {
        let chosen = remaining
            .iter()
            .position(|waiter| waiter.name == fire.name && takes(waiter, payload));
        prop_assert!(
            chosen.is_some(),
            "a send fires a remaining waiter that binds and admits the datum"
        );
        let chosen = chosen.expect("checked above");
        if !remaining[chosen].persistent {
            remaining.remove(chosen);
        }
        fired = true;
    }
    let refusal = obs
        .before
        .waiters
        .iter()
        .any(|waiter| binds(&waiter.pattern, payload).is_some() && !takes(waiter, payload));
    if let (true, true, true) = (pick_free, fired, refusal) {
        skipped.hit();
    }
    if obs.after.record(&token).is_some() && obs.before.record(&token).is_none() {
        prop_assert!(
            !remaining.iter().any(|waiter| takes(waiter, payload)),
            "a datum is stored only when no waiter admits it"
        );
    }
    Ok(())
}

/// The choice of a receive under decision 37 for a scan family.
///
/// Changed by decision 102 (plan v2 pins) and decision 101 (rule CR-13): play visits the records
/// in a random pick order (rule CR-1). The receive takes its pick, a record that the pattern
/// binds, and it checks the guard once. A set that does not peek binds the first member of the
/// class of its pick in DR-75 order and checks the guard on it. Every other receive binds its
/// pick. All members of a class hold one payload, so the guard gives one answer for a class. So
/// a fire binds a record that the pattern binds and the guard admits. A receive with a spatial
/// match parks only when the guard refuses a possible pick. The coverage counts a park in a state
/// that no choice reached (`pick_free`, [`has_choice`]), when the guard refuses every record that
/// the pattern binds. The text before: "the first record, in canonical order, that the pattern
/// binds, and one guard check on it."
fn check_receive_choice(
    trace: &Trace,
    obs: &Observation,
    name: &str,
    pick_free: bool,
    refused: &Hits,
) -> Result<(), TestCaseError> {
    let receiver = trace.receivers.get(name).expect("a receive of the script");
    let raw: Vec<_> = obs
        .before
        .records
        .iter()
        .map(|record| record.raw.clone())
        .collect();
    let order = canonical_data_order(&raw);
    let matches: Vec<&Rec> = order
        .iter()
        .map(|&index| &obs.before.records[index])
        .filter(|record| binds(&receiver.pattern, &record.payload).is_some())
        .collect();
    let passes = |record: &Rec| {
        binds(&receiver.pattern, &record.payload)
            .is_some_and(|matched| admits(&receiver.continuation, &matched))
    };
    let own: Vec<&Fired> = obs.fires.iter().filter(|fire| fire.name == name).collect();
    match (matches.is_empty(), own.first()) {
        (true, _) => prop_assert!(own.is_empty(), "a receive with no spatial match parks"),
        (false, None) => {
            prop_assert!(
                matches.iter().any(|record| !passes(record)),
                "a receive with a spatial match parks only on a guard refusal of a possible pick"
            );
            if let (true, true) = (pick_free, matches.iter().all(|record| !passes(record))) {
                refused.hit();
            }
        }
        (false, Some(fire)) => {
            let token = &fire.results[0].token;
            let bound = matches.iter().find(|record| &record.token == token);
            prop_assert!(
                bound.is_some(),
                "a receive binds a record that its pattern binds"
            );
            let bound = bound.expect("checked above");
            prop_assert!(
                passes(bound),
                "a receive fires only when the guard admits its binding"
            );
            if let (Family::Set, false) = (trace.family, receiver.peek) {
                let first = matches
                    .iter()
                    .find(|record| record.value == bound.value)
                    .expect("the bound record is a member of its class");
                prop_assert_eq!(
                    &first.token,
                    &bound.token,
                    "a set binds the first member of the class of its pick in canonical order"
                );
            }
        }
    }
    Ok(())
}

/// Added by decision 102 (plan v2 pins): true when the operation of `obs` can reach two outcomes
/// or more, as the pick order of play decides (rule CR-1), or when the operation fails.
///
/// * A send has a choice when two waiters or more take its datum.
/// * A receive has a choice when its possible picks give two outcomes or more. Each record that
///   the guard admits gives a fire, one for each class for a set that does not peek. A guard
///   refusal of a possible pick gives a park.
/// * A receive that peeks and fires has a choice too when two waiters or more take the record
///   that its restore offers again.
///
/// The operations of a trace before its first choice reach the same states in every run. So a
/// coverage count of those states does not depend on a pick.
fn has_choice(trace: &Trace, obs: &Observation) -> bool {
    let takers = |payload: &ListParWithRandom| {
        obs.before
            .waiters
            .iter()
            .filter(|waiter| takes(waiter, payload))
            .count()
    };
    match (&obs.result, &obs.op) {
        (Err(_), _) | (Ok(_), SpaceOp::Settle(_) | SpaceOp::Join(_)) => true,
        (Ok(_), SpaceOp::Produce(produce)) => takers(&produce.data) >= 2,
        (Ok(_), SpaceOp::Consume(_)) => {
            let name = receive_name(&obs.op).expect("a receive");
            let receiver = trace.receivers.get(&name).expect("a receive of the script");
            let by_class = trace.family == Family::Set && !receiver.peek;
            let mut admitted = BTreeSet::new();
            let mut refusal = false;
            for record in &obs.before.records {
                if let Some(matched) = binds(&receiver.pattern, &record.payload) {
                    match (admits(&receiver.continuation, &matched), by_class) {
                        (true, true) => {
                            admitted.insert(record.value.to_be_bytes().to_vec());
                        }
                        (true, false) => {
                            admitted.insert(record.token.clone());
                        }
                        (false, _) => refusal = true,
                    }
                }
            }
            let restored = match receiver.peek {
                true => obs
                    .fires
                    .iter()
                    .filter(|fire| fire.name == name)
                    .flat_map(|fire| fire.results.iter())
                    .any(|bound| !bound.persistent && takers(&bound.payload) >= 2),
                false => false,
            };
            admitted.len() + usize::from(refusal) >= 2 || restored
        }
    }
}

/// F18 (`guard_once_greedy_like_head`): a scan family chooses as the host rule of decision 37: a
/// receive checks the guard once, and a send fires a waiter that binds and admits its datum. The
/// cell checks its one head, as the head driver does.
///
/// Changed by decision 102 (plan v2 pins) and decision 101 (rule CR-13): play picks a record and
/// a waiter at random (rule CR-1). So the model follows the choice of the agent
/// ([`check_offer_choices`], [`check_receive_choice`]):
///
/// * A receive takes a record that its pattern binds and checks the guard once. A set that does
///   not peek binds the first member of the class of its pick in DR-75 order. A receive with a
///   spatial match parks only when the guard refuses a possible pick.
/// * A send fires a remaining waiter that binds and admits its datum. It stores the datum only
///   when no waiter admits it.
///
/// The coverage counts only states that no choice reached ([`has_choice`]). With the fixed seed
/// of the harness, those states are the same in every run, so the coverage assertions have no
/// miss probability. The property has no other probabilistic assertion. The text before: "a
/// scan family chooses as the host rule of decision 37 over the canonical order: a receive takes
/// the first spatial match and checks the guard once, and a send fires the first waiter that
/// binds and admits its datum."
#[test]
fn prop_engine_guard_checked_once_as_the_host_checks_it() {
    let skipped = Hits::new();
    let refused = Hits::new();
    check(pure_config(), waiting_then_script(), |script| {
        for_families(
            &[Family::Bag, Family::Set, Family::Cell],
            &script,
            |trace| {
                // Added by decision 102 (plan v2 pins): true while no earlier operation of the
                // trace had a choice.
                let mut pick_free = true;
                for obs in &trace.observations {
                    let unchecked = obs.result.is_err()
                        || (obs.before.records.len() > 1 && trace.family == Family::Cell);
                    match (unchecked, &obs.op) {
                        (true, _) => {}
                        (false, SpaceOp::Produce(produce)) if produce.reissued_ord.is_none() => {
                            let payload = produce.data.clone();
                            check_offer_choices(obs, &payload, pick_free, &skipped)?;
                        }
                        (false, SpaceOp::Consume(_)) => {
                            let name = receive_name(&obs.op).expect("a receive");
                            check_receive_choice(trace, obs, &name, pick_free, &refused)?;
                        }
                        (false, SpaceOp::Produce(_) | SpaceOp::Settle(_) | SpaceOp::Join(_)) => {}
                    }
                    pick_free = pick_free && !has_choice(trace, obs);
                }
                Ok(())
            },
        )
    });
    skipped.assert_at_least(
        4,
        "a send fires an admitting waiter while a waiter binds the datum and refuses it",
    );
    refused.assert_at_least(
        1,
        "a receive parks because the guard refuses every record that its pattern binds",
    );
}

/// F19 (`wildcard_matcher_degenerate`): under the legacy WildcardMatch a receive for one value
/// receives another value, and under the real matcher it parks.
#[test]
fn prop_engine_wildcard_matcher_breaks_pattern_enforcement() {
    let strategy = (1i64..=2, prop_oneof![
        Just(Family::Queue),
        Just(Family::Bag),
        Just(Family::Cell),
        Just(Family::Set)
    ]);
    check(pure_config(), strategy, |(sent, family)| {
        let wanted = match sent {
            1 => Wanted::Two,
            _ => Wanted::One,
        };
        let script = [
            Step::Send {
                value: sent,
                persistent: false,
            },
            Step::Receive {
                wanted,
                persistent: false,
                peek: false,
            },
        ];
        let wildcard = tokio_runtime().block_on(run_script(
            Setup {
                family,
                injected: Injected::Wildcard,
            },
            &script,
        ));
        let fires = &wildcard.observations[1].fires;
        prop_assert_eq!(fires.len(), 1, "the wildcard receive fires");
        prop_assert_eq!(
            fires[0].results[0].value,
            sent,
            "a pattern for one value receives another"
        );
        prop_assert!(binds(&wanted.pattern(), &fires[0].results[0].payload).is_none());
        let real = tokio_runtime().block_on(run_script(
            Setup {
                family,
                injected: Injected::Real,
            },
            &script,
        ));
        prop_assert!(
            real.observations[1].fires.is_empty(),
            "the real matcher parks"
        );
        prop_assert_eq!(real.observations[1].after.waiters.len(), 1);
        Ok(())
    });
}

// ── F20, F21, F22, Rule E, decision 43: GenericRSpace.v ─────────────────────────────────────

/// F20 (`consume_fires_only_matching`): every consume-side fire dispatches one stored record
/// that the pattern binds and the guard admits, and every member of a class group was stored.
#[test]
fn prop_engine_consume_fires_only_matching() {
    check(pure_config(), script(), |script| {
        for_families(
            &[Family::Queue, Family::Bag, Family::Cell, Family::Set],
            &script,
            |trace| {
                for obs in &trace.observations {
                    for fire in obs.fires.iter().filter(|fire| consume_side(obs, fire)) {
                        let receiver = receiver_of(trace, fire);
                        prop_assert_eq!(
                            fire.results.len(),
                            1,
                            "a group fire dispatches one result"
                        );
                        let result = &fire.results[0];
                        prop_assert!(
                            obs.before.record(&result.token).is_some(),
                            "a stored record"
                        );
                        let matched = binds(&receiver.pattern, &result.payload);
                        prop_assert_eq!(matched.as_ref(), Some(&result.matched));
                        prop_assert!(admits(&receiver.continuation, &result.matched));
                    }
                }
                Ok(())
            },
        )
    });
}

/// F21 (`produce_fires_only_matching`): every produce-side fire binds a stored waiter that
/// binds the datum and whose guard admits it.
#[test]
fn prop_engine_produce_fires_only_matching() {
    check(pure_config(), script(), |script| {
        for_families(
            &[Family::Queue, Family::Bag, Family::Cell, Family::Set],
            &script,
            |trace| {
                for obs in &trace.observations {
                    for fire in obs.fires.iter().filter(|fire| !consume_side(obs, fire)) {
                        let waiter = obs.before.waiter(&fire.name);
                        prop_assert!(
                            waiter.is_some(),
                            "a produce-side fire fires a parked waiter"
                        );
                        let waiter = waiter.expect("checked above");
                        for result in &fire.results {
                            prop_assert!(
                                takes(waiter, &result.payload),
                                "the waiter admits the datum"
                            );
                            let matched = binds(&waiter.pattern, &result.payload);
                            prop_assert_eq!(matched.as_ref(), Some(&result.matched));
                        }
                    }
                }
                Ok(())
            },
        )
    });
}

/// True when a parked waiter without a guard binds a stored record: the pending match that V1
/// excludes for a bag, a set and a cell.
fn guard_free_pending(snapshot: &Snapshot) -> bool {
    snapshot
        .waiters
        .iter()
        .filter(|waiter| waiter.continuation.guard.is_none())
        .any(|waiter| {
            snapshot
                .records
                .iter()
                .any(|record| binds(&waiter.pattern, &record.payload).is_some())
        })
}

/// F22 (`unordered_no_pending_match`) and V1 (`NoPendingMatch`): after every operation of a
/// bag, a set or a cell, no parked waiter without a guard binds a stored record.
#[test]
fn prop_engine_no_guard_free_pending_match() {
    let together = Hits::new();
    check(pure_config(), script(), |script| {
        for_families(
            &[Family::Bag, Family::Set, Family::Cell],
            &script,
            |trace| {
                for obs in &trace.observations {
                    if !obs.after.records.is_empty()
                        && obs
                            .after
                            .waiters
                            .iter()
                            .any(|w| w.continuation.guard.is_none())
                    {
                        together.hit();
                    }
                    prop_assert!(
                        !guard_free_pending(&obs.after),
                        "a waiter without a guard has no pending match"
                    );
                }
                Ok(())
            },
        )
    });
    together.assert_at_least(
        32,
        "a waiter without a guard and a record are stored together",
    );
}

/// The facts of one consume-side peek fire of a non-persistent record: the record is stored
/// again with its identity and its own seal, or the re-offer gives it to one waiter.
fn check_peek_restore(
    trace: &Trace,
    obs: &Observation,
    fire: &Fired,
    restored_hits: &Hits,
) -> Result<(), TestCaseError> {
    let result = &fire.results[0];
    if result.persistent {
        prop_assert!(
            obs.after.record(&result.token).is_some(),
            "a persistent record stays"
        );
        return Ok(());
    }
    let before = obs.before.record(&result.token).expect("a stored record");
    let delivered = obs
        .fires
        .iter()
        .filter(|other| !consume_side(obs, other))
        .any(|other| {
            !receiver_of(trace, other).peek && other.results.iter().any(|r| r.token == result.token)
        });
    match obs.after.record(&result.token) {
        Some(after) => {
            prop_assert!(
                !delivered,
                "a re-sent record is stored or delivered, not both"
            );
            prop_assert_eq!(&after.raw.a, &before.raw.a, "the same record bytes");
            prop_assert_eq!(&after.raw.source, &before.raw.source, "the same identity");
            prop_assert!(!after.raw.persist, "the second send is not persistent");
            restored_hits.hit();
            prop_assert!(
                obs.produced
                    .iter()
                    .any(|produce| produce.hash == before.raw.source.hash),
                "the re-store produces the record again"
            );
            let own = trace.sent.get(&result.token).map(|sent| sent.seal.clone());
            prop_assert_eq!(&after.payload.seal, &own, "its own seal");
            if trace.family != Family::Queue {
                prop_assert!(
                    !obs.after
                        .waiters
                        .iter()
                        .any(|waiter| takes(waiter, &after.payload)),
                    "the second send stores the record only when no waiter admits it"
                );
            }
        }
        None => prop_assert!(
            delivered || obs.in_flight.contains(&result.token),
            "a peeked record is stored again, delivered by its second send, or in flight"
        ),
    }
    Ok(())
}

/// Rule E (`peek_restore_equals_host_reproduce`): a consume-side peek of a non-persistent record
/// is followed by the host's second send of that record: the same bytes and identity, not
/// persistent, with the record's own seal, offered to the waiters before it is stored. A
/// peek bumps the counter of an ordered collection once, for its operation only.
///
/// On `ca-canary`, an operation of a cell that fails after its bump commits the bump (rule R6,
/// ruling B9). So the property compares the counter with the counter after the previous
/// operation.
#[test]
fn prop_engine_peek_restore_equals_host_reproduce() {
    let restored = Hits::new();
    check(pure_config(), script(), |script| {
        for_families(
            &[Family::Queue, Family::Bag, Family::Cell, Family::Set],
            &script,
            |trace| {
                let mut last_counter = Vec::new();
                for obs in &trace.observations {
                    let peek = matches!(&obs.op, SpaceOp::Consume(consume) if consume.peek);
                    for fire in obs.fires.iter().filter(|fire| consume_side(obs, fire)) {
                        if peek {
                            check_peek_restore(trace, obs, fire, &restored)?;
                        }
                    }
                    if peek
                        && obs.result.is_ok()
                        && matches!(trace.family, Family::Queue | Family::Cell)
                    {
                        let previous = last_counter.first().copied().unwrap_or(0);
                        prop_assert_eq!(
                            obs.counter.first().copied(),
                            Some(previous + 1),
                            "a peek and its re-store bump the counter once"
                        );
                    }
                    last_counter = obs.counter.clone();
                }
                Ok(())
            },
        )
    });
    restored.assert_at_least(12, "a peek stores its record again");
}

/// Decision 43 (`scan_reissue_identity_stable`): a collection without a counter re-issues an
/// element with no carried order, and every round of the element stages the record and the
/// identity of its first round. A re-issued order other than 0 is `Inconsistent`.
///
/// On `ca-canary`, the order check fails after CHECK-READY with nothing staged. So the job stores
/// the row of its declared own operation, the record of the send, and then it fails (rule R6,
/// ruling B9).
#[test]
fn prop_engine_scan_reissue_keeps_identity() {
    let strategy = (1i64..=2, 1usize..=3, prop_oneof![
        Just(Family::Bag),
        Just(Family::Set)
    ]);
    check(pure_config(), strategy, |(value, waiters, family)| {
        // A persistent send meets a persistent waiter: a divergent pair, then re-entries.
        let mut script = vec![Step::Receive {
            wanted: Wanted::Any,
            persistent: true,
            peek: false,
        }];
        for _ in 0..waiters {
            script.push(Step::Receive {
                wanted: Wanted::Any,
                persistent: false,
                peek: true,
            });
        }
        script.push(Step::Send {
            value,
            persistent: true,
        });
        script.extend([Step::Reenter, Step::Reenter]);
        let trace = tokio_runtime().block_on(run_script(
            Setup {
                family,
                injected: Injected::Real,
            },
            &script,
        ));
        let rounds: Vec<&Observation> = trace
            .observations
            .iter()
            .filter(|obs| matches!(&obs.op, SpaceOp::Produce(_)))
            .collect();
        prop_assert!(rounds.len() >= 2, "the divergent pair re-issues the send");
        let first = &rounds[0].produced;
        prop_assert!(!first.is_empty());
        for round in &rounds {
            let SpaceOp::Produce(produce) = &round.op else {
                unreachable!("filtered above")
            };
            prop_assert_eq!(produce.reissued_ord, None, "a re-issue carries no order");
            prop_assert_eq!(
                &round.produced[0],
                &first[0],
                "every round has one identity"
            );
            if let Ok(SpaceOutcome {
                reissue: Some(reissue),
                ..
            }) = &round.result
            {
                prop_assert!(
                    matches!(&reissue.op, SpaceOp::Produce(op) if op.reissued_ord.is_none())
                );
            }
        }
        // A re-issued order other than 0 is Inconsistent in a collection without a counter.
        let rejected = tokio_runtime().block_on(async {
            let host = host_with(Injected::Real).await;
            let budget = budget();
            let env = env_over(host.clone(), &budget);
            let channel = string("rrs-engine");
            let outcome = match family {
                Family::Bag => {
                    reissued_order_rejected::<BagDiscipline>(&host, &env, &channel, value).await
                }
                _ => reissued_order_rejected::<SetDiscipline>(&host, &env, &channel, value).await,
            };
            (outcome, host.take_event_log().await)
        });
        prop_assert_eq!(
            rejected.0,
            Err(SpaceError::Inconsistent(
                "a re-issued order of a collection without a counter is not 0"
            ))
        );
        let channel = string("rrs-engine");
        let declared = Produce::create(
            &data_channel(SPACE, &channel),
            &record::wrap_datum(0, &send_op(&channel, 0, value, true).data),
            true,
        );
        prop_assert!(
            matches!(
                rejected.1.as_slice(),
                [Event::IoEvent(IOEvent::Produce(produce))] if *produce == declared
            ),
            "a rejected re-issue stores its declared first row alone"
        );
        Ok(())
    });
}

/// Creates a space of `D` and runs a send with the re-issued order 3, which a collection without
/// a counter never gives.
async fn reissued_order_rejected<D: Discipline>(
    host: &ParRSpace,
    env: &SpaceEnv,
    channel: &Par,
    value: i64,
) -> Result<SpaceOutcome, SpaceError> {
    let agent = GenericSpace::<HashMapOuter, D>::default();
    let config = config_of(SPACE, HashMapOuter::NAME, D::NAME, SpaceQualifier::Default);
    create(
        &agent,
        env,
        creation(SPACE, config, SpaceFactoryUrn::HASHMAP_QUEUE),
    )
    .await;
    host.take_event_log().await;
    let op = ProduceOp {
        reissued_ord: Some(3),
        ..send_op(channel, 0, value, true)
    };
    run(&agent, env, SpaceOp::Produce(op)).await
}

// ── V2 to V8: GenericRSpace.tla ─────────────────────────────────────────────────────────────

/// V2 (`PatternEnforcement`): every fire binds a value that its pattern binds and that its
/// guard admits, on both sides.
#[test]
fn prop_engine_fires_enforce_patterns() {
    check(pure_config(), script(), |script| {
        for_families(
            &[Family::Queue, Family::Bag, Family::Cell, Family::Set],
            &script,
            |trace| {
                for obs in &trace.observations {
                    for fire in &obs.fires {
                        let receiver = receiver_of(trace, fire);
                        for result in fire.results.iter().take(1) {
                            let matched = binds(&receiver.pattern, &result.payload);
                            prop_assert!(matched.is_some(), "the pattern binds the value");
                            prop_assert!(admits(&receiver.continuation, &result.matched));
                        }
                    }
                }
                Ok(())
            },
        )
    });
}

/// The fate of each datum after an operation: stored, spent, or in flight.
fn check_fates(
    trace: &Trace,
    obs: &Observation,
    spent: &BTreeSet<Vec<u8>>,
) -> Result<(), TestCaseError> {
    let stored = obs.after.tokens();
    for (token, count) in &stored {
        prop_assert_eq!(*count, 1, "a record is never stored twice");
        prop_assert!(!spent.contains(token), "a spent datum is never stored");
        prop_assert!(
            !obs.in_flight.contains(token),
            "a stored datum is not in flight"
        );
    }
    let mut live: BTreeSet<Vec<u8>> = obs.before.tokens().into_keys().collect();
    live.extend(produce_token(&obs.op));
    let retired = match trace.family {
        Family::Set => non_peek_values(trace, obs),
        Family::Queue | Family::Bag | Family::Cell => BTreeSet::new(),
    };
    for token in live {
        let kept = stored.contains_key(&token) || obs.in_flight.contains(&token);
        let gone = spent.contains(&token);
        let class_retired = trace
            .sent
            .get(&token)
            .is_some_and(|sent| !sent.persistent && retired.contains(&sent.value));
        prop_assert!(
            kept || gone || class_retired,
            "a datum is stored, spent, retired with its class, or in flight"
        );
        prop_assert!(!(kept && gone), "a datum is never both kept and spent");
    }
    Ok(())
}

/// True when a COMM of `events` consumes the datum with the source `source`.
fn fires_on(events: &[Event], source: &Produce) -> bool {
    events.iter().any(|event| match event {
        Event::Comm(comm) => comm
            .produces
            .iter()
            .any(|produce| produce.hash == source.hash),
        Event::IoEvent(_) => false,
    })
}

/// Checks a failed operation (rule R6, ruling B9). The operation commits the operations that it
/// staged before its failure, a fire included. So it stores no record and parks no waiter, and a
/// record leaves the store only through a COMM of the operation. Returns the tokens of the
/// records that the operation spent.
fn check_failed_operation(obs: &Observation) -> Result<Vec<Vec<u8>>, TestCaseError> {
    let held = obs.before.tokens();
    prop_assert!(
        obs.after
            .tokens()
            .iter()
            .all(|(token, count)| held.get(token).is_some_and(|before| count <= before)),
        "a failed operation stores no record"
    );
    prop_assert!(
        obs.after
            .waiters
            .iter()
            .all(|waiter| obs.before.waiter(&waiter.name).is_some()),
        "a failed operation parks no waiter"
    );
    let mut spent = Vec::new();
    for record in &obs.before.records {
        if obs.after.record(&record.token).is_none() {
            prop_assert!(
                !record.raw.persist && fires_on(&obs.events, &record.raw.source),
                "a failed operation spends a record only by a fire that it committed"
            );
            spent.push(record.token.clone());
        }
    }
    Ok(spent)
}

/// V3 (`Conservation`): after every operation each datum is stored, spent by a fire that does
/// not peek, retired with its class (set), or in flight, and never two of them. A persistent
/// datum is never spent.
///
/// Changed by ruling B9 (rule R6 of the replay design): a failed operation commits the fires
/// that it staged before its failure. So a failed operation can spend a record
/// ([`check_failed_operation`]), and the datum of a failed send leaves with the failure.
#[test]
fn prop_engine_conserves_records() {
    let flying = Hits::new();
    check(pure_config(), script(), |script| {
        for_families(
            &[Family::Queue, Family::Bag, Family::Cell, Family::Set],
            &script,
            |trace| {
                let mut spent = BTreeSet::new();
                for obs in &trace.observations {
                    if !obs.in_flight.is_empty() {
                        flying.hit();
                    }
                    if obs.result.is_err() {
                        spent.extend(check_failed_operation(obs)?);
                        continue;
                    }
                    for fire in &obs.fires {
                        for token in spent_by(trace, fire) {
                            prop_assert!(
                                trace.sent.get(&token).is_some_and(|sent| !sent.persistent),
                                "only a datum that is not persistent is spent"
                            );
                            spent.insert(token);
                        }
                    }
                    if trace.family == Family::Set {
                        let values = non_peek_values(trace, obs);
                        for record in &obs.before.records {
                            if !record.raw.persist
                                && values.contains(&record.value)
                                && obs.after.record(&record.token).is_none()
                            {
                                spent.insert(record.token.clone());
                            }
                        }
                    }
                    check_fates(trace, obs, &spent)?;
                }
                Ok(())
            },
        )
    });
    flying.assert_at_least(2, "a datum is in flight between two rounds");
}

/// V4 (`NoDoubleSpend`): a datum that is not persistent is spent by at most one fire.
#[test]
fn prop_engine_spends_each_record_once() {
    check(pure_config(), script(), |script| {
        for_families(
            &[Family::Queue, Family::Bag, Family::Cell, Family::Set],
            &script,
            |trace| {
                let mut spent = BTreeSet::new();
                for obs in &trace.observations {
                    for fire in &obs.fires {
                        for token in spent_by(trace, fire) {
                            prop_assert!(spent.insert(token), "a datum is spent at most once");
                        }
                    }
                }
                Ok(())
            },
        )
    });
}

/// V5 (`AtomicReservation`): the stored records that a fire binds were stored before the
/// operation, or they are its incoming datum, and a fire that does not peek leaves none of its
/// non-persistent records stored.
#[test]
fn prop_engine_fire_removes_present_records_atomically() {
    check(pure_config(), script(), |script| {
        for_families(
            &[Family::Queue, Family::Bag, Family::Cell, Family::Set],
            &script,
            |trace| {
                for obs in &trace.observations {
                    let incoming = produce_token(&obs.op);
                    for fire in &obs.fires {
                        for result in &fire.results {
                            let present = obs.before.record(&result.token).is_some()
                                || incoming.as_ref() == Some(&result.token);
                            prop_assert!(present, "a fire binds a present record");
                        }
                        for token in spent_by(trace, fire) {
                            prop_assert!(
                                obs.after.record(&token).is_none(),
                                "a spent record is absent after its fire"
                            );
                        }
                    }
                }
                Ok(())
            },
        )
    });
}

/// V6 (`SetClassRetired`): after a fire of class v that does not peek, no non-persistent record
/// of value v remains in the set.
#[test]
fn prop_engine_set_class_retired() {
    let classes = Hits::new();
    check(pure_config(), script(), |script| {
        for_families(&[Family::Set], &script, |trace| {
            for obs in &trace.observations {
                for value in non_peek_values(trace, obs) {
                    let members = obs
                        .before
                        .records
                        .iter()
                        .filter(|record| record.value == value && !record.raw.persist)
                        .count();
                    if members >= 2 {
                        classes.hit();
                    }
                    prop_assert!(
                        !obs.after
                            .records
                            .iter()
                            .any(|record| record.value == value && !record.raw.persist),
                        "the class of a fire that does not peek leaves the set"
                    );
                }
            }
            Ok(())
        })
    });
    classes.assert_at_least(3, "a class of two or more members leaves at once");
}

/// True when `events` hold the anchor of a job and the bump of the counter of the collection of
/// `channel`, and nothing else: the take of the counter record, its COMM and the put of the next
/// record (rule R6, ruling B9).
fn logs_anchor_and_bump(events: &[Event], channel: &Par) -> bool {
    let counter = stable_hash_provider::hash(&support::agent::counter_channel(SPACE, channel));
    match events {
        [anchor @ .., Event::IoEvent(IOEvent::Consume(take)), Event::Comm(comm), Event::IoEvent(IOEvent::Produce(put))] => {
            logs_anchors_only(anchor, SPACE, 1)
                && take.channel_hashes == [counter.clone()]
                && comm.consume == *take
                && put.channel_hash == counter
        }
        _ => false,
    }
}

/// True when `events` hold the anchor of a job, the bump of the counter of the collection of
/// `channel`, and then at most one fire on the data channel of the collection: the trigger of the
/// operation and its COMM (rule R6, ruling B9).
fn logs_anchor_bump_and_fire(events: &[Event], channel: &Par) -> bool {
    let data = stable_hash_provider::hash(&data_channel(SPACE, channel));
    let on_data = |event: &Event| match event {
        Event::IoEvent(IOEvent::Produce(produce)) => produce.channel_hash == data,
        Event::IoEvent(IOEvent::Consume(consume)) => consume.channel_hashes == [data.clone()],
        Event::Comm(comm) => comm.consume.channel_hashes == [data.clone()],
    };
    match events.split_at_checked(5) {
        Some((staged, fire)) => {
            let comms = fire
                .iter()
                .filter(|event| matches!(event, Event::Comm(_)))
                .count();
            logs_anchor_and_bump(staged, channel)
                && fire.iter().all(on_data)
                && match comms {
                    0 => fire.is_empty(),
                    1 => true,
                    _ => false,
                }
        }
        None => false,
    }
}

/// V7 (`CellCapacity`): a cell holds at most one record and one waiter, and an operation that
/// fails with `CellOccupied` stores no record and parks no waiter. Decision 92 commits the anchor
/// of a failed operation. On `ca-canary`, a cell checks its capacity after the bump of its
/// counter, so the failed operation also commits that bump (rule R6, ruling B9). So the counter
/// moves by one. When the element of the operation stays in flight after a fire, the check runs
/// after that fire, and the failed operation commits the fire too.
#[test]
fn prop_engine_cell_capacity() {
    let aborts = Hits::new();
    check(pure_config(), script(), |script| {
        for_families(&[Family::Cell], &script, |trace| {
            let mut counter = Vec::new();
            for obs in &trace.observations {
                prop_assert!(obs.after.records.len() <= 1);
                prop_assert!(obs.after.waiters.len() <= 1);
                if let Err(error) = &obs.result {
                    aborts.hit();
                    prop_assert_eq!(error, &SpaceError::CellOccupied);
                    prop_assert!(
                        logs_anchor_bump_and_fire(&obs.events, &string("rrs-engine")),
                        "an abort logs its anchor, the bump of its counter and at most one fire"
                    );
                    check_failed_operation(obs)?;
                    let bumped = counter.first().copied().unwrap_or(0) + 1;
                    prop_assert_eq!(
                        obs.counter.as_slice(),
                        &[bumped],
                        "an abort bumps the counter once"
                    );
                }
                counter = obs.counter.clone();
            }
            Ok(())
        })
    });
    aborts.assert_at_least(32, "a store or a park on a full cell aborts");
}

/// V8 (`PeekRestoresRecord`): every stored record carries the seal of its own datum (cost
/// mapping C1.3). A bag, a set or a cell stores a record only when no parked waiter binds it and
/// admits it.
#[test]
fn prop_engine_peek_restores_record() {
    check(pure_config(), script(), |script| {
        for_families(
            &[Family::Queue, Family::Bag, Family::Cell, Family::Set],
            &script,
            |trace| {
                for obs in &trace.observations {
                    if obs.result.is_err() {
                        continue;
                    }
                    for record in &obs.after.records {
                        let own = trace.sent.get(&record.token).map(|sent| sent.seal.clone());
                        prop_assert_eq!(
                            &record.payload.seal,
                            &own,
                            "a record carries the seal of its own datum"
                        );
                    }
                    if trace.family == Family::Queue {
                        continue;
                    }
                    let peeked: BTreeSet<Vec<u8>> = obs
                        .fires
                        .iter()
                        .filter(|fire| consume_side(obs, fire) && receiver_of(trace, fire).peek)
                        .flat_map(|fire| fire.results.iter())
                        .filter(|result| !result.persistent)
                        .map(|result| result.token.clone())
                        .collect();
                    let fresh: Vec<&Rec> = obs
                        .after
                        .records
                        .iter()
                        .filter(|record| {
                            obs.before.record(&record.token).is_none()
                                || peeked.contains(&record.token)
                        })
                        .collect();
                    for record in fresh {
                        prop_assert!(
                            !obs.after
                                .waiters
                                .iter()
                                .any(|waiter| takes(waiter, &record.payload)),
                            "a record is stored only when no parked waiter admits it"
                        );
                    }
                }
                Ok(())
            },
        )
    });
}

// ── A deterministic case: the growth of the staged list ────────────────────────────────────

/// A set with seventy stored members of one class, seventy records of another class, and a
/// guarded waiter that refused a record of the other class. A send of the class fires the waiter
/// and retires the seventy members, so the operation stages more than the head-only room of the
/// staged list. The operation commits, and only the records of the other class remain.
///
/// Changed by decision 102 (plan v2 pins): play picks the record of a receive at random (rule
/// CR-1), so no record comes first for the guarded waiter. The waiter parks only when its pick
/// is a record of the other class. That occurs with probability 70/140 = 1/2 in each try. The
/// setup goes back to a checkpoint after each try that fires, and it tries again, up to
/// [`PARK_TRIES`] times. All tries fire with probability 2^-128, about 2.9·10^-39. The send of
/// the class has one waiter, so the rest of the test makes no random choice. The text before:
/// "A set with seventy stored members of one class, one record of another class first in the
/// canonical order, and a guarded waiter that refused that record. [...] The operation commits,
/// and only the record of the other class remains."
#[test]
fn engine_set_retirement_grows_the_staged_list() {
    const MEMBERS: usize = 70;
    // Added by decision 102 (plan v2 pins): the records of the other class. A try of the guarded
    // waiter parks with probability OTHERS / (MEMBERS + OTHERS) = 1/2.
    const OTHERS: usize = 70;
    let runtime = tokio_runtime();
    let build = || async {
        let host = host_with(Injected::Real).await;
        let budget = CostManager::new(Cost::create(PARK_PHLO, "rrs engine set retirement"));
        let env = env_over(host.clone(), &budget);
        let agent = GenericSpace::<HashMapOuter, SetDiscipline>::default();
        let config = config_of(
            SPACE,
            HashMapOuter::NAME,
            SetDiscipline::NAME,
            SpaceQualifier::Default,
        );
        create(
            &agent,
            &env,
            creation(SPACE, config, SpaceFactoryUrn::HASHMAP_QUEUE),
        )
        .await;
        let channel = string("rrs-engine");
        let data = data_channel(SPACE, &channel);
        for index in 0..MEMBERS {
            run(
                &agent,
                &env,
                SpaceOp::Produce(send_op(&channel, index, 1, false)),
            )
            .await
            .expect("a member stores");
        }
        for index in MEMBERS..MEMBERS + OTHERS {
            run(
                &agent,
                &env,
                SpaceOp::Produce(send_op(&channel, index, 2, false)),
            )
            .await
            .expect("a record of the other class stores");
        }
        // The guarded waiter: its guard `x == 1` refuses a pick of value 2, so it parks
        // (decision 37). A pick of value 1 fires it. Then the space goes back to the checkpoint,
        // and the waiter tries again.
        let start = host
            .create_checkpoint()
            .await
            .expect("a checkpoint before the guarded waiter")
            .root;
        let guarded = ConsumeOp {
            guard: Some(bound_equals(1)),
            ..receive_op(&channel, MEMBERS + OTHERS, Wanted::Any, false, false)
        };
        let mut parked = false;
        for _ in 0..PARK_TRIES {
            let outcome = run(&agent, &env, SpaceOp::Consume(guarded.clone()))
                .await
                .expect("the guarded waiter runs");
            match outcome.fires.is_empty() {
                true => {
                    parked = true;
                    break;
                }
                false => host
                    .reset(&start)
                    .await
                    .expect("the space goes back to the checkpoint"),
            }
        }
        assert!(parked, "the guarded waiter parks within {PARK_TRIES} tries");
        assert_eq!(
            host.get_waiting_continuations(vec![data.clone()])
                .await
                .len(),
            1
        );
        host.take_event_log().await;
        (host, budget, agent, channel, data, MEMBERS + OTHERS + 1)
    };
    let (host, budget, agent, channel, data, next) = runtime.block_on(build());
    let outcome = runtime
        .block_on(run(
            &agent,
            &env_over(host.clone(), &budget),
            SpaceOp::Produce(send_op(&channel, next, 1, false)),
        ))
        .expect("the send fires and retires the class");
    assert_eq!(outcome.fires.len(), 1, "the send fires the guarded waiter");
    let log = runtime.block_on(host.take_event_log());
    let comms = log
        .iter()
        .filter(|event| matches!(event, Event::Comm(_)))
        .count();
    assert_eq!(
        comms,
        MEMBERS + 1,
        "one fire and one K_retire for each member"
    );
    let left = runtime.block_on(snapshot(&host, &data));
    assert_eq!(
        left.records.len(),
        OTHERS,
        "only the records of value 2 remain"
    );
    assert!(left.records.iter().all(|record| record.value == 2));
}

// ── A deterministic case: the second send fires a guarded waiter (Rule E) ───────────────────

/// Builds a collection of `D` with a record of value 1 first in the canonical order and a record
/// of value 2 after it, and a parked waiter of any value with the guard `x == 2`. The waiter
/// parks on a guard refusal of the record of value 1 (decision 37). A peek of the record of
/// value 2 removes it, and its second send then fires the guarded waiter, as the host's
/// `produce_peeks` does (decision 45, C.11).
///
/// Changed by decision 102 (plan v2 pins): play picks the record of a receive at random (rule
/// CR-1). So the guarded waiter parks only when its pick is the record of value 1, with
/// probability 1/2 in each try. The setup goes back to a checkpoint after each try that fires,
/// and it tries again, up to [`PARK_TRIES`] times. All tries fire with probability 2^-128, about
/// 2.9·10^-39. The peek binds only the record of value 2, and its second send meets only the
/// guarded waiter, so the rest of the witness makes no random choice. The text before: "The
/// first spatial match of the waiter is the record of value 1, which its guard refuses, so it
/// parks (decision 37)."
async fn reoffer_witness<D: Discipline>() -> (Vec<Fired>, Snapshot) {
    let host = host_with(Injected::Real).await;
    let budget = CostManager::new(Cost::create(PARK_PHLO, "rrs engine peek restore"));
    let env = env_over(host.clone(), &budget);
    let agent = GenericSpace::<HashMapOuter, D>::default();
    let config = config_of(SPACE, HashMapOuter::NAME, D::NAME, SpaceQualifier::Default);
    create(
        &agent,
        &env,
        creation(SPACE, config, SpaceFactoryUrn::HASHMAP_QUEUE),
    )
    .await;
    let channel = string("rrs-engine");
    let data = data_channel(SPACE, &channel);
    run(
        &agent,
        &env,
        SpaceOp::Produce(send_op(&channel, 0, 2, false)),
    )
    .await
    .expect("the record of value 2 stores");
    let mut index = 1;
    loop {
        run(
            &agent,
            &env,
            SpaceOp::Produce(send_op(&channel, index, 1, false)),
        )
        .await
        .expect("a record of value 1 stores");
        let stored = host.get_data(&data).await;
        let order = canonical_data_order(&stored);
        let first = record::unwrap_datum(&stored[order[0]].a)
            .expect("a record")
            .datum;
        if value_of(&first) == 1 {
            break;
        }
        run(
            &agent,
            &env,
            SpaceOp::Consume(receive_op(&channel, index, Wanted::One, false, false)),
        )
        .await
        .expect("the record of value 1 leaves");
        index += 1;
        assert!(index < 1_000, "a record of value 1 comes first in time");
    }
    let start = host
        .create_checkpoint()
        .await
        .expect("a checkpoint before the guarded waiter")
        .root;
    let mut parked = false;
    for _ in 0..PARK_TRIES {
        let outcome = run(
            &agent,
            &env,
            SpaceOp::Consume(receive_op(
                &channel,
                index + 1,
                Wanted::AnyTwo,
                false,
                false,
            )),
        )
        .await
        .expect("the guarded waiter runs");
        match outcome.fires.is_empty() {
            true => {
                parked = true;
                break;
            }
            false => host
                .reset(&start)
                .await
                .expect("the space goes back to the checkpoint"),
        }
    }
    assert!(parked, "the guarded waiter parks within {PARK_TRIES} tries");
    assert_eq!(
        host.get_waiting_continuations(vec![data.clone()])
            .await
            .len(),
        1
    );
    let outcome = run(
        &agent,
        &env,
        SpaceOp::Consume(receive_op(&channel, index + 2, Wanted::Two, false, true)),
    )
    .await
    .expect("the peek fires");
    (decode_fires(&outcome), snapshot(&host, &data).await)
}

/// Rule E with the re-offer of A.7: on a bag and on a set, the peek fires with the record of
/// value 2, and the second send of that record fires the guarded waiter. So the record leaves
/// the collection with the waiter, and the record of value 1 stays.
///
/// Changed by decision 102 (plan v2 pins): play picks the record of a receive at random (rule
/// CR-1). So [`reoffer_witness`] parks the guarded waiter with up to [`PARK_TRIES`] tries from a
/// checkpoint. The test fails to park on the bag or on the set with probability 2·2^-128 =
/// 2^-127, about 5.9·10^-39. The claim of the test does not change.
#[test]
fn engine_peek_restore_reoffers_to_a_guarded_waiter() {
    let runtime = tokio_runtime();
    for (fires, after) in [
        runtime.block_on(reoffer_witness::<BagDiscipline>()),
        runtime.block_on(reoffer_witness::<SetDiscipline>()),
    ] {
        assert_eq!(
            fires.len(),
            2,
            "the peek fire and the fire of its second send"
        );
        assert!(fires[0].name != fires[1].name);
        assert!(fires.iter().all(|fire| fire.results[0].value == 2));
        assert!(after.waiters.is_empty(), "the guarded waiter fired");
        assert_eq!(after.records.len(), 1);
        assert_eq!(after.records[0].value, 1, "the record of value 1 stays");
    }
}

// ── Negative controls of the oracles ────────────────────────────────────────────────────────

/// The oracle of V1 detects a pending match: a queue blocks at its head, so a parked waiter for
/// 2 without a guard waits behind the head record 1 while the record 2 is queued (decision 11).
/// A bag never reaches that state on the same script.
#[test]
fn engine_oracle_detects_a_pending_match_behind_a_queue_head() {
    let script = [
        Step::Send {
            value: 1,
            persistent: false,
        },
        Step::Receive {
            wanted: Wanted::Two,
            persistent: false,
            peek: false,
        },
        Step::Send {
            value: 2,
            persistent: false,
        },
    ];
    let runtime = tokio_runtime();
    let queue = runtime.block_on(run_script(
        Setup {
            family: Family::Queue,
            injected: Injected::Real,
        },
        &script,
    ));
    let last = &queue.observations.last().expect("three operations").after;
    assert!(
        guard_free_pending(last),
        "the oracle sees the match behind the head"
    );
    let bag = runtime.block_on(run_script(
        Setup {
            family: Family::Bag,
            injected: Injected::Real,
        },
        &script,
    ));
    assert!(bag
        .observations
        .iter()
        .all(|obs| !guard_free_pending(&obs.after)));
}

/// The oracles of V3 and of F18 detect a broken run: a record that disappears without a fire,
/// and a fire of a waiter that is not a remaining waiter that admits the datum.
///
/// Changed by decision 102 (plan v2 pins): the oracle of F18 follows the choice of the agent
/// (rule CR-1). The renamed fire names the waiter of any value, which the first send spent. So
/// it is not a remaining waiter, and the oracle rejects it. Each send of the script has one
/// waiter that admits its datum, so the run makes no random choice. The text before: "a fire of
/// a waiter that is not the first admitting waiter in canonical order."
#[test]
fn engine_oracles_detect_a_lost_record_and_a_wrong_choice() {
    let script = [
        Step::Receive {
            wanted: Wanted::Any,
            persistent: false,
            peek: false,
        },
        Step::Receive {
            wanted: Wanted::One,
            persistent: false,
            peek: false,
        },
        Step::Send {
            value: 2,
            persistent: false,
        },
        Step::Send {
            value: 1,
            persistent: false,
        },
    ];
    let trace = tokio_runtime().block_on(run_script(
        Setup {
            family: Family::Bag,
            injected: Injected::Real,
        },
        &script,
    ));
    // The first send fires the waiter of any value, and the second send fires the waiter of 1.
    let first = &trace.observations[2];
    assert_eq!(first.fires.len(), 1);
    assert!(check_fates(&trace, first, &BTreeSet::new()).is_err());
    let mut spent = BTreeSet::new();
    spent.extend(spent_by(&trace, &first.fires[0]));
    assert!(check_fates(&trace, first, &spent).is_ok());
    // A stored record that disappears with no fire breaks conservation.
    let store = Observation {
        op: SpaceOp::Produce(send_op(&string("rrs-engine"), 9, 1, false)),
        before: Snapshot {
            records: trace.observations[3].before.records.clone(),
            waiters: Vec::new(),
        },
        after: Snapshot {
            records: Vec::new(),
            waiters: Vec::new(),
        },
        result: Ok(SpaceOutcome::default()),
        fires: Vec::new(),
        events: Vec::new(),
        produced: Vec::new(),
        in_flight: BTreeSet::new(),
        counter: Vec::new(),
    };
    assert!(check_fates(&trace, &store, &spent).is_err());
    // A fire that names another waiter breaks the choice of decision 37.
    let second = &trace.observations[3];
    let SpaceOp::Produce(produce) = &second.op else {
        panic!("the fourth operation is a send")
    };
    let skipped = Hits::new();
    assert!(check_offer_choices(second, &produce.data, false, &skipped).is_ok());
    let mut wrong = second.fires.clone();
    wrong[0].name = receiver(0);
    let renamed = Observation {
        op: second.op.clone(),
        before: second.before.clone(),
        after: second.after.clone(),
        result: Ok(SpaceOutcome::default()),
        fires: wrong,
        events: Vec::new(),
        produced: Vec::new(),
        in_flight: BTreeSet::new(),
        counter: Vec::new(),
    };
    assert!(check_offer_choices(&renamed, &produce.data, false, &skipped).is_err());
}
