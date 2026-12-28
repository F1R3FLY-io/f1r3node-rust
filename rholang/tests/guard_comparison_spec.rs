#![cfg(feature = "f1r3lang-ddl")]

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use crypto::rust::public_key::PublicKey;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{
    BindPattern, GDeployerId, GUnforgeable, ListParWithRandom, Par, TaggedContinuation,
};
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::accounting::membrane::{Funding, MembraneMeter};
use rholang::rust::interpreter::accounting::rev_stack::seal::SealRecord;
use rholang::rust::interpreter::accounting::rev_stack::{RevAmount, WalletOwner};
use rholang::rust::interpreter::external_services::ExternalServices;
use rholang::rust::interpreter::interpreter::EvaluateResult;
use rholang::rust::interpreter::matcher::r#match::Matcher;
use rholang::rust::interpreter::rho_runtime::{
    create_replay_rho_runtime, create_rho_runtime, RhoRuntime, RhoRuntimeImpl,
};
use rholang::rust::interpreter::rho_type::RhoString;
use rholang::rust::interpreter::system_processes::DeployData;
use rholang::rust::interpreter::test_utils::resources::replay_charged;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::rspace::RSpace;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use rspace_plus_plus::rspace::trace::event::{Event, GuardCharge, IOEvent};
use rspace_plus_plus::rspace::trace::Log;

const ALICE: [u8; 65] = [4; 65];

struct Limit(AtomicU64);

impl Funding for Limit {
    fn gates(&self, _record: &SealRecord) -> bool { true }

    fn limit(&self, wallet: &WalletOwner) -> RevAmount {
        match wallet {
            WalletOwner::Unforgeable(_) => RevAmount::from(self.0.load(Ordering::Relaxed)),
            _ => RevAmount::from_u64(1_000_000_000),
        }
    }
}

fn limit(phlo: u64) -> Arc<Limit> { Arc::new(Limit(AtomicU64::new(phlo))) }

fn phlo() -> Cost { Cost::create(100_000_000, "where end to end".to_string()) }

type Space = RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>;

struct Side {
    runtime: RhoRuntimeImpl,
}

impl Side {
    async fn prepare(&self, seed: u8, meter: Arc<MembraneMeter>) {
        self.runtime
            .set_deploy_data(DeployData {
                timestamp: 1,
                deployer_id: PublicKey::from_bytes(&ALICE),
                deploy_id: vec![seed],
                cosigners: vec![],
                phlo_price: 1,
                phlo_limit: 1_000_000,
            })
            .await;
        self.runtime.set_funding(Some(meter));
    }

    fn work(&self) -> (u64, u64) {
        let work = self.runtime.cost.comm_ledger().take_work();
        let of_seals = work
            .iter()
            .filter(|(surface, _)| {
                surface.as_ref().is_some_and(|surface| {
                    matches!(
                        WalletOwner::from_canonical_bytes(&surface.owner),
                        Some(WalletOwner::Unforgeable(_))
                    )
                })
            })
            .map(|(_, phlo)| phlo)
            .sum();
        (of_seals, work.values().sum())
    }
}

struct Pair {
    play: Side,
    replay: Side,
    checkpoints: bool,
    funds: u64,
}

struct Played {
    errors: Vec<String>,
    charges: Vec<GuardCharge>,
    work: u64,
}

fn charges(log: &Log) -> Vec<GuardCharge> {
    log.iter()
        .flat_map(|event| match event {
            Event::IoEvent(IOEvent::Produce(produce)) => produce.guard_charges.clone(),
            Event::IoEvent(IOEvent::Consume(consume)) => consume.guard_charges.clone(),
            _ => vec![],
        })
        .collect()
}

fn env(extra: &[(&str, Par)]) -> HashMap<String, Par> {
    let id = Par {
        unforgeables: vec![GUnforgeable {
            unf_instance: Some(UnfInstance::GDeployerIdBody(GDeployerId {
                public_key: ALICE.to_vec(),
            })),
        }],
        ..Par::default()
    };
    let mut env = HashMap::from([("rho:system:deployerId".to_string(), id)]);
    for (uri, par) in extra {
        env.insert(uri.to_string(), par.clone());
    }
    env
}

impl Pair {
    async fn new() -> Pair { Pair::recording(true).await }

    async fn recording(recorded: bool) -> Pair {
        let mut kvm = InMemoryStoreManager::new();
        let stores = kvm.r_space_stores().await.unwrap();
        let (space, _) =
            Space::create_with_replay(stores.clone(), Arc::new(Box::new(Matcher))).unwrap();
        let (_, replay) = Space::create_with_replay(stores, Arc::new(Box::new(Matcher))).unwrap();
        let play = create_rho_runtime(
            space,
            Arc::new(HashMap::new()),
            true,
            &mut Vec::new(),
            ExternalServices::noop(),
        )
        .await
        .expect("the play runtime starts");
        let replay = create_replay_rho_runtime(
            replay,
            Arc::new(HashMap::new()),
            true,
            &mut Vec::new(),
            ExternalServices::noop(),
        )
        .await
        .expect("the replay runtime starts");
        play.set_seal_records(recorded);
        replay.set_seal_records(recorded);
        let mut pair = Pair {
            play: Side { runtime: play },
            replay: Side { runtime: replay },
            checkpoints: true,
            funds: 1_000_000,
        };
        let root = pair.play.runtime.create_checkpoint().await.root;
        pair.replay.runtime.reset(&root).await.unwrap();
        pair
    }

    async fn step(&mut self, source: &str, seed: u8, extra: &[(&str, Par)]) -> Played {
        let played = self.attempt(source, seed, extra).await;
        assert!(played.errors.is_empty(), "errors: {:?}", played.errors);
        played
    }

    async fn attempt(&mut self, source: &str, seed: u8, extra: &[(&str, Par)]) -> Played {
        let funds = self.funds;
        self.play
            .prepare(seed, MembraneMeter::play(limit(funds)))
            .await;
        self.play.runtime.cost.charge_storage_left_in_space();
        let result = self
            .play
            .runtime
            .evaluate(
                source,
                phlo(),
                env(extra),
                Blake2b512Random::create_from_bytes(&[seed]),
            )
            .await
            .expect("play runs");
        let shown = |result: &EvaluateResult| {
            result
                .errors
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
        };
        let errors = shown(&result);
        let cost = result.cost.value;
        let log = self.play.runtime.take_event_log().await;
        let (work, booked) = self.play.work();
        let played = Played {
            errors,
            charges: charges(&log),
            work,
        };

        self.replay
            .prepare(seed, MembraneMeter::replay(limit(funds)))
            .await;
        self.replay.runtime.cost.charge_storage_left_in_space();
        let result = replay_charged(
            &mut self.replay.runtime,
            log,
            source,
            phlo(),
            env(extra),
            Blake2b512Random::create_from_bytes(&[seed]),
        )
        .await
        .expect("replay runs");
        assert_eq!(shown(&result), played.errors, "errors on replay");
        self.replay
            .runtime
            .check_replay_data()
            .await
            .expect("replay uses every recorded event");
        let (work_on_replay, booked_on_replay) = self.replay.work();
        assert_eq!(
            work_on_replay, played.work,
            "phlo of the seals on replay, deploy {seed}"
        );
        assert_eq!(
            result.cost.value as u64 + booked_on_replay,
            cost as u64 + booked,
            "phlo in all on replay, deploy {seed}"
        );
        if self.checkpoints {
            let (play, replay) = self.roots().await;
            assert_eq!(play, replay, "post-state root after deploy {seed}");
        }
        played
    }

    async fn roots(&mut self) -> (Blake2b256Hash, Blake2b256Hash) {
        (
            self.play.runtime.create_checkpoint().await.root,
            self.replay.runtime.create_checkpoint().await.root,
        )
    }

    async fn fired(&self) -> usize {
        self.play
            .runtime
            .get_data(&RhoString::create_par(FIRED.to_string()))
            .await
            .len()
    }
}

fn hex(bytes: &[u8]) -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() }

const FIRED: &str = "guard-fired";
const INSTALL_SEED: u8 = 1;

struct Tried {
    fired: usize,
    charges: Vec<(i64, bool)>,
    errors: Vec<String>,
}

