use std::cmp::Ordering;

use models::rhoapi::expr::ExprInstance;
use models::rhoapi::{Expr, Par};

use super::accounting::costs::{
    bigint_comparison_cost, bigrat_comparison_cost, comparison_cost, equality_check_cost,
    string_comparison_cost, Cost,
};
use super::errors::InterpreterError;
use super::reduce::{
    compare_big_rationals, compare_fixed_points, compare_twos_complement_bytes,
    par_contains_nan_double,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Comparator {
    Lt,
    Lte,
    Gt,
    Gte,
    Eq,
    Neq,
}

impl Comparator {
    pub const ALL: [Comparator; 6] = [
        Comparator::Lt,
        Comparator::Lte,
        Comparator::Gt,
        Comparator::Gte,
        Comparator::Eq,
        Comparator::Neq,
    ];

    pub fn written(self) -> &'static str {
        match self {
            Comparator::Lt => "<",
            Comparator::Lte => "<=",
            Comparator::Gt => ">",
            Comparator::Gte => ">=",
            Comparator::Eq => "==",
            Comparator::Neq => "!=",
        }
    }

    pub fn orders(self) -> bool { !matches!(self, Comparator::Eq | Comparator::Neq) }

    fn holds(self, order: Ordering) -> bool {
        match self {
            Comparator::Lt => order == Ordering::Less,
            Comparator::Lte => order != Ordering::Greater,
            Comparator::Gt => order == Ordering::Greater,
            Comparator::Gte => order != Ordering::Less,
            Comparator::Eq => order == Ordering::Equal,
            Comparator::Neq => order != Ordering::Equal,
        }
    }
}

fn sign(compared: i32) -> Ordering { compared.cmp(&0) }

pub fn ordered<F>(
    comparator: Comparator,
    left: &ExprInstance,
    right: &ExprInstance,
    mut charge: F,
) -> Result<bool, InterpreterError>
where
    F: FnMut(Cost) -> Result<(), InterpreterError>,
{
    let order = match (left, right) {
        (ExprInstance::GBool(a), ExprInstance::GBool(b)) => {
            charge(comparison_cost())?;
            a.cmp(b)
        }
        (ExprInstance::GInt(a), ExprInstance::GInt(b)) => {
            charge(comparison_cost())?;
            a.cmp(b)
        }
        (ExprInstance::GUint64(a), ExprInstance::GUint64(b)) => {
            charge(comparison_cost())?;
            a.cmp(b)
        }
        (ExprInstance::GInt32(a), ExprInstance::GInt32(b)) => {
            charge(comparison_cost())?;
            a.cmp(b)
        }
        (ExprInstance::GUint32(a), ExprInstance::GUint32(b)) => {
            charge(comparison_cost())?;
            a.cmp(b)
        }
        (ExprInstance::GUint16(a), ExprInstance::GUint16(b)) => {
            charge(comparison_cost())?;
            a.cmp(b)
        }
        (ExprInstance::GUint8(a), ExprInstance::GUint8(b)) => {
            charge(comparison_cost())?;
            a.cmp(b)
        }
        (ExprInstance::GString(a), ExprInstance::GString(b)) => {
            charge(string_comparison_cost(a.len(), b.len()))?;
            a.cmp(b)
        }
        (ExprInstance::GDouble(a), ExprInstance::GDouble(b)) => {
            charge(comparison_cost())?;
            match f64::from_bits(*a).partial_cmp(&f64::from_bits(*b)) {
                Some(order) => order,
                None => return Ok(false),
            }
        }
        (ExprInstance::GFloat32(a), ExprInstance::GFloat32(b)) => {
            charge(comparison_cost())?;
            match f32::from_bits(*a).partial_cmp(&f32::from_bits(*b)) {
                Some(order) => order,
                None => return Ok(false),
            }
        }
        (ExprInstance::GBigInt(a), ExprInstance::GBigInt(b)) => {
            charge(bigint_comparison_cost(a.len(), b.len()))?;
            sign(compare_twos_complement_bytes(a, b))
        }
        (ExprInstance::GBigRat(a), ExprInstance::GBigRat(b)) => {
            charge(bigrat_comparison_cost(
                a.numerator.len(),
                a.denominator.len(),
                b.numerator.len(),
                b.denominator.len(),
            ))?;
            sign(compare_big_rationals(a, b))
        }
        (ExprInstance::GFixedPoint(a), ExprInstance::GFixedPoint(b)) => {
            charge(bigint_comparison_cost(a.unscaled.len(), b.unscaled.len()))?;
            sign(compare_fixed_points(a, b)?)
        }
        _ => {
            let shown = |instance: &ExprInstance| Expr {
                expr_instance: Some(instance.clone()),
            };
            return Err(InterpreterError::ReduceError(format!(
                "Unexpected compare: {:?} vs. {:?}",
                shown(left),
                shown(right)
            )));
        }
    };
    Ok(comparator.holds(order))
}

pub fn equal<F>(
    comparator: Comparator,
    left: &Par,
    right: &Par,
    mut charge: F,
) -> Result<bool, InterpreterError>
where
    F: FnMut(Cost) -> Result<(), InterpreterError>,
{
    charge(equality_check_cost(left, right))?;
    let not_a_number = par_contains_nan_double(left) || par_contains_nan_double(right);
    let same = !not_a_number && left == right;
    Ok(match comparator {
        Comparator::Neq => !same,
        _ => same,
    })
}

fn single(value: &Par) -> Result<&ExprInstance, InterpreterError> {
    if !value.sends.is_empty()
        || !value.receives.is_empty()
        || !value.news.is_empty()
        || !value.matches.is_empty()
        || !value.unforgeables.is_empty()
        || !value.bundles.is_empty()
    {
        return Err(InterpreterError::ReduceError(String::from(
            "Error: parallel or non expression found where expression expected.",
        )));
    }
    match value.exprs.as_slice() {
        [Expr {
            expr_instance: Some(instance),
        }] => Ok(instance),
        _ => Err(InterpreterError::ReduceError(
            "Error: Multiple expressions given.".to_string(),
        )),
    }
}

pub fn compare<F>(
    comparator: Comparator,
    left: &Par,
    right: &Par,
    charge: F,
) -> Result<bool, InterpreterError>
where
    F: FnMut(Cost) -> Result<(), InterpreterError>,
{
    if comparator.orders() {
        ordered(comparator, single(left)?, single(right)?, charge)
    } else {
        equal(comparator, left, right, charge)
    }
}
