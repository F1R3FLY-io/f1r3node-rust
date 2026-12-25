use rholang::rust::interpreter::compiler::compiler::Compiler;
use rholang::rust::interpreter::compiler::guard_check::{method_refusal, Guarded};
use rholang::rust::interpreter::language::NAME_AND_VERSION;

const METHODS: [&str; 55] = [
    "nth",
    "toByteArray",
    "hexToBytes",
    "bytesToHex",
    "concatBytes",
    "validUtf8PrefixLen",
    "decodeUtf8",
    "toUtf8Bytes",
    "union",
    "diff",
    "intersection",
    "restriction",
    "dropHead",
    "run",
    "readZipper",
    "readZipperAt",
    "writeZipper",
    "writeZipperAt",
    "descendTo",
    "getLeaf",
    "getSubtrie",
    "setLeaf",
    "setSubtrie",
    "removeLeaf",
    "removeBranches",
    "graft",
    "joinInto",
    "atPath",
    "pathExists",
    "createPath",
    "prunePath",
    "reset",
    "ascendOne",
    "ascend",
    "toNextSibling",
    "toPrevSibling",
    "descendFirst",
    "descendIndexedBranch",
    "childCount",
    "add",
    "delete",
    "contains",
    "get",
    "getOrElse",
    "set",
    "keys",
    "size",
    "length",
    "slice",
    "take",
    "toList",
    "toSet",
    "toMap",
    "toString",
    "toBigInt",
];

fn refusal(source: &str) -> String {
    match Compiler::source_to_adt(source) {
        Ok(_) => "compiles".to_string(),
        Err(error) => error.to_string(),
    }
}

fn refused_with(method: &str, guarded: Guarded) -> String {
    format!("Normalizer error: {}", method_refusal(method, guarded))
}

#[test]
fn the_two_texts_are_the_accepted_ones() {
    assert_eq!(
        method_refusal("length", Guarded::Receive),
        "a guard cannot evaluate the method `length`; test it in the body, or match the shape in \
         the receive pattern"
    );
    assert_eq!(
        method_refusal("length", Guarded::Case),
        "a guard cannot evaluate the method `length`; test it in the case's body, or match the \
         shape in the case's pattern"
    );
}

#[test]
fn every_method_of_the_reducer_is_refused_by_name_in_the_guard_of_a_receive() {
    for method in METHODS {
        let source = format!("new c in {{ for (@x <- c where x.{method}(1) == 1) {{ Nil }} }}");
        assert_eq!(refusal(&source), refused_with(method, Guarded::Receive));
    }
}

#[test]
fn every_method_of_the_reducer_is_refused_by_name_in_the_guard_of_a_case() {
    for method in METHODS {
        let source = format!("match 1 {{ x where x.{method}(1) == 1 => Nil _ => Nil }}");
        assert_eq!(refusal(&source), refused_with(method, Guarded::Case));
    }
}

#[test]
fn a_method_is_refused_wherever_it_is_in_the_guard_and_the_first_written_is_named() {
    for (guard, method) in [
        ("x.length() == 2", "length"),
        ("2 == x.length()", "length"),
        ("x.size() + 1 > 2 and x.length() == 2", "size"),
        ("not (x.contains(1))", "contains"),
        ("(x ++ [1]).length() == 2", "length"),
        ("[x.nth(0)] == [1]", "nth"),
        ("x.slice(0, 1).length() == 1", "length"),
        ("x.frobnicate() == 1", "frobnicate"),
        ("x.length()", "length"),
    ] {
        let source = format!("new c in {{ for (@x <- c where {guard}) {{ Nil }} }}");
        assert_eq!(
            refusal(&source),
            refused_with(method, Guarded::Receive),
            "{guard}"
        );
        let source = format!("match [1] {{ x where {guard} => Nil _ => Nil }}");
        assert_eq!(
            refusal(&source),
            refused_with(method, Guarded::Case),
            "{guard}"
        );
    }
}

#[test]
fn a_method_is_refused_in_the_guard_of_each_form_of_receive() {
    for source in [
        "new c in { for (@x <= c where x.length() == 1) { Nil } }",
        "new c in { for (@x <<- c where x.length() == 1) { Nil } }",
        "new c, d in { for (@x <- c & @y <- d where x.length() == y) { Nil } }",
        "new c, d in { for (@x <- c ; @y <- d where x.length() == y) { Nil } }",
        "new c, d in { for (@x <- c where x.length() == 1 ; @y <- d) { Nil } }",
    ] {
        assert_eq!(
            refusal(source),
            refused_with("length", Guarded::Receive),
            "{source}"
        );
    }
}

