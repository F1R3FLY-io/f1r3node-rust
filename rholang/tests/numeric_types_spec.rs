// 3.14 etc. in this file are arbitrary sample doubles for arithmetic
// tests, not approximations of pi.
#![allow(clippy::approx_constant)]

use models::rhoapi::expr::ExprInstance;
use models::rhoapi::{
    BindPattern, EDiv, EEq, EGt, EGte, ELt, ELte, EMinus, EMod, EMult, ENeg, ENeq, EPlus, Expr,
    ListParWithRandom, Par, TaggedContinuation,
};
use models::rust::utils::{
    new_gbigint_expr, new_gbigrat_expr, new_gbool_expr, new_gdouble_expr, new_gfixedpoint_expr,
    new_gfloat32_expr, new_gint32_expr, new_gint_expr, new_guint16_expr, new_guint32_expr,
    new_guint64_expr, new_guint8_expr,
};
use rholang::rust::interpreter::compiler::compiler::Compiler;
use rholang::rust::interpreter::env::Env;
use rholang::rust::interpreter::errors::InterpreterError;
use rholang::rust::interpreter::test_utils::persistent_store_tester::create_test_space;
use rspace_plus_plus::rspace::rspace::RSpace;

fn gdouble_par(value: f64) -> Par { Par::default().with_exprs(vec![new_gdouble_expr(value)]) }

fn gfloat32_par(value: f32) -> Par { Par::default().with_exprs(vec![new_gfloat32_expr(value)]) }

fn bigint_par(bytes: Vec<u8>) -> Par { Par::default().with_exprs(vec![new_gbigint_expr(bytes)]) }

fn fixedpoint_par(unscaled: Vec<u8>, scale: u32) -> Par {
    Par::default().with_exprs(vec![new_gfixedpoint_expr(unscaled, scale)])
}

fn gint_par(value: i64) -> Par { Par::default().with_exprs(vec![new_gint_expr(value)]) }

fn i64_to_tc(v: i64) -> Vec<u8> {
    let bytes = v.to_be_bytes();
    let is_neg = v < 0;
    let trim = if is_neg { 0xFF } else { 0x00 };
    let mut start = 0;
    while start < bytes.len() - 1 {
        if bytes[start] != trim {
            break;
        }
        if (bytes[start + 1] & 0x80 != 0) != is_neg {
            break;
        }
        start += 1;
    }
    bytes[start..].to_vec()
}

fn bigint_from_i64(v: i64) -> Vec<u8> {
    if v == 0 {
        vec![0]
    } else {
        i64_to_tc(v)
    }
}

fn rat(num: i64, den: i64) -> Par {
    Par::default().with_exprs(vec![new_gbigrat_expr(
        bigint_from_i64(num),
        bigint_from_i64(den),
    )])
}

fn rat_expr(num: i64, den: i64) -> Expr {
    new_gbigrat_expr(bigint_from_i64(num), bigint_from_i64(den))
}

fn fixed(unscaled: i64, scale: u32) -> Par { fixedpoint_par(bigint_from_i64(unscaled), scale) }

fn fixed_expr(unscaled: i64, scale: u32) -> Expr {
    new_gfixedpoint_expr(bigint_from_i64(unscaled), scale)
}

macro_rules! binop_expr {
    (plus, $p1:expr, $p2:expr) => {
        Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EPlusBody(EPlus {
                p1: Some($p1),
                p2: Some($p2),
            })),
        }])
    };
    (minus, $p1:expr, $p2:expr) => {
        Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMinusBody(EMinus {
                p1: Some($p1),
                p2: Some($p2),
            })),
        }])
    };
    (mult, $p1:expr, $p2:expr) => {
        Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMultBody(EMult {
                p1: Some($p1),
                p2: Some($p2),
            })),
        }])
    };
    (div, $p1:expr, $p2:expr) => {
        Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EDivBody(EDiv {
                p1: Some($p1),
                p2: Some($p2),
            })),
        }])
    };
    (modulo, $p1:expr, $p2:expr) => {
        Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EModBody(EMod {
                p1: Some($p1),
                p2: Some($p2),
            })),
        }])
    };
    (lt, $p1:expr, $p2:expr) => {
        Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::ELtBody(ELt {
                p1: Some($p1),
                p2: Some($p2),
            })),
        }])
    };
    (lte, $p1:expr, $p2:expr) => {
        Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::ELteBody(ELte {
                p1: Some($p1),
                p2: Some($p2),
            })),
        }])
    };
    (gt, $p1:expr, $p2:expr) => {
        Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EGtBody(EGt {
                p1: Some($p1),
                p2: Some($p2),
            })),
        }])
    };
    (gte, $p1:expr, $p2:expr) => {
        Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EGteBody(EGte {
                p1: Some($p1),
                p2: Some($p2),
            })),
        }])
    };
    (eq, $p1:expr, $p2:expr) => {
        Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EEqBody(EEq {
                p1: Some($p1),
                p2: Some($p2),
            })),
        }])
    };
    (neq, $p1:expr, $p2:expr) => {
        Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::ENeqBody(ENeq {
                p1: Some($p1),
                p2: Some($p2),
            })),
        }])
    };
}

macro_rules! neg_expr {
    ($p:expr) => {
        Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::ENegBody(ENeg { p: Some($p) })),
        }])
    };
}

macro_rules! setup {
    () => {{
        let (_, reducer) =
            create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
                .await;
        let env: Env<Par> = Env::new();
        (reducer, env)
    }};
}

