#![cfg(feature = "f1r3lang-ddl")]

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use mettail_oslf_image::{
    classify, Checker, Condition, Sort, SyntacticEngine, Term, Tier, TypedVariable,
    Verdict as Checked, Written,
};
use models::rhoapi::{BindPattern, ListParWithRandom, Par, TaggedContinuation};
use prost::Message;
use rholang::rust::interpreter::accounting::costs::{
    boolean_and_cost, boolean_or_cost, match_steps_cost, Cost,
};
use rholang::rust::interpreter::accounting::rev_stack::HotStoreCells;
use rholang::rust::interpreter::external_services::ExternalServices;
use rholang::rust::interpreter::f1r3lang_ddl::{
    category, parse_term_template, reflect_receive_pattern, reflect_stored_value,
    template_ground_term, FltHole, GroundTerm, InstalledTheory, ParserImageCache,
    ReflectionAllowance, RuntimeTemplatePiece,
};
use rholang::rust::interpreter::f1r3lang_oslf::{
    is_where_guard, recognise, reflect_term, stored_term, Formulae, LogicImages, NodeSchedule,
    TheoryLogic, WhereGuard,
};
use rholang::rust::interpreter::f1r3lang_theory_store::{lookup_theory, StoredTheory};
use rholang::rust::interpreter::guard::{Decide, Decision, Verdict};
use rholang::rust::interpreter::matcher::r#match::Matcher;
use rholang::rust::interpreter::matcher::spatial_matcher::{SpatialMatcherContext, StepBudget};
use rholang::rust::interpreter::rho_runtime::{create_rho_runtime, RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::rho_type::{RhoBoolean, RhoString, RhoTuple2};
use rspace_plus_plus::rspace::rspace::RSpace;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

const REGEX: &str = include_str!("f1r3lang_oslf/regex_nullable.theory");
const NAME: &str = "RegexNullable";

const RULES: [(&str, &str, &str); 19] = [
    ("ForkYesDirect", "(ForkYes)", "(DoneBool (BTrue))"),
    (
        "ForkYesThroughNullable",
        "(ForkYes)",
        "(CallNullable (POptional (PLiteral \"a\")))",
    ),
    ("TwinYesFirst", "(TwinYes)", "(DoneBool (BTrue))"),
    ("TwinYesSecond", "(TwinYes)", "(DoneBool (BTrue))"),
    (
        "NullableCoreDone",
        "(NullableCore (NDone B))",
        "(DoneBool B)",
    ),
    ("NullableFail", "(NEval (PFail) K)", "(NReturn (BFalse) K)"),
    (
        "NullableEpsilon",
        "(NEval (PEpsilon) K)",
        "(NReturn (BTrue) K)",
    ),
    (
        "NullableLiteral",
        "(NEval (PLiteral C) K)",
        "(NReturn (BFalse) K)",
    ),
    ("NullableAny", "(NEval (PAny) K)", "(NReturn (BFalse) K)"),
    ("NullableStar", "(NEval (PStar P) K)", "(NReturn (BTrue) K)"),
    (
        "NullableAlt",
        "(NEval (PAlt P Q) K)",
        "(NEval P (NAltLeft Q K))",
    ),
    (
        "NullableConcat",
        "(NEval (PConcat P Q) K)",
        "(NEval P (NConcatLeft Q K))",
    ),
    ("NullableReturn", "(NReturn B (NNil))", "(NDone B)"),
    (
        "NullableAltLeft",
        "(NReturn B (NAltLeft Q K))",
        "(NEval Q (NAltRight B K))",
    ),
    (
        "NullableAltFalse",
        "(NReturn B (NAltRight (BFalse) K))",
        "(NReturn B K)",
    ),
    (
        "NullableAltTrue",
        "(NReturn B (NAltRight (BTrue) K))",
        "(NReturn (BTrue) K)",
    ),
    (
        "NullableConcatLeft",
        "(NReturn B (NConcatLeft Q K))",
        "(NEval Q (NConcatRight B K))",
    ),
    (
        "NullableConcatFalse",
        "(NReturn B (NConcatRight (BFalse) K))",
        "(NReturn (BFalse) K)",
    ),
    (
        "NullableConcatTrue",
        "(NReturn B (NConcatRight (BTrue) K))",
        "(NReturn B K)",
    ),
];

const GENEROUS: ReflectionAllowance = ReflectionAllowance {
    work: 1_000_000,
    bytes: 1_000_000,
};
const AMPLE: i64 = 1_000_000;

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
    assert!(
        result.errors.is_empty(),
        "deploy errors: {:?}",
        result.errors
    );
    let answers = runtime
        .get_data(&RhoString::create_par("out".to_string()))
        .await;
    let (accepted, _) = RhoTuple2::unapply(&answers[0].a.pars[0]).expect("a pair");
    assert_eq!(
        RhoBoolean::unapply(&accepted),
        Some(true),
        "the install is accepted"
    );
}

