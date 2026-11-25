use models::rhoapi::Par;

use super::is_scope_trapped;
use crate::rust::interpreter::compiler::compiler::Compiler;

fn new_body(source: &str) -> (Par, usize) {
    let program = Compiler::source_to_adt(source).expect("the source compiles");
    let [new] = program.news.as_slice() else {
        panic!("the program is one new: {source}");
    };
    let bind_count = usize::try_from(new.bind_count).expect("a non-negative bind count");
    let fresh = bind_count
        .checked_sub(new.uri.len())
        .expect("no more URNs than binders");
    assert_eq!(fresh, 1, "one fresh binder: {source}");
    let body = new.p.clone().expect("a new has a body");
    (body, bind_count - 1)
}

fn trapped(source: &str) -> bool {
    let (body, binder) = new_body(source);
    is_scope_trapped(binder, &body)
}

fn without_cached_free_bits(mut par: Par) -> Par {
    par.locally_free.clear();
    par
}

#[test]
fn the_plain_forms_keep_the_rules_of_dev() {
    assert!(trapped(r#"new x in { x!(1) }"#));
    assert!(trapped(r#"new x in { for (y <- x) { Nil } }"#));
    assert!(!trapped(r#"new x in { @"out"!(*x) }"#));
    assert!(!trapped(r#"new x in { for (y <- @"in") { @"out"!(*x) } }"#));
    assert!(!trapped(r#"new x in { @{ @"out"!(*x) }!(5) }"#));
}

#[test]
fn a_binder_that_escapes_through_a_signed_term_body_is_not_trapped() {
    for source in [
        r#"new x in { {% @"out"!(*x) %}[ s ] }"#,
        r#"new x in { {% for (y <- @"in") { @"out"!(*x) } %}[ s ] }"#,
        r#"new x in { {% {% @"out"!(*x) %}[ t ] %}[ s ] }"#,
        r#"new x in { @{ {% x!(1) %}[ s ] }!(5) }"#,
        r#"new x in { @{ x :: () }!(5) }"#,
    ] {
        assert!(!trapped(source), "{source}");
    }
}

#[test]
fn a_binder_that_a_cost_signature_names_is_not_trapped() {
    for source in [
        r#"new x in { {% Nil %}[ x ] }"#,
        r#"new x in { {% @"out"!(1) %}[ x ] }"#,
        r#"new x in { {% Nil %}[ # { @"out"!(*x) } ] }"#,
        r#"new x in { {% Nil %}[ x (*) s ] }"#,
        r#"new x in { x :: () }"#,
        r#"new x in { s :: x :: () }"#,
    ] {
        assert!(!trapped(source), "{source}");
    }
}

#[test]
fn a_binder_that_a_receive_bind_signature_names_is_not_trapped() {
    for source in [
        r#"new x in { for ({% y <- @"in" %}[ x ]) { Nil } }"#,
        r#"new x in { for ({% y <- @"in" %}[ # { @"out"!(*x) } ]) { Nil } }"#,
        r#"new x in { for ({% y <- x %}[ x ]) { Nil } }"#,
    ] {
        assert!(!trapped(source), "{source}");
    }
}

#[test]
fn a_channel_use_inside_a_signed_term_body_stays_trapped() {
    for source in [
        r#"new x in { {% x!(1) %}[ s ] }"#,
        r#"new x in { {% for (y <- x) { Nil } %}[ s ] }"#,
        r#"new x in { {% {% x!(1) %}[ t ] %}[ s ] }"#,
        r#"new x in { {% x!(1) | for (y <- x) { Nil } %}[ s ] | x!(2) }"#,
    ] {
        assert!(trapped(source), "{source}");
    }
}

#[test]
fn cost_forms_under_an_empty_cache_are_not_trapped() {
    for source in [
        r#"new x in { {% x!(1) %}[ s ] }"#,
        r#"new x in { {% @"out"!(*x) %}[ s ] }"#,
        r#"new x in { x :: () }"#,
    ] {
        let (body, binder) = new_body(source);
        assert!(
            !is_scope_trapped(binder, &without_cached_free_bits(body)),
            "{source}"
        );
    }
}
