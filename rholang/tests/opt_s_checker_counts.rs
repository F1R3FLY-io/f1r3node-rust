#![cfg(feature = "f1r3lang-ddl")]

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use mettail_oslf_image::{
    Checker, Condition, CostSchedule, Engine, Matching, Sort, Term, Verdict as Checked, Written,
};
use models::rhoapi::{BindPattern, ListParWithRandom, Par, TaggedContinuation};
use prost::Message;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::accounting::rev_stack::HotStoreCells;
use rholang::rust::interpreter::external_services::ExternalServices;
use rholang::rust::interpreter::f1r3lang_oslf::{
    reflect_term, Formulae, LogicImages, NodeEngine, NodeSchedule, TheoryLogic, WhereGuard,
};
use rholang::rust::interpreter::f1r3lang_theory_store::{lookup_theory, StoredTheory};
use rholang::rust::interpreter::matcher::r#match::Matcher;
use rholang::rust::interpreter::rho_runtime::{create_rho_runtime, RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::rho_type::{RhoBoolean, RhoString, RhoTuple2};
use rspace_plus_plus::rspace::rspace::RSpace;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

const REGEX: &str = include_str!("f1r3lang_oslf/regex_nullable.theory");
const NAME: &str = "RegexNullable";

static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn alone() -> std::sync::MutexGuard<'static, ()> {
    ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

async fn runtime() -> RhoRuntimeImpl {
    let mut kvm = InMemoryStoreManager::new();
    let stores = kvm.r_space_stores().await.unwrap();
    let (space, _replay) =
        RSpace::<Par, BindPattern, ListParWithRandom, TaggedContinuation>::create_with_replay(
            stores,
            Arc::new(Box::new(Matcher)),
        )
        .unwrap();
    let runtime = create_rho_runtime(
        space,
        Arc::new(HashMap::new()),
        true,
        &mut Vec::new(),
        ExternalServices::noop(),
    )
    .await
    .expect("the runtime starts");
    runtime.cost.set(Cost::unsafe_max());
    runtime
}

async fn install(runtime: &RhoRuntimeImpl) {
    let term = format!(
        r#"new install(`rho:f1r3lang:theory:install`), ack in {{
             install!("{NAME}", "{}".hexToBytes(), *ack) | for (@r <- ack) {{ @"out"!(r) }}
           }}"#,
        hex(REGEX.as_bytes())
    );
    let result = runtime
        .evaluate(
            &term,
            Cost::unsafe_max(),
            HashMap::new(),
            Blake2b512Random::create_from_bytes(&[1; 32]),
        )
        .await
        .expect("the deploy evaluates");
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    let answers = runtime
        .get_data(&RhoString::create_par("out".to_string()))
        .await;
    let (accepted, _) = RhoTuple2::unapply(&answers[0].a.pars[0]).expect("a pair");
    assert_eq!(RhoBoolean::unapply(&accepted), Some(true));
}

struct Installed {
    cells: HotStoreCells,
    theory: StoredTheory,
    images: LogicImages,
    logic: Arc<TheoryLogic>,
}

async fn installed() -> Installed {
    let runtime = runtime().await;
    install(&runtime).await;
    let cells = HotStoreCells(
        runtime
            .reducer
            .space
            .hot_store()
            .expect("the space has a hot store"),
    );
    let theory = lookup_theory(&cells, NAME)
        .expect("the store is well formed")
        .expect("the theory is bound");
    let images = LogicImages::new();
    let logic = images.logic(&theory).expect("the logic image builds");
    Installed {
        cells,
        theory,
        images,
        logic,
    }
}

fn nodes(term: &Term) -> u64 {
    match term {
        Term::Apply(_, arguments) => 1 + arguments.iter().map(nodes).sum::<u64>(),
        _ => 1,
    }
}

fn head(term: &Term) -> Option<&str> {
    match term {
        Term::Apply(label, _) => Some(label),
        _ => None,
    }
}

