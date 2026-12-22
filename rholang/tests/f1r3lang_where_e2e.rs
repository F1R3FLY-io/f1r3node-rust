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
    category, reflect_stored_value, InstalledTheory, ParserImageCache, ReflectionAllowance,
    RuntimeTemplatePiece,
};
use rholang::rust::interpreter::f1r3lang_forks::{parse_template, template_term};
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

struct Theory {
    name: String,
    stored: StoredTheory,
    parser: Arc<InstalledTheory>,
    logic: Arc<TheoryLogic>,
}

impl Theory {
    fn term(&self, sort: &str, text: &str) -> Par {
        let sort = category(&self.parser, sort).expect("a category of the theory");
        let parse = parse_template(
            &self.parser,
            sort,
            &[RuntimeTemplatePiece::Text(text.to_string())],
            &[],
        )
        .unwrap_or_else(|error| panic!("`{text}` parses: {error}"));
        let (term, _) = template_term(
            &self.parser,
            &parse,
            &BTreeMap::new(),
            ReflectionAllowance {
                work: 1_000_000,
                bytes: 1_000_000,
            },
        )
        .expect("the parse is a ground term");
        reflect_stored_value(&self.parser, &term)
    }

    fn guard(&self) -> Par {
        let template = |pieces: Vec<SurfacePiece>| SurfaceTemplate {
            theory: NAME.to_string(),
            sort: "Computation".to_string(),
            pieces,
            span: AT,
        };
        let text = |text: &str| SurfacePiece::Text(text.to_string());
        let matches = SurfaceMatches {
            subject: "c".to_string(),
            condition: SurfaceCondition::Modality {
                context: Some(template(vec![
                    text("nEval("),
                    SurfacePiece::ContextHole,
                    text(",nNil)"),
                ])),
                threshold: None,
                body: Box::new(SurfaceCondition::Template(template(vec![text(
                    "nReturn(yes,nNil)",
                )]))),
                span: AT,
            },
            span: AT,
        };
        self.lowered("Pattern", matches)
    }

    fn lowered(&self, sort: &str, matches: SurfaceMatches) -> Par {
        let theory = WhereTheory {
            name: &self.name,
            hash: self.stored.hash,
            parser: &self.parser,
            logic: &self.logic,
        };
        let bound = [BoundVariable {
            name: "c".to_string(),
            sort: sort.to_string(),
            index: 0,
        }];
        lower_where(&theory, &bound, &matches)
            .expect("the condition lowers")
            .guard
    }
}

const INSTALL_SEED: u8 = 1;

async fn install(pair: &mut Pair) -> Theory {
    install_theory(pair, NAME, REGEX).await
}

async fn install_theory(pair: &mut Pair, name: &str, theory: &str) -> Theory {
    let source = format!(
        r#"new install(`rho:f1r3lang:theory:install`), ack in {{
             install!("{name}", "{}".hexToBytes(), *ack) | for (@_ <- ack) {{ Nil }}
           }}"#,
        hex(theory.as_bytes())
    );
    pair.step(&source, INSTALL_SEED, &[]).await;
    let stored = lookup_theory(&pair.play.cells(), name)
        .expect("the store is well formed")
        .expect("the theory is bound");
    let parser = ParserImageCache::new()
        .image(&stored)
        .expect("the parser image builds");
    let logic = LogicImages::new()
        .logic(&stored)
        .expect("the logic image builds");
    Theory {
        name: name.to_string(),
        stored,
        parser,
        logic,
    }
}

const RECEIVE: &str = r#"new guard(`test:f1r3lang:where-guard`), t1 in {
  for (@c <- @"where-e2e" where {% *guard %}[t1]) { @"where-e2e-fired"!(true) }
}"#;

const SEND: &str = r#"new datum(`test:f1r3lang:datum`) in { @"where-e2e"!(*datum) }"#;

fn checker_cost(pair: &Pair, guard: &Par, datum: &Par) -> Decision {
    let cells = pair.play.cells();
    let images = LogicImages::new();
    Formulae {
        store: &cells,
        images: &images,
    }
    .decide(guard, std::slice::from_ref(datum), &guard::unlimited())
}

const PAD: &str = "                    ";
const FIRED: &str = "where-e2e-fired";
const RETURNS_YES: &str = "c matches (<|RegexNullable:Computation`nEval(${[]},nNil)`|> \
                           RegexNullable:Computation`nReturn(yes,nNil)`)";

