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

/// System F's term language, as far as the example needs it: abstraction
/// with a real binder (stored as a de Bruijn index since Session B's T-3f),
/// application by juxtaposition, and two constants. A free variable is an
/// error, so the example's `y` is a constant.
///
/// An abstraction is written with its parentheses, `(lam x. b)`: with a
/// separate rule for parentheses the example's term has two parses, and
/// without one it has none. Parentheses around anything else group.
const SYSTEM_F: &str = r#"
Theory SystemF() {
  Types { Term; Type; }
  Exports { Term; }
  Terms {
    K    . |- "k" : Term;
    Y    . |- "y" : Term;
    Lam  . ^x.body:[Term -> Term] |- "(" "lam" x "." body ")" : Term;
    App  . fun:Term, arg:Term |- fun arg : Term left prefix(20);
    Group . inner:Term |- "(" inner ")" : Term;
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
             if (SystemF:Term`k   y` == SystemF:Term`k y`) { @"same"!(true) } |
             if (SystemF:Term`k y` != SystemF:Term`y k`) { @"different"!(true) } |
             match SystemF:Term`(lam x. y) k` { SystemF:Term`${g} k` => { @"matched"!(true) | s!(g) } } |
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
        Compiler::source_to_adt("let t = SystemF:Term`k` in { Nil }"),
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
    for body in ["k ) y", "", "(lam x", ".", "k (", "(lam x. x) y)"] {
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

    fn sort_order(
        &self,
        name: &str,
    ) -> Result<Option<Arc<rholang::rust::interpreter::f1r3lang_holes::SortOrder>>, String> {
        use rholang::rust::interpreter::f1r3lang_ddl::theory_install_outcome;
        use rholang::rust::interpreter::f1r3lang_holes::SortOrder;
        if name != "SystemF" {
            return Ok(None);
        }
        let stored = theory_install_outcome("SystemF", SYSTEM_F.as_bytes())?;
        Ok(Some(Arc::new(SortOrder::of_theory(&stored)?)))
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
    assert_eq!(theory_check::CONVERSION_ALLOWANCE_BASE.work, 1_024);
    assert_eq!(theory_check::CONVERSION_ALLOWANCE_BASE.bytes, 4_096);
    assert_eq!(theory_check::CONVERSION_ALLOWANCE_PER_RULE.work, 4);
    assert_eq!(theory_check::CONVERSION_ALLOWANCE_PER_RULE.bytes, 10);
    assert_eq!(theory_check::CONVERSION_ALLOWANCE_PER_LABEL_BYTE.work, 2);
    assert_eq!(theory_check::CONVERSION_ALLOWANCE_PER_LABEL_BYTE.bytes, 2);
    // Enough for the densest terms the test theory has, where every byte
    // but the separating space is a constructor of its own (`k y` is three
    // constructors in three bytes), and a binder adds a leaf for no byte.
    for body in [
        "k",
        "y",
        "k y",
        "(lam x. x) y",
        "(lam x. y)",
        "(lam x. (lam z. x)) y",
        "(lam x. (lam z. (x z))) (lam w. w)",
    ] {
        let source = format!("let t = SystemF:Term`{body}` in {{ Nil }}");
        assert!(
            compile_with(CONVERSION_ALLOWANCE_PER_BYTE, &source).is_ok(),
            "`{body}` does not fit its allowance"
        );
    }
    // And it is a bound: with too little for each byte the conversion stops
    // and the deploy is refused.
    let nested = (0..40).fold("y".to_string(), |inner, _| format!("(k {inner})"));
    let long = format!("let t = SystemF:Term`{nested}` in {{ Nil }}");
    let source = long.as_str();
    assert!(compile_with(CONVERSION_ALLOWANCE_PER_BYTE, source).is_ok());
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
async fn a_free_variable_is_a_deploy_error_naming_the_variable() {
    // `z` is not a constant of the theory and no binder binds it
    let (result, _) = run(
        "new s : SystemF in { s!(SystemF:Term`k z`) }",
        i64::MAX,
        &[],
    )
    .await;
    let (_, _, problem, _) = theory_error(&result);
    assert!(problem.contains("free variable `z`"), "{problem}");
}

#[tokio::test]
async fn a_bound_variable_is_stored_by_position_not_by_name() {
    let (result, counts) = run(
        r#"new s : SystemF in {
             s!(SystemF:Term`(lam x. x)`) | s!(SystemF:Term`(lam x. (lam z. x))`) |
             for( @SystemF:Term`(lam w. w)` <- s ){ @"identity, renamed"!(true) } |
             for( @SystemF:Term`(lam a. (lam b. a))` <- s ){ @"first of two, renamed"!(true) } |
             for( @SystemF:Term`(lam a. (lam b. b))` <- s ){ @"second of two"!(true) } |
             if (SystemF:Term`(lam x. x) y` == SystemF:Term`(lam q. q) y`) { @"equal"!(true) }
           }"#,
        i64::MAX,
        &[
            "identity, renamed",
            "first of two, renamed",
            "second of two",
            "equal",
        ],
    )
    .await;
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    assert_eq!(counts, [1, 1, 0, 1]);
}

#[tokio::test]
async fn a_hole_under_a_binder_is_refused_for_now() {
    for source in [
        "new s : SystemF in { for( @SystemF:Term`(lam x. ${b})` <- s ){ Nil } }",
        "new s : SystemF in { for( @SystemF:Term`${f} k` <- s ){ s!(SystemF:Term`(lam x. ${f})`) } }",
    ] {
        let (result, _) = run(source, i64::MAX, &[]).await;
        let (_, _, problem, _) = theory_error(&result);
        assert!(problem.contains("under a binder"), "{source}: {problem}");
    }
}

/// A term built from holes whose values hold binders is the same stored
/// term as the one written out: every marker above the holes is decided
/// from the values, and matches what the whole term would have been given.
#[tokio::test]
async fn a_term_built_from_values_with_binders_equals_the_term_written_out() {
    let (result, counts) = run(
        r#"new s : SystemF, back : SystemF in {
             s!(SystemF:Term`(lam x. x) y`) |
             for( @SystemF:Term`${f} ${arg}` <- s ){
               back!(SystemF:Term`${f} ${arg}`) |
               back!(SystemF:Term`(${f} ${f}) (${arg} ${f})`) |
               if (SystemF:Term`${f} ${arg}` == SystemF:Term`(lam z. z) y`) { @"equal"!(true) }
             } |
             for( @SystemF:Term`(lam x. x) y` <- back ){ @"rebuilt"!(true) } |
             for( @SystemF:Term`((lam a. a) (lam b. b)) (y (lam c. c))` <- back ){ @"larger"!(true) }
           }"#,
        i64::MAX,
        &["rebuilt", "larger", "equal"],
    )
    .await;
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    assert_eq!(counts, [1, 1, 1]);
}

// ---- T-3e: holes in use, repeated holes, several patterns ----

#[tokio::test]
async fn a_term_in_use_with_holes_is_built_from_the_values_of_its_holes() {
    let (result, counts) = run(
        r#"new s : SystemF, built : SystemF, nested : SystemF, twice : SystemF in {
             s!(SystemF:Term`k y`) |
             for( @SystemF:Term`${f} ${a}` <- s ){
               built!(SystemF:Term`${a} ${f}`) |
               nested!(SystemF:Term`(k ${f}) (${a} ${f})`) |
               let u = SystemF:Term`${f} ${f}` in { twice!(u) } |
               if (SystemF:Term`${a} ${f}` == SystemF:Term`y k`) { @"equal to y x"!(true) } |
               if (SystemF:Term`${a} ${f}` != SystemF:Term`k y`) { @"not x y"!(true) } |
               match SystemF:Term`(k ${a}) ${f}` {
                 SystemF:Term`(k ${b}) k` => { @"matched"!(true) | built!(b) }
               }
             } |
             for( @SystemF:Term`y k` <- built ){ @"built y x"!(true) } |
             for( @SystemF:Term`y` <- built ){ @"b is y"!(true) } |
             for( @SystemF:Term`(k k) (y k)` <- nested ){ @"nested"!(true) } |
             for( @SystemF:Term`k k` <- twice ){ @"twice"!(true) }
           }"#,
        i64::MAX,
        &[
            "built y x",
            "b is y",
            "nested",
            "twice",
            "equal to y x",
            "not x y",
            "matched",
        ],
    )
    .await;
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    assert_eq!(counts, [1, 1, 1, 1, 1, 1, 1]);
}

#[tokio::test]
async fn a_hole_that_names_no_term_variable_is_refused() {
    // the sort check refuses it first, by rule 4
    let (result, _) = run(
        "new s : SystemF in { s!(SystemF:Term`${nobody} k`) }",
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

#[tokio::test]
async fn a_repeated_hole_fires_only_when_its_appearances_are_equal() {
    let (result, counts) = run(
        r#"new s : SystemF, got : SystemF in {
             s!(SystemF:Term`k y`) | s!(SystemF:Term`y y`) |
             for( @SystemF:Term`${f} ${f}` <- s ){ @"fired"!(true) | got!(f) } |
             for( @SystemF:Term`y` <- got ){ @"f is y"!(true) } |
             for( @SystemF:Term`k` <- got ){ @"f is x"!(true) }
           }"#,
        i64::MAX,
        &["fired", "f is y", "f is x"],
    )
    .await;
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    assert_eq!(counts, [1, 1, 0]);

    // with nothing equal on the channel it never fires
    let (result, counts) = run(
        r#"new s : SystemF in {
             s!(SystemF:Term`k y`) | s!(SystemF:Term`y k`) |
             for( @SystemF:Term`${f} ${f}` <- s ){ @"fired"!(true) }
           }"#,
        i64::MAX,
        &["fired"],
    )
    .await;
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    assert_eq!(counts, [0]);

    // three appearances, deeper in the term
    let (result, counts) = run(
        r#"new s : SystemF in {
             s!(SystemF:Term`(k (k y)) ((k y) (k y))`) |
             s!(SystemF:Term`(k (k y)) ((k y) (y k))`) |
             for( @SystemF:Term`(k ${g}) (${g} ${g})` <- s ){ @"fired"!(true) }
           }"#,
        i64::MAX,
        &["fired"],
    )
    .await;
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    assert_eq!(counts, [1]);
}