async fn tried(sort: &str, carrier: &str, value: &str, guard: &str) -> Tried {
    let theory = format!(
        r#"Theory K() {{ Types {{ noadmit {sort} = {carrier}; E; }} Exports {{ E; }}
           Terms {{ C . x:{sort} |- "c(" x ")" : E; }} }}"#
    );
    let mut pair = Pair::new().await;
    pair.checkpoints = true;
    let install = format!(
        r#"new install(`rho:f1r3lang:theory:install`), ack in {{
             install!("K", "{}".hexToBytes(), *ack)
           }}"#,
        hex(theory.as_bytes())
    );
    pair.step(&install, INSTALL_SEED, &[]).await;
    let source = format!(
        "new s : K in {{ for (@K:E`c(${{a:{sort}}})` <- s where {guard}) {{ @\"{FIRED}\"!(true) }} | \
         match {value} {{ v => s!(K:E`c(${{v}})`) }} }}"
    );
    let played = pair.attempt(&source, 2, &[]).await;
    Tried {
        fired: pair.fired().await,
        charges: played
            .charges
            .iter()
            .map(|charge| (charge.phlo, charge.starved))
            .collect(),
        errors: played.errors,
    }
}

const COMPARATORS: [(&str, [bool; 3]); 6] = [
    ("<", [true, false, false]),
    ("<=", [true, true, false]),
    (">", [false, false, true]),
    (">=", [false, true, true]),
    ("==", [false, true, false]),
    ("!=", [true, false, true]),
];

async fn ordered(sort: &str, carrier: &str, low: &str, high: &str) -> Vec<i64> {
    let mut charges = Vec::new();
    for (comparator, expected) in COMPARATORS {
        for ((bound, other), holds) in [(low, high), (low, low), (high, low)]
            .into_iter()
            .zip(expected)
        {
            let guard = format!("a {comparator} {other}");
            let tried = tried(sort, carrier, bound, &guard).await;
            let case = format!("{sort}: {bound} {comparator} {other}");
            assert!(tried.errors.is_empty(), "{case}: {:?}", tried.errors);
            assert_eq!(tried.fired, usize::from(holds), "{case}");
            assert_eq!(tried.charges.len(), 1, "{case}: {:?}", tried.charges);
            assert!(!tried.charges[0].1, "{case}: not starved");
            let negated = self::tried(sort, carrier, bound, &format!("not ({guard})")).await;
            assert!(
                negated.errors.is_empty(),
                "{case}, negated: {:?}",
                negated.errors
            );
            assert_eq!(negated.fired, usize::from(!holds), "{case}, negated");
            charges.push(tried.charges[0].0);
        }
    }
    println!("GUARD-COMPARISON {sort}: charges {charges:?}");
    charges
}

const ORDER_INT: i64 = 14;
const EQUALITY_INT: [i64; 6] = [23, 23, 23, 23, 23, 23];
const ORDER_BOOL: i64 = 14;
const EQUALITY_BOOL: [i64; 6] = [23, 23, 23, 23, 23, 23];
const ORDER_STRING: i64 = 16;
const EQUALITY_STRING: [i64; 6] = [29, 29, 29, 29, 29, 29];
const ORDER_INT32: i64 = 14;
const EQUALITY_INT32: [i64; 6] = [26, 26, 26, 26, 26, 26];
const ORDER_UINT8: i64 = 14;
const EQUALITY_UINT8: [i64; 6] = [26, 26, 26, 26, 26, 26];
const ORDER_UINT16: i64 = 14;
const EQUALITY_UINT16: [i64; 6] = [26, 26, 26, 26, 26, 26];
const ORDER_UINT32: i64 = 14;
const EQUALITY_UINT32: [i64; 6] = [26, 26, 26, 26, 26, 26];
const ORDER_UINT64: i64 = 14;
const EQUALITY_UINT64: [i64; 6] = [26, 26, 26, 26, 26, 26];
const ORDER_BIG_INT: i64 = 14;
const EQUALITY_BIG_INT: [i64; 6] = [29, 29, 29, 29, 29, 29];
const ORDER_BIG_RAT: i64 = 14;
const EQUALITY_BIG_RAT: [i64; 6] = [44, 44, 44, 44, 44, 44];
const ORDER_FIXED_POINT: i64 = 14;
const EQUALITY_FIXED_POINT: [i64; 6] = [42, 41, 42, 42, 41, 42];
const ORDER_FLOAT64: i64 = 14;
const EQUALITY_FLOAT64: [i64; 6] = [47, 47, 47, 47, 47, 47];
const ORDER_FLOAT32: i64 = 14;
const EQUALITY_FLOAT32: [i64; 6] = [35, 35, 35, 35, 35, 35];