macro_rules! assert_ok_expr {
    ($reducer:expr, $env:expr, $input:expr, $expected:expr) => {{
        let result = $reducer.eval_expr(&$input, &$env).unwrap();
        assert_eq!(result.exprs, vec![$expected]);
    }};
}

// Changed by DR-128 (bug 11414): the fourth argument is the expected error,
// because the user failures have their own variants.
// macro_rules! assert_err {
//     ($reducer:expr, $env:expr, $input:expr, $msg:expr) => {{
//         let result = $reducer.eval_expr(&$input, &$env);
//         assert!(result.is_err());
//         assert_eq!(
//             result.unwrap_err(),
//             InterpreterError::ReduceError($msg.to_string())
//         );
//     }};
// }
macro_rules! assert_err {
    ($reducer:expr, $env:expr, $input:expr, $expected:expr) => {{
        let result = $reducer.eval_expr(&$input, &$env);
        assert!(result.is_err());
        assert_eq!(result.unwrap_err(), $expected);
    }};
}

macro_rules! assert_err_contains {
    ($reducer:expr, $env:expr, $input:expr, $substr:expr) => {{
        let result = $reducer.eval_expr(&$input, &$env);
        assert!(result.is_err());
        let msg = format!("{}", result.unwrap_err());
        assert!(msg.contains($substr), "Expected '{}' in: {}", $substr, msg);
    }};
}

// ============================================================================
// GDouble (Float)
// ============================================================================

#[tokio::test]
async fn float_arithmetic() {
    let (r, e) = setup!();
    assert_ok_expr!(
        r,
        e,
        binop_expr!(plus, gdouble_par(1.5), gdouble_par(2.25)),
        new_gdouble_expr(3.75)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(minus, gdouble_par(5.0), gdouble_par(3.25)),
        new_gdouble_expr(1.75)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(mult, gdouble_par(3.0), gdouble_par(4.5)),
        new_gdouble_expr(13.5)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(div, gdouble_par(10.0), gdouble_par(4.0)),
        new_gdouble_expr(2.5)
    );
    assert_ok_expr!(r, e, neg_expr!(gdouble_par(3.14)), new_gdouble_expr(-3.14));
    assert_ok_expr!(r, e, neg_expr!(gdouble_par(-2.5)), new_gdouble_expr(2.5));
}

#[tokio::test]
async fn float_division_by_zero_produces_ieee754() {
    let (r, e) = setup!();
    assert_ok_expr!(
        r,
        e,
        binop_expr!(div, gdouble_par(1.0), gdouble_par(0.0)),
        new_gdouble_expr(f64::INFINITY)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(div, gdouble_par(-1.0), gdouble_par(0.0)),
        new_gdouble_expr(f64::NEG_INFINITY)
    );
    let nan_result = r
        .eval_expr(&binop_expr!(div, gdouble_par(0.0), gdouble_par(0.0)), &e)
        .unwrap();
    match &nan_result.exprs[0].expr_instance {
        Some(ExprInstance::GDouble(bits)) => assert!(f64::from_bits(*bits).is_nan()),
        other => panic!("Expected GDouble(NaN), got {:?}", other),
    }
}

#[tokio::test]
async fn float_modulo_rejected() {
    let (r, e) = setup!();
    assert_err!(
        r,
        e,
        binop_expr!(modulo, gdouble_par(5.0), gdouble_par(2.0)),
        // Changed by DR-128 (bug 11414): the expected error, not its text.
        // "Modulus not defined on floating point"
        InterpreterError::OperatorNotDefined {
            op: "%".to_string(),
            other_type: "float".to_string()
        }
    );
}

#[tokio::test]
async fn float_nan_equality() {
    let (r, e) = setup!();
    assert_ok_expr!(
        r,
        e,
        binop_expr!(eq, gdouble_par(f64::NAN), gdouble_par(f64::NAN)),
        new_gbool_expr(false)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(neq, gdouble_par(f64::NAN), gdouble_par(f64::NAN)),
        new_gbool_expr(true)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(eq, gdouble_par(f64::NAN), gdouble_par(42.0)),
        new_gbool_expr(false)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(neq, gdouble_par(42.0), gdouble_par(f64::NAN)),
        new_gbool_expr(true)
    );
}

#[tokio::test]
async fn float_nan_comparisons() {
    let (r, e) = setup!();
    assert_ok_expr!(
        r,
        e,
        binop_expr!(lt, gdouble_par(f64::NAN), gdouble_par(1.0)),
        new_gbool_expr(false)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(gt, gdouble_par(1.0), gdouble_par(f64::NAN)),
        new_gbool_expr(false)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(lte, gdouble_par(f64::NAN), gdouble_par(f64::NAN)),
        new_gbool_expr(false)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(gte, gdouble_par(f64::NAN), gdouble_par(f64::NAN)),
        new_gbool_expr(false)
    );
}

#[tokio::test]
async fn float_ieee754_special_values() {
    let (r, e) = setup!();
    assert_ok_expr!(
        r,
        e,
        binop_expr!(plus, gdouble_par(f64::INFINITY), gdouble_par(1.0)),
        new_gdouble_expr(f64::INFINITY)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(lt, gdouble_par(f64::NEG_INFINITY), gdouble_par(f64::MAX)),
        new_gbool_expr(true)
    );

    // inf - inf = NaN
    let result = r
        .eval_expr(
            &binop_expr!(
                minus,
                gdouble_par(f64::INFINITY),
                gdouble_par(f64::INFINITY)
            ),
            &e,
        )
        .unwrap();
    match &result.exprs[0].expr_instance {
        Some(ExprInstance::GDouble(bits)) => assert!(f64::from_bits(*bits).is_nan()),
        other => panic!("Expected GDouble(NaN), got {:?}", other),
    }

    // -0.0 and 0.0 have different bit patterns in proto
    assert_ok_expr!(
        r,
        e,
        binop_expr!(eq, gdouble_par(-0.0), gdouble_par(0.0)),
        new_gbool_expr(false)
    );
}