#[tokio::test]
async fn a_repeated_hole_joins_the_programs_own_condition() {
    for (condition, fires) in [
        ("f == SystemF:Term`y`", 1),
        ("f == SystemF:Term`k`", 0),
        ("f != SystemF:Term`k`", 1),
    ] {
        let source = format!(
            r#"new s : SystemF in {{
                 s!(SystemF:Term`y y`) | s!(SystemF:Term`k y`) |
                 for( @SystemF:Term`${{f}} ${{f}}` <- s where {condition} ){{ @"fired"!(true) }}
               }}"#
        );
        let (result, counts) = run(&source, i64::MAX, &["fired"]).await;
        assert!(result.errors.is_empty(), "{condition}: {:?}", result.errors);
        assert_eq!(counts, [fires], "{condition}");
    }
}

#[tokio::test]
async fn several_term_patterns_with_holes_in_one_receive_each_bind_their_own() {
    let (result, counts) = run(
        r#"new s : SystemF, ga : SystemF, gb : SystemF, gc : SystemF in {
             s!(SystemF:Term`y k`, SystemF:Term`k y`, SystemF:Term`(k y) k`) |
             for( @SystemF:Term`${a} k`, @SystemF:Term`${b} y`, @SystemF:Term`(k ${c}) ${d}` <- s ){
               ga!(a) | gb!(b) | gc!(SystemF:Term`${c} ${d}`)
             } |
             for( @SystemF:Term`y` <- ga ){ @"a is y"!(true) } |
             for( @SystemF:Term`k` <- gb ){ @"b is x"!(true) } |
             for( @SystemF:Term`y k` <- gc ){ @"c d is y x"!(true) }
           }"#,
        i64::MAX,
        &["a is y", "b is x", "c d is y x"],
    )
    .await;
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    assert_eq!(counts, [1, 1, 1]);

    // a join: each bind numbers its own variables
    let (result, counts) = run(
        r#"new s : SystemF, t : SystemF, g : SystemF in {
             s!(SystemF:Term`y k`) | t!(SystemF:Term`k y`) |
             for( @SystemF:Term`${a} k` <- s & @SystemF:Term`${b} y` <- t ){ g!(SystemF:Term`${a} ${b}`) } |
             for( @SystemF:Term`y k` <- g ){ @"joined"!(true) }
           }"#,
        i64::MAX,
        &["joined"],
    )
    .await;
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    assert_eq!(counts, [1]);

    // one hole name in two patterns of one receive is refused
    let (result, _) = run(
        "new s : SystemF in { for( @SystemF:Term`${a} k`, @SystemF:Term`${a} y` <- s ){ Nil } }",
        i64::MAX,
        &[],
    )
    .await;
    assert!(theory_error(&result).2.contains("bound by two patterns"));
}

