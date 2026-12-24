use models::rhoapi::expr::ExprInstance;
use models::rhoapi::{EList, Expr};
use models::rust::utils::union;

use super::accounting::costs::{
    bigint_division_cost, bigint_modulo_cost, bigint_multiplication_cost, bigint_negation_cost,
    bigint_subtraction_cost, bigint_sum_cost, bigrat_division_cost, bigrat_multiplication_cost,
    bigrat_negation_cost, bigrat_subtraction_cost, bigrat_sum_cost, byte_array_append_cost, division_cost, list_append_cost, modulo_cost,
    multiplication_cost, string_append_cost, subtraction_cost, sum_cost, Cost,
};
use super::errors::InterpreterError;
use super::reduce::{
    add_big_rationals, add_twos_complement, divide_big_rationals, divide_fixed_points,
    divide_twos_complement, eval_sized_int_op, get_type, is_sized_int_pair, is_zero_twos_complement,
    make_bigint_expr, make_bigrat_expr, make_fixedpoint_expr, modulo_twos_complement,
    multiply_big_rationals, multiply_fixed_points, multiply_twos_complement,
    negate_twos_complement, subtract_big_rationals, subtract_twos_complement, SizedIntOp,
};
use super::rho_type::{bigint_to_bytes, bytes_to_bigint};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operator {
    Plus,
    Minus,
    Mult,
    Div,
    Mod,
    PlusPlus,
}

impl Operator {
    pub const ALL: [Operator; 6] = [
        Operator::Plus,
        Operator::Minus,
        Operator::Mult,
        Operator::Div,
        Operator::Mod,
        Operator::PlusPlus,
    ];