#[test]
fn a_guard_with_the_operators_the_evaluator_has_still_compiles() {
    for guard in [
        "x ++ [1] == [1, 1]",
        "x ++ \"b\" == \"ab\"",
        "(x ++ y) == z",
        "x + 1 == 2",
        "x - 1 > 0",
        "x * 2 >= 4",
        "x / 2 < 4",
        "x % 2 == 0",
        "-x < 0",
        "not (x == 1)",
        "x == 1 and y != 2 or z <= 3",
        "true",
        "x",
    ] {
        let source = format!(
            "new c, d, e in {{ for (@x <- c & @y <- d & @z <- e where {guard}) {{ Nil }} }}"
        );
        assert_eq!(refusal(&source), "compiles", "{guard}");
        let source = format!("match [1, 2, 3] {{ [x, y, z] where {guard} => Nil _ => Nil }}");
        assert_eq!(refusal(&source), "compiles", "{guard}");
    }
}

#[test]
fn a_method_in_the_body_or_in_the_data_of_a_send_is_not_a_guard_s() {
    for source in [
        "new c in { for (@x <- c where x == 1) { c!(x.length()) } }",
        "new c in { c!([1].length()) | for (@x <- c) { Nil } }",
        "match [1].length() { x where x == 1 => @0!(x.toString()) _ => Nil }",
    ] {
        assert_eq!(refusal(source), "compiles", "{source}");
    }
}

fn not_yet(form: &str) -> String {
    format!(
        "Normalizer error: In {NAME_AND_VERSION}, a guard cannot evaluate {form}; test it in the \
         body"
    )
}

const NOT_YET: [(&str, &str); 12] = [
    ("(y) => y", "a lambda"),
    ("((y) => y) == x", "a lambda"),
    ("x == 1 and ((y: Int) => y + 1) == x", "a lambda"),
    ("[(y) => y] == x", "a lambda"),
    ("x(1)", "an application"),
    ("x(1) == 2", "an application"),
    ("not x(1, 2)", "an application"),
    ("((y) => y)(1) == 1", "an application"),
    ("Int -> Bool", "a Pi type"),
    ("x == (Int -> Bool)", "a Pi type"),
    ("x == ((y: Int) -> Int)", "a Pi type"),
    ("x + 1 == 2 or (Int -> Int) == x", "a Pi type"),
];

#[test]
fn a_lambda_an_application_and_a_pi_type_are_refused_in_the_guard_of_a_receive() {
    for (guard, form) in NOT_YET {
        let source = format!("new c in {{ for (@x <- c where {guard}) {{ Nil }} }}");
        assert_eq!(refusal(&source), not_yet(form), "{guard}");
    }
}

#[test]
fn a_lambda_an_application_and_a_pi_type_are_refused_in_the_guard_of_a_case() {
    for (guard, form) in NOT_YET {
        let source = format!("match 1 {{ x where {guard} => Nil _ => Nil }}");
        assert_eq!(refusal(&source), not_yet(form), "{guard}");
    }
}

#[test]
fn the_three_forms_are_refused_in_the_guard_of_each_form_of_receive() {
    for (guard, form) in [
        ("(y) => y", "a lambda"),
        ("x(1)", "an application"),
        ("Int -> Bool", "a Pi type"),
    ] {
        for source in [
            format!("new c in {{ for (@x <= c where {guard}) {{ Nil }} }}"),
            format!("new c in {{ for (@x <<- c where {guard}) {{ Nil }} }}"),
            format!("new c, d in {{ for (@x <- c & @y <- d where {guard}) {{ Nil }} }}"),
            format!("new c, d in {{ for (@x <- c ; @y <- d where {guard}) {{ Nil }} }}"),
            format!("new c, d in {{ for (@x <- c where {guard} ; @y <- d) {{ Nil }} }}"),
        ] {
            assert_eq!(refusal(&source), not_yet(form), "{source}");
        }
    }
}

#[test]
fn the_first_form_written_is_the_one_named() {
    for (guard, expected) in [
        (
            "x.length() == 1 and x(1)",
            refused_with("length", Guarded::Receive),
        ),
        ("x(1) and x.length() == 1", not_yet("an application")),
        ("((y) => y) == x or x(1)", not_yet("a lambda")),
        (
            "(Int -> Bool) == x or ((y) => y) == x",
            not_yet("a Pi type"),
        ),
    ] {
        let source = format!("new c in {{ for (@x <- c where {guard}) {{ Nil }} }}");
        assert_eq!(refusal(&source), expected, "{guard}");
    }
}