// ---- what is still refused ----

#[tokio::test]
async fn a_repeated_hole_outside_a_receive_is_refused_by_name() {
    let (result, _) = run(
        "match SystemF:Term`k k` { SystemF:Term`${f} ${f}` => Nil }",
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
        r#"new s : SystemF in { s!(SystemF:Term`k`) | s!(SystemF:Term`(lam x. x) y`) }"#;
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
                 s!(SystemF:Term`k y`) | s!(SystemF:Term`y k`) |
                 for( @SystemF:Term`${a} k` <- s ){ @"second"!(true) | s!(a) }
               }"#
            .to_string(),
            10_000_000,
        ),
        // T-3e: a term built from its holes, a repeated hole with a
        // condition, and two term patterns in one receive
        (
            r#"new s : SystemF, t : SystemF in {
                 s!(SystemF:Term`y y`) | s!(SystemF:Term`k y`) |
                 for( @SystemF:Term`${f} ${f}` <- s where f == SystemF:Term`y` ){
                   t!(SystemF:Term`(k ${f}) ${f}`, SystemF:Term`${f} k`)
                 } |
                 for( @SystemF:Term`(k ${c}) ${d}`, @SystemF:Term`${e} k` <- t ){
                   if (SystemF:Term`${c} ${d}` == SystemF:Term`${e} ${e}`) { @"third"!(true) }
                 }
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
    for index in [0, 1, 2, 3, 7, 8] {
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
        for channel in [
            "fired",
            "f is lam x. x",
            "arg is y",
            "plain",
            "second",
            "third",
        ] {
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

// ---- the skeleton the gate classifies from (G-1) ----

const GATE_ALICE: [u8; 65] = [4; 65];

fn gate_env() -> HashMap<String, Par> {
    use models::rhoapi::g_unforgeable::UnfInstance;
    use models::rhoapi::{GDeployerId, GUnforgeable};
    let id = Par::default().with_unforgeables(vec![GUnforgeable {
        unf_instance: Some(UnfInstance::GDeployerIdBody(GDeployerId {
            public_key: GATE_ALICE.to_vec(),
        })),
    }]);
    HashMap::from([("rho:system:deployerId".to_string(), id)])
}

/// What the gate reads from a compiled deploy.
#[derive(Debug, PartialEq)]
struct Read {
    named: Vec<rholang::rust::interpreter::accounting::rev_stack::WalletOwner>,
    sealed: Option<rholang::rust::interpreter::accounting::rev_stack::WalletOwner>,
    bare_stack: bool,
}

fn read(term: &Par) -> Read {
    use rholang::rust::interpreter::accounting::rev_stack::process::{
        has_bare_stack, self_sealed_envelope,
    };
    use rholang::rust::interpreter::accounting::rev_stack::region::named_owners;
    Read {
        named: named_owners(term),
        sealed: self_sealed_envelope(term),
        bare_stack: has_bare_stack(term),
    }
}

fn really(source: &str) -> Result<Par, InterpreterError> {
    let language = elaborate_theory(SYSTEM_F).expect("SystemF elaborates");
    let installed = Arc::new(install_theory(&language).expect("SystemF installs"));
    theory_check::within(
        Some(TheoryContext {
            lookup: Arc::new(Only(installed)),
            charge: Arc::new(|_| Ok(())),
            allowance_per_byte: theory_check::CONVERSION_ALLOWANCE_PER_BYTE,
        }),
        || Compiler::source_to_adt_with_normalizer_env(source, gate_env()),
    )
}

fn skeleton(source: &str) -> Result<Par, InterpreterError> {
    Compiler::source_to_skeleton_with_normalizer_env(source, gate_env())
}

/// Programs with terms that name wallets every way a program can: by the
/// deployer's id, by a fresh name, by a received name, by a free name, by a
/// hash, by a compound, on a bind, on a guard, in a stack, and from inside
/// the scope of term patterns that bind variables before and after them.
const WALLET_NAMING: &[&str] = &[
    // no seal at all
    r#"new s : SystemF in { s!(SystemF:Term`k`) | for(@SystemF:Term`${f} ${a}` <- s) { s!(f) } }"#,
    // the deployer, around terms
    r#"new d(`rho:system:deployerId`), s : SystemF in {
         {% s!(SystemF:Term`k y`) | for(@SystemF:Term`${f} ${a}` <- s) { s!(a) } %}[d] }"#,
    // a second wallet named under the variables of a term pattern, with a
    // repeated hole (three variables) between its binder and its use
    r#"new d(`rho:system:deployerId`), s : SystemF, k in {
         for(@SystemF:Term`${f} ${f}` <- s; @x <- k) {
           {% s!(f) %}[d] | {% Nil %}[k] | for(other <- k) { {% Nil %}[other] }
         } }"#,
    // a wallet bound after two term patterns in one receive
    r#"new d(`rho:system:deployerId`), s : SystemF, t : SystemF in {
         for(@SystemF:Term`${f} ${a}` <- s & @SystemF:Term`${g} ${g}` <- t) {
           new e(`rho:system:deployerId`) in { {% s!(SystemF:Term`${f} ${g}`) %}[e (*) d] }
         } }"#,
    // a free name and a hash beside terms
    r#"new s : SystemF in { s!(SystemF:Term`k`) | {% Nil %}[bob] | {% 1 %}[# { 1 }] }"#,
    // a sealed bind and a sealed guard
    r#"new d(`rho:system:deployerId`), s : SystemF, c, k in {
         for({% @x <- c %}[d]) { s!(SystemF:Term`y`) } |
         for(@x <- c where {% x == 1 %}[k]) { s!(SystemF:Term`k`) } |
         for(@x <- c where {% x == 1 %}[d]) { Nil }
       }"#,
    // a stack, bare and sealed, beside terms
    r#"new d(`rho:system:deployerId`), s : SystemF, k in {
         s!(SystemF:Term`k`) | d :: k :: () | {% d :: () %}[k] }"#,
    // terms compared, matched and let-bound around a seal
    r#"new d(`rho:system:deployerId`), k in {
         let t = SystemF:Term`k y` in {
           match t { SystemF:Term`${f} ${a}` => {% Nil %}[d]  SystemF:Term`k` => {% Nil %}[k] }
         } | if (SystemF:Term`k` == SystemF:Term`y`) { {% Nil %}[k] } }"#,
    // a contract on a typed channel
    r#"new d(`rho:system:deployerId`), s : SystemF in {
         contract s(@SystemF:Term`${f} ${a}`) = { {% s!(f) %}[d] } | s!(SystemF:Term`k y`) }"#,
];

