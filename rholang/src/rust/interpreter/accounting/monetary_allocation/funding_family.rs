use std::num::NonZeroUsize;

// Added by the dev merge of 2026-11-18 (DR-138 item 22): dev's token amount.
use shared::rust::u256::U256;
use thiserror::Error;

// Added by the dev merge of 2026-11-18 (DR-138 item 22): the exact U256 sum and the divisor two.
use super::{checked_amount_sum, TWO};
use super::{
    filled_vec, solve_box_funding_feasibility, FundingAssignmentError, FundingAssignmentTotals,
    FundingBoxFeasibility, FundingBoxProblem, FundingSearchError, FundingSearchLimits,
};

#[derive(Clone, Copy, Debug)]
pub struct FundingFamilyProblem<'a> {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the exposure
    // limit are U256 token amounts (D1). The limit was a `u128`.
    // pub capacities: &'a [u64],
    // pub cases: &'a [FundingBoxProblem<'a>],
    // pub exposure_limit: u128,
    pub capacities: &'a [U256],
    pub cases: &'a [FundingBoxProblem<'a>],
    pub exposure_limit: U256,
}

#[derive(Clone, Copy, Debug)]
pub struct FundingFamilyLimits {
    pub search: FundingSearchLimits,
    pub case_cap: NonZeroUsize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FundingFamilyWitness {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the assignment cells, the holds and
    // the total held are U256 token amounts (D1). The total was a `u128`.
    // assignments: Vec<Vec<Vec<u64>>>,
    // totals: Vec<FundingAssignmentTotals>,
    // holds: Vec<u64>,
    // total_held: u128,
    assignments: Vec<Vec<Vec<U256>>>,
    totals: Vec<FundingAssignmentTotals>,
    holds: Vec<U256>,
    total_held: U256,
}

impl FundingFamilyWitness {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): U256 token amounts (D1).
    // pub fn assignments(&self) -> &[Vec<Vec<u64>>] { &self.assignments }
    // pub fn totals(&self) -> &[FundingAssignmentTotals] { &self.totals }
    // pub fn holds(&self) -> &[u64] { &self.holds }
    // pub fn total_held(&self) -> u128 { self.total_held }
    pub fn assignments(&self) -> &[Vec<Vec<U256>>] { &self.assignments }
    pub fn totals(&self) -> &[FundingAssignmentTotals] { &self.totals }
    pub fn holds(&self) -> &[U256] { &self.holds }
    pub fn total_held(&self) -> U256 { self.total_held }
}

#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum FundingFamilyError {
    #[error("funding family outcome groups are not contiguous equivalent canonical domains")]
    InvalidOutcomeGroups,
    #[error("funding family requires at least one outcome")]
    EmptyCases,
    #[error("funding family exceeds the configured outcome cap")]
    TooManyCases,
    #[error("funding family priority keys have different dimensions, outcome amounts, or cursors")]
    IncompatiblePriorityContext,
    #[error(transparent)]
    Search(#[from] FundingSearchError),
}

