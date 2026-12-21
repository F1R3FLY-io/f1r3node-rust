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
    for count in [10usize, 30, 31, 50, 100, 200, 400, 800] {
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

fn operators_on_levels(count: usize, levels: usize) -> String {
    let lines: String = (0..count)
        .map(|index| {
            format!(
                "    Op{index} . x:E, y:E |- x \"o{index}\" y : E left prefix({});\n",
                10 + index % levels
            )
        })
        .collect();
    format!(
        "Theory Ops() {{ Types {{ E; }} Exports {{ E; }} Terms {{\n    V . |- \"v\" : E;\n{lines} }} }}"
    )
}

fn builds(source: &str) -> bool {
    let language = elaborate_theory(source).expect("the theory elaborates");
    build(&language.grammar_core).is_ok()
}

#[test]
fn the_most_binary_operators_that_build_on_a_fixed_number_of_levels() {
    for levels in [1usize, 5, 10] {
        let (mut builds_at, mut refused_at) = (levels, 256usize);
        assert!(builds(&operators_on_levels(builds_at, levels)));
        assert!(!builds(&operators_on_levels(refused_at, levels)));
        while refused_at - builds_at > 1 {
            let middle = (builds_at + refused_at) / 2;
            match builds(&operators_on_levels(middle, levels)) {
                true => builds_at = middle,
                false => refused_at = middle,
            }
        }
        report(
            &format!("operators x{builds_at} on {levels} levels (the most that build)"),
            &operators_on_levels(builds_at, levels),
        );
        report(
            &format!("operators x{refused_at} on {levels} levels (the fewest refused)"),
            &operators_on_levels(refused_at, levels),
        );
    }
}

fn levels_as_sorts(levels: usize, per_level: usize) -> String {
    let types: String = (0..levels).map(|level| format!("S{level}; ")).collect();
    let lines: String = (0..levels)
        .map(|level| match level + 1 < levels {
            true => {
                let operators: String = (0..per_level)
                    .map(|index| {
                        format!(
                            "    Op{level}x{index} . x:S{level}, y:S{level} |- x \
                             \"o{level}x{index}\" y : S{level} left prefix({});\n",
                            10 + level
                        )
                    })
                    .collect();
                format!(
                    "    Up{level} . x:S{} |- x : S{level} left prefix({});\n{operators}",
                    level + 1,
                    500 + level
                )
            }
            false => format!("    Leaf . |- \"v\" : S{level};\n"),
        })
        .collect();
    format!("Theory Levels() {{ Types {{ {types}}} Exports {{ S0; }} Terms {{\n{lines} }} }}")
}

#[test]
fn the_most_binary_operators_that_build_with_a_sort_for_each_level() {
    for levels in [5usize, 10] {
        let sorts = levels + 1;
        let (mut builds_at, mut refused_at) = (1usize, 64usize);
        assert!(builds(&levels_as_sorts(sorts, builds_at)));
        assert!(!builds(&levels_as_sorts(sorts, refused_at)));
        while refused_at - builds_at > 1 {
            let middle = (builds_at + refused_at) / 2;
            match builds(&levels_as_sorts(sorts, middle)) {
                true => builds_at = middle,
                false => refused_at = middle,
            }
        }
        report(
            &format!(
                "{levels} levels as sorts, {builds_at} operators each, {} in all (the most that \
                 build)",
                levels * builds_at
            ),
            &levels_as_sorts(sorts, builds_at),
        );
        report(
            &format!("{levels} levels as sorts, {refused_at} operators each (the fewest refused)"),
            &levels_as_sorts(sorts, refused_at),
        );
    }
}