#[tokio::test]
async fn float_comparison() {
    let (r, e) = setup!();
    assert_ok_expr!(
        r,
        e,
        binop_expr!(lt, gdouble_par(1.0), gdouble_par(2.0)),
        new_gbool_expr(true)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(gte, gdouble_par(2.0), gdouble_par(2.0)),
        new_gbool_expr(true)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(eq, gdouble_par(3.14), gdouble_par(3.14)),
        new_gbool_expr(true)
    );
}

#[test]
fn float_literals_other_than_f32_and_f64_are_rejected_at_compile_time() {
    for source in [
        r#"new so(`rho:io:stdout`) in { so!(1.0f128) }"#,
        r#"new so(`rho:io:stdout`) in { so!(1.0f32 + 1.0f128) }"#,
        r#"new so(`rho:io:stdout`) in { so!(1e39f32) }"#,
    ] {
        assert!(
            matches!(
                Compiler::source_to_adt(source),
                Err(InterpreterError::NormalizerError(_))
            ),
            "expected NormalizerError for {source}"
        );
    }

    for source in [
        r#"new so(`rho:io:stdout`) in { so!(1.0f64) }"#,
        r#"new so(`rho:io:stdout`) in { so!(1.0) }"#,
        r#"new so(`rho:io:stdout`) in { so!(1.0 + 2.5f64) }"#,
        r#"new so(`rho:io:stdout`) in { so!(1.0f32 + 2.5f32) }"#,
    ] {
        assert!(
            Compiler::source_to_adt(source).is_ok(),
            "expected {source} to compile"
        );
    }
}

#[test]
fn f32_literal_compiles_to_gfloat32() {
    let par = Compiler::source_to_adt("@0!(1.5f32)").unwrap();
    let data = &par.sends[0].data[0];
    assert_eq!(data.exprs, vec![new_gfloat32_expr(1.5)]);
}

// ============================================================================
// GFloat32
// ============================================================================

#[tokio::test]
async fn float32_arithmetic_uses_f32_precision() {
    let (r, e) = setup!();
    assert_ok_expr!(
        r,
        e,
        binop_expr!(plus, gfloat32_par(16777216.0), gfloat32_par(1.0)),
        new_gfloat32_expr(16777216.0)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(plus, gdouble_par(16777216.0), gdouble_par(1.0)),
        new_gdouble_expr(16777217.0)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(plus, gfloat32_par(0.1), gfloat32_par(0.2)),
        new_gfloat32_expr(0.1f32 + 0.2f32)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(minus, gfloat32_par(5.5), gfloat32_par(2.0)),
        new_gfloat32_expr(3.5)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(mult, gfloat32_par(1.5), gfloat32_par(3.0)),
        new_gfloat32_expr(4.5)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(div, gfloat32_par(1.0), gfloat32_par(3.0)),
        new_gfloat32_expr(1.0f32 / 3.0f32)
    );
    assert_ok_expr!(r, e, neg_expr!(gfloat32_par(2.5)), new_gfloat32_expr(-2.5));
    assert_ok_expr!(
        r,
        e,
        binop_expr!(div, gfloat32_par(1.0), gfloat32_par(0.0)),
        new_gfloat32_expr(f32::INFINITY)
    );
}

#[tokio::test]
async fn float32_modulo_rejected() {
    let (r, e) = setup!();
    assert_err!(
        r,
        e,
        binop_expr!(modulo, gfloat32_par(5.0), gfloat32_par(2.0)),
        // Changed by DR-128 (bug 11414): the expected error, not its text.
        // "Modulus not defined on floating point"
        InterpreterError::OperatorNotDefined {
            op: "%".to_string(),
            other_type: "float32".to_string()
        }
    );
}

#[tokio::test]
async fn float32_comparison_and_nan() {
    let (r, e) = setup!();
    assert_ok_expr!(
        r,
        e,
        binop_expr!(lt, gfloat32_par(1.0), gfloat32_par(2.0)),
        new_gbool_expr(true)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(gte, gfloat32_par(2.0), gfloat32_par(2.0)),
        new_gbool_expr(true)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(lt, gfloat32_par(f32::NAN), gfloat32_par(1.0)),
        new_gbool_expr(false)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(eq, gfloat32_par(f32::NAN), gfloat32_par(f32::NAN)),
        new_gbool_expr(false)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(eq, gfloat32_par(1.5), gfloat32_par(1.5)),
        new_gbool_expr(true)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(eq, gfloat32_par(1.5), gdouble_par(1.5)),
        new_gbool_expr(false)
    );
}

