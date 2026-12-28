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
use rholang::rust::interpreter::test_utils::resources::{replay_charged, with_runtime};
use rspace_plus_plus::rspace::guard_pass::{GuardBudget, GuardWork};
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::r#match::Match;
use rspace_plus_plus::rspace::rspace::RSpace;
use rspace_plus_plus::rspace::search_charge::GuardSize;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use rspace_plus_plus::rspace::trace::event::{Event, GuardCharge, IOEvent};
use rspace_plus_plus::rspace::trace::Log;

const THEORY: &str = r#"
Theory W() {
  Types { E; }
  Exports { E; }
  Terms {
    A . |- "a" : E;
    B . |- "b" : E;
    Wrap . e:E |- "w" "(" e ")" : E;
    Both . l:E, r:E |- "p" "(" l "," r ")" : E;
    Num . n:Int |- "n" "(" n ")" : E;
  }
}
"#;

async fn run(runtime: &RhoRuntimeImpl, source: &str, seed: u8) -> Vec<String> {
    match runtime
        .evaluate(
            source,
            Cost::create(i64::MAX, "two binds".to_string()),
            HashMap::new(),
            Blake2b512Random::create_from_bytes(&[seed; 32]),
        )
        .await
    {
        Ok(result) => result.errors.iter().map(ToString::to_string).collect(),
        Err(error) => vec![format!("REFUSED {error}")],
    }
}

async fn fired(runtime: &RhoRuntimeImpl) -> usize {
    runtime
        .get_data(&RhoString::create_par("fired".to_string()))
        .await
        .len()
}

async fn case(receipt: &str, sends: &str) -> (Vec<String>, usize) {
    let mut seen = (Vec::new(), 0);
    let slot = &mut seen;
    with_runtime("two-bind-forms-", |runtime| async move {
        let hex: String = THEORY.bytes().map(|byte| format!("{byte:02x}")).collect();
        let installed = run(
            &runtime,
            &format!(
                r#"new install(`rho:f1r3lang:theory:install`), ack in {{
                     install!("W", "{hex}".hexToBytes(), *ack) | for (@_ <- ack) {{ Nil }}
                   }}"#
            ),
            1,
        )
        .await;
        assert!(installed.is_empty(), "{installed:?}");
        let errors = run(
            &runtime,
            &format!("new s : W, t : W, u : W in {{ {receipt} | {sends} }}"),
            2,
        )
        .await;
        *slot = (errors, fired(&runtime).await);
    })
    .await;
    seen
}

const FIRE: &str = "{ @\"fired\"!(true) }";