#[test]
fn the_skeleton_names_the_wallets_the_program_names() {
    let mut compared = 0;
    for source in WALLET_NAMING {
        let real = match really(source) {
            Ok(real) => real,
            // a shape the real compile does not take (logged) is no evidence
            Err(error) => panic!("{source}\n does not compile: {error}"),
        };
        let skeleton = skeleton(source).unwrap_or_else(|e| panic!("{source}\n skeleton: {e}"));
        assert_ne!(real, skeleton, "{source}");
        assert_eq!(read(&real), read(&skeleton), "{source}");
        compared += 1;
    }
    assert_eq!(compared, WALLET_NAMING.len());
    // the comparison is not vacuous: wallets are named
    let named = read(&skeleton(WALLET_NAMING[2]).unwrap()).named;
    assert!(named.len() >= 3, "{named:?}");
    assert!(read(&skeleton(WALLET_NAMING[6]).unwrap()).bare_stack);
}

#[test]
fn the_skeleton_puts_a_placeholder_where_a_where_condition_is_lowered() {
    let source = r#"new d(`rho:system:deployerId`), s : SystemF, k in {
        for(@SystemF:Term`${c}` <- s where c matches (<|SystemF:Term`${[]} y`|> true)) {
          {% s!(c) %}[d] | {% Nil %}[k]
        }
    }"#;
    let skeleton = skeleton(source).unwrap();
    let receive = &skeleton.news[0].p.as_ref().unwrap().receives[0];
    assert_eq!(receive.condition, Some(theory_check::placeholder()));
    assert_eq!(receive.bind_count, 1);
    assert_eq!(read(&skeleton).named.len(), 2);
    let mixed = source.replace("|> true)", "|> true) and 1 == 1");
    assert_eq!(read(&super_skeleton(&mixed)).named.len(), 2);
}

