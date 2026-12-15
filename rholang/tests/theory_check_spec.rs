#![cfg(feature = "f1r3lang-ddl")]
//! The theory check (T-3d): terms and typed channels against installed
//! theories, end to end through the runtime.

use std::collections::HashMap;
use std::sync::Arc;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::Par;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::accounting::rev_stack::HotStoreCells;
use rholang::rust::interpreter::compiler::compiler::Compiler;
use rholang::rust::interpreter::compiler::theory_check::{
    self, TheoryContext, TheoryLookup, CONVERSION_ALLOWANCE_PER_BYTE,
};
use rholang::rust::interpreter::errors::InterpreterError;
use rholang::rust::interpreter::f1r3lang_ddl::{
    elaborate_theory, install_theory, InstalledTheory, ReflectionAllowance,
};
use rholang::rust::interpreter::f1r3lang_theory_store::lookup_theory;
use rholang::rust::interpreter::interpreter::EvaluateResult;
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::rho_type::RhoString;
use rholang::rust::interpreter::test_utils::resources::{
    create_runtimes, replay_charged, with_runtime,
};
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

/// A first-order stand-in for System F, enough for the example's terms:
/// `x` and `y` are constants, `lam v. b` and juxtaposition are constructors.
/// It has no binders: at mettail-rust 529a472d a term with a bound or free
/// variable has no stored form ("native variable has no portable identity
/// projection"). An abstraction is written with its parentheses,
/// `(lam v. b)`: with a separate rule for parentheses the example's term
/// has two parses, and without one it has none.
const SYSTEM_F: &str = r#"
Theory SystemF() {
  Types { Term; Type; }
  Exports { Term; }
  Terms {
    X    . |- "x" : Term;
    Y    . |- "y" : Term;
    Lam  . v:Term, body:Term |- "(" "lam" v "." body ")" : Term;
    App  . fun:Term, arg:Term |- fun arg : Term;
    Unit . |- "unit" : Type;
  }
}
"#;

/// The install deploy for a theory (Session B's T-3c system process).
fn install_deploy(name: &str, source: &str) -> String {
    let hex: String = source.bytes().map(|byte| format!("{byte:02x}")).collect();
    format!(
        r#"new install(`rho:f1r3lang:theory:install`), ack in {{
             install!("{name}", "{hex}".hexToBytes(), *ack) | for (@r <- ack) {{ @"installed {name}"!(r) }}
           }}"#
    )
}

async fn evaluate(runtime: &RhoRuntimeImpl, source: &str, phlo: i64) -> EvaluateResult {
    runtime
        .evaluate(
            source,
            Cost::create(phlo, "theory check spec".to_string()),
            HashMap::new(),
            Blake2b512Random::create_from_bytes(&[]),
        )
        .await
        .expect("evaluation runs")
}

/// Install SystemF in the runtime's space, by a deploy.
async fn install_system_f(runtime: &RhoRuntimeImpl) {
    let installed = evaluate(runtime, &install_deploy("SystemF", SYSTEM_F), i64::MAX).await;
    assert!(installed.errors.is_empty(), "{:?}", installed.errors);
    let stored = lookup_theory(
        &HotStoreCells(runtime.reducer.space.hot_store().expect("a hot store")),
        "SystemF",
    )
    .expect("the store is well formed");
    assert!(stored.is_some(), "SystemF was not installed");
}

async fn data_at(runtime: &RhoRuntimeImpl, channel: &str) -> Vec<Par> {
    runtime
        .get_data(&RhoString::create_par(channel.to_string()))
        .await
        .into_iter()
        .flat_map(|datum| datum.a.pars)
        .collect()
}

/// Run `source` on a runtime with SystemF installed and return the result
/// and, for each channel asked about, how many data are left on it.
async fn run(
    source: &str,
    phlo: i64,
    channels: &'static [&'static str],
) -> (EvaluateResult, Vec<usize>) {
    let source = source.to_string();
    let mut outcome = None;
    let slot = &mut outcome;
    with_runtime("theory-check-", |runtime| async move {
        install_system_f(&runtime).await;
        let result = evaluate(&runtime, &source, phlo).await;
        let mut counts = Vec::new();
        for channel in channels {
            counts.push(data_at(&runtime, channel).await.len());
        }
        *slot = Some((result, counts));
    })
    .await;
    outcome.expect("the runtime ran")
}

