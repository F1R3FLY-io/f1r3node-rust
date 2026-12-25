#![cfg(feature = "f1r3lang-ddl")]

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use mettail_oslf_image::{
    classify, Checker, Condition, CostSchedule, Engine, Sort, SyntacticEngine, Term, Tier,
    TypedVariable, Verdict as Checked, Written,
};
use models::rhoapi::expr::ExprInstance::ETupleBody;
use models::rhoapi::{BindPattern, ListParWithRandom, Par, TaggedContinuation};
use models::rust::utils::new_etuple_par;
use prost::Message;
use rholang::rust::interpreter::accounting::costs::{
    boolean_and_cost, boolean_or_cost, match_steps_cost, Cost,
};
use rholang::rust::interpreter::accounting::rev_stack::HotStoreCells;
use rholang::rust::interpreter::compiler::compiler::Compiler;
use rholang::rust::interpreter::external_services::ExternalServices;
use rholang::rust::interpreter::f1r3lang_ddl::{
    category, reflect_receive_pattern, reflect_stored_value, FltHole, GroundTerm, InstalledTheory,
    ParserImageCache, ReflectionAllowance, RuntimeTemplatePiece,
};
use rholang::rust::interpreter::f1r3lang_forks::{parse_template, template_term};
use rholang::rust::interpreter::f1r3lang_ground::Processes;
use rholang::rust::interpreter::f1r3lang_oslf::{
    is_where_guard, lower_where, recognise, reflect_term, stored_term, where_guard_tag,
    BoundVariable, Formulae, Guards, LogicImages, NodeEngine, NodeSchedule, Span, SurfaceCondition,
    SurfaceMatches, SurfacePiece, SurfaceTemplate, TheoryLogic, Unresolved, WhereCause, WhereGuard,
    WhereTheory, WhereVerdict,
};
use rholang::rust::interpreter::f1r3lang_theory_store::{lookup_theory, StoredTheory};
use rholang::rust::interpreter::guard::{decide_by, Decide, Decision, Expressions, Verdict};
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
        let parse = parse_template(
            &self.parser,
            sort,
            &[RuntimeTemplatePiece::Text(text.to_string())],
            &[],
        )
        .unwrap_or_else(|error| panic!("`{text}` parses: {error}"));
        let (term, _) = template_term(&self.parser, &parse, &BTreeMap::new(), GENEROUS)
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
            processes: &resolved.processes,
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
            Checked::Undecided(_) => Verdict::Undecided,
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