fn one_charge_for_each_of(charges: &[i64], order: i64, equality: [i64; 6]) {
    assert_eq!(charges.len(), 18);
    assert!(
        charges[..12].iter().all(|charge| *charge == order),
        "{charges:?}"
    );
    assert_eq!(charges[12..], equality, "{charges:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_guard_orders_int() {
    let charges = ordered("Int", "i64", "3", "5").await;
    one_charge_for_each_of(&charges, ORDER_INT, EQUALITY_INT);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_guard_orders_bool() {
    let charges = ordered("Bool", "bool", "false", "true").await;
    one_charge_for_each_of(&charges, ORDER_BOOL, EQUALITY_BOOL);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_guard_orders_string() {
    let charges = ordered("String", "String", "\"ab\"", "\"cd\"").await;
    one_charge_for_each_of(&charges, ORDER_STRING, EQUALITY_STRING);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_guard_orders_int32() {
    let charges = ordered("Int32", "i32", "3i32", "5i32").await;
    one_charge_for_each_of(&charges, ORDER_INT32, EQUALITY_INT32);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_guard_orders_uint8() {
    let charges = ordered("UInt8", "u8", "3u8", "5u8").await;
    one_charge_for_each_of(&charges, ORDER_UINT8, EQUALITY_UINT8);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_guard_orders_uint16() {
    let charges = ordered("UInt16", "u16", "3u16", "5u16").await;
    one_charge_for_each_of(&charges, ORDER_UINT16, EQUALITY_UINT16);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_guard_orders_uint32() {
    let charges = ordered("UInt32", "u32", "3u32", "5u32").await;
    one_charge_for_each_of(&charges, ORDER_UINT32, EQUALITY_UINT32);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_guard_orders_uint64() {
    let charges = ordered("UInt64", "u64", "3u64", "5u64").await;
    one_charge_for_each_of(&charges, ORDER_UINT64, EQUALITY_UINT64);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_guard_orders_big_int() {
    let charges = ordered("BigInt", "BigInt", "3n", "5n").await;
    one_charge_for_each_of(&charges, ORDER_BIG_INT, EQUALITY_BIG_INT);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_guard_orders_big_rat() {
    let charges = ordered("BigRat", "BigRat", "3r", "5r").await;
    one_charge_for_each_of(&charges, ORDER_BIG_RAT, EQUALITY_BIG_RAT);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_guard_orders_fixed_point() {
    let charges = ordered("FixedPoint", "Fixed", "1.25p2", "1.50p2").await;
    one_charge_for_each_of(&charges, ORDER_FIXED_POINT, EQUALITY_FIXED_POINT);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_guard_orders_float64() {
    let charges = ordered("Float64", "f64", "1.5f64", "2.5f64").await;
    one_charge_for_each_of(&charges, ORDER_FLOAT64, EQUALITY_FLOAT64);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_guard_orders_float32() {
    let charges = ordered("Float32", "f32", "1.5f32", "2.5f32").await;
    one_charge_for_each_of(&charges, ORDER_FLOAT32, EQUALITY_FLOAT32);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_scales_of_a_fixed_point_are_not_ordered_and_the_comparison_is_charged() {
    for comparator in ["<", "<=", ">", ">="] {
        for guard in [
            format!("a {comparator} 1.5p1"),
            format!("not (a {comparator} 1.5p1)"),
        ] {
            let tried = tried("FixedPoint", "Fixed", "1.25p2", &guard).await;
            assert!(tried.errors.is_empty(), "{guard}: {:?}", tried.errors);
            assert_eq!(tried.fired, 0, "{guard}");
            assert_eq!(tried.charges, vec![(14, false)], "{guard}");
        }
    }
    let equal = tried("FixedPoint", "Fixed", "1.50p2", "a == 1.5p1").await;
    assert_eq!(equal.fired, 0, "two scales are not equal");
    let not_equal = tried("FixedPoint", "Fixed", "1.50p2", "a != 1.5p1").await;
    assert_eq!(not_equal.fired, 1);
}

async fn two_bound(left: &str, right: &str, guard: &str) -> Tried {
    let mut pair = Pair::new().await;
    let source = format!(
        "new ch in {{ for (@a, @b <- ch where {guard}) {{ @\"{FIRED}\"!(true) }} | ch!({left}, {right}) }}"
    );
    let played = pair.attempt(&source, 2, &[]).await;
    Tried {
        fired: pair.fired().await,
        charges: played
            .charges
            .iter()
            .map(|charge| (charge.phlo, charge.starved))
            .collect(),
        errors: played.errors,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_kinds_are_not_ordered_and_no_comparison_is_charged() {
    let one_kind = two_bound("3", "5", "a < b").await;
    assert_eq!(one_kind.fired, 1);
    assert_eq!(one_kind.charges, vec![(TWO_VARIABLES + 3, false)]);
    for (left, right) in [
        ("3", "5i32"),
        ("3i32", "5"),
        ("3u8", "5u16"),
        ("1.5f64", "2.5f32"),
        ("3n", "5"),
        ("\"ab\"", "5"),
    ] {
        for guard in ["a < b", "not (a < b)"] {
            let tried = two_bound(left, right, guard).await;
            assert!(
                tried.errors.is_empty(),
                "{left}, {right}, {guard}: {:?}",
                tried.errors
            );
            assert_eq!(tried.fired, 0, "{left}, {right}, {guard}");
            assert_eq!(
                tried.charges,
                vec![(TWO_VARIABLES, false)],
                "{left}, {right}, {guard}"
            );
        }
    }
}

const TWO_VARIABLES: i64 = 22;

const NOT_TAKEN: &str = "case-not-taken";

struct Decided {
    taken: usize,
    not_taken: usize,
    errors: Vec<String>,
}

async fn decided(pair: &mut Pair, source: &str) -> Decided {
    let played = pair.attempt(source, 2, &[]).await;
    let count = |name: &str| {
        let channel = RhoString::create_par(name.to_string());
        let runtime = &pair.play.runtime;
        async move { runtime.get_data(&channel).await.len() }
    };
    Decided {
        taken: count(FIRED).await,
        not_taken: count(NOT_TAKEN).await,
        errors: played.errors,
    }
}

async fn in_a_case(value: &str, guard: &str) -> Decided {
    let mut pair = Pair::new().await;
    let source = format!(
        "match {value} {{ a where {guard} => {{ @\"{FIRED}\"!(true) }} _ => {{ @\"{NOT_TAKEN}\"!(true) }} }}"
    );
    decided(&mut pair, &source).await
}

async fn a_case_orders(sort: &str, low: &str, high: &str) {
    for (comparator, expected) in COMPARATORS {
        for ((bound, other), holds) in [(low, high), (low, low), (high, low)]
            .into_iter()
            .zip(expected)
        {
            for (guard, holds) in [
                (format!("a {comparator} {other}"), holds),
                (format!("not (a {comparator} {other})"), !holds),
            ] {
                let case = format!("{sort}: match {bound}, {guard}");
                let decided = in_a_case(bound, &guard).await;
                assert!(decided.errors.is_empty(), "{case}: {:?}", decided.errors);
                assert_eq!(
                    (decided.taken, decided.not_taken),
                    (usize::from(holds), usize::from(!holds)),
                    "{case}"
                );
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_guard_of_a_match_case_orders_the_thirteen_kinds() {
    for (sort, low, high) in [
        ("Int", "3", "5"),
        ("Bool", "false", "true"),
        ("String", "\"ab\"", "\"cd\""),
        ("Int32", "3i32", "5i32"),
        ("UInt8", "3u8", "5u8"),
        ("UInt16", "3u16", "5u16"),
        ("UInt32", "3u32", "5u32"),
        ("UInt64", "3u64", "5u64"),
        ("BigInt", "3n", "5n"),
        ("BigRat", "3r", "5r"),
        ("FixedPoint", "1.25p2", "1.50p2"),
        ("Float64", "1.5f64", "2.5f64"),
        ("Float32", "1.5f32", "2.5f32"),
    ] {
        a_case_orders(sort, low, high).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_guard_of_a_match_case_does_not_order_two_scales_or_two_kinds() {
    for (value, other) in [
        ("1.25p2", "1.5p1"),
        ("3", "5i32"),
        ("3i32", "5"),
        ("3u8", "5u16"),
        ("1.5f64", "2.5f32"),
        ("3n", "5"),
        ("\"ab\"", "5"),
    ] {
        for comparator in ["<", "<=", ">", ">="] {
            for guard in [
                format!("a {comparator} {other}"),
                format!("not (a {comparator} {other})"),
            ] {
                let decided = in_a_case(value, &guard).await;
                assert!(
                    decided.errors.is_empty(),
                    "{value}, {guard}: {:?}",
                    decided.errors
                );
                assert_eq!(
                    (decided.taken, decided.not_taken),
                    (0, 1),
                    "{value}, {guard}"
                );
            }
        }
    }
}

async fn reduced(pair: &mut Pair, expression: &str, seed: u8) -> Option<bool> {
    let channel = format!("reduced-{seed}");
    let played = pair
        .attempt(&format!("@\"{channel}\"!({expression})"), seed, &[])
        .await;
    if !played.errors.is_empty() {
        return None;
    }
    let data = pair
        .play
        .runtime
        .get_data(&RhoString::create_par(channel))
        .await;
    match data
        .first()
        .and_then(|datum| datum.a.pars.first())
        .and_then(|par| par.exprs.first())
        .and_then(|expr| expr.expr_instance.as_ref())
    {
        Some(models::rhoapi::expr::ExprInstance::GBool(holds)) => Some(*holds),
        _ => None,
    }
}

async fn in_a_receive(pair: &mut Pair, left: &str, right: &str, guard: &str, seed: u8) -> bool {
    let before = pair.fired().await;
    let source = format!(
        "new ch in {{ for (@a, @b <- ch where {guard}) {{ @\"{FIRED}\"!(true) }} | ch!({left}, {right}) }}"
    );
    let played = pair.attempt(&source, seed, &[]).await;
    assert!(
        played.errors.is_empty(),
        "{left}, {right}, {guard}: {:?}",
        played.errors
    );
    pair.fired().await == before + 1
}

async fn equality_agrees(pairs: &[(&str, &str)]) -> Vec<(String, bool)> {
    let mut verdicts = Vec::new();
    for (left, right) in pairs {
        let mut pair = Pair::new().await;
        for (seed, (comparator, name)) in
            [("==", "a == b"), ("!=", "a != b")].into_iter().enumerate()
        {
            let seed = 2 + 2 * seed as u8;
            let reducer = reduced(&mut pair, &format!("{left} {comparator} {right}"), seed).await;
            let guard = in_a_receive(&mut pair, left, right, name, seed + 1).await;
            assert_eq!(
                Some(guard),
                reducer,
                "{left} {comparator} {right}: the guard gives {guard}, the reducer {reducer:?}"
            );
            verdicts.push((format!("{left} {comparator} {right}"), guard));
        }
    }
    verdicts
}

const KINDS: [(&str, &str); 15] = [
    ("false", "true"),
    ("-7", "42"),
    (r#""ab""#, r#""b""#),
    ("`rho:a`", "`rho:b`"),
    (r#""00".hexToBytes()"#, r#""ff".hexToBytes()"#),
    ("-7i32", "42i32"),
    ("7u8", "200u8"),
    ("7u16", "60000u16"),
    ("7u32", "4000000000u32"),
    ("7u64", "18000000000000000000u64"),
    ("-18446744073709551616n", "18446744073709551616n"),
    ("1r / 3r", "1r / 2r"),
    ("-1.5p1", "1.6p1"),
    ("-1.5f64", "1.6f64"),
    ("-1.5f32", "1.6f32"),
];

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn equality_in_a_guard_gives_the_reducers_verdict_for_each_of_the_fifteen_kinds() {
    for (low, high) in KINDS {
        let verdicts = equality_agrees(&[(low, low), (low, high), (high, low)]).await;
        let holds: Vec<bool> = verdicts.iter().map(|(_, holds)| *holds).collect();
        assert_eq!(
            holds,
            vec![true, false, false, true, false, true],
            "{low}, {high}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn equality_in_a_guard_gives_the_reducers_verdict_for_two_scales_two_kinds_signed_zero_and_not_a_number(
) {
    let cases = [
        ("1.5p1", "1.50p2", false),
        ("1.5p1", "1.5p1", true),
        ("42", "42i32", false),
        ("7u8", "7u16", false),
        ("7n", "7", false),
        ("1.5f64", "1.5f32", false),
        ("-0.0f64", "0.0f64", false),
        ("0.0f64", "0.0f64", true),
        ("-0.0f32", "0.0f32", false),
        ("[1, 2]", "[1, 2]", true),
        ("[1.5p1]", "[1.50p2]", false),
    ];
    for (left, right, equal) in cases {
        let verdicts = equality_agrees(&[(left, right)]).await;
        assert_eq!(verdicts[0].1, equal, "{}", verdicts[0].0);
        assert_eq!(verdicts[1].1, !equal, "{}", verdicts[1].0);
    }
}

const SAME: [(&str, &str); 55] = [
    ("1n + 2n", "3n"),
    ("1n - 1n", "0n"),
    ("127n + 1n", "128n"),
    ("255n + 1n", "256n"),
    ("0n - 128n", "-128n"),
    ("-128n - 1n", "-129n"),
    ("0n - 1n", "-1n"),
    ("18446744073709551616n - 18446744073709551615n", "1n"),
    ("18446744073709551616n - 18446744073709551617n", "-1n"),
    ("4294967296n * 4294967296n", "18446744073709551616n"),
    ("-4294967296n * 4294967296n", "-18446744073709551616n"),
    ("18446744073709551616n / 4294967296n", "4294967296n"),
    ("300n % 256n", "44n"),
    ("-(5n)", "-5n"),
    ("7.toBigInt()", "7n"),
    ("(-129).toBigInt()", "-129n"),
    ("0.toBigInt()", "0n"),
    ("7n.toBigInt()", "7n"),
    ("6r / 3r", "2r"),
    ("2r / 2r", "1r"),
    ("0r / 5r", "0r"),
    ("1r - 1r", "0r"),
    ("1r / 3r + 2r / 3r", "1r"),
    ("2r / 4r", "1r / 2r"),
    ("1r / -3r", "-1r / 3r"),
    ("-1r / -3r", "1r / 3r"),
    ("(1r / 3r) * 3r", "1r"),
    ("(1r / 6r) + (1r / 3r)", "1r / 2r"),
    ("3r / 6r", "2r / 4r"),
    ("1.5p1 + 1.5p1", "3.0p1"),
    ("1.50p2 - 1.50p2", "0.00p2"),
    ("1.5p1 * 2.0p1", "3.0p1"),
    ("1.25p2 * 2.00p2", "2.50p2"),
    ("-(1.5p1)", "-1.5p1"),
    ("0.0p1 - 1.5p1", "-1.5p1"),
    ("12.8p1 - 0.1p1", "12.7p1"),
    ("3.0p1 / 2.0p1", "1.5p1"),
    ("1.0p1 / 3.0p1", "0.3p1"),
    ("-1.0p1 / 3.0p1", "-0.3p1"),
    ("7.5p1 % 2.0p1", "1.5p1"),
    ("7 + 1", "8"),
    ("7i32 + 1i32", "8i32"),
    ("255u8 - 1u8", "254u8"),
    ("65535u16 - 1u16", "65534u16"),
    ("7u32 + 1u32", "8u32"),
    ("7u64 + 1u64", "8u64"),
    ("1.5f64 + 1.5f64", "3.0f64"),
    ("1.5f32 + 1.5f32", "3.0f32"),
    ("0.0f64 - 0.0f64", "0.0f64"),
    ("0.0f64 * -1.0f64", "-0.0f64"),
    (r#""ab".toUtf8Bytes()"#, r#""6162".hexToBytes()"#),
    (r#""00FF".hexToBytes()"#, r#""00ff".hexToBytes()"#),
    (r#""00ff".hexToBytes().bytesToHex()"#, r#""00ff""#),
    (r#""ab".toUtf8Bytes().decodeUtf8()"#, r#""ab""#),
    ("true and true", "true"),
];

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_value_made_at_run_time_is_equal_in_a_guard_to_the_same_value_written() {
    for chunk in SAME.chunks(11) {
        for (verdict, holds) in equality_agrees(chunk).await {
            assert_eq!(holds, verdict.contains("=="), "{verdict}");
        }
    }
}

struct Today {
    fired: bool,
    charges: Vec<(i64, bool)>,
}

async fn today(sort: &str, carrier: &str, value: &str, guard: &str) -> Today {
    let tried = tried(sort, carrier, value, guard).await;
    assert!(tried.errors.is_empty(), "{guard}: {:?}", tried.errors);
    Today {
        fired: tried.fired == 1,
        charges: tried.charges,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn arithmetic_in_a_guard_on_a_typed_channel_is_done_on_the_kind_of_the_hole() {
    for (sort, carrier, value, guard, charge) in [
        ("Int", "i64", "3", "a + 1 > 3", 17),
        ("Int", "i64", "3", "a - 1 < 3", 17),
        ("Int32", "i32", "3i32", "a + 1i32 > 3i32", 17),
        ("Int32", "i32", "3i32", "a * 2i32 > 3i32", 23),
        ("Int32", "i32", "3i32", "a + 1i32 == 4i32", 29),
        ("BigInt", "BigInt", "3n", "a + 1n > 3n", 17),
        ("BigInt", "BigInt", "3n", "a * 2n > 3n", 23),
        ("Float64", "f64", "1.5f64", "a + 1.0f64 > 2.0f64", 17),
        ("Float64", "f64", "1.5f64", "a / 2.0f64 < 1.0f64", 23),
    ] {
        let done = today(sort, carrier, value, guard).await;
        assert!(done.fired, "{sort}, {guard}");
        assert_eq!(done.charges, vec![(charge, false)], "{sort}, {guard}");
    }
}

struct Operated {
    fired: bool,
    charge: i64,
}

async fn operated(pair: &mut Pair, send: &str, guard: &str, seed: u8) -> Operated {
    let before = pair.fired().await;
    let source = format!(
        "new ch in {{ for (@a, @b, @r <- ch where {guard}) {{ @\"{FIRED}\"!(true) }} | ch!({send}) }}"
    );
    let played = pair.attempt(&source, seed, &[]).await;
    assert!(
        played.errors.is_empty(),
        "{send}, {guard}: {:?}",
        played.errors
    );
    assert_eq!(
        played.charges.len(),
        1,
        "{send}, {guard}: {:?}",
        played.charges
    );
    assert!(!played.charges[0].starved, "{send}, {guard}");
    Operated {
        fired: pair.fired().await == before + 1,
        charge: played.charges[0].phlo,
    }
}

const OPERATORS: [&str; 5] = ["+", "-", "*", "/", "%"];

const NUMERIC: [(&str, &str, &str, [i64; 5]); 11] = [
    ("Int", "7", "2", [48, 48, 54, 54, 54]),
    ("Int32", "7i32", "2i32", [51, 51, 57, 57, 57]),
    ("UInt8", "7u8", "2u8", [51, 51, 57, 57, 57]),
    ("UInt16", "7u16", "2u16", [51, 51, 57, 57, 57]),
    ("UInt32", "7u32", "2u32", [51, 51, 57, 57, 57]),
    ("UInt64", "7u64", "2u64", [51, 51, 57, 57, 57]),
    ("BigInt", "7n", "2n", [54, 54, 60, 60, 60]),
    ("BigRat", "7r", "2r", [71, 71, 75, 75, 66]),
    ("FixedPoint", "7.00p2", "2.00p2", [69, 69, 75, 75, 72]),
    ("Float64", "7.0f64", "2.0f64", [72, 72, 78, 78, 22]),
    ("Float32", "7.0f32", "2.0f32", [60, 60, 66, 66, 22]),
];

fn defined(kind: &str, operator: &str) -> bool { !(operator == "%" && kind.starts_with("Float")) }

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_guard_does_arithmetic_on_every_numeric_kind_and_gives_what_the_reducer_gives() {
    let mut moved = Vec::new();
    for (kind, left, right, charges) in NUMERIC {
        let mut pair = Pair::new().await;
        let mut seed = 1u8;
        let mut found = [0i64; 5];
        for (index, operator) in OPERATORS.into_iter().enumerate() {
            let by_reducer = if defined(kind, operator) {
                format!("{left}, {right}, {left} {operator} {right}")
            } else {
                format!("{left}, {right}, {left}")
            };
            seed += 2;
            let same = operated(
                &mut pair,
                &by_reducer,
                &format!("(a {operator} b) == r"),
                seed,
            )
            .await;
            let other = operated(
                &mut pair,
                &by_reducer,
                &format!("(a {operator} b) != r"),
                seed + 1,
            )
            .await;
            assert_eq!(
                same.fired,
                defined(kind, operator),
                "{kind}: {left} {operator} {right}"
            );
            assert!(!other.fired, "{kind}: {left} {operator} {right}, not equal");
            assert_eq!(
                same.charge, other.charge,
                "{kind}: {left} {operator} {right}"
            );
            found[index] = same.charge;
        }
        println!("ARITHMETIC {kind}: {found:?}");
        if found != charges {
            moved.push(format!("{kind}: {found:?}"));
        }
    }
    assert!(moved.is_empty(), "{moved:#?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_error_in_an_operation_stops_the_whole_guard_and_what_was_done_is_charged() {
    for (send, guard, fires, charge) in [
        ("1.25p2, 1.5p1, 0", "(a + b) == (a + b)", false, 22),
        ("1.25p2, 1.5p1, 0", "(a * b) == (a * b) or true", false, 22),
        ("7, 0, 0", "(a / b) == a", false, 31),
        ("7, 0, 0", "(a / b) == a or true", false, 31),
        ("7, 0, 0", "true or (a / b) == a", false, 31),
        ("7i32, 0i32, 0", "(a % b) == a or true", false, 31),
        ("7n, 0n, 0", "(a / b) == a or true", false, 31),
        ("7.0f64, 0.0f64, 0", "(a / b) > a", true, 45),
        ("7.0f64, 2.0f64, 0", "(a % b) == a or true", false, 22),
        ("3, 5i32, 0", "(a + b) == (a + b) or true", false, 22),
        ("3u8, 5u16, 0", "(a * b) == (a * b) or true", false, 22),
        ("3n, 5, 0", "(a - b) == (a - b) or true", false, 22),
        ("\"ab\", 5, 0", "(a + b) == (a + b) or true", false, 22),
        (
            "9223372036854775807, 2, 0",
            "(a * b) > r or true",
            false,
            31,
        ),
        ("200u8, 2u8, 0", "(a * b) == (a * b) or true", false, 31),
    ] {
        let mut pair = Pair::new().await;
        let done = operated(&mut pair, send, guard, 2).await;
        assert_eq!(done.fired, fires, "{send}, {guard}");
        assert_eq!(done.charge, charge, "{send}, {guard}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_guard_concatenates_lists_strings_and_byte_arrays_and_nothing_else() {
    for (send, guard, fires, charge) in [
        ("[1], [2, 3], [1, 2, 3]", "(a ++ b) == r", true, 173),
        ("[1], [2, 3], [1, 2, 3]", "(a ++ b) != r", false, 173),
        ("[], [], []", "(a ++ b) == r", true, 58),
        ("[1], [2], [1, 2, 1]", "(a ++ b ++ a) == r", true, 196),
        ("[1], [2], [1, 2, 1]", "(a ++ (b ++ a)) == r", true, 195),
        ("[[1]], [[2]], [[1], [2]]", "(a ++ b) == r", true, 217),
        ("\"ab\", \"cd\", \"abcd\"", "(a ++ b) == r", true, 71),
        ("\"ab\", \"cd\", \"abcd\"", "(a ++ b) != r", false, 71),
        (
            "\"ab\", \"cd\", \"abcdab\"",
            "(a ++ b ++ a) == r",
            true,
            104,
        ),
        (
            "\"ab\".hexToBytes(), \"cd\".hexToBytes(), \"abcd\".hexToBytes()",
            "(a ++ b) == r",
            true,
            66,
        ),
        ("[1], \"cd\", 0", "(a ++ b) == (a ++ b) or true", false, 42),
        ("\"cd\", [1], 0", "(a ++ b) == (a ++ b) or true", false, 42),
        ("1, 2, 0", "(a ++ b) == (a ++ b) or true", false, 32),
        (
            "(1, 2), (3, 4), 0",
            "(a ++ b) == (a ++ b) or true",
            false,
            72,
        ),
    ] {
        let mut pair = Pair::new().await;
        let done = operated(&mut pair, send, guard, 2).await;
        assert_eq!(done.fired, fires, "{send}, {guard}");
        assert_eq!(done.charge, charge, "{send}, {guard}");
    }
}

const ON_COLLECTIONS: [(&str, &str, bool, i64); 22] = [
    ("Set(1), 2, Set(1, 2)", "(a + b) == r", true, 127),
    ("Set(1), 3, Set(1, 2)", "(a + b) == r", false, 127),
    ("Set(1, 2), 2, Set(1)", "(a - b) == r", true, 109),
    ("Set(1, 2), 1, Set(1)", "(a - b) == r", false, 109),
    ("{1: 2, 3: 4}, 3, {1: 2}", "(a - b) == r", true, 164),
    ("{1: 2, 3: 4}, 1, {1: 2}", "(a - b) == r", false, 164),
    ("Set(1), Set(2), Set(1, 2)", "(a ++ b) == r", true, 137),
    ("Set(1), Set(3), Set(1, 2)", "(a ++ b) == r", false, 137),
    ("{1: 2}, {3: 4}, {1: 2, 3: 4}", "(a ++ b) == r", true, 226),
    ("{1: 2}, {3: 5}, {1: 2, 3: 4}", "(a ++ b) == r", false, 226),
    ("Set(1, 2), Set(2), Set(1)", "(a -- b) == r", true, 129),
    ("Set(1, 2), Set(1), Set(1)", "(a -- b) == r", false, 129),
    ("[1], Set(1), Set()", "(a -- b) == r or true", false, 62),
    ("Set(1), [1], Set()", "(a -- b) == r or true", false, 62),
    ("\"${x}\", {\"x\": 1}, \"1\"", "(a %% b) == r", true, 92),
    ("\"${x}\", {\"x\": 2}, \"1\"", "(a %% b) == r", false, 92),
    (
        "\"${x}\", {\"x\": [1]}, \"1\"",
        "(a %% b) == r or true",
        false,
        72,
    ),
    ("\"${x}\", [1], \"1\"", "(a %% b) == r or true", false, 52),
    ("[1, 2], 0, 0", "a matches [_, _]", true, 45),
    ("[1, 2, 3], 0, 0", "a matches [_, _]", false, 55),
    ("5, 0, 0", "a matches 5", true, 21),
    ("1, 0, 0", "a matches _", true, 22),
];

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_guard_computes_the_builtin_operators_on_collections_and_matches() {
    for (send, guard, fires, charge) in ON_COLLECTIONS {
        let mut pair = Pair::new().await;
        let done = operated(&mut pair, send, guard, 2).await;
        assert_eq!(done.fired, fires, "{send}, {guard}");
        assert_eq!(done.charge, charge, "{send}, {guard}");
    }
}

async fn a_case_on_three(send: &str, guard: &str) -> Decided {
    let mut pair = Pair::new().await;
    let source = format!(
        "match ({send}) {{ (a, b, r) where {guard} => {{ @\"{FIRED}\"!(true) }} _ => {{ @\"{NOT_TAKEN}\"!(true) }} }}"
    );
    let decided = decided(&mut pair, &source).await;
    assert!(
        decided.errors.is_empty(),
        "{send}, {guard}: {:?}",
        decided.errors
    );
    decided
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_guard_of_a_match_case_does_arithmetic_on_every_numeric_kind() {
    for (kind, left, right, _) in NUMERIC {
        for operator in OPERATORS {
            let by_reducer = if defined(kind, operator) {
                format!("{left}, {right}, {left} {operator} {right}")
            } else {
                format!("{left}, {right}, {left}")
            };
            let taken = usize::from(defined(kind, operator));
            let same = a_case_on_three(&by_reducer, &format!("(a {operator} b) == r")).await;
            assert_eq!(
                (same.taken, same.not_taken),
                (taken, 1 - taken),
                "{kind}: {left} {operator} {right}"
            );
            let other = a_case_on_three(&by_reducer, &format!("(a {operator} b) != r")).await;
            assert_eq!(
                (other.taken, other.not_taken),
                (0, 1),
                "{kind}: {left} {operator} {right}, not equal"
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_guard_of_a_match_case_concatenates_and_an_error_stops_it() {
    for (send, guard, taken) in [
        ("[1], [2, 3], [1, 2, 3]", "(a ++ b) == r", true),
        ("[1], [2, 3], [1, 2, 4]", "(a ++ b) == r", false),
        ("[1], [2], [1, 2, 1]", "(a ++ b ++ a) == r", true),
        ("\"ab\", \"cd\", \"abcd\"", "(a ++ b) == r", true),
        ("\"ab\", \"cd\", \"abcX\"", "(a ++ b) == r", false),
        ("[1], \"cd\", 0", "(a ++ b) == (a ++ b) or true", false),
        ("Set(1), Set(2), Set(1, 2)", "(a ++ b) == r", true),
        ("Set(1), Set(3), Set(1, 2)", "(a ++ b) == r", false),
        ("Set(1, 2), Set(2), Set(1)", "(a -- b) == r", true),
        ("[1, 2], 0, 0", "a matches [_, _]", true),
        ("[1, 2, 3], 0, 0", "a matches [_, _]", false),
        ("1.25p2, 1.5p1, 0", "(a + b) == (a + b) or true", false),
        ("7, 0, 0", "(a / b) == a or true", false),
        ("3, 5i32, 0", "(a + b) == (a + b) or true", false),
        ("9223372036854775807, 1, 0", "(a + b) < r", false),
        ("9223372036854775807, 1, 0", "not ((a + b) < r)", false),
        ("200u8, 100u8, 44u8", "(a + b) == r", false),
        ("7, 0, -7", "(-a) == r", true),
        ("7.5f32, 0, -7.5f32", "(-a) == r", true),
        ("7u8, 0, 7u8", "(-a) == r or true", false),
        ("0.0f64 / 0.0f64, 1.5f64, 0", "a < b", false),
        ("0.0f64 / 0.0f64, 1.5f64, 0", "not (a < b)", false),
        ("0.0f64 / 0.0f64, 1.5f64, 0", "a != b", false),
        ("0.0f64 / 0.0f64, 1.5f64, 0", "not (a == b)", false),
        ("2.5f64, 1.5f64, 0", "not (a < b)", true),
    ] {
        let decided = a_case_on_three(send, guard).await;
        assert_eq!(
            (decided.taken, decided.not_taken),
            (usize::from(taken), usize::from(!taken)),
            "{send}, {guard}"
        );
    }
    let source = "match (([1], [2]), [3, 4], [1, 2, 3, 4]) { ((a, b), coll, targetColl) \
                  where (a ++ b ++ coll) == targetColl => { @\"guard-fired\"!(true) } \
                  _ => { @\"case-not-taken\"!(true) } }";
    let mut pair = Pair::new().await;
    let example = decided(&mut pair, source).await;
    assert_eq!((example.taken, example.not_taken), (1, 0), "{source}");
}

async fn refused(source: &str) -> String {
    let mut pair = Pair::new().await;
    let played = pair.attempt(source, 2, &[]).await;
    assert_eq!(played.errors.len(), 1, "{source}: {:?}", played.errors);
    assert_eq!(pair.fired().await, 0, "{source}");
    assert!(played.charges.is_empty(), "{source}: {:?}", played.charges);
    played.errors[0].clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_method_call_in_a_guard_is_refused_at_compile() {
    for guard in [
        "\"ab\".hexToBytes() == \"ab\".hexToBytes()",
        "a == 3 and \"ab\".hexToBytes() == \"ab\".hexToBytes()",
        "a == \"ab\".hexToBytes()",
    ] {
        let error = refused(&one_received("3", guard)).await;
        assert!(
            error.contains("a guard cannot evaluate the method `hexToBytes`"),
            "{guard}: {error}"
        );
    }
}

const BOUND_OUTSIDE: [(&str, bool); 2] = [
    ("\"ab\".hexToBytes()", true),
    ("\"cd\".hexToBytes()", false),
];

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_byte_array_bound_outside_the_receive_is_compared_in_the_guard() {
    for (sent, holds) in BOUND_OUTSIDE {
        let source = format!(
            "new ch in {{ ch!({sent}) | \
             match \"ab\".hexToBytes() {{ k => for (@x <- ch where x == k) {{ @\"{FIRED}\"!(true) }} }} }}"
        );
        let compared = alone(&source).await;
        assert_eq!(compared.fired, holds, "sent {sent}");
        assert_eq!(compared.charges, vec![(29, false)], "sent {sent}");
    }
}

async fn alone(source: &str) -> Today {
    let mut pair = Pair::new().await;
    let played = pair.step(source, 2, &[]).await;
    Today {
        fired: pair.fired().await == 1,
        charges: played
            .charges
            .iter()
            .map(|charge| (charge.phlo, charge.starved))
            .collect(),
    }
}

fn the_example(guard: &str, a: &str, b: &str, coll: &str, target: &str) -> String {
    format!(
        "match {target} {{ targetColl => new chan in {{ \
         for (@((a, b), coll) <- chan where {guard}) {{ @\"{FIRED}\"!(true) }} | \
         chan!((({a}, {b}), {coll})) }} }}"
    )
}

const THE_EXAMPLE_ON_LISTS_TRUE: &str = r#"
match [1, 2, 3, 4] { targetColl =>
  new chan in {
    for (@((a, b), coll) <- chan where (a ++ b ++ coll) == targetColl) { @"guard-fired"!(true) } |
    chan!((([1], [2]), [3, 4]))
  }
}"#;

const THE_EXAMPLE_ON_LISTS_FALSE: &str = r#"
match [1, 2, 3, 5] { targetColl =>
  new chan in {
    for (@((a, b), coll) <- chan where (a ++ b ++ coll) == targetColl) { @"guard-fired"!(true) } |
    chan!((([1], [2]), [3, 4]))
  }
}"#;

const THE_EXAMPLE_ON_STRINGS_TRUE: &str = r#"
match "abcdef" { targetColl =>
  new chan in {
    for (@((a, b), coll) <- chan where (a ++ b ++ coll) == targetColl) { @"guard-fired"!(true) } |
    chan!((("ab", "cd"), "ef"))
  }
}"#;

const THE_EXAMPLE_ON_STRINGS_FALSE: &str = r#"
match "abcdeX" { targetColl =>
  new chan in {
    for (@((a, b), coll) <- chan where (a ++ b ++ coll) == targetColl) { @"guard-fired"!(true) } |
    chan!((("ab", "cd"), "ef"))
  }
}"#;

const THE_EXAMPLE_IN_THE_BODY_ON_LISTS_TRUE: &str = r#"
match [1, 2, 3, 4] { targetColl =>
  new chan in {
    for (@((a, b), coll) <- chan) { if ((a ++ b ++ coll) == targetColl) { @"guard-fired"!(true) } } |
    chan!((([1], [2]), [3, 4]))
  }
}"#;

const THE_EXAMPLE_IN_THE_BODY_ON_STRINGS_TRUE: &str = r#"
match "abcdef" { targetColl =>
  new chan in {
    for (@((a, b), coll) <- chan) { if ((a ++ b ++ coll) == targetColl) { @"guard-fired"!(true) } } |
    chan!((("ab", "cd"), "ef"))
  }
}"#;

const THE_EXAMPLE_ON_LISTS: i64 = 223;
const THE_EXAMPLE_ON_STRINGS: i64 = 93;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_example_fires_when_the_equality_is_true_and_does_not_when_it_is_false() {
    for (source, fires, charge) in [
        (THE_EXAMPLE_ON_LISTS_TRUE, true, THE_EXAMPLE_ON_LISTS),
        (THE_EXAMPLE_ON_LISTS_FALSE, false, THE_EXAMPLE_ON_LISTS),
        (THE_EXAMPLE_ON_STRINGS_TRUE, true, THE_EXAMPLE_ON_STRINGS),
        (THE_EXAMPLE_ON_STRINGS_FALSE, false, THE_EXAMPLE_ON_STRINGS),
    ] {
        let example = alone(source).await;
        assert_eq!(example.fired, fires, "{source}");
        assert_eq!(example.charges, vec![(charge, false)], "{source}");
    }
    for source in [
        THE_EXAMPLE_IN_THE_BODY_ON_LISTS_TRUE,
        THE_EXAMPLE_IN_THE_BODY_ON_STRINGS_TRUE,
    ] {
        assert!(alone(source).await.fired, "the reducer: {source}");
    }
}

const THE_EXAMPLE_WAITS_ON_LISTS: &str = r#"
match [1, 2, 3, 4] { targetColl =>
  for (@((a, b), coll) <- @"chan" where (a ++ b ++ coll) == targetColl) { @"guard-fired"!(true) } |
  @"chan"!((([1], [2]), [3, 5]))
}"#;

const THE_EXAMPLE_WAITS_ON_STRINGS: &str = r#"
match "abcdef" { targetColl =>
  for (@((a, b), coll) <- @"chan" where (a ++ b ++ coll) == targetColl) { @"guard-fired"!(true) } |
  @"chan"!((("ab", "cd"), "eX"))
}"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_receive_of_the_example_stays_when_the_equality_is_false_and_fires_on_a_later_send() {
    for (waits, later) in [
        (
            THE_EXAMPLE_WAITS_ON_LISTS,
            r#"@"chan"!((([1], [2]), [3, 4]))"#,
        ),
        (
            THE_EXAMPLE_WAITS_ON_STRINGS,
            r#"@"chan"!((("ab", "cd"), "ef"))"#,
        ),
    ] {
        let mut pair = Pair::new().await;
        pair.step(waits, 2, &[]).await;
        assert_eq!(pair.fired().await, 0, "{waits}");
        pair.step(later, 3, &[]).await;
        assert_eq!(pair.fired().await, 1, "{later}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_parts_of_the_example_hold_with_concatenation_and_without_it() {
    for (guard, a, b, coll, target, fires, charge) in [
        ("a == targetColl", "[1]", "[2]", "[3]", "[1]", true, 64),
        ("a == targetColl", "[1]", "[2]", "[3]", "[9]", false, 64),
        ("coll == [3]", "[1]", "[2]", "[3]", "0", true, 64),
        (
            "(a ++ b ++ coll) == [1, 2, 3]",
            "[1]",
            "[2]",
            "[3]",
            "0",
            true,
            185,
        ),
        (
            "(a ++ b ++ coll) == [1, 2, 4]",
            "[1]",
            "[2]",
            "[3]",
            "0",
            false,
            185,
        ),
        ("(a ++ b) == [1, 2]", "[1]", "[2]", "[3]", "0", true, 124),
        (
            "(a ++ (b ++ coll)) == [1, 2, 3]",
            "[1]",
            "[2]",
            "[3]",
            "0",
            true,
            184,
        ),
        (
            "(a ++ b ++ coll) == \"abc\"",
            "\"a\"",
            "\"b\"",
            "\"c\"",
            "0",
            true,
            79,
        ),
        (
            "(a ++ b ++ coll) == \"abc\"",
            "\"a\"",
            "[2]",
            "\"c\"",
            "0",
            false,
            52,
        ),
    ] {
        let part = alone(&the_example(guard, a, b, coll, target)).await;
        assert_eq!(part.fired, fires, "{guard}, target {target}");
        assert_eq!(
            part.charges,
            vec![(charge, false)],
            "{guard}, target {target}"
        );
    }
}

fn two_received(left: &str, right: &str, guard: &str) -> String {
    format!(
        "new ch in {{ for (@a, @b <- ch where {guard}) {{ @\"{FIRED}\"!(true) }} | ch!({left}, {right}) }}"
    )
}

fn one_received(value: &str, guard: &str) -> String {
    format!("new ch in {{ for (@a <- ch where {guard}) {{ @\"{FIRED}\"!(true) }} | ch!({value}) }}")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_collections_of_one_kind_are_equal_or_not_in_a_guard() {
    for (kind, value, same, other, two_bound, against_written) in [
        ("lists", "[1, 2]", "[1, 2]", "[2, 1]", 113, 102),
        ("sets", "Set(1, 2)", "Set(2, 1)", "Set(1, 3)", 113, 102),
        (
            "maps",
            "{\"k\": 1, \"j\": 2}",
            "{\"j\": 2, \"k\": 1}",
            "{\"k\": 1, \"j\": 3}",
            209,
            197,
        ),
        ("tuples", "(1, 2)", "(1, 2)", "(2, 1)", 113, 102),
    ] {
        for (source, fires, charge) in [
            (two_received(value, same, "a == b"), true, two_bound),
            (two_received(value, other, "a == b"), false, two_bound),
            (two_received(value, other, "a != b"), true, two_bound),
            (two_received(value, same, "a != b"), false, two_bound),
            (
                one_received(value, &format!("a == {same}")),
                true,
                against_written,
            ),
            (
                one_received(value, &format!("a == {other}")),
                false,
                against_written,
            ),
        ] {
            let equality = alone(&source).await;
            assert_eq!(equality.fired, fires, "{kind}: {source}");
            assert_eq!(equality.charges, vec![(charge, false)], "{kind}: {source}");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_method_call_on_a_collection_in_a_guard_is_refused_at_compile() {
    for (value, guard, method) in [
        ("[1, 2]", "a.length() == 2", "length"),
        ("[1, 2]", "a.nth(0) == 1", "nth"),
        ("[1, 2, 3]", "a.slice(0, 2) == [1, 2]", "slice"),
        ("Set(1, 2)", "a.contains(1)", "contains"),
        ("Set(1, 2)", "a.size() == 2", "size"),
        ("Set(1, 2)", "a.union(Set(3)) == Set(1, 2, 3)", "union"),
        ("{\"k\": 1}", "a.get(\"k\") == 1", "get"),
        ("{\"k\": 1}", "a.contains(\"k\")", "contains"),
        ("{\"k\": 1}", "a.size() == 1", "size"),
        ("(1, 2)", "a.nth(0) == 1", "nth"),
        ("\"abc\"", "a.length() == 3", "length"),
        ("[1, 2]", "(a ++ [3]).length() == 3", "length"),
    ] {
        let error = refused(&one_received(value, guard)).await;
        assert!(
            error.contains(&format!("a guard cannot evaluate the method `{method}`")),
            "{guard}: {error}"
        );
    }
}

const FIXED_WIDTH_OVERFLOWS: [(&str, &str, &str, bool); 20] = [
    ("Int", "9223372036854775807, 1", "a + b", true),
    ("Int", "-9223372036854775807, 2", "a - b", true),
    ("Int", "9223372036854775807, 2", "a * b", false),
    ("Int", "-9223372036854775807 - 1, -1", "a / b", false),
    ("Int", "-9223372036854775807 - 1, 0", "-a", false),
    ("Int32", "2147483647i32, 1i32", "a + b", true),
    ("Int32", "-2147483647i32, 2i32", "a - b", true),
    ("Int32", "2147483647i32, 2i32", "a * b", false),
    ("Int32", "-2147483647i32 - 1i32, 0", "-a", false),
    ("UInt8", "200u8, 100u8", "a + b", true),
    ("UInt8", "7u8, 8u8", "a - b", true),
    ("UInt8", "200u8, 2u8", "a * b", false),
    ("UInt16", "65535u16, 1u16", "a + b", true),
    ("UInt16", "0u16, 1u16", "a - b", true),
    ("UInt32", "4294967295u32, 1u32", "a + b", true),
    ("UInt32", "0u32, 1u32", "a - b", true),
    ("UInt32", "4294967295u32, 2u32", "a * b", false),
    ("UInt64", "18446744073709551615u64, 1u64", "a + b", true),
    ("UInt64", "0u64, 1u64", "a - b", true),
    ("UInt64", "18446744073709551615u64, 2u64", "a * b", false),
];

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_integer_overflow_stops_the_whole_guard_also_under_not_and_the_body_still_wraps() {
    let mut charges = Vec::new();
    for (kind, operands, operation, wraps_in_a_body) in FIXED_WIDTH_OVERFLOWS {
        let in_a_body = operation.replace('a', "A").replace('b', "B");
        let (left, right) = operands.split_once(", ").expect("two operands");
        let in_a_body = in_a_body
            .replace('A', &format!("({left})"))
            .replace('B', &format!("({right})"));
        let send = if wraps_in_a_body {
            format!("{operands}, {in_a_body}")
        } else {
            format!("{operands}, 0")
        };
        let mut pair = Pair::new().await;
        if wraps_in_a_body {
            assert_eq!(
                reduced(&mut pair, &format!("({in_a_body}) == ({in_a_body})"), 2).await,
                Some(true),
                "{kind}: the body wraps on {in_a_body}"
            );
        } else {
            assert_eq!(
                reduced(&mut pair, &format!("({in_a_body}) == ({in_a_body})"), 2).await,
                None,
                "{kind}: the body refuses {in_a_body}"
            );
        }
        let mut row = Vec::new();
        for (seed, guard) in [
            format!("({operation}) == r"),
            format!("({operation}) != r"),
            format!("not (({operation}) == r)"),
            format!("not (({operation}) != r)"),
            format!("({operation}) == r or true"),
        ]
        .into_iter()
        .enumerate()
        {
            let done = operated(&mut pair, &send, &guard, 3 + seed as u8).await;
            assert!(!done.fired, "{kind}, {operands}: {guard}");
            row.push(done.charge);
        }
        charges.push(row);
    }
    let pinned: Vec<Vec<i64>> = FIXED_WIDTH_OVERFLOW_CHARGES
        .iter()
        .map(|charge| vec![*charge; 5])
        .collect();
    assert_eq!(charges, pinned);
}

const FIXED_WIDTH_OVERFLOW_CHARGES: [i64; 20] = [
    25, 25, 31, 31, 11, 25, 25, 31, 11, 25, 25, 31, 25, 25, 25, 25, 31, 25, 25, 31,
];

const NEGATED: [(&str, &str, i64); 7] = [
    ("Int", "7", 34),
    ("Int32", "7i32", 64),
    ("BigInt", "7n", 41),
    ("BigRat", "7r / 3r", 56),
    ("FixedPoint", "7.25p2", 57),
    ("Float64", "7.5f64", 58),
    ("Float32", "7.5f32", 46),
];

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_guard_negates_every_signed_numeric_kind_and_no_unsigned_kind() {
    let mut moved = Vec::new();
    for (kind, value, charge) in NEGATED {
        let mut pair = Pair::new().await;
        let send = format!("{value}, 0, -({value})");
        let same = operated(&mut pair, &send, "(-a) == r", 2).await;
        let other = operated(&mut pair, &send, "(-a) != r", 3).await;
        let twice = operated(&mut pair, &send, "(-(-a)) == a", 4).await;
        assert!(same.fired, "{kind}: -({value})");
        assert!(!other.fired, "{kind}: -({value}), not equal");
        assert!(twice.fired, "{kind}: -(-({value}))");
        assert_eq!(same.charge, other.charge, "{kind}");
        if same.charge != charge {
            moved.push(format!("{kind}: {}", same.charge));
        }
    }
    assert!(moved.is_empty(), "{moved:#?}");
    for value in ["7u8", "7u16", "7u32", "7u64", "\"ab\"", "true", "[1]"] {
        let mut pair = Pair::new().await;
        let send = format!("{value}, 0, {value}");
        assert_eq!(
            reduced(&mut pair, &format!("(-({value})) == {value}"), 2).await,
            None,
            "{value}"
        );
        for (seed, guard) in [
            "(-a) == r",
            "(-a) != r",
            "not ((-a) == r)",
            "(-a) == r or true",
        ]
        .into_iter()
        .enumerate()
        {
            let done = operated(&mut pair, &send, guard, 3 + seed as u8).await;
            assert!(!done.fired, "{value}: {guard}");
            if value.contains('u') {
                assert_eq!(done.charge, 11, "{value}: {guard}");
            }
        }
    }
}

const NOT_A_NUMBER: [(&str, &str); 6] = [
    ("Float64, on the left", "0.0f64 / 0.0f64, 1.5f64"),
    ("Float64, on the right", "1.5f64, 0.0f64 / 0.0f64"),
    ("Float64, on both sides", "0.0f64 / 0.0f64, 0.0f64 / 0.0f64"),
    ("Float32, on the left", "0.0f32 / 0.0f32, 1.5f32"),
    ("Float32, on the right", "1.5f32, 0.0f32 / 0.0f32"),
    ("Float32, on both sides", "0.0f32 / 0.0f32, 0.0f32 / 0.0f32"),
];

const COMPARISONS: [&str; 12] = [
    "a < b",
    "a <= b",
    "a > b",
    "a >= b",
    "a == b",
    "a != b",
    "a == a",
    "a != a",
    "[a] == [b]",
    "[a] != [b]",
    "(a, 1) != (b, 1)",
    "{1: a} != {1: b}",
];

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_comparison_with_not_a_number_stops_the_whole_guard_also_under_not() {
    let mut charges = Vec::new();
    for (side, operands) in NOT_A_NUMBER {
        let mut pair = Pair::new().await;
        let send = format!("{operands}, 0");
        let mut seed = 1u8;
        let mut row = Vec::new();
        for comparison in COMPARISONS {
            if comparison.contains("a == a") || comparison.contains("a != a") {
                if side.contains("on the right") {
                    continue;
                }
            }
            for guard in [
                comparison.to_string(),
                format!("not ({comparison})"),
                format!("({comparison}) or true"),
                format!("true or ({comparison})"),
            ] {
                seed += 1;
                let done = operated(&mut pair, &send, &guard, seed).await;
                assert!(!done.fired, "{side}: {guard}");
                if !guard.contains("true") {
                    row.push(done.charge);
                }
            }
        }
        charges.push((side, row));
    }
    let pinned: Vec<(&str, Vec<i64>)> = NOT_A_NUMBER_CHARGES
        .iter()
        .map(|(side, row)| (*side, row.to_vec()))
        .collect();
    assert_eq!(charges, pinned);
}

const NOT_A_NUMBER_CHARGES: [(&str, &[i64]); 6] = [
    ("Float64, on the left", &[
        25, 25, 25, 25, 25, 25, 25, 25, 58, 58, 58, 58, 58, 58, 58, 58, 99, 99, 99, 99, 137, 137,
        143, 143,
    ]),
    ("Float64, on the right", &[
        25, 25, 25, 25, 25, 25, 25, 25, 58, 58, 58, 58, 99, 99, 99, 99, 137, 137, 143, 143,
    ]),
    ("Float64, on both sides", &[
        25, 25, 25, 25, 25, 25, 25, 25, 58, 58, 58, 58, 58, 58, 58, 58, 99, 99, 99, 99, 137, 137,
        143, 143,
    ]),
    ("Float32, on the left", &[
        25, 25, 25, 25, 25, 25, 25, 25, 46, 46, 46, 46, 46, 46, 46, 46, 87, 87, 87, 87, 125, 125,
        131, 131,
    ]),
    ("Float32, on the right", &[
        25, 25, 25, 25, 25, 25, 25, 25, 46, 46, 46, 46, 87, 87, 87, 87, 125, 125, 131, 131,
    ]),
    ("Float32, on both sides", &[
        25, 25, 25, 25, 25, 25, 25, 25, 46, 46, 46, 46, 46, 46, 46, 46, 87, 87, 87, 87, 125, 125,
        131, 131,
    ]),
];

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn not_a_number_made_inside_the_guard_stops_it_and_a_number_does_not() {
    for (send, guard, fires) in [
        ("0.0f64, 0.0f64, 1.5f64", "(a / b) < r", false),
        ("0.0f64, 0.0f64, 1.5f64", "not ((a / b) < r)", false),
        ("0.0f64, 0.0f64, 1.5f64", "(a / b) != r", false),
        ("0.0f64, 0.0f64, 1.5f64", "not ((a / b) == r)", false),
        ("0.0f64, 0.0f64, 1.5f64", "(a / b) == (a / b)", false),
        ("0.0f32, 0.0f32, 1.5f32", "(a / b) != r", false),
        ("0.0f64, 0.0f64, 1.5f64", "a == b", true),
        ("0.0f64, 0.0f64, 1.5f64", "(a + r) > b", true),
        ("2.5f64, 1.5f64, 0", "a > b", true),
        ("2.5f64, 1.5f64, 0", "not (a < b)", true),
        ("2.5f64, 1.5f64, 0", "a != b", true),
        ("2.5f64, 1.5f64, 0", "not (a == b)", true),
        ("2.5f64, 0.0f64, 0", "(a / b) > a", true),
    ] {
        let mut pair = Pair::new().await;
        let done = operated(&mut pair, send, guard, 2).await;
        assert_eq!(done.fired, fires, "{send}: {guard}");
    }
}