fn theory_error(result: &EvaluateResult) -> (String, String, String, String) {
    match result.errors.as_slice() {
        [error @ InterpreterError::TheoryError {
            theory,
            ty,
            problem,
            ..
        }] => (
            theory.clone(),
            ty.clone(),
            problem.clone(),
            error.to_string(),
        ),
        other => panic!("expected one theory error, got {other:?}"),
    }
}

// ---- the exit test ----

const EXAMPLE: &str = r#"new s : SystemF, out(`rho:io:stdout`) in {
  let t = SystemF:Term`(lam x. x) y` in {
    for( @SystemF:Term`${f} ${arg}` <- s ){ out!("got an application") }
    | s!( t )
  }
}"#;

#[tokio::test]
async fn the_systemf_example_runs_end_to_end() {
    let (result, _) = run(EXAMPLE, i64::MAX, &[]).await;
    assert!(result.errors.is_empty(), "{:?}", result.errors);
}

/// The example with the continuation replaced by one that shows what `f`
/// and `arg` are bound to: each is sent on a typed channel of its own, and a
/// receive with a ground term pattern answers on a public name only if the
/// value is the term expected.
const EXAMPLE_OBSERVED: &str = r#"new s : SystemF, sf : SystemF, sa : SystemF in {
  let t = SystemF:Term`(lam x. x) y` in {
    for( @SystemF:Term`${f} ${arg}` <- s ){ @"fired"!(true) | sf!(f) | sa!(arg) }
    | s!( t )
  }
  | for( @SystemF:Term`(lam x. x)` <- sf ){ @"f is lam x. x"!(true) }
  | for( @SystemF:Term`y` <- sa ){ @"arg is y"!(true) }
  | for( @SystemF:Term`y` <- sf ){ @"f is y"!(true) }
  | for( @SystemF:Term`(lam x. x)` <- sa ){ @"arg is lam x. x"!(true) }
}"#;

#[tokio::test]
async fn the_receive_fires_with_f_and_arg_bound() {
    let (result, counts) = run(
        EXAMPLE_OBSERVED,
        i64::MAX,
        &[
            "fired",
            "f is lam x. x",
            "arg is y",
            "f is y",
            "arg is lam x. x",
        ],
    )
    .await;
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    assert_eq!(counts, [1, 1, 1, 0, 0]);
}

#[tokio::test]
async fn a_term_that_is_not_an_application_does_not_match_the_pattern() {
    let (result, counts) = run(
        r#"new s : SystemF in {
             for( @SystemF:Term`${f} ${arg}` <- s ){ @"fired"!(true) } | s!( SystemF:Term`(lam x. y)` )
           }"#,
        i64::MAX,
        &["fired"],
    )
    .await;
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    assert_eq!(counts, [0]);
}

#[tokio::test]
async fn terms_compare_and_match_by_their_stored_form() {
    let (result, counts) = run(
        r#"new s : SystemF in {
             if (SystemF:Term`x   y` == SystemF:Term`x y`) { @"same"!(true) } |
             if (SystemF:Term`x y` != SystemF:Term`y x`) { @"different"!(true) } |
             match SystemF:Term`(lam x. y) x` { SystemF:Term`${g} x` => { @"matched"!(true) | s!(g) } } |
             for( @SystemF:Term`(lam x. y)` <- s ){ @"g is lam x. y"!(true) }
           }"#,
        i64::MAX,
        &["same", "different", "matched", "g is lam x. y"],
    )
    .await;
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    assert_eq!(counts, [1, 1, 1, 1]);
}

// ---- with no theory installed ----

#[tokio::test]
async fn with_no_theory_installed_the_example_is_a_deploy_error_naming_the_theory() {
    let mut errors = Vec::new();
    let slot = &mut errors;
    with_runtime("theory-check-", |runtime| async move {
        *slot = evaluate(&runtime, EXAMPLE, i64::MAX).await.errors;
    })
    .await;
    match errors.as_slice() {
        [InterpreterError::TheoryError {
            theory, problem, ..
        }] => {
            assert_eq!(theory, "SystemF");
            assert!(
                problem.contains("no theory named SystemF is installed"),
                "{problem}"
            );
        }
        other => panic!("expected the unknown-theory error, got {other:?}"),
    }
}

