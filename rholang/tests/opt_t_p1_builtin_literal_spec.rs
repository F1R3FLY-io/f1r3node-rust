#![cfg(feature = "f1r3lang-ddl")]

// OPT-T item 5: does a theory term of a BUILTIN NUMERIC sort survive to the
// stored term on the candidate? The parser is known to drop Boolean literals;
// this pins the integer case and contrasts it with the boolean one. No runtime
// or COMM is needed: the reflect path (parse -> ground -> reflect_stored_value)
// is exactly what a produce would store.

use std::collections::BTreeMap;

use models::rhoapi::expr::ExprInstance;
use models::rhoapi::Par;
use rholang::rust::interpreter::f1r3lang_ddl::{
    category, elaborate_theory, install_theory, parse_term_template, reflect_stored_value,
    template_ground_term, InstalledTheory, ReflectionAllowance, RuntimeTemplatePiece,
};

const GENEROUS: ReflectionAllowance = ReflectionAllowance { work: 1_000_000, bytes: 1_000_000 };

const NUM: &str = r#"
Theory Num() {
  Types { Val; noadmit N = BigInt; }
  Exports { Val; }
  Terms {
    Lit  . n:N |- "lit" "(" n ")" : Val;
    Bare . n:N |- n : Val;
  }
}
"#;

const FLAG: &str = r#"
Theory Flag() {
  Types { Val; noadmit B = bool; }
  Exports { Val; }
  Terms {
    Set . b:B |- "set" "(" b ")" : Val;
  }
}
"#;

fn installed(source: &str, what: &str) -> InstalledTheory {
    install_theory(&elaborate_theory(source).unwrap_or_else(|e| panic!("{what} elaborates: {e:?}")))
        .unwrap_or_else(|e| panic!("{what} installs: {e:?}"))
}

fn stored(theory: &InstalledTheory, sort: &str, text: &str) -> Par {
    let cat = category(theory, sort).expect("a category of the theory");
    let pieces = [RuntimeTemplatePiece::Text(text.to_string())];
    let parse = parse_term_template(theory, cat, &pieces, &[])
        .unwrap_or_else(|e| panic!("`{text}` parses: {e:?}"));
    let (term, _) = template_ground_term(theory, &parse, &BTreeMap::new(), GENEROUS)
        .unwrap_or_else(|e| panic!("`{text}` grounds: {e:?}"));
    reflect_stored_value(theory, &term)
}

// Every GInt that appears anywhere in the reflected Par.
fn gints(par: &Par) -> Vec<i64> {
    let mut found = Vec::new();
    for expr in &par.exprs {
        match &expr.expr_instance {
            Some(ExprInstance::GInt(n)) => found.push(*n),
            Some(ExprInstance::EListBody(list)) => {
                for p in &list.ps {
                    found.extend(gints(p));
                }
            }
            _ => {}
        }
    }
    found
}

fn has_gbool(par: &Par) -> bool {
    par.exprs.iter().any(|e| {
        matches!(e.expr_instance, Some(ExprInstance::GBool(_)))
            || matches!(&e.expr_instance, Some(ExprInstance::EListBody(l)) if l.ps.iter().any(has_gbool))
    })
}

fn try_stored(theory: &InstalledTheory, sort: &str, text: &str) -> Result<Par, String> {
    let cat = category(theory, sort).ok_or("no category")?;
    let pieces = [RuntimeTemplatePiece::Text(text.to_string())];
    let parse = parse_term_template(theory, cat, &pieces, &[]).map_err(|e| format!("{e:?}"))?;
    let (term, _) = template_ground_term(theory, &parse, &BTreeMap::new(), GENEROUS)
        .map_err(|e| format!("{e:?}"))?;
    Ok(reflect_stored_value(theory, &term))
}

// FINDING (candidate f1r3lang-ca/integration 2c7679ef): an integer literal of a
// builtin numeric sort does not survive to a stored term — it is rejected at the
// lexer before it reaches a term. Every surface fails `Parse(Lex ..)` at the
// first digit. This pins that behaviour; flip the expectation if the candidate
// starts lexing builtin-numeric literals.
#[test]
fn an_integer_literal_of_a_builtin_numeric_sort_does_not_reach_a_stored_term() {
    let num = installed(NUM, "Num");
    let mut any_gint = false;
    for text in ["lit(42)", "lit(4)", "lit(0)", "42", "4", "0"] {
        match try_stored(&num, "Val", text) {
            Ok(par) => {
                let ints = gints(&par);
                println!("  `{text}` -> stored OK; GInts found: {ints:?}");
                if !ints.is_empty() {
                    any_gint = true;
                }
            }
            Err(e) => {
                println!("  `{text}` -> rejected: {e}");
                assert!(e.contains("Lex"), "`{text}` expected a lexer rejection, got {e}");
            }
        }
    }
    assert!(
        !any_gint,
        "a builtin-numeric literal reached a stored GInt — P1 may now be expressible; revisit"
    );
}

#[test]
fn a_boolean_literal_of_a_builtin_sort_is_dropped() {
    let flag = installed(FLAG, "Flag");
    let par = stored(&flag, "Val", "set(true)");
    println!("P1-contrast boolean stored Par: {par:?}");
    // Documents today's behaviour: the boolean literal does not survive.
    assert!(!has_gbool(&par), "boolean literal unexpectedly survived: {par:?}");
}