#[tokio::test]
async fn float32_and_float64_do_not_mix() {
    let (r, e) = setup!();
    for input in [
        binop_expr!(plus, gfloat32_par(1.0), gdouble_par(1.0)),
        binop_expr!(plus, gdouble_par(1.0), gfloat32_par(1.0)),
        binop_expr!(minus, gfloat32_par(1.0), gdouble_par(1.0)),
        binop_expr!(mult, gfloat32_par(1.0), gdouble_par(1.0)),
        binop_expr!(div, gfloat32_par(1.0), gdouble_par(1.0)),
        binop_expr!(lt, gfloat32_par(1.0), gdouble_par(1.0)),
        binop_expr!(plus, gfloat32_par(1.0), gint_par(1)),
    ] {
        assert!(
            r.eval_expr(&input, &e).is_err(),
            "expected error for {input:?}"
        );
    }
}

// ============================================================================
// BigInt
// ============================================================================

#[tokio::test]
async fn bigint_arithmetic() {
    let (r, e) = setup!();
    let bi = |v: i64| bigint_par(bigint_from_i64(v));
    let bx = |v: i64| new_gbigint_expr(bigint_from_i64(v));

    assert_ok_expr!(r, e, binop_expr!(plus, bi(100), bi(200)), bx(300));
    assert_ok_expr!(r, e, binop_expr!(minus, bi(500), bi(200)), bx(300));
    assert_ok_expr!(r, e, binop_expr!(minus, bi(10), bi(20)), bx(-10));
    assert_ok_expr!(r, e, binop_expr!(mult, bi(7), bi(13)), bx(91));
    assert_ok_expr!(r, e, binop_expr!(div, bi(100), bi(7)), bx(14));
    assert_ok_expr!(r, e, binop_expr!(modulo, bi(100), bi(7)), bx(2));
    assert_ok_expr!(r, e, neg_expr!(bi(42)), bx(-42));
    assert_ok_expr!(r, e, neg_expr!(bi(-99)), bx(99));
    assert_ok_expr!(r, e, binop_expr!(plus, bi(0), bi(5)), bx(5));
    assert_ok_expr!(r, e, binop_expr!(mult, bi(0), bi(5)), bx(0));
}

#[tokio::test]
async fn bigint_errors() {
    let (r, e) = setup!();
    let bi = |v: i64| bigint_par(bigint_from_i64(v));

    // Changed by DR-128 (bug 11414): the expected error, not its text.
    // assert_err!(r, e, binop_expr!(div, bi(10), bi(0)), "Division by zero");
    assert_err!(
        r,
        e,
        binop_expr!(div, bi(10), bi(0)),
        InterpreterError::DivisionByZero("Division by zero".to_string())
    );
    // Changed by DR-128 (bug 11414): the expected error, not its text.
    // assert_err!(r, e, binop_expr!(modulo, bi(10), bi(0)), "Modulo by zero");
    assert_err!(
        r,
        e,
        binop_expr!(modulo, bi(10), bi(0)),
        InterpreterError::DivisionByZero("Modulo by zero".to_string())
    );
}

#[tokio::test]
async fn bigint_comparison() {
    let (r, e) = setup!();
    let bi = |v: i64| bigint_par(bigint_from_i64(v));

    assert_ok_expr!(r, e, binop_expr!(lt, bi(5), bi(10)), new_gbool_expr(true));
    assert_ok_expr!(r, e, binop_expr!(lt, bi(-100), bi(1)), new_gbool_expr(true));
    assert_ok_expr!(r, e, binop_expr!(eq, bi(42), bi(42)), new_gbool_expr(true));
    assert_ok_expr!(r, e, binop_expr!(neq, bi(1), bi(2)), new_gbool_expr(true));
}

// ============================================================================
// BigRat
// ============================================================================

#[tokio::test]
async fn bigrat_arithmetic() {
    let (r, e) = setup!();
    assert_ok_expr!(
        r,
        e,
        binop_expr!(plus, rat(1, 3), rat(1, 6)),
        rat_expr(1, 2)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(minus, rat(3, 4), rat(1, 4)),
        rat_expr(1, 2)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(mult, rat(2, 3), rat(3, 4)),
        rat_expr(1, 2)
    );
    assert_ok_expr!(r, e, binop_expr!(div, rat(1, 2), rat(1, 4)), rat_expr(2, 1));
    assert_ok_expr!(r, e, neg_expr!(rat(3, 4)), rat_expr(-3, 4));
    assert_ok_expr!(
        r,
        e,
        binop_expr!(modulo, rat(7, 3), rat(2, 5)),
        rat_expr(0, 1)
    );
}

#[tokio::test]
async fn bigrat_errors() {
    let (r, e) = setup!();
    assert_err!(
        r,
        e,
        binop_expr!(div, rat(1, 2), rat(0, 1)),
        // Changed by DR-128 (bug 11414): the expected error, not its text.
        // "Division by zero"
        InterpreterError::DivisionByZero("Division by zero".to_string())
    );
    assert_err!(
        r,
        e,
        binop_expr!(modulo, rat(1, 2), rat(0, 1)),
        // Changed by DR-128 (bug 11414): the expected error, not its text.
        // "Modulo by zero"
        InterpreterError::DivisionByZero("Modulo by zero".to_string())
    );
}

#[tokio::test]
async fn bigrat_comparison() {
    let (r, e) = setup!();
    assert_ok_expr!(
        r,
        e,
        binop_expr!(lt, rat(1, 3), rat(1, 2)),
        new_gbool_expr(true)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(gte, rat(3, 4), rat(3, 4)),
        new_gbool_expr(true)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(lt, rat(-1, 2), rat(1, 2)),
        new_gbool_expr(true)
    );
}

// ============================================================================
// FixedPoint
// ============================================================================