fn cells(runtime: &RhoRuntimeImpl) -> HotStoreCells {
    HotStoreCells(
        runtime
            .reducer
            .space
            .hot_store()
            .expect("the space has a hot store"),
    )
}

struct Installed {
    cells: HotStoreCells,
    theory: StoredTheory,
    parser: Arc<InstalledTheory>,
    images: LogicImages,
    logic: Arc<TheoryLogic>,
}

async fn installed() -> Installed {
    let runtime = runtime().await;
    install(&runtime).await;
    let cells = cells(&runtime);
    let theory = lookup_theory(&cells, NAME)
        .expect("the store is well formed")
        .expect("the theory is bound");
    let parser = ParserImageCache::new()
        .image(&theory)
        .expect("the parser image builds");
    let images = LogicImages::new();
    let logic = images.logic(&theory).expect("the logic image builds");
    Installed {
        cells,
        theory,
        parser,
        images,
        logic,
    }
}

impl Installed {
    fn label(&self) -> &str {
        self.parser.label()
    }

    fn stored(&self, sort: &str, text: &str) -> Par {
        let sort = category(&self.parser, sort).expect("a category of the theory");
        let parse = parse_term_template(
            &self.parser,
            sort,
            &[RuntimeTemplatePiece::Text(text.to_string())],
            &[],
        )
        .unwrap_or_else(|error| panic!("`{text}` parses: {error}"));
        let (term, _) = template_ground_term(&self.parser, &parse, &BTreeMap::new(), GENEROUS)
            .expect("the parse is a ground term");
        reflect_stored_value(&self.parser, &term)
    }

    fn steps(&self, pattern: &str, subject: &Par) -> (bool, i64) {
        self.steps_within(pattern, subject, 1_000_000)
    }

    fn steps_within(&self, pattern: &str, subject: &Par, limit: usize) -> (bool, i64) {
        let pattern = t(pattern);
        let mut names = Vec::new();
        variables(&pattern, &mut names);
        let holes: Vec<FltHole> = names.iter().map(FltHole::new).collect();
        let reflected = reflect_receive_pattern(&self.parser, &ground(&pattern), &holes)
            .expect("the pattern reflects");
        let budget = StepBudget::new(limit);
        let matched = SpatialMatcherContext::with_budget(budget.clone())
            .match_result(subject, reflected.pattern);
        (
            matched.is_some(),
            match_steps_cost(limit - budget.left()).value,
        )
    }

    fn guard(
        &self,
        subject: usize,
        captures: &[(&str, &str, usize)],
        sort: &str,
        c: Condition,
    ) -> Par {
        let written = Written {
            sort: Sort::Named(sort.to_string()),
            captures: captures
                .iter()
                .map(|(name, sort, _)| TypedVariable {
                    name: name.to_string(),
                    sort: Sort::Named(sort.to_string()),
                })
                .collect(),
            condition: c,
        };
        WhereGuard {
            theory: self.theory.hash,
            image: self.logic.digest,
            subject,
            captures: captures
                .iter()
                .map(|(name, _, at)| (name.to_string(), *at))
                .collect(),
            written: written.canonical_bytes(),
        }
        .to_par()
    }

    fn decide(&self, guard: &Par, candidate: &[Par], budget: i64) -> Decision {
        let formulae = Formulae {
            store: &self.cells,
            images: &self.images,
        };
        let decision = formulae.decide(guard, candidate, &Cost::create(budget, "budget"));
        assert_eq!(
            formulae.decide(guard, candidate, &Cost::create(budget, "budget")),
            decision,
            "the decision is a function of its arguments"
        );
        assert!(
            decision.cost.value <= budget,
            "the cost is within the budget"
        );
        decision
    }