#[test]
fn the_three_forms_in_the_body_or_in_a_send_are_not_a_guard_s() {
    for source in [
        "new c in { for (@x <- c where x == 1) { c!(((y) => y)(x)) } }",
        "new c in { c!((y) => y) | for (@x <- c) { Nil } }",
        "new c in { c!(Int -> Bool) | for (@x <- c where x == 1) { Nil } }",
        "match ((y) => y)(1) { x where x == 1 => Nil _ => Nil }",
    ] {
        assert_eq!(refusal(source), "compiles", "{source}");
    }
}

const PATH_MAP: &str = "Normalizer error: a guard cannot hold a path map; test it in the body";

const PATH_MAPS: [&str; 5] = [
    "{| 1 |} == x",
    "x == {| [\"a\", \"b\"], [\"c\"] |}",
    "{| |} == x",
    "x == 1 or [{| 1 |}] == [x]",
    "not ({| x |} == {| 1 |})",
];

#[test]
fn a_path_map_written_in_a_guard_is_refused() {
    for guard in PATH_MAPS {
        let source = format!("new c in {{ for (@x <- c where {guard}) {{ Nil }} }}");
        assert_eq!(refusal(&source), PATH_MAP, "{guard}");
        let source = format!("match 1 {{ x where {guard} => Nil _ => Nil }}");
        assert_eq!(refusal(&source), PATH_MAP, "{guard}");
        for source in [
            format!("new c in {{ for (@x <= c where {guard}) {{ Nil }} }}"),
            format!("new c in {{ for (@x <<- c where {guard}) {{ Nil }} }}"),
            format!("new c, d in {{ for (@x <- c & @y <- d where {guard}) {{ Nil }} }}"),
            format!("new c, d in {{ for (@x <- c ; @y <- d where {guard}) {{ Nil }} }}"),
            format!("new c, d in {{ for (@x <- c where {guard} ; @y <- d) {{ Nil }} }}"),
        ] {
            assert_eq!(refusal(&source), PATH_MAP, "{source}");
        }
    }
}

#[test]
fn a_path_map_that_arrives_and_is_compared_or_is_in_the_body_is_not_refused() {
    for source in [
        "new c in { c!({| 1 |}) | for (@x <- c where x == x) { Nil } }",
        "new c, d in { for (@x <- c & @y <- d where x == y) { c!({| 1 |}) } }",
        "match {| 1 |} { x where x == x => @0!({| 2 |}) _ => Nil }",
        "new c in { for (@{| 1 |} <- c where true) { Nil } }",
    ] {
        assert_eq!(refusal(source), "compiles", "{source}");
    }
}

#[test]
fn of_a_path_map_and_a_method_the_first_written_is_named() {
    for (guard, expected) in [
        (
            "{| 1 |}.getLeaf() == x",
            refused_with("getLeaf", Guarded::Receive),
        ),
        ("x == {| 1 |} and x.size() == 1", PATH_MAP.to_string()),
        (
            "x.readZipper() == x",
            refused_with("readZipper", Guarded::Receive),
        ),
    ] {
        let source = format!("new c in {{ for (@x <- c where {guard}) {{ Nil }} }}");
        assert_eq!(refusal(&source), expected, "{guard}");
    }
}

#[cfg(feature = "f1r3lang-ddl")]
mod typed {
    use std::sync::Arc;

    use rholang::rust::interpreter::compiler::compiler::Compiler;
    use rholang::rust::interpreter::compiler::guard_check::Guarded;
    use rholang::rust::interpreter::compiler::theory_check::{
        self, TheoryContext, TheoryLookup, WhereParts, CONVERSION_ALLOWANCE_PER_BYTE,
    };
    use rholang::rust::interpreter::f1r3lang_ddl::{
        elaborate_theory, install_theory, theory_install_outcome, InstalledTheory,
    };
    use rholang::rust::interpreter::f1r3lang_holes::SortOrder;
    use rholang::rust::interpreter::f1r3lang_oslf::{stored_theory_logic, TheoryLogic};

    use super::{not_yet, refused_with, METHODS, NOT_YET, PATH_MAP, PATH_MAPS};

    const NUMBERS: &str = r#"
Theory Numbers() {
  Types { noadmit Int = i64; E; }
  Exports { E; }
  Terms {
    Leaf . n:Int |- "leaf(" n ")" : E;
    Pair . left:E, right:E |- "pair(" left "," right ")" : E;
  }
}
"#;