#[test]
fn the_skeleton_keeps_the_membrane_of_a_where_condition() {
    let source = r#"new s : SystemF, t in {
        for(@SystemF:Term`${c}` <- s where {% c matches (<|SystemF:Term`${[]} y`|> true) %}[t]) {
          Nil
        }
    }"#;
    let skeleton = super_skeleton(source);
    let receive = &skeleton.news[0].p.as_ref().unwrap().receives[0];
    let condition = receive.condition.as_ref().expect("a condition");
    let [sealed] = condition.cost_signed_terms.as_slice() else {
        panic!("not one sealed guard: {condition:?}");
    };
    assert_eq!(sealed.body, Some(theory_check::placeholder()));
    assert!(sealed.signature.is_some());
}

fn super_skeleton(source: &str) -> Par {
    skeleton(source).unwrap_or_else(|error| panic!("{source}\n skeleton: {error}"))
}

#[test]
fn a_guards_seal_is_not_a_named_owner() {
    for source in [
        r#"new d(`rho:system:deployerId`), c in { for(@x <- c where {% x == 1 %}[d]) { Nil } }"#,
        r#"new c, k in { for(@x <- c where {% x == 1 %}[k]) { Nil } }"#,
    ] {
        let plain = Compiler::source_to_adt_with_normalizer_env(source, gate_env()).unwrap();
        assert_eq!(read(&plain).named, Vec::new(), "{source}");
    }
    let with_terms = r#"new d(`rho:system:deployerId`), s : SystemF, c, k in {
        for(@x <- c where {% x == 1 %}[k]) { s!(SystemF:Term`k`) } |
        for(@SystemF:Term`${f} ${a}` <- s where {% true %}[d]) { Nil }
    }"#;
    assert_eq!(read(&skeleton(with_terms).unwrap()).named, Vec::new());
    assert_eq!(read(&really(with_terms).unwrap()).named, Vec::new());
}