fn forms() -> Vec<(&'static str, String, &'static str, &'static str)> {
    let c = "@W:E`${c}`";
    let d = "@W:E`${d}`";
    let e = "@W:E`${e}`";
    let wrap = "(W:E`w(${_})`)";
    vec![
        ("one bind", format!("for ({c} <- s where c matches {wrap}) {FIRE}"), "s!(W:E`w(a)`)", "s!(W:E`a`)"),
        ("; condition on the second, of the second", format!("for ({c} <- s ; {d} <- t where d matches {wrap}) {FIRE}"), "s!(W:E`a`) | t!(W:E`w(a)`)", "s!(W:E`a`) | t!(W:E`a`)"),
        ("; untyped first, condition on the second", format!("for (@x <- @\"plain\" ; {d} <- t where d matches {wrap}) {FIRE}"), "@\"plain\"!(0) | t!(W:E`w(a)`)", "@\"plain\"!(0) | t!(W:E`a`)"),
        ("; condition on the first, nothing of the second", format!("for ({c} <- s where c matches {wrap} ; {d} <- t) {FIRE}"), "s!(W:E`w(a)`) | t!(W:E`a`)", "s!(W:E`a`) | t!(W:E`a`)"),
        ("; condition on the second, subject bound by the first", format!("for ({c} <- s ; {d} <- t where c matches {wrap}) {FIRE}"), "s!(W:E`w(a)`) | t!(W:E`a`)", "s!(W:E`a`) | t!(W:E`a`)"),
        ("; condition on the second, template uses the first", format!("for ({c} <- s ; {d} <- t where d matches (W:E`w(${{c}})`)) {FIRE}"), "s!(W:E`a`) | t!(W:E`w(a)`)", "s!(W:E`a`) | t!(W:E`w(b)`)"),
        ("& condition of the second", format!("for ({c} <- s & {d} <- t where d matches {wrap}) {FIRE}"), "s!(W:E`a`) | t!(W:E`w(a)`)", "s!(W:E`a`) | t!(W:E`a`)"),
        ("& condition of the first", format!("for ({c} <- s & {d} <- t where c matches {wrap}) {FIRE}"), "s!(W:E`w(a)`) | t!(W:E`a`)", "s!(W:E`a`) | t!(W:E`a`)"),
        ("& template uses the other bind", format!("for ({c} <- s & {d} <- t where d matches (W:E`w(${{c}})`)) {FIRE}"), "s!(W:E`a`) | t!(W:E`w(a)`)", "s!(W:E`a`) | t!(W:E`w(b)`)"),
        ("nested by hand, condition of the inner", format!("for ({c} <- s) {{ for ({d} <- t where d matches {wrap}) {FIRE} }}"), "s!(W:E`a`) | t!(W:E`w(a)`)", "s!(W:E`a`) | t!(W:E`a`)"),
        ("nested by hand, subject bound by the outer", format!("for ({c} <- s) {{ for ({d} <- t where c matches {wrap}) {FIRE} }}"), "s!(W:E`w(a)`) | t!(W:E`a`)", "s!(W:E`a`) | t!(W:E`a`)"),
        ("nested by hand, template uses the outer", format!("for ({c} <- s) {{ for ({d} <- t where d matches (W:E`w(${{c}})`)) {FIRE} }}"), "s!(W:E`a`) | t!(W:E`w(a)`)", "s!(W:E`a`) | t!(W:E`w(b)`)"),
        ("three binds, condition on the third", format!("for ({c} <- s ; {d} <- t ; {e} <- u where e matches {wrap}) {FIRE}"), "s!(W:E`a`) | t!(W:E`a`) | u!(W:E`w(a)`)", "s!(W:E`a`) | t!(W:E`a`) | u!(W:E`a`)"),
        ("three binds, condition on the second", format!("for ({c} <- s ; {d} <- t where d matches {wrap} ; {e} <- u) {FIRE}"), "s!(W:E`a`) | t!(W:E`w(a)`) | u!(W:E`a`)", "s!(W:E`a`) | t!(W:E`a`) | u!(W:E`a`)"),
        ("three binds, third's template uses the first", format!("for ({c} <- s ; {d} <- t ; {e} <- u where e matches (W:E`w(${{c}})`)) {FIRE}"), "s!(W:E`a`) | t!(W:E`b`) | u!(W:E`w(a)`)", "s!(W:E`a`) | t!(W:E`b`) | u!(W:E`w(b)`)"),
        ("persistent second", format!("for ({c} <- s ; {d} <= t where d matches {wrap}) {FIRE}"), "s!(W:E`a`) | t!(W:E`w(a)`)", "s!(W:E`a`) | t!(W:E`a`)"),
        ("persistent first", format!("for ({c} <= s ; {d} <- t where d matches {wrap}) {FIRE}"), "s!(W:E`a`) | t!(W:E`w(a)`)", "s!(W:E`a`) | t!(W:E`a`)"),
        ("peek second", format!("for ({c} <- s ; {d} <<- t where d matches {wrap}) {FIRE}"), "s!(W:E`a`) | t!(W:E`w(a)`)", "s!(W:E`a`) | t!(W:E`a`)"),
        ("peek first", format!("for ({c} <<- s ; {d} <- t where d matches {wrap}) {FIRE}"), "s!(W:E`a`) | t!(W:E`w(a)`)", "s!(W:E`a`) | t!(W:E`a`)"),
        ("; typed first, body uses both", format!("for ({c} <- s ; {d} <- t where d matches {wrap}) {{ @\"fired\"!(true) | s!(W:E`${{c}}`) | t!(W:E`${{d}}`) }}"), "s!(W:E`a`) | t!(W:E`w(a)`)", "s!(W:E`a`) | t!(W:E`a`)"),
        ("; first channel is a name the outer binds", format!("for (@x <- @\"plain\" ; {d} <- t where d matches {wrap}) {{ @\"fired\"!(x) }}"), "@\"plain\"!(0) | t!(W:E`w(a)`)", "@\"plain\"!(0) | t!(W:E`a`)"),
        ("one bind, persistent", format!("for ({c} <= s where c matches {wrap}) {FIRE}"), "s!(W:E`w(a)`)", "s!(W:E`a`)"),
        ("one bind, peek", format!("for ({c} <<- s where c matches {wrap}) {FIRE}"), "s!(W:E`w(a)`)", "s!(W:E`a`)"),
        ("; subject bound by the first, template uses the second", format!("for ({c} <- s ; {d} <- t where c matches (W:E`w(${{d}})`)) {FIRE}"), "s!(W:E`w(a)`) | t!(W:E`a`)", "s!(W:E`w(a)`) | t!(W:E`b`)"),
        ("; persistent second, subject bound by the first", format!("for ({c} <- s ; {d} <= t where c matches {wrap}) {FIRE}"), "s!(W:E`w(a)`) | t!(W:E`a`)", "s!(W:E`a`) | t!(W:E`a`)"),
        ("; peek second, template uses the first", format!("for ({c} <- s ; {d} <<- t where d matches (W:E`w(${{c}})`)) {FIRE}"), "s!(W:E`a`) | t!(W:E`w(a)`)", "s!(W:E`a`) | t!(W:E`w(b)`)"),
        ("three binds, third's subject bound by the first", format!("for ({c} <- s ; {d} <- t ; {e} <- u where c matches {wrap}) {FIRE}"), "s!(W:E`w(a)`) | t!(W:E`a`) | u!(W:E`a`)", "s!(W:E`a`) | t!(W:E`a`) | u!(W:E`a`)"),
        ("three binds, third's template uses the first and the second", format!("for ({c} <- s ; {d} <- t ; {e} <- u where e matches (W:E`p(${{c}},${{d}})`)) {FIRE}"), "s!(W:E`a`) | t!(W:E`b`) | u!(W:E`p(a,b)`)", "s!(W:E`a`) | t!(W:E`b`) | u!(W:E`p(b,a)`)"),
        ("three binds, second's subject bound by the first", format!("for ({c} <- s ; {d} <- t where c matches {wrap} ; {e} <- u) {FIRE}"), "s!(W:E`w(a)`) | t!(W:E`a`) | u!(W:E`a`)", "s!(W:E`a`) | t!(W:E`a`) | u!(W:E`a`)"),
        ("nested by hand under a new, subject bound by the outer", format!("for ({c} <- s) {{ new x in {{ for ({d} <- t where c matches {wrap}) {FIRE} }} }}"), "s!(W:E`w(a)`) | t!(W:E`a`)", "s!(W:E`a`) | t!(W:E`a`)"),
        ("nested by hand, three deep, template uses the outermost", format!("for ({c} <- s) {{ for ({d} <- t) {{ for ({e} <- u where e matches (W:E`w(${{c}})`)) {FIRE} }} }}"), "s!(W:E`a`) | t!(W:E`b`) | u!(W:E`w(a)`)", "s!(W:E`a`) | t!(W:E`b`) | u!(W:E`w(b)`)"),
        ("; the second bind takes the name of the first", format!("for ({c} <- s ; {c} <- t where c matches {wrap}) {FIRE}"), "s!(W:E`a`) | t!(W:E`w(a)`)", "s!(W:E`w(a)`) | t!(W:E`a`)"),
    ]
}