#[tokio::test]
async fn fixedpoint_arithmetic() {
    let (r, e) = setup!();
    // 1.50 + 2.25 = 3.75 (scale 2)
    assert_ok_expr!(
        r,
        e,
        binop_expr!(plus, fixed(150, 2), fixed(225, 2)),
        fixed_expr(375, 2)
    );
    // 5.00 - 3.25 = 1.75 (scale 2)
    assert_ok_expr!(
        r,
        e,
        binop_expr!(minus, fixed(500, 2), fixed(325, 2)),
        fixed_expr(175, 2)
    );
    // 1.5 * 2.0 = 3.0 (scale-preserving: (15*20)/10 = 30)
    assert_ok_expr!(
        r,
        e,
        binop_expr!(mult, fixed(15, 1), fixed(20, 1)),
        fixed_expr(30, 1)
    );
    // Precision loss: 0.1 * 0.1 = 0.0 (unscaled: (1*1)/10 = 0, floor)
    assert_ok_expr!(
        r,
        e,
        binop_expr!(mult, fixed(1, 1), fixed(1, 1)),
        fixed_expr(0, 1)
    );
    // 10.0 / 3.0 = 3.3 (shifted integer division, scale preserved)
    assert_ok_expr!(
        r,
        e,
        binop_expr!(div, fixed(100, 1), fixed(30, 1)),
        fixed_expr(33, 1)
    );
    // 10.0 % 3.0 = 1.0 (unscaled: 100 % 30 = 10)
    assert_ok_expr!(
        r,
        e,
        binop_expr!(modulo, fixed(100, 1), fixed(30, 1)),
        fixed_expr(10, 1)
    );
    // Exact division: 6.0 % 3.0 = 0.0
    assert_ok_expr!(
        r,
        e,
        binop_expr!(modulo, fixed(60, 1), fixed(30, 1)),
        fixed_expr(0, 1)
    );
    // Regression: 1.50 % 1.00 = 0.50 (unscaled: 150 % 100 = 50)
    assert_ok_expr!(
        r,
        e,
        binop_expr!(modulo, fixed(150, 2), fixed(100, 2)),
        fixed_expr(50, 2)
    );
    assert_ok_expr!(r, e, neg_expr!(fixed(150, 2)), fixed_expr(-150, 2));
}

#[tokio::test]
async fn fixedpoint_scale_mismatch_errors() {
    let (r, e) = setup!();
    assert_err_contains!(
        r,
        e,
        binop_expr!(plus, fixed(10, 1), fixed(10, 2)),
        "is not defined on FixedPoint(p2)"
    );
    assert_err_contains!(
        r,
        e,
        binop_expr!(minus, fixed(10, 1), fixed(10, 2)),
        "is not defined on FixedPoint(p2)"
    );
    assert_err_contains!(
        r,
        e,
        binop_expr!(mult, fixed(10, 1), fixed(10, 2)),
        "is not defined on FixedPoint(p2)"
    );
    assert_err_contains!(
        r,
        e,
        binop_expr!(div, fixed(10, 1), fixed(10, 2)),
        "is not defined on FixedPoint(p2)"
    );
    assert_err_contains!(
        r,
        e,
        binop_expr!(lt, fixed(10, 1), fixed(10, 2)),
        "is not defined on FixedPoint(p2)"
    );
    assert_err_contains!(
        r,
        e,
        binop_expr!(modulo, fixed(10, 1), fixed(10, 2)),
        "is not defined on FixedPoint(p2)"
    );
}

#[tokio::test]
async fn fixedpoint_division_errors() {
    let (r, e) = setup!();
    assert_err!(
        r,
        e,
        binop_expr!(div, fixed(100, 1), fixed(0, 1)),
        // Changed by DR-128 (bug 11414): the expected error, not its text.
        // "Division by zero"
        InterpreterError::DivisionByZero("Division by zero".to_string())
    );
    assert_err!(
        r,
        e,
        binop_expr!(modulo, fixed(100, 1), fixed(0, 1)),
        // Changed by DR-128 (bug 11414): the expected error, not its text.
        // "Modulo by zero"
        InterpreterError::DivisionByZero("Modulo by zero".to_string())
    );
}

#[tokio::test]
async fn fixedpoint_comparison() {
    let (r, e) = setup!();
    assert_ok_expr!(
        r,
        e,
        binop_expr!(lt, fixed(15, 1), fixed(20, 1)),
        new_gbool_expr(true)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(eq, fixed(150, 2), fixed(150, 2)),
        new_gbool_expr(true)
    );
}

// ============================================================================
// Cross-Type Errors
// ============================================================================

#[tokio::test]
async fn cross_type_errors() {
    let (r, e) = setup!();
    let bi = |v: i64| bigint_par(bigint_from_i64(v));

    assert_err_contains!(
        r,
        e,
        binop_expr!(plus, gint_par(1), gdouble_par(1.0)),
        "is not defined on"
    );
    assert_err_contains!(
        r,
        e,
        binop_expr!(mult, bi(2), rat(1, 2)),
        "is not defined on"
    );
    assert_err_contains!(
        r,
        e,
        binop_expr!(minus, gdouble_par(1.0), bi(1)),
        "is not defined on"
    );
    assert!(r
        .eval_expr(&binop_expr!(lt, gint_par(1), bi(2)), &e)
        .is_err());
    assert!(r
        .eval_expr(&binop_expr!(plus, fixed(10, 1), rat(1, 2)), &e)
        .is_err());
}