fn pattern(text: &str) -> String {
    format!("RegexNullable:Pattern`{text}{PAD}`")
}

fn receive(theory: &str, sort: &str, condition: &str) -> String {
    format!(r#"for (@{theory}:{sort}`${{c}}{PAD}` <- s where {condition}) {{ @"{FIRED}"!(true) }}"#)
}

fn takes(term: &str, mark: &str) -> String {
    format!(r#"for (@{term} <- s) {{ @"{mark}"!(true) }}"#)
}

fn on(trigger: &str, process: &str) -> String {
    format!(r#"for (_ <- @"{trigger}") {{ {process} }}"#)
}

fn send(term: &str) -> String {
    format!("s!({term})")
}

fn program(theory: &str, parts: &[String]) -> String {
    format!("new s : {theory}, t1 in {{ {} }}", parts.join(" | "))
}

fn pull(trigger: &str) -> String {
    format!(r#"@"{trigger}"!(Nil)"#)
}

fn waiting(receive: String) -> String {
    program(
        NAME,
        &[
            receive,
            on("send-any", &send(&pattern("."))),
            on("send-star", &send(&pattern(".*"))),
            on("send-star-again", &send(&pattern(".*"))),
        ],
    )
}

impl Pair {
    async fn count(&self, mark: &str) -> usize {
        self.play
            .runtime
            .get_data(&RhoString::create_par(mark.to_string()))
            .await
            .len()
    }
}

async fn fires_exactly_when_the_condition_holds() {
    let mut pair = Pair::new().await;
    let theory = install(&mut pair).await;
    let guard = theory.guard();
    let does_not_hold = checker_cost(&pair, &guard, &theory.term("Pattern", "."));
    let holds = checker_cost(&pair, &guard, &theory.term("Pattern", ".*"));
    assert_eq!(does_not_hold.verdict, Verdict::DoesNotHold);
    assert_eq!(holds.verdict, Verdict::Holds);
    assert!(does_not_hold.cost.value > 0 && holds.cost.value > 0);

    let written = receive(NAME, "Pattern", RETURNS_YES);
    let stored = pair.step(&waiting(written), 2, &[]).await;
    assert!(stored.charges.is_empty());
    assert_eq!(pair.fired().await, 0);

    let first = pair.step(&pull("send-any"), 3, &[]).await;
    println!(
        "send of `.`: charges {:?} seal's phlo {} comms {}",
        first.charges, first.work, first.comms
    );
    assert_eq!(pair.fired().await, 0, "the condition does not hold on `.`");
    assert_eq!(first.comms, 1, "only the trigger");
    assert_eq!(first.charges.len(), 1);
    assert!(!first.charges[0].starved);
    assert_eq!(first.charges[0].phlo, does_not_hold.cost.value);
    assert_eq!(first.work, 0, "no seal pays");

    let second = pair.step(&pull("send-star"), 4, &[]).await;
    println!(
        "send of `.*`: charges {:?} seal's phlo {} comms {}",
        second.charges, second.work, second.comms
    );
    assert_eq!(pair.fired().await, 1, "the condition holds on `.*`");
    assert_eq!(second.comms, 2, "the trigger and the receive");
    assert_eq!(second.charges.len(), 1);
    assert_eq!(second.charges[0].phlo, holds.cost.value);
    assert_eq!(second.work, 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_condition_written_in_source_guards_a_receive_end_to_end() {
    fires_exactly_when_the_condition_holds().await;
}

fn under_t1() -> String {
    receive(NAME, "Pattern", &format!("{{% {RETURNS_YES} %}}[t1]"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_condition_under_a_membrane_is_charged_to_its_seal_and_not_to_the_deployer() {
    let mut pair = Pair::new().await;
    let theory = install(&mut pair).await;
    let guard = theory.guard();
    let does_not_hold = checker_cost(&pair, &guard, &theory.term("Pattern", "."));
    let holds = checker_cost(&pair, &guard, &theory.term("Pattern", ".*"));
    assert!(does_not_hold.cost.value > 0 && holds.cost.value > 0);

    let stored = pair.step(&waiting(under_t1()), 2, &[]).await;
    assert!(stored.charges.is_empty());
    assert_eq!(stored.work, 0);

    let first = pair.step(&pull("send-any"), 3, &[]).await;
    assert_eq!(pair.fired().await, 0, "the condition does not hold on `.`");
    assert_eq!(first.comms, 1, "only the trigger");
    assert_eq!(first.charges.len(), 1);
    assert!(!first.charges[0].starved);
    assert_eq!(first.charges[0].phlo, does_not_hold.cost.value);
    assert_eq!(
        first.work, does_not_hold.cost.value as u64,
        "the seal t1 pays for the check"
    );

    let second = pair.step(&pull("send-star"), 4, &[]).await;
    assert_eq!(pair.fired().await, 1, "the condition holds on `.*`");
    assert_eq!(second.comms, 2, "the trigger and the receive");
    assert_eq!(second.charges.len(), 1);
    assert_eq!(second.charges[0].phlo, holds.cost.value);
    assert_eq!(second.work, holds.cost.value as u64);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_same_condition_with_no_membrane_is_charged_to_no_seal() {
    let mut pair = Pair::new().await;
    install(&mut pair).await;
    pair.step(&waiting(receive(NAME, "Pattern", RETURNS_YES)), 2, &[])
        .await;
    let sent = pair.step(&pull("send-star"), 3, &[]).await;
    assert_eq!(pair.fired().await, 1);
    assert_eq!(sent.charges.len(), 1);
    assert!(sent.charges[0].phlo > 0);
    assert_eq!(sent.work, 0, "with no membrane the deploy pays");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_underfunded_seal_starves_the_receive_and_it_fires_when_refunded() {
    let mut pair = Pair::new().await;
    let theory = install(&mut pair).await;
    let guard = theory.guard();
    let star = theory.term("Pattern", ".*");
    let whole = checker_cost(&pair, &guard, &star).cost.value;
    let funds = whole / 2;
    let (stopped, spent) = where_check(&pair, &guard, &star, funds);
    assert_eq!(
        stopped,
        WhereVerdict::Undecided(WhereCause::Checker(Cause::Budget))
    );
    assert!(spent > 0 && spent <= funds);

    pair.step(&waiting(under_t1()), 2, &[]).await;
    pair.funds = funds as u64;
    let short = pair.step(&pull("send-star"), 3, &[]).await;
    assert_eq!(pair.fired().await, 0, "t1 cannot cover the check");
    assert_eq!(short.comms, 1, "only the trigger");
    assert_eq!(short.charges.len(), 1);
    assert!(short.charges[0].starved);
    assert_eq!(
        short.charges[0].phlo, spent,
        "at the cost the checker reports"
    );

    pair.funds = 1_000_000;
    let funded = pair.step(&pull("send-star-again"), 4, &[]).await;
    assert_eq!(pair.fired().await, 1, "refunded, the receive takes a term");
    assert_eq!(funded.comms, 2, "the trigger and the receive");
    assert!(funded.charges.iter().all(|charge| !charge.starved));
    assert!(funded.work > 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_membrane_keeps_the_refusals_of_the_condition_inside_it() {
    let mut pair = Pair::new().await;
    install(&mut pair).await;
    let mixed = format!("{{% {RETURNS_YES} and 1 == 1 %}}[t1]");
    let refused = pair
        .attempt(&waiting(receive(NAME, "Pattern", &mixed)), 2, &[])
        .await;
    assert_eq!(refused.errors.len(), 1, "{:?}", refused.errors);
    assert!(
        refused.errors[0].contains("mixed guard"),
        "{}",
        refused.errors[0]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_seal_on_the_guard_pays_for_the_check_with_the_guard_handed_in() {
    let mut pair = Pair::new().await;
    let theory = install(&mut pair).await;
    let guard = theory.guard();

    let any = theory.term("Pattern", ".");
    let star = theory.term("Pattern", ".*");
    let does_not_hold = checker_cost(&pair, &guard, &any);
    let holds = checker_cost(&pair, &guard, &star);
    assert_eq!(does_not_hold.verdict, Verdict::DoesNotHold);
    assert_eq!(holds.verdict, Verdict::Holds);
    assert!(does_not_hold.cost.value > 0 && holds.cost.value > 0);
    println!(
        "checker cost: does not hold {}, holds {}",
        does_not_hold.cost.value, holds.cost.value
    );

    let receive = pair.step(RECEIVE, 2, &[(GUARD_URI, guard.clone())]).await;
    assert!(receive.charges.is_empty());
    assert_eq!(pair.fired().await, 0);

    let first = pair.step(SEND, 3, &[(DATUM_URI, any.clone())]).await;
    println!(
        "send of `.`: charges {:?} work {} comms {}",
        first.charges, first.work, first.comms
    );
    assert_eq!(pair.fired().await, 0, "the condition does not hold on `.`");
    assert_eq!(first.charges.len(), 1);
    assert!(!first.charges[0].starved);
    assert_eq!(first.charges[0].phlo, does_not_hold.cost.value);
    assert_eq!(first.work, does_not_hold.cost.value as u64);

    let second = pair.step(SEND, 4, &[(DATUM_URI, star.clone())]).await;
    println!(
        "send of `.*`: charges {:?} work {} comms {}",
        second.charges, second.work, second.comms
    );
    assert_eq!(pair.fired().await, 1, "the condition holds on `.*`");
    assert_eq!(second.charges.len(), 1);
    assert_eq!(second.charges[0].phlo, holds.cost.value);
    assert_eq!(second.work, holds.cost.value as u64);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_receive_that_arrives_at_stored_terms_takes_the_one_the_condition_holds_on() {
    let mut pair = Pair::new().await;
    let theory = install(&mut pair).await;
    let guard = theory.guard();
    let cost = checker_cost(&pair, &guard, &theory.term("Pattern", "."))
        .cost
        .value
        + checker_cost(&pair, &guard, &theory.term("Pattern", ".*"))
            .cost
            .value;

    let stored = program(
        NAME,
        &[
            send(&pattern(".")),
            send(&pattern(".*")),
            on("receive", &receive(NAME, "Pattern", RETURNS_YES)),
            on(
                "drain",
                &format!(
                    "{} | {}",
                    takes(&pattern("."), "left-any"),
                    takes(&pattern(".*"), "left-star")
                ),
            ),
        ],
    );
    let sends = pair.step(&stored, 2, &[]).await;
    assert!(sends.charges.is_empty());
    let arrived = pair.step(&pull("receive"), 3, &[]).await;
    println!(
        "receive at two stored terms: charges {:?} comms {}",
        arrived.charges, arrived.comms
    );
    assert_eq!(pair.fired().await, 1);
    assert_eq!(arrived.comms, 2, "the trigger and the receive");
    let charged: i64 = arrived.charges.iter().map(|charge| charge.phlo).sum();
    assert!(
        charged > 0 && charged <= cost,
        "charged {charged}, both candidates cost {cost}"
    );
    pair.step(&pull("drain"), 4, &[]).await;
    assert_eq!(
        (pair.count("left-any").await, pair.count("left-star").await),
        (1, 0),
        "the term the condition does not hold on stays"
    );
}

impl Pair {
    async fn send(&mut self, datum: &Par, seed: u8) -> Played {
        self.step(SEND, seed, &[(DATUM_URI, datum.clone())]).await
    }

    async fn reset_both(&mut self, root: &Blake2b256Hash) {
        self.play.runtime.reset(root).await.unwrap();
        self.replay.runtime.reset(root).await.unwrap();
    }

    async fn refused_for_its_theory(&mut self, source: &str, seed: u8) {
        let refused = self.attempt(source, seed, &[]).await;
        assert_eq!(refused.errors.len(), 1, "{:?}", refused.errors);
        assert!(
            refused.errors[0].contains("Theory error") && refused.errors[0].contains(NAME),
            "{}",
            refused.errors[0]
        );
        assert_eq!(refused.comms, 0);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_theory_is_read_from_the_state_a_checkpoint_leaves() {
    let mut pair = Pair::new().await;
    install(&mut pair).await;
    pair.roots().await;
    pair.step(&waiting(receive(NAME, "Pattern", RETURNS_YES)), 2, &[])
        .await;
    pair.roots().await;
    let sent = pair.step(&pull("send-star"), 3, &[]).await;
    assert_eq!(
        pair.fired().await,
        1,
        "after two checkpoints the condition is still decided"
    );
    assert_eq!(sent.charges.len(), 1);
    assert!(sent.charges[0].phlo > 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_theory_is_read_from_the_state_a_reset_goes_to() {
    let mut pair = Pair::new().await;
    let (empty, _) = pair.roots().await;
    install(&mut pair).await;
    let (installed, _) = pair.roots().await;
    let written = waiting(receive(NAME, "Pattern", RETURNS_YES));

    pair.reset_both(&empty).await;
    pair.refused_for_its_theory(&written, 2).await;

    pair.reset_both(&installed).await;
    pair.step(&written, 2, &[]).await;
    let sent = pair.step(&pull("send-star"), 3, &[]).await;
    assert_eq!(
        pair.fired().await,
        1,
        "at the state with the theory it holds"
    );
    assert_eq!(sent.comms, 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_theory_is_read_from_the_state_a_reset_goes_to_with_the_guard_handed_in() {
    let mut pair = Pair::new().await;
    let (empty, _) = pair.roots().await;
    let theory = install(&mut pair).await;
    let guard = theory.guard();
    let star = theory.term("Pattern", ".*");
    let (installed, _) = pair.roots().await;

    pair.reset_both(&empty).await;
    pair.step(RECEIVE, 2, &[(GUARD_URI, guard.clone())]).await;
    let sent = pair.send(&star, 3).await;
    assert_eq!(
        pair.fired().await,
        0,
        "at a state with no theory the condition is not decided"
    );
    assert_eq!(sent.comms, 0);

    pair.reset_both(&installed).await;
    pair.step(RECEIVE, 2, &[(GUARD_URI, guard.clone())]).await;
    let sent = pair.send(&star, 3).await;
    assert_eq!(
        pair.fired().await,
        1,
        "at the state with the theory it holds"
    );
    assert_eq!(sent.comms, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_theory_is_read_from_the_state_a_soft_checkpoint_revert_leaves() {
    let mut pair = Pair::new().await;
    pair.checkpoints = false;
    let play_before = pair.play.runtime.create_soft_checkpoint().await;
    let replay_before = pair.replay.runtime.create_soft_checkpoint().await;
    install(&mut pair).await;
    let written = waiting(receive(NAME, "Pattern", RETURNS_YES));

    pair.play
        .runtime
        .revert_to_soft_checkpoint(play_before)
        .await;
    pair.replay
        .runtime
        .revert_to_soft_checkpoint(replay_before)
        .await;
    pair.refused_for_its_theory(&written, 2).await;

    install(&mut pair).await;
    pair.step(&written, 3, &[]).await;
    let sent = pair.step(&pull("send-star"), 4, &[]).await;
    assert_eq!(
        pair.fired().await,
        1,
        "installed again, the condition is decided"
    );
    assert_eq!(sent.comms, 2);
    let (play, replay) = pair.roots().await;
    assert_eq!(play, replay);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_theory_is_read_from_the_state_a_soft_checkpoint_revert_leaves_with_the_guard_handed_in(
) {
    let mut pair = Pair::new().await;
    pair.checkpoints = false;
    let play_before = pair.play.runtime.create_soft_checkpoint().await;
    let replay_before = pair.replay.runtime.create_soft_checkpoint().await;
    let theory = install(&mut pair).await;
    let guard = theory.guard();
    let star = theory.term("Pattern", ".*");

    pair.play
        .runtime
        .revert_to_soft_checkpoint(play_before)
        .await;
    pair.replay
        .runtime
        .revert_to_soft_checkpoint(replay_before)
        .await;
    pair.step(RECEIVE, 2, &[(GUARD_URI, guard.clone())]).await;
    let sent = pair.send(&star, 3).await;
    assert_eq!(
        pair.fired().await,
        0,
        "the install is reverted, so the condition is not decided"
    );
    assert_eq!(sent.comms, 0);

    install(&mut pair).await;
    let sent = pair.send(&star, 4).await;
    assert_eq!(
        pair.fired().await,
        1,
        "installed again, the waiting receive takes the term"
    );
    assert_eq!(sent.comms, 1);
    let (play, replay) = pair.roots().await;
    assert_eq!(play, replay);
}

fn where_check(pair: &Pair, guard: &Par, datum: &Par, budget: i64) -> (WhereVerdict, i64) {
    let cells = pair.play.cells();
    let images = LogicImages::new();
    Formulae {
        store: &cells,
        images: &images,
    }
    .check(
        guard,
        std::slice::from_ref(datum),
        &Cost::create(budget, "budget"),
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn with_no_theory_a_condition_written_in_source_is_a_deploy_error() {
    let mut pair = Pair::new().await;
    pair.refused_for_its_theory(&waiting(receive(NAME, "Pattern", RETURNS_YES)), 2)
        .await;
    assert_eq!(pair.fired().await, 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn with_no_theory_the_guard_does_not_hold_at_no_cost_and_replay_accepts_with_the_guard_handed_in(
) {
    let mut pair = Pair::new().await;
    let (empty, _) = pair.roots().await;
    let theory = install(&mut pair).await;
    let guard = theory.guard();
    let star = theory.term("Pattern", ".*");
    pair.reset_both(&empty).await;

    assert_eq!(
        where_check(&pair, &guard, &star, i64::MAX),
        (
            WhereVerdict::Undecided(WhereCause::Unresolved(Unresolved::Theory)),
            0
        )
    );
    pair.step(RECEIVE, 2, &[(GUARD_URI, guard.clone())]).await;
    let sent = pair.send(&star, 3).await;
    assert_eq!(pair.fired().await, 0);
    assert_eq!(sent.comms, 0);
    assert_eq!(sent.charges.len(), 1);
    assert_eq!((sent.charges[0].phlo, sent.charges[0].starved), (0, false));
    assert_eq!(sent.work, 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_budget_stop_starves_the_receive_and_replays_with_the_guard_handed_in() {
    let mut pair = Pair::new().await;
    let theory = install(&mut pair).await;
    let guard = theory.guard();
    let star = theory.term("Pattern", ".*");
    let whole = checker_cost(&pair, &guard, &star).cost.value;
    let funds = whole / 2;
    let (stopped, spent) = where_check(&pair, &guard, &star, funds);
    assert_eq!(
        stopped,
        WhereVerdict::Undecided(WhereCause::Checker(Cause::Budget))
    );
    assert!(spent <= funds);

    pair.step(RECEIVE, 2, &[(GUARD_URI, guard.clone())]).await;
    pair.funds = funds as u64;
    let short = pair.send(&star, 3).await;
    println!(
        "underfunded: charges {:?} work {}",
        short.charges, short.work
    );
    assert_eq!(pair.fired().await, 0, "the payer cannot cover the check");
    assert_eq!(short.comms, 0);
    assert_eq!(short.charges.len(), 1);
    assert!(short.charges[0].starved);
    assert_eq!(short.charges[0].phlo, spent);

    pair.funds = 1_000_000;
    let funded = pair.send(&star, 4).await;
    println!(
        "funded again: charges {:?} work {} comms {}",
        funded.charges, funded.work, funded.comms
    );
    assert_eq!(
        pair.fired().await,
        1,
        "funded again, the receive takes a term"
    );
    assert_eq!(funded.comms, 1);
}

const WITHHELD: &str = include_str!("f1r3lang_oslf/withheld.theory");

fn steps_to(text: &str) -> SurfaceMatches {
    SurfaceMatches {
        subject: "c".to_string(),
        condition: SurfaceCondition::Modality {
            context: None,
            threshold: None,
            body: Box::new(SurfaceCondition::Template(SurfaceTemplate {
                theory: "Withheld".to_string(),
                sort: "Proc".to_string(),
                pieces: vec![SurfacePiece::Text(text.to_string())],
                span: AT,
            })),
            span: AT,
        },
        span: AT,
    }
}

fn withheld_receive(target: &str) -> String {
    program(
        "Withheld",
        &[
            receive(
                "Withheld",
                "Proc",
                &format!("c matches (<||> Withheld:Proc`{target}`)"),
            ),
            on("send-go", &send(&format!("Withheld:Proc`go{PAD}`"))),
        ],
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_withheld_rule_gives_does_not_hold_below_the_budget() {
    let mut pair = Pair::new().await;
    let theory = install_theory(&mut pair, "Withheld", WITHHELD).await;
    assert!(theory
        .logic
        .image
        .rules
        .iter()
        .any(|rule| rule.withheld.is_some()));
    let go = theory.term("Proc", "go");

    let no_witness = theory.lowered("Proc", steps_to("wrap(stop)"));
    let (verdict, cost) = where_check(&pair, &no_witness, &go, 1_000_000);
    assert_eq!(
        verdict,
        WhereVerdict::Undecided(WhereCause::Checker(Cause::WithheldRule))
    );
    assert!(cost > 0 && cost < 1_000_000);

    pair.step(&withheld_receive("wrap(stop)"), 2, &[]).await;
    let sent = pair.step(&pull("send-go"), 3, &[]).await;
    println!("withheld rule: charges {:?}", sent.charges);
    assert_eq!(pair.fired().await, 0);
    assert_eq!(sent.comms, 1, "only the trigger");
    assert_eq!(sent.charges.len(), 1);
    assert_eq!(
        (sent.charges[0].phlo, sent.charges[0].starved),
        (cost, false)
    );

    let witness = theory.lowered("Proc", steps_to("stop"));
    assert_eq!(
        where_check(&pair, &witness, &go, 1_000_000).0,
        WhereVerdict::Holds
    );
    pair.step(&withheld_receive("stop"), 4, &[]).await;
    let sent = pair.step(&pull("send-go"), 5, &[]).await;
    assert_eq!(
        pair.fired().await,
        1,
        "the rule that is served has a witness"
    );
    assert!(sent.comms >= 2);
}

#[test]
#[should_panic(expected = "a where-guard was decided with no theory store in scope")]
fn a_where_guard_decided_with_no_store_in_scope_is_an_error() {
    let guard = WhereGuard {
        theory: [1; 32],
        image: [2; 32],
        subject: 0,
        captures: vec![],
        written: vec![],
    }
    .to_par();
    let continuation = TaggedContinuation {
        guard: Some(guard),
        ..Default::default()
    };
    let _ =
        rholang::rust::interpreter::f1r3lang_oslf::decide(&continuation, &[], &guard::unlimited());
}

#[test]
fn an_expression_guard_needs_no_store_in_scope() {
    let continuation = TaggedContinuation {
        guard: Some(rholang::rust::interpreter::rho_type::RhoBoolean::create_par(true)),
        ..Default::default()
    };
    let decision =
        rholang::rust::interpreter::f1r3lang_oslf::decide(&continuation, &[], &guard::unlimited())
            .expect("the continuation has a guard");
    assert_eq!(decision.verdict, Verdict::Holds);
}

const BOXES: &str = r#"Theory Boxes() { Types { E; } Exports { E; } Terms {
  Z . |- "z" : E;
  Y . |- "y" : E;
  Box . xs:List(E) |- "box" "(" "[" xs.*sep(",") "]" ")" : E;
  Wrap . inner:E |- "wrap" "(" inner ")" : E;
} }"#;

async fn boxes() -> Pair {
    let mut pair = Pair::new().await;
    let install = format!(
        r#"new install(`rho:f1r3lang:theory:install`), ack in {{
             install!("Boxes", "{}".hexToBytes(), *ack) | for (@_ <- ack) {{ Nil }}
           }}"#,
        hex(BOXES.as_bytes())
    );
    pair.step(&install, INSTALL_SEED, &[]).await;
    pair
}

#[tokio::test]
async fn a_condition_whose_pattern_looks_inside_a_collection_is_refused() {
    let mut pair = boxes().await;
    for inside in [
        "box([${_},${_}])",
        "box([z,y])",
        "box([])",
        "wrap(box([${_}]))",
    ] {
        let played = pair
            .attempt(
                &format!(
                    "new s : Boxes in {{ for (@Boxes:E`${{c}}` <- s where c matches \
                     (Boxes:E`{inside}`)) {{ Nil }} }}"
                ),
                2,
                &[],
            )
            .await;
        assert_eq!(played.errors.len(), 1, "{inside}: {:?}", played.errors);
        assert!(
            played.errors[0].starts_with(
                "Theory error: where-condition: the template is not a first-order term (theory \
                 Boxes, type E, at "
            ),
            "{inside}: {:?}",
            played.errors
        );
    }
}

#[tokio::test]
async fn a_receive_pattern_may_look_inside_a_collection() {
    let mut pair = boxes().await;
    let played = pair
        .attempt(
            &format!(
                "new s : Boxes in {{ for (@Boxes:E`box([${{x}},${{y}}])` <- s) {{ @\"{FIRED}\"!(true) }} | \
                 s!(Boxes:E`box([z,y])`) }}"
            ),
            2,
            &[],
        )
        .await;
    assert!(played.errors.is_empty(), "{:?}", played.errors);
    assert_eq!(pair.fired().await, 1);
}

#[tokio::test]
async fn a_condition_may_name_what_holds_a_collection_as_a_whole() {
    let mut pair = boxes().await;
    let played = pair
        .attempt(
            &format!(
                "new s : Boxes in {{ for (@Boxes:E`${{c}}` <- s where c matches \
                 (Boxes:E`wrap(${{_}})`)) {{ @\"{FIRED}\"!(true) }} | \
                 s!(Boxes:E`wrap(box([z,y]))`) }}"
            ),
            2,
            &[],
        )
        .await;
    assert!(played.errors.is_empty(), "{:?}", played.errors);
    assert_eq!(pair.fired().await, 1);
}
