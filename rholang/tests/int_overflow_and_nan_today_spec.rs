use std::collections::HashMap;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use crypto::rust::public_key::PublicKey;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{GDeployerId, GUnforgeable, Par};
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::rho_type::RhoString;
use rholang::rust::interpreter::system_processes::DeployData;
use rholang::rust::interpreter::test_utils::resources::with_runtime;

const ALICE: [u8; 65] = [4; 65];

struct Ran {
    sent: Vec<ExprInstance>,
    errors: Vec<String>,
}

fn deployer() -> HashMap<String, Par> {
    let id = Par {
        unforgeables: vec![GUnforgeable {
            unf_instance: Some(UnfInstance::GDeployerIdBody(GDeployerId {
                public_key: ALICE.to_vec(),
            })),
        }],
        ..Par::default()
    };
    HashMap::from([("rho:system:deployerId".to_string(), id)])
}

async fn ran(runtime: &RhoRuntimeImpl, source: &str, channel: &str, seed: u8) -> Ran {
    let result = runtime
        .evaluate(
            source,
            Cost::create(i64::MAX, "today".to_string()),
            deployer(),
            Blake2b512Random::create_from_bytes(&[seed; 32]),
        )
        .await
        .expect("the source parses");
    let data = runtime
        .get_data(&RhoString::create_par(channel.to_string()))
        .await;
    Ran {
        sent: data
            .iter()
            .flat_map(|datum| datum.a.pars.iter())
            .flat_map(|par| par.exprs.iter())
            .filter_map(|expr| expr.expr_instance.clone())
            .collect(),
        errors: result.errors.iter().map(ToString::to_string).collect(),
    }
}

#[tokio::test]
async fn today_the_reducer_wraps_int_on_plus_and_minus_and_refuses_the_other_overflows() {
    with_runtime("int-overflow-today-", |runtime| async move {
        for (seed, expression, value) in [
            (1u8, "9223372036854775807 + 1", Some(i64::MIN)),
            (2, "-9223372036854775807 - 2", Some(i64::MAX)),
            (3, "9223372036854775806 + 1", Some(i64::MAX)),
            (4, "9223372036854775807 * 2", None),
            (5, "(-9223372036854775807 - 1) / -1", None),
            (6, "(-9223372036854775807 - 1) % -1", None),
            (7, "-(-9223372036854775807 - 1)", None),
        ] {
            let channel = format!("int-{seed}");
            let source = format!(
                r#"new ch in {{ ch!({expression}) | for (@x <- ch) {{ @"{channel}"!(x) }} }}"#
            );
            let ran = ran(&runtime, &source, &channel, seed).await;
            match value {
                Some(value) => {
                    assert!(ran.errors.is_empty(), "{expression}: {:?}", ran.errors);
                    assert_eq!(ran.sent, vec![ExprInstance::GInt(value)], "{expression}");
                }
                None => {
                    assert_eq!(ran.errors.len(), 1, "{expression}: {:?}", ran.errors);
                    assert!(
                        ran.errors[0].contains("overflow"),
                        "{expression}: {:?}",
                        ran.errors
                    );
                    assert!(ran.sent.is_empty(), "{expression}");
                }
            }
        }
    })
    .await
}

const ORDERINGS: [&str; 10] = [
    "a < b", "a <= b", "a > b", "a >= b", "b < a", "b <= a", "b > a", "b >= a", "a < a", "a >= a",
];

async fn fires(runtime: &RhoRuntimeImpl, a: &str, guard: &str, seed: u8) -> bool {
    let channel = format!("fired-{seed}");
    let source = format!(
        r#"new ch in {{
             ch!({a}, 1.5f64) |
             for (@a, @b <- ch where {guard}) {{ @"{channel}"!(true) }}
           }}"#
    );
    let ran = ran(runtime, &source, &channel, seed).await;
    assert!(ran.errors.is_empty(), "{a}, {guard}: {:?}", ran.errors);
    !ran.sent.is_empty()
}

const NAN: &str = "0.0f64 / 0.0f64";

#[tokio::test]
async fn today_a_guard_that_compares_a_float64_with_nan_does_not_hold_and_holds_under_not() {
    with_runtime("nan-guard-today-", |runtime| async move {
        runtime.set_seal_records(true);
        runtime
            .set_deploy_data(DeployData {
                timestamp: 1,
                deployer_id: PublicKey::from_bytes(&ALICE),
                deploy_id: vec![1],
                cosigners: vec![],
                phlo_price: 1,
                phlo_limit: 1_000_000,
            })
            .await;
        let mut seed = 0u8;
        let mut next = || {
            seed += 1;
            seed
        };
        for ordering in ORDERINGS {
            assert!(!fires(&runtime, NAN, ordering, next()).await, "{ordering}");
            let under_not = format!("not ({ordering})");
            assert!(fires(&runtime, NAN, &under_not, next()).await, "{under_not}");
        }
        for (equality, holds) in [
            ("a == b", false),
            ("a != b", true),
            ("a == a", false),
            ("a != a", true),
        ] {
            assert_eq!(fires(&runtime, NAN, equality, next()).await, holds, "{equality}");
            let under_not = format!("not ({equality})");
            assert_eq!(fires(&runtime, NAN, &under_not, next()).await, !holds, "{under_not}");
        }
        for (guard, holds) in [("a > b", true), ("not (a > b)", false), ("a == a", true)] {
            assert_eq!(fires(&runtime, "2.5f64", guard, next()).await, holds, "a number, {guard}");
        }
    })
    .await
}

#[tokio::test]
async fn today_without_recorded_seals_a_guard_orders_no_float64_and_not_does_not_change_that() {
    with_runtime("nan-guard-old-reading-", |runtime| async move {
        let mut seed = 0u8;
        let mut next = || {
            seed += 1;
            seed
        };
        for a in [NAN, "2.5f64"] {
            for ordering in ORDERINGS {
                assert!(!fires(&runtime, a, ordering, next()).await, "{a}, {ordering}");
                let under_not = format!("not ({ordering})");
                assert!(!fires(&runtime, a, &under_not, next()).await, "{a}, {under_not}");
            }
        }
        for (guard, holds) in [
            ("a == a", false),
            ("not (a == a)", true),
            ("a != a", true),
            ("not (a != a)", false),
        ] {
            assert_eq!(fires(&runtime, NAN, guard, next()).await, holds, "{guard}");
        }
    })
    .await
}