    fn in_crate(&self, guard: &Par, candidate: &[Par], budget: i64) -> Verdict {
        let formulae = Formulae {
            store: &self.cells,
            images: &self.images,
        };
        let resolved = formulae
            .resolve(guard, candidate)
            .expect("the guard resolves");
        let schedule = NodeSchedule {
            label: self.label(),
        };
        let checker = Checker {
            schedule: &schedule,
            engine: &SyntacticEngine,
        };
        let (verdict, _) = checker.check(
            &resolved.logic.image,
            &resolved.condition,
            &resolved.subject,
            &resolved.captures,
            budget as u64,
        );
        match verdict {
            Checked::Holds => Verdict::Holds,
            Checked::DoesNotHold => Verdict::DoesNotHold,
            Checked::Undecided => Verdict::Undecided,
        }
    }

    fn tier(&self, guard: &Par, candidate: &[Par]) -> Tier {
        let formulae = Formulae {
            store: &self.cells,
            images: &self.images,
        };
        let resolved = formulae
            .resolve(guard, candidate)
            .expect("the guard resolves");
        classify(&resolved.logic.image, &resolved.condition)
    }

    fn rules_tried(&self, redex: &Par, upto: usize) -> i64 {
        RULES[..upto]
            .iter()
            .map(|(_, left, _)| self.steps(left, redex).1)
            .sum()
    }
}

fn t(text: &str) -> Term {
    Term::parse(text).expect("a term")
}

fn pat(text: &str) -> Condition {
    Condition::pattern(text).expect("a pattern")
}

fn variables(term: &Term, out: &mut Vec<String>) {
    match term {
        Term::Variable(name) => {
            if !out.contains(name) {
                out.push(name.clone());
            }
        }
        Term::Apply(_, arguments) => arguments.iter().for_each(|a| variables(a, out)),
        _ => {}
    }
}

fn ground(term: &Term) -> GroundTerm {
    match term {
        Term::Variable(name) => GroundTerm::new("^free", vec![GroundTerm::nullary(name.clone())]),
        Term::Apply(label, arguments) => {
            GroundTerm::new(label.clone(), arguments.iter().map(ground).collect())
        }
        other => panic!("{other} is not written in this test's patterns"),
    }
}

fn len(par: &Par) -> i64 {
    par.encoded_len() as i64
}

fn dia(context: &str, body: Condition) -> Condition {
    Condition::diamond(context, body).expect("a context")
}

fn decided(verdict: Verdict, cost: i64) -> Decision {
    Decision {
        verdict,
        cost: Cost::create(cost, "where condition"),
    }
}

