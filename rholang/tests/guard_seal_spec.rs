use std::collections::HashMap;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use crypto::rust::public_key::PublicKey;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{GDeployerId, GUnforgeable, Par};
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::errors::InterpreterError;
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::rho_type::RhoString;
use rholang::rust::interpreter::system_processes::DeployData;
use rholang::rust::interpreter::test_utils::resources::with_runtime;

const ALICE: [u8; 65] = [4; 65];

fn deployer_env(key: &[u8]) -> HashMap<String, Par> {
    let id = Par::default().with_unforgeables(vec![GUnforgeable {
        unf_instance: Some(UnfInstance::GDeployerIdBody(GDeployerId {
            public_key: key.to_vec(),
        })),
    }]);
    HashMap::from([("rho:system:deployerId".to_string(), id)])
}

async fn run(runtime: &RhoRuntimeImpl, source: &str) -> Vec<InterpreterError> {
    runtime
        .set_deploy_data(DeployData {
            timestamp: 1,
            deployer_id: PublicKey::from_bytes(&ALICE),
            deploy_id: vec![1],
            cosigners: vec![],
            phlo_price: 0,
            phlo_limit: 0,
        })
        .await;
    runtime
        .evaluate(
            source,
            Cost::create(i64::MAX, "guard seal spec".to_string()),
            deployer_env(&ALICE),
            Blake2b512Random::create_from_bytes(&[]),
        )
        .await
        .expect("evaluation runs")
        .errors
}

async fn data_at(runtime: &RhoRuntimeImpl, channel: &str) -> Vec<Par> {
    runtime
        .get_data(&RhoString::create_par(channel.to_string()))
        .await
        .into_iter()
        .flat_map(|datum| datum.a.pars)
        .collect()
}

async fn fires(source: &'static str) -> (Vec<InterpreterError>, bool) {
    let mut outcome = None;
    let slot = &mut outcome;
    with_runtime("guard-seal-", |runtime| async move {
        let errors = run(&runtime, source).await;
        let fired = !data_at(&runtime, "fired").await.is_empty();
        *slot = Some((errors, fired));
    })
    .await;
    outcome.expect("the runtime ran")
}

#[tokio::test]
#[ignore = "defect: an unsealed guard never sees a captured variable: docs/f1r3lang-ca/decisions/W-2.md decision 2"]
async fn an_unsealed_guard_sees_a_captured_variable() {
    let (errors, fired) = fires(
        r#"@"l"!(1) | for(@lim <- @"l") { @"c"!(1) | for(@r <- @"c" where r == lim) { @"fired"!(true) } }"#,
    )
    .await;
    assert!(errors.is_empty(), "{errors:?}");
    assert!(fired);

    let (errors, fired) = fires(
        r#"@"l"!(2) | for(@lim <- @"l") { @"c"!(1) | for(@r <- @"c" where r == lim) { @"fired"!(true) } }"#,
    )
    .await;
    assert!(errors.is_empty(), "{errors:?}");
    assert!(!fired);
}

#[tokio::test]
async fn a_sealed_guard_fires_exactly_when_its_condition_holds() {
    for (datum, expected) in [(1, true), (2, false)] {
        let source: &'static str = Box::leak(
            format!(
                r#"new t1 in {{ @"c"!({datum}) | for(@r <- @"c" where {{% r == 1 %}}[t1]) {{ @"fired"!(true) }} }}"#
            )
            .into_boxed_str(),
        );
        let (errors, fired) = fires(source).await;
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(fired, expected, "datum {datum}");
    }
}

#[tokio::test]
async fn a_sealed_guard_sees_a_captured_variable() {
    for (limit, expected) in [(1, true), (2, false)] {
        let source: &'static str = Box::leak(
            format!(
                r#"new t1 in {{ @"l"!({limit}) | for(@lim <- @"l") {{
                    @"c"!(1) | for(@r <- @"c" where {{% r == lim %}}[t1]) {{ @"fired"!(true) }}
                }} }}"#
            )
            .into_boxed_str(),
        );
        let (errors, fired) = fires(source).await;
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(fired, expected, "limit {limit}");
    }
}

#[tokio::test]
async fn a_sealed_guard_fires_whichever_side_arrives_second() {
    let (errors, fired) = fires(
        r#"new t1 in { for(@r <- @"c" where {% r == 1 %}[t1]) { @"fired"!(true) } | for(_ <- @"go") { @"c"!(1) } | @"go"!(Nil) }"#,
    )
    .await;
    assert!(errors.is_empty(), "{errors:?}");
    assert!(fired);
}

#[tokio::test]
async fn the_full_normative_form_fires_when_its_condition_holds() {
    let (errors, fired) = fires(
        r#"new t1, t2, s in {
            @"c"!(1) |
            {% for(@r <- @"c" where {% r == 1 %}[t1]){% @"fired"!(r) %}[t2] %}[s]
        }"#,
    )
    .await;
    assert!(errors.is_empty(), "{errors:?}");
    assert!(fired);
}

#[tokio::test]
async fn a_sealed_guard_whose_seal_is_not_admissible_is_refused_when_the_receive_is_issued() {
    let (errors, fired) = fires(
        r#"@"c"!(1) | for(@r <- @"c" where {% r == 1 %}[# { 2 }]) { @"fired"!(true) }"#,
    )
    .await;
    assert!(!errors.is_empty());
    assert!(!fired);
}