const REACHING_BACK: [&str; 14] = [
    "; condition on the second, subject bound by the first",
    "; condition on the second, template uses the first",
    "nested by hand, subject bound by the outer",
    "nested by hand, template uses the outer",
    "three binds, third's template uses the first",
    "; subject bound by the first, template uses the second",
    "; persistent second, subject bound by the first",
    "; peek second, template uses the first",
    "three binds, third's subject bound by the first",
    "three binds, third's template uses the first and the second",
    "three binds, second's subject bound by the first",
    "nested by hand under a new, subject bound by the outer",
    "nested by hand, three deep, template uses the outermost",
    "; the second bind takes the name of the first",
];

#[test]
fn the_forms_that_reach_back_are_among_the_forms() {
    let forms = forms();
    for name in REACHING_BACK {
        assert!(forms.iter().any(|form| form.0 == name), "{name}");
    }
}

#[tokio::test]
async fn every_form_fires_when_its_condition_holds_and_not_when_it_does_not() {
    for (name, receipt, holds, does_not_hold) in forms() {
        assert_eq!(
            case(&receipt, holds).await,
            (Vec::new(), 1),
            "{name}, the condition holds"
        );
        assert_eq!(
            case(&receipt, does_not_hold).await,
            (Vec::new(), 0),
            "{name}, the condition does not hold"
        );
    }
}

#[tokio::test]
async fn a_variable_bound_nowhere_is_refused_as_before() {
    let sends = "s!(W:E`a`) | t!(W:E`w(a)`)";
    let receipts = [
        format!("for (@W:E`${{c}}` <- s ; @W:E`${{d}}` <- t where d matches (W:E`w(${{z}})`)) {FIRE}"),
        format!("for (@W:E`${{c}}` <- s) {{ for (@W:E`${{d}}` <- t where d matches (W:E`w(${{z}})`)) {FIRE} }}"),
        format!("for (@W:E`${{d}}` <- t where d matches (W:E`w(${{z}})`)) {FIRE}"),
    ];
    for receipt in &receipts {
        let (errors, fired) = case(receipt, sends).await;
        assert_eq!(fired, 0, "{receipt}");
        assert_eq!(errors.len(), 1, "{receipt}: {errors:?}");
        assert!(
            errors[0].contains(
                "Theory error: where-condition: z is not bound by the receive (theory W, type E,"
            ),
            "{receipt}: {errors:?}"
        );
    }
}

#[tokio::test]
async fn a_variable_an_enclosing_new_rebinds_is_not_the_earlier_bind_s() {
    let receipt = format!(
        "for (@W:E`${{c}}` <- s) {{ new c in {{ for (@W:E`${{d}}` <- t where d matches (W:E`w(${{c}})`)) {FIRE} }} }}"
    );
    let (errors, fired) = case(&receipt, "s!(W:E`a`) | t!(W:E`w(a)`)").await;
    assert_eq!(fired, 0);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].contains(
            "Theory error: where-condition: c is not bound by the receive (theory W, type E,"
        ),
        "{errors:?}"
    );
}

#[tokio::test]
async fn a_bare_variable_on_a_typed_channel_is_refused_as_before() {
    let wrap = "(W:E`w(${_})`)";
    let receipts = [
        format!("for (@a <- @\"plain\" ; c <- t where c matches {wrap}) {FIRE}"),
        format!("for (c <- t where c matches {wrap}) {FIRE}"),
    ];
    for receipt in &receipts {
        let (errors, fired) = case(receipt, "@\"plain\"!(0) | t!(W:E`w(a)`)").await;
        assert_eq!(fired, 0);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(
            errors[0].contains("Sort error (rule 3): a receive on `t` binds the bare variable `c`"),
            "{errors:?}"
        );
    }
}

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

fn phlo() -> Cost { Cost::create(100_000_000, "two binds".to_string()) }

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
    cost: i64,
    errors: Vec<String>,
    charges: Vec<GuardCharge>,
    work: u64,
    comms: usize,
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
            cost,
            errors,
            charges: charges(&log),
            work,
            comms: log
                .iter()
                .filter(|event| matches!(event, Event::Comm(_)))
                .count(),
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
            .get_data(&RhoString::create_par("fired".to_string()))
            .await
            .len()
    }

    async fn installed() -> Pair {
        let mut pair = Pair::new().await;
        let hex: String = THEORY.bytes().map(|byte| format!("{byte:02x}")).collect();
        pair.step(
            &format!(
                r#"new install(`rho:f1r3lang:theory:install`), ack in {{
                     install!("W", "{hex}".hexToBytes(), *ack) | for (@_ <- ack) {{ Nil }}
                   }}"#
            ),
            1,
            &[],
        )
        .await;
        pair
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn play_and_replay_agree_on_every_form() {
    for (name, receipt, holds, does_not_hold) in forms() {
        for (sends, fires) in [(holds, 1), (does_not_hold, 0)] {
            let mut pair = Pair::installed().await;
            let played = pair
                .attempt(
                    &format!("new s : W, t : W, u : W in {{ {receipt} | {sends} }}"),
                    2,
                    &[],
                )
                .await;
            assert_eq!(played.errors, Vec::<String>::new(), "{name}");
            assert_eq!(pair.fired().await, fires, "{name}, {sends}");
            println!(
                "PHLO {name} | fires {fires} | deploy {} | guard charges {:?}",
                played.cost,
                played
                    .charges
                    .iter()
                    .map(|charge| charge.phlo)
                    .collect::<Vec<_>>()
            );
        }
    }
}

