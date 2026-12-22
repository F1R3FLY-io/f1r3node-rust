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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_kinds_are_not_ordered_and_no_comparison_is_charged() {
    for (sort, carrier, value, other) in [
        ("Int", "i64", "3", "5i32"),
        ("Int32", "i32", "3i32", "5"),
        ("UInt8", "u8", "3u8", "5u16"),
        ("Float64", "f64", "1.5f64", "2.5f32"),
        ("BigInt", "BigInt", "3n", "5"),
        ("String", "String", "\"ab\"", "5"),
    ] {
        for guard in [format!("a < {other}"), format!("not (a < {other})")] {
            let tried = tried(sort, carrier, value, &guard).await;
            assert!(tried.errors.is_empty(), "{sort}, {guard}: {:?}", tried.errors);
            assert_eq!(tried.fired, 0, "{sort}, {guard}");
            assert_eq!(tried.charges, vec![(11, false)], "{sort}, {guard}");
        }
    }
}