const NO_DECISION: (Verdict, i64) = (Verdict::Undecided, 0);

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stored_terms_read_back_and_reflect_alike() {
    let i = installed().await;
    for (sort, text, term) in [
        ("Computation", "forkYes", "(ForkYes)"),
        (
            "Computation",
            "nEval(.*,nNil)",
            "(NEval (PStar (PAny)) (NNil))",
        ),
        (
            "Computation",
            "nullableCore(nEval((),nNil))",
            "(NullableCore (NEval (PEpsilon) (NNil)))",
        ),
        (
            "NFrames",
            "nAltLeft((?!),nNil)",
            "(NAltLeft (PFail) (NNil))",
        ),
        ("Pattern", ".|()*", "(PAlt (PAny) (PStar (PEpsilon)))"),
    ] {
        let stored = i.stored(sort, text);
        assert_eq!(stored_term(i.label(), &stored), Some(t(term)), "{text}");
        assert_eq!(reflect_term(i.label(), &t(term)), Some(stored), "{text}");
    }
    let literal = t("(PLiteral \"a\")");
    let reflected = reflect_term(i.label(), &literal).expect("a literal reflects");
    assert_eq!(stored_term(i.label(), &reflected), Some(literal));
    assert_eq!(
        stored_term(
            "f1r3lang-theory:another",
            &i.stored("Computation", "forkYes")
        ),
        None
    );
    assert_eq!(
        stored_term(i.label(), &RhoString::create_par("forkYes".to_string())),
        None
    );
    assert_eq!(reflect_term(i.label(), &t("(NEval [] K)")), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_logic_image_is_built_once_from_the_stored_value() {
    let i = installed().await;
    assert_eq!(i.images.builds(), 1);
    let again = i.images.logic(&i.theory).expect("the cache answers");
    assert_eq!(
        i.images.builds(),
        1,
        "the second request is served from the cache"
    );
    assert_eq!(again.digest, i.logic.digest);
    let by_hash = i
        .images
        .logic_by_hash(&i.cells, &i.theory.hash)
        .expect("the store is well formed")
        .expect("the theory is stored");
    assert_eq!(by_hash.digest, i.logic.digest);
    assert_eq!(i.images.builds(), 1);
    assert!(i
        .images
        .logic_by_hash(&i.cells, &[7; 32])
        .unwrap()
        .is_none());

    let elsewhere = LogicImages::new();
    let rebuilt = elsewhere
        .logic(&i.theory)
        .expect("a second node builds the image");
    assert_eq!(rebuilt.digest, i.logic.digest);
    assert_eq!(
        rebuilt.image.canonical_bytes(),
        i.logic.image.canonical_bytes()
    );
    assert_eq!(i.logic.image.theory, NAME);
    assert_eq!(i.logic.image.rules.len(), RULES.len());
    for (rule, (name, left, right)) in i.logic.image.rules.iter().zip(RULES) {
        assert_eq!(
            (rule.name.as_str(), &rule.left, &rule.right),
            (name, &t(left), &t(right))
        );
    }

    let mut corrupt = i.theory.clone();
    corrupt.canonical_value.push(0);
    assert!(elsewhere
        .logic(&StoredTheory {
            hash: [9; 32],
            ..corrupt
        })
        .is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_where_guard_is_ground_data_read_back_exactly() {
    let i = installed().await;
    let guard = i.guard(0, &[("K", "NFrames", 1)], "Pattern", pat("(PStar P)"));
    assert!(is_where_guard(&guard));
    let read = recognise(&guard).expect("the guard reads");
    assert_eq!(read.to_par(), guard);
    assert_eq!((read.theory, read.image), (i.theory.hash, i.logic.digest));
    assert_eq!(
        (read.subject, read.captures),
        (0, vec![("K".to_string(), 1)])
    );
    assert!(guard.locally_free.is_empty() && !guard.connective_used);

    assert!(!is_where_guard(&RhoBoolean::create_par(true)));
    assert_eq!(recognise(&RhoBoolean::create_par(true)), None);
    let pair = RhoTuple2::create_par((
        RhoString::create_par("mettail-oslf-where/1".to_string()),
        RhoBoolean::create_par(true),
    ));
    assert!(is_where_guard(&pair));
    assert_eq!(recognise(&pair), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn verdict_and_cost_for_each_tier() {
    let i = installed().await;
    let star = i.stored("Pattern", ".*");
    let frames = i.stored("NFrames", "nAltLeft((?!),nNil)");

    let subject = i.stored("Computation", "nEval(.*,nNil)");
    let guard = i.guard(0, &[], "Computation", pat("(NEval (PStar P) K)"));
    assert_eq!(i.tier(&guard, &[subject.clone()]), Tier::S);
    let (matched, steps) = i.steps("(NEval (PStar P) K)", &subject);
    assert!(matched && steps > 0);
    assert_eq!(
        i.decide(&guard, &[subject.clone()], AMPLE),
        decided(Verdict::Holds, steps)
    );
    assert_eq!(
        i.in_crate(&guard, &[subject.clone()], AMPLE),
        Verdict::Holds
    );

    let guard = i.guard(0, &[], "Computation", pat("(NEval (PAlt P Q) K)").not());
    let (matched, steps) = i.steps("(NEval (PAlt P Q) K)", &subject);
    assert!(!matched);
    assert_eq!(
        i.decide(&guard, &[subject.clone()], AMPLE),
        decided(Verdict::Holds, steps)
    );
    assert_eq!(i.in_crate(&guard, &[subject], AMPLE), Verdict::Holds);

    let guard = i.guard(0, &[], "Pattern", dia("(NEval [] (NNil))", Condition::True));
    assert_eq!(i.tier(&guard, &[star.clone()]), Tier::E);
    let tried = [
        "(PFail)",
        "(PEpsilon)",
        "(PLiteral C)",
        "(PAny)",
        "(PStar P)",
    ];
    let outcomes: Vec<(bool, i64)> = tried.iter().map(|p| i.steps(p, &star)).collect();
    assert_eq!(
        outcomes.iter().map(|o| o.0).collect::<Vec<_>>(),
        [false, false, false, false, true]
    );
    let matching: i64 = outcomes.iter().map(|o| o.1).sum();
    let reduct = len(&i.stored("Computation", "nReturn(yes,nNil)"));
    assert_eq!(
        i.decide(&guard, &[star.clone()], AMPLE),
        decided(Verdict::Holds, matching + reduct)
    );
    assert_eq!(i.in_crate(&guard, &[star.clone()], AMPLE), Verdict::Holds);

    let candidate = [star.clone(), frames.clone()];
    let condition = dia("(NEval [] K)", pat("(NReturn (BTrue) K)"));
    let guard = i.guard(0, &[("K", "NFrames", 1)], "Pattern", condition);
    assert_eq!(i.tier(&guard, &candidate), Tier::M);
    let target = i.stored("Computation", "nReturn(yes,nAltLeft((?!),nNil))");
    let (holds, body) = i.steps("(NReturn (BTrue) (NAltLeft (PFail) (NNil)))", &target);
    assert!(holds);
    assert_eq!(
        i.decide(&guard, &candidate, AMPLE),
        decided(Verdict::Holds, matching + len(&target) + body)
    );
    assert_eq!(i.in_crate(&guard, &candidate, AMPLE), Verdict::Holds);

    let subject = i.stored("Computation", "nullableCore(nEval((),nNil))");
    let inner = i.stored("Computation", "nEval((),nNil)");
    let condition =
        Condition::tau(pat("(NullableCore (NReturn B (NNil)))")).and(pat("(NDone B)").not());
    let guard = i.guard(0, &[], "Computation", condition);
    assert_eq!(i.tier(&guard, &[subject.clone()]), Tier::M);
    assert!(RULES.iter().all(|(_, left, _)| !i.steps(left, &subject).0));
    assert!(RULES[..6]
        .iter()
        .all(|(_, left, _)| !i.steps(left, &inner).0));
    assert!(i.steps(RULES[6].1, &inner).0);
    let before_reduct =
        boolean_and_cost().value + i.rules_tried(&subject, RULES.len()) + i.rules_tried(&inner, 7);
    let reduct = len(&i.stored("Computation", "nReturn(yes,nNil)"));
    let target = i.stored("Computation", "nullableCore(nReturn(yes,nNil))");
    let (holds, body) = i.steps("(NullableCore (NReturn B (NNil)))", &target);
    let (done, right) = i.steps("(NDone B)", &subject);
    assert!(holds && !done);
    let whole = before_reduct + reduct + body + right;
    assert_eq!(
        i.decide(&guard, &[subject.clone()], AMPLE),
        decided(Verdict::Holds, whole)
    );
    assert_eq!(
        i.in_crate(&guard, &[subject.clone()], AMPLE),
        Verdict::Holds
    );
    assert_eq!(
        i.decide(&guard, &[subject.clone()], whole),
        decided(Verdict::Holds, whole)
    );

    let short = before_reduct + reduct - 1;
    assert_eq!(
        i.decide(&guard, &[subject.clone()], short),
        decided(Verdict::Undecided, before_reduct)
    );
    assert_eq!(
        i.decide(&guard, &[subject.clone()], whole - 1),
        decided(
            Verdict::Undecided,
            whole - right
                + i.steps_within("(NDone B)", &subject, (right - 1) as usize)
                    .1
        )
    );
    let four = boolean_and_cost().value + i.rules_tried(&subject, 4);
    let cut = i.steps_within(RULES[4].1, &subject, 1);
    assert!(!cut.0 && cut.1 <= 1);
    assert_eq!(
        i.decide(&guard, &[subject.clone()], four + 1),
        decided(Verdict::Undecided, four + cut.1)
    );
    assert_eq!(
        i.decide(&guard, &[subject.clone()], 0),
        decided(Verdict::Undecided, 0)
    );
    for budget in [short, whole - 1, four + 1, 0] {
        println!(
            "budget {budget}: the in-crate engine gives {:?}",
            i.in_crate(&guard, &[subject.clone()], budget)
        );
    }

    let subject = i.stored("Computation", "forkYes");
    let condition = Condition::tau(pat("(DoneBool (BFalse))")).or(pat("(TwinYes)"));
    let guard = i.guard(0, &[], "Computation", condition);
    assert_eq!(i.tier(&guard, &[subject.clone()]), Tier::M);
    let first = i.stored("Computation", "doneBool(yes)");
    let second = reflect_term(i.label(), &t(RULES[1].2)).expect("the reduct reflects");
    assert!(i.steps(RULES[0].1, &subject).0 && i.steps(RULES[1].1, &subject).0);
    assert!(RULES[2..]
        .iter()
        .all(|(_, left, _)| !i.steps(left, &subject).0));
    let cost = boolean_or_cost().value
        + i.rules_tried(&subject, RULES.len())
        + len(&first)
        + i.steps("(DoneBool (BFalse))", &first).1
        + len(&second)
        + i.steps("(DoneBool (BFalse))", &second).1
        + i.steps("(TwinYes)", &subject).1;
    assert_eq!(
        i.decide(&guard, &[subject.clone()], AMPLE),
        decided(Verdict::DoesNotHold, cost)
    );
    assert_eq!(i.in_crate(&guard, &[subject], AMPLE), Verdict::DoesNotHold);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_decision_at_no_cost_when_the_guard_cannot_be_checked() {
    let i = installed().await;
    let subject = i.stored("Computation", "forkYes");
    let good = i.guard(0, &[], "Computation", pat("(ForkYes)"));
    assert_eq!(
        i.decide(&good, &[subject.clone()], AMPLE),
        decided(Verdict::Holds, 0)
    );
    let no_decision = decided(NO_DECISION.0, NO_DECISION.1);
    let mut read = recognise(&good).expect("the guard reads");

    assert_eq!(
        i.decide(&RhoBoolean::create_par(true), &[subject.clone()], AMPLE),
        no_decision
    );
    assert_eq!(i.decide(&good, &[], AMPLE), no_decision, "no subject");
    assert_eq!(
        i.decide(
            &good,
            &[RhoString::create_par("forkYes".to_string())],
            AMPLE
        ),
        no_decision,
        "the subject is not a term of the theory"
    );
    let unknown = WhereGuard {
        theory: [7; 32],
        ..read.clone()
    };
    assert_eq!(
        i.decide(&unknown.to_par(), &[subject.clone()], AMPLE),
        no_decision
    );
    let other_image = WhereGuard {
        image: [7; 32],
        ..read.clone()
    };
    assert_eq!(
        i.decide(&other_image.to_par(), &[subject.clone()], AMPLE),
        no_decision
    );
    read.written.pop();
    assert_eq!(
        i.decide(&read.to_par(), &[subject.clone()], AMPLE),
        no_decision
    );

    let ill_sorted = i.guard(0, &[], "Computation", pat("(PFail)"));
    assert_eq!(
        i.decide(&ill_sorted, &[subject.clone()], AMPLE),
        no_decision
    );
    let graded = i.guard(
        0,
        &[],
        "Computation",
        Condition::Graded(
            mettail_oslf_image::Label::Tau,
            "1/2".to_string(),
            Box::new(Condition::True),
        ),
    );
    assert_eq!(i.decide(&graded, &[subject.clone()], AMPLE), no_decision);
    let missing_capture = i.guard(0, &[("K", "NFrames", 3)], "Computation", pat("(ForkYes)"));
    assert_eq!(
        i.decide(&missing_capture, &[subject.clone()], AMPLE),
        no_decision
    );

    let pattern = i.stored("Pattern", ".|.");
    let twice = i.guard(0, &[], "Pattern", pat("(PAlt P P)"));
    assert_eq!(i.decide(&twice, &[pattern], AMPLE), no_decision);
}
