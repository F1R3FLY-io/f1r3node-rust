#![cfg(feature = "f1r3lang-ddl")]

// OPT-T finish-line item 6: can theories use the original rholang builtin
// types (Bool, Int, String, Uri, ByteArray)? Two measure-only probes
// (`probe_builtin_types_across_routes` and `probe_typed_channels_bcd`)
// explored this across four routes (literal in term text, builtin through a
// hole, typed channel, where-condition). They only printed; they pinned
// nothing the acceptance suite (`f1r3lang_ground_acceptance.rs`) does not, so
// they have been removed. Their findings are recorded in
// docs/f1r3lang-ca/throughput/builtin-types-probe.md. What remains are the two
// pinned findings from that pass.

use std::collections::BTreeMap;

use models::rhoapi::expr::ExprInstance;
use models::rhoapi::Par;
use rholang::rust::interpreter::f1r3lang_ddl::{
    category, elaborate_theory, install_theory, parse_term_template, reflect_stored_value,
    template_ground_term, InstalledTheory, ReflectionAllowance, RuntimeTemplatePiece,
};

const GENEROUS: ReflectionAllowance = ReflectionAllowance {
    work: 1_000_000,
    bytes: 1_000_000,
};

const NUM: &str = r#"
Theory Num() {
  Types { Val; noadmit N = BigInt; }
  Exports { Val; }
  Terms { Lit . n:N |- "lit" "(" n ")" : Val; }
}
"#;

const FLAG: &str = r#"
Theory Flag() {
  Types { Val; noadmit B = bool; }
  Exports { Val; }
  Terms { Set . b:B |- "set" "(" b ")" : Val; }
}
"#;

fn stored(theory: &InstalledTheory, sort: &str, text: &str) -> Par {
    let cat = category(theory, sort).expect("a category of the theory");
    let pieces = [RuntimeTemplatePiece::Text(text.to_string())];
    let parse = parse_term_template(theory, cat, &pieces, &[])
        .unwrap_or_else(|e| panic!("`{text}` parses: {e:?}"));
    let (term, _) = template_ground_term(theory, &parse, &BTreeMap::new(), GENEROUS)
        .unwrap_or_else(|e| panic!("`{text}` grounds: {e:?}"));
    reflect_stored_value(theory, &term)
}

fn has_gbool(par: &Par) -> bool {
    par.exprs.iter().any(|e| {
        matches!(e.expr_instance, Some(ExprInstance::GBool(_)))
            || matches!(&e.expr_instance, Some(ExprInstance::EListBody(l)) if l.ps.iter().any(has_gbool))
    })
}

#[test]
fn an_integer_literal_of_a_builtin_numeric_sort_does_not_reach_a_stored_term() {
    let num =
        install_theory(&elaborate_theory(NUM).expect("Num elaborates")).expect("Num installs");
    let cat = category(&num, "Val").expect("Val");
    for text in ["lit(42)", "lit(4)", "42", "4"] {
        let pieces = [RuntimeTemplatePiece::Text(text.to_string())];
        let err = parse_term_template(&num, cat, &pieces, &[])
            .err()
            .map(|e| format!("{e:?}"))
            .unwrap_or_default();
        assert!(
            err.contains("Lex"),
            "`{text}` expected a lexer rejection, got `{err}`"
        );
    }
}

#[test]
fn a_boolean_literal_of_a_builtin_sort_is_dropped() {
    let flag =
        install_theory(&elaborate_theory(FLAG).expect("Flag elaborates")).expect("Flag installs");
    let par = stored(&flag, "Val", "set(true)");
    assert!(
        !has_gbool(&par),
        "boolean literal unexpectedly survived: {par:?}"
    );
}
