#![cfg(feature = "f1r3lang-ddl")]

use mettail_lalr::{build, Refusal, MAX_KERNEL_ITEMS, MAX_STATES};
use rholang::rust::interpreter::f1r3lang_ddl::elaborate_theory;

const MONOID: &str = r#"Theory Monoid() { Types { Elem; } Exports { Elem; } Terms {
    One  . |- "1" : Elem;
    Mult . x:Elem, y:Elem |- "(" x "*" y ")" : Elem; } }"#;
const LAMBDA: &str = r#"Theory Lambda() { Types { Term; } Exports { Term; } Terms {
    Lam . ^x.b:[Term -> Term] |- "(" "lam" x "." b ")" : Term;
    App . f:Term, a:Term |- "(" f a ")" : Term; } }"#;
const SYSTEM_F_OF_THE_SPECS: &str = r#"
Theory SystemF() {
  Types { Term; Type; }
  Exports { Term; }
  Terms {
    K    . |- "k" : Term;
    Y    . |- "y" : Term;
    Lam  . ^x.body:[Term -> Term] |- "(" "lam" x "." body ")" : Term;
    App  . fun:Term, arg:Term |- fun arg : Term left prefix(20);
    Unit . |- "unit" : Type;
  }
}
"#;
const REGEX: &str = include_str!("f1r3lang_oslf/regex_nullable.theory");
const OVERLOADED: &str = include_str!("f1r3lang_oslf/overloaded.theory");
const WITHHELD: &str = include_str!("f1r3lang_oslf/withheld.theory");
const JUXTAPOSITION: &str = include_str!("f1r3lang_parse_bound/juxtaposition_system_f.theory");

fn report(name: &str, source: &str) {
    let language = match elaborate_theory(source) {
        Ok(language) => language,
        Err(why) => {
            println!("TABLE {name}: does not elaborate: {why}");
            return;
        }
    };
    let stored = language.canonical_value.canonical_bytes().len();
    match build(&language.grammar_core) {
        Ok(built) => {
            let c = built.counts;
            println!(
                "TABLE {name}: source_bytes={} stored_bytes={stored} productions={} \
                 right_symbols={} rules={} states={} kernel_items={} goto_computations={} \
                 propagation_steps={} set_unions={} resolved_by_declaration={} table_bytes={}",
                source.len(),
                c.productions,
                c.right_symbols,
                c.rules,
                c.states,
                c.kernel_items,
                c.goto_computations,
                c.propagation_steps,
                c.set_unions,
                c.resolved_by_declaration,
                built.table.to_bytes().len()
            );
            assert!(c.states <= MAX_STATES && c.kernel_items <= MAX_KERNEL_ITEMS);
        }
        Err(Refusal::Conflicts(conflicts)) => println!(
            "TABLE {name}: source_bytes={} stored_bytes={stored} refused, {} conflicts",
            source.len(),
            conflicts.len()
        ),
        Err(refusal) => println!(
            "TABLE {name}: source_bytes={} stored_bytes={stored} refused: {refusal}",
            source.len()
        ),
    }
}

fn long_constants(productions: usize) -> String {
    let lines: String = (0..productions)
        .map(|index| {
            format!(
                "    P{index} . |- \"p{index}\" {}: Big;\n",
                "\"x\" ".repeat(11)
            )
        })
        .collect();
    format!("Theory Big() {{ Types {{ Big; }} Exports {{ Big; }} Terms {{\n{lines} }} }}")
}

fn operators(count: usize) -> String {
    let lines: String = (0..count)
        .map(|index| {
            format!(
                "    Op{index} . x:E, y:E |- x \"o{index}\" y : E left prefix({});\n",
                10 + index
            )
        })
        .collect();
    format!(
        "Theory Ops() {{ Types {{ E; }} Exports {{ E; }} Terms {{\n    V . |- \"v\" : E;\n{lines} }} }}"
    )
}

fn sorts_in_a_chain(count: usize) -> String {
    let types: String = (0..count).map(|index| format!("S{index}; ")).collect();
    let lines: String = (0..count)
        .map(|index| match index + 1 < count {
            true => format!(
                "    Up{index} . x:S{} |- x : S{index} left prefix({});\n    \
                 Op{index} . x:S{index}, y:S{index} |- x \"o{index}\" y : S{index} left \
                 prefix({});\n",
                index + 1,
                500 + index,
                10 + index
            ),
            false => format!("    Leaf . |- \"v\" : S{index};\n"),
        })
        .collect();
    format!("Theory Chain() {{ Types {{ {types}}} Exports {{ S0; }} Terms {{\n{lines} }} }}")
}

#[test]
fn table_construction_for_the_theories_of_the_tree() {
    println!("caps: {MAX_STATES} states, {MAX_KERNEL_ITEMS} kernel items");
    for (name, source) in [
        ("Monoid", MONOID),
        ("Lambda", LAMBDA),
        ("SystemF of the specs (App declared)", SYSTEM_F_OF_THE_SPECS),
        ("RegexNullable", REGEX),
        ("Overloaded", OVERLOADED),
        ("Withheld", WITHHELD),
        ("juxtaposition System F (undeclared)", JUXTAPOSITION),
    ] {
        report(name, source);
    }
}

#[test]
fn table_construction_towards_the_caps() {
    for productions in [10usize, 50, 100, 200, 300, 340, 341, 342] {
        report(
            &format!("long constants x{productions}"),
            &long_constants(productions),
        );
    }
    for count in [10usize, 50, 100, 200, 400, 800] {
        report(&format!("operators x{count}"), &operators(count));
    }
    for count in [5usize, 10, 20, 40, 80] {
        report(&format!("sort chain x{count}"), &sorts_in_a_chain(count));
    }
}

#[test]
#[ignore = "heavy: about a thousand million set unions; run with --ignored --nocapture"]
fn table_construction_at_the_kernel_item_cap() {
    for count in [150usize, 178, 179] {
        report(&format!("operators x{count}"), &operators(count));
    }
}