/// Outside the interpreter's compile step the check is not active, and the
/// two refusals stand.
#[test]
fn the_compiler_alone_still_refuses_typed_channels_and_terms() {
    assert!(matches!(
        Compiler::source_to_adt(EXAMPLE),
        Err(InterpreterError::TypedChannelNotYetChecked { .. })
    ));
    assert!(matches!(
        Compiler::source_to_adt("let t = SystemF:Term`x` in { Nil }"),
        Err(InterpreterError::ForeignTermNotYetChecked { .. })
    ));
}

#[tokio::test]
async fn the_sort_check_still_comes_first() {
    let (result, _) = run(
        r#"new s : SystemF, out(`rho:io:stdout`) in {
             for( @SystemF:Term`${f} ${arg}` <- s ){ out!(f) }
           }"#,
        i64::MAX,
        &[],
    )
    .await;
    match result.errors.as_slice() {
        [InterpreterError::ParserError(message)] => {
            assert!(message.contains("Sort error (rule 4)"), "{message}")
        }
        other => panic!("expected the sort error, got {other:?}"),
    }
}

// ---- deploy errors, each naming the source span ----

#[tokio::test]
async fn an_unknown_theory_is_a_deploy_error_naming_the_span() {
    let (result, _) = run("new s : Nope in {\n  Nil\n}", i64::MAX, &[]).await;
    let (theory, _, problem, message) = theory_error(&result);
    assert_eq!(theory, "Nope");
    assert!(
        problem.contains("no theory named Nope is installed"),
        "{problem}"
    );
    assert!(message.contains("1:9"), "{message}");

    let (result, _) = run("\n\nlet t = Nope:Term`x` in { Nil }", i64::MAX, &[]).await;
    let (theory, ty, _, message) = theory_error(&result);
    assert_eq!((theory.as_str(), ty.as_str()), ("Nope", "Term"));
    assert!(message.contains("3:9"), "{message}");
}

#[tokio::test]
async fn an_unknown_type_of_a_known_theory_is_a_deploy_error() {
    let (result, _) = run("new s : SystemF.Kind in { Nil }", i64::MAX, &[]).await;
    let (theory, ty, problem, _) = theory_error(&result);
    assert_eq!((theory.as_str(), ty.as_str()), ("SystemF", "Kind"));
    assert!(problem.contains("no type named Kind"), "{problem}");

    let (result, _) = run("let t = SystemF:Kind`x` in { Nil }", i64::MAX, &[]).await;
    assert_eq!(theory_error(&result).1, "Kind");

    // a type the theory has is accepted
    let (result, _) = run(
        "new s : SystemF.Type in { s!(SystemF:Type`unit`) }",
        i64::MAX,
        &[],
    )
    .await;
    assert!(result.errors.is_empty(), "{:?}", result.errors);
}

#[tokio::test]
async fn a_body_that_does_not_parse_is_a_deploy_error_naming_the_span() {
    for body in ["x ) y", "", "(lam x", ".", "x (", "(lam x. x) y)"] {
        let source = format!("new s : SystemF in {{\n  s!(SystemF:Term`{body}`)\n}}");
        let (result, _) = run(&source, i64::MAX, &[]).await;
        let (_, _, problem, message) = theory_error(&result);
        assert!(problem.contains("does not parse"), "`{body}`: {problem}");
        assert!(message.contains("2:6"), "`{body}`: {message}");
    }
}

/// A lookup for the tests that call the compiler directly: one theory,
/// built from source without a store.
struct Only(Arc<InstalledTheory>);

impl TheoryLookup for Only {
    fn theory(&self, name: &str) -> Result<Option<Arc<InstalledTheory>>, String> {
        Ok((name == "SystemF").then(|| self.0.clone()))
    }
}

fn compile_with(per_byte: ReflectionAllowance, source: &str) -> Result<Par, InterpreterError> {
    let language = elaborate_theory(SYSTEM_F).expect("SystemF elaborates");
    let installed = Arc::new(install_theory(&language).expect("SystemF installs"));
    theory_check::within(
        Some(TheoryContext {
            lookup: Arc::new(Only(installed)),
            charge: Arc::new(|_| Ok(())),
            allowance_per_byte: per_byte,
        }),
        || Compiler::source_to_adt(source),
    )
}

