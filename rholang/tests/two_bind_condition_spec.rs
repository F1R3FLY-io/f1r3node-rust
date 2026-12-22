#![cfg(feature = "f1r3lang-ddl")]

use std::collections::HashMap;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::rho_type::RhoString;
use rholang::rust::interpreter::test_utils::resources::with_runtime;

const REGEX: &str = include_str!("f1r3lang_oslf/regex_nullable.theory");

async fn run(runtime: &RhoRuntimeImpl, source: &str, seed: u8) -> Vec<String> {
    runtime
        .evaluate(
            source,
            Cost::create(i64::MAX, "two binds".to_string()),
            HashMap::new(),
            Blake2b512Random::create_from_bytes(&[seed; 32]),
        )
        .await
        .expect("evaluation runs")
        .errors
        .iter()
        .map(ToString::to_string)
        .collect()
}

async fn fired(runtime: &RhoRuntimeImpl, mark: &str) -> usize {
    runtime
        .get_data(&RhoString::create_par(mark.to_string()))
        .await
        .len()
}

async fn two_binds(between: &str, second: &str) -> (Vec<String>, usize) {
    two_binds_testing(between, second, "c", "d").await
}

async fn two_binds_testing(
    between: &str,
    second: &str,
    subject: &str,
    hole: &str,
) -> (Vec<String>, usize) {
    let mut seen = (Vec::new(), 0);
    let slot = &mut seen;
    with_runtime("two-bind-condition-", |runtime| async move {
        let hex: String = REGEX.bytes().map(|byte| format!("{byte:02x}")).collect();
        let installed = run(
            &runtime,
            &format!(
                r#"new install(`rho:f1r3lang:theory:install`), ack in {{
                     install!("RegexNullable", "{hex}".hexToBytes(), *ack) | for (@_ <- ack) {{ Nil }}
                   }}"#
            ),
            1,
        )
        .await;
        assert!(installed.is_empty(), "{installed:?}");
        let errors = run(
            &runtime,
            &format!(
                "new s : RegexNullable, t : RegexNullable in {{ \
                 for (@RegexNullable:Pattern`${{c}}` <- s {between} \
                 @RegexNullable:Pattern`${{d}}` <- t \
                 where {subject} matches (RegexNullable:Pattern`${{{hole}}}`)) {{ @\"fired\"!(true) }} | \
                 s!(RegexNullable:Pattern`.`) | t!(RegexNullable:Pattern`{second}`) }}"
            ),
            2,
        )
        .await;
        *slot = (errors, fired(&runtime, "fired").await);
    })
    .await;
    seen
}

#[tokio::test]
async fn a_condition_may_use_a_variable_the_other_bind_of_a_join_binds() {
    assert_eq!(two_binds("&", ".").await, (Vec::new(), 1));
    assert_eq!(two_binds("&", ".*").await, (Vec::new(), 0));
}

#[tokio::test]
async fn a_condition_may_use_a_variable_an_earlier_bind_binds() {
    assert_eq!(two_binds(";", ".").await, (Vec::new(), 1));
    assert_eq!(two_binds(";", ".*").await, (Vec::new(), 0));
}

#[tokio::test]
async fn a_condition_s_template_may_use_a_variable_an_earlier_bind_binds() {
    assert_eq!(two_binds_testing(";", ".", "d", "c").await, (Vec::new(), 1));
    assert_eq!(
        two_binds_testing(";", ".*", "d", "c").await,
        (Vec::new(), 0)
    );
}
