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

const ORDERINGS_OF_NUMBERS: [bool; 10] = [
    false, false, true, true, true, true, false, false, false, true,
];

async fn ruled(runtime: &RhoRuntimeImpl) {
    let mut seed = 0u8;
    let mut next = || {
        seed += 1;
        seed
    };
    for ordering in ORDERINGS {
        assert!(!fires(runtime, NAN, ordering, next()).await, "{ordering}");
        let under_not = format!("not ({ordering})");
        assert!(
            !fires(runtime, NAN, &under_not, next()).await,
            "{under_not}"
        );
    }
    for equality in ["a == b", "a != b", "a == a", "a != a"] {
        assert!(!fires(runtime, NAN, equality, next()).await, "{equality}");
        let under_not = format!("not ({equality})");
        assert!(
            !fires(runtime, NAN, &under_not, next()).await,
            "{under_not}"
        );
    }
    for (ordering, holds) in ORDERINGS.iter().zip(ORDERINGS_OF_NUMBERS) {
        assert_eq!(
            fires(runtime, "2.5f64", ordering, next()).await,
            holds,
            "a number, {ordering}"
        );
        let under_not = format!("not ({ordering})");
        assert_eq!(
            fires(runtime, "2.5f64", &under_not, next()).await,
            !holds,
            "a number, {under_not}"
        );
    }
    for (guard, holds) in [
        ("a == a", true),
        ("not (a == a)", false),
        ("a != a", false),
        ("not (a != a)", true),
    ] {
        assert_eq!(
            fires(runtime, "2.5f64", guard, next()).await,
            holds,
            "a number, {guard}"
        );
    }
}

#[tokio::test]
async fn a_guard_that_compares_a_float64_with_nan_does_not_hold_also_under_not() {
    with_runtime("nan-guard-ruled-", |runtime| async move {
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
        ruled(&runtime).await;
    })
    .await
}

#[tokio::test]
async fn without_recorded_seals_a_guard_on_float64_gives_the_verdicts_it_gives_with_them() {
    with_runtime("nan-guard-no-records-", |runtime| async move {
        ruled(&runtime).await;
    })
    .await
}
