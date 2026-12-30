//! A method compares its arguments with the elements of a collection. A bundle around a variable
//! must be the bundle around the value of the variable, whatever binds the variable.

#[path = "support/mod.rs"]
mod support;

use models::rhoapi::expr::ExprInstance;
use support::certify::{assert_reproduces, certify, fresh_play, AMPLE_LIMIT};

/// `set` is `Set(key)` and `map` is `{key: 1}`.
const METHODS: &[(&str, i64)] = &[
    ("set.contains(KEY)", 1),
    ("map.contains(KEY)", 1),
    ("set.add(KEY).size()", 1),
    ("set.delete(KEY).size()", 0),
    ("map.delete(KEY).size()", 0),
    ("map.get(KEY)", 1),
    ("map.getOrElse(KEY, 2)", 1),
    ("map.set(KEY, 2).size()", 1),
    ("set.union(Set(KEY)).size()", 1),
    ("set.diff(Set(KEY)).size()", 0),
    ("map.diff({KEY: 1}).size()", 0),
    ("[KEY, KEY].toSet().size()", 1),
];

async fn check(program: &str) {
    for (method, expected) in METHODS {
        let term = program.replace("METHOD", &method.replace("KEY", "bundle0{port}"));
        let term = term.replace("OUT", support::certify::OUT);
        let played = fresh_play(&term, AMPLE_LIMIT).await;
        assert!(
            played.result.errors.is_empty(),
            "{term}: {:?}",
            played.result.errors
        );
        let certification = certify(&played, &term, AMPLE_LIMIT).await;
        assert_reproduces(&term, &played, &certification);
        let value = match &played.out[0][0].exprs[..] {
            [expr] => match expr.expr_instance {
                Some(ExprInstance::GInt(value)) => Some(value),
                Some(ExprInstance::GBool(value)) => Some(i64::from(value)),
                _ => None,
            },
            _ => None,
        };
        assert_eq!(value, Some(*expected), "{term}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_bundle_around_a_received_name_is_found() {
    check(
        r#"new name in {
          @"in"!(*name, Set(bundle0{*name}), {bundle0{*name}: 1}) |
          for (@port, @set, @map <- @"in") { @"OUT"!(METHOD) } }"#,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_bundle_around_a_matched_name_is_found() {
    check(
        r#"new name in {
          match [*name, Set(bundle0{*name}), {bundle0{*name}: 1}] {
            [port, set, map] => { @"OUT"!(METHOD) } } }"#,
    )
    .await;
}