#[test]
fn the_conversion_allowance_is_proportional_to_the_body() {
    assert_eq!(CONVERSION_ALLOWANCE_PER_BYTE.work, 34);
    assert_eq!(CONVERSION_ALLOWANCE_PER_BYTE.bytes, 162);
    // Enough for the densest terms the test theory has, where every byte
    // but the separating space is a constructor of its own (`x y` is three
    // constructors in three bytes).
    for body in [
        "x",
        "y",
        "x y",
        "(lam x. x) y",
        "(lam x. y)",
        "(lam x. (lam y. x)) y",
    ] {
        let source = format!("let t = SystemF:Term`{body}` in {{ Nil }}");
        assert!(
            compile_with(CONVERSION_ALLOWANCE_PER_BYTE, &source).is_ok(),
            "`{body}` does not fit its allowance"
        );
    }
    // And it is a bound: with too little for each byte the conversion stops
    // and the deploy is refused.
    let source = "let t = SystemF:Term`(lam x. x) y` in { Nil }";
    for per_byte in [
        ReflectionAllowance {
            work: 1,
            ..CONVERSION_ALLOWANCE_PER_BYTE
        },
        ReflectionAllowance {
            bytes: 1,
            ..CONVERSION_ALLOWANCE_PER_BYTE
        },
    ] {
        match compile_with(per_byte, source) {
            Err(InterpreterError::TheoryError { problem, .. }) => {
                assert!(problem.contains("no stored form"), "{problem}");
                assert!(problem.contains("exhausted"), "{problem}");
            }
            other => panic!("expected the allowance error, got {other:?}"),
        }
    }
}

#[tokio::test]
async fn a_term_with_a_variable_has_no_stored_form_yet() {
    // `z` is not a constant of the theory. It parses as a variable, and at
    // mettail-rust 529a472d a variable has no stored form.
    let (result, _) = run("new s : SystemF in { s!(SystemF:Term`z`) }", i64::MAX, &[]).await;
    let (_, _, problem, _) = theory_error(&result);
    assert!(problem.contains("no stored form"), "{problem}");
    assert!(problem.contains("native variable"), "{problem}");
}

// ---- what the first cut does not do ----

#[tokio::test]
async fn a_term_in_use_with_holes_and_a_repeated_hole_are_refused_by_name() {
    let (result, _) = run(
        "new s : SystemF in { for( @SystemF:Term`${f} y` <- s ){ s!(SystemF:Term`${f} x`) } }",
        i64::MAX,
        &[],
    )
    .await;
    assert!(theory_error(&result).2.contains("holes outside a pattern"));

    let (result, _) = run(
        "new s : SystemF in { for( @SystemF:Term`${f} ${f}` <- s ){ Nil } }",
        i64::MAX,
        &[],
    )
    .await;
    assert!(theory_error(&result).2.contains("more than once"));
}

// ---- the charge ----

#[tokio::test]
async fn each_term_body_is_charged_at_the_parsing_rate_before_it_is_parsed() {
    // Unknown theory: the body is charged, then the lookup fails. The deploy
    // pays for parsing the source and for the one body, and nothing else.
    let source = "let t = Nope:Term`twelve bytes` in { Nil }";
    let (result, _) = run(source, i64::MAX, &[]).await;
    theory_error(&result);
    assert_eq!(
        result.cost.value,
        source.len() as i64 + "twelve bytes".len() as i64
    );

    // A deploy that can pay for its source but not for the body runs out of
    // phlo, and the body is never looked up or parsed.
    let (result, _) = run(source, source.len() as i64 + 3, &[]).await;
    assert!(
        matches!(
            result.errors.as_slice(),
            [InterpreterError::OutOfPhlogistonsError]
        ),
        "{:?}",
        result.errors
    );
}

#[tokio::test]
async fn a_program_with_terms_costs_its_bodies_more_than_the_same_program_without() {
    let with_terms =
        r#"new s : SystemF in { s!(SystemF:Term`x`) | s!(SystemF:Term`(lam x. x) y`) }"#;
    let (result, _) = run(with_terms, i64::MAX, &[]).await;
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    // The source's own parsing charge, plus one per body.
    let bodies = ("x".len() + "(lam x. x) y".len()) as i64;
    assert!(result.cost.value >= with_terms.len() as i64 + bodies);
}

// ---- play against replay ----