    struct Numbers {
        theory: Arc<InstalledTheory>,
        order: Arc<SortOrder>,
        logic: Arc<TheoryLogic>,
        hash: [u8; 32],
    }

    impl TheoryLookup for Numbers {
        fn theory(&self, name: &str) -> Result<Option<Arc<InstalledTheory>>, String> {
            Ok((name == "Numbers").then(|| self.theory.clone()))
        }

        fn sort_order(&self, name: &str) -> Result<Option<Arc<SortOrder>>, String> {
            Ok((name == "Numbers").then(|| self.order.clone()))
        }

        fn where_parts(&self, name: &str) -> Result<Option<WhereParts>, String> {
            Ok((name == "Numbers").then(|| WhereParts {
                hash: self.hash,
                parser: self.theory.clone(),
                logic: self.logic.clone(),
            }))
        }
    }

    fn refusal(source: &str) -> String {
        static INSTALLED: std::sync::OnceLock<(
            Arc<InstalledTheory>,
            Arc<SortOrder>,
            Arc<TheoryLogic>,
            [u8; 32],
        )> = std::sync::OnceLock::new();
        let (theory, order, logic, hash) = INSTALLED
            .get_or_init(|| {
                let language = elaborate_theory(NUMBERS).expect("Numbers elaborates");
                let theory = Arc::new(install_theory(&language).expect("Numbers installs"));
                let stored =
                    theory_install_outcome("Numbers", NUMBERS.as_bytes()).expect("Numbers stores");
                let order =
                    Arc::new(SortOrder::of_theory(&stored).expect("Numbers has a sort order"));
                let logic = Arc::new(stored_theory_logic(&stored).expect("Numbers has a logic"));
                (theory, order, logic, stored.hash)
            })
            .clone();
        let compiled = theory_check::within(
            Some(TheoryContext {
                lookup: Arc::new(Numbers {
                    theory,
                    order,
                    logic,
                    hash,
                }),
                charge: Arc::new(|_| Ok(())),
                allowance_per_byte: CONVERSION_ALLOWANCE_PER_BYTE,
            }),
            || Compiler::source_to_adt(source),
        );
        match compiled {
            Ok(_) => "compiles".to_string(),
            Err(error) => error.to_string(),
        }
    }

    #[test]
    fn every_method_of_the_reducer_is_refused_by_name_in_the_guard_of_a_typed_receive() {
        for method in METHODS {
            for guard in [
                format!("n.{method}(1) == 1"),
                format!("n + 1 == [n].{method}(1)"),
            ] {
                let source = format!(
                    "new s : Numbers in {{ for (@Numbers:E`leaf(${{n}})` <- s where {guard}) {{ \
                     Nil }} }}"
                );
                assert_eq!(
                    refusal(&source),
                    refused_with(method, Guarded::Receive),
                    "{guard}"
                );
            }
        }
    }

    #[test]
    fn a_lambda_an_application_and_a_pi_type_are_refused_in_the_guard_of_a_typed_receive() {
        for (guard, form) in NOT_YET {
            let guard = guard.replace('x', "n");
            let source = format!(
                "new s : Numbers in {{ for (@Numbers:E`leaf(${{n}})` <- s where {guard}) {{ Nil \
                 }} }}"
            );
            assert_eq!(refusal(&source), not_yet(form), "{guard}");
        }
    }

    #[test]
    fn a_path_map_written_in_the_guard_of_a_typed_receive_is_refused() {
        for guard in PATH_MAPS {
            let guard = guard.replace('x', "n");
            let source = format!(
                "new s : Numbers in {{ for (@Numbers:E`leaf(${{n}})` <- s where {guard}) {{ Nil \
                 }} }}"
            );
            assert_eq!(refusal(&source), PATH_MAP, "{guard}");
        }
    }

    #[test]
    fn a_typed_receive_keeps_its_where_condition_and_its_guards_without_a_method() {
        for guard in [
            "n + 1 == 2",
            "-n < 0",
            "n * 2 >= m",
            "e matches (Numbers:E`leaf(${_})`)",
        ] {
            let source = format!(
                "new s : Numbers, t : Numbers in {{ for (@Numbers:E`pair(leaf(${{n}}), \
                 leaf(${{m}}))` <- s & @Numbers:E`${{e}}` <- t where {guard}) {{ Nil }} }}"
            );
            assert_eq!(refusal(&source), "compiles", "{guard}");
        }
    }
}