fn on(trigger: &str, process: &str) -> String {
    format!(r#"for (_ <- @"{trigger}") {{ {process} }}"#)
}

fn pull(trigger: &str) -> String { format!(r#"@"{trigger}"!(Nil)"#) }

fn waiting(receipt: &str, first: &str, second: &str, other: &str) -> String {
    [
        receipt.to_string(),
        on("first", first),
        on("second", second),
        on("other", other),
    ]
    .join(" | ")
}

struct Arrivals {
    stored: Played,
    first: Played,
    second: Played,
    other: Played,
    fired: usize,
}

async fn arrivals(receipt: &str, first: &str, second: &str, other: &str) -> Arrivals {
    let mut pair = Pair::installed().await;
    let program = format!(
        "new s : W, t : W, t1 in {{ {} }}",
        waiting(receipt, first, second, other)
    );
    let stored = pair.step(&program, 2, &[]).await;
    let first = pair.step(&pull("first"), 3, &[]).await;
    let second = pair.step(&pull("second"), 4, &[]).await;
    assert_eq!(pair.fired().await, 0, "{receipt}");
    let other = pair.step(&pull("other"), 5, &[]).await;
    Arrivals {
        stored,
        first,
        second,
        other,
        fired: pair.fired().await,
    }
}

const C: &str = "@W:E`${c}`";
const D: &str = "@W:E`${d}`";
const WRAPPED: &str = "(W:E`w(${_})`)";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_condition_that_reaches_back_is_decided_when_the_later_datum_arrives() {
    let today = arrivals(
        &format!("for ({C} <- s ; {D} <= t where d matches {WRAPPED}) {FIRE}"),
        "s!(W:E`b`)",
        "t!(W:E`a`)",
        "t!(W:E`w(a)`)",
    )
    .await;
    let subject = arrivals(
        &format!("for ({C} <- s ; {D} <= t where c matches (W:E`w(${{d}})`)) {FIRE}"),
        "s!(W:E`w(a)`)",
        "t!(W:E`b`)",
        "t!(W:E`a`)",
    )
    .await;
    let template = arrivals(
        &format!("for ({C} <- s ; {D} <= t where d matches (W:E`w(${{c}})`)) {FIRE}"),
        "s!(W:E`a`)",
        "t!(W:E`w(b)`)",
        "t!(W:E`w(a)`)",
    )
    .await;
    let subject_in_a_join = arrivals(
        &format!("for ({C} <= s & {D} <= t where c matches (W:E`w(${{d}})`)) {FIRE}"),
        "s!(W:E`w(a)`)",
        "t!(W:E`b`)",
        "t!(W:E`a`)",
    )
    .await;
    let template_in_a_join = arrivals(
        &format!("for ({C} <= s & {D} <= t where d matches (W:E`w(${{c}})`)) {FIRE}"),
        "s!(W:E`a`)",
        "t!(W:E`w(b)`)",
        "t!(W:E`w(a)`)",
    )
    .await;
    for (name, seen, join) in [
        ("today", &today, &today),
        ("subject", &subject, &subject_in_a_join),
        ("template", &template, &template_in_a_join),
    ] {
        assert!(seen.stored.charges.is_empty(), "{name}");
        assert_eq!(
            seen.first.comms, 2,
            "{name}: the trigger and the earlier bind"
        );
        assert!(
            seen.first.charges.is_empty(),
            "{name}: the earlier bind decides nothing"
        );
        assert_eq!(seen.second.comms, 1, "{name}: only the trigger");
        assert_eq!(seen.second.charges.len(), 1, "{name}");
        assert!(!seen.second.charges[0].starved, "{name}");
        assert_eq!(
            seen.other.comms, 2,
            "{name}: the trigger and the later bind"
        );
        assert_eq!(seen.other.charges.len(), 1, "{name}");
        assert_eq!(join.second.charges.len(), 1, "{name}");
        assert_eq!(join.other.charges.len(), 1, "{name}");
        assert_eq!(
            seen.second.charges[0].phlo, join.second.charges[0].phlo,
            "{name}: the check that does not hold costs what it costs in a join"
        );
        assert_eq!(
            seen.other.charges[0].phlo, join.other.charges[0].phlo,
            "{name}: the check that holds costs what it costs in a join"
        );
        assert_eq!(seen.fired, 1, "{name}");
        for played in [&seen.stored, &seen.first, &seen.second, &seen.other] {
            assert_eq!(played.work, 0, "{name}: with no membrane the deploy pays");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_condition_that_reaches_back_costs_what_the_same_check_costs_on_one_bind() {
    let one = arrivals(
        &format!("for ({C} <= s where c matches {WRAPPED}) {FIRE}"),
        "Nil",
        "s!(W:E`a`)",
        "s!(W:E`w(a)`)",
    )
    .await;
    let does_not_hold = arrivals(
        &format!("for ({C} <- s ; {D} <= t where c matches {WRAPPED}) {FIRE}"),
        "s!(W:E`a`)",
        "t!(W:E`b`)",
        "Nil",
    )
    .await;
    assert_eq!(does_not_hold.second.charges.len(), 1);
    assert!(one.second.charges[0].phlo > 0 && one.other.charges[0].phlo > 0);
    assert_eq!(
        does_not_hold.second.charges[0].phlo,
        one.second.charges[0].phlo
    );
    let mut pair = Pair::installed().await;
    let program = format!(
        "new s : W, t : W in {{ {} }}",
        waiting(
            &format!("for ({C} <- s ; {D} <= t where c matches {WRAPPED}) {FIRE}"),
            "s!(W:E`w(a)`)",
            "t!(W:E`b`)",
            "Nil"
        )
    );
    pair.step(&program, 2, &[]).await;
    pair.step(&pull("first"), 3, &[]).await;
    let holds = pair.step(&pull("second"), 4, &[]).await;
    assert_eq!(pair.fired().await, 1);
    assert_eq!(holds.charges.len(), 1);
    assert_eq!(holds.charges[0].phlo, one.other.charges[0].phlo);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_condition_that_reaches_back_under_a_membrane_is_charged_to_its_seal() {
    let today = arrivals(
        &format!("for ({C} <- s ; {D} <= t where {{% d matches {WRAPPED} %}}[t1]) {FIRE}"),
        "s!(W:E`b`)",
        "t!(W:E`a`)",
        "t!(W:E`w(a)`)",
    )
    .await;
    let reaching = arrivals(
        &format!("for ({C} <- s ; {D} <= t where {{% d matches (W:E`w(${{c}})`) %}}[t1]) {FIRE}"),
        "s!(W:E`a`)",
        "t!(W:E`w(b)`)",
        "t!(W:E`w(a)`)",
    )
    .await;
    for (name, seen) in [("today", &today), ("reaching back", &reaching)] {
        assert_eq!(seen.first.work, 0, "{name}");
        assert_eq!(seen.second.charges.len(), 1, "{name}");
        assert_eq!(
            seen.second.work, seen.second.charges[0].phlo as u64,
            "{name}: the seal t1 pays for the check"
        );
        assert_eq!(seen.other.charges.len(), 1, "{name}");
        assert_eq!(seen.other.work, seen.other.charges[0].phlo as u64, "{name}");
        assert_eq!(seen.fired, 1, "{name}");
    }
    let subject = arrivals(
        &format!("for ({C} <- s ; {D} <= t where {{% c matches {WRAPPED} %}}[t1]) {FIRE}"),
        "s!(W:E`a`)",
        "t!(W:E`b`)",
        "Nil",
    )
    .await;
    assert_eq!(subject.first.work, 0);
    assert_eq!(subject.second.charges.len(), 1);
    assert!(subject.second.charges[0].phlo > 0);
    assert_eq!(
        subject.second.work, subject.second.charges[0].phlo as u64,
        "the seal t1 pays for the check"
    );
    assert_eq!(subject.second.charges[0].phlo, today.second.charges[0].phlo);
}

struct CommitsAnything;

impl Match<BindPattern, ListParWithRandom, TaggedContinuation> for CommitsAnything {
    fn get(&self, p: &BindPattern, a: &ListParWithRandom) -> Option<ListParWithRandom> {
        Matcher.get(p, a)
    }

    fn pattern_size(&self, p: &BindPattern) -> usize { Matcher.pattern_size(p) }

    fn data_size(&self, a: &ListParWithRandom) -> usize { Matcher.data_size(a) }

    fn guard_size(&self, k: &TaggedContinuation) -> Option<GuardSize> { Matcher.guard_size(k) }

    fn check_commit(&self, _k: &TaggedContinuation, _matched: &[ListParWithRandom]) -> bool { true }

    fn admits_waiting(&self, k: &TaggedContinuation) -> bool { Matcher.admits_waiting(k) }

    fn charges_guard(&self, k: &TaggedContinuation) -> bool { Matcher.charges_guard(k) }

    fn guard_budget(&self, k: &TaggedContinuation) -> GuardBudget { Matcher.guard_budget(k) }

    fn guard_charge(&self, k: &TaggedContinuation, phlo: i64) -> bool {
        Matcher.guard_charge(k, phlo)
    }

    fn is_starved(&self, k: &TaggedContinuation) -> bool { Matcher.is_starved(k) }

    fn marked_starved(&self, k: &TaggedContinuation, starved: bool) -> Option<TaggedContinuation> {
        Matcher.marked_starved(k, starved)
    }

    fn guard_work(
        &self,
        k: &TaggedContinuation,
        matched: &[ListParWithRandom],
        budget: i64,
    ) -> Option<GuardWork> {
        Matcher.guard_work(k, matched, budget)
    }
}

async fn leader_and_follower(
    honest_leader: bool,
    recorded: bool,
) -> (RhoRuntimeImpl, RhoRuntimeImpl) {
    let mut kvm = InMemoryStoreManager::new();
    let stores = kvm.r_space_stores().await.unwrap();
    let (space, _) = if honest_leader {
        Space::create_with_replay(stores.clone(), Arc::new(Box::new(Matcher))).unwrap()
    } else {
        Space::create_with_replay(stores.clone(), Arc::new(Box::new(CommitsAnything))).unwrap()
    };
    let (_, replay) = Space::create_with_replay(stores, Arc::new(Box::new(Matcher))).unwrap();
    let leader = create_rho_runtime(
        space,
        Arc::new(HashMap::new()),
        true,
        &mut Vec::new(),
        ExternalServices::noop(),
    )
    .await
    .expect("the leader runtime starts");
    let follower = create_replay_rho_runtime(
        replay,
        Arc::new(HashMap::new()),
        true,
        &mut Vec::new(),
        ExternalServices::noop(),
    )
    .await
    .expect("the follower runtime starts");
    for runtime in [&leader, &follower] {
        runtime.cost.set(Cost::unsafe_max());
        runtime.set_seal_records(recorded);
    }
    (leader, follower)
}

async fn deploy(runtime: &RhoRuntimeImpl, term: &str, seed: u8) {
    runtime
        .set_deploy_data(DeployData {
            timestamp: 1,
            deployer_id: PublicKey::from_bytes(&ALICE),
            deploy_id: vec![seed],
            cosigners: vec![],
            phlo_price: 0,
            phlo_limit: 0,
        })
        .await;
    let result = runtime
        .evaluate(
            term,
            Cost::unsafe_max(),
            env(&[]),
            Blake2b512Random::create_from_bytes(&[seed; 32]),
        )
        .await
        .expect("the deploy evaluates");
    assert!(
        result.errors.is_empty(),
        "deploy errors: {:?}",
        result.errors
    );
}

struct Replayed {
    leader_fired: usize,
    follower_fired: usize,
    refusal: Option<String>,
    same_root: bool,
}

async fn play_then_replay(
    honest_leader: bool,
    recorded: bool,
    receipt: &str,
    sends: &str,
) -> Replayed {
    let (mut leader, mut follower) = leader_and_follower(honest_leader, recorded).await;
    let before = leader.create_checkpoint().await;
    let hex: String = THEORY.bytes().map(|byte| format!("{byte:02x}")).collect();
    let deploys = [
        format!(
            r#"new install(`rho:f1r3lang:theory:install`), ack in {{
                 install!("W", "{hex}".hexToBytes(), *ack) | for (@_ <- ack) {{ Nil }}
               }}"#
        ),
        format!("new s : W, t : W, u : W in {{ {receipt} | {sends} }}"),
    ];
    for (index, term) in deploys.iter().enumerate() {
        deploy(&leader, term, index as u8 + 1).await;
    }
    let leader_fired = fired(&leader).await;
    let played = leader.create_checkpoint().await;

    follower.reset(&before.root).await.unwrap();
    follower.rig(played.log).await.unwrap();
    for (index, term) in deploys.iter().enumerate() {
        deploy(&follower, term, index as u8 + 1).await;
    }
    let refusal = follower
        .check_replay_data()
        .await
        .err()
        .map(|error| format!("{error:?}"));
    let follower_fired = fired(&follower).await;
    let same_root = match refusal {
        None => follower.create_checkpoint().await.root == played.root,
        Some(_) => false,
    };
    Replayed {
        leader_fired,
        follower_fired,
        refusal,
        same_root,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn replay_refuses_a_recorded_comm_whose_condition_does_not_hold() {
    let forms = forms();
    for name in REACHING_BACK {
        let (_, receipt, holds, does_not_hold) = forms
            .iter()
            .find(|form| form.0 == name)
            .expect("the form is among the forms");
        for recorded in [false, true] {
            let outcome = play_then_replay(false, recorded, receipt, does_not_hold).await;
            assert_eq!(
                outcome.leader_fired, 1,
                "{name}: the leader that commits anything records the COMM"
            );
            assert_eq!(
                outcome.follower_fired, 0,
                "{name}: replay does not make the COMM"
            );
            let refusal = outcome.refusal.expect("replay refuses the log");
            assert!(refusal.contains("UnusedCommEvent"), "{name}: {refusal}");
            assert!(!outcome.same_root, "{name}");

            let outcome = play_then_replay(true, recorded, receipt, does_not_hold).await;
            assert_eq!(
                (outcome.leader_fired, outcome.follower_fired),
                (0, 0),
                "{name}"
            );
            assert_eq!(outcome.refusal, None, "{name}");
            assert!(outcome.same_root, "{name}");

            for honest_leader in [true, false] {
                let outcome = play_then_replay(honest_leader, recorded, receipt, holds).await;
                assert_eq!(
                    (outcome.leader_fired, outcome.follower_fired),
                    (1, 1),
                    "{name}"
                );
                assert_eq!(outcome.refusal, None, "{name}");
                assert!(outcome.same_root, "{name}");
            }
        }
    }
}

const REGEX: &str = include_str!("f1r3lang_oslf/regex_nullable.theory");

async fn two_binds(between: &str, second: &str) -> (Vec<String>, usize) {
    two_binds_testing(between, second, "c", "d").await
}

async fn two_binds_testing(
    between: &str,
    second: &str,
    subject: &str,
    hole: &str,
) -> (Vec<String>, usize) {
    let mut seen = (Vec::new(), 0);
    let slot = &mut seen;
    with_runtime("two-bind-condition-", |runtime| async move {
        let hex: String = REGEX.bytes().map(|byte| format!("{byte:02x}")).collect();
        let installed = run(
            &runtime,
            &format!(
                r#"new install(`rho:f1r3lang:theory:install`), ack in {{
                     install!("RegexNullable", "{hex}".hexToBytes(), *ack) | for (@_ <- ack) {{ Nil }}
                   }}"#
            ),
            1,
        )
        .await;
        assert!(installed.is_empty(), "{installed:?}");
        let errors = run(
            &runtime,
            &format!(
                "new s : RegexNullable, t : RegexNullable in {{ \
                 for (@RegexNullable:Pattern`${{c}}` <- s {between} \
                 @RegexNullable:Pattern`${{d}}` <- t \
                 where {subject} matches (RegexNullable:Pattern`${{{hole}}}`)) {{ @\"fired\"!(true) }} | \
                 s!(RegexNullable:Pattern`.`) | t!(RegexNullable:Pattern`{second}`) }}"
            ),
            2,
        )
        .await;
        *slot = (errors, fired(&runtime).await);
    })
    .await;
    seen
}

#[tokio::test]
async fn a_condition_may_use_a_variable_the_other_bind_of_a_join_binds() {
    assert_eq!(two_binds("&", ".").await, (Vec::new(), 1));
    assert_eq!(two_binds("&", ".*").await, (Vec::new(), 0));
}

#[tokio::test]
async fn a_condition_may_use_a_variable_an_earlier_bind_binds() {
    assert_eq!(two_binds(";", ".").await, (Vec::new(), 1));
    assert_eq!(two_binds(";", ".*").await, (Vec::new(), 0));
}

#[tokio::test]
async fn a_condition_s_template_may_use_a_variable_an_earlier_bind_binds() {
    assert_eq!(two_binds_testing(";", ".", "d", "c").await, (Vec::new(), 1));
    assert_eq!(
        two_binds_testing(";", ".*", "d", "c").await,
        (Vec::new(), 0)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_receive_that_reaches_back_costs_each_deploy_what_its_twin_costs() {
    let mut seen = Vec::new();
    for receipt in [
        format!("for ({C} <- s ; {D} <= t where d matches {WRAPPED}) {FIRE}"),
        format!("for ({C} <- s ; {D} <= t where c matches {WRAPPED}) {FIRE}"),
    ] {
        let mut pair = Pair::installed().await;
        let program = format!(
            "new s : W, t : W in {{ {} }}",
            waiting(&receipt, "s!(W:E`w(a)`)", "t!(W:E`w(a)`)", "Nil")
        );
        let stored = pair.step(&program, 2, &[]).await.cost;
        let first = pair.step(&pull("first"), 3, &[]).await.cost;
        let idle = pair.step("Nil", 4, &[]).await.cost;
        let second = pair.step(&pull("second"), 5, &[]).await.cost;
        let after = pair.step(&pull("other"), 6, &[]).await.cost;
        assert_eq!(pair.fired().await, 1);
        seen.push([stored, first, idle, second, after]);
    }
    println!(
        "PHLO by deploy, the twin {:?}, reaching back {:?}",
        seen[0], seen[1]
    );
    assert_eq!(seen[0], seen[1]);
}

const ORDINARY: [&str; 6] = ["_", "5", "[..._]", "\"text\"", "x", "[1, 2]"];

async fn both_modes(receipt: &str, sends: &str) -> [Vec<String>; 2] {
    let (off, _) = case(receipt, sends).await;
    let mut pair = Pair::installed().await;
    let played = pair
        .attempt(
            &format!("new s : W, t : W, u : W in {{ {receipt} | {sends} }}"),
            2,
            &[],
        )
        .await;
    [off, played.errors]
}

fn compiled(errors: &[String]) -> bool {
    errors
        .iter()
        .all(|error| !error.starts_with("Theory error") && !error.starts_with("Sort error"))
}

const K: &str = "@W:E`n(${k})`";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_matches_with_an_ordinary_pattern_compiles_when_a_scalar_hole_binds_its_subject() {
    let sends = "s!(W:E`n(5)`) | t!(W:E`a`)";
    for pattern in ORDINARY {
        for receipt in [
            format!("for ({K} <- s where k matches {pattern}) {FIRE}"),
            format!("for ({K} <- s & {D} <- t where k matches {pattern}) {FIRE}"),
            format!("for ({K} <- s ; {D} <- t where k matches {pattern}) {FIRE}"),
            format!("for ({K} <- s) {{ for ({D} <- t where k matches {pattern}) {FIRE} }}"),
        ] {
            for errors in both_modes(&receipt, sends).await {
                assert!(compiled(&errors), "{receipt}: {errors:?}");
                if !["_", "x"].contains(&pattern) {
                    assert_eq!(errors, Vec::<String>::new(), "{receipt}");
                }
            }
        }
    }
}

#[tokio::test]
async fn a_matches_with_an_ordinary_pattern_on_a_term_variable_is_refused_by_rule_4() {
    let sends = "s!(W:E`a`) | t!(W:E`a`)";
    for pattern in ORDINARY {
        for receipt in [
            format!("for ({C} <- s where c matches {pattern}) {FIRE}"),
            format!("for ({C} <- s & {D} <- t where c matches {pattern}) {FIRE}"),
            format!("for ({C} <- s ; {D} <- t where c matches {pattern}) {FIRE}"),
            format!("for ({C} <- s ; {D} <- t where d matches {pattern}) {FIRE}"),
            format!("for ({C} <- s) {{ for ({D} <- t where c matches {pattern}) {FIRE} }}"),
        ] {
            let (errors, fired) = case(&receipt, sends).await;
            assert_eq!(fired, 0, "{receipt}");
            assert_eq!(errors.len(), 1, "{receipt}: {errors:?}");
            assert!(
                errors[0].contains("Sort error (rule 4): variable `")
                    && errors[0].contains(
                        "` is bound to a term of theory W and is used where a rho term is required"
                    ),
                "{receipt}: {errors:?}"
            );
        }
    }
}

async fn both_seal_modes(receipt: &str, sends: &str) -> [(Vec<String>, usize); 2] {
    let off = case(receipt, sends).await;
    let mut pair = Pair::installed().await;
    let played = pair
        .attempt(
            &format!("new s : W, t : W, u : W in {{ {receipt} | {sends} }}"),
            2,
            &[],
        )
        .await;
    [off, (played.errors, pair.fired().await)]
}

fn refused_by(rule: usize, text: &str, errors: &[String]) -> bool {
    errors.len() == 1
        && errors[0].contains(&format!("Sort error (rule {rule}): "))
        && errors[0].contains(text)
}

const USED_AS_A_RHO_TERM: &str =
    "is bound to a term of theory W and is used where a rho term is required";
const NOT_A_TERM_PATTERN: &str =
    "a term of theory W is matched against a pattern that is not a term pattern";
const SENT_UNTYPED: &str = "term is sent on the untyped channel";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_ordinary_pattern_on_a_term_variable_of_an_earlier_receive_is_refused_by_rule_4() {
    let sends = "s!(W:E`a`) | t!(W:E`a`)";
    for pattern in ["_", "5", "[..._]"] {
        for receipt in [
            format!("for ({C} <- s ; {D} <- t where c matches {pattern}) {FIRE}"),
            format!("for ({C} <- s) {{ for ({D} <- t where c matches {pattern}) {FIRE} }}"),
        ] {
            for (errors, fired) in both_seal_modes(&receipt, sends).await {
                assert_eq!(fired, 0, "{receipt}");
                assert!(
                    refused_by(4, USED_AS_A_RHO_TERM, &errors),
                    "{receipt}: {errors:?}"
                );
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_ordinary_pattern_on_a_scalar_hole_variable_is_computed() {
    for (sent, pattern, fires) in [
        ("5", "5", 1),
        ("6", "5", 0),
        ("5", "_", 1),
        ("5", "[..._]", 0),
    ] {
        let sends = format!("s!(W:E`n({sent})`) | t!(W:E`a`)");
        for receipt in [
            format!("for ({K} <- s where k matches {pattern}) {FIRE}"),
            format!("for ({K} <- s ; {D} <- t where k matches {pattern}) {FIRE}"),
            format!("for ({K} <- s) {{ for ({D} <- t where k matches {pattern}) {FIRE} }}"),
        ] {
            for (errors, fired) in both_seal_modes(&receipt, &sends).await {
                assert_eq!(errors, Vec::<String>::new(), "{receipt}, sent {sent}");
                assert_eq!(fired, fires, "{receipt}, sent {sent}");
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_body_does_not_see_a_stored_term_through_an_ordinary_pattern() {
    for term in ["a", "p(a,b)"] {
        let sends = format!("s!(W:E`{term}`)");
        for (body, rule, text) in [
            (
                "match c { [..._] => { @\"fired\"!(true) } _ => { Nil } }",
                3,
                NOT_A_TERM_PATTERN,
            ),
            (
                "match c { _ => { @\"fired\"!(true) } }",
                3,
                NOT_A_TERM_PATTERN,
            ),
            ("@\"fired\"!(c matches [..._])", 4, USED_AS_A_RHO_TERM),
            (
                "if (c matches [..._]) { @\"fired\"!(true) } else { Nil }",
                4,
                USED_AS_A_RHO_TERM,
            ),
            ("@\"fired\"!(c)", 4, USED_AS_A_RHO_TERM),
            ("@\"fired\"!([c])", 4, USED_AS_A_RHO_TERM),
            (
                "match [c] { [[..._]] => { @\"fired\"!(true) } _ => { Nil } }",
                4,
                USED_AS_A_RHO_TERM,
            ),
            ("@\"fired\"!(c == c)", 4, USED_AS_A_RHO_TERM),
        ] {
            let receipt = format!("for ({C} <- s) {{ {body} }}");
            for (errors, fired) in both_seal_modes(&receipt, &sends).await {
                assert_eq!(fired, 0, "{term}: {body}");
                assert!(
                    refused_by(rule, text, &errors),
                    "{term}: {body}: {errors:?}"
                );
            }
        }
        for receipt in [
            format!("new v in {{ v!(W:E`{term}`) | for (@[..._] <- v) {FIRE} }}"),
            format!("@\"plain\"!(W:E`{term}`) | for (@[..._] <- @\"plain\") {FIRE}"),
        ] {
            for (errors, fired) in both_seal_modes(&receipt, "Nil").await {
                assert_eq!(fired, 0, "{receipt}");
                assert!(
                    refused_by(1, SENT_UNTYPED, &errors),
                    "{receipt}: {errors:?}"
                );
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn not_a_condition_is_still_the_text_for_a_condition_with_a_part_that_is_none() {
    let sends = "s!(W:E`a`) | t!(W:E`a`)";
    for pattern in [
        "(not (1 + 1))",
        "(W:E`a` and 5)",
        "(true or [1])",
        "(5 implies W:E`a`)",
        "(W:E`w(${_ : 5})`)",
    ] {
        for receipt in [
            format!("for ({C} <- s where c matches {pattern}) {FIRE}"),
            format!("for ({C} <- s & {D} <- t where c matches {pattern}) {FIRE}"),
            format!("for ({C} <- s ; {D} <- t where d matches {pattern}) {FIRE}"),
            format!("for ({C} <- s ; {D} <- t where c matches {pattern}) {FIRE}"),
            format!("for ({C} <- s) {{ for ({D} <- t where c matches {pattern}) {FIRE} }}"),
        ] {
            let (errors, fired) = case(&receipt, sends).await;
            assert_eq!(fired, 0, "{receipt}");
            assert_eq!(errors.len(), 1, "{receipt}: {errors:?}");
            assert!(
                errors[0].starts_with(
                    "Theory error: where-condition: not a condition: a condition is `true`, a template, a modality,"
                ),
                "{receipt}: {errors:?}"
            );
        }
    }
}