const NO_DECISION: (Verdict, i64) = (Verdict::DoesNotHold, 0);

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

    let ETupleBody(parts) = guard.exprs[0].expr_instance.clone().expect("a tuple") else {
        panic!("a tuple")
    };
    assert_eq!(parts.ps[0], where_guard_tag());
    assert_eq!(parts.ps[0].unforgeables.len(), 1);
    let mut written_by_hand = parts.ps.clone();
    written_by_hand[0] = RhoString::create_par("mettail-oslf-where/1".to_string());
    let by_hand = new_etuple_par(written_by_hand);
    assert!(!is_where_guard(&by_hand));
    assert_eq!(recognise(&by_hand), None);
    let subject = [i.stored("Pattern", ".*"), i.stored("NFrames", "nNil")];
    assert_eq!(
        i.decide(&by_hand, &subject, AMPLE),
        decided(Verdict::DoesNotHold, 0)
    );
    let as_expression =
        Expressions::default().decide(&by_hand, &subject, &Cost::create(AMPLE, "budget"));
    assert_eq!(as_expression.verdict, Verdict::DoesNotHold);
    assert_eq!(i.decide(&guard, &subject, AMPLE).verdict, Verdict::Holds);

    let compiled = Compiler::source_to_adt(
        r#"for (@x <- @"c" where ("mettail-oslf-where/1", x, x, 0, [], x)) { Nil }"#,
    )
    .expect("the source compiles");
    let source_guard = compiled.receives[0]
        .condition
        .as_ref()
        .expect("the receive has a guard");
    assert!(!is_where_guard(source_guard));
    assert_eq!(recognise(source_guard), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn verdict_and_cost_for_each_tier() {
    let i = installed().await;
    let star = i.stored("Pattern", ".*");
    let frames = i.stored("NFrames", "nAltLeft((?!),nNil)");

    let subject = i.stored("Computation", "nEval(.*,nNil)");
    let guard = i.guard(0, &[], "Computation", pat("(NEval (PStar P) K)"));
    assert_eq!(i.tier(&guard, std::slice::from_ref(&subject)), Tier::S);
    let (matched, steps) = i.steps("(NEval (PStar P) K)", &subject);
    assert!(matched && steps > 0);
    assert_eq!(
        i.decide(&guard, std::slice::from_ref(&subject), AMPLE),
        decided(Verdict::Holds, steps)
    );
    assert_eq!(
        i.in_crate(&guard, std::slice::from_ref(&subject), AMPLE),
        Verdict::Holds
    );

    let guard = i.guard(0, &[], "Computation", pat("(NEval (PAlt P Q) K)").not());
    let (matched, steps) = i.steps("(NEval (PAlt P Q) K)", &subject);
    assert!(!matched);
    assert_eq!(
        i.decide(&guard, std::slice::from_ref(&subject), AMPLE),
        decided(Verdict::Holds, steps)
    );
    assert_eq!(i.in_crate(&guard, &[subject], AMPLE), Verdict::Holds);

    let guard = i.guard(0, &[], "Pattern", dia("(NEval [] (NNil))", Condition::True));
    assert_eq!(i.tier(&guard, std::slice::from_ref(&star)), Tier::E);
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
        i.decide(&guard, std::slice::from_ref(&star), AMPLE),
        decided(Verdict::Holds, matching + reduct)
    );
    assert_eq!(
        i.in_crate(&guard, std::slice::from_ref(&star), AMPLE),
        Verdict::Holds
    );

    let candidate = [star.clone(), frames.clone()];
    let condition = dia("(NEval [] K)", pat("(NReturn (BTrue) K)"));
    let guard = i.guard(0, &[("K", "NFrames", 1)], "Pattern", condition);
    assert_eq!(i.tier(&guard, &candidate), Tier::M);
    let target = i.stored("Computation", "nReturn(yes,nAltLeft((?!),nNil))");
    let (holds, body) = i.steps("(NReturn (BTrue) (NAltLeft (PFail) (NNil)))", &target);
    assert!(holds);
    assert_eq!(body, 0);
    assert_eq!(
        i.decide(&guard, &candidate, AMPLE),
        decided(
            Verdict::Holds,
            matching + len(&target) + body + len(&target)
        )
    );
    assert_eq!(i.in_crate(&guard, &candidate, AMPLE), Verdict::Holds);

    let subject = i.stored("Computation", "nullableCore(nEval((),nNil))");
    let inner = i.stored("Computation", "nEval((),nNil)");
    let condition =
        Condition::tau(pat("(NullableCore (NReturn B (NNil)))")).and(pat("(NDone B)").not());
    let guard = i.guard(0, &[], "Computation", condition);
    assert_eq!(i.tier(&guard, std::slice::from_ref(&subject)), Tier::M);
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
        i.decide(&guard, std::slice::from_ref(&subject), AMPLE),
        decided(Verdict::Holds, whole)
    );
    assert_eq!(
        i.in_crate(&guard, std::slice::from_ref(&subject), AMPLE),
        Verdict::Holds
    );
    assert_eq!(
        i.decide(&guard, std::slice::from_ref(&subject), whole),
        decided(Verdict::Holds, whole)
    );

    let short = before_reduct + reduct - 1;
    assert_eq!(
        i.decide(&guard, std::slice::from_ref(&subject), short),
        decided(Verdict::Undecided, before_reduct)
    );
    assert_eq!(
        i.decide(&guard, std::slice::from_ref(&subject), whole - 1),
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
        i.decide(&guard, std::slice::from_ref(&subject), four + 1),
        decided(Verdict::Undecided, four + cut.1)
    );
    assert_eq!(
        i.decide(&guard, std::slice::from_ref(&subject), 0),
        decided(Verdict::Undecided, 0)
    );
    for budget in [short, whole - 1, four + 1, 0] {
        println!(
            "budget {budget}: the in-crate engine gives {:?}",
            i.in_crate(&guard, std::slice::from_ref(&subject), budget)
        );
    }

    let subject = i.stored("Computation", "forkYes");
    let condition = Condition::tau(pat("(DoneBool (BFalse))")).or(pat("(TwinYes)"));
    let guard = i.guard(0, &[], "Computation", condition);
    assert_eq!(i.tier(&guard, std::slice::from_ref(&subject)), Tier::M);
    let first = i.stored("Computation", "doneBool(yes)");
    let second = reflect_term(i.label(), &t(RULES[1].2)).expect("the reduct reflects");
    assert!(i.steps(RULES[0].1, &subject).0 && i.steps(RULES[1].1, &subject).0);
    assert!(RULES[2..]
        .iter()
        .all(|(_, left, _)| !i.steps(left, &subject).0));
    let compared = |closed: &str, with: &Par| {
        assert_eq!(i.steps(closed, with).1, 0);
        len(&reflect_term(i.label(), &t(closed)).expect("the template reflects")).min(len(with))
    };
    let cost = boolean_or_cost().value
        + i.rules_tried(&subject, RULES.len())
        + len(&first)
        + compared("(DoneBool (BFalse))", &first)
        + len(&second)
        + compared("(DoneBool (BFalse))", &second)
        + compared("(TwinYes)", &subject);
    assert_eq!(
        i.decide(&guard, std::slice::from_ref(&subject), AMPLE),
        decided(Verdict::DoesNotHold, cost)
    );
    assert_eq!(i.in_crate(&guard, &[subject], AMPLE), Verdict::DoesNotHold);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_guard_that_cannot_be_checked_does_not_hold_at_no_cost_and_names_its_cause() {
    let i = installed().await;
    let subject = i.stored("Computation", "forkYes");
    let good = i.guard(0, &[], "Computation", pat("(ForkYes)"));
    assert_eq!(
        i.decide(&good, std::slice::from_ref(&subject), AMPLE),
        decided(Verdict::Holds, len(&subject))
    );
    let mut read = recognise(&good).expect("the guard reads");
    let unknown = WhereGuard {
        theory: [7; 32],
        ..read.clone()
    };
    let other_image = WhereGuard {
        image: [7; 32],
        ..read.clone()
    };
    read.written.pop();
    let graded = Condition::Graded(
        mettail_oslf_image::Label::Tau,
        "1/2".to_string(),
        Box::new(Condition::True),
    );
    let not_a_term = RhoString::create_par("forkYes".to_string());
    let cases: Vec<(&str, Par, Vec<Par>, Unresolved)> = vec![
        (
            "not a where-guard",
            RhoBoolean::create_par(true),
            vec![subject.clone()],
            Unresolved::Guard,
        ),
        ("no subject", good.clone(), vec![], Unresolved::Candidate),
        (
            "not a term",
            good.clone(),
            vec![not_a_term],
            Unresolved::Candidate,
        ),
        (
            "no such theory",
            unknown.to_par(),
            vec![subject.clone()],
            Unresolved::Theory,
        ),
        (
            "another image",
            other_image.to_par(),
            vec![subject.clone()],
            Unresolved::Image,
        ),
        (
            "unreadable bytes",
            read.to_par(),
            vec![subject.clone()],
            Unresolved::Condition,
        ),
        (
            "ill sorted",
            i.guard(0, &[], "Computation", pat("(PFail)")),
            vec![subject.clone()],
            Unresolved::Condition,
        ),
        (
            "graded",
            i.guard(0, &[], "Computation", graded),
            vec![subject.clone()],
            Unresolved::Condition,
        ),
        (
            "missing capture",
            i.guard(0, &[("K", "NFrames", 3)], "Computation", pat("(ForkYes)")),
            vec![subject.clone()],
            Unresolved::Candidate,
        ),
        (
            "a variable twice",
            i.guard(0, &[], "Pattern", pat("(PAlt P P)")),
            vec![i.stored("Pattern", ".|.")],
            Unresolved::Engine,
        ),
    ];
    let formulae = Formulae {
        store: &i.cells,
        images: &i.images,
    };
    for (what, guard, candidate, cause) in cases {
        assert_eq!(
            formulae.check(&guard, &candidate, &Cost::create(AMPLE, "budget")),
            (WhereVerdict::Undecided(WhereCause::Unresolved(cause)), 0),
            "{what}"
        );
        assert_eq!(
            i.decide(&guard, &candidate, AMPLE),
            decided(Verdict::DoesNotHold, 0),
            "{what}"
        );
        assert_eq!(
            i.decide(&guard, &candidate, 0),
            decided(Verdict::DoesNotHold, 0),
            "{what}, with no budget"
        );
    }
}

