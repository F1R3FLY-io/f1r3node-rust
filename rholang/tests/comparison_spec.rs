use std::collections::HashMap;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::Par;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::comparison::{compare, Comparator};
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::rho_type::RhoString;
use rholang::rust::interpreter::test_utils::resources::with_runtime;

struct Sent {
    value: Option<Par>,
    failed: bool,
    charges: Vec<(String, i64)>,
}

async fn sent(runtime: &RhoRuntimeImpl, expression: &str, seed: &mut u16) -> Sent {
    *seed += 1;
    let channel = format!("sent {seed}");
    let mut random = [0u8; 32];
    random[..2].copy_from_slice(&seed.to_be_bytes());
    runtime.cost.clear_log();
    let result = runtime
        .evaluate(
            &format!(r#"@"{channel}"!({expression})"#),
            Cost::create(i64::MAX, "comparison".to_string()),
            HashMap::new(),
            Blake2b512Random::create_from_bytes(&random),
        )
        .await
        .expect("the source parses");
    let charges = runtime
        .get_cost_log()
        .iter()
        .map(|cost| (cost.operation.to_string(), cost.value))
        .collect();
    let data = runtime.get_data(&RhoString::create_par(channel)).await;
    Sent {
        value: data.first().and_then(|datum| datum.a.pars.first().cloned()),
        failed: !result.errors.is_empty(),
        charges,
    }
}

fn shown(holds: Option<bool>) -> &'static str {
    match holds {
        Some(true) => "true",
        Some(false) => "false",
        None => "error",
    }
}

fn truth(sent: &Sent) -> &'static str {
    if sent.failed {
        return "error";
    }
    match sent
        .value
        .as_ref()
        .and_then(|par| par.exprs.first())
        .and_then(|expr| expr.expr_instance.as_ref())
    {
        Some(ExprInstance::GBool(holds)) => shown(Some(*holds)),
        _ => "other",
    }
}

fn holds_all(inside: &[(String, i64)], of: &[(String, i64)]) -> bool {
    let mut rest = of.to_vec();
    inside.iter().all(|charge| {
        rest.iter()
            .position(|other| other == charge)
            .map(|index| rest.swap_remove(index))
            .is_some()
    })
}

