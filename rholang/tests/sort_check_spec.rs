//! The sort check (T-3a): a typed channel carries terms of its theory only,
//! every other channel carries rho terms only.
//!
//! Each program is run through the compiler. `passes` means the sort check
//! let it through: the program compiles or, if it uses a typed channel or a
//! term, is refused by one of the two "not yet checked" errors. `rule` is the number of the rule the check rejected it by.

use rholang::rust::interpreter::compiler::compiler::Compiler;
use rholang::rust::interpreter::errors::InterpreterError;

fn compiled(source: &str) -> Result<(), InterpreterError> {
    match Compiler::source_to_adt(source) {
        Ok(_) => Ok(()),
        Err(InterpreterError::ParserError(message)) => {
            panic!("`{source}` does not parse: {message}")
        }
        Err(other) => Err(other),
    }
}

/// The sort check accepts `source`: it compiles, or it is refused by one of
/// the two "not yet checked" errors, which come after the check.
#[track_caller]
fn passes(source: &str) {
    match compiled(source) {
        Ok(())
        | Err(
            InterpreterError::TypedChannelNotYetChecked { .. }
            | InterpreterError::ForeignTermNotYetChecked { .. },
        ) => {}
        other => panic!("`{source}` should pass the sort check, got {other:?}"),
    }
}

/// The sort check rejects `source`: (rule, channel, theory).
#[track_caller]
fn rejected(source: &str) -> (u8, String, String) {
    match compiled(source) {
        Err(InterpreterError::SortError {
            rule,
            channel,
            theory,
            source_span,
            ..
        }) => {
            assert!(source_span.start.line >= 1, "`{source}`: no position");
            (rule, channel, theory)
        }
        other => panic!("`{source}` should be rejected by the sort check, got {other:?}"),
    }
}

#[track_caller]
fn rule(source: &str) -> u8 {
    rejected(source).0
}

// ---- Meredith's example ----

const EXAMPLE: &str = r#"new s : SystemF, out(`rho:io:stdout`) in {
  let t = SystemF:Term`(lam x. x) y` in {
    for( @SystemF:Term`${f} ${arg}` <- s ){ out!("got an application") }
    | s!( t )
  }
}"#;

#[test]
fn the_systemf_example_passes_the_check_and_is_then_refused_as_not_yet_checked() {
    passes(EXAMPLE);
    assert!(matches!(
        compiled(EXAMPLE),
        Err(InterpreterError::TypedChannelNotYetChecked { .. })
    ));
}