#[derive(Default)]
struct Counts {
    match_calls: Cell<u64>,
    matched: Cell<u64>,
    failed: Cell<u64>,
    failed_other_head: Cell<u64>,
    other_outcome: Cell<u64>,
    steps: Cell<u64>,
    steps_failed: Cell<u64>,
    steps_failed_other_head: Cell<u64>,
    subject_nodes_to_par: Cell<u64>,
    pattern_nodes_copied: Cell<u64>,
    bindings_from_par: Cell<u64>,
    substitute_calls: Cell<u64>,
    binding_nodes_to_par: Cell<u64>,
    price_match_calls: Cell<u64>,
    price_substitution_calls: Cell<u64>,
    reduct_nodes_to_par: Cell<u64>,
    price_boolean_calls: Cell<u64>,
    head_mismatch_steps: RefCell<BTreeMap<(String, String), BTreeSet<u64>>>,
}

fn bump(cell: &Cell<u64>, by: u64) {
    cell.set(cell.get() + by);
}

struct Counting<'a> {
    engine: NodeEngine<'a>,
    schedule: NodeSchedule<'a>,
    counts: &'a Counts,
}

impl Engine for Counting<'_> {
    fn match_term(
        &self,
        pattern: &Term,
        subject: &Term,
        bindings: &mut Vec<(String, Term)>,
        step_limit: u64,
    ) -> (Matching, u64) {
        let before = bindings.len();
        let (outcome, steps) = self
            .engine
            .match_term(pattern, subject, bindings, step_limit);
        let c = self.counts;
        bump(&c.match_calls, 1);
        bump(&c.steps, steps);
        bump(&c.subject_nodes_to_par, nodes(subject));
        bump(&c.pattern_nodes_copied, nodes(pattern));
        bump(&c.bindings_from_par, (bindings.len() - before) as u64);
        let other_head = head(pattern).is_some() && head(pattern) != head(subject);
        match outcome {
            Matching::Matched => bump(&c.matched, 1),
            Matching::Failed => {
                bump(&c.failed, 1);
                bump(&c.steps_failed, steps);
                if other_head {
                    c.head_mismatch_steps
                        .borrow_mut()
                        .entry((
                            pattern.to_string(),
                            head(subject).unwrap_or_default().to_string(),
                        ))
                        .or_default()
                        .insert(steps);
                    bump(&c.failed_other_head, 1);
                    bump(&c.steps_failed_other_head, steps);
                }
            }
            _ => bump(&c.other_outcome, 1),
        }
        (outcome, steps)
    }

    fn substitute(&self, template: &Term, bindings: &[(String, Term)]) -> Option<Term> {
        bump(&self.counts.substitute_calls, 1);
        bump(
            &self.counts.binding_nodes_to_par,
            bindings.iter().map(|(_, term)| nodes(term)).sum(),
        );
        self.engine.substitute(template, bindings)
    }
}

impl CostSchedule for Counting<'_> {
    fn boolean_and(&self) -> u64 {
        bump(&self.counts.price_boolean_calls, 1);
        self.schedule.boolean_and()
    }

    fn boolean_or(&self) -> u64 {
        bump(&self.counts.price_boolean_calls, 1);
        self.schedule.boolean_or()
    }

    fn match_steps(&self, steps: u64) -> u64 {
        bump(&self.counts.price_match_calls, 1);
        self.schedule.match_steps(steps)
    }

    fn substitution(&self, reduct: &Term) -> u64 {
        bump(&self.counts.price_substitution_calls, 1);
        bump(&self.counts.reduct_nodes_to_par, nodes(reduct));
        self.schedule.substitution(reduct)
    }
}

fn alternation(literals: usize) -> String {
    let literal = "(PLiteral \"a\")".to_string();
    (1..literals).fold(literal.clone(), |rest, _| {
        format!("(PAlt {literal} {rest})")
    })
}

fn subject(literals: usize) -> Term {
    Term::parse(&format!(
        "(NullableCore (NEval {} (NNil)))",
        alternation(literals)
    ))
    .expect("a term")
}

fn steps_deep(depth: usize, body: Condition) -> Condition {
    (0..depth).fold(body, |body, _| Condition::tau(body))
}

