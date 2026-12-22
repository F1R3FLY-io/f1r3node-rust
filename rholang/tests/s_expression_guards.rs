#![cfg(feature = "f1r3lang-ddl")]

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use crypto::rust::public_key::PublicKey;
use mettail_oslf_image::Cause;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{
    BindPattern, GDeployerId, GUnforgeable, ListParWithRandom, Par, TaggedContinuation,
};
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::accounting::membrane::{Funding, MembraneMeter};
use rholang::rust::interpreter::accounting::rev_stack::seal::SealRecord;
use rholang::rust::interpreter::accounting::rev_stack::{HotStoreCells, RevAmount, WalletOwner};
use rholang::rust::interpreter::external_services::ExternalServices;
use rholang::rust::interpreter::f1r3lang_ddl::{
    category, parse_term_template, reflect_stored_value, template_ground_term, InstalledTheory,
    ParserImageCache, ReflectionAllowance, RuntimeTemplatePiece,
};
use rholang::rust::interpreter::f1r3lang_oslf::{
    lower_where, BoundVariable, Formulae, LogicImages, Span, SurfaceCondition, SurfaceMatches,
    SurfacePiece, SurfaceTemplate, TheoryLogic, Unresolved, WhereCause, WhereGuard, WhereTheory,
    WhereVerdict,
};
use rholang::rust::interpreter::f1r3lang_theory_store::{lookup_theory, StoredTheory};
use rholang::rust::interpreter::guard::{self, Decide, Decision, Verdict};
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

const REGEX: &str = include_str!("f1r3lang_oslf/regex_nullable.theory");
const NAME: &str = "RegexNullable";
const ALICE: [u8; 65] = [4; 65];
const GUARD_URI: &str = "test:f1r3lang:where-guard";
const DATUM_URI: &str = "test:f1r3lang:datum";
const AT: Span = Span { start: 0, end: 0 };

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
    fn cells(&self) -> HotStoreCells {
        HotStoreCells(
            self.runtime
                .reducer
                .space
                .hot_store()
                .expect("the space has a hot store"),
        )
    }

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
    comms: usize,
    total: u64,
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
            comms: log
                .iter()
                .filter(|event| matches!(event, Event::Comm(_)))
                .count(),
            total: cost as u64 + booked,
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

const THEORY: &str = r#"Theory G() { Types { noadmit Int = i64; noadmit FixedPoint = Fixed; noadmit Bool = bool; E; }
  Exports { E; }
  Terms {
    P . x:Int, y:Int |- "p(" x "," y ")" : E;
    F . x:FixedPoint |- "f(" x ")" : E;
    B . x:Bool |- "b(" x ")" : E;
  } }"#;

async fn case(name: &str, pattern: &str, guard: &str, values: &str, binders: &str, term: &str) {
    let mut pair = Pair::new().await;
    pair.checkpoints = true;
    let install = format!(
        r#"new install(`rho:f1r3lang:theory:install`), ack in {{
             install!("G", "{}".hexToBytes(), *ack) | for (@_ <- ack) {{ Nil }}
           }}"#,
        hex(THEORY.as_bytes())
    );
    pair.step(&install, INSTALL_SEED, &[]).await;
    let source = format!(
        "new s : G in {{ for (@G:E`{pattern}` <- s where {guard}) {{ @\"{FIRED}\"!(true) }} | \
         match {values} {{ {binders} => s!(G:E`{term}`) }} }}"
    );
    let played = pair.attempt(&source, 2, &[]).await;
    println!(
        "CASE {name} | guard `{guard}` values {values} | errors {:?} | comms {} | fired {} | \
         guard charges {:?} | total {} | play and replay agree",
        played.errors,
        played.comms,
        pair.fired().await,
        played
            .charges
            .iter()
            .map(|charge| (charge.phlo, charge.starved))
            .collect::<Vec<_>>(),
        played.total,
    );
}

const P: &str = "p(${a},${b})";
const PS: &str = "p(${a:Int},${b:Int})";
const PV: &str = "p(${v},${w})";