#[test]
fn a_program_sealed_by_its_hash_holds_no_term_in_either_compile() {
    // sealed and term-free: the skeleton compile is the ordinary one
    let sealed = r#"{% @1!(2) %}[# { @1!(2) }]"#;
    let plain = Compiler::source_to_adt_with_normalizer_env(sealed, gate_env()).unwrap();
    assert!(read(&plain).sealed.is_some());
    assert_eq!(read(&skeleton(sealed).unwrap()), read(&plain));
    // with a term under the hash, both compiles refuse by rule 8
    for source in [
        r#"new s : SystemF in { {% s!(SystemF:Term`k`) %}[# { s!(SystemF:Term`k`) }] }"#,
        r#"{% let t = SystemF:Term`k` in { Nil } %}[# { let t = 1 in { Nil } }]"#,
    ] {
        for outcome in [really(source), skeleton(source)] {
            assert!(
                matches!(outcome, Err(InterpreterError::SortError { rule: 8, .. })),
                "{source}: {outcome:?}"
            );
        }
    }
}

fn conversion_used(source: &str, ty: &str, body: &str) -> ReflectionAllowance {
    use rholang::rust::interpreter::f1r3lang_ddl::{category, RuntimeTemplatePiece};
    use rholang::rust::interpreter::f1r3lang_forks::{parse_template, template_term};
    let ample = ReflectionAllowance {
        work: 1 << 40,
        bytes: 1 << 40,
    };
    let language = elaborate_theory(source).expect("the theory elaborates");
    let theory = install_theory(&language).expect("the theory installs");
    let parse = parse_template(
        &theory,
        category(&theory, ty).expect("the type"),
        &[RuntimeTemplatePiece::Text(body.to_string())],
        &[],
    )
    .unwrap_or_else(|error| panic!("{body}: {error}"));
    let used = template_term(&theory, &parse, &Default::default(), ample)
        .expect("the conversion")
        .1;
    ReflectionAllowance {
        work: used.work,
        bytes: used.bytes,
    }
}

fn constants(terms: usize, types: usize, name: usize) -> String {
    let mut source = String::from("Theory Syn() {\n  Types { T;");
    for index in 0..types {
        source.push_str(&format!(" U{index};"));
    }
    source.push_str(" }\n  Exports { T; }\n  Terms {\n");
    for index in 0..terms {
        let label = format!("C{index}{}", "x".repeat(name));
        source.push_str(&format!("    {label} . |- \"c{index}\" : T;\n"));
    }
    source.push_str("    Pair . a:T, b:T |- \"(\" a \",\" b \")\" : T;\n  }\n}\n");
    source
}

