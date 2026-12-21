#![cfg(feature = "f1r3lang-ddl")]

use rholang::rust::interpreter::f1r3lang_ddl::{
    theory_install_outcome, InstalledTheory, ParserImageCache,
};
use rholang::rust::interpreter::f1r3lang_oslf::{
    binder_within, lower_where, BoundVariable, LogicImages, Span, SurfaceCondition, SurfaceMatches,
    SurfacePiece, SurfaceTemplate, TheoryLogic, WhereTheory,
};
use rholang::rust::interpreter::f1r3lang_theory_store::StoredTheory;
use std::sync::Arc;

const UNDECLARED_SYSTEM_F: &str =
    include_str!("f1r3lang_parse_bound/juxtaposition_system_f.theory");
const UNDECLARED: &str = "fun arg : Term;";
const REGEX: &str = include_str!("f1r3lang_oslf/regex_nullable.theory");
const MONOID: &str = r#"Theory Monoid() { Types { Elem; } Exports { Elem; } Terms {
    One  . |- "1" : Elem;
    Mult . x:Elem, y:Elem |- "(" x "*" y ")" : Elem; } }"#;
const AT: Span = Span { start: 3, end: 9 };

fn system_f() -> String {
    assert!(UNDECLARED_SYSTEM_F.contains(UNDECLARED));
    UNDECLARED_SYSTEM_F.replace(UNDECLARED, "fun arg : Term left prefix(20);")
}

struct Theory {
    name: &'static str,
    stored: StoredTheory,
    parser: Arc<InstalledTheory>,
    logic: Arc<TheoryLogic>,
}

fn theory(name: &'static str, source: &str) -> Theory {
    let stored = theory_install_outcome(name, source.as_bytes()).expect("the theory elaborates");
    let parser = ParserImageCache::new().image(&stored).expect("an image");
    let logic = LogicImages::new().logic(&stored).expect("a logic image");
    Theory {
        name,
        stored,
        parser,
        logic,
    }
}

fn template(theory: &str, sort: &str, pieces: Vec<SurfacePiece>) -> SurfaceCondition {
    SurfaceCondition::Template(SurfaceTemplate {
        theory: theory.to_string(),
        sort: sort.to_string(),
        pieces,
        span: AT,
    })
}

fn text(text: &str) -> SurfacePiece {
    SurfacePiece::Text(text.to_string())
}

impl Theory {
    fn lower(
        &self,
        bound: &[(&str, &str)],
        subject: &str,
        condition: SurfaceCondition,
    ) -> Result<(), (Span, String)> {
        let bound: Vec<BoundVariable> = bound
            .iter()
            .enumerate()
            .map(|(index, (name, sort))| BoundVariable {
                name: name.to_string(),
                sort: sort.to_string(),
                index,
            })
            .collect();
        let theory = WhereTheory {
            name: self.name,
            hash: self.stored.hash,
            parser: &self.parser,
            logic: &self.logic,
        };
        let matches = SurfaceMatches {
            subject: subject.to_string(),
            condition,
            span: AT,
        };
        lower_where(&theory, &bound, &matches)
            .map(|_| ())
            .map_err(|error| (error.span, error.message))
    }
}

const REFUSAL: &str =
    "terms of Term may hold a binder (Lam); a where-condition on them cannot be decided yet";

#[test]
fn a_condition_whose_subject_may_hold_a_binder_is_refused_naming_the_sort_and_the_production() {
    let system_f = theory("SystemF", &system_f());
    assert_eq!(
        system_f.lower(
            &[("t", "Term")],
            "t",
            template("SystemF", "Term", vec![text("k")])
        ),
        Err((AT, REFUSAL.to_string())),
        "even for a pattern with no binder in it"
    );
    assert_eq!(
        system_f.lower(&[("t", "Term")], "t", SurfaceCondition::True(AT)),
        Err((AT, REFUSAL.to_string()))
    );
}

#[test]
fn a_condition_that_captures_a_variable_of_such_a_sort_is_refused_the_same_way() {
    let system_f = theory("SystemF", &system_f());
    let on_a_type = |pieces| system_f.lower(&[("u", "Type"), ("t", "Term")], "u", pieces);
    assert_eq!(
        on_a_type(template(
            "SystemF",
            "Type",
            vec![SurfacePiece::Value {
                name: "t".to_string()
            }]
        )),
        Err((AT, REFUSAL.to_string()))
    );
    assert_eq!(
        on_a_type(template("SystemF", "Type", vec![text("unit")])),
        Ok(()),
        "a Type holds no binder, and a bound Term the condition does not mention is no obstacle"
    );
}