async fn agrees(
    runtime: &RhoRuntimeImpl,
    left: &str,
    comparator: Comparator,
    right: &str,
    expected: &str,
    seed: &mut u16,
) {
    let case = format!("{left} {} {right}", comparator.written());
    let left_value = sent(runtime, left, seed)
        .await
        .value
        .expect("the left value");
    let right_value = sent(runtime, right, seed)
        .await
        .value
        .expect("the right value");
    let before = (left_value.clone(), right_value.clone());

    let mut charges = Vec::new();
    let direct = compare(comparator, &left_value, &right_value, |cost| {
        charges.push((cost.operation.to_string(), cost.value));
        Ok(())
    });
    assert_eq!(
        shown(direct.as_ref().ok().copied()),
        expected,
        "{case}: the function"
    );
    assert_eq!(
        (left_value, right_value),
        before,
        "{case}: the values are not changed"
    );

    let reduced = sent(runtime, &case, seed).await;
    assert_eq!(truth(&reduced), expected, "{case}: the reducer");
    assert!(charges.len() <= 1, "{case}: {charges:?}");
    assert!(
        holds_all(&charges, &reduced.charges),
        "{case}: the function charged {charges:?}, the reducer {:?}",
        reduced.charges
    );
    let alone = [
        sent(runtime, left, seed).await.charges,
        sent(runtime, right, seed).await.charges,
    ];
    if expected != "error" {
        assert_eq!(charges.len(), 1, "{case}: one charge for one comparison");
        let named = &charges[0].0;
        let made = |log: &[(String, i64)]| log.iter().filter(|(name, _)| name == named).count();
        assert_eq!(
            made(&reduced.charges),
            made(&alone[0]) + made(&alone[1]) + 1,
            "{case}: the reducer makes that charge one time"
        );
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

fn comparisons<'a>(low: &'a str, high: &'a str) -> [(&'a str, Comparator, &'a str); 8] {
    [
        (low, Comparator::Lt, high),
        (high, Comparator::Lt, low),
        (low, Comparator::Lte, low),
        (high, Comparator::Gt, low),
        (low, Comparator::Gte, high),
        (low, Comparator::Eq, low),
        (low, Comparator::Eq, high),
        (low, Comparator::Neq, high),
    ]
}

const NAN64: &str = "(0.0f64 / 0.0f64)";
const NAN32: &str = "(0.0f32 / 0.0f32)";

const OTHER: [(&str, Comparator, &str, &str); 22] = [
    ("1.5p1", Comparator::Lt, "1.60p2", "error"),
    ("1.60p2", Comparator::Gt, "1.5p1", "error"),
    ("1.5p1", Comparator::Lte, "1.50p2", "error"),
    ("1.5p1", Comparator::Gte, "1.50p2", "error"),
    ("1.5p1", Comparator::Eq, "1.50p2", "false"),
    ("1.5p1", Comparator::Neq, "1.50p2", "true"),
    ("1.5p1", Comparator::Eq, "1.5p1", "true"),
    ("42", Comparator::Lt, "42i32", "error"),
    ("42", Comparator::Eq, "42i32", "false"),
    ("42", Comparator::Neq, "42i32", "true"),
    ("7u8", Comparator::Lt, "7u16", "error"),
    ("1.5f64", Comparator::Lt, "1.6f32", "error"),
    ("7n", Comparator::Lt, "8", "error"),
    (r#""a""#, Comparator::Lt, "1", "error"),
    ("-0.0f64", Comparator::Lt, "0.0f64", "false"),
    ("-0.0f64", Comparator::Gte, "0.0f64", "true"),
    ("-0.0f64", Comparator::Eq, "0.0f64", "false"),
    (NAN64, Comparator::Lt, "1.0f64", "false"),
    (NAN64, Comparator::Gte, "1.0f64", "false"),
    (NAN64, Comparator::Lte, NAN64, "false"),
    (NAN64, Comparator::Eq, NAN64, "false"),
    (NAN32, Comparator::Gt, "1.0f32", "false"),
];

#[tokio::test]
async fn the_function_orders_thirteen_of_the_fifteen_kinds_as_the_reducer_does() {
    with_runtime("comparison-kinds-", |runtime| async move {
        let mut seed = 0u16;
        for (kind, low, high) in KINDS {
            let expected = match kind {
                "Uri" | "ByteArray" => NOT_ORDERED,
                _ => ORDERED,
            };
            for ((left, comparator, right), expected) in
                comparisons(low, high).into_iter().zip(expected)
            {
                agrees(&runtime, left, comparator, right, expected, &mut seed).await;
            }
        }
    })
    .await
}

#[tokio::test]
async fn two_scales_two_kinds_signed_zero_and_not_a_number_as_the_reducer_does() {
    with_runtime("comparison-other-", |runtime| async move {
        let mut seed = 1000u16;
        for (left, comparator, right, expected) in OTHER {
            agrees(&runtime, left, comparator, right, expected, &mut seed).await;
        }
    })
    .await
}

#[tokio::test]
async fn every_comparator_is_tried_on_every_pair_of_kinds() {
    with_runtime("comparison-pairs-", |runtime| async move {
        let mut seed = 3000u16;
        let mut values = Vec::new();
        for (kind, low, _) in KINDS {
            values.push((
                kind,
                sent(&runtime, low, &mut seed).await.value.expect("a value"),
            ));
        }
        for (left_kind, left) in &values {
            for (right_kind, right) in &values {
                for comparator in Comparator::ALL {
                    let mut charges = 0;
                    let result = compare(comparator, left, right, |_| {
                        charges += 1;
                        Ok(())
                    });
                    let case = format!("{left_kind} {} {right_kind}", comparator.written());
                    let ordered_kind = !matches!(*left_kind, "Uri" | "ByteArray");
                    match (comparator.orders(), left_kind == right_kind) {
                        (false, same) => {
                            assert_eq!(
                                result.ok(),
                                Some(same == (comparator == Comparator::Eq)),
                                "{case}"
                            );
                            assert_eq!(charges, 1, "{case}");
                        }
                        (true, true) if ordered_kind => {
                            let holds = matches!(comparator, Comparator::Lte | Comparator::Gte);
                            assert_eq!(result.ok(), Some(holds), "{case}");
                            assert_eq!(charges, 1, "{case}");
                        }
                        (true, _) => {
                            assert!(result.is_err(), "{case}");
                            assert_eq!(
                                charges, 0,
                                "{case}: no charge for a comparison that is not defined"
                            );
                        }
                    }
                }
            }
        }
    })
    .await
}

#[tokio::test]
async fn a_charge_that_fails_stops_the_comparison() {
    with_runtime("comparison-charge-", |runtime| async move {
        let mut seed = 5000u16;
        let one = sent(&runtime, "1", &mut seed).await.value.expect("a value");
        let two = sent(&runtime, "2", &mut seed).await.value.expect("a value");
        for comparator in Comparator::ALL {
            let result = compare(comparator, &one, &two, |_| {
                Err(rholang::rust::interpreter::errors::InterpreterError::OutOfPhlogistonsError)
            });
            assert!(matches!(
                result,
                Err(rholang::rust::interpreter::errors::InterpreterError::OutOfPhlogistonsError)
            ));
        }
    })
    .await
}

#[tokio::test]
async fn a_value_that_is_not_one_expression_is_not_ordered_and_is_compared_for_equality() {
    with_runtime("comparison-shape-", |runtime| async move {
        let mut seed = 6000u16;
        let one = sent(&runtime, "1", &mut seed).await.value.expect("a value");
        let nil = Par::default();
        let list = sent(&runtime, "[1, 2]", &mut seed)
            .await
            .value
            .expect("a value");
        for value in [&nil, &list] {
            assert!(compare(Comparator::Lt, value, &one, |_| Ok(())).is_err());
            assert_eq!(
                compare(Comparator::Eq, value, value, |_| Ok(())).ok(),
                Some(true)
            );
            assert_eq!(
                compare(Comparator::Neq, value, &one, |_| Ok(())).ok(),
                Some(true)
            );
        }
    })
    .await
}