#[test]
fn the_fixed_part_of_a_conversion_grows_with_the_theorys_constructors() {
    let regex = include_str!("f1r3lang_oslf/regex_nullable.theory");
    let smallest = |terms, types, name| conversion_used(&constants(terms, types, name), "T", "c0");
    let (one, ten, hundred, four_hundred) = (
        smallest(1, 0, 0),
        smallest(10, 0, 0),
        smallest(100, 0, 0),
        smallest(400, 0, 0),
    );
    assert!(one.work < ten.work && ten.work < hundred.work && hundred.work < four_hundred.work);
    assert!(one.bytes < ten.bytes && ten.bytes < hundred.bytes);
    let per_constructor = (four_hundred.work - hundred.work) / 300;
    assert!((4..=8).contains(&per_constructor), "{per_constructor}");
    assert!((4..=8).contains(&((hundred.work - ten.work) / 90)));

    assert_eq!(smallest(10, 100, 0).work, ten.work);
    assert_eq!(smallest(10, 100, 0).bytes, ten.bytes);

    let named = smallest(10, 0, 40);
    assert!(named.work >= ten.work + 10 * 40, "{}", named.work);

    let fixed = theory_check::CONVERSION_ALLOWANCE_BASE;
    assert!(four_hundred.work > fixed.work + 3 * CONVERSION_ALLOWANCE_PER_BYTE.work);

    let base_of = |source: &str| {
        let language = elaborate_theory(source).expect("the theory elaborates");
        theory_check::conversion_base(
            install_theory(&language)
                .expect("the theory installs")
                .rule_table(),
        )
    };
    let wide = constants(100, 0, 40);
    for (source, ty, body) in [
        (SYSTEM_F.to_string(), "Term", "k"),
        (regex.to_string(), "Pattern", "."),
        (regex.to_string(), "NFrames", "nNil"),
        (constants(1, 0, 0), "T", "c0"),
        (constants(100, 0, 0), "T", "c0"),
        (constants(400, 0, 0), "T", "c0"),
        (constants(10, 0, 40), "T", "c0"),
        (wide, "T", "c0"),
    ] {
        let (used, base) = (conversion_used(&source, ty, body), base_of(&source));
        assert!(
            2 * used.work <= base.work && 2 * used.bytes <= base.bytes,
            "{body}: used {used:?}, base {base:?}"
        );
    }
}

const REGEX: &str = include_str!("f1r3lang_oslf/regex_nullable.theory");
const OVERLOADED: &str = include_str!("f1r3lang_oslf/overloaded.theory");

async fn run_installed(
    theories: &'static [(&'static str, &'static str)],
    source: &str,
    channels: &'static [&'static str],
) -> (EvaluateResult, Vec<usize>) {
    let source = source.to_string();
    let mut outcome = None;
    let slot = &mut outcome;
    with_runtime("theory-check-holes-", |runtime| async move {
        for (name, text) in theories {
            let installed = evaluate(&runtime, &install_deploy(name, text), i64::MAX).await;
            assert!(installed.errors.is_empty(), "{:?}", installed.errors);
        }
        let result = evaluate(&runtime, &source, i64::MAX).await;
        let mut counts = Vec::new();
        for channel in channels {
            counts.push(data_at(&runtime, channel).await.len());
        }
        *slot = Some((result, counts));
    })
    .await;
    outcome.expect("the runtime ran")
}

#[tokio::test]
async fn a_hole_takes_the_most_general_sort_its_position_allows() {
    let source = r#"new s : RegexNullable, t : RegexNullable in {
        s!(RegexNullable:Computation`nEval(.*,nNil)`) |
        for (@RegexNullable:Computation`nEval(${p},nNil)` <- s
             where p matches (<|RegexNullable:Computation`nEval(${[]},nNil)`|>
                              RegexNullable:Computation`nReturn(yes,nNil)`)) {
          @"general"!(true) | t!(p)
        } |
        for (@RegexNullable:Pattern`${q}` <- t) {
          if (q == RegexNullable:Pattern`.*`) { @"a pattern"!(true) }
        }
      }"#;
    let (result, counts) = run_installed(
        &[("RegexNullable", REGEX)],
        source,
        &["general", "a pattern"],
    )
    .await;
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    assert_eq!(counts, vec![1, 1]);
}

