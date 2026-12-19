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
    is_where_guard, lower_where, BoundVariable, Formulae, LogicImages, Span, SurfaceCondition,
    SurfaceMatches, SurfacePiece, SurfaceTemplate, TheoryLogic, Unresolved, WhereCause, WhereGuard,
    WhereTheory, WhereVerdict,
};
use rholang::rust::interpreter::f1r3lang_theory_store::{lookup_theory, StoredTheory};
use rholang::rust::interpreter::guard::{self, Decide, Decision, Verdict};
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
    Cost::create(i64::MAX, "where end to end".to_string())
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

    fn guard_work(&self) -> u64 {
        self.runtime
            .cost
            .comm_ledger()
            .take_work()
            .into_iter()
            .filter(|(surface, _)| {
                surface.as_ref().is_some_and(|surface| {
                    matches!(
                        WalletOwner::from_canonical_bytes(&surface.owner),
                        Some(WalletOwner::Unforgeable(_))
                    )
                })
            })
            .map(|(_, phlo)| phlo)
            .sum()
    }
}

struct Pair {
    play: Side,
    replay: Side,
    checkpoints: bool,
    funds: u64,
}

struct Played {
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
        assert!(result.errors.is_empty(), "play errors: {:?}", result.errors);
        let log = self.play.runtime.take_event_log().await;
        let played = Played {
            charges: charges(&log),
            work: self.play.guard_work(),
            comms: log
                .iter()
                .filter(|event| matches!(event, Event::Comm(_)))
                .count(),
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
        assert!(
            result.errors.is_empty(),
            "replay errors: {:?}",
            result.errors
        );
        self.replay
            .runtime
            .check_replay_data()
            .await
            .expect("replay uses every recorded event");
        assert_eq!(
            self.replay.guard_work(),
            played.work,
            "guard phlo on replay, deploy {seed}"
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
            .get_data(&RhoString::create_par("where-e2e-fired".to_string()))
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
        let parse = parse_term_template(
            &self.parser,
            sort,
            &[RuntimeTemplatePiece::Text(text.to_string())],
            &[],
        )
        .unwrap_or_else(|error| panic!("`{text}` parses: {error}"));
        let (term, _) = template_ground_term(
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_generated_logic_condition_guards_a_receive_end_to_end() {
    let mut pair = Pair::new().await;
    let theory = install(&mut pair).await;
    let guard = theory.guard();
    assert!(is_where_guard(&guard));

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
    let any = theory.term("Pattern", ".");
    let star = theory.term("Pattern", ".*");
    let cost = checker_cost(&pair, &guard, &any).cost.value
        + checker_cost(&pair, &guard, &star).cost.value;

    pair.step(SEND, 2, &[(DATUM_URI, any.clone())]).await;
    pair.step(SEND, 3, &[(DATUM_URI, star.clone())]).await;
    let receive = pair.step(RECEIVE, 4, &[(GUARD_URI, guard.clone())]).await;
    println!(
        "receive at two stored terms: charges {:?} work {} comms {}",
        receive.charges, receive.work, receive.comms
    );
    assert_eq!(pair.fired().await, 1);
    assert_eq!(receive.comms, 1);
    let charged: i64 = receive.charges.iter().map(|charge| charge.phlo).sum();
    assert!(
        charged > 0 && charged <= cost,
        "charged {charged}, both candidates cost {cost}"
    );
    assert_eq!(receive.work, charged as u64);
    let left = pair
        .play
        .runtime
        .get_data(&RhoString::create_par("where-e2e".to_string()))
        .await;
    assert_eq!(left.len(), 1);
    assert_eq!(
        left[0].a.pars,
        vec![any],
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
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_theory_is_read_from_the_state_a_checkpoint_leaves() {
    let mut pair = Pair::new().await;
    let theory = install(&mut pair).await;
    let guard = theory.guard();
    let star = theory.term("Pattern", ".*");
    pair.roots().await;
    pair.step(RECEIVE, 2, &[(GUARD_URI, guard.clone())]).await;
    pair.roots().await;
    let sent = pair.send(&star, 3).await;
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
async fn with_no_theory_the_guard_does_not_hold_at_no_cost_and_replay_accepts() {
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
async fn a_budget_stop_starves_the_receive_and_replays() {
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
    let template = |text: &str| SurfaceTemplate {
        theory: "Withheld".to_string(),
        sort: "Proc".to_string(),
        pieces: vec![SurfacePiece::Text(text.to_string())],
        span: AT,
    };
    let steps_to = |text: &str| SurfaceMatches {
        subject: "c".to_string(),
        condition: SurfaceCondition::Modality {
            context: None,
            threshold: None,
            body: Box::new(SurfaceCondition::Template(template(text))),
            span: AT,
        },
        span: AT,
    };
    let go = theory.term("Proc", "go");

    let no_witness = theory.lowered("Proc", steps_to("wrap(stop)"));
    let (verdict, cost) = where_check(&pair, &no_witness, &go, 1_000_000);
    assert_eq!(
        verdict,
        WhereVerdict::Undecided(WhereCause::Checker(Cause::WithheldRule))
    );
    assert!(cost > 0 && cost < 1_000_000);

    pair.step(RECEIVE, 2, &[(GUARD_URI, no_witness.clone())])
        .await;
    let sent = pair.send(&go, 3).await;
    println!(
        "withheld rule: charges {:?} work {}",
        sent.charges, sent.work
    );
    assert_eq!(pair.fired().await, 0);
    assert_eq!(sent.comms, 0);
    assert_eq!(sent.charges.len(), 1);
    assert_eq!(
        (sent.charges[0].phlo, sent.charges[0].starved),
        (cost, false)
    );
    assert_eq!(sent.work, cost as u64);

    let witness = theory.lowered("Proc", steps_to("stop"));
    assert_eq!(
        where_check(&pair, &witness, &go, 1_000_000).0,
        WhereVerdict::Holds
    );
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