const AT: Span = Span { start: 0, end: 0 };

fn text(text: &str) -> SurfacePiece {
    SurfacePiece::Text(text.to_string())
}

fn local(name: &str, sort: &str) -> SurfacePiece {
    SurfacePiece::Local {
        name: name.to_string(),
        sort: sort.to_string(),
    }
}

fn value(name: &str) -> SurfacePiece {
    SurfacePiece::Value {
        name: name.to_string(),
    }
}

fn wildcard() -> SurfacePiece {
    SurfacePiece::Wildcard { condition: None }
}

fn template_at(sort: &str, pieces: Vec<SurfacePiece>, span: Span) -> SurfaceTemplate {
    SurfaceTemplate {
        theory: NAME.to_string(),
        sort: sort.to_string(),
        pieces,
        span,
    }
}

fn template(sort: &str, pieces: Vec<SurfacePiece>) -> SurfaceCondition {
    SurfaceCondition::Template(template_at(sort, pieces, AT))
}

fn modality(context: Option<Vec<SurfacePiece>>, body: SurfaceCondition) -> SurfaceCondition {
    SurfaceCondition::Modality {
        context: context.map(|pieces| template_at("Computation", pieces, AT)),
        threshold: None,
        body: Box::new(body),
        span: AT,
    }
}

