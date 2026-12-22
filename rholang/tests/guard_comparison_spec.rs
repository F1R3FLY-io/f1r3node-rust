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
    fn gates(&self, _record: &SealRecord) -> bool {
        true
    }

    fn limit(&self, wallet: &WalletOwner) -> RevAmount {
        match wallet {
            WalletOwner::Unforgeable(_) => self.0.load(Ordering::Relaxed),
            _ => 1_000_000_000,
        }
    }
}

fn limit(phlo: u64) -> Arc<Limit> {
    Arc::new(Limit(AtomicU64::new(phlo)))
}

fn phlo() -> Cost {
    Cost::create(100_000_000, "where end to end".to_string())
}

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
    async fn new() -> Pair {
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
        play.set_seal_records(true);
        replay.set_seal_records(true);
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

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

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
        for ((bound, other), holds) in [(low, high), (low, low), (high, low)].into_iter().zip(expected) {
            let guard = format!("a {comparator} {other}");
            let tried = tried(sort, carrier, bound, &guard).await;
            let case = format!("{sort}: {bound} {comparator} {other}");
            assert!(tried.errors.is_empty(), "{case}: {:?}", tried.errors);
            assert_eq!(tried.fired, usize::from(holds), "{case}");
            assert_eq!(tried.charges.len(), 1, "{case}: {:?}", tried.charges);
            assert!(!tried.charges[0].1, "{case}: not starved");
            let negated = self::tried(sort, carrier, bound, &format!("not ({guard})")).await;
            assert!(negated.errors.is_empty(), "{case}, negated: {:?}", negated.errors);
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
    assert!(charges[..12].iter().all(|charge| *charge == order), "{charges:?}");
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
        for guard in [format!("a {comparator} 1.5p1"), format!("not (a {comparator} 1.5p1)")] {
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
            assert!(tried.errors.is_empty(), "{left}, {right}, {guard}: {:?}", tried.errors);
            assert_eq!(tried.fired, 0, "{left}, {right}, {guard}");
            assert_eq!(tried.charges, vec![(TWO_VARIABLES, false)], "{left}, {right}, {guard}");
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
        for ((bound, other), holds) in [(low, high), (low, low), (high, low)].into_iter().zip(expected) {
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
            for guard in [format!("a {comparator} {other}"), format!("not (a {comparator} {other})")] {
                let decided = in_a_case(value, &guard).await;
                assert!(decided.errors.is_empty(), "{value}, {guard}: {:?}", decided.errors);
                assert_eq!((decided.taken, decided.not_taken), (0, 1), "{value}, {guard}");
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
    assert!(played.errors.is_empty(), "{left}, {right}, {guard}: {:?}", played.errors);
    pair.fired().await == before + 1
}

async fn equality_agrees(pairs: &[(&str, &str)]) -> Vec<(String, bool)> {
    let mut verdicts = Vec::new();
    for (left, right) in pairs {
        let mut pair = Pair::new().await;
        for (seed, (comparator, name)) in [("==", "a == b"), ("!=", "a != b")].into_iter().enumerate() {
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
        assert_eq!(holds, vec![true, false, false, true, false, true], "{low}, {high}");
    }
}

const NAN64: &str = "(0.0f64 / 0.0f64)";
const NAN32: &str = "(0.0f32 / 0.0f32)";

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
        (NAN64, NAN64, false),
        (NAN64, "1.0f64", false),
        (NAN32, NAN32, false),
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
async fn td_52_today_arithmetic_in_a_guard_is_done_on_int_only() {
    for guard in ["a + 1 > 3", "a - 1 < 3"] {
        let int = today("Int", "i64", "3", guard).await;
        assert!(int.fired, "{guard}");
        assert_eq!(int.charges, vec![(17, false)], "{guard}");
    }
    for (sort, carrier, value, guard) in [
        ("Int32", "i32", "3i32", "a + 1i32 > 3i32"),
        ("Int32", "i32", "3i32", "a * 2i32 > 3i32"),
        ("Int32", "i32", "3i32", "a + 1i32 == 4i32"),
        ("BigInt", "BigInt", "3n", "a + 1n > 3n"),
        ("BigInt", "BigInt", "3n", "a * 2n > 3n"),
        ("Float64", "f64", "1.5f64", "a + 1.0f64 > 2.0f64"),
        ("Float64", "f64", "1.5f64", "a / 2.0f64 < 1.0f64"),
    ] {
        let other = today(sort, carrier, value, guard).await;
        assert!(!other.fired, "{sort}, {guard}: true in the reducer, does not hold in a guard today");
        assert_eq!(other.charges, vec![(11, false)], "{sort}, {guard}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn td_52_today_a_method_call_in_a_guard_does_not_evaluate() {
    let alone = today("Int", "i64", "3", "\"ab\".hexToBytes() == \"ab\".hexToBytes()").await;
    assert!(!alone.fired, "true in the reducer, does not hold in a guard today");
    assert_eq!(alone.charges, vec![(0, false)]);
    let after = today(
        "Int",
        "i64",
        "3",
        "a == 3 and \"ab\".hexToBytes() == \"ab\".hexToBytes()",
    )
    .await;
    assert!(!after.fired);
    assert_eq!(after.charges, vec![(23, false)]);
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn today_the_example_with_concatenation_in_the_guard_does_not_fire() {
    for source in [
        THE_EXAMPLE_ON_LISTS_TRUE,
        THE_EXAMPLE_ON_LISTS_FALSE,
        THE_EXAMPLE_ON_STRINGS_TRUE,
        THE_EXAMPLE_ON_STRINGS_FALSE,
    ] {
        let example = alone(source).await;
        assert!(!example.fired, "{source}");
        assert_eq!(example.charges, vec![(0, false)], "{source}");
    }
    for source in [
        THE_EXAMPLE_IN_THE_BODY_ON_LISTS_TRUE,
        THE_EXAMPLE_IN_THE_BODY_ON_STRINGS_TRUE,
    ] {
        assert!(alone(source).await.fired, "the reducer: {source}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn today_the_parts_of_the_example_hold_without_concatenation_and_not_with_it() {
    for (guard, a, b, coll, target, fires, charge) in [
        ("a == targetColl", "[1]", "[2]", "[3]", "[1]", true, 64),
        ("a == targetColl", "[1]", "[2]", "[3]", "[9]", false, 64),
        ("coll == [3]", "[1]", "[2]", "[3]", "0", true, 64),
        ("(a ++ b ++ coll) == [1, 2, 3]", "[1]", "[2]", "[3]", "0", false, 0),
        ("(a ++ b) == [1, 2]", "[1]", "[2]", "[3]", "0", false, 0),
        ("(a ++ b ++ coll) == \"abc\"", "\"a\"", "\"b\"", "\"c\"", "0", false, 0),
    ] {
        let part = alone(&the_example(guard, a, b, coll, target)).await;
        assert_eq!(part.fired, fires, "{guard}, target {target}");
        assert_eq!(part.charges, vec![(charge, false)], "{guard}, target {target}");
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
async fn today_two_collections_of_one_kind_are_equal_or_not_in_a_guard() {
    for (kind, value, same, other, two_bound, against_written) in [
        ("lists", "[1, 2]", "[1, 2]", "[2, 1]", 113, 102),
        ("sets", "Set(1, 2)", "Set(2, 1)", "Set(1, 3)", 113, 102),
        ("maps", "{\"k\": 1, \"j\": 2}", "{\"j\": 2, \"k\": 1}", "{\"k\": 1, \"j\": 3}", 209, 197),
        ("tuples", "(1, 2)", "(1, 2)", "(2, 1)", 113, 102),
    ] {
        for (source, fires, charge) in [
            (two_received(value, same, "a == b"), true, two_bound),
            (two_received(value, other, "a == b"), false, two_bound),
            (two_received(value, other, "a != b"), true, two_bound),
            (two_received(value, same, "a != b"), false, two_bound),
            (one_received(value, &format!("a == {same}")), true, against_written),
            (one_received(value, &format!("a == {other}")), false, against_written),
        ] {
            let equality = alone(&source).await;
            assert_eq!(equality.fired, fires, "{kind}: {source}");
            assert_eq!(equality.charges, vec![(charge, false)], "{kind}: {source}");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn today_a_method_call_on_a_collection_in_a_guard_does_not_evaluate() {
    for (value, guard) in [
        ("[1, 2]", "a.length() == 2"),
        ("[1, 2]", "a.nth(0) == 1"),
        ("[1, 2, 3]", "a.slice(0, 2) == [1, 2]"),
        ("Set(1, 2)", "a.contains(1)"),
        ("Set(1, 2)", "a.size() == 2"),
        ("Set(1, 2)", "a.union(Set(3)) == Set(1, 2, 3)"),
        ("{\"k\": 1}", "a.get(\"k\") == 1"),
        ("{\"k\": 1}", "a.contains(\"k\")"),
        ("{\"k\": 1}", "a.size() == 1"),
        ("(1, 2)", "a.nth(0) == 1"),
        ("\"abc\"", "a.length() == 3"),
        ("[1, 2]", "(a ++ [3]).length() == 3"),
    ] {
        let called = alone(&one_received(value, guard)).await;
        assert!(!called.fired, "{guard}: true in the reducer, does not hold in a guard today");
        assert_eq!(called.charges, vec![(0, false)], "{guard}");
    }
}