// ============================================================================
// Ground Passthrough
// ============================================================================

#[tokio::test]
async fn ground_passthrough() {
    let (r, e) = setup!();
    let bi = |v: i64| bigint_par(bigint_from_i64(v));

    assert_ok_expr!(r, e, gdouble_par(3.14), new_gdouble_expr(3.14));
    assert_ok_expr!(r, e, bi(42), new_gbigint_expr(bigint_from_i64(42)));
    assert_ok_expr!(r, e, rat(3, 4), rat_expr(3, 4));
    assert_ok_expr!(r, e, fixed(150, 2), fixed_expr(150, 2));
}

#[test]
fn integer_literals_with_unsupported_width_or_range_are_rejected_at_compile_time() {
    for source in [
        r#"new so(`rho:io:stdout`) in { so!(1u32 + 1u128) }"#,
        r#"new so(`rho:io:stdout`) in { so!(42i8) }"#,
        r#"new so(`rho:io:stdout`) in { so!(42i16) }"#,
        r#"new so(`rho:io:stdout`) in { so!(42i128) }"#,
        r#"new so(`rho:io:stdout`) in { so!(256u8) }"#,
        r#"new so(`rho:io:stdout`) in { so!(65536u16) }"#,
        r#"new so(`rho:io:stdout`) in { so!(4294967296u32) }"#,
        r#"new so(`rho:io:stdout`) in { so!(2147483648i32) }"#,
        r#"new so(`rho:io:stdout`) in { so!(18446744073709551616u64) }"#,
    ] {
        assert!(
            matches!(
                Compiler::source_to_adt(source),
                Err(InterpreterError::NormalizerError(_))
            ),
            "expected NormalizerError for {source}"
        );
    }

    for source in [
        r#"new so(`rho:io:stdout`) in { so!(1i64) }"#,
        r#"new so(`rho:io:stdout`) in { so!(1 + 1i64) }"#,
        r#"new so(`rho:io:stdout`) in { so!(1u64 + 1u64) }"#,
        r#"new so(`rho:io:stdout`) in { so!(18446744073709551615u64) }"#,
        r#"new so(`rho:io:stdout`) in { so!(1 + 1n) }"#,
        r#"new so(`rho:io:stdout`) in { so!(42i32) }"#,
        r#"new so(`rho:io:stdout`) in { so!(4294967295u32) }"#,
        r#"new so(`rho:io:stdout`) in { so!(65535u16) }"#,
        r#"new so(`rho:io:stdout`) in { so!(255u8) }"#,
    ] {
        assert!(
            Compiler::source_to_adt(source).is_ok(),
            "expected {source} to compile"
        );
    }
}

#[test]
fn sized_int_literals_compile_to_their_own_types() {
    for (source, expected) in [
        ("@0!(42i32)", new_gint32_expr(42)),
        ("@0!(42u32)", new_guint32_expr(42)),
        ("@0!(42u16)", new_guint16_expr(42)),
        ("@0!(42u8)", new_guint8_expr(42)),
    ] {
        let par = Compiler::source_to_adt(source).unwrap();
        assert_eq!(par.sends[0].data[0].exprs, vec![expected], "{source}");
    }
}

// ============================================================================
// GUint64 (UInt64)
// ============================================================================

fn guint64_par(value: u64) -> Par { Par::default().with_exprs(vec![new_guint64_expr(value)]) }

#[tokio::test]
async fn uint64_arithmetic() {
    let (r, e) = setup!();
    let u = guint64_par;

    assert_ok_expr!(r, e, binop_expr!(plus, u(1), u(1)), new_guint64_expr(2));
    assert_ok_expr!(r, e, binop_expr!(minus, u(5), u(3)), new_guint64_expr(2));
    assert_ok_expr!(r, e, binop_expr!(mult, u(6), u(7)), new_guint64_expr(42));
    assert_ok_expr!(r, e, binop_expr!(div, u(7), u(2)), new_guint64_expr(3));
    assert_ok_expr!(r, e, binop_expr!(modulo, u(7), u(2)), new_guint64_expr(1));
    assert_ok_expr!(
        r,
        e,
        binop_expr!(plus, u(i64::MAX as u64), u(1)),
        new_guint64_expr(i64::MAX as u64 + 1)
    );
}

#[tokio::test]
async fn uint64_overflow_wraps_modulo_2_pow_64() {
    let (r, e) = setup!();
    let u = guint64_par;

    assert_ok_expr!(
        r,
        e,
        binop_expr!(plus, u(u64::MAX), u(1)),
        new_guint64_expr(0)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(minus, u(0), u(1)),
        new_guint64_expr(u64::MAX)
    );
    assert_err_contains!(
        r,
        e,
        binop_expr!(mult, u(u64::MAX), u(2)),
        "Arithmetic overflow in multiplication"
    );
}

#[tokio::test]
async fn uint64_division_and_modulo_by_zero() {
    let (r, e) = setup!();
    let u = guint64_par;

    // Changed by DR-128 (bug 11414): the expected error, not its text.
    // assert_err!(r, e, binop_expr!(div, u(1), u(0)), "Division by zero");
    assert_err!(
        r,
        e,
        binop_expr!(div, u(1), u(0)),
        InterpreterError::DivisionByZero("Division by zero".to_string())
    );
    // Changed by DR-128 (bug 11414): the expected error, not its text.
    // assert_err!(r, e, binop_expr!(modulo, u(1), u(0)), "Modulo by zero");
    assert_err!(
        r,
        e,
        binop_expr!(modulo, u(1), u(0)),
        InterpreterError::DivisionByZero("Modulo by zero".to_string())
    );
}

