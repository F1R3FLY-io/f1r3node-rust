use std::collections::HashMap;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::expr::ExprInstance;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::rho_type::RhoString;
use rholang::rust::interpreter::test_utils::resources::with_runtime;

async fn truth(runtime: &RhoRuntimeImpl, expression: &str, seed: u16) -> String {
    let channel = format!("truth {seed}");
    let mut random = [0u8; 32];
    random[..2].copy_from_slice(&seed.to_be_bytes());
    let result = match runtime
        .evaluate(
            &format!(r#"@"{channel}"!({expression})"#),
            Cost::create(i64::MAX, "ground ordering".to_string()),
            HashMap::new(),
            Blake2b512Random::create_from_bytes(&random),
        )
        .await
    {
        Ok(result) => result,
        Err(_) => return "refused".to_string(),
    };
    if !result.errors.is_empty() {
        return "error".to_string();
    }
    let data = runtime.get_data(&RhoString::create_par(channel)).await;
    let value = data
        .first()
        .and_then(|datum| datum.a.pars.first())
        .and_then(|par| par.exprs.first())
        .and_then(|expr| expr.expr_instance.clone());
    match value {
        Some(ExprInstance::GBool(true)) => "true".to_string(),
        Some(ExprInstance::GBool(false)) => "false".to_string(),
        _ => "other".to_string(),
    }
}

const KINDS: [(&str, &str, &str); 15] = [
    ("Bool", "false", "true"),
    ("Int", "-7", "42"),
    ("String", r#""ab""#, r#""b""#),
    ("Uri", "`rho:a`", "`rho:b`"),
    ("ByteArray", r#""00".hexToBytes()"#, r#""ff".hexToBytes()"#),
    ("Int32", "-7i32", "42i32"),
    ("UInt8", "7u8", "200u8"),
    ("UInt16", "7u16", "60000u16"),
    ("UInt32", "7u32", "4000000000u32"),
    ("UInt64", "7u64", "18000000000000000000u64"),
    ("BigInt", "-18446744073709551616n", "18446744073709551616n"),
    ("BigRat", "1r / 3r", "1r / 2r"),
    ("FixedPoint", "-1.5p1", "1.6p1"),
    ("Float64", "-1.5f64", "1.6f64"),
    ("Float32", "-1.5f32", "1.6f32"),
];

const ORDERED: [&str; 8] = [
    "true", "false", "true", "true", "false", "true", "false", "true",
];
const NOT_ORDERED: [&str; 8] = [
    "error", "error", "error", "error", "error", "true", "false", "true",
];

fn comparisons(low: &str, high: &str) -> [String; 8] {
    [
        format!("{low} < {high}"),
        format!("{high} < {low}"),
        format!("{low} <= {low}"),
        format!("{high} > {low}"),
        format!("{low} >= {high}"),
        format!("{low} == {low}"),
        format!("{low} == {high}"),
        format!("{low} != {high}"),
    ]
}

const OTHER: [(&str, &str); 22] = [
    ("1.5p1 < 1.60p2", "error"),
    ("1.60p2 > 1.5p1", "error"),
    ("1.5p1 <= 1.50p2", "error"),
    ("1.5p1 >= 1.50p2", "error"),
    ("1.5p1 == 1.50p2", "false"),
    ("1.5p1 != 1.50p2", "true"),
    ("1.5p1 == 1.5p1", "true"),
    ("42 < 42i32", "error"),
    ("42 == 42i32", "false"),
    ("42 != 42i32", "true"),
    ("7u8 < 7u16", "error"),
    ("1.5f64 < 1.6f32", "error"),
    ("7n < 8", "error"),
    (r#""a" < 1"#, "error"),
    ("-0.0f64 < 0.0f64", "false"),
    ("-0.0f64 >= 0.0f64", "true"),
    ("-0.0f64 == 0.0f64", "false"),
    ("(0.0f64 / 0.0f64) < 1.0f64", "false"),
    ("(0.0f64 / 0.0f64) >= 1.0f64", "false"),
    ("(0.0f64 / 0.0f64) <= (0.0f64 / 0.0f64)", "false"),
    ("(0.0f64 / 0.0f64) == (0.0f64 / 0.0f64)", "false"),
    ("(0.0f32 / 0.0f32) > 1.0f32", "false"),
];

#[tokio::test]
async fn rholang_orders_thirteen_of_the_fifteen_kinds_and_not_uri_or_byte_array() {
    with_runtime("ground-ordering-kinds-", |runtime| async move {
        let mut seed = 0u16;
        for (kind, low, high) in KINDS {
            let expected = match kind {
                "Uri" | "ByteArray" => NOT_ORDERED,
                _ => ORDERED,
            };
            for (expression, expected) in comparisons(low, high).iter().zip(expected) {
                seed += 1;
                assert_eq!(
                    truth(&runtime, expression, seed).await,
                    expected,
                    "{kind}: {expression}"
                );
            }
        }
    })
    .await
}

#[tokio::test]
async fn two_scales_two_kinds_signed_zero_and_not_a_number() {
    with_runtime("ground-ordering-other-", |runtime| async move {
        let mut seed = 1000u16;
        for (expression, expected) in OTHER {
            seed += 1;
            let got = truth(&runtime, expression, seed).await;
            assert_eq!(got, expected, "{expression}");
        }
    })
    .await
}