#[test]
fn the_rule_reads_reachability_from_the_grammar() {
    let system_f = theory("SystemF", &system_f());
    assert_eq!(
        binder_within(system_f.parser.grammar(), "Term"),
        Some("Lam".to_string())
    );
    assert_eq!(binder_within(system_f.parser.grammar(), "Type"), None);
    let regex = theory("RegexNullable", REGEX);
    for sort in ["Pattern", "Computation", "NFrames"] {
        assert_eq!(binder_within(regex.parser.grammar(), sort), None, "{sort}");
    }
    let monoid = theory("Monoid", MONOID);
    assert_eq!(binder_within(monoid.parser.grammar(), "Elem"), None);

    let nested = theory(
        "Nested",
        r#"Theory Nested() { Types { Outer; Inner; Leaf; } Exports { Outer; } Terms {
            Wrap . i:Inner |- "wrap" "(" i ")" : Outer;
            Stop . |- "stop" : Leaf;
            Keep . l:Leaf |- "keep" "(" l ")" : Inner;
            Bind . ^x.b:[Inner -> Inner] |- "bind" x "." b : Inner; } }"#,
    );
    assert_eq!(
        binder_within(nested.parser.grammar(), "Outer"),
        Some("Bind".to_string()),
        "through Inner"
    );
    assert_eq!(binder_within(nested.parser.grammar(), "Leaf"), None);
}

#[test]
fn regex_and_monoid_conditions_are_lowered_as_before() {
    let regex = theory("RegexNullable", REGEX);
    assert_eq!(
        regex.lower(
            &[("c", "Pattern")],
            "c",
            SurfaceCondition::Modality {
                context: Some(SurfaceTemplate {
                    theory: "RegexNullable".to_string(),
                    sort: "Computation".to_string(),
                    pieces: vec![text("nEval("), SurfacePiece::ContextHole, text(",nNil)")],
                    span: AT,
                }),
                threshold: None,
                body: Box::new(template(
                    "RegexNullable",
                    "Computation",
                    vec![text("nReturn(yes,nNil)")]
                )),
                span: AT,
            }
        ),
        Ok(())
    );
    let monoid = theory("Monoid", MONOID);
    assert_eq!(
        monoid.lower(
            &[("e", "Elem")],
            "e",
            template("Monoid", "Elem", vec![text("(1*1)")])
        ),
        Ok(())
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn through_a_deploy_it_is_a_compile_error_and_is_charged() {
    use crypto::rust::hash::blake2b512_random::Blake2b512Random;
    use rholang::rust::interpreter::accounting::costs::Cost;
    use rholang::rust::interpreter::rho_runtime::RhoRuntime;
    use rholang::rust::interpreter::test_utils::resources::with_runtime;
    use std::collections::HashMap;

    let hex: String = system_f()
        .bytes()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let install = format!(
        r#"new install(`rho:f1r3lang:theory:install`), ack in {{
             install!("SystemF", "{hex}".hexToBytes(), *ack) | for (@r <- ack) {{ @"installed"!(r) }}
           }}"#
    );
    let pad = " ".repeat(20);
    let guarded = format!(
        "new s : SystemF in {{ for (@SystemF:Term`${{t}}{pad}` <- s where t matches \
         SystemF:Term`k`) {{ Nil }} }}"
    );
    let unguarded =
        format!("new s : SystemF in {{ for (@SystemF:Term`${{t}}{pad}` <- s) {{ Nil }} }}");
    let mut seen = Vec::new();
    let slot = &mut seen;
    with_runtime("where-binders-", |runtime| async move {
        for (seed, source) in [install, guarded, unguarded].iter().enumerate() {
            let result = runtime
                .evaluate(
                    source,
                    Cost::create(i64::MAX, "where binders".to_string()),
                    HashMap::new(),
                    Blake2b512Random::create_from_bytes(&[seed as u8]),
                )
                .await
                .expect("evaluation runs");
            slot.push((
                result
                    .errors
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>(),
                result.cost.value,
            ));
        }
    })
    .await;
    assert!(seen[0].0.is_empty(), "{:?}", seen[0].0);
    println!("{:?}", seen[1]);
    assert_eq!(seen[1].0.len(), 1);
    assert!(seen[1].0[0].contains(REFUSAL), "{}", seen[1].0[0]);
    assert!(seen[1].1 > 0, "the failed compile is charged");
    assert!(
        seen[2].0.is_empty(),
        "the same receive with no condition compiles: {:?}",
        seen[2].0
    );
}
