//! A `where` guard of a receive sees the variables around the receive, whichever construct binds
//! them, beside the variables of its own binds. Each deploy plays and certifies through rigged
//! replay, as a validator replays it.

#[path = "support/mod.rs"]
mod support;

use models::rhoapi::expr::ExprInstance;
use models::rhoapi::Par;
use support::certify::{assert_reproduces, certify, fresh_play, AMPLE_LIMIT};

fn int(par: &Par) -> i64 {
    match par.exprs.as_slice() {
        [expr] => match expr.expr_instance {
            Some(ExprInstance::GInt(value)) => value,
            _ => panic!("not an integer: {par:?}"),
        },
        _ => panic!("not an integer: {par:?}"),
    }
}

async fn outputs(term: &str) -> Vec<i64> {
    let term = term.replace("OUT", support::certify::OUT);
    let played = fresh_play(&term, AMPLE_LIMIT).await;
    assert!(
        played.result.errors.is_empty(),
        "{term}: {:?}",
        played.result.errors
    );
    let certification = certify(&played, &term, AMPLE_LIMIT).await;
    assert_reproduces(&term, &played, &certification);
    let mut values: Vec<i64> = played.out.iter().map(|pars| int(&pars[0])).collect();
    values.sort_unstable();
    values
}

async fn check(cases: &[(&str, &str, &[i64])]) {
    for (label, term, expected) in cases {
        assert_eq!(outputs(term).await, *expected, "{label}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn guard_sees_the_variable_of_each_enclosing_construct() {
    check(&[
        (
            "receive",
            r#"@"q"!(3) | @"n"!(5) |
            for (@bound <- @"q") { for (@x <- @"n" where x > bound) { @"OUT"!(x) } }"#,
            &[5],
        ),
        (
            "contract",
            r#"@"n"!(5) | @"f"!(3) |
            contract @"f"(@bound) = { for (@x <- @"n" where x > bound) { @"OUT"!(x) } }"#,
            &[5],
        ),
        (
            "match",
            r#"@"n"!(5) |
            match 3 { bound => { for (@x <- @"n" where x > bound) { @"OUT"!(x) } } }"#,
            &[5],
        ),
        (
            "new",
            r#"new name in { @"n"!(*name, 5) |
            for (@x, @value <- @"n" where x == *name) { @"OUT"!(value) } }"#,
            &[5],
        ),
        (
            "two receives",
            r#"@"p"!(1) | @"q"!(3) | @"n"!(5) |
            for (@low <- @"p") { for (@high <- @"q") {
              for (@x <- @"n" where x == low + high + 1) { @"OUT"!(x) } } }"#,
            &[5],
        ),
        (
            "sequence of receipts",
            r#"@"a"!(5) | @"b"!(3) |
            for (@x <- @"a" where x > 0 ; @y <- @"b" where y < x) { @"OUT"!(x - y) }"#,
            &[2],
        ),
    ])
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn guard_on_an_outer_variable_still_refuses() {
    check(&[
        (
            "false guard",
            r#"@"q"!(9) | @"n"!(5) |
            for (@bound <- @"q") { for (@x <- @"n" where x > bound) { @"OUT"!(x) } }"#,
            &[],
        ),
        (
            "the refused datum stays, and a later datum matches",
            r#"@"q"!(3) | @"n"!(1) |
            for (@bound <- @"q") { for (@x <- @"n" where x > bound) { @"OUT"!(x) | @"next"!(Nil) } |
              @"n"!(5) } |
            for (_ <- @"next") { for (@x <- @"n") { @"OUT"!(x) } }"#,
            &[1, 5],
        ),
        (
            "guard that is not a boolean",
            r#"@"q"!(3) | @"n"!(5) |
            for (@bound <- @"q") { for (@x <- @"n" where x + bound) { @"OUT"!(x) } }"#,
            &[],
        ),
    ])
    .await;
}

/// The own and outer variables differ in value and the guard is not symmetric, so an index that
/// is off by one changes the result.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn guard_of_a_join_keeps_own_and_outer_variables_apart() {
    check(&[
        (
            "holds",
            r#"@"p"!(1) | @"q"!(20) | @"a"!(300) | @"b"!(4000) |
            for (@p <- @"p") { for (@q <- @"q") {
              for (@a <- @"a" & @b <- @"b" where 1000 * p + 100 * q + 10 * a + b == 10000) {
                @"OUT"!(p + q + a + b) } } }"#,
            &[4321],
        ),
        (
            "refuses the exchanged values",
            r#"@"p"!(20) | @"q"!(1) | @"a"!(300) | @"b"!(4000) |
            for (@p <- @"p") { for (@q <- @"q") {
              for (@a <- @"a" & @b <- @"b" where 1000 * p + 100 * q + 10 * a + b == 10000) {
                @"OUT"!(p + q + a + b) } } }"#,
            &[],
        ),
        (
            "a bind without variables",
            r#"@"q"!(3) | @"n"!(5) |
            for (@bound <- @"q") { for (_ <- @"n" where bound == 3) { @"OUT"!(bound) } }"#,
            &[3],
        ),
    ])
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn guard_on_an_outer_variable_works_with_each_arrow() {
    check(&[
        (
            "peek",
            r#"@"q"!(3) | @"n"!(5) |
            for (@bound <- @"q") { for (@x <<- @"n" where x > bound) {
              @"OUT"!(x) | for (@again <- @"n") { @"OUT"!(again) } } }"#,
            &[5, 5],
        ),
        (
            "persistent",
            r#"@"q"!(3) | @"n"!(5) | @"n"!(1) | @"n"!(7) |
            for (@bound <- @"q") { for (@x <= @"n" where x > bound) { @"OUT"!(x) } }"#,
            &[5, 7],
        ),
    ])
    .await;
}