impl Installed {
    fn run(&self, subject: &Term, condition: Condition, budget: u64) -> (Checked, u64, Counts) {
        let label = rholang::rust::interpreter::f1r3lang_ddl::theory_tag_label(&self.theory.hash);
        let stored = reflect_term(&label, subject).expect("the subject reflects");
        let written = Written {
            sort: Sort::Named("Computation".to_string()),
            captures: Vec::new(),
            condition,
        };
        let guard = WhereGuard {
            theory: self.theory.hash,
            image: self.logic.digest,
            subject: 0,
            captures: Vec::new(),
            written: written.canonical_bytes(),
        }
        .to_par();
        let formulae = Formulae {
            store: &self.cells,
            images: &self.images,
        };
        let resolved = formulae
            .resolve(&guard, std::slice::from_ref(&stored))
            .unwrap_or_else(|_| panic!("the guard resolves"));
        let counts = Counts::default();
        let (verdict, cost) = {
            let counting = Counting {
                engine: NodeEngine {
                    label: &resolved.label,
                },
                schedule: NodeSchedule {
                    label: &resolved.label,
                },
                counts: &counts,
            };
            let checker = Checker {
                schedule: &counting,
                engine: &counting,
            };
            checker.check(
                &resolved.logic.image,
                &resolved.condition,
                &resolved.subject,
                &resolved.captures,
                budget,
            )
        };
        let (plain, plain_cost) = formulae.check(
            &guard,
            std::slice::from_ref(&stored),
            &Cost::create(budget as i64, "budget"),
        );
        assert_eq!(plain_cost as u64, cost, "counting changes no charge");
        let _ = plain;
        (verdict, cost, counts)
    }
}