fn bound() -> Vec<BoundVariable> {
    [
        ("p", "Pattern"),
        ("k", "NFrames"),
        ("c", "Computation"),
        ("flag", "Flag"),
    ]
    .iter()
    .enumerate()
    .map(|(index, (name, sort))| BoundVariable {
        name: name.to_string(),
        sort: sort.to_string(),
        index,
    })
    .collect()
}

impl Installed {
    fn lower(&self, subject: &str, condition: SurfaceCondition) -> Result<Par, (Span, String)> {
        let theory = WhereTheory {
            name: NAME,
            hash: self.theory.hash,
            parser: &self.parser,
            logic: &self.logic,
        };
        let matches = SurfaceMatches {
            subject: subject.to_string(),
            condition,
            span: Span { start: 10, end: 90 },
        };
        match lower_where(&theory, &bound(), &matches) {
            Ok(lowered) => {
                let read = recognise(&lowered.guard).expect("the lowered guard reads");
                assert_eq!(read.written, lowered.written);
                Ok(lowered.guard)
            }
            Err(error) => Err((error.span, error.message)),
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_parsed_condition_lowers_to_the_guard_written_by_hand() {
    let i = installed().await;
    let candidate = [
        i.stored("Pattern", ".*"),
        i.stored("NFrames", "nAltLeft((?!),nNil)"),
        i.stored("Computation", "nullableCore(nEval((),nNil))"),
    ];

    let lowered = i
        .lower(
            "c",
            template(
                "Computation",
                vec![
                    text("nullableCore(nEval("),
                    local("q", "Pattern"),
                    text(","),
                    wildcard(),
                    text("))"),
                ],
            ),
        )
        .expect("example 1 lowers");
    assert_eq!(
        lowered,
        i.guard(2, &[], "Computation", pat("(NullableCore (NEval q _))"))
    );
    assert_eq!(
        i.decide(&lowered, &candidate, AMPLE).verdict,
        Verdict::Holds
    );

    let enabled = vec![text("nEval("), SurfacePiece::ContextHole, text(",nNil)")];
    let lowered = i
        .lower("p", modality(Some(enabled), SurfaceCondition::True(AT)))
        .expect("example 2 lowers");
    assert_eq!(
        lowered,
        i.guard(0, &[], "Pattern", dia("(NEval [] (NNil))", Condition::True))
    );
    assert_eq!(i.tier(&lowered, &candidate), Tier::E);
    assert_eq!(
        i.decide(&lowered, &candidate, AMPLE).verdict,
        Verdict::Holds
    );

    let context = vec![
        text("nEval("),
        SurfacePiece::ContextHole,
        text(","),
        value("k"),
        text(")"),
    ];
    let body = template(
        "Computation",
        vec![text("nReturn(yes,"), value("k"), text(")")],
    );
    let lowered = i
        .lower("p", modality(Some(context), body))
        .expect("example 3 lowers");
    assert_eq!(
        lowered,
        i.guard(
            0,
            &[("k", "NFrames", 1)],
            "Pattern",
            dia("(NEval [] k)", pat("(NReturn (BTrue) k)"))
        )
    );
    assert_eq!(
        i.decide(&lowered, &candidate, AMPLE).verdict,
        Verdict::Holds
    );

    let step = template(
        "Computation",
        vec![
            text("nullableCore(nReturn("),
            local("b", "Flag"),
            text(",nNil))"),
        ],
    );
    let done = template("Computation", vec![text("nDone("), wildcard(), text(")")]);
    let lowered = i
        .lower(
            "c",
            SurfaceCondition::And(
                Box::new(modality(None, step)),
                Box::new(SurfaceCondition::Not(Box::new(done), AT)),
                AT,
            ),
        )
        .expect("example 4 lowers");
    let by_hand =
        Condition::tau(pat("(NullableCore (NReturn b (NNil)))")).and(pat("(NDone _)").not());
    assert_eq!(lowered, i.guard(2, &[], "Computation", by_hand));
    assert_eq!(
        i.decide(&lowered, &candidate, AMPLE).verdict,
        Verdict::Holds
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_condition_that_cannot_be_checked_is_refused_with_its_span() {
    let i = installed().await;
    let whole = Span { start: 10, end: 90 };
    let inner = Span { start: 30, end: 40 };
    let refused = |subject: &str, condition: SurfaceCondition| {
        i.lower(subject, condition)
            .expect_err("the condition is refused")
    };
    let mentions = |(span, message): (Span, String), at: Span, word: &str| {
        assert_eq!(span, at, "{message}");
        assert!(
            message.contains(word),
            "`{message}` does not mention `{word}`"
        );
    };

    mentions(refused("z", SurfaceCondition::True(AT)), whole, "not bound");
    mentions(
        refused("c", template("Pattern", vec![text(".*")])),
        whole,
        "R-SYN-2",
    );
    let condition_hole = SurfacePiece::Wildcard {
        condition: Some(Box::new(modality(None, SurfaceCondition::True(AT)))),
    };
    mentions(
        refused(
            "p",
            template("Pattern", vec![condition_hole, text("|"), wildcard()]),
        ),
        whole,
        "PAlt",
    );
    let enabled = vec![text("nEval("), SurfacePiece::ContextHole, text(",nNil)")];
    let graded = SurfaceCondition::Modality {
        context: Some(template_at("Computation", enabled, AT)),
        threshold: Some("1/2".to_string()),
        body: Box::new(SurfaceCondition::True(AT)),
        span: AT,
    };
    mentions(refused("p", graded), whole, "R-SYN-6");
    let no_schema = SurfaceCondition::Modality {
        context: Some(template_at(
            "Computation",
            vec![text("doneBool("), SurfacePiece::ContextHole, text(")")],
            AT,
        )),
        threshold: None,
        body: Box::new(SurfaceCondition::True(AT)),
        span: AT,
    };
    mentions(refused("flag", no_schema), whole, "schema");
    let ill_sorted_hole = vec![text("nDone("), SurfacePiece::ContextHole, text(")")];
    mentions(
        refused(
            "p",
            modality(Some(ill_sorted_hole), SurfaceCondition::True(AT)),
        ),
        AT,
        "parse",
    );
    mentions(
        refused(
            "p",
            template(
                "Pattern",
                vec![local("q", "Pattern"), text("|"), local("q", "Pattern")],
            ),
        ),
        whole,
        "twice",
    );

    let at = |pieces: Vec<SurfacePiece>, sort: &str| {
        SurfaceCondition::Template(template_at(sort, pieces, inner))
    };
    mentions(
        refused("p", at(vec![text("nEval(")], "Computation")),
        inner,
        "parse",
    );
    mentions(
        refused("p", at(vec![text(".*")], "Regex")),
        inner,
        "not a sort",
    );
    mentions(
        refused("p", at(vec![value("z")], "Pattern")),
        inner,
        "not bound",
    );
    mentions(
        refused("p", at(vec![local("k", "NFrames")], "NFrames")),
        inner,
        "bound by the receive",
    );
    mentions(
        refused("p", at(vec![SurfacePiece::ContextHole], "Pattern")),
        inner,
        "R-SYN-7",
    );
    let mut other = template_at("Pattern", vec![text(".*")], inner);
    other.theory = "Monoid".to_string();
    mentions(
        refused("p", SurfaceCondition::Template(other)),
        inner,
        "Monoid",
    );
    let two_holes = SurfaceCondition::Modality {
        context: Some(template_at(
            "Computation",
            vec![
                text("nEval("),
                SurfacePiece::ContextHole,
                text(","),
                SurfacePiece::ContextHole,
                text(")"),
            ],
            inner,
        )),
        threshold: None,
        body: Box::new(SurfaceCondition::True(AT)),
        span: AT,
    };
    mentions(refused("p", two_holes), inner, "exactly one");
    let wild = SurfaceCondition::Modality {
        context: Some(template_at(
            "Computation",
            vec![
                text("nEval("),
                SurfacePiece::ContextHole,
                text(","),
                wildcard(),
                text(")"),
            ],
            inner,
        )),
        threshold: None,
        body: Box::new(SurfaceCondition::True(AT)),
        span: AT,
    };
    mentions(refused("p", wild), inner, "no wildcard");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_procedure_sends_each_guard_to_its_own() {
    let i = installed().await;
    let budget = Cost::create(AMPLE, "budget");
    let formulae = Formulae {
        store: &i.cells,
        images: &i.images,
    };
    let no_decision = decided(NO_DECISION.0, NO_DECISION.1);

    let source = |guard: &str| {
        let compiled =
            Compiler::source_to_adt(&format!(r#"for (@x <- @"c" where {guard}) {{ Nil }}"#))
                .expect("the source compiles");
        compiled.receives[0]
            .condition
            .clone()
            .expect("the receive has a guard")
    };
    let number = |value: i64| {
        vec![rholang::rust::interpreter::rho_type::RhoNumber::create_par(
            value,
        )]
    };

    let expression = source("x > 2");
    for (candidate, verdict) in [
        (number(5), Verdict::Holds),
        (number(1), Verdict::DoesNotHold),
    ] {
        let continuation = TaggedContinuation {
            guard: Some(expression.clone()),
            ..Default::default()
        };
        let guards = Guards::of_continuation(&continuation, &i.cells, &i.images);
        let alone =
            Expressions::of_continuation(&continuation).decide(&expression, &candidate, &budget);
        assert_eq!(alone.verdict, verdict);
        assert!(alone.cost.value > 0);
        assert_eq!(guards.decide(&expression, &candidate, &budget), alone);
        assert_eq!(
            formulae.decide(&expression, &candidate, &budget),
            no_decision
        );
    }

    let star = [i.stored("Pattern", ".*")];
    let wheres = i.guard(0, &[], "Pattern", dia("(NEval [] (NNil))", Condition::True));
    let continuation = TaggedContinuation {
        guard: Some(wheres.clone()),
        ..Default::default()
    };
    let guards = Guards::of_continuation(&continuation, &i.cells, &i.images);
    let alone = formulae.decide(&wheres, &star, &budget);
    assert_eq!(alone.verdict, Verdict::Holds);
    assert!(alone.cost.value > 0);
    assert_eq!(guards.decide(&wheres, &star, &budget), alone);
    assert_eq!(
        Expressions::of_continuation(&continuation)
            .decide(&wheres, &star, &budget)
            .verdict,
        Verdict::DoesNotHold
    );
    let matched = vec![ListParWithRandom {
        pars: star.to_vec(),
        ..Default::default()
    }];
    assert_eq!(
        decide_by(&guards, &continuation, &matched, &budget),
        Some(alone.clone())
    );
    let short = Cost::create(alone.cost.value - 1, "budget");
    assert_eq!(
        guards.decide(&wheres, &star, &short),
        formulae.decide(&wheres, &star, &short)
    );
    assert_eq!(
        guards.decide(&wheres, &star, &short).verdict,
        Verdict::Undecided
    );

    let ETupleBody(parts) = wheres.exprs[0].expr_instance.clone().expect("a tuple") else {
        panic!("a tuple")
    };
    let mut written_by_hand = parts.ps.clone();
    written_by_hand[0] = RhoString::create_par("mettail-oslf-where/1".to_string());
    let by_hand = new_etuple_par(written_by_hand);
    let as_expression = Expressions::default().decide(&by_hand, &star, &budget);
    assert_eq!(as_expression.verdict, Verdict::DoesNotHold);
    assert_eq!(guards.decide(&by_hand, &star, &budget), as_expression);
    assert_eq!(formulae.decide(&by_hand, &star, &budget), no_decision);

    let from_source = source(r#"("mettail-oslf-where/1", x, x, 0, [], x)"#);
    let candidate = number(5);
    let as_expression = Expressions::default().decide(&from_source, &candidate, &budget);
    assert_eq!(
        guards.decide(&from_source, &candidate, &budget),
        as_expression
    );
    assert_eq!(as_expression.verdict, Verdict::DoesNotHold);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_reduct_the_node_engine_returns_has_a_price_below_the_maximum() {
    let i = installed().await;
    let processes = Processes::default();
    let engine = NodeEngine {
        label: i.label(),
        processes: &processes,
    };
    let schedule = NodeSchedule {
        label: i.label(),
        processes: &processes,
    };
    let filler = t("(PAny)");
    let mut priced = 0;
    for rule in &i.logic.image.rules {
        let mut names = Vec::new();
        variables(&rule.right, &mut names);
        let bindings: Vec<(String, Term)> = names
            .iter()
            .map(|name| (name.clone(), filler.clone()))
            .collect();
        let reduct = engine
            .substitute(&rule.right, &bindings)
            .unwrap_or_else(|| panic!("the right side of {} is substituted", rule.name));
        let price = schedule.substitution(&reduct);
        let stored = reflect_term(i.label(), &reduct)
            .unwrap_or_else(|| panic!("the reduct of {} reflects", rule.name));
        assert_eq!(price, len(&stored) as u64, "{}", rule.name);
        assert!(price < u64::MAX);
        priced += 1;
    }
    assert_eq!(priced, RULES.len());

    let hole = Term::Apply("PStar".to_string(), vec![Term::Hole]);
    assert_eq!(
        engine.substitute(&hole, &[]),
        None,
        "a term the node cannot reflect is not returned by its engine"
    );
    let unbound = t("(PStar p)");
    assert_eq!(engine.substitute(&unbound, &[]), None);
    assert_eq!(
        schedule.substitution(&hole),
        u64::MAX,
        "the branch exists, for a reduct that came from somewhere else"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_closed_template_is_charged_as_the_reducer_charges_an_equality() {
    let i = installed().await;
    let star = i.stored("Pattern", ".*");
    let any = i.stored("Pattern", ".");
    let eps = i.stored("Pattern", "()");
    let eps_star = i.stored("Pattern", "()*");
    let equality = |left: &Par, right: &Par| len(left).min(len(right));

    let wild = i.guard(0, &[], "Pattern", pat("(PStar P)"));
    let (_, walked) = i.steps("(PStar P)", &star);
    assert!(walked > 0);
    assert_eq!(
        i.decide(&wild, std::slice::from_ref(&star), AMPLE),
        decided(Verdict::Holds, walked)
    );

    let named = i.guard(0, &[("c", "Pattern", 1)], "Pattern", pat("(PStar c)"));
    assert_eq!(
        i.decide(&named, &[star.clone(), any.clone()], AMPLE),
        decided(Verdict::Holds, equality(&star, &star))
    );
    assert_eq!(
        i.decide(&named, &[star.clone(), eps.clone()], AMPLE),
        decided(Verdict::DoesNotHold, equality(&star, &eps_star))
    );
    assert_eq!(
        i.decide(&named, &[any.clone(), any.clone()], AMPLE),
        decided(Verdict::DoesNotHold, equality(&any, &star))
    );

    let closed = i.guard(0, &[], "Pattern", pat("(PStar (PAny))"));
    assert_eq!(
        i.decide(&closed, std::slice::from_ref(&star), AMPLE),
        decided(Verdict::Holds, equality(&star, &star))
    );
    assert_eq!(
        i.decide(&closed, std::slice::from_ref(&any), AMPLE),
        decided(Verdict::DoesNotHold, equality(&any, &star))
    );

    let short = equality(&star, &star) - 1;
    let stopped = i.decide(&closed, std::slice::from_ref(&star), short);
    assert_eq!(stopped, decided(Verdict::Undecided, short));
}
