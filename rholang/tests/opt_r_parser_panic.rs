use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use futures::FutureExt;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::compiler::compiler::Compiler;
use rholang::rust::interpreter::rho_runtime::RhoRuntime;
use rholang::rust::interpreter::rho_type::RhoString;
use rholang::rust::interpreter::test_utils::resources::with_runtime;

const INTO_NAME: &str = "invalid proc variant for into_name";
const SELECT: &str = "Select is not implemented in this version of Rholang";

const INPUTS: [(&str, &str); 4] = [
    ("contract q(@s, ...r) = { Nil }", INTO_NAME),
    ("select { s <- @Nil => { Nil } }", SELECT),
    (
        "new s, c in { for(@{contract q(@s, ...r) = { Nil }} <- c) { s!(42) } }",
        INTO_NAME,
    ),
    (
        "new s, c in { for(@{select { s <- @Nil => { Nil } }} <- c) { s!(42) } }",
        SELECT,
    ),
];

fn reason(panic: Box<dyn std::any::Any + Send>) -> String {
    panic
        .downcast_ref::<&str>()
        .map(|reason| reason.to_string())
        .or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_default()
}

#[test]
fn the_compiler_entry_point_panics_on_these_sources() {
    for (input, text) in INPUTS {
        let outcome = catch_unwind(|| Compiler::source_to_adt(input).is_ok());
        let panic = outcome.expect_err(input);
        assert!(reason(panic).contains(text), "{input}");
    }
}

#[test]
fn the_compiler_entry_point_with_an_environment_panics_too() {
    for (input, text) in INPUTS {
        let outcome = catch_unwind(|| {
            Compiler::source_to_adt_with_normalizer_env(input, HashMap::new()).is_ok()
        });
        assert!(reason(outcome.expect_err(input)).contains(text), "{input}");
    }
}

#[tokio::test]
async fn evaluation_panics_and_the_runtime_evaluates_the_next_deploy() {
    with_runtime("opt-r-panic-", |runtime| async move {
        for (index, (input, text)) in INPUTS.iter().enumerate() {
            let attempt = runtime.evaluate(
                input,
                Cost::create(1_000_000, "opt-R panic".to_string()),
                HashMap::new(),
                Blake2b512Random::create_from_bytes(&[index as u8]),
            );
            let outcome = AssertUnwindSafe(attempt).catch_unwind().await;
            let Err(panic) = outcome else {
                panic!("{input}: evaluation returned");
            };
            assert!(reason(panic).contains(text), "{input}");
        }
        let next = runtime
            .evaluate(
                "@\"opt-r-after-the-panic\"!(1)",
                Cost::create(1_000_000, "opt-R panic".to_string()),
                HashMap::new(),
                Blake2b512Random::create_from_bytes(&[9]),
            )
            .await
            .expect("the next deploy evaluates");
        assert!(next.errors.is_empty(), "{:?}", next.errors);
        let stored = runtime
            .get_data(&RhoString::create_par("opt-r-after-the-panic".to_string()))
            .await;
        assert_eq!(stored.len(), 1);
    })
    .await;
}

#[tokio::test]
async fn a_spawned_evaluation_ends_as_a_panicked_task() {
    for (input, _) in INPUTS {
        let task = tokio::spawn(async move {
            with_runtime("opt-r-panic-task-", |runtime| async move {
                runtime
                    .evaluate(
                        input,
                        Cost::create(1_000_000, "opt-R panic".to_string()),
                        HashMap::new(),
                        Blake2b512Random::create_from_bytes(&[]),
                    )
                    .await
                    .is_ok()
            })
            .await
        });
        let ended = task.await.expect_err(input);
        assert!(ended.is_panic(), "{input}");
    }
}
