#![cfg(feature = "f1r3lang-ddl")]

use std::sync::Arc;

use rholang::rust::interpreter::compiler::compiler::Compiler;
use rholang::rust::interpreter::compiler::theory_check::{
    self, TheoryContext, TheoryLookup, CONVERSION_ALLOWANCE_PER_BYTE,
};
use rholang::rust::interpreter::errors::InterpreterError;
use rholang::rust::interpreter::f1r3lang_ddl::{
    elaborate_theory, install_theory, theory_install_outcome, InstalledTheory,
};
use rholang::rust::interpreter::f1r3lang_holes::SortOrder;

const REGEX: &str = include_str!("f1r3lang_oslf/regex_nullable.theory");
const NAME: &str = "RegexNullable";

struct Only(Arc<InstalledTheory>);

impl TheoryLookup for Only {
    fn theory(&self, name: &str) -> Result<Option<Arc<InstalledTheory>>, String> {
        Ok((name == NAME).then(|| self.0.clone()))
    }

    fn sort_order(&self, name: &str) -> Result<Option<Arc<SortOrder>>, String> {
        if name != NAME {
            return Ok(None);
        }
        let stored = theory_install_outcome(NAME, REGEX.as_bytes())?;
        Ok(Some(Arc::new(SortOrder::of_theory(&stored)?)))
    }
}

fn compile(body: &str) -> Result<(), InterpreterError> {
    let language = elaborate_theory(REGEX).expect("the theory elaborates");
    let installed = Arc::new(install_theory(&language).expect("the theory installs"));
    let source = format!("new s : {NAME}, c in {{ {body} }}");
    theory_check::within(
        Some(TheoryContext {
            lookup: Arc::new(Only(installed)),
            charge: Arc::new(|_| Ok(())),
            allowance_per_byte: CONVERSION_ALLOWANCE_PER_BYTE,
        }),
        || Compiler::source_to_adt(&source).map(|_| ()),
    )
}

#[track_caller]
fn compiles(body: &str) {
    compile(body).unwrap_or_else(|error| panic!("`{body}` should compile: {error}"));
}

#[track_caller]
fn rule_4(body: &str, sort: &str) {
    match compile(body) {
        Err(InterpreterError::SortError { rule, problem, .. }) => {
            assert_eq!(rule, 4, "{body}: {problem}");
            assert!(
                problem.contains(&format!(
                    "stands at the sort {sort}, which is not a ground sort"
                )),
                "{body}: {problem}"
            );
        }
        other => panic!("`{body}` should be refused under rule 4, got {other:?}"),
    }
}

#[test]
fn a_rho_variable_in_a_hole_at_a_ground_sort_passes_both_checks() {
    compiles("for(@x <- c) { s!(RegexNullable:Pattern`${x:Scalar}`) }");
    compiles("for(@x <- c) { s!(RegexNullable:Computation`nEval(${x:Scalar},nNil)`) }");
    compiles("match 7 { a => s!(RegexNullable:Pattern`${a:Scalar}`) }");
    assert!(matches!(
        compile("s!(RegexNullable:Pattern`${free:Scalar}`)"),
        Err(InterpreterError::TheoryError { problem, .. }) if problem.contains("hole `free` names no variable")
    ));
}

#[test]
fn a_rho_variable_in_a_hole_at_a_sort_of_the_theory_is_refused_under_rule_4() {
    rule_4(
        "for(@p <- c) { s!(RegexNullable:Computation`nEval(${p:Pattern},nNil)`) }",
        "Pattern",
    );
    rule_4(
        "for(@k <- c) { s!(RegexNullable:Computation`nEval(.,${k})`) }",
        "NFrames",
    );
    rule_4(
        "for(@p <- c) { s!(RegexNullable:Computation`nullableCore(${p})`) }",
        "Computation",
    );
}

#[test]
fn an_unsorted_hole_that_names_a_rho_variable_is_read_by_the_hole_rule_first() {
    rule_4(
        "for(@x <- c) { s!(RegexNullable:Pattern`${x}`) }",
        "Pattern",
    );
    rule_4(
        "for(@x <- c) { s!(RegexNullable:Computation`nEval(${x},nNil)`) }",
        "Pattern",
    );
    compiles("for(@x <- c) { s!(RegexNullable:Computation`nEval(${x:Scalar},nNil)`) }");
}

#[test]
fn a_variable_bound_to_a_term_fills_a_hole_as_before() {
    for body in [
        "for(@RegexNullable:Pattern`${p}` <- s) { s!(RegexNullable:Computation`nEval(${p},nNil)`) }",
        "for(@RegexNullable:Computation`doneBool(${b})` <- s) { s!(RegexNullable:Computation`doneBool(${b})`) }",
        "for(@RegexNullable:Pattern`${p:Scalar}` <- s) { s!(RegexNullable:Pattern`${p:Scalar}`) }",
        "let t = RegexNullable:Pattern`.*` in { s!(RegexNullable:Computation`nEval(${t},nNil)`) }",
        "for(@RegexNullable:Pattern`${p}` <- s) { for(@x <- c) { s!(RegexNullable:Computation`nEval(${p},nNil)`) | c!(x) } }",
    ] {
        compile(body).unwrap_or_else(|error| panic!("`{body}` should compile: {error}"));
    }
}

#[test]
fn one_hole_of_each_kind_in_one_term() {
    compiles(
        "for(@RegexNullable:NFrames`${k}` <- s) { for(@x <- c) { \
         s!(RegexNullable:Computation`nEval(${x:Scalar},${k})`) } }",
    );
    rule_4(
        "for(@RegexNullable:Pattern`${p}` <- s) { for(@k <- c) { \
         s!(RegexNullable:Computation`nEval(${p},${k})`) } }",
        "NFrames",
    );
}

#[track_caller]
fn refused(body: &str, number: u8, text: &str) {
    match compile(body) {
        Err(InterpreterError::SortError { rule, problem, .. }) => {
            assert_eq!(rule, number, "{body}: {problem}");
            assert!(problem.contains(text), "{body}: {problem}");
        }
        other => panic!("`{body}` should be refused under rule {number}, got {other:?}"),
    }
}

#[test]
fn a_variable_bound_by_a_pattern_hole_is_a_rho_value_only_from_a_ground_sort() {
    compiles("for(@RegexNullable:Pattern`${a:Scalar}` <- s) { c!(a ++ \"x\") }");
    compiles("for(@RegexNullable:Computation`nEval(${a:Scalar},${k})` <- s) { c!([a, 1]) }");
    refused(
        "for(@RegexNullable:Pattern`${p}` <- s) { c!(p) }",
        4,
        "variable `p` is bound to a term of theory RegexNullable and is used where a rho term \
         is required",
    );
    refused(
        "for(@RegexNullable:Computation`nEval(${a:Scalar},${k})` <- s) { c!(a) | c!(k) }",
        4,
        "variable `k` is bound to a term of theory RegexNullable",
    );
    compiles("for(@RegexNullable:Pattern`${p}` <- s) { s!(RegexNullable:Pattern`${p}`) }");
}

#[test]
fn a_bare_value_at_a_sort_that_is_ground_by_its_carrier_is_refused_by_name() {
    let text = "RegexNullable:Scalar names the ground sort Scalar; the top of a term on a typed \
                channel must be a constructor of RegexNullable";
    refused("for(@x <- c) { s!(RegexNullable:Scalar`${x}`) }", 2, text);
    refused("for(@RegexNullable:Scalar`${x}` <- s) { Nil }", 4, text);
}