    pub fn written(self) -> &'static str {
        match self {
            Operator::Plus => "+",
            Operator::Minus => "-",
            Operator::Mult => "*",
            Operator::Div => "/",
            Operator::Mod => "%",
            Operator::PlusPlus => "++",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Operated {
    Value(Expr),
    ByMethod(ExprInstance, ExprInstance),
}

pub fn by_method(operator: Operator, left: &ExprInstance, right: &ExprInstance) -> bool {
    matches!(
        (operator, left, right),
        (Operator::Plus, ExprInstance::ESetBody(_), _)
            | (Operator::Minus, ExprInstance::EMapBody(_) | ExprInstance::ESetBody(_), _)
            | (Operator::PlusPlus, ExprInstance::EMapBody(_), ExprInstance::EMapBody(_))
            | (Operator::PlusPlus, ExprInstance::ESetBody(_), ExprInstance::ESetBody(_))
    )
}

pub fn operate<F>(
    operator: Operator,
    left: ExprInstance,
    right: ExprInstance,
    charge: F,
) -> Result<Operated, InterpreterError>
where F: FnMut(Cost) -> Result<(), InterpreterError> {
    if by_method(operator, &left, &right) {
        return Ok(Operated::ByMethod(left, right));
    }
    let value = match operator {
        Operator::Plus => added(left, right, charge),
        Operator::Minus => subtracted(left, right, charge),
        Operator::Mult => multiplied(left, right, charge),
        Operator::Div => divided(left, right, charge),
        Operator::Mod => remainder(left, right, charge),
        Operator::PlusPlus => concatenated(left, right, charge),
    }?;
    Ok(Operated::Value(value))
}

pub fn negate<F>(value: ExprInstance, mut charge: F) -> Result<Expr, InterpreterError>
where F: FnMut(Cost) -> Result<(), InterpreterError> {
    match value {
        ExprInstance::GInt(i) => {
            let result = i.checked_neg().ok_or_else(|| {
                InterpreterError::ReduceError(
                    "Arithmetic overflow in negation".to_string(),
                )
            })?;
            Ok(Expr {
                expr_instance: Some(ExprInstance::GInt(result)),
            })
        }
        ExprInstance::GInt32(i) => {
            let result = i.checked_neg().ok_or_else(|| {
                InterpreterError::ReduceError(
                    "Arithmetic overflow in negation".to_string(),
                )
            })?;
            Ok(Expr {
                expr_instance: Some(ExprInstance::GInt32(result)),
            })
        }
        ExprInstance::GDouble(bits) => {
            let f = f64::from_bits(bits);
            Ok(Expr {
                expr_instance: Some(ExprInstance::GDouble((-f).to_bits())),
            })
        }
        ExprInstance::GFloat32(bits) => {
            let f = f32::from_bits(bits);
            Ok(Expr {
                expr_instance: Some(ExprInstance::GFloat32((-f).to_bits())),
            })
        }
        ExprInstance::GBigInt(bytes) => {
            charge(bigint_negation_cost(bytes.len()))?;
            make_bigint_expr(negate_twos_complement(&bytes), "negation")
        }
        ExprInstance::GBigRat(rat) => {
            charge(bigrat_negation_cost(rat.numerator.len()))?;
            make_bigrat_expr(
                models::rhoapi::GBigRational {
                    numerator: negate_twos_complement(&rat.numerator),
                    denominator: rat.denominator,
                },
                "negation",
            )
        }
        ExprInstance::GFixedPoint(fp) => {
            charge(bigint_negation_cost(fp.unscaled.len()))?;
            make_fixedpoint_expr(
                models::rhoapi::GFixedPoint {
                    unscaled: negate_twos_complement(&fp.unscaled),
                    scale: fp.scale,
                },
                "negation",
            )
        }
        other => Err(InterpreterError::OperatorNotDefined {
            op: "neg".to_string(),
            other_type: get_type(other),
        }),
    }
}

pub fn wraps(operator: Operator, left: &ExprInstance, right: &ExprInstance) -> bool {
    let outside = |left: i128, right: i128, least: i128, greatest: i128| {
        let exact = match operator {
            Operator::Plus => left + right,
            Operator::Minus => left - right,
            _ => return false,
        };
        exact < least || exact > greatest
    };
    match (left, right) {
        (ExprInstance::GInt(a), ExprInstance::GInt(b)) => {
            outside(i128::from(*a), i128::from(*b), i128::from(i64::MIN), i128::from(i64::MAX))
        }
        (ExprInstance::GInt32(a), ExprInstance::GInt32(b)) => {
            outside(i128::from(*a), i128::from(*b), i128::from(i32::MIN), i128::from(i32::MAX))
        }
        (ExprInstance::GUint64(a), ExprInstance::GUint64(b)) => {
            outside(i128::from(*a), i128::from(*b), 0, i128::from(u64::MAX))
        }
        (ExprInstance::GUint32(a), ExprInstance::GUint32(b)) => {
            outside(i128::from(*a), i128::from(*b), 0, i128::from(u32::MAX))
        }
        (ExprInstance::GUint16(a), ExprInstance::GUint16(b)) => {
            outside(i128::from(*a), i128::from(*b), 0, i128::from(u16::MAX))
        }
        (ExprInstance::GUint8(a), ExprInstance::GUint8(b)) => {
            outside(i128::from(*a), i128::from(*b), 0, i128::from(u8::MAX))
        }
        _ => false,
    }
}

pub fn not_a_number(value: &ExprInstance) -> bool {
    match value {
        ExprInstance::GDouble(bits) => f64::from_bits(*bits).is_nan(),
        ExprInstance::GFloat32(bits) => f32::from_bits(*bits).is_nan(),
        _ => false,
    }
}

fn added<F>(
    left: ExprInstance,
    right: ExprInstance,
    mut charge: F,
) -> Result<Expr, InterpreterError>
where F: FnMut(Cost) -> Result<(), InterpreterError> {
    {
        let (lhs, rhs) = (&left, &right);
        if is_sized_int_pair(lhs, rhs) {
            charge(sum_cost())?;
            return Ok(Expr {
                expr_instance: Some(eval_sized_int_op(SizedIntOp::Add, lhs, rhs)?),
            });
        }
    }

    match (left, right) {
        (ExprInstance::GInt(lhs), ExprInstance::GInt(rhs)) => {
            charge(sum_cost())?;
            Ok(Expr {
                expr_instance: Some(ExprInstance::GInt(lhs.wrapping_add(rhs))),
            })
        }

        (ExprInstance::GDouble(d1), ExprInstance::GDouble(d2)) => {
            charge(sum_cost())?;
            let result = f64::from_bits(d1) + f64::from_bits(d2);
            Ok(Expr {
                expr_instance: Some(ExprInstance::GDouble(result.to_bits())),
            })
        }

        (ExprInstance::GFloat32(d1), ExprInstance::GFloat32(d2)) => {
            charge(sum_cost())?;
            let result = f32::from_bits(d1) + f32::from_bits(d2);
            Ok(Expr {
                expr_instance: Some(ExprInstance::GFloat32(result.to_bits())),
            })
        }

        (ExprInstance::GBigInt(b1), ExprInstance::GBigInt(b2)) => {
            charge(bigint_sum_cost(b1.len(), b2.len()))?;
            make_bigint_expr(add_twos_complement(&b1, &b2), "+")
        }

        (ExprInstance::GBigRat(r1), ExprInstance::GBigRat(r2)) => {
            charge(bigrat_sum_cost(
                r1.numerator.len(),
                r1.denominator.len(),
                r2.numerator.len(),
                r2.denominator.len(),
            ))?;
            make_bigrat_expr(add_big_rationals(&r1, &r2), "+")
        }

        (ExprInstance::GFixedPoint(fp1), ExprInstance::GFixedPoint(fp2)) => {
            if fp1.scale != fp2.scale {
                return Err(InterpreterError::OperatorExpectedError {
                    op: "+".to_string(),
                    expected: format!("FixedPoint(p{})", fp1.scale),
                    other_type: format!("FixedPoint(p{})", fp2.scale),
                });
            }
            charge(bigint_sum_cost(fp1.unscaled.len(), fp2.unscaled.len()))?;
            make_fixedpoint_expr(
                models::rhoapi::GFixedPoint {
                    unscaled: add_twos_complement(&fp1.unscaled, &fp2.unscaled),
                    scale: fp1.scale,
                },
                "+",
            )
        }

        (ExprInstance::GInt(_), other)
        | (ExprInstance::GUint64(_), other)
        | (ExprInstance::GInt32(_), other)
        | (ExprInstance::GUint32(_), other)
        | (ExprInstance::GUint16(_), other)
        | (ExprInstance::GUint8(_), other)
        | (ExprInstance::GDouble(_), other)
        | (ExprInstance::GFloat32(_), other)
        | (ExprInstance::GBigInt(_), other)
        | (ExprInstance::GBigRat(_), other)
        | (ExprInstance::GFixedPoint(_), other) => {
            Err(InterpreterError::OperatorExpectedError {
                op: "+".to_string(),
                expected: "matching numeric types".to_string(),
                other_type: get_type(other),
            })
        }

        (other, _) => Err(InterpreterError::OperatorNotDefined {
            op: "+".to_string(),
            other_type: get_type(other),
        }),
    }
}

fn subtracted<F>(
    left: ExprInstance,
    right: ExprInstance,
    mut charge: F,
) -> Result<Expr, InterpreterError>
where F: FnMut(Cost) -> Result<(), InterpreterError> {
    {
        let (lhs, rhs) = (&left, &right);
        if is_sized_int_pair(lhs, rhs) {
            charge(subtraction_cost())?;
            return Ok(Expr {
                expr_instance: Some(eval_sized_int_op(SizedIntOp::Sub, lhs, rhs)?),
            });
        }
    }

    match (left, right) {
        (ExprInstance::GInt(lhs), ExprInstance::GInt(rhs)) => {
            charge(subtraction_cost())?;
            Ok(Expr {
                expr_instance: Some(ExprInstance::GInt(lhs.wrapping_sub(rhs))),
            })
        }

        (ExprInstance::GDouble(d1), ExprInstance::GDouble(d2)) => {
            charge(subtraction_cost())?;
            let result = f64::from_bits(d1) - f64::from_bits(d2);
            Ok(Expr {
                expr_instance: Some(ExprInstance::GDouble(result.to_bits())),
            })
        }

        (ExprInstance::GFloat32(d1), ExprInstance::GFloat32(d2)) => {
            charge(subtraction_cost())?;
            let result = f32::from_bits(d1) - f32::from_bits(d2);
            Ok(Expr {
                expr_instance: Some(ExprInstance::GFloat32(result.to_bits())),
            })
        }

        (ExprInstance::GBigInt(b1), ExprInstance::GBigInt(b2)) => {
            charge(bigint_subtraction_cost(b1.len(), b2.len()))?;
            make_bigint_expr(subtract_twos_complement(&b1, &b2), "-")
        }

        (ExprInstance::GBigRat(r1), ExprInstance::GBigRat(r2)) => {
            charge(bigrat_subtraction_cost(
                r1.numerator.len(),
                r1.denominator.len(),
                r2.numerator.len(),
                r2.denominator.len(),
            ))?;
            make_bigrat_expr(subtract_big_rationals(&r1, &r2), "-")
        }

        (ExprInstance::GFixedPoint(fp1), ExprInstance::GFixedPoint(fp2)) => {
            if fp1.scale != fp2.scale {
                return Err(InterpreterError::OperatorExpectedError {
                    op: "-".to_string(),
                    expected: format!("FixedPoint(p{})", fp1.scale),
                    other_type: format!("FixedPoint(p{})", fp2.scale),
                });
            }
            charge(bigint_subtraction_cost(
                fp1.unscaled.len(),
                fp2.unscaled.len(),
            ))?;
            make_fixedpoint_expr(
                models::rhoapi::GFixedPoint {
                    unscaled: subtract_twos_complement(
                        &fp1.unscaled,
                        &fp2.unscaled,
                    ),
                    scale: fp1.scale,
                },
                "-",
            )
        }

        (ExprInstance::GInt(_), other)
        | (ExprInstance::GUint64(_), other)
        | (ExprInstance::GInt32(_), other)
        | (ExprInstance::GUint32(_), other)
        | (ExprInstance::GUint16(_), other)
        | (ExprInstance::GUint8(_), other)
        | (ExprInstance::GDouble(_), other)
        | (ExprInstance::GFloat32(_), other)
        | (ExprInstance::GBigInt(_), other)
        | (ExprInstance::GBigRat(_), other)
        | (ExprInstance::GFixedPoint(_), other) => {
            Err(InterpreterError::OperatorExpectedError {
                op: "-".to_string(),
                expected: "matching numeric types".to_string(),
                other_type: get_type(other),
            })
        }

        (other, _) => Err(InterpreterError::OperatorNotDefined {
            op: "-".to_string(),
            other_type: get_type(other),
        }),
    }
}

fn multiplied<F>(
    left: ExprInstance,
    right: ExprInstance,
    mut charge: F,
) -> Result<Expr, InterpreterError>
where F: FnMut(Cost) -> Result<(), InterpreterError> {
    {
        let (lhs, rhs) = (&left, &right);
        if is_sized_int_pair(lhs, rhs) {
            charge(multiplication_cost())?;
            return Ok(Expr {
                expr_instance: Some(eval_sized_int_op(SizedIntOp::Mul, lhs, rhs)?),
            });
        }
    }

    match (left, right) {
        (ExprInstance::GInt(lhs), ExprInstance::GInt(rhs)) => {
            charge(multiplication_cost())?;
            let result = lhs.checked_mul(rhs).ok_or_else(|| {
                InterpreterError::ReduceError(format!(
                    "Arithmetic overflow in multiplication: {} * {}",
                    lhs, rhs
                ))
            })?;
            Ok(Expr {
                expr_instance: Some(ExprInstance::GInt(result)),
            })
        }
        (ExprInstance::GDouble(d1), ExprInstance::GDouble(d2)) => {
            charge(multiplication_cost())?;
            let result = f64::from_bits(d1) * f64::from_bits(d2);
            Ok(Expr {
                expr_instance: Some(ExprInstance::GDouble(result.to_bits())),
            })
        }
        (ExprInstance::GFloat32(d1), ExprInstance::GFloat32(d2)) => {
            charge(multiplication_cost())?;
            let result = f32::from_bits(d1) * f32::from_bits(d2);
            Ok(Expr {
                expr_instance: Some(ExprInstance::GFloat32(result.to_bits())),
            })
        }
        (ExprInstance::GBigInt(b1), ExprInstance::GBigInt(b2)) => {
            charge(bigint_multiplication_cost(b1.len(), b2.len()))?;
            make_bigint_expr(multiply_twos_complement(&b1, &b2), "multiplication")
        }
        (ExprInstance::GBigRat(r1), ExprInstance::GBigRat(r2)) => {
            charge(bigrat_multiplication_cost(
                r1.numerator.len(),
                r1.denominator.len(),
                r2.numerator.len(),
                r2.denominator.len(),
            ))?;
            make_bigrat_expr(multiply_big_rationals(&r1, &r2), "multiplication")
        }
        (ExprInstance::GFixedPoint(fp1), ExprInstance::GFixedPoint(fp2)) => {
            if fp1.scale != fp2.scale {
                return Err(InterpreterError::OperatorExpectedError {
                    op: "*".to_string(),
                    expected: format!("FixedPoint(p{})", fp1.scale),
                    other_type: format!("FixedPoint(p{})", fp2.scale),
                });
            }
            charge(bigint_multiplication_cost(
                fp1.unscaled.len(),
                fp2.unscaled.len(),
            ))?;
            make_fixedpoint_expr(
                multiply_fixed_points(&fp1, &fp2),
                "multiplication",
            )
        }
        (lhs, rhs) => {
            let lhs_type = get_type(lhs);
            let rhs_type = get_type(rhs);
            if lhs_type == rhs_type {
                Err(InterpreterError::OperatorNotDefined {
                    op: "*".to_string(),
                    other_type: lhs_type,
                })
            } else {
                Err(InterpreterError::OperatorExpectedError {
                    op: "*".to_string(),
                    expected: lhs_type,
                    other_type: rhs_type,
                })
            }
        }
    }
}

fn divided<F>(
    left: ExprInstance,
    right: ExprInstance,
    mut charge: F,
) -> Result<Expr, InterpreterError>
where F: FnMut(Cost) -> Result<(), InterpreterError> {
    {
        let (lhs, rhs) = (&left, &right);
        if is_sized_int_pair(lhs, rhs) {
            charge(division_cost())?;
            return Ok(Expr {
                expr_instance: Some(eval_sized_int_op(SizedIntOp::Div, lhs, rhs)?),
            });
        }
    }

    match (left, right) {
        (ExprInstance::GInt(lhs), ExprInstance::GInt(rhs)) => {
            charge(division_cost())?;
            if rhs == 0 {
                return Err(InterpreterError::ReduceError(
                    "Division by zero".to_string(),
                ));
            }
            if lhs == i64::MIN && rhs == -1 {
                return Err(InterpreterError::ReduceError(
                    "Arithmetic overflow in division".to_string(),
                ));
            }
            Ok(Expr {
                expr_instance: Some(ExprInstance::GInt(lhs / rhs)),
            })
        }
        (ExprInstance::GDouble(d1), ExprInstance::GDouble(d2)) => {
            charge(division_cost())?;
            let result = f64::from_bits(d1) / f64::from_bits(d2);
            Ok(Expr {
                expr_instance: Some(ExprInstance::GDouble(result.to_bits())),
            })
        }
        (ExprInstance::GFloat32(d1), ExprInstance::GFloat32(d2)) => {
            charge(division_cost())?;
            let result = f32::from_bits(d1) / f32::from_bits(d2);
            Ok(Expr {
                expr_instance: Some(ExprInstance::GFloat32(result.to_bits())),
            })
        }
        (ExprInstance::GBigInt(b1), ExprInstance::GBigInt(b2)) => {
            charge(bigint_division_cost(b1.len(), b2.len()))?;
            if is_zero_twos_complement(&b2) {
                return Err(InterpreterError::ReduceError(
                    "Division by zero".to_string(),
                ));
            }
            make_bigint_expr(divide_twos_complement(&b1, &b2), "division")
        }
        (ExprInstance::GBigRat(r1), ExprInstance::GBigRat(r2)) => {
            charge(bigrat_division_cost(
                r1.numerator.len(),
                r1.denominator.len(),
                r2.numerator.len(),
                r2.denominator.len(),
            ))?;
            if is_zero_twos_complement(&r2.numerator) {
                return Err(InterpreterError::ReduceError(
                    "Division by zero".to_string(),
                ));
            }
            make_bigrat_expr(divide_big_rationals(&r1, &r2), "division")
        }
        (ExprInstance::GFixedPoint(fp1), ExprInstance::GFixedPoint(fp2)) => {
            if fp1.scale != fp2.scale {
                return Err(InterpreterError::OperatorExpectedError {
                    op: "/".to_string(),
                    expected: format!("FixedPoint(p{})", fp1.scale),
                    other_type: format!("FixedPoint(p{})", fp2.scale),
                });
            }
            charge(bigint_division_cost(
                fp1.unscaled.len(),
                fp2.unscaled.len(),
            ))?;
            if is_zero_twos_complement(&fp2.unscaled) {
                return Err(InterpreterError::ReduceError(
                    "Division by zero".to_string(),
                ));
            }
            make_fixedpoint_expr(divide_fixed_points(&fp1, &fp2), "division")
        }
        (lhs, rhs) => {
            let lhs_type = get_type(lhs);
            let rhs_type = get_type(rhs);
            if lhs_type == rhs_type {
                Err(InterpreterError::OperatorNotDefined {
                    op: "/".to_string(),
                    other_type: lhs_type,
                })
            } else {
                Err(InterpreterError::OperatorExpectedError {
                    op: "/".to_string(),
                    expected: lhs_type,
                    other_type: rhs_type,
                })
            }
        }
    }
}

fn remainder<F>(
    left: ExprInstance,
    right: ExprInstance,
    mut charge: F,
) -> Result<Expr, InterpreterError>
where F: FnMut(Cost) -> Result<(), InterpreterError> {
    {
        let (lhs, rhs) = (&left, &right);
        if is_sized_int_pair(lhs, rhs) {
            charge(modulo_cost())?;
            return Ok(Expr {
                expr_instance: Some(eval_sized_int_op(SizedIntOp::Mod, lhs, rhs)?),
            });
        }
    }

    match (left, right) {
        (ExprInstance::GInt(lhs), ExprInstance::GInt(rhs)) => {
            charge(modulo_cost())?;
            if rhs == 0 {
                return Err(InterpreterError::ReduceError(
                    "Modulo by zero".to_string(),
                ));
            }
            if lhs == i64::MIN && rhs == -1 {
                return Err(InterpreterError::ReduceError(
                    "Arithmetic overflow in modulo".to_string(),
                ));
            }
            Ok(Expr {
                expr_instance: Some(ExprInstance::GInt(lhs % rhs)),
            })
        }
        (ExprInstance::GDouble(_), ExprInstance::GDouble(_))
        | (ExprInstance::GFloat32(_), ExprInstance::GFloat32(_)) => {
            Err(InterpreterError::ReduceError(
                "Modulus not defined on floating point".to_string(),
            ))
        }
        (ExprInstance::GBigInt(b1), ExprInstance::GBigInt(b2)) => {
            charge(bigint_modulo_cost(b1.len(), b2.len()))?;
            if is_zero_twos_complement(&b2) {
                return Err(InterpreterError::ReduceError(
                    "Modulo by zero".to_string(),
                ));
            }
            make_bigint_expr(modulo_twos_complement(&b1, &b2), "%")
        }
        (ExprInstance::GBigRat(_), ExprInstance::GBigRat(r2)) => {
            if is_zero_twos_complement(&r2.numerator) {
                return Err(InterpreterError::ReduceError(
                    "Modulo by zero".to_string(),
                ));
            }
            Ok(Expr {
                expr_instance: Some(ExprInstance::GBigRat(
                    models::rhoapi::GBigRational {
                        numerator: vec![0],
                        denominator: vec![1],
                    },
                )),
            })
        }
        (ExprInstance::GFixedPoint(fp1), ExprInstance::GFixedPoint(fp2)) => {
            if fp1.scale != fp2.scale {
                return Err(InterpreterError::OperatorExpectedError {
                    op: "%".to_string(),
                    expected: format!("FixedPoint(p{})", fp1.scale),
                    other_type: format!("FixedPoint(p{})", fp2.scale),
                });
            }
            charge(bigint_modulo_cost(
                fp1.unscaled.len(),
                fp2.unscaled.len(),
            ))?;
            if is_zero_twos_complement(&fp2.unscaled) {
                return Err(InterpreterError::ReduceError(
                    "Modulo by zero".to_string(),
                ));
            }
            let ua = bytes_to_bigint(&fp1.unscaled);
            let ub = bytes_to_bigint(&fp2.unscaled);
            let remainder = &ua % &ub;
            make_fixedpoint_expr(
                models::rhoapi::GFixedPoint {
                    unscaled: bigint_to_bytes(&remainder),
                    scale: fp1.scale,
                },
                "%",
            )
        }
        (lhs, rhs) => {
            let lhs_type = get_type(lhs);
            let rhs_type = get_type(rhs);
            if lhs_type == rhs_type {
                Err(InterpreterError::OperatorNotDefined {
                    op: "%".to_string(),
                    other_type: lhs_type,
                })
            } else {
                Err(InterpreterError::OperatorExpectedError {
                    op: "%".to_string(),
                    expected: lhs_type,
                    other_type: rhs_type,
                })
            }
        }
    }
}

fn concatenated<F>(
    left: ExprInstance,
    right: ExprInstance,
    mut charge: F,
) -> Result<Expr, InterpreterError>
where F: FnMut(Cost) -> Result<(), InterpreterError> {
    match (left, right) {
        (ExprInstance::GString(lhs), ExprInstance::GString(rhs)) => {
            charge(string_append_cost(lhs.len() as i64, rhs.len() as i64))?;
            Ok(Expr {
                expr_instance: Some(ExprInstance::GString(lhs + &rhs)),
            })
        }

        (ExprInstance::GByteArray(lhs), ExprInstance::GByteArray(rhs)) => {
            charge(byte_array_append_cost(lhs.len(), rhs.len()))?;
            Ok(Expr {
                expr_instance: Some(ExprInstance::GByteArray(
                    lhs.into_iter().chain(rhs.into_iter()).collect(),
                )),
            })
        }

        (ExprInstance::EListBody(lhs), ExprInstance::EListBody(rhs)) => {
            charge(list_append_cost(lhs.ps.len()))?;
            Ok(Expr {
                expr_instance: Some(ExprInstance::EListBody(EList {
                    ps: lhs.ps.into_iter().chain(rhs.ps.into_iter()).collect(),
                    locally_free: union(lhs.locally_free, rhs.locally_free),
                    connective_used: lhs.connective_used || rhs.connective_used,
                    remainder: None,
                })),
            })
        }

        (ExprInstance::GString(_), other) => {
            Err(InterpreterError::OperatorExpectedError {
                op: "++".to_string(),
                expected: String::from("String"),
                other_type: get_type(other),
            })
        }

        (ExprInstance::EListBody(_), other) => {
            Err(InterpreterError::OperatorExpectedError {
                op: "++".to_string(),
                expected: String::from("List"),
                other_type: get_type(other),
            })
        }

        (ExprInstance::EMapBody(_), other) => {
            Err(InterpreterError::OperatorExpectedError {
                op: "++".to_string(),
                expected: String::from("Map"),
                other_type: get_type(other),
            })
        }

        (ExprInstance::ESetBody(_), other) => {
            Err(InterpreterError::OperatorExpectedError {
                op: "++".to_string(),
                expected: String::from("Set"),
                other_type: get_type(other),
            })
        }

        (other, _) => Err(InterpreterError::OperatorNotDefined {
            op: String::from("++"),
            other_type: get_type(other),
        }),
    }
}