/// A block of deploys that install a theory and then use it, each played on
/// one node and replayed on another as casper does (replay the deploy's own
/// log, recompute the searches' charge from it). Every deploy costs the same
/// and reports the same errors on both, the replay consumes every recorded
/// event, and the two nodes end at the same state root.
///
/// The deploys: the install; the observed example; the example as written;
/// plain Rholang as a control; an unknown theory (a theory error after a
/// body was charged); a sort error; a deploy that runs out of phlo paying
/// for a body; and a second program with terms, run against what the
/// earlier ones left in the space.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deploys_with_terms_play_and_replay_to_the_same_cost_and_state_root() {
    let mut kvm = InMemoryStoreManager::new();
    let store = kvm.r_space_stores().await.unwrap();
    let (mut leader, mut follower, _) = create_runtimes(store, false, &mut Vec::new()).await;
    let before = leader.create_checkpoint().await.root;
    assert_eq!(follower.create_checkpoint().await.root, before);

    let unknown = "let t = Nope:Term`twelve bytes` in { Nil }";
    let deploys: Vec<(String, i64)> = vec![
        (install_deploy("SystemF", SYSTEM_F), 10_000_000),
        (EXAMPLE_OBSERVED.to_string(), 10_000_000),
        (EXAMPLE.to_string(), 10_000_000),
        (
            r#"new a in { a!(1) | for(@x <- a) { @"plain"!(x) } }"#.to_string(),
            10_000_000,
        ),
        (unknown.to_string(), 10_000_000),
        (
            "new s : SystemF, c in { for( @SystemF:Term`${f} y` <- s ){ c!(f) } }".to_string(),
            10_000_000,
        ),
        (unknown.to_string(), unknown.len() as i64 + 3),
        (
            r#"new s : SystemF in {
                 s!(SystemF:Term`x y`) | s!(SystemF:Term`y x`) |
                 for( @SystemF:Term`${a} x` <- s ){ @"second"!(true) | s!(a) }
               }"#
            .to_string(),
            10_000_000,
        ),
    ];

    let mut results = Vec::new();
    for (index, (term, phlo)) in deploys.iter().enumerate() {
        let rand = Blake2b512Random::create_from_bytes(&[7, index as u8]);
        let played = leader
            .evaluate(
                term,
                Cost::create(*phlo, "play"),
                HashMap::new(),
                rand.clone(),
            )
            .await
            .expect("the deploy plays");
        let log = leader.take_event_log().await;
        let replayed = replay_charged(
            &mut follower,
            log,
            term,
            Cost::create(*phlo, "replay"),
            HashMap::new(),
            rand,
        )
        .await
        .unwrap_or_else(|error| panic!("replaying deploy {index} failed: {error:?}"));
        follower
            .check_replay_data()
            .await
            .unwrap_or_else(|error| panic!("deploy {index}: recorded events left over: {error:?}"));
        follower.take_event_log().await;

        assert_eq!(
            played.cost.value, replayed.cost.value,
            "deploy {index}: cost"
        );
        assert_eq!(
            played
                .errors
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
            replayed
                .errors
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
            "deploy {index}: errors"
        );
        results.push(played);
    }

    // the deploys did on the leader what they were written to do
    for index in [0, 1, 2, 3, 7] {
        assert!(
            results[index].errors.is_empty(),
            "deploy {index}: {:?}",
            results[index].errors
        );
    }
    assert!(matches!(
        results[4].errors.as_slice(),
        [InterpreterError::TheoryError { .. }]
    ));
    assert_eq!(
        results[4].cost.value,
        unknown.len() as i64 + "twelve bytes".len() as i64
    );
    assert!(matches!(
        results[5].errors.as_slice(),
        [InterpreterError::ParserError(_)]
    ));
    assert!(matches!(
        results[6].errors.as_slice(),
        [InterpreterError::OutOfPhlogistonsError]
    ));
    for runtime in [&leader, &follower] {
        for channel in ["fired", "f is lam x. x", "arg is y", "plain", "second"] {
            assert_eq!(data_at(runtime, channel).await.len(), 1, "{channel}");
        }
        for channel in ["f is y", "arg is lam x. x"] {
            assert_eq!(data_at(runtime, channel).await.len(), 0, "{channel}");
        }
    }

    let after_play = leader.create_checkpoint().await.root;
    let after_replay = follower.create_checkpoint().await.root;
    assert_ne!(after_play, before);
    assert_eq!(
        after_replay, after_play,
        "replay reaches the state root of play"
    );
}