#[tokio::test]
async fn c1_less_true() {
    case("1 true", P, "a < 5", "[3, 0]", "[v, w]", PV).await
}
#[tokio::test]
async fn c1_less_false() {
    case("1 false", P, "a < 5", "[7, 0]", "[v, w]", PV).await
}
#[tokio::test]
async fn c0_no_guard_true() {
    case("0 baseline", P, "true", "[3, 0]", "[v, w]", PV).await
}
#[tokio::test]
async fn c2_arithmetic_true() {
    case("2 true", P, "a + 1 < 5", "[3, 0]", "[v, w]", PV).await
}
#[tokio::test]
async fn c2_arithmetic_false() {
    case("2 false", P, "a + 1 < 5", "[4, 0]", "[v, w]", PV).await
}
#[tokio::test]
async fn c4_bool_under_less() {
    case(
        "4 bool <",
        "b(${a})",
        "a < true",
        "[false, 0]",
        "[v, w]",
        "b(${v})",
    )
    .await
}
#[tokio::test]
async fn c4_bool_under_less_not() {
    case(
        "4 not bool <",
        "b(${a})",
        "not (a < true)",
        "[false, 0]",
        "[v, w]",
        "b(${v})",
    )
    .await
}
#[tokio::test]
async fn c3_tt() {
    case("3 TT", PS, "a == 5 and not (b < 3)", "[5, 4]", "[v, w]", PV).await
}
#[tokio::test]
async fn c3_tf() {
    case("3 TF", PS, "a == 5 and not (b < 3)", "[5, 1]", "[v, w]", PV).await
}
#[tokio::test]
async fn c3_ff() {
    case("3 F-", PS, "a == 5 and not (b < 3)", "[6, 4]", "[v, w]", PV).await
}
#[tokio::test]
async fn c3_left() {
    case("3 left only false", PS, "a == 5", "[6, 4]", "[v, w]", PV).await
}
#[tokio::test]
async fn c3_left_t() {
    case("3 left only true", PS, "a == 5", "[5, 4]", "[v, w]", PV).await
}
#[tokio::test]
async fn c5_eq() {
    case("5 ==", PS, "a == 5i32", "[5, 0]", "[v, w]", PV).await
}
#[tokio::test]
async fn c5_neq() {
    case("5 !=", PS, "a != 5i32", "[5, 0]", "[v, w]", PV).await
}
#[tokio::test]
async fn c5_lt() {
    case("5 <", PS, "a < 5i32", "[3, 0]", "[v, w]", PV).await
}
#[tokio::test]
async fn c5_nlt() {
    case("5 not <", PS, "not (a < 5i32)", "[3, 0]", "[v, w]", PV).await
}
#[tokio::test]
async fn c5_gt() {
    case("5 >", PS, "a > 5i32", "[3, 0]", "[v, w]", PV).await
}
#[tokio::test]
async fn c4f_base() {
    case(
        "4 fixed baseline",
        "f(${a:FixedPoint})",
        "true",
        "[1.25p2, 0]",
        "[v, w]",
        "f(${v})",
    )
    .await
}
#[tokio::test]
async fn c4f_eq() {
    case(
        "4 fixed == same scale",
        "f(${a:FixedPoint})",
        "a == 1.25p2",
        "[1.25p2, 0]",
        "[v, w]",
        "f(${v})",
    )
    .await
}
#[tokio::test]
async fn c4f_lt() {
    case(
        "4 fixed < same scale true",
        "f(${a:FixedPoint})",
        "a < 1.50p2",
        "[1.25p2, 0]",
        "[v, w]",
        "f(${v})",
    )
    .await
}
#[tokio::test]
async fn c4f_nlt() {
    case(
        "4 not fixed < same scale",
        "f(${a:FixedPoint})",
        "not (a < 1.50p2)",
        "[1.25p2, 0]",
        "[v, w]",
        "f(${v})",
    )
    .await
}
#[tokio::test]
async fn c4f_gt() {
    case(
        "4 fixed > same scale",
        "f(${a:FixedPoint})",
        "a > 1.50p2",
        "[1.25p2, 0]",
        "[v, w]",
        "f(${v})",
    )
    .await
}
#[tokio::test]
async fn c4f_two() {
    case(
        "4 fixed < two scales",
        "f(${a:FixedPoint})",
        "a < 1.5p1",
        "[1.25p2, 0]",
        "[v, w]",
        "f(${v})",
    )
    .await
}
#[tokio::test]
async fn c4f_ntwo() {
    case(
        "4 not fixed < two scales",
        "f(${a:FixedPoint})",
        "not (a < 1.5p1)",
        "[1.25p2, 0]",
        "[v, w]",
        "f(${v})",
    )
    .await
}
#[tokio::test]
async fn c4f_eqtwo() {
    case(
        "4 fixed == two scales",
        "f(${a:FixedPoint})",
        "a == 1.5p1",
        "[1.50p2, 0]",
        "[v, w]",
        "f(${v})",
    )
    .await
}
#[tokio::test]
async fn c4f_neqtwo() {
    case(
        "4 fixed != two scales",
        "f(${a:FixedPoint})",
        "a != 1.5p1",
        "[1.50p2, 0]",
        "[v, w]",
        "f(${v})",
    )
    .await
}

