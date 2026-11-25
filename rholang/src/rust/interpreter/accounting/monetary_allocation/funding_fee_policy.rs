use std::cmp::Ordering;

// Added by the dev merge of 2026-11-18 (DR-138 item 22): dev's token amount.
use shared::rust::u256::U256;

use super::funding_feasibility::filled_vec;
use super::funding_policy::{
    canonical_assignment, select_restricted_candidate, RestrictedFundingCandidate,
};
use super::{
    allocate_capped_max_min, classify_fixed_funding_domain, select_fixed_funding_policy,
    FundingAssignmentError, FundingAssignmentTotals, FundingBurdenRank,
    FundingDomainClassification, FundingMinimaxProblem, FundingPolicyFragment, FundingPolicyResult,
    FundingSearchError, FundingSearchLimits, MonetaryAllocation,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FundingFeeSelection {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the resource cells are U256 token
    // amounts (D1). It was: `resource_assignment: Vec<Vec<u64>>,`
    resource_assignment: Vec<Vec<U256>>,
    resource_totals: FundingAssignmentTotals,
    resource_unrestricted: bool,
    resource_next_cursor: Option<usize>,
    fee: MonetaryAllocation,
}

impl FundingFeeSelection {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the resource cells and the fee
    // debits are U256 token amounts (D1). It was: `pub(super) fn into_charges(self) ->
    // (Vec<Vec<u64>>, FundingAssignmentTotals, Vec<u64>) {`
    pub(super) fn into_charges(self) -> (Vec<Vec<U256>>, FundingAssignmentTotals, Vec<U256>) {
        (
            self.resource_assignment,
            self.resource_totals,
            self.fee.debits,
        )
    }
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the resource cells are U256 token
    // amounts (D1). It was: `pub fn resource_assignment(&self) -> &[Vec<u64>] {
    // &self.resource_assignment }`
    pub fn resource_assignment(&self) -> &[Vec<U256>] { &self.resource_assignment }
    pub fn resource_totals(&self) -> &FundingAssignmentTotals { &self.resource_totals }
    pub fn resource_unrestricted(&self) -> bool { self.resource_unrestricted }
    pub fn resource_next_cursor(&self) -> Option<usize> { self.resource_next_cursor }
    pub fn fee(&self) -> &MonetaryAllocation { &self.fee }
}

fn rank(totals: &FundingAssignmentTotals) -> Result<FundingBurdenRank, FundingSearchError> {
    Ok(FundingBurdenRank::from_assignment(totals))
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the compared debits are U256 token
// amounts (D1). It was: `fn cyclic_cmp(left: &[u64], right: &[u64], cursor: usize) -> Ordering {`
fn cyclic_cmp(left: &[U256], right: &[U256], cursor: usize) -> Ordering {
    left[cursor..]
        .iter()
        .chain(&left[..cursor])
        .cmp(right[cursor..].iter().chain(&right[..cursor]))
}

pub fn select_funding_with_unit_fee(
    problem: FundingMinimaxProblem<'_>,
    fee_eligible: &[bool],
    resource_cursor: usize,
    fee_cursor: usize,
    limits: FundingSearchLimits,
) -> Result<Option<FundingFeeSelection>, FundingSearchError> {
    let count = problem.capacities.len();
    if count == 0 {
        return Err(FundingAssignmentError::EmptySources.into());
    }
    if count > limits.source_cap.get() {
        return Err(FundingAssignmentError::TooManySources.into());
    }
    if fee_eligible.len() != count {
        return Err(FundingAssignmentError::InvalidDimensions.into());
    }
    if resource_cursor >= count || fee_cursor >= count {
        return Err(FundingSearchError::InvalidPriorityCursor);
    }
    let classification = classify_fixed_funding_domain(
        problem.capacities,
        problem.obligations,
        problem.eligible,
        limits,
    )?;
    let total = match &classification {
        FundingDomainClassification::Infeasible { .. } => return Ok(None),
        FundingDomainClassification::Unrestricted { totals, .. }
        | FundingDomainClassification::Restricted { totals, .. } => totals.total(),
    };
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the fee capacity is an exact U256
    // sum (D1): None means that it exceeds U256::MAX, so it is not zero and it exceeds the total.
    // The u128 sum of u64 capacities could not overflow, so its Overflow error could not occur.
    // let fee_capacity = problem.capacities.iter().zip(fee_eligible).try_fold(
    //     0_u128,
    //     |sum, (&capacity, &eligible)| {
    //         sum.checked_add(if eligible { u128::from(capacity) } else { 0 })
    //             .ok_or(FundingSearchError::Overflow)
    //     },
    // )?;
    // if fee_capacity == 0 {
    let fee_capacity = problem
        .capacities
        .iter()
        .zip(fee_eligible)
        .filter(|(_, eligible)| **eligible)
        .try_fold(U256::ZERO, |sum, (capacity, _)| sum.checked_add(*capacity));
    if fee_capacity.is_some_and(|capacity| capacity.is_zero()) {
        return Ok(None);
    }
    let (resource_assignment, resource_totals, resource_unrestricted, resource_next_cursor) =
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): an exact comparison (D1): a fee
        // capacity above U256::MAX exceeds the total. It was: `if u128::from(total) < fee_capacity
        // {`
        if fee_capacity.is_none_or(|capacity| total < capacity) {
            let FundingPolicyResult::Selected(selected) =
                select_fixed_funding_policy(problem, resource_cursor, limits)?
            else {
                return Err(FundingSearchError::InvalidResult);
            };
            let (assignment, totals, fragment, next) = selected.into_resource_parts();
            let unrestricted = matches!(fragment, FundingPolicyFragment::Unrestricted);
            (assignment, totals, unrestricted, next)
        } else {
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities are U256
            // token amounts (D1). It was: `let mut capacities = filled_vec(count, 0_u64)?;`
            let mut capacities = filled_vec(count, U256::ZERO)?;
            capacities.copy_from_slice(problem.capacities);
            let mut best: Option<(RestrictedFundingCandidate, FundingBurdenRank)> = None;
            for payer in 0..count {
                // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacity is a U256
                // token amount (D1). It was: `if !fee_eligible[payer] || capacities[payer] == 0 {`
                if !fee_eligible[payer] || capacities[payer].is_zero() {
                    continue;
                }
                // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a checked U256 decrement
                // (D1). Its guard (the capacity is not zero) makes the check unreachable. It was:
                // `capacities[payer] -= 1;`
                capacities[payer] = capacities[payer]
                    .checked_sub(U256::ONE)
                    .ok_or(FundingSearchError::InvalidResult)?;
                let candidate = select_restricted_candidate(
                    FundingMinimaxProblem {
                        capacities: &capacities,
                        ..problem
                    },
                    resource_cursor,
                    limits,
                )?;
                // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a checked U256 increment
                // (D1). It restores the capacity that the decrement above lowered, so the check is
                // unreachable. It was: `capacities[payer] += 1;`
                capacities[payer] = capacities[payer]
                    .checked_add(U256::ONE)
                    .ok_or(FundingSearchError::InvalidResult)?;
                let Some(candidate) = candidate else {
                    continue;
                };
                let candidate_rank = rank(&candidate.totals)?;
                let replace = match &best {
                    None => true,
                    Some((current, current_rank)) => {
                        match candidate_rank
                            .compare(current_rank)
                            .map_err(|_| FundingSearchError::InvalidResult)?
                        {
                            Ordering::Less => true,
                            Ordering::Equal => {
                                cyclic_cmp(
                                    candidate.totals.source_debits(),
                                    current.totals.source_debits(),
                                    resource_cursor,
                                ) == Ordering::Greater
                            }
                            Ordering::Greater => false,
                        }
                    }
                };
                if replace {
                    best = Some((candidate, candidate_rank));
                }
            }
            let Some((best, _)) = best else {
                return Ok(None);
            };
            let (assignment, totals, _) =
                canonical_assignment(problem, best.totals.source_debits(), limits)?;
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the total is a U256 token
            // amount (D1). It was: `let next = (total != 0).then_some(if resource_cursor == count -
            // 1 {`
            let next = (!total.is_zero()).then_some(if resource_cursor == count - 1 {
                0
            } else {
                resource_cursor + 1
            });
            (assignment, totals, false, next)
        };
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the fee capacities are U256 token
    // amounts (D1). It was: `let mut fee_capacities = filled_vec(count, 0_u64)?;`
    let mut fee_capacities = filled_vec(count, U256::ZERO)?;
    for (i, capacity) in fee_capacities.iter_mut().enumerate() {
        let remaining = problem.capacities[i]
            .checked_sub(resource_totals.source_debits()[i])
            .ok_or(FundingSearchError::InvalidResult)?;
        if fee_eligible[i] {
            *capacity = remaining;
        }
    }
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the unit fee is a U256 token amount
    // (D1). It was: `let fee = allocate_capped_max_min(&fee_capacities, 1, fee_cursor,
    // limits.source_cap)`
    let fee = allocate_capped_max_min(&fee_capacities, U256::ONE, fee_cursor, limits.source_cap)
        .map_err(|_| FundingSearchError::InvalidResult)?;
    Ok(Some(FundingFeeSelection {
        resource_assignment,
        resource_totals,
        resource_unrestricted,
        resource_next_cursor,
        fee,
    }))
}

#[cfg(test)]
#[path = "funding_fee_policy_tests.rs"]
mod tests;