fn report(name: &str, verdict: Checked, cost: u64, c: &Counts) {
    println!("  {name}: verdict {verdict:?}, charged {cost}");
    println!(
        "    rule attempts {} = matched {} + failed {} + other {}",
        c.match_calls.get(),
        c.matched.get(),
        c.failed.get(),
        c.other_outcome.get()
    );
    println!(
        "    failed with another head constructor {} of {} failed",
        c.failed_other_head.get(),
        c.failed.get()
    );
    println!(
        "    match steps charged {}: on failed {}, on failed with another head {}",
        c.steps.get(),
        c.steps_failed.get(),
        c.steps_failed_other_head.get()
    );
    println!(
        "    schedule.match_steps calls {} ({} per attempt)",
        c.price_match_calls.get(),
        c.price_match_calls.get() / c.match_calls.get().max(1)
    );
    println!(
        "    term nodes turned into Par: subjects {}, binding values {}, reducts for pricing {}",
        c.subject_nodes_to_par.get(),
        c.binding_nodes_to_par.get(),
        c.reduct_nodes_to_par.get()
    );
    println!(
        "    pattern nodes copied {}, bindings read back from Par {}, substitutions {}, \
         substitution pricings {}, boolean pricings {}",
        c.pattern_nodes_copied.get(),
        c.bindings_from_par.get(),
        c.substitute_calls.get(),
        c.price_substitution_calls.get(),
        c.price_boolean_calls.get()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn counts_of_the_checker_on_the_node_engine() {
    let _alone = alone();
    let start = shared::rust::perf_counters::snapshot();
    let i = installed().await;
    let before = shared::rust::perf_counters::snapshot();
    let compiles = before
        .since(&start)
        .get(shared::rust::perf_counters::Counter::SourceCompile);
    println!("source_compile over one runtime start and one install deploy: {compiles}");
    assert_eq!(compiles > 0, shared::rust::perf_counters::enabled());
    let (mut cases, mut attempts, mut prices) = (0u64, 0u64, 0u64);
    let image = &i.logic.image;
    println!(
        "image: {} rules ({} withheld), {} schemata, {} reactive entries, {} canonical bytes",
        image.rules.len(),
        image.rules.iter().filter(|r| r.withheld.is_some()).count(),
        image.schemata.len(),
        image.reactive.iter().map(|(_, e)| e.len()).sum::<usize>(),
        image.canonical_bytes().len()
    );
    println!(
        "stored theory value: {} canonical bytes",
        i.theory.canonical_value.len()
    );
    let mut heads: Vec<&str> = image.rules.iter().filter_map(|r| head(&r.left)).collect();
    heads.sort();
    heads.dedup();
    println!(
        "distinct head constructors of rule left sides: {}",
        heads.len()
    );
    let fails = Condition::pattern("(TwinYes)").expect("a pattern");
    let mut mismatches: BTreeMap<(String, String), BTreeSet<u64>> = BTreeMap::new();
    for budget in [1_000_000u64, i64::MAX as u64] {
        println!("budget {budget}");
        for literals in [1usize, 4, 16, 64] {
            let term = subject(literals);
            let label = rholang::rust::interpreter::f1r3lang_ddl::theory_tag_label(&i.theory.hash);
            println!(
                "    subject {} nodes, {} stored bytes",
                nodes(&term),
                reflect_term(&label, &term)
                    .expect("the subject reflects")
                    .encoded_len()
            );
            for depth in [1usize, 4, 16] {
                cases += 2;
                let (verdict, cost, counts) =
                    i.run(&term, steps_deep(depth, Condition::True), budget);
                report(
                    &format!("{literals} literals, {depth} steps, body true"),
                    verdict,
                    cost,
                    &counts,
                );
                attempts += counts.match_calls.get();
                prices += counts.price_match_calls.get()
                    + counts.price_substitution_calls.get()
                    + counts.price_boolean_calls.get();
                let (verdict, cost, counts) =
                    i.run(&term, steps_deep(depth, fails.clone()), budget);
                report(
                    &format!("{literals} literals, {depth} steps, body fails"),
                    verdict,
                    cost,
                    &counts,
                );
                attempts += counts.match_calls.get();
                prices += counts.price_match_calls.get()
                    + counts.price_substitution_calls.get()
                    + counts.price_boolean_calls.get();
                for (pair, steps) in counts.head_mismatch_steps.borrow().iter() {
                    mismatches.entry(pair.clone()).or_default().extend(steps);
                }
            }
        }
    }
    let varying = mismatches.values().filter(|steps| steps.len() > 1).count();
    println!(
        "head mismatches: {} (rule left side, subject head) pairs, {} with more than one step count",
        mismatches.len(),
        varying
    );
    let mut by_count: BTreeMap<u64, usize> = BTreeMap::new();
    for steps in mismatches.values() {
        for step in steps {
            *by_count.entry(*step).or_default() += 1;
        }
    }
    println!("head mismatches: pairs by steps charged {by_count:?}");
    for ((left, subject_head), steps) in &mismatches {
        println!("    {left} against {subject_head}: {steps:?}");
    }
    use shared::rust::perf_counters::Counter;
    let counted = shared::rust::perf_counters::snapshot().since(&before);
    println!(
        "counters over {cases} cases, each run twice (wrapper and Formulae::check): \
         where_check {}, rule_attempt {}, price_call {}, term_reflect {}, source_compile {}",
        counted.get(Counter::WhereCheck),
        counted.get(Counter::RuleAttempt),
        counted.get(Counter::PriceCall),
        counted.get(Counter::TermReflect),
        counted.get(Counter::SourceCompile)
    );
    println!("wrapper totals: rule attempts {attempts}, price calls {prices}");
    if shared::rust::perf_counters::enabled() {
        assert_eq!(counted.get(Counter::WhereCheck), cases);
        assert_eq!(counted.get(Counter::RuleAttempt), 2 * attempts);
        assert_eq!(counted.get(Counter::PriceCall), 2 * prices);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_budget_below_the_cost_is_undecided_and_at_the_cost_decides_alike() {
    let _alone = alone();
    let i = installed().await;
    let fails = Condition::pattern("(TwinYes)").expect("a pattern");
    let mut cases = 0u64;
    let mut budgets = 0u64;
    for literals in [1usize, 4] {
        let term = subject(literals);
        for depth in [1usize, 2, 4, 8] {
            for body in [Condition::True, fails.clone()] {
                let condition = steps_deep(depth, body.clone())
                    .and(steps_deep(1, body.clone()).not())
                    .or(steps_deep(depth, body));
                let (unlimited, cost, _) = i.run(&term, condition.clone(), i64::MAX as u64);
                assert!(!unlimited.is_undecided());
                cases += 1;
                let below: Vec<u64> = if cost <= 400 {
                    (0..cost).collect()
                } else {
                    (0..200)
                        .chain((200..cost - 200).step_by(97))
                        .chain(cost - 200..cost)
                        .collect()
                };
                for budget in below {
                    let (verdict, charged, _) = i.run(&term, condition.clone(), budget);
                    assert_eq!(
                        verdict,
                        Checked::Undecided(mettail_oslf_image::Cause::Budget)
                    );
                    assert!(charged <= budget);
                    budgets += 1;
                }
                for budget in [cost, cost + 1, cost * 2] {
                    let (verdict, charged, _) = i.run(&term, condition.clone(), budget);
                    assert_eq!((verdict, charged), (unlimited, cost));
                    budgets += 1;
                }
            }
        }
    }
    println!("budget sweep: {cases} conditions, {budgets} budgets");
}
