#![cfg(feature = "f1r3lang-ddl")]

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use crypto::rust::public_key::PublicKey;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{
    BindPattern, GDeployerId, GUnforgeable, ListParWithRandom, Par, TaggedContinuation,
};
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::accounting::membrane::{Funding, MembraneMeter};
use rholang::rust::interpreter::accounting::rev_stack::seal::{admits_comm, SealRecord};
use rholang::rust::interpreter::accounting::rev_stack::{HotStoreCells, RevAmount, WalletOwner};
use rholang::rust::interpreter::external_services::ExternalServices;
use rholang::rust::interpreter::f1r3lang_ddl::{
    category, parse_term_template, reflect_stored_value, template_ground_term, InstalledTheory,
    ParserImageCache, ReflectionAllowance, RuntimeTemplatePiece,
};
use rholang::rust::interpreter::f1r3lang_oslf::{
    is_where_guard, lower_where, BoundVariable, Formulae, Guards, LogicImages, Span,
    SurfaceCondition, SurfaceMatches, SurfacePiece, SurfaceTemplate, TheoryLogic, WhereTheory,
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
use rspace_plus_plus::rspace::guard_pass::{GuardBudget, GuardVerdict, GuardWork};
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::r#match::Match;
use rspace_plus_plus::rspace::rspace::RSpace;
use rspace_plus_plus::rspace::search_charge::GuardSize;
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

#[derive(Default)]
struct Wiring {
    cells: Mutex<Option<HotStoreCells>>,
    images: LogicImages,
    where_decisions: AtomicU64,
}

struct WithFormulae(Arc<Wiring>);

impl WithFormulae {
    fn decide(
        &self,
        k: &TaggedContinuation,
        matched: &[ListParWithRandom],
        budget: &Cost,
    ) -> Option<Decision> {
        let cells = self.0.cells.lock().unwrap();
        let Some(cells) = cells.as_ref() else {
            return guard::decide(k, matched, budget);
        };
        if guard::of_continuation(k).is_some_and(|g| is_where_guard(g.condition)) {
            self.0.where_decisions.fetch_add(1, Ordering::Relaxed);
        }
        let guards = Guards::of_continuation(k, cells, &self.0.images);
        guard::decide_by(&guards, k, matched, budget)
    }
}

impl Match<BindPattern, ListParWithRandom, TaggedContinuation> for WithFormulae {
    fn get(&self, p: &BindPattern, a: &ListParWithRandom) -> Option<ListParWithRandom> {
        Matcher.get(p, a)
    }

    fn pattern_size(&self, p: &BindPattern) -> usize {
        Matcher.pattern_size(p)
    }

    fn data_size(&self, a: &ListParWithRandom) -> usize {
        Matcher.data_size(a)
    }

    fn guard_size(&self, k: &TaggedContinuation) -> Option<GuardSize> {
        Matcher.guard_size(k)
    }

    fn check_commit(&self, k: &TaggedContinuation, matched: &[ListParWithRandom]) -> bool {
        self.decide(k, matched, &guard::unlimited())
            .is_none_or(|decision| decision.verdict == Verdict::Holds)
            && admits_comm(k, matched)
    }

    fn admits_waiting(&self, k: &TaggedContinuation) -> bool {
        Matcher.admits_waiting(k)
    }

    fn charges_guard(&self, k: &TaggedContinuation) -> bool {
        Matcher.charges_guard(k)
    }

    fn guard_budget(&self, k: &TaggedContinuation) -> GuardBudget {
        Matcher.guard_budget(k)
    }

    fn guard_charge(&self, k: &TaggedContinuation, phlo: i64) -> bool {
        Matcher.guard_charge(k, phlo)
    }

    fn is_starved(&self, k: &TaggedContinuation) -> bool {
        Matcher.is_starved(k)
    }

    fn marked_starved(&self, k: &TaggedContinuation, starved: bool) -> Option<TaggedContinuation> {
        Matcher.marked_starved(k, starved)
    }

    fn guard_work(
        &self,
        k: &TaggedContinuation,
        matched: &[ListParWithRandom],
        budget: i64,
    ) -> Option<GuardWork> {
        if !guard::charges(k) {
            return None;
        }
        let decision = self.decide(k, matched, &Cost::create(budget, "guard budget"))?;
        Some(GuardWork {
            verdict: match decision.verdict {
                Verdict::Holds => GuardVerdict::Holds,
                Verdict::DoesNotHold => GuardVerdict::DoesNotHold,
                Verdict::Undecided => GuardVerdict::Undecided,
            },
            phlo: decision.cost.value,
        })
    }
}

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
    wiring: Arc<Wiring>,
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

    fn wire(&self) {
        *self.wiring.cells.lock().unwrap() = Some(self.cells());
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
        self.wire();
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
        let play_wiring = Arc::new(Wiring::default());
        let replay_wiring = Arc::new(Wiring::default());
        let (space, _) = Space::create_with_replay(
            stores.clone(),
            Arc::new(Box::new(WithFormulae(play_wiring.clone()))),
        )
        .unwrap();
        let (_, replay) = Space::create_with_replay(
            stores,
            Arc::new(Box::new(WithFormulae(replay_wiring.clone()))),
        )
        .unwrap();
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
            play: Side {
                runtime: play,
                wiring: play_wiring,
            },
            replay: Side {
                runtime: replay,
                wiring: replay_wiring,
            },
        };
        let root = pair.play.runtime.create_checkpoint().await.root;
        pair.replay.runtime.reset(&root).await.unwrap();
        pair
    }

    async fn step(&mut self, source: &str, seed: u8, extra: &[(&str, Par)]) -> Played {
        let funds = 1_000_000;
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
        let (play, replay) = self.roots().await;
        assert_eq!(play, replay, "post-state root after deploy {seed}");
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
        let theory = WhereTheory {
            name: NAME,
            hash: self.stored.hash,
            parser: &self.parser,
            logic: &self.logic,
        };
        let bound = [BoundVariable {
            name: "c".to_string(),
            sort: "Pattern".to_string(),
            index: 0,
        }];
        lower_where(&theory, &bound, &matches)
            .expect("the condition lowers")
            .guard
    }
}

const INSTALL_SEED: u8 = 1;

async fn install(pair: &mut Pair) -> Theory {
    let source = format!(
        r#"new install(`rho:f1r3lang:theory:install`), ack in {{
             install!("{NAME}", "{}".hexToBytes(), *ack) | for (@_ <- ack) {{ Nil }}
           }}"#,
        hex(REGEX.as_bytes())
    );
    pair.step(&source, INSTALL_SEED, &[]).await;
    let stored = lookup_theory(&pair.play.cells(), NAME)
        .expect("the store is well formed")
        .expect("the theory is bound");
    let parser = ParserImageCache::new()
        .image(&stored)
        .expect("the parser image builds");
    let logic = LogicImages::new()
        .logic(&stored)
        .expect("the logic image builds");
    Theory {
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

    assert!(pair.play.wiring.where_decisions.load(Ordering::Relaxed) > 0);
    assert!(pair.replay.wiring.where_decisions.load(Ordering::Relaxed) > 0);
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