#[tokio::test]
async fn uint64_negation_is_not_defined() {
    let (r, e) = setup!();

    assert_err_contains!(r, e, neg_expr!(guint64_par(1)), "uint64");
}

#[tokio::test]
async fn uint64_comparison_uses_unsigned_order() {
    let (r, e) = setup!();
    let u = guint64_par;

    assert_ok_expr!(r, e, binop_expr!(lt, u(1), u(2)), new_gbool_expr(true));
    assert_ok_expr!(
        r,
        e,
        binop_expr!(gt, u(u64::MAX), u(1)),
        new_gbool_expr(true)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(lte, u(i64::MAX as u64 + 1), u(i64::MAX as u64)),
        new_gbool_expr(false)
    );
    assert_ok_expr!(r, e, binop_expr!(gte, u(3), u(3)), new_gbool_expr(true));
    assert_ok_expr!(r, e, binop_expr!(eq, u(3), u(3)), new_gbool_expr(true));
    assert_ok_expr!(
        r,
        e,
        binop_expr!(neq, u(3), gint_par(3)),
        new_gbool_expr(true)
    );
}

#[tokio::test]
async fn uint64_and_int_do_not_mix() {
    let (r, e) = setup!();
    let u = guint64_par;

    assert!(r
        .eval_expr(&binop_expr!(plus, u(1), gint_par(1)), &e)
        .is_err());
    assert!(r
        .eval_expr(&binop_expr!(minus, gint_par(1), u(1)), &e)
        .is_err());
    assert!(r
        .eval_expr(&binop_expr!(mult, u(1), gint_par(1)), &e)
        .is_err());
    assert!(r
        .eval_expr(&binop_expr!(div, u(1), gint_par(1)), &e)
        .is_err());
    assert!(r
        .eval_expr(&binop_expr!(lt, u(1), gint_par(2)), &e)
        .is_err());
}

// ============================================================================
// GInt32, GUint32, GUint16, GUint8
// ============================================================================

fn gint32_par(value: i32) -> Par { Par::default().with_exprs(vec![new_gint32_expr(value)]) }

fn guint32_par(value: u32) -> Par { Par::default().with_exprs(vec![new_guint32_expr(value)]) }

fn guint16_par(value: u16) -> Par { Par::default().with_exprs(vec![new_guint16_expr(value)]) }

fn guint8_par(value: u8) -> Par { Par::default().with_exprs(vec![new_guint8_expr(value)]) }

#[tokio::test]
async fn sized_int_arithmetic() {
    let (r, e) = setup!();
    assert_ok_expr!(
        r,
        e,
        binop_expr!(plus, gint32_par(-7), gint32_par(3)),
        new_gint32_expr(-4)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(minus, guint32_par(5), guint32_par(3)),
        new_guint32_expr(2)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(mult, guint16_par(6), guint16_par(7)),
        new_guint16_expr(42)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(div, guint8_par(7), guint8_par(2)),
        new_guint8_expr(3)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(modulo, gint32_par(-7), gint32_par(2)),
        new_gint32_expr(-1)
    );
    assert_ok_expr!(r, e, neg_expr!(gint32_par(5)), new_gint32_expr(-5));
}

#[tokio::test]
async fn sized_int_add_and_sub_wrap_at_their_width() {
    let (r, e) = setup!();
    assert_ok_expr!(
        r,
        e,
        binop_expr!(plus, guint8_par(255), guint8_par(1)),
        new_guint8_expr(0)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(minus, guint8_par(0), guint8_par(1)),
        new_guint8_expr(255)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(plus, guint16_par(u16::MAX), guint16_par(1)),
        new_guint16_expr(0)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(plus, guint32_par(u32::MAX), guint32_par(1)),
        new_guint32_expr(0)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(plus, gint32_par(i32::MAX), gint32_par(1)),
        new_gint32_expr(i32::MIN)
    );
}

#[tokio::test]
async fn sized_int_overflow_and_zero_errors() {
    let (r, e) = setup!();
    assert_err_contains!(
        r,
        e,
        binop_expr!(mult, guint8_par(16), guint8_par(16)),
        "Arithmetic overflow"
    );
    assert_err_contains!(
        r,
        e,
        binop_expr!(div, gint32_par(i32::MIN), gint32_par(-1)),
        "Arithmetic overflow"
    );
    assert_err_contains!(
        r,
        e,
        neg_expr!(gint32_par(i32::MIN)),
        "Arithmetic overflow in negation"
    );
    assert_err!(
        r,
        e,
        binop_expr!(div, guint16_par(1), guint16_par(0)),
        // Changed by DR-128 (bug 11414): the expected error, not its text.
        // "Division by zero"
        InterpreterError::DivisionByZero("Division by zero".to_string())
    );
    assert_err!(
        r,
        e,
        binop_expr!(modulo, guint32_par(1), guint32_par(0)),
        // Changed by DR-128 (bug 11414): the expected error, not its text.
        // "Modulo by zero"
        InterpreterError::DivisionByZero("Modulo by zero".to_string())
    );
    assert!(r.eval_expr(&neg_expr!(guint8_par(1)), &e).is_err());
}