#[test]
fn the_systemf_example_with_out_of_f_is_rejected_under_rule_4() {
    let variant = EXAMPLE.replace(r#"out!("got an application")"#, "out!(f)");
    assert_ne!(variant, EXAMPLE);
    let (number, channel, theory) = rejected(&variant);
    assert_eq!(
        (number, channel.as_str(), theory.as_str()),
        (4, "out", "SystemF")
    );

    let message = compiled(&variant).unwrap_err().to_string();
    for part in ["rule 4", "`f`", "channel out", "theory SystemF", "3:"] {
        assert!(message.contains(part), "`{part}` is not in: {message}");
    }
}

// ---- rule 1: a term in the payload of a send on an untyped channel ----

#[test]
fn rule_1_accepts_rho_payloads_on_untyped_channels_and_terms_on_typed_ones() {
    passes(r#"new c in { c!(1, [2, "a"], {"k": (3, 4)}, Set(5), *@{6}) }"#);
    passes("new s : T, c in { s!(T:X`a`) | c!(1) }");
}

#[test]
fn rule_1_rejects_a_term_on_an_untyped_channel_at_any_depth() {
    for payload in [
        "T:X`a`",
        "[1, T:X`a`]",
        "(1, T:X`a`)",
        "Set(T:X`a`)",
        r#"{"k": T:X`a`}"#,
        r#"{T:X`a`: "v"}"#,
        "[[(1, {2: [T:X`a`]})]]",
        "*@{T:X`a`}",
        "1, 2, T:X`a`",
        "T:X{ a }",
        "T:X```a```",
    ] {
        let (number, channel, theory) = rejected(&format!("new c in {{ c!({payload}) }}"));
        assert_eq!(
            (number, channel.as_str(), theory.as_str()),
            (1, "c", "T"),
            "{payload}"
        );
    }
    // every other kind of channel is untyped too
    assert_eq!(rule(r#"@"c"!(T:X`a`)"#), 1);
    assert_eq!(rule("new c(`rho:io:stdout`) in { c!(T:X`a`) }"), 1);
    assert_eq!(rule("for(c <- @1) { c!(T:X`a`) }"), 1);
    assert_eq!(rule("new c in { c!!(T:X`a`) }"), 1);
    assert_eq!(rule("new c in { c!?(T:X`a`). }"), 1);
}

// reading 3: a process inside a payload mentions no typed channel, no term
// and no theory-typed variable
#[test]
fn a_process_in_a_payload_mentions_no_term_typed_channel_or_typed_variable() {
    // a term, wherever it stands in the nested process
    assert_eq!(rule("new c, d in { c!(d!(T:X`a`)) }"), 1);
    assert_eq!(rule("new c in { c!(T:X`a` == T:X`a`) }"), 1);
    assert_eq!(
        rule("new c in { c!(match T:X`a` { T:X`${h}` => Nil }) }"),
        1
    );
    assert_eq!(rule("new c in { c!(let t = T:X`a` in { Nil }) }"), 1);
    assert_eq!(rule("new c, d in { c!(for(@T:X`${h}` <- d) { Nil }) }"), 1);
    // a typed channel, even used correctly, and even declared there
    assert_eq!(
        rule("new s : T, c in { c!(for(@T:X`${h}` <- s) { Nil }) }"),
        5
    );
    assert_eq!(rule("new s : T, c in { c!(new d in { d!(*s) }) }"), 5);
    assert_eq!(rule("new c in { c!(new s : T in { Nil }) }"), 5);
    // a theory-typed variable
    assert_eq!(
        rule("new s : T, c in { for(@T:X`${h}` <- s) { c!(new d in { d!(h) }) } }"),
        4
    );
    // continuation and contract bodies are code, not payload
    passes("new s : T, c in { for(@x <- c) { s!(T:X`a`) } | contract c(@y) = { s!(T:X`b`) } }");
    // and a nested process that mentions none of the three is fine
    passes("new s : T, c, d in { c!(for(@x <- d) { d!(x) }) | s!(T:X`a`) }");
}

// ---- rule 2: the arguments of a send on a typed channel ----

#[test]
fn rule_2_accepts_terms_of_the_channels_theory_and_variables_bound_to_them() {
    passes("new s : SystemF in { s!(SystemF:Term`x`) }");
    passes("new s : SystemF in { s!(SystemF:Term`x`, SystemF:Type`A`) }");
    passes("new s : SystemF.Term in { s!(SystemF:Term`x`) }");
    passes("new s : SystemF.Core.Term in { s!(SystemF:Core.Term`x`) }");
    passes("new s : SystemF in { for(@SystemF:Term`${h}` <- s) { s!(h) } }");
    passes("new s : SystemF in { let t = SystemF:Term`x` in { s!(t) } }");
    passes(
        "new s : SystemF in { for(@SystemF:Term`${h}` <- s) { s!(SystemF:Term`lam x. ${h}`) } }",
    );
    passes("new s : SystemF in { s!!(SystemF:Term`x`) }");
}

#[test]
fn rule_2_rejects_a_payload_that_is_not_a_term_of_the_channels_theory() {
    for (argument, name) in [
        ("1", "a literal"),
        (r#""SystemF:Term`x`""#, "a string that looks like a term"),
        ("[SystemF:Term`x`]", "a list of terms"),
        ("(SystemF:Term`x`, SystemF:Term`y`)", "a tuple of terms"),
        ("Nil", "Nil"),
        ("SystemF:Term`x`, 1", "a term and then a literal"),
        ("lambda:Term`x`", "a term of another theory"),
        ("systemf:Term`x`", "a selector that differs in case"),
        ("new d in { Nil }", "a process"),
    ] {
        let (number, channel, theory) =
            rejected(&format!("new s : SystemF in {{ s!({argument}) }}"));
        assert_eq!(
            (number, channel.as_str(), theory.as_str()),
            (2, "s", "SystemF"),
            "{name}"
        );
    }
    // `SystemF.Term` on the channel restricts the term's type as well
    let (number, channel, theory) = rejected("new s : SystemF.Term in { s!(SystemF:Type`A`) }");
    assert_eq!(
        (number, channel.as_str(), theory.as_str()),
        (2, "s", "SystemF.Term")
    );
    // a variable bound to a term of another theory
    assert_eq!(
        rule("new s : SystemF, q : Other in { for(@Other:Term`${h}` <- q) { s!(h) } }"),
        2
    );
}

// reading 2: a hole variable has the theory of its term and no known type
#[test]
fn a_hole_variable_satisfies_a_channel_of_its_theory_at_any_type() {
    // bound in a `Term` pattern, sent where `Type` is required: let through
    // for now; the type within the theory waits for term text to be parsed
    passes(
        "new s : SystemF.Term, u : SystemF.Type in { for(@SystemF:Term`${h}` <- s) { u!(h) | s!(h) } }",
    );
    passes("new s : SystemF, u : SystemF.Type in { for(@SystemF:Term`${h}` <- s) { u!(h) } }");
    // a let-bound variable is the term itself, so its type is known
    passes("new u : SystemF.Type in { let t = SystemF:Type`A` in { u!(t) } }");
    assert_eq!(
        rule("new u : SystemF.Type in { let t = SystemF:Term`x` in { u!(t) } }"),
        2
    );
    // but never a channel of another theory
    assert_eq!(
        rule("new s : SystemF, q : Other in { for(@SystemF:Term`${h}` <- s) { q!(h) } }"),
        2
    );
}

// ---- rule 3: receive patterns ----

#[test]
fn rule_3_accepts_term_patterns_on_typed_channels_and_rho_patterns_on_untyped_ones() {
    passes("new s : SystemF in { for(@SystemF:Term`${a} ${b}` <- s) { Nil } }");
    passes("new s : SystemF in { for(@SystemF:Term`x` <- s) { Nil } }");
    passes("new s : SystemF.Term in { for(@SystemF:Term`${a}` <- s) { Nil } }");
    passes("new s : SystemF in { for(@SystemF:Term`${a}`, @SystemF:Type`${b}` <- s) { Nil } }");
    passes("new s : SystemF in { for(@SystemF:Term`${a}` <= s) { Nil } }");
    passes("new s : SystemF in { for(@SystemF:Term`${a}` <<- s) { Nil } }");
    passes("new s : SystemF in { contract s(@SystemF:Term`${a}`) = { Nil } }");
    passes("new c in { for(@[x, {\"k\": y}], z <- c) { Nil } }");
}

// reading 4: only term patterns on a typed channel
#[test]
fn rule_3_rejects_a_pattern_on_a_typed_channel_that_is_not_a_term_pattern() {
    for (pattern, name) in [
        ("x", "a bare name variable"),
        ("_", "a wildcard"),
        ("@x", "a bare process variable"),
        ("@_", "a quoted wildcard"),
        ("@[SystemF:Term`${a}`]", "a list of term patterns"),
        ("@1", "a literal"),
        ("@lambda:Term`${a}`", "a term pattern of another theory"),
        (
            "@SystemF:Term`${a}`, x",
            "a term pattern and then a bare variable",
        ),
    ] {
        let (number, channel, theory) = rejected(&format!(
            "new s : SystemF in {{ for({pattern} <- s) {{ Nil }} }}"
        ));
        assert_eq!(
            (number, channel.as_str(), theory.as_str()),
            (3, "s", "SystemF"),
            "{name}"
        );
    }
    assert_eq!(
        rule("new s : SystemF.Term in { for(@SystemF:Type`${a}` <- s) { Nil } }"),
        3
    );
}

#[test]
fn rule_3_rejects_a_term_pattern_on_an_untyped_channel() {
    let (number, channel, theory) = rejected("new c in { for(@SystemF:Term`${a}` <- c) { Nil } }");
    assert_eq!(
        (number, channel.as_str(), theory.as_str()),
        (3, "c", "SystemF")
    );
    assert_eq!(
        rule("new c in { for(@[1, SystemF:Term`${a}`] <- c) { Nil } }"),
        3
    );
    assert_eq!(rule(r#"for(@SystemF:Term`${a}` <- @"c") { Nil }"#), 3);
}

// reading 5: every receive form, each bind of a join by its own channel
#[test]
fn rule_3_holds_for_every_receive_form() {
    for receive in [
        "for(x <= s) { Nil }",
        "for(x <<- s) { Nil }",
        "contract s(x) = { Nil }",
        "for(@SystemF:Term`${a}` <- s & x <- s) { Nil }",
        "for(@SystemF:Term`${a}` <- s; x <- s) { Nil }",
        "new c in { for(@y <- c & x <- s) { Nil } }",
    ] {
        assert_eq!(
            rule(&format!("new s : SystemF in {{ {receive} }}")),
            3,
            "{receive}"
        );
    }
    for receive in [
        "for(@SystemF:Term`${a}` <= c) { Nil }",
        "for(@SystemF:Term`${a}` <<- c) { Nil }",
        "contract c(@SystemF:Term`${a}`) = { Nil }",
        "for(@SystemF:Term`${a}` <- s & @SystemF:Term`${b}` <- c) { Nil }",
    ] {
        assert_eq!(
            rule(&format!("new s : SystemF, c in {{ {receive} }}")),
            3,
            "{receive}"
        );
    }
    // a join with one typed and one untyped channel, each with its own kind
    passes("new s : SystemF, c in { for(@SystemF:Term`${a}` <- s & @x <- c) { c!(x) | s!(a) } }");
}

// ---- rule 4: theory-typed variables against rho variables ----

#[test]
fn rule_4_accepts_each_kind_of_variable_in_its_own_place() {
    passes("new s : T, c in { for(@T:X`${h}` <- s & @x <- c) { s!(h) | c!(x) | c!([x, 1]) } }");
}

#[test]
fn rule_4_rejects_a_theory_typed_variable_where_a_rho_term_is_required() {
    for (body, name) in [
        ("c!(h)", "sent on an untyped channel"),
        ("c!([1, h])", "inside a list in a payload"),
        ("h", "standing as a process"),
        ("*h", "evaluated as a name"),
        ("h!(1)", "used as a channel"),
        ("for(x <- h) { Nil }", "received from"),
        ("c!(h + 1)", "in arithmetic"),
        ("if (h) { Nil }", "as a condition"),
        ("match 1 { =h => Nil }", "in a pattern, by reference"),
        ("h.length()", "as a method receiver"),
        ("{% Nil %}[h]", "as a seal"),
    ] {
        let source = format!("new s : T, c in {{ for(@T:X`${{h}}` <- s) {{ {body} }} }}");
        let (number, _, theory) = rejected(&source);
        assert_eq!((number, theory.as_str()), (4, "T"), "{name}");
    }
}

#[test]
fn rule_4_rejects_a_rho_variable_where_a_term_is_required() {
    // sent on a typed channel
    let (number, channel, theory) = rejected("new s : T, c in { for(@x <- c) { s!(x) } }");
    assert_eq!((number, channel.as_str(), theory.as_str()), (4, "s", "T"));
    assert_eq!(rule("new s : T, c in { for(x <- c) { s!(*x) } }"), 2);
    // A rho variable in a hole is no longer refused here (G-2-rule-4): the
    // sort check does not know the hole's sort. The theory check refuses it
    // unless the hole stands at a ground sort; see f1r3lang_rule_4_ground.
    passes("new s : T, c in { for(@x <- c) { s!(T:X`f ${x}`) } }");
    passes("new s : T in { s!(T:X`f ${nobody}`) }");
    // a variable of another theory in a hole
    assert_eq!(
        rule("new s : T, q : U in { for(@U:X`${h}` <- q) { s!(T:X`f ${h}`) } }"),
        4
    );
    // in a pattern a hole binds afresh, whatever is in scope
    passes("new s : T, c in { for(@x <- c) { for(@T:X`${x}` <- s) { s!(x) } } }");
}

// reading 6: where a term may stand
#[test]
fn a_term_may_be_sent_compared_matched_and_let_bound() {
    // an operand of == or != against a term or variable of the same theory
    passes("T:X`a` == T:X`b`");
    passes("T:X`a` != T:Y`b`");
    passes("new s : T in { for(@T:X`${h}` <- s where h == T:X`a`) { Nil } }");
    passes("new s : T in { for(@T:X`${h} ${k}` <- s) { if (h != k) { s!(h) } } }");
    // the target of a match with term patterns
    passes("match T:X`a b` { T:X`${f} ${x}` => Nil }");
    passes("new s : T in { for(@T:X`${h}` <- s) { match h { T:X`${f} ${x}` => s!(f) | s!(x) } } }");
    // the right-hand side of a let; the bound variable is theory-typed
    passes("let t = T:X`a` in { Nil }");
    passes("new s : T in { let t = T:X`a` in { let u = t in { s!(u) | s!(t) } } }");
    passes("new s : T in { let t = T:X`a` in { match t { T:X`${h}` => s!(h) } } }");
    passes("new s : T in { let t = T:X`a`; u = T:X`b` in { if (t == u) { s!(t) } } }");
}

#[test]
fn a_term_is_rejected_anywhere_else() {
    for (source, name) in [
        ("T:X`a`", "standing alone"),
        ("new c in { c!(1) | T:X`a` }", "in parallel"),
        ("T:X`a` == 1", "compared with a rho term"),
        ("1 != T:X`a`", "a rho term compared with it"),
        ("T:X`a` == U:X`a`", "compared with a term of another theory"),
        ("T:X`a` + T:X`b`", "added"),
        ("not T:X`a`", "negated"),
        ("if (T:X`a`) { Nil }", "as a condition"),
        ("new c in { @T:X`a`!(1) }", "as a channel"),
        (
            "new c in { for(x <- @T:X`a`) { Nil } }",
            "as the source of a receive",
        ),
        ("T:X`a`.length()", "as a method receiver"),
        ("[T:X`a`].length()", "in a collection in code"),
        ("let t = [T:X`a`] in { Nil }", "let-bound inside a list"),
        ("bundle+{ T:X`a` }", "bundled"),
        (
            "new c in { for(@x <- c where T:X`a`) { Nil } }",
            "as a guard",
        ),
    ] {
        let (number, _, theory) = rejected(source);
        assert_eq!((number, theory.as_str()), (4, "T"), "{name}");
    }
    // a let-bound variable is theory-typed and is refused where rho is wanted
    let (number, channel, _) = rejected("new c in { let t = T:X`a` in { c!(t) } }");
    assert_eq!((number, channel.as_str()), (4, "c"));
    // a match on a term needs term patterns of its theory; one on a rho term
    // takes none
    assert_eq!(rule("match T:X`a` { x => Nil }"), 3);
    assert_eq!(rule("match T:X`a` { _ => Nil }"), 3);
    assert_eq!(rule("match T:X`a` { U:X`${h}` => Nil }"), 3);
    assert_eq!(rule("match 1 { T:X`${h}` => Nil }"), 3);
    assert_eq!(
        rule("new c in { for(@x <- c) { match x { T:X`${h}` => Nil } } }"),
        3
    );
}

// ---- rule 5: the name of a typed channel ----

#[test]
fn rule_5_accepts_sending_on_and_receiving_from_a_typed_channel() {
    passes("new s : T in { s!(T:X`a`) | for(@T:X`${h}` <- s) { s!(h) } | contract s(@T:X`b`) = { Nil } }");
    passes("new s : T, c in { c!(*c) | for(@{=*c} <- c) { Nil } }");
}

#[test]
fn rule_5_rejects_the_name_of_a_typed_channel_sent_or_used_in_a_pattern() {
    for (body, name) in [
        ("c!(*s)", "sent on an untyped channel"),
        ("c!([1, *s])", "sent inside a list"),
        ("s!(*s)", "sent on itself"),
        ("u!(*s)", "sent on another typed channel"),
        ("for(@{=*s} <- c) { Nil }", "in a pattern, by reference"),
        ("match 1 { =*s => Nil }", "in a match pattern"),
        ("for(@{*s} <- c) { Nil }", "in a pattern, evaluated"),
        ("*s", "evaluated"),
        ("bundle+{*s}", "bundled"),
        ("{% Nil %}[s]", "as a seal"),
        ("c!(s!(T:X`a`))", "used inside a payload"),
        ("let x = *s in { Nil }", "let-bound"),
        ("s!(T:X`a ${s}`)", "in a hole"),
    ] {
        let (number, channel, theory) = rejected(&format!("new s : T, u : T, c in {{ {body} }}"));
        assert_eq!(
            (number, channel.as_str(), theory.as_str()),
            (5, "s", "T"),
            "{name}"
        );
    }
}

// ---- readings 9, 10 and 11 ----

#[test]
fn channels_the_program_does_not_declare_are_untyped() {
    passes(r#"@"free"!(1) | for(@x <- @"free") { Nil }"#);
    passes("new out(`rho:io:stdout`) in { out!(1) }");
    // a free variable is refused by the normalizer afterwards, but the sort
    // check sees it first and treats it as an untyped channel
    assert_eq!(rule("free!(T:X`a`)"), 1);
    assert_eq!(rule("for(@T:X`${h}` <- free) { Nil }"), 3);
}

#[test]
fn the_first_violation_in_source_order_is_the_one_reported() {
    let source = "new s : T, c in {\n  c!(T:X`a`) |\n  s!(1) |\n  c!(*s)\n}";
    assert_eq!(rule(source), 1);
    assert!(compiled(source).unwrap_err().to_string().contains("2:"));
    assert_eq!(rule("new s : T, c in { s!(1) | c!(T:X`a`) | c!(*s) }"), 2);
    assert_eq!(rule("new s : T, c in { c!(*s) | s!(1) | c!(T:X`a`) }"), 5);
}

#[test]
fn an_inner_declaration_hides_an_outer_one() {
    // inner untyped hides outer typed
    passes("new s : T in { new s in { s!(1) | for(x <- s) { Nil } } | s!(T:X`a`) }");
    assert_eq!(rule("new s : T in { new s in { s!(T:X`a`) } }"), 1);
    // inner typed hides outer untyped, and outer typed at another theory
    passes("new s in { new s : T in { s!(T:X`a`) } | s!(1) }");
    assert_eq!(rule("new s : T in { new s : U in { s!(T:X`a`) } }"), 2);
    // a pattern variable hides a typed channel, and a hole hides a rho one
    passes("new s : T, c in { for(s <- c) { s!(1) } }");
    assert_eq!(
        rule("new s : T, c in { for(@T:X`${c}` <- s) { c!(1) } }"),
        4
    );
    // and the scope ends where the binder's does
    assert_eq!(
        rule("new s : T, c in { for(@T:X`${h}` <- s) { Nil } | for(@h <- c) { s!(h) } }"),
        4
    );
}

// ---- programs with no typed channel and no term are untouched ----

#[test]
fn a_program_with_no_typed_channel_and_no_term_compiles_as_before() {
    for source in [
        r#"new a, b in { a!(1, [2, 3], {"k": 4}) | for(@x <- a; @y <- b) { match x { 1 => b!(y) _ => Nil } } }"#,
        "new s in { contract s(@x, ret) = { ret!(x + 1) } | new r in { s!(1, *r) | for(@v <- r where v > 0) { Nil } } }",
        r#"new x in { let y = 1 in { x!(y) } | for(z <<- x) { *z } | for(@w <= x) { Nil } }"#,
        r#"new t in { for(@x <- @"c"){ {% @"o"!(x) %}[t] } | t :: t :: () }"#,
        r#"new c in { for(@{x /\ Int}, @[h ...t] <- c) { c!(x, h, t) } }"#,
    ] {
        assert!(Compiler::source_to_adt(source).is_ok(), "`{source}`");
    }
}

// ---- two further refusals ----

#[test]
fn a_typed_channel_may_not_also_be_bound_to_a_uri() {
    let (number, channel, theory) = rejected("new out : SystemF(`rho:io:stdout`) in { Nil }");
    assert_eq!(
        (number, channel.as_str(), theory.as_str()),
        (6, "out", "SystemF")
    );
    assert_eq!(
        rule("new c, s : SystemF.Term(`rho:registry:lookup`) in { s!(SystemF:Term`x`) }"),
        6
    );
    // either alone is fine
    passes("new out(`rho:io:stdout`), s : SystemF in { out!(1) | s!(SystemF:Term`x`) }");
}

#[test]
fn a_hole_is_a_single_identifier() {
    // in a pattern, where the hole binds, and in a term in use
    for hole in [
        "f x", "", " ", "1", "f.g", "*f", "_", "f, g", "@f", "f + 1", "\"f\"",
    ] {
        let pattern = format!("new s : T in {{ for(@T:X`a ${{{hole}}}` <- s) {{ Nil }} }}");
        let (number, _, theory) = rejected(&pattern);
        assert_eq!((number, theory.as_str()), (7, "T"), "pattern hole `{hole}`");

        let in_use = format!("new s : T in {{ s!(T:X`a ${{{hole}}}`) }}");
        let (number, _, theory) = rejected(&in_use);
        assert_eq!((number, theory.as_str()), (7, "T"), "hole in use `{hole}`");
    }
    let message = compiled("new s : T in { for(@T:X`a ${f x}` <- s) { Nil } }")
        .unwrap_err()
        .to_string();
    assert!(
        message.contains("${f x}") && message.contains("1:"),
        "{message}"
    );
    // identifiers of every shape the language allows, with or without
    // spaces around them
    for hole in ["f", "arg1", "x_y", "f'", "_x", " f ", "Fn"] {
        passes(&format!(
            "new s : T in {{ for(@T:X`a ${{{hole}}}` <- s) {{ s!(T:X`b ${{{hole}}}`) }} }}"
        ));
    }
}

// ---- size ----

#[test]
fn a_wide_or_deep_typed_program_is_checked_without_exhausting_the_stack() {
    let on_a_worker_stack = |source: String| {
        std::thread::Builder::new()
            .stack_size(2 * 1024 * 1024)
            .spawn(move || Compiler::source_to_adt(&source))
            .unwrap()
            .join()
            .expect("the check ran to an answer")
    };
    // 50,000 sends in parallel, the last one ill-sorted
    let wide = (0..50_000)
        .map(|_| "s!(T:X`a`)")
        .collect::<Vec<_>>()
        .join(" | ");
    assert!(matches!(
        on_a_worker_stack(format!("new s : T, c in {{ {wide} | c!(T:X`a`) }}")),
        Err(InterpreterError::SortError { rule: 1, .. })
    ));
    // a violation 1,000 lists down is still found
    let deep = format!("{}T:X`a`{}", "[".repeat(1_000), "]".repeat(1_000));
    assert!(matches!(
        on_a_worker_stack(format!("new c in {{ c!({deep}) }}")),
        Err(InterpreterError::SortError { rule: 1, .. })
    ));
    // far deeper than anything the normalizer accepts: its nesting error
    let deeper = format!("{}T:X`a`{}", "[".repeat(20_000), "]".repeat(20_000));
    assert!(matches!(
        on_a_worker_stack(format!("new c in {{ c!({deeper}) }}")),
        Err(InterpreterError::NestingLimitExceeded { .. })
    ));
}

/// The check's depth bound (16 x the nesting limit) returns the normalizer's
/// nesting error. Before the "not yet checked" refusals are lifted (T-3d)
/// that bound must refuse only what the normalizer refuses anyway. For each
/// way a program can nest, this builds a program with no typed channel and
/// no term (so the check does not walk it) nested exactly as deep as the
/// bound, and shows the normalizer alone refuses it for nesting.
#[test]
fn the_depth_bound_refuses_only_what_the_normalizer_refuses() {
    const BOUND: usize = 16 * 128;
    let nested = |open: &str, core: &str, close: &str| {
        format!("{}{core}{}", open.repeat(BOUND), close.repeat(BOUND))
    };
    let shapes = [
        (
            "lists in a payload",
            format!("@0!({})", nested("[", "0", "]")),
        ),
        ("tuples", format!("@0!({})", nested("(0, ", "0", ")"))),
        ("eval of quote", format!("@0!({})", nested("*@{", "0", "}"))),
        ("sends in payloads", nested("@0!(", "0", ")")),
        ("receives", nested("for(_ <- @0) { ", "Nil", " }")),
        ("news", nested("new x in { ", "Nil", " }")),
        ("conditionals", nested("if (true) { ", "Nil", " }")),
        ("matches", nested("match 0 { _ => { ", "Nil", " } }")),
        ("lets", nested("let x = 0 in { ", "Nil", " }")),
        ("bundles", nested("bundle+{ ", "Nil", " }")),
        ("contracts", nested("contract @0(_) = { ", "Nil", " }")),
        ("negations", format!("@0!({}true)", "not ".repeat(BOUND))),
        ("sums", format!("@0!({}0)", "0 + ".repeat(BOUND))),
        (
            "method calls",
            format!("@0!([]{})", ".length()".repeat(BOUND)),
        ),
        (
            "signed terms",
            format!("new t in {{ {} }}", nested("{% ", "Nil", " %}[t]")),
        ),
    ];
    for (name, source) in shapes {
        let result = std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(move || Compiler::source_to_adt(&source))
            .unwrap()
            .join()
            .unwrap_or_else(|_| panic!("{name}: the compiler did not return"));
        assert!(
            matches!(result, Err(InterpreterError::NestingLimitExceeded { .. })),
            "{name}: nested {BOUND} deep without a term, the normalizer answered {:?}",
            result.map(|_| "a compiled term")
        );
    }
}

#[test]
fn a_where_condition_is_left_to_its_own_check() {
    passes("new s : T in { for(@T:X`${c}` <- s where c matches (<||> true)) { Nil } }");
    passes(
        "new s : T in { for(@T:X`${c}` <- s where c matches (<|T:Y`k ${[]}`|> T:Y`${c} k`)) { Nil } }",
    );
    passes("new s : T in { for(@T:X`${c}` <- s where c matches <||> true and 1 == 1) { Nil } }");
    assert_eq!(
        rule("new c in { for(@x <- c where x matches T:X`a`) { Nil } }"),
        4
    );
    assert_eq!(
        rule("new s : T in { for(@T:X`${c}` <- s where c matches (<||> true)) { @1!(c) } }"),
        4
    );
}

#[test]
fn a_modality_and_implies_stand_only_in_a_where_condition() {
    for (source, word) in [
        ("@1!(<||> true)", "modality"),
        ("new c in { for(@x <- c where <||> true) { Nil } }", "<|"),
        ("@1!(true implies false)", "implies"),
    ] {
        let message = Compiler::source_to_adt(source).unwrap_err().to_string();
        assert!(
            message.contains(word) || message.contains("where-condition"),
            "{source}: {message}"
        );
    }
}

// ---- rule 8 (G-1): nothing of a theory inside a seal ----

#[test]
fn a_seal_holds_nothing_of_a_theory() {
    // a hashed seal names its wallet by the whole of its process, so a term
    // or a typed channel in it, however well sorted, would make the wallet
    // depend on the term
    for (source, name) in [
        (
            "new s : T in { {% Nil %}[# { s!(T:X`a`) }] }",
            "a send of a term in a hashed seal",
        ),
        (
            "new s : T in { {% Nil %}[# { for(@T:X`${h}` <- s) { Nil } }] }",
            "a typed receive in a hashed seal",
        ),
        (
            "{% Nil %}[# { T:X`a` == T:X`b` }]",
            "a comparison of terms in a hashed seal",
        ),
        (
            "{% Nil %}[# { let t = T:X`a` in { Nil } }]",
            "a let-bound term in a hashed seal",
        ),
        (
            "{% Nil %}[# { new s : T in { Nil } }]",
            "a typed channel declared in a hashed seal",
        ),
        (
            "new s : T, k in { {% Nil %}[k (*) # { s!(T:X`a`) }] }",
            "inside a compound seal",
        ),
        (
            "new s : T, c in { for({% @x <- c %}[# { s!(T:X`a`) }]) { Nil } }",
            "the seal of a bind",
        ),
        (
            "new s : T, c in { for(@x <- c where {% x == 1 %}[# { s!(T:X`a`) }]) { Nil } }",
            "the seal of a guard",
        ),
        (
            "new s : T in { # { s!(T:X`a`) } :: () }",
            "a layer of a stack",
        ),
        // the self-sealed envelope: neither the hash nor what it seals
        (
            "new s : T in { {% s!(T:X`a`) %}[# { s!(T:X`a`) }] }",
            "a self-sealed process that holds a term",
        ),
        // a hash runs only when it is the hash of the body, so a body with a
        // term under a hash without one could name its wallet only by the
        // stored form of the term
        (
            "{% let t = T:X`a` in { Nil } %}[# { let t = 1 in { Nil } }]",
            "a term under a hash seal that holds none",
        ),
        (
            "new s : T in { {% for(@x <- @1) { s!(T:X`a`) } %}[# { 1 }] }",
            "a typed channel used under a hash seal",
        ),
        (
            "new k in { {% new s : T in { Nil } %}[k (*) # { 1 }] }",
            "a typed channel declared under a compound seal with a hash",
        ),
    ] {
        let (number, _, theory) = rejected(source);
        assert_eq!((number, theory.as_str()), (8, "T"), "{name}");
    }
    let message = compiled("new s : T in { {% Nil %}[# { s!(T:X`a`) }] }")
        .unwrap_err()
        .to_string();
    assert!(message.contains("inside a seal"), "{message}");

    // the cases the earlier rules already refuse keep their rules
    assert_eq!(rule("new s : T in { {% Nil %}[s] }"), 5);
    assert_eq!(
        rule("new s : T in { for(@T:X`${h}` <- s) { {% Nil %}[h] } }"),
        4
    );

    // terms under a seal are fine: it is the seal itself that holds none
    passes("new s : T, k in { {% s!(T:X`a`) | for(@T:X`${h}` <- s) { s!(h) } %}[k] }");
    passes("new s : T, k in { {% Nil %}[# { Nil }] | {% s!(T:X`a`) %}[k] }");
    passes("new s : T, c, k in { for(@x <- c where {% x == 1 %}[k]) { s!(T:X`a`) } }");
    // and a seal with no theory in it is as before
    passes("new k in { {% Nil %}[# { for(@x <- @1) { @2!(x) } }] | k :: k :: () }");
}

#[test]
fn a_hole_may_be_written_with_its_sort() {
    passes("new s : T in { for(@T:X`f ${a:Y}` <- s) { s!(a) } }");
    passes("new s : T in { for(@T:X`${ a : Y }` <- s) { s!(T:X`g ${a:Y}`) } }");
    assert_eq!(rule("new s : T in { for(@T:X`${a:}` <- s) { Nil } }"), 7);
    assert_eq!(rule("new s : T in { for(@T:X`${a:1}` <- s) { Nil } }"), 7);
    assert_eq!(rule("new s : T in { for(@T:X`${a:Y:Z}` <- s) { Nil } }"), 7);
    assert_eq!(rule("new s : T in { for(@T:X`${:Y}` <- s) { Nil } }"), 7);
}

#[test]
fn a_where_condition_under_a_membrane_is_left_to_its_own_check_and_its_seal_is_not() {
    passes("new s : T, t in { for(@T:X`${c}` <- s where {% c matches (<||> true) %}[t]) { Nil } }");
    assert_eq!(
        rule("new s : T in { for(@T:X`${c}` <- s where {% c matches (<||> true) %}[s]) { Nil } }"),
        5
    );
    assert_eq!(
        rule("new s : T in { for(@T:X`${c}` <- s where {% c matches (<||> true) %}[c]) { Nil } }"),
        4
    );
    assert_eq!(
        rule(
            "new s : T in { for(@T:X`${c}` <- s where {% c matches (<||> true) %}[# { s!(T:X`a`) }]) { Nil } }"
        ),
        8
    );
}

#[test]
fn a_hash_seal_on_a_where_condition_is_refused() {
    for seal in ["# { Nil }", "# { 1 }", "t (*) # { Nil }", "# { Nil } (*) t"] {
        let source = format!(
            "new s : T, t in {{ for(@T:X`${{c}}` <- s where {{% c matches (<||> true) %}}[{seal}]) {{ Nil }} }}"
        );
        let (number, _, theory) = rejected(&source);
        assert_eq!((number, theory.as_str()), (8, "T"), "{seal}");
        let message = compiled(&source).unwrap_err().to_string();
        assert!(message.contains("sealed by a hash"), "{message}");
    }
    let modal = "new s : T in { for(@T:X`${c}` <- s where {% c matches (<|T:Y`k ${[]}`|> T:Y`a`) %}[# { Nil }]) { Nil } }";
    assert_eq!(rule(modal), 8);
    passes("new s : T, t in { for(@T:X`${c}` <- s where {% c matches (<||> true) %}[t]) { Nil } }");
    passes("new c, t in { for(@x <- c where {% x == 1 %}[# { Nil }]) { Nil } }");
}

#[test]
fn a_membrane_that_is_one_operand_of_a_connective_is_not_looked_through() {
    assert_eq!(
        rule(
            "new s : T, t in { for(@T:X`${c}` <- s where {% c matches (<||> true) %}[t] and true) { Nil } }"
        ),
        4
    );
}

#[test]
fn a_binder_inside_a_pattern_does_not_hide_a_typed_channel_in_the_continuation() {
    let probe = "new s : Monoid, c in {\n  c!(for(x <- @Nil){ Nil }) |\n  for(@{for(s <- @Nil){ Nil }} <- c) { s!(42) } |\n  for(@Monoid:Elem`${a}` <- s) { @\"bound\"!(true) } }";
    let (number, channel, theory) = rejected(probe);
    assert_eq!(
        (number, channel.as_str(), theory.as_str()),
        (2, "s", "Monoid")
    );
    assert!(compiled(probe).unwrap_err().to_string().contains("3:"));
    assert_eq!(rule(&probe.replace("for(s <- @Nil)", "for(z <- @Nil)")), 2);
    passes("new u, c in { for(@{for(u <- @Nil){ Nil }} <- c) { u!(42) } }");
    passes("new s : T, c in { for(@{for(u <- @Nil){ u!(1) }} <- c) { s!(T:X`a`) } }");
}

#[test]
fn every_binder_inside_a_pattern_is_local_to_the_pattern() {
    for (pattern, name) in [
        ("new s in { s!(1) }", "new"),
        (
            "new s, t in { for(x <- s) { t!(*x) } }",
            "new with two names",
        ),
        ("for(s <- @Nil) { Nil }", "for"),
        ("for(@s <- @Nil) { Nil }", "for with a quoted pattern"),
        ("for(@[s, ...r] <- @Nil) { Nil }", "for with a list pattern"),
        (
            "for(x <- @Nil; s <- x) { Nil }",
            "for with a second receipt",
        ),
        ("for(x <- @Nil & s <- @1) { Nil }", "for with a join"),
        ("for(s <= @Nil) { Nil }", "repeated for"),
        ("for(s <<- @Nil) { Nil }", "peek"),
        ("contract q(s) = { Nil }", "contract"),
        ("match Nil { s => Nil }", "match"),
        ("match Nil { [s] => Nil  _ => Nil }", "match with two cases"),
        ("let s = Nil in { Nil }", "let"),
        ("let x = Nil; s = x in { Nil }", "sequential let"),
        ("let x = Nil & s = Nil in { Nil }", "concurrent let"),
    ] {
        let source = format!("new s : T, c in {{ for(@{{{pattern}}} <- c) {{ s!(42) }} }}");
        let (number, channel, theory) = rejected(&source);
        assert_eq!(
            (number, channel.as_str(), theory.as_str()),
            (2, "s", "T"),
            "{name}"
        );
        passes(&format!(
            "new s : T, c in {{ for(@{{{pattern}}} <- c) {{ s!(T:X`a`) }} }}"
        ));
        passes(&format!(
            "new s, c in {{ for(@{{{pattern}}} <- c) {{ s!(42) }} }}"
        ));
    }
}

#[test]
fn a_pattern_in_every_binding_form_keeps_its_inner_binders_to_itself() {
    let inner = "for(s <- @Nil) { Nil }";
    for (form, name) in [
        (format!("for(@{{{inner}}} <- c) {{ s!(42) }}"), "for"),
        (
            format!("for(@{{{inner}}} <= c) {{ s!(42) }}"),
            "repeated for",
        ),
        (format!("for(@{{{inner}}} <<- c) {{ s!(42) }}"), "peek"),
        (
            format!("for(x <- c; @{{{inner}}} <- c) {{ s!(42) }}"),
            "second receipt",
        ),
        (
            format!("contract c(@{{{inner}}}) = {{ s!(42) }}"),
            "contract",
        ),
        (format!("match Nil {{ {{{inner}}} => s!(42) }}"), "match"),
        (
            format!("for(@{{for(@{{{inner}}} <- @Nil) {{ Nil }}}} <- c) {{ s!(42) }}"),
            "a pattern inside a pattern",
        ),
    ] {
        let (number, channel, theory) = rejected(&format!("new s : T, c in {{ {form} }}"));
        assert_eq!(
            (number, channel.as_str(), theory.as_str()),
            (2, "s", "T"),
            "{name}"
        );
    }
}

#[test]
fn a_binder_inside_a_pattern_does_not_hide_a_theory_typed_variable() {
    assert_eq!(
        rule("new s : T, c in { for(@T:X`${h}` <- s) { for(@{for(h <- @Nil){ Nil }} <- c) { c!(h) } } }"),
        4
    );
    assert_eq!(
        rule("new s : T, c in { let t = T:X`a` in { for(@{new t in { Nil }} <- c) { c!(t) } } }"),
        4
    );
    passes(
        "new s : T, c in { for(@T:X`${h}` <- s) { for(@{for(h <- @Nil){ Nil }} <- c) { s!(h) } } }",
    );
}

#[test]
fn a_free_variable_of_a_pattern_still_hides_an_outer_name() {
    passes("new s : T, c in { for(@{s!(1)} <- c) { s!(42) } }");
    passes("new s : T, c in { for(@{new q in { q!(1) | s!(2) }} <- c) { s!(42) } }");
    assert_eq!(
        rule("new s : T, c in { for(@{new q in { q!(*s) }} <- c) { s!(42) } }"),
        5
    );
    passes("new s : T, c in { for(@{for(x <- s) { Nil }} <- c) { s!(42) } }");
    assert_eq!(
        rule("new s : T, c in { for(@{for(@{s!(1)} <- @Nil) { Nil }} <- c) { s!(42) } }"),
        2
    );
    passes("new s : T, c in { for(@{for(x <- @Nil) { x!(1) } | s} <- c) { s!(42) } }");
}

#[test]
fn a_variable_bound_to_a_process_that_mentions_a_typed_channel_does_not_leave() {
    for (binding, name) in [
        ("match {s!(T:X`a`)} { p => BODY }", "match"),
        (
            "match [1, {for(@T:X`${h}` <- s) { Nil }}] { [_, p] => BODY }",
            "match, part of a list",
        ),
        ("let p = { s!(T:X`a`) } in { BODY }", "let"),
        (
            "let x = 1; p = { s!(T:X`a`) } in { BODY }",
            "sequential let",
        ),
        (
            "match {s!(T:X`a`)} { q => match q { p => BODY } }",
            "bound again from a variable",
        ),
        (
            "match T:X`a` { T:X`${t}` => match [1] { [_] => match {s!(t)} { p => BODY } } }",
            "a term variable",
        ),
    ] {
        for (body, what) in [
            ("c!(p)", "sent"),
            ("c!(*p)", "sent as a name's process"),
            ("c!([1, p])", "sent inside a list"),
            ("c!(for(x <- c) { p })", "sent inside a process"),
            ("@p!(1)", "nothing: a send on it"),
        ] {
            let source = format!("new s : T, c in {{ {} }}", binding.replace("BODY", body));
            if what.starts_with("nothing") {
                passes(&source);
                continue;
            }
            let (number, channel, _) = rejected(&source);
            assert_eq!(
                (number, channel.as_str()),
                (5, "c"),
                "{name}, {what}: {source}"
            );
        }
        let in_a_hole = format!(
            "new s : T, c in {{ {} }}",
            binding.replace("BODY", "s!(T:X`f ${p}`)")
        );
        assert_eq!(rule(&in_a_hole), 5, "{name}, in a hole");
        passes(&format!(
            "new s : T, c in {{ {} }}",
            binding.replace("BODY", "p | *p")
        ));
    }
    passes("new s : T, c in { match {c!(1)} { p => c!(p) } }");
    passes("new s : T, c in { let p = { c!(1) } in { c!(p) | s!(T:X`a`) } }");
    passes("new s : T, c in { for(p <- c) { c!(*p) | s!(T:X`f ${p}`) } }");
}

#[test]
fn a_bare_ground_value_as_the_whole_term_is_refused_by_name() {
    for sort in rholang::rust::interpreter::compiler::sort_check::GROUND_SORTS {
        for (source, number) in [
            (format!("new s : T in {{ s!(T:{sort}`true`) }}"), 2),
            (
                format!("new s : T in {{ for(@T:X`f(${{b}})` <- s) {{ s!(T:{sort}`${{b}}`) }} }}"),
                2,
            ),
            (
                format!("new s : T in {{ for(@T:{sort}`${{b}}` <- s) {{ Nil }} }}"),
                4,
            ),
            (
                format!("new s : T in {{ match T:X`a` {{ T:{sort}`${{b}}` => Nil }} }}"),
                4,
            ),
        ] {
            let (rule, problem) = match compiled(&source) {
                Err(InterpreterError::SortError { rule, problem, .. }) => (rule, problem),
                other => panic!("`{source}` should be rejected by the sort check, got {other:?}"),
            };
            assert_eq!(rule, number, "{source}: {problem}");
            assert_eq!(
                problem,
                format!(
                    "T:{sort} names the ground sort {sort}; the top of a term on a typed \
                     channel must be a constructor of T"
                ),
                "{source}"
            );
        }
    }
    passes("new s : T in { for(@T:X`${x}` <- s) { s!(T:X`${x}`) } }");
    passes("new s : T in { s!(T:Flag`yes`) }");
}

#[test]
fn a_variable_bound_by_a_pattern_hole_written_at_a_ground_sort_is_a_rho_value() {
    passes("new s : T, c in { for(@T:X`f(${a:Int})` <- s) { c!(a + 1) } }");
    passes("new s : T, c in { for(@T:X`g(${p:F1r3langProc})` <- s) { p | c!(p) | c!(*@p) } }");
    passes("new s : T, c in { for(@T:X`f(${a:Int})` <- s) { s!(T:X`f(${a:Int})`) } }");
    assert_eq!(
        rule("new s : T, c in { for(@T:X`f(${a})` <- s) { c!(a + 1) } }"),
        4
    );
    assert_eq!(
        rule("new s : T, c in { for(@T:X`f(${a:Elem})` <- s) { c!(a) } }"),
        4
    );
}

#[test]
fn a_variable_bound_by_a_pattern_hole_at_the_element_sort_is_marked() {
    let (number, channel, _) =
        rejected("new s : T, c in { for(@T:X`h(${e:F1r3langTerm})` <- s) { c!(e) } }");
    assert_eq!((number, channel.as_str()), (5, "c"));
    let (number, channel, _) =
        rejected("new s : T, c in { for(@T:X`h(${e:F1r3langTerm})` <- s) { c!([1, e]) } }");
    assert_eq!((number, channel.as_str()), (5, "c"));
    passes("new s : T, c in { for(@T:X`h(${e:F1r3langTerm})` <- s) { s!(T:X`h(${e:F1r3langTerm})`) } }");
    for sort in ["List", "Tuple", "Set", "Map", "PathMap", "Zipper"] {
        let (number, channel, _) = rejected(&format!(
            "new s : T, c in {{ for(@T:X`h(${{e:{sort}}})` <- s) {{ c!(e) }} }}"
        ));
        assert_eq!((number, channel.as_str()), (5, "c"), "{sort}");
    }
    for sort in ["List", "Tuple", "Set", "Map", "PathMap", "Zipper"] {
        passes(&format!(
            "new s : T, c in {{ for(@T:X`h(${{e:{sort}}})` <- s) {{ s!(T:X`h(${{e:{sort}}})`) }} }}"
        ));
        passes(&format!(
            "new s : T, c in {{ for(@T:X`h(${{e:{sort}}})` <- s) {{ match e {{ _ => Nil }} }} }}"
        ));
        let (number, channel, _) = rejected(&format!(
            "new s : T, c in {{ for(@T:X`h(${{e:{sort}}})` <- s) {{ c!([e]) }} }}"
        ));
        assert_eq!((number, channel.as_str()), (5, "c"), "{sort}");
    }
}

#[test]
fn a_tuple_as_the_whole_term_is_refused_by_its_sort_name() {
    let text = "T:Tuple names the ground sort Tuple; the top of a term on a typed channel must \
                be a constructor of T";
    for (source, number) in [
        ("new s : T in { s!(T:Tuple`(a, b)`) }", 2),
        (
            "new s : T, c in { for(@x <- c) { s!(T:Tuple`(${x}, b)`) } }",
            2,
        ),
        (
            "new s : T in { for(@T:Tuple`(${x}, ${y})` <- s) { Nil } }",
            4,
        ),
        (
            "new s : T in { match T:X`a` { T:Tuple`(${x}, b)` => Nil } }",
            4,
        ),
    ] {
        match compiled(source) {
            Err(InterpreterError::SortError { rule, problem, .. }) => {
                assert_eq!(rule, number, "{source}: {problem}");
                assert_eq!(problem, text, "{source}");
            }
            other => panic!("`{source}` should be rejected by the sort check, got {other:?}"),
        }
    }
    passes("new s : T in { s!(T:X`pair((a, b))`) }");
}

#[cfg(feature = "f1r3lang-ddl")]
#[test]
fn a_skeleton_leaves_a_hole_bound_variable_used_as_a_rho_value_to_the_real_compile() {
    let source = "new s : T, c in { for(@T:X`f(${a})` <- s) { c!(a + 1) } }";
    Compiler::source_to_skeleton_with_normalizer_env(source, std::collections::HashMap::new())
        .unwrap_or_else(|error| panic!("the skeleton of `{source}` should be made: {error}"));
    assert_eq!(rule(source), 4);
    match Compiler::source_to_skeleton_with_normalizer_env(
        "new s : T, c in { for(@T:X`f(${a})` <- s) { a!(1) } }",
        std::collections::HashMap::new(),
    ) {
        Err(InterpreterError::SortError { .. }) => {}
        other => panic!("a use that is not noted is refused in the skeleton too, got {other:?}"),
    }
}
