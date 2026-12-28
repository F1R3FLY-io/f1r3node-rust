//! The CA node links the f1r3lang DDL parser: it parses and elaborates
//! `Module` / `Theory` declarations from text. Run with
//! `cargo test -p rholang --features f1r3lang-ddl --test f1r3lang_ddl`.
#![cfg(feature = "f1r3lang-ddl")]

use rholang::rust::interpreter::f1r3lang_ddl::{
    elaborate_module, parse_module, parse_theory, DiagKind,
};

const UNIV_ALG: &str = include_str!("f1r3lang_ddl/UnivAlg.module");
const RHOLANG: &str = include_str!("f1r3lang_ddl/Rholang.module");

const MONOID: &str = r#"
Theory Monoid() {
  Types { Elem; }
  Exports { Elem; }
  Terms {
    One  . |- "1" : Elem;
    Mult . x:Elem, y:Elem |- "(" x "*" y ")" : Elem;
  }
  Equations {
    (Mult (Mult x y) z) == (Mult x (Mult y z));
    (Mult x (One)) == x;
    (Mult (One) x) == x;
  }
}
"#;

#[test]
fn a_standalone_theory_parses() {
    let theory = parse_theory(MONOID).expect("Monoid parses");
    assert_eq!(theory.name.to_string(), "Monoid");
    assert!(theory.params.is_empty());
}

#[test]
fn trailing_text_after_a_theory_is_refused() {
    let source = format!("{MONOID}\nnew x in {{ x!(1) }}");
    let diag = parse_theory(&source).expect_err("trailing text must not parse");
    assert_eq!(diag.kind, DiagKind::Parse);
}

#[test]
fn the_universal_algebra_module_parses_and_elaborates() {
    let module = parse_module(UNIV_ALG).expect("UnivAlg parses");
    assert_eq!(module.name.to_string(), "UnivAlg");

    let ring = elaborate_module("UnivAlg.module", &[("UnivAlg.module", UNIV_ALG)])
        .expect("UnivAlg elaborates");
    // FreeRing: one carrier; 0, 1, +, *, unary minus (and inv, renamed).
    assert_eq!(ring.types.len(), 1, "one carrier: {:?}", ring.types);
    assert!(
        ring.terms.len() >= 5,
        "ring operations: {}",
        ring.terms.len()
    );
    assert!(!ring.equations.is_empty());
    assert!(
        ring.rewrites.is_empty(),
        "an equational theory has no rewrites"
    );
}

#[test]
fn the_rho_calculus_module_elaborates_with_rewrites() {
    let rho = elaborate_module("Rholang.module", &[
        ("Rholang.module", RHOLANG),
        ("UnivAlg.module", UNIV_ALG),
    ])
    .expect("Rholang elaborates");
    assert!(!rho.terms.is_empty());
    assert!(
        !rho.rewrites.is_empty(),
        "the rho calculus has a COMM rewrite"
    );
}

#[test]
fn a_missing_import_is_an_error() {
    let error = elaborate_module("Rholang.module", &[("Rholang.module", RHOLANG)]);
    // Rholang.module builds on UnivAlg.module; without it elaboration must fail.
    if RHOLANG.contains("UnivAlg") {
        assert!(error.is_err());
    } else {
        panic!("Rholang.module no longer imports UnivAlg; update this test");
    }
}