#[tokio::test]
async fn a_written_sort_wins() {
    let receive = |datum: &str, mark: &str| {
        format!(
            r#"new s : RegexNullable in {{
                 s!(RegexNullable:Computation`nEval({datum},nNil)`) |
                 for (@RegexNullable:Computation`nEval(${{p:Scalar}},nNil)` <- s) {{
                   @"{mark}"!(true)
                 }}
               }}"#
        )
    };
    let source = receive(".*", "not a scalar");
    let (result, counts) =
        run_installed(&[("RegexNullable", REGEX)], &source, &["not a scalar"]).await;
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    assert_eq!(counts, vec![0]);

    let subject = r#"new s : RegexNullable in {
        for (@RegexNullable:Computation`nEval(${p:Scalar},nNil)` <- s
             where p matches (RegexNullable:Pattern`.*`)) { Nil }
      }"#;
    let (result, _) = run_installed(&[("RegexNullable", REGEX)], subject, &[]).await;
    let (_, _, problem, _) = theory_error(&result);
    assert!(problem.contains("where-condition"), "{problem}");
    assert!(problem.contains("Scalar"), "{problem}");

    let unknown = r#"new s : RegexNullable in {
        for (@RegexNullable:Computation`nEval(${p:Nope},nNil)` <- s) { Nil } }"#;
    let (result, _) = run_installed(&[("RegexNullable", REGEX)], unknown, &[]).await;
    let (_, _, problem, _) = theory_error(&result);
    assert!(
        problem.contains("hole `p`") && problem.contains("Nope"),
        "{problem}"
    );
}

#[tokio::test]
async fn an_overloaded_position_is_a_deploy_error_naming_the_hole() {
    let source = r#"new s : Overloaded in {
        for (@Overloaded:Box`box(${x})` <- s) { Nil } }"#;
    let (result, _) = run_installed(&[("Overloaded", OVERLOADED)], source, &[]).await;
    let (theory, ty, problem, span) = theory_error(&result);
    assert_eq!((theory.as_str(), ty.as_str()), ("Overloaded", "Box"));
    assert!(problem.contains("the hole x"), "{problem}");
    assert!(
        problem.contains("Left") && problem.contains("Right"),
        "{problem}"
    );
    assert!(span.contains("at 2:15 - 2:40"), "{span}");

    let written = r#"new s : Overloaded in {
        for (@Overloaded:Box`box(${x:Right})` <- s) { Nil } }"#;
    let (result, _) = run_installed(&[("Overloaded", OVERLOADED)], written, &[]).await;
    assert!(result.errors.is_empty(), "{:?}", result.errors);
}

#[test]
fn the_test_theory_with_its_grouping_builds_with_no_conflict() {
    let language = elaborate_theory(SYSTEM_F).expect("SystemF elaborates");
    let installed = install_theory(&language).expect("SystemF installs");
    let built = mettail_lalr::build(installed.grammar()).expect("no conflict");
    assert_eq!(
        (
            built.counts.states,
            built.counts.kernel_items,
            built.counts.set_unions
        ),
        (19, 24, 370)
    );
}

#[test]
fn a_parenthesis_the_theory_does_not_declare_is_refused() {
    let ungrouped = SYSTEM_F.replace("    Group . inner:Term |- \"(\" inner \")\" : Term;\n", "");
    assert_ne!(ungrouped, SYSTEM_F);
    let language = elaborate_theory(&ungrouped).expect("the theory elaborates");
    let installed = Arc::new(install_theory(&language).expect("the theory installs"));
    let refused = theory_check::within(
        Some(TheoryContext {
            lookup: Arc::new(Only(installed)),
            charge: Arc::new(|_| Ok(())),
            allowance_per_byte: CONVERSION_ALLOWANCE_PER_BYTE,
        }),
        || Compiler::source_to_adt("let t = SystemF:Term`(k y) k` in { Nil }"),
    );
    match refused {
        Err(InterpreterError::TheoryError { problem, .. }) => assert_eq!(
            problem,
            "the term does not parse as a SystemF:Term: the term's body does not parse; it \
             stops at byte 1 of the body, where one of these is expected: `lam`"
        ),
        other => panic!("an undeclared parenthesis should be refused, got {other:?}"),
    }
    theory_check::within(
        Some(TheoryContext {
            lookup: Arc::new(Only(Arc::new(
                install_theory(&elaborate_theory(SYSTEM_F).expect("SystemF elaborates"))
                    .expect("SystemF installs"),
            ))),
            charge: Arc::new(|_| Ok(())),
            allowance_per_byte: CONVERSION_ALLOWANCE_PER_BYTE,
        }),
        || Compiler::source_to_adt("let t = SystemF:Term`(k y) k` in { Nil }"),
    )
    .expect("with the grouping declared the same term is read");
}
