use std::collections::HashMap;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::Par;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::compiler::compiler::Compiler;
use rholang::rust::interpreter::guard::{unlimited, Decide, Expressions, Verdict};
use rholang::rust::interpreter::operation::{
    by_method, negate, not_a_number, operate, wraps, Operated, Operator,
};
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
            Cost::create(i64::MAX, "operation".to_string()),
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

fn instance(value: &Par) -> ExprInstance {
    value.exprs[0]
        .expr_instance
        .clone()
        .expect("a value has an expression")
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

#[derive(Debug, PartialEq)]
enum Outcome {
    Value(Box<Par>),
    Error,
    ByMethod,
}

async fn agrees(
    runtime: &RhoRuntimeImpl,
    left: &(&str, Par),
    operator: Operator,
    right: &(&str, Par),
    seed: &mut u16,
) -> (Outcome, Vec<(String, i64)>) {
    let case = format!("({}) {} ({})", left.0, operator.written(), right.0);
    let (left_instance, right_instance) = (instance(&left.1), instance(&right.1));
    let mut charges = Vec::new();
    let direct = operate(
        operator,
        left_instance.clone(),
        right_instance.clone(),
        |cost| {
            charges.push((cost.operation.to_string(), cost.value));
            Ok(())
        },
    );
    let outcome = match direct {
        Ok(Operated::Value(value)) => {
            Outcome::Value(Box::new(Par::default().with_exprs(vec![value])))
        }
        Ok(Operated::ByMethod(given_left, given_right)) => {
            assert!(
                by_method(operator, &left_instance, &right_instance),
                "{case}"
            );
            assert_eq!(
                (given_left, given_right),
                (left_instance, right_instance),
                "{case}"
            );
            assert!(charges.is_empty(), "{case}: {charges:?}");
            return (Outcome::ByMethod, charges);
        }
        Err(_) => Outcome::Error,
    };
    let reduced = sent(runtime, &case, seed).await;
    let by_reducer = match (&reduced.value, reduced.failed) {
        (_, true) => Outcome::Error,
        (Some(value), false) => Outcome::Value(Box::new(value.clone())),
        (None, false) => panic!("{case}: the reducer sent nothing and had no error"),
    };
    assert_eq!(outcome, by_reducer, "{case}");
    assert!(charges.len() <= 1, "{case}: {charges:?}");
    assert!(
        holds_all(&charges, &reduced.charges),
        "{case}: the function charged {charges:?}, the reducer {:?}",
        reduced.charges
    );
    (outcome, charges)
}

const VALUES: [(&str, &str); 20] = [
    ("Bool", "true"),
    ("Int", "7"),
    ("String", r#""ab""#),
    ("Uri", "`rho:a`"),
    ("ByteArray", r#""00ff".hexToBytes()"#),
    ("Int32", "7i32"),
    ("UInt8", "7u8"),
    ("UInt16", "7u16"),
    ("UInt32", "7u32"),
    ("UInt64", "7u64"),
    ("BigInt", "18446744073709551616n"),
    ("BigRat", "7r / 3r"),
    ("FixedPoint p2", "7.25p2"),
    ("FixedPoint p1", "7.5p1"),
    ("Float64", "7.5f64"),
    ("Float32", "7.5f32"),
    ("List", "[1, 2]"),
    ("Tuple", "(1, 2)"),
    ("Set", "Set(1, 2)"),
    ("Map", "{1: 2}"),
];

const NUMERIC: [&str; 11] = [
    "Int",
    "Int32",
    "UInt8",
    "UInt16",
    "UInt32",
    "UInt64",
    "BigInt",
    "BigRat",
    "FixedPoint p2",
    "Float64",
    "Float32",
];

async fn values(
    runtime: &RhoRuntimeImpl,
    seed: &mut u16,
) -> Vec<(&'static str, &'static str, Par)> {
    let mut made = Vec::new();
    for (kind, written) in VALUES {
        let value = sent(runtime, written, seed).await.value.expect("a value");
        made.push((kind, written, value));
    }
    made
}

#[tokio::test]
async fn the_function_gives_what_the_reducer_gives_for_every_operator_on_every_pair_of_kinds() {
    with_runtime("operation-pairs-", |runtime| async move {
        let mut seed = 0u16;
        let values = values(&runtime, &mut seed).await;
        let mut defined = Vec::new();
        for (left_kind, left_written, left) in &values {
            for (right_kind, right_written, right) in &values {
                for operator in Operator::ALL {
                    let (outcome, _) = agrees(
                        &runtime,
                        &(left_written, left.clone()),
                        operator,
                        &(right_written, right.clone()),
                        &mut seed,
                    )
                    .await;
                    if matches!(outcome, Outcome::Value(_)) {
                        defined.push((*left_kind, operator.written(), *right_kind));
                    }
                }
            }
        }
        let mut expected = Vec::new();
        for kind in NUMERIC {
            for operator in ["+", "-", "*", "/", "%"] {
                if operator == "%" && kind.starts_with("Float") {
                    continue;
                }
                expected.push((kind, operator, kind));
            }
        }
        for operator in ["+", "-", "*", "/", "%"] {
            expected.push(("FixedPoint p1", operator, "FixedPoint p1"));
        }
        for kind in ["String", "ByteArray", "List"] {
            expected.push((kind, "++", kind));
        }
        defined.sort();
        expected.sort();
        assert_eq!(defined, expected);
    })
    .await
}

const CHARGES: [(&str, [i64; 5]); 11] = [
    ("Int", [3, 3, 9, 9, 9]),
    ("Int32", [3, 3, 9, 9, 9]),
    ("UInt8", [3, 3, 9, 9, 9]),
    ("UInt16", [3, 3, 9, 9, 9]),
    ("UInt32", [3, 3, 9, 9, 9]),
    ("UInt64", [3, 3, 9, 9, 9]),
    ("BigInt", [10, 10, 81, 81, 81]),
    ("BigRat", [5, 5, 9, 9, 0]),
    ("FixedPoint p2", [3, 3, 9, 9, 9]),
    ("Float64", [3, 3, 9, 9, 0]),
    ("Float32", [3, 3, 9, 9, 0]),
];

#[tokio::test]
async fn the_charge_of_each_operator_on_each_numeric_kind() {
    with_runtime("operation-charges-", |runtime| async move {
        let mut seed = 0u16;
        let values = values(&runtime, &mut seed).await;
        let mut moved = Vec::new();
        for (kind, pinned) in CHARGES {
            let (_, written, value) = values.iter().find(|(name, _, _)| *name == kind).unwrap();
            let mut found = [0i64; 5];
            for (index, operator) in [
                Operator::Plus,
                Operator::Minus,
                Operator::Mult,
                Operator::Div,
                Operator::Mod,
            ]
            .into_iter()
            .enumerate()
            {
                let operand = (*written, value.clone());
                let (_, charges) = agrees(&runtime, &operand, operator, &operand, &mut seed).await;
                found[index] = charges.iter().map(|(_, phlo)| phlo).sum();
            }
            if found != pinned {
                moved.push(format!("{kind}: {found:?}"));
            }
        }
        assert!(moved.is_empty(), "{moved:#?}");
    })
    .await
}

const OTHER: [(&str, &str, &str, bool); 24] = [
    ("9223372036854775807", "+", "1", true),
    ("-9223372036854775807", "-", "2", true),
    ("9223372036854775807", "*", "2", false),
    ("7", "/", "0", false),
    ("7", "%", "0", false),
    ("200u8", "+", "100u8", true),
    ("7u8", "-", "8u8", true),
    ("200u8", "*", "2u8", false),
    ("7u8", "/", "0u8", false),
    ("7i32", "%", "0i32", false),
    ("7n", "/", "0n", false),
    ("7n", "%", "0n", false),
    ("7r", "/", "0r", false),
    ("7r", "%", "2r", true),
    ("7.25p2", "/", "0.00p2", false),
    ("7.25p2", "%", "0.00p2", false),
    ("7.5f64", "/", "0.0f64", true),
    ("7.5f32", "/", "0.0f32", true),
    ("[]", "++", "[]", true),
    ("[[1]]", "++", "[[2], 3]", true),
    (r#""""#, "++", r#""ab""#, true),
    (r#""ab""#, "++", "[1]", false),
    ("[1]", "++", r#""ab""#, false),
    ("7", "++", "7", false),
];

#[tokio::test]
async fn overflow_a_zero_divisor_and_empty_operands_as_the_reducer_gives_them() {
    with_runtime("operation-other-", |runtime| async move {
        let mut seed = 0u16;
        for (left, operator, right, defined) in OTHER {
            let operator = Operator::ALL
                .into_iter()
                .find(|candidate| candidate.written() == operator)
                .unwrap();
            let left_value = sent(&runtime, left, &mut seed)
                .await
                .value
                .expect("the left value");
            let right_value = sent(&runtime, right, &mut seed)
                .await
                .value
                .expect("the right value");
            let (outcome, _) = agrees(
                &runtime,
                &(left, left_value),
                operator,
                &(right, right_value),
                &mut seed,
            )
            .await;
            assert_eq!(
                matches!(outcome, Outcome::Value(_)),
                defined,
                "{left} {} {right}",
                operator.written()
            );
        }
    })
    .await
}

fn condition(expression: &str) -> Par {
    let source = format!(r#"for(@x, @y <- @"c") {{ @"o"!({expression}) }}"#);
    let term = Compiler::source_to_adt(&source).expect("the source normalizes");
    let body = term.receives[0].body.clone().expect("a body");
    body.sends[0].data[0].clone()
}

fn written(expression: &str) -> Par {
    let source = format!(r#"@"o"!({expression})"#);
    let term = Compiler::source_to_adt(&source).expect("the source normalizes");
    term.sends[0].data[0].clone()
}

#[test]
fn a_guard_stored_before_the_operators_keeps_the_old_reading() {
    for (expression, x, y, old, old_cost, new) in [
        ("x + y > 3", "3", "1", Verdict::Holds, 28, Verdict::Holds),
        ("x * y == 6", "3", "2", Verdict::Holds, 0, Verdict::Holds),
        (
            "x + y < 0",
            "9223372036854775807",
            "1",
            Verdict::DoesNotHold,
            0,
            Verdict::DoesNotHold,
        ),
        (
            "-x < 0i32",
            "3i32",
            "0",
            Verdict::DoesNotHold,
            0,
            Verdict::Holds,
        ),
        (
            "x + y > 3i32",
            "3i32",
            "1i32",
            Verdict::DoesNotHold,
            22,
            Verdict::Holds,
        ),
        (
            "x * y > 3n",
            "3n",
            "2n",
            Verdict::DoesNotHold,
            22,
            Verdict::Holds,
        ),
        (
            "x / y < 1.0f64",
            "1.5f64",
            "2.0f64",
            Verdict::DoesNotHold,
            22,
            Verdict::Holds,
        ),
        (
            "(x ++ y) == [1, 2]",
            "[1]",
            "[2]",
            Verdict::DoesNotHold,
            0,
            Verdict::Holds,
        ),
        (
            "(x ++ y) == \"abcd\"",
            "\"ab\"",
            "\"cd\"",
            Verdict::DoesNotHold,
            0,
            Verdict::Holds,
        ),
    ] {
        let candidate = vec![written(x), written(y)];
        let condition = condition(expression);
        let legacy = Expressions::legacy().decide(&condition, &candidate, &unlimited());
        let current = Expressions::evaluating().decide(&condition, &candidate, &unlimited());
        assert_eq!(legacy.verdict, old, "{expression}: the old reading");
        assert_eq!(current.verdict, new, "{expression}: the new reading");
        if old_cost != 0 {
            assert_eq!(legacy.cost.value, old_cost, "{expression}: the old charge");
        }
        if old == Verdict::DoesNotHold && expression.contains("++") {
            assert_eq!(
                legacy.cost.value, 0,
                "{expression}: the old reading did no work"
            );
        }
    }
}

#[tokio::test]
async fn negation_gives_what_the_reducer_gives_for_every_kind() {
    with_runtime("operation-negation-", |runtime| async move {
        let mut seed = 0u16;
        let mut defined = Vec::new();
        for (kind, written, value) in values(&runtime, &mut seed).await {
            let mut charges = Vec::new();
            let direct = negate(instance(&value), |cost| {
                charges.push((cost.operation.to_string(), cost.value));
                Ok(())
            });
            let reduced = sent(&runtime, &format!("-({written})"), &mut seed).await;
            match direct {
                Ok(negated) => {
                    assert!(!reduced.failed, "-({written})");
                    assert_eq!(
                        reduced.value,
                        Some(Par::default().with_exprs(vec![negated])),
                        "-({written})"
                    );
                    defined.push(kind);
                }
                Err(_) => assert!(reduced.failed, "-({written})"),
            }
            assert!(
                holds_all(&charges, &reduced.charges),
                "-({written}): {charges:?}"
            );
        }
        assert_eq!(defined, vec![
            "Int",
            "Int32",
            "BigInt",
            "BigRat",
            "FixedPoint p2",
            "FixedPoint p1",
            "Float64",
            "Float32"
        ]);
        for least in ["-9223372036854775807 - 1", "-2147483647i32 - 1i32"] {
            let value = sent(&runtime, least, &mut seed)
                .await
                .value
                .expect("a value");
            assert!(negate(instance(&value), |_| Ok(())).is_err(), "-({least})");
            assert!(
                sent(&runtime, &format!("-({least})"), &mut seed)
                    .await
                    .failed
            );
        }
    })
    .await
}

#[tokio::test]
async fn plus_and_minus_wrap_in_the_reducer_exactly_where_wraps_says() {
    with_runtime("operation-wraps-", |runtime| async move {
        let mut seed = 0u16;
        for (left, operator, right, wrapped) in [
            ("9223372036854775807", Operator::Plus, "1", true),
            ("9223372036854775806", Operator::Plus, "1", false),
            ("-9223372036854775807", Operator::Minus, "2", true),
            ("-9223372036854775807", Operator::Minus, "1", false),
            ("2147483647i32", Operator::Plus, "1i32", true),
            ("-2147483647i32", Operator::Minus, "2i32", true),
            ("2147483646i32", Operator::Plus, "1i32", false),
            ("255u8", Operator::Plus, "1u8", true),
            ("254u8", Operator::Plus, "1u8", false),
            ("0u8", Operator::Minus, "1u8", true),
            ("65535u16", Operator::Plus, "1u16", true),
            ("0u16", Operator::Minus, "1u16", true),
            ("4294967295u32", Operator::Plus, "1u32", true),
            ("0u32", Operator::Minus, "1u32", true),
            ("18446744073709551615u64", Operator::Plus, "1u64", true),
            ("0u64", Operator::Minus, "1u64", true),
            ("18446744073709551614u64", Operator::Plus, "1u64", false),
            ("9223372036854775807", Operator::Mult, "2", false),
            (
                "18446744073709551616n",
                Operator::Plus,
                "18446744073709551616n",
                false,
            ),
            ("7.5f64", Operator::Plus, "7.5f64", false),
        ] {
            let case = format!("({left}) {} ({right})", operator.written());
            let left_value = instance(&sent(&runtime, left, &mut seed).await.value.expect("left"));
            let right_value =
                instance(&sent(&runtime, right, &mut seed).await.value.expect("right"));
            assert_eq!(
                wraps(operator, &left_value, &right_value),
                wrapped,
                "{case}"
            );
            if !matches!(operator, Operator::Plus | Operator::Minus) {
                continue;
            }
            let by_reducer = sent(&runtime, &case, &mut seed).await;
            assert!(!by_reducer.failed, "{case}: the reducer gives a value");
        }
        let nan = instance(
            &sent(&runtime, "0.0f64 / 0.0f64", &mut seed)
                .await
                .value
                .expect("nan"),
        );
        let nan32 = instance(
            &sent(&runtime, "0.0f32 / 0.0f32", &mut seed)
                .await
                .value
                .expect("nan"),
        );
        let number = instance(
            &sent(&runtime, "1.5f64", &mut seed)
                .await
                .value
                .expect("a number"),
        );
        assert!(not_a_number(&nan) && not_a_number(&nan32) && !not_a_number(&number));
    })
    .await
}
