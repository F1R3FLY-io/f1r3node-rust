use std::num::NonZeroUsize;

// Added by the dev merge of 2026-11-18 (DR-138 item 22): dev's token amount.
use shared::rust::u256::U256;

use super::funding_feasibility::filled_vec;
use super::{
    check_funding_deficit, solve_funding_feasibility, FundingAssignmentError, FundingFeasibility,
    FundingMinimaxProblem, FundingSearchError, FundingSearchLimits,
};

#[derive(Clone, Copy, Debug)]
pub struct FundingCellQuery<'a> {
    pub exact: FundingMinimaxProblem<'a>,
    pub source: usize,
    pub obligation: usize,
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the cell maximum is a U256 token
    // amount (D1). It was: `pub maximum: u64,`
    pub maximum: U256,
}

struct SplitCellProblem {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the split capacities are U256 token
    // amounts (D1). It was: `capacities: Vec<u64>,`
    capacities: Vec<U256>,
    eligible: Vec<Vec<bool>>,
    limits: FundingSearchLimits,
}

fn split_query(
    query: FundingCellQuery<'_>,
    limits: FundingSearchLimits,
) -> Result<SplitCellProblem, FundingSearchError> {
    let problem = query.exact;
    let sources = problem.capacities.len();
    let obligations = problem.obligations.len();
    if sources == 0 {
        return Err(FundingAssignmentError::EmptySources.into());
    }
    if sources > limits.source_cap.get() {
        return Err(FundingAssignmentError::TooManySources.into());
    }
    if obligations > limits.obligation_cap.get() {
        return Err(FundingAssignmentError::TooManyObligations.into());
    }
    let internal_sources = sources.checked_add(1).ok_or(FundingSearchError::Overflow)?;
    if problem.eligible.len() != sources
        || problem.eligible.iter().any(|row| row.len() != obligations)
    {
        return Err(FundingAssignmentError::InvalidDimensions.into());
    }
    if query.source >= sources || query.obligation >= obligations {
        return Err(FundingSearchError::InvalidAssignmentCell);
    }
    let contributions = problem
        .capacities
        .iter()
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the
        // obligations are U256 token amounts (D1). The two sums are compared with each other, so
        // they keep FundingAssignmentError::Overflow, which now fires above U256::MAX (D15). It
        // was: `.try_fold(0_u64, |sum, value| sum.checked_add(*value))`
        .try_fold(U256::ZERO, |sum, value| sum.checked_add(*value))
        .ok_or(FundingAssignmentError::Overflow)?;
    let demand = problem
        .obligations
        .iter()
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the
        // obligations are U256 token amounts (D1). The two sums are compared with each other, so
        // they keep FundingAssignmentError::Overflow, which now fires above U256::MAX (D15). It
        // was: `.try_fold(0_u64, |sum, value| sum.checked_add(*value))`
        .try_fold(U256::ZERO, |sum, value| sum.checked_add(*value))
        .ok_or(FundingAssignmentError::Overflow)?;
    if contributions != demand {
        return Err(FundingSearchError::UnequalFundingTotals);
    }
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the split capacities are U256 token
    // amounts (D1). It was: `let mut capacities = filled_vec(internal_sources, 0_u64)?;`
    let mut capacities = filled_vec(internal_sources, U256::ZERO)?;
    capacities[..sources].copy_from_slice(problem.capacities);
    let limit = query.maximum.min(capacities[query.source]);
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a checked U256 difference (D1). Its
    // guard (the limit is at most the capacity) makes the check unreachable. It was:
    // `capacities[sources] = capacities[query.source] - limit;`
    capacities[sources] = capacities[query.source]
        .checked_sub(limit)
        .ok_or(FundingSearchError::InvalidResult)?;
    capacities[query.source] = limit;
    let mut eligible = filled_vec(internal_sources, Vec::new())?;
    for (index, row) in eligible.iter_mut().enumerate() {
        *row = filled_vec(obligations, false)?;
        if index == sources {
            row.copy_from_slice(&problem.eligible[query.source]);
            row[query.obligation] = false;
        } else {
            row.copy_from_slice(&problem.eligible[index]);
        }
    }
    Ok(SplitCellProblem {
        capacities,
        eligible,
        limits: FundingSearchLimits {
            source_cap: NonZeroUsize::new(internal_sources).ok_or(FundingSearchError::Overflow)?,
            obligation_cap: limits.obligation_cap,
        },
    })
}

pub fn check_funding_cell_deficit(
    query: FundingCellQuery<'_>,
    selected_obligations: &[bool],
    limits: FundingSearchLimits,
) -> Result<bool, FundingSearchError> {
    let split = split_query(query, limits)?;
    Ok(check_funding_deficit(
        &split.capacities,
        query.exact.obligations,
        &split.eligible,
        selected_obligations,
        split.limits.source_cap,
        split.limits.obligation_cap,
    )?)
}

pub fn solve_funding_cell_bound(
    query: FundingCellQuery<'_>,
    limits: FundingSearchLimits,
) -> Result<FundingFeasibility, FundingSearchError> {
    let split = split_query(query, limits)?;
    let result = solve_funding_feasibility(
        &split.capacities,
        query.exact.obligations,
        &split.eligible,
        split.limits,
    )?;
    match result {
        FundingFeasibility::Feasible { mut assignment, .. } => {
            let extra = assignment.pop().ok_or(FundingSearchError::InvalidResult)?;
            for (amount, extra) in assignment[query.source].iter_mut().zip(extra) {
                *amount = amount
                    .checked_add(extra)
                    .ok_or(FundingSearchError::Overflow)?;
            }
            let totals = query.exact.check_assignment(&assignment, limits)?;
            if totals.source_debits() != query.exact.capacities
                || assignment[query.source][query.obligation] > query.maximum
            {
                return Err(FundingSearchError::InvalidResult);
            }
            Ok(FundingFeasibility::Feasible { assignment, totals })
        }
        FundingFeasibility::Infeasible {
            selected_obligations,
        } => {
            if !check_funding_cell_deficit(query, &selected_obligations, limits)? {
                return Err(FundingSearchError::InvalidResult);
            }
            Ok(FundingFeasibility::Infeasible {
                selected_obligations,
            })
        }
    }
}

#[cfg(test)]
#[path = "funding_cell_bound_tests.rs"]
mod tests;