#[tokio::test]
async fn sized_int_comparison() {
    let (r, e) = setup!();
    assert_ok_expr!(
        r,
        e,
        binop_expr!(lt, gint32_par(-1), gint32_par(1)),
        new_gbool_expr(true)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(gt, guint32_par(u32::MAX), guint32_par(1)),
        new_gbool_expr(true)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(lte, guint16_par(2), guint16_par(2)),
        new_gbool_expr(true)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(gte, guint8_par(1), guint8_par(2)),
        new_gbool_expr(false)
    );
    assert_ok_expr!(
        r,
        e,
        binop_expr!(eq, guint8_par(1), guint16_par(1)),
        new_gbool_expr(false)
    );
}

#[tokio::test]
async fn sized_int_types_do_not_mix() {
    let (r, e) = setup!();
    for input in [
        binop_expr!(plus, guint32_par(1), guint64_par(1)),
        binop_expr!(plus, gint32_par(1), gint_par(1)),
        binop_expr!(minus, guint8_par(1), guint16_par(1)),
        binop_expr!(mult, guint16_par(1), guint32_par(1)),
        binop_expr!(div, gint32_par(1), guint32_par(1)),
        binop_expr!(modulo, guint8_par(1), gint_par(1)),
        binop_expr!(lt, guint8_par(1), guint16_par(2)),
    ] {
        assert!(
            r.eval_expr(&input, &e).is_err(),
            "expected error for {input:?}"
        );
    }
}

#[tokio::test]
async fn out_of_range_small_uint_is_a_reduce_error() {
    let (r, e) = setup!();
    let bad_u8 = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::GUint8(256)),
    }]);
    assert_err_contains!(
        r,
        e,
        binop_expr!(plus, bad_u8, guint8_par(1)),
        "out of range for u8"
    );
}

// ============================================================================
// Type-connective patterns (source-level round-trip through parser + normalizer)
// ============================================================================

#[test]
fn type_connective_patterns_parse_for_every_numeric_type() {
    // Each source uses the type connective in pattern position (as a match
    // case pattern, which accepts arbitrary spatial patterns including
    // connectives). Compile-time success here means the parser recognizes
    // the keyword and the normalizer maps it to the corresponding
    // ConnectiveInstance variant. Runtime semantics are covered by the
    // matcher tests.
    for keyword in [
        "Int",
        "Int64",
        "Int32",
        "UInt64",
        "UInt32",
        "UInt16",
        "UInt8",
        "Float64",
        "Float32",
        "BigInt",
        "BigRat",
        "Bool",
        "String",
        "Uri",
        "ByteArray",
    ] {
        let source = format!("match 1 {{ {keyword} => Nil _ => Nil }}");
        assert!(
            Compiler::source_to_adt(&source).is_ok(),
            "expected {keyword} to parse and normalize: {source}"
        );
    }
}

#[test]
fn int_and_int64_normalize_to_the_same_connective() {
    use models::rhoapi::connective::ConnectiveInstance;
    use models::rhoapi::Par;

    fn case_pattern(par: &Par) -> &Par {
        // Compiler emits the match tree; the first case's pattern sits at
        // matches[0].cases[0].pattern.
        par.matches[0].cases[0].pattern.as_ref().unwrap()
    }

    let int_par = Compiler::source_to_adt("match 1 { Int => Nil _ => Nil }").unwrap();
    let int64_par = Compiler::source_to_adt("match 1 { Int64 => Nil _ => Nil }").unwrap();

    let int_case_pat = case_pattern(&int_par);
    let int64_case_pat = case_pattern(&int64_par);

    assert_eq!(int_case_pat.connectives.len(), 1);
    assert_eq!(int64_case_pat.connectives.len(), 1);
    assert!(matches!(
        int_case_pat.connectives[0].connective_instance,
        Some(ConnectiveInstance::ConnInt(_))
    ));
    assert!(matches!(
        int64_case_pat.connectives[0].connective_instance,
        Some(ConnectiveInstance::ConnInt(_))
    ));
}

#[test]
fn fixed_point_pattern_parses_in_all_three_forms() {
    use models::rhoapi::connective::ConnectiveInstance;

    // Bare FixedPoint
    let bare = Compiler::source_to_adt("match 1 { FixedPoint => Nil _ => Nil }").unwrap();
    let pat = bare.matches[0].cases[0].pattern.as_ref().unwrap();
    assert_eq!(pat.connectives.len(), 1);
    assert!(matches!(
        pat.connectives[0].connective_instance,
        Some(ConnectiveInstance::ConnFixedPointBody(_))
    ));

    // FixedPoint(2) — exact scale literal
    let exact = Compiler::source_to_adt("match 1 { FixedPoint(2) => Nil _ => Nil }").unwrap();
    let pat = exact.matches[0].cases[0].pattern.as_ref().unwrap();
    assert_eq!(pat.connectives.len(), 1);
    if let Some(ConnectiveInstance::ConnFixedPointBody(body)) =
        &pat.connectives[0].connective_instance
    {
        let scale = body.scale.as_ref().unwrap();
        assert_eq!(scale.exprs.len(), 1);
    } else {
        panic!("expected ConnFixedPointBody");
    }

    // FixedPoint(_) — explicit wildcard
    let wild = Compiler::source_to_adt("match 1 { FixedPoint(_) => Nil _ => Nil }").unwrap();
    let pat = wild.matches[0].cases[0].pattern.as_ref().unwrap();
    assert_eq!(pat.connectives.len(), 1);
    assert!(matches!(
        pat.connectives[0].connective_instance,
        Some(ConnectiveInstance::ConnFixedPointBody(_))
    ));
}