pub(super) struct HoldBox {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the hold bounds are U256 token
    // amounts (D1).
    // pub(super) lower: Vec<u64>,
    // pub(super) upper: Vec<u64>,
    pub(super) lower: Vec<U256>,
    pub(super) upper: Vec<U256>,
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): a vector of U256 token amounts (D1).
// pub(super) fn vector(count: usize) -> Result<Vec<u64>, FundingSearchError> { filled_vec(count, 0) }
pub(super) fn vector(count: usize) -> Result<Vec<U256>, FundingSearchError> {
    filled_vec(count, U256::ZERO)
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the sum of U256 token amounts (D1) for
// the uses of the sum as a value (the total held); it fails with Overflow only above U256::MAX.
// Comparisons of a sum with a bound use the exact `checked_amount_sum` instead. The u128 sum of u64
// values could not overflow.
// pub(super) fn sum(values: &[u64]) -> Result<u128, FundingSearchError> {
//     values.iter().try_fold(0_u128, |total, value| {
//         total
//             .checked_add(u128::from(*value))
//             .ok_or(FundingSearchError::Overflow)
//     })
// }
pub(super) fn sum(values: &[U256]) -> Result<U256, FundingSearchError> {
    checked_amount_sum(values).ok_or(FundingSearchError::Overflow)
}

pub(super) fn push(stack: &mut Vec<HoldBox>, bounds: HoldBox) -> Result<(), FundingSearchError> {
    stack
        .try_reserve_exact(1)
        .map_err(|_| FundingSearchError::AllocationFailed)?;
    stack.push(bounds);
    Ok(())
}

fn validate(
    problem: FundingFamilyProblem<'_>,
    limits: FundingFamilyLimits,
) -> Result<HoldBox, FundingFamilyError> {
    let n = problem.capacities.len();
    if n == 0 {
        return Err(FundingSearchError::from(FundingAssignmentError::EmptySources).into());
    }
    if n > limits.search.source_cap.get() {
        return Err(FundingSearchError::from(FundingAssignmentError::TooManySources).into());
    }
    if problem.cases.is_empty() {
        return Err(FundingFamilyError::EmptyCases);
    }
    if problem.cases.len() > limits.case_cap.get() {
        return Err(FundingFamilyError::TooManyCases);
    }
    let mut lower = vector(n)?;
    let mut upper = vector(n)?;
    for case in problem.cases {
        if case.upper.len() != n {
            return Err(FundingSearchError::from(FundingAssignmentError::InvalidDimensions).into());
        }
        if case.obligations.len() > limits.search.obligation_cap.get() {
            return Err(
                FundingSearchError::from(FundingAssignmentError::TooManyObligations).into(),
            );
        }
        case.validate(limits.search)?;
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the obligations are U256 token
        // amounts (D1). `case.validate` already checks this sum, so its Overflow error stays
        // unreachable. It was: `let total = case.obligations.iter().try_fold(0_u64, |total, amount|
        // {`
        let total = case
            .obligations
            .iter()
            .try_fold(U256::ZERO, |total, amount| {
                total
                    .checked_add(*amount)
                    .ok_or(FundingSearchError::Overflow)
            })?;
        for i in 0..n {
            lower[i] = lower[i].max(case.lower[i]);
            upper[i] = upper[i].max(case.upper[i].min(total).min(problem.capacities[i]));
        }
    }
    Ok(HoldBox { lower, upper })
}

fn relaxed_witness(
    problem: FundingFamilyProblem<'_>,
    bounds: &HoldBox,
    limits: FundingFamilyLimits,
) -> Result<Option<FundingFamilyWitness>, FundingSearchError> {
    let n = problem.capacities.len();
    let count = problem.cases.len();
    let mut assignments = Vec::new();
    assignments
        .try_reserve_exact(count)
        .map_err(|_| FundingSearchError::AllocationFailed)?;
    let mut totals = Vec::new();
    totals
        .try_reserve_exact(count)
        .map_err(|_| FundingSearchError::AllocationFailed)?;
    let mut holds = vector(n)?;
    let mut upper = vector(n)?;
    for case in problem.cases {
        for (i, value) in upper.iter_mut().enumerate() {
            *value = bounds.upper[i].min(case.upper[i]);
            if case.lower[i] > *value {
                return Ok(None);
            }
        }
        match solve_box_funding_feasibility(
            FundingBoxProblem {
                upper: &upper,
                ..*case
            },
            limits.search,
        )? {
            FundingBoxFeasibility::Feasible {
                assignment,
                totals: draws,
            } => {
                for (hold, draw) in holds.iter_mut().zip(draws.source_debits()) {
                    *hold = (*hold).max(*draw);
                }
                assignments.push(assignment);
                totals.push(draws);
            }
            FundingBoxFeasibility::UpperDeficit { .. }
            | FundingBoxFeasibility::LowerDeficit { .. } => return Ok(None),
        }
    }
    let total_held = sum(&holds)?;
    Ok(Some(FundingFamilyWitness {
        assignments,
        totals,
        holds,
        total_held,
    }))
}

pub(super) fn split_hold_box(
    mut bounds: HoldBox,
    stack: &mut Vec<HoldBox>,
) -> Result<(), FundingSearchError> {
    let n = bounds.lower.len();
    let mut split = None;
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the widths and the bounds are U256
    // token amounts (D1). The gap and the midpoint are checked; the box invariant (lower <= upper)
    // and the midpoint bound (middle <= upper) make the checks unreachable. The split depth is at
    // most the sum of the bit lengths of the widths.
    // let mut width = 0;
    // for (i, (lo, hi)) in bounds.lower.iter().zip(&bounds.upper).enumerate() {
    //     if hi - lo > width {
    //         width = hi - lo;
    //         split = Some(i);
    //     }
    // }
    // let source = split.ok_or(FundingSearchError::InvalidResult)?;
    // let middle = bounds.lower[source] + width / 2;
    // let mut right_lower = vector(n)?;
    // right_lower.copy_from_slice(&bounds.lower);
    // right_lower[source] = middle.checked_add(1).ok_or(FundingSearchError::Overflow)?;
    let mut width = U256::ZERO;
    for (i, (lo, hi)) in bounds.lower.iter().zip(&bounds.upper).enumerate() {
        let gap = hi
            .checked_sub(*lo)
            .ok_or(FundingSearchError::InvalidResult)?;
        if gap > width {
            width = gap;
            split = Some(i);
        }
    }
    let source = split.ok_or(FundingSearchError::InvalidResult)?;
    let middle = bounds.lower[source]
        .checked_add(width.div_rem_u64(TWO).0)
        .ok_or(FundingSearchError::InvalidResult)?;
    let mut right_lower = vector(n)?;
    right_lower.copy_from_slice(&bounds.lower);
    right_lower[source] = middle
        .checked_add(U256::ONE)
        .ok_or(FundingSearchError::Overflow)?;
    let mut left_upper = vector(n)?;
    left_upper.copy_from_slice(&bounds.upper);
    left_upper[source] = middle;
    let right_upper = std::mem::replace(&mut bounds.upper, left_upper);
    push(stack, HoldBox {
        lower: right_lower,
        upper: right_upper,
    })?;
    push(stack, bounds)
}

pub fn solve_funding_family_feasibility(
    problem: FundingFamilyProblem<'_>,
    limits: FundingFamilyLimits,
) -> Result<Option<FundingFamilyWitness>, FundingFamilyError> {
    let root = validate(problem, limits)?;
    if root.lower.iter().zip(&root.upper).any(|(lo, hi)| lo > hi) {
        return Ok(None);
    }
    let mut stack = Vec::new();
    push(&mut stack, root)?;
    while let Some(bounds) = stack.pop() {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): an exact comparison of a U256
        // sum (D1): a sum that exceeds U256::MAX exceeds the limit. The u128 sum of u64 values
        // could not overflow. It was: `if sum(&bounds.lower)? > problem.exposure_limit {`
        if checked_amount_sum(&bounds.lower).is_none_or(|sum| sum > problem.exposure_limit) {
            continue;
        }
        let Some(witness) = relaxed_witness(problem, &bounds, limits)? else {
            continue;
        };
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the padded total is an exact
        // U256 sum (D1): None means that it exceeds U256::MAX, which exceeds the limit. The u128
        // sum of u64 values could not overflow.
        // let padded_total =
        //     bounds
        //         .lower
        //         .iter()
        //         .zip(&witness.holds)
        //         .try_fold(0_u128, |total, (lo, actual)| {
        //             total
        //                 .checked_add(u128::from((*lo).max(*actual)))
        //                 .ok_or(FundingSearchError::Overflow)
        //         })?;
        // if padded_total <= problem.exposure_limit {
        let padded_total = bounds
            .lower
            .iter()
            .zip(&witness.holds)
            .try_fold(U256::ZERO, |total, (lo, actual)| {
                total.checked_add((*lo).max(*actual))
            });
        if padded_total.is_some_and(|total| total <= problem.exposure_limit) {
            return Ok(Some(witness));
        }
        drop(witness);
        split_hold_box(bounds, &mut stack)?;
    }
    Ok(None)
}

#[cfg(test)]
#[path = "funding_family_tests.rs"]
mod tests;