async fn ordered(sort: &str, carrier: &str, low: &str, high: &str) {
    let theory = format!(
        r#"Theory K() {{ Types {{ noadmit {sort} = {carrier}; E; }} Exports {{ E; }}
           Terms {{ C . x:{sort} |- "c(" x ")" : E; }} }}"#
    );
    let mut line = format!("KIND {sort}:");
    for (name, guard) in [
        ("low < high", format!("a < {high}")),
        ("low > high", format!("a > {high}")),
        ("not (low < high)", format!("not (a < {high})")),
        ("low <= high", format!("a <= {high}")),
        ("low == low", format!("a == {low}")),
    ] {
        let mut pair = Pair::new().await;
        pair.checkpoints = true;
        let install = format!(
            r#"new install(`rho:f1r3lang:theory:install`), ack in {{
                 install!("K", "{}".hexToBytes(), *ack) | for (@_ <- ack) {{ Nil }}
               }}"#,
            hex(theory.as_bytes())
        );
        pair.step(&install, INSTALL_SEED, &[]).await;
        let source = format!(
            "new s : K in {{ for (@K:E`c(${{a:{sort}}})` <- s where {guard}) {{ @\"{FIRED}\"!(true) }} | \
             match {low} {{ v => s!(K:E`c(${{v}})`) }} }}"
        );
        let played = pair.attempt(&source, 2, &[]).await;
        line += &format!(
            " [{name}: fired {} charge {:?} errors {}]",
            pair.fired().await,
            played
                .charges
                .iter()
                .map(|charge| charge.phlo)
                .collect::<Vec<_>>(),
            played.errors.len()
        );
    }
    println!("{line}");
}

#[tokio::test]
async fn k_int() {
    ordered("Int", "i64", "3", "5").await
}
#[tokio::test]
async fn k_fixed() {
    ordered("FixedPoint", "Fixed", "1.25p2", "1.50p2").await
}
#[tokio::test]
async fn k_bigint() {
    ordered("BigInt", "BigInt", "3n", "5n").await
}
#[tokio::test]
async fn k_bigrat() {
    ordered("BigRat", "BigRat", "3r", "5r").await
}
#[tokio::test]
async fn k_float64() {
    ordered("Float64", "f64", "1.5f64", "2.5f64").await
}
#[tokio::test]
async fn k_float32() {
    ordered("Float32", "f32", "1.5f32", "2.5f32").await
}
#[tokio::test]
async fn k_int32() {
    ordered("Int32", "i32", "3i32", "5i32").await
}
#[tokio::test]
async fn k_uint8() {
    ordered("UInt8", "u8", "3u8", "5u8").await
}
#[tokio::test]
async fn k_uint64() {
    ordered("UInt64", "u64", "3u64", "5u64").await
}
#[tokio::test]
async fn k_string() {
    ordered("String", "String", "\"ab\"", "\"cd\"").await
}
#[tokio::test]
async fn k_bool() {
    ordered("Bool", "bool", "false", "true").await
}
