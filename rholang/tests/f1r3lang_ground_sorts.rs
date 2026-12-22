#![cfg(feature = "f1r3lang-ddl")]

use rholang::rust::interpreter::f1r3lang_ddl::{theory_install_outcome, REFUSED_GROUND_SORT};

const REGEX: &str = include_str!("f1r3lang_oslf/regex_nullable.theory");
const OVERLOADED: &str = include_str!("f1r3lang_oslf/overloaded.theory");
const WITHHELD: &str = include_str!("f1r3lang_oslf/withheld.theory");
const MONOID: &str = r#"Theory Monoid() { Types { Elem; } Exports { Elem; } Terms {
    One  . |- "1" : Elem;
    Mult . x:Elem, y:Elem |- "(" x "*" y ")" : Elem; } }"#;
const LAMBDA: &str = r#"Theory Lambda() { Types { Term; } Exports { Term; } Terms {
    Lam . ^x.b:[Term -> Term] |- "(" "lam" x "." b ")" : Term;
    App . f:Term, a:Term |- "(" f a ")" : Term; } }"#;

fn theory(types: &str, terms: &str) -> String {
    format!(
        "Theory T() {{ Types {{ E; {types} }} Exports {{ E; }} Terms {{\n    Z . |- \"z\" : E;\n{terms} }} }}"
    )
}

fn installs(source: &str) -> bool {
    theory_install_outcome("T", source.as_bytes()).is_ok()
}

fn refusal(source: &str) -> String {
    theory_install_outcome("T", source.as_bytes()).expect_err("the install is refused")
}

#[test]
fn the_admitted_theories_install() {
    for (name, source) in [
        ("Monoid", MONOID),
        ("Lambda", LAMBDA),
        ("RegexNullable", REGEX),
        ("Overloaded", OVERLOADED),
        ("Withheld", WITHHELD),
    ] {
        assert!(
            theory_install_outcome(name, source.as_bytes()).is_ok(),
            "{name}"
        );
    }
}

#[test]
fn a_ground_name_with_its_own_carrier_and_no_constructor_installs() {
    assert!(installs(&theory(
        "noadmit Bool = bool;",
        "    F . b:Bool |- \"f(\" b \")\" : E;\n"
    )));
    assert!(installs(&theory(
        "noadmit Int = i64; noadmit String = String;",
        ""
    )));
}

#[test]
fn a_ground_name_with_a_constructor_is_refused_naming_the_production() {
    let source = theory(
        "noadmit Bool = bool;",
        "    BFalse . |- \"no\" : Bool;\n    BTrue . |- \"yes\" : Bool;\n",
    );
    assert_eq!(
        refusal(&source),
        format!(
            "{REFUSED_GROUND_SORT}: sort Bool is the ground type Bool; production BFalse constructs it"
        )
    );
    assert_eq!(refusal(&source), refusal(&source));
}

#[test]
fn an_alias_with_a_constructor_is_refused_naming_the_ground_type() {
    assert_eq!(
        refusal(&theory(
            "noadmit Flag = bool;",
            "    No . |- \"no\" : Flag;\n"
        )),
        format!(
            "{REFUSED_GROUND_SORT}: sort Flag is the ground type Bool; production No constructs it"
        )
    );
    assert_eq!(
        refusal(&theory("noadmit Nat = BigInt;", "    Zero . |- \"zero\" : Nat;\n")),
        format!(
            "{REFUSED_GROUND_SORT}: sort Nat is the ground type BigInt; production Zero constructs it"
        )
    );
    assert!(installs(&theory(
        "noadmit Scalar = String;",
        "    Lit . s:Scalar |- \"lit(\" s \")\" : E;\n"
    )));
}

#[test]
fn a_ground_name_with_another_carrier_or_none_is_refused() {
    for types in [
        "noadmit Int = i32;",
        "noadmit Bool = String;",
        "noadmit Bool;",
        "noadmit Uri = String;",
    ] {
        let name = types
            .split_whitespace()
            .nth(1)
            .unwrap()
            .trim_end_matches(';');
        assert_eq!(
            refusal(&theory(types, "")),
            format!(
                "{REFUSED_GROUND_SORT}: sort {name} has the name of a ground type and another carrier"
            ),
            "{types}"
        );
    }
}

#[test]
fn a_reserved_name_is_refused() {
    for name in [
        "Int64",
        "List",
        "Tuple",
        "Set",
        "Map",
        "PathMap",
        "Zipper",
        "F1r3langProc",
        "F1r3langTerm",
    ] {
        assert_eq!(
            refusal(&theory(&format!("noadmit {name};"), "")),
            format!("{REFUSED_GROUND_SORT}: sort {name} is reserved for a ground type"),
            "{name}"
        );
    }
}

#[test]
fn a_carrier_that_is_not_rholangs_is_a_sort_of_the_theory() {
    assert!(installs(&theory(
        "noadmit Small = i8;",
        "    Tiny . |- \"tiny\" : Small;\n    S . s:Small |- \"s(\" s \")\" : E;\n"
    )));
    assert!(installs(&theory(
        "Proc;",
        "    Stop . |- \"stop\" : Proc;\n"
    )));
}

#[test]
fn int64_is_reserved_whatever_its_carrier() {
    for types in ["noadmit Int64 = i64;", "noadmit Int64;"] {
        assert_eq!(
            refusal(&theory(types, "")),
            format!("{REFUSED_GROUND_SORT}: sort Int64 is reserved for a ground type"),
            "{types}"
        );
    }
}

#[test]
fn a_ground_sort_a_theory_mentions_and_does_not_declare_installs() {
    for terms in [
        "    I . n:Int |- \"i\" \"(\" n \")\" : E;\n",
        "    U . u:Uri |- \"u\" \"(\" u \")\" : E;\n",
        "    P . p:F1r3langProc |- \"p\" \"(\" p \")\" : E;\n",
        "    X . x:F1r3langTerm |- \"x\" \"(\" x \")\" : E;\n",
    ] {
        assert!(installs(&theory("", terms)), "{terms}");
    }
}

#[test]
fn a_theory_may_not_construct_a_ground_sort_it_does_not_declare() {
    assert_eq!(
        refusal(&theory("", "    Mine . |- \"mine\" : Int;\n")),
        "elaboration-failed: 3:5: [undeclared-category] term `Mine` produces category `Int`, which no `Types` or `Exports` block declares"
    );
}

#[test]
fn a_constructor_with_a_reserved_name_is_refused() {
    assert_eq!(
        refusal(&theory("", "    F1r3langTuple . |- \"t\" : E;\n")),
        "elaboration-failed: 3:5: [repeat-label] constructor `F1r3langTuple` has a reserved name"
    );
}
