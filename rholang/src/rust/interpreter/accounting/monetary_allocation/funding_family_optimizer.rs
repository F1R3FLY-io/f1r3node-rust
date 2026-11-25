use std::cmp::Ordering;

// Added by the dev merge of 2026-11-18 (DR-138 item 22): dev's token amount.
use shared::rust::u256::U256;

// Added by the dev merge of 2026-11-18 (DR-138 item 22): the exact U256 sum.
use super::checked_amount_sum;
// Changed by the dev merge of 2026-11-18 (DR-138 item 22, the ruling of 2026-11-24): the padded
// check and the hold total of a node come from `accepted_hold_total`. It was:
// `use super::funding_family::{push, split_hold_box, sum, vector, HoldBox};`
use super::funding_family::{accepted_hold_total, push, split_hold_box, vector, HoldBox};
use super::{
    select_fixed_funding_policy, select_funding_with_unit_fee, FundingAssignmentError,
    FundingAssignmentTotals, FundingBoxProblem, FundingFamilyError, FundingFamilyLimits,
    FundingFamilyResourcePriority, FundingMinimaxProblem, FundingPolicyResult, FundingSearchError,
};

#[derive(Clone, Copy, Debug)]
pub struct FundingOutcomeProblem<'a> {
    pub resources: FundingMinimaxProblem<'a>,
    pub unit_fee_eligible: Option<&'a [bool]>,
}

#[derive(Clone, Copy, Debug)]
pub struct FundingFamilyOptimizationProblem<'a> {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities are U256 token
    // amounts (D1). It was: `pub capacities: &'a [u64],`
    pub capacities: &'a [U256],
    pub outcomes: &'a [FundingOutcomeProblem<'a>],
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the exposure limit is a U256 token
    // amount (D1). It was: `pub exposure_limit: u128,`
    pub exposure_limit: U256,
    pub resource_cursor: usize,
    pub fee_cursor: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FundingOutcomeAllocation {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the resource cells and the fee
    // debits are U256 token amounts (D1).
    // resources: Vec<Vec<u64>>,
    // resource_totals: FundingAssignmentTotals,
    // fee_debits: Vec<u64>,
    resources: Vec<Vec<U256>>,
    resource_totals: FundingAssignmentTotals,
    fee_debits: Vec<U256>,
}

impl FundingOutcomeAllocation {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the resource cells are U256 token
    // amounts (D1). It was: `pub fn resources(&self) -> &[Vec<u64>] { &self.resources }`
    pub fn resources(&self) -> &[Vec<U256>] { &self.resources }
    pub fn resource_totals(&self) -> &FundingAssignmentTotals { &self.resource_totals }
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the fee debits are U256 token
    // amounts (D1). It was: `pub fn fee_debits(&self) -> &[u64] { &self.fee_debits }`
    pub fn fee_debits(&self) -> &[U256] { &self.fee_debits }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FundingFamilyAllocation {
    outcomes: Vec<FundingOutcomeAllocation>,
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the holds and the total held are
    // U256 token amounts (D1). The total was a `u128`.
    // holds: Vec<u64>,
    // total_held: u128,
    holds: Vec<U256>,
    total_held: U256,
    resource_priority: FundingFamilyResourcePriority,
}

impl FundingFamilyAllocation {
    pub fn outcomes(&self) -> &[FundingOutcomeAllocation] { &self.outcomes }
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the holds and the total held are
    // U256 token amounts (D1).
    // pub fn holds(&self) -> &[u64] { &self.holds }
    // pub fn total_held(&self) -> u128 { self.total_held }
    pub fn holds(&self) -> &[U256] { &self.holds }
    pub fn total_held(&self) -> U256 { self.total_held }
}

#[derive(Clone, Copy, Debug)]
pub struct FundingOutcomeProposal<'a> {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the resource cells and the fee
    // debits are U256 token amounts (D1).
    // pub resources: &'a [Vec<u64>],
    // pub fee_debits: &'a [u64],
    pub resources: &'a [Vec<U256>],
    pub fee_debits: &'a [U256],
}

#[derive(Clone, Copy, Debug)]
pub struct FundingFamilyProposal<'a> {
    pub outcomes: &'a [FundingOutcomeProposal<'a>],
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the holds are U256 token amounts
    // (D1). It was: `pub holds: &'a [u64],`
    pub holds: &'a [U256],
}

fn validate(
    problem: FundingFamilyOptimizationProblem<'_>,
    limits: FundingFamilyLimits,
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the largest charge is a U256 token
    // amount (D1), and None means that some charge exceeds U256::MAX. It was: `) -> Result<(HoldBox,
    // u128), FundingFamilyError> {`
) -> Result<(HoldBox, Option<U256>), FundingFamilyError> {
    let n = problem.capacities.len();
    if n == 0 {
        return Err(FundingSearchError::from(FundingAssignmentError::EmptySources).into());
    }
    if n > limits.search.source_cap.get() {
        return Err(FundingSearchError::from(FundingAssignmentError::TooManySources).into());
    }
    if problem.outcomes.is_empty() {
        return Err(FundingFamilyError::EmptyCases);
    }
    if problem.outcomes.len() > limits.case_cap.get() {
        return Err(FundingFamilyError::TooManyCases);
    }
    if problem.resource_cursor >= n || problem.fee_cursor >= n {
        return Err(FundingSearchError::InvalidPriorityCursor.into());
    }
    let lower = vector(n)?;
    let mut upper = vector(n)?;
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the largest charge is a U256 token
    // amount (D1), and None means that some charge exceeds U256::MAX. It was: `let mut
    // largest_charge = 0_u128;`
    let mut largest_charge = Some(U256::ZERO);
    for outcome in problem.outcomes {
        let resources = outcome.resources;
        if resources.capacities.len() != n
            || outcome
                .unit_fee_eligible
                .is_some_and(|allowed| allowed.len() != n)
        {
            return Err(FundingSearchError::from(FundingAssignmentError::InvalidDimensions).into());
        }
        if resources.obligations.len() > limits.search.obligation_cap.get() {
            return Err(
                FundingSearchError::from(FundingAssignmentError::TooManyObligations).into(),
            );
        }
        FundingBoxProblem {
            lower: &lower,
            upper: resources.capacities,
            obligations: resources.obligations,
            eligible: resources.eligible,
        }
        .validate(limits.search)?;
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the charge of a case is an exact
        // U256 sum (D1): `validate` above bounds the obligations by U256::MAX, so the sum is None
        // exactly when the charge is U256::MAX + 1. A charge above U256::MAX exceeds every
        // capacity, so the hold cap is the capacity. The narrowing to u64 is gone (D3).
        // let total = resources.obligations.iter().try_fold(
        //     u128::from(outcome.unit_fee_eligible.is_some()),
        //     |total, amount| {
        //         total
        //             .checked_add(u128::from(*amount))
        //             .ok_or(FundingSearchError::Overflow)
        //     },
        // )?;
        // largest_charge = largest_charge.max(total);
        // for (i, cap) in upper.iter_mut().enumerate() {
        //     let bounded = u128::from(resources.capacities[i].min(problem.capacities[i])).min(total);
        //     *cap = (*cap).max(u64::try_from(bounded).map_err(|_| FundingSearchError::Overflow)?);
        // }
        let total = resources.obligations.iter().try_fold(
            U256::from_u64(u64::from(outcome.unit_fee_eligible.is_some())),
            |total, amount| total.checked_add(*amount),
        );
        largest_charge = largest_charge
            .zip(total)
            .map(|(largest, total)| largest.max(total));
        for (i, cap) in upper.iter_mut().enumerate() {
            let capacity = resources.capacities[i].min(problem.capacities[i]);
            *cap = (*cap).max(total.map_or(capacity, |total| capacity.min(total)));
        }
    }
    Ok((HoldBox { lower, upper }, largest_charge))
}

// Added by the dev merge of 2026-11-18 (DR-138 item 22, the ruling of 2026-11-24): a relaxed
// optimum without its hold total, which the search computes only for an accepted node.
struct RelaxedFamilyAllocation {
    outcomes: Vec<FundingOutcomeAllocation>,
    holds: Vec<U256>,
    resource_priority: FundingFamilyResourcePriority,
}

fn relaxed_optimum(
    problem: FundingFamilyOptimizationProblem<'_>,
    bounds: &HoldBox,
    limits: FundingFamilyLimits,
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22, the ruling of 2026-11-24): the
    // relaxed optimum has no hold total. It was:
    // `) -> Result<Option<FundingFamilyAllocation>, FundingFamilyError> {`
) -> Result<Option<RelaxedFamilyAllocation>, FundingFamilyError> {
    let n = problem.capacities.len();
    let count = problem.outcomes.len();
    let mut outcomes = Vec::new();
    outcomes
        .try_reserve_exact(count)
        .map_err(|_| FundingSearchError::AllocationFailed)?;
    let mut holds = vector(n)?;
    let mut capacities = vector(n)?;
    for outcome in problem.outcomes {
        for (i, cap) in capacities.iter_mut().enumerate() {
            *cap = bounds.upper[i].min(outcome.resources.capacities[i]);
        }
        let resources = FundingMinimaxProblem {
            capacities: &capacities,
            ..outcome.resources
        };
        let (assignment, totals, fees) = if let Some(eligible) = outcome.unit_fee_eligible {
            let Some(selected) = select_funding_with_unit_fee(
                resources,
                eligible,
                problem.resource_cursor,
                problem.fee_cursor,
                limits.search,
            )?
            else {
                return Ok(None);
            };
            selected.into_charges()
        } else {
            let FundingPolicyResult::Selected(selected) =
                select_fixed_funding_policy(resources, problem.resource_cursor, limits.search)?
            else {
                return Ok(None);
            };
            let (assignment, totals, _, _) = selected.into_resource_parts();
            (assignment, totals, vector(n)?)
        };
        for ((hold, resource), fee) in holds.iter_mut().zip(totals.source_debits()).zip(&fees) {
            *hold = (*hold).max(
                resource
                    .checked_add(*fee)
                    .ok_or(FundingSearchError::Overflow)?,
            );
        }
        outcomes.push(FundingOutcomeAllocation {
            resources: assignment,
            resource_totals: totals,
            fee_debits: fees,
        });
    }
    let mut draws = Vec::new();
    draws
        .try_reserve_exact(count)
        .map_err(|_| FundingSearchError::AllocationFailed)?;
    for outcome in &outcomes {
        draws.push(outcome.resource_totals.source_debits());
    }
    let resource_priority = FundingFamilyResourcePriority::from_canonical_resource_draws(
        &draws,
        problem.resource_cursor,
        limits,
    )?;
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22, the ruling of 2026-11-24): the hold
    // total comes only after the comparison and the padded check of the caller, so a node whose
    // holds sum above U256::MAX is pruned or split instead of failing the search with Overflow.
    // It was:
    // let total_held = sum(&holds)?;
    // Ok(Some(FundingFamilyAllocation {
    //     outcomes,
    //     holds,
    //     total_held,
    //     resource_priority,
    // }))
    Ok(Some(RelaxedFamilyAllocation {
        outcomes,
        holds,
        resource_priority,
    }))
}

fn compare(
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22, the ruling of 2026-11-24): the
    // search compares relaxed optima, which have no hold total. It was:
    // left: &FundingFamilyAllocation,
    // right: &FundingFamilyAllocation,
    left: &RelaxedFamilyAllocation,
    right: &RelaxedFamilyAllocation,
    fee_cursor: usize,
) -> Result<Ordering, FundingFamilyError> {
    let resources = left.resource_priority.compare(&right.resource_priority)?;
    if resources != Ordering::Equal {
        return Ok(resources);
    }
    for (lhs, rhs) in left.outcomes.iter().zip(&right.outcomes) {
        let order = rhs.fee_debits[fee_cursor..]
            .iter()
            .chain(&rhs.fee_debits[..fee_cursor])
            .cmp(
                lhs.fee_debits[fee_cursor..]
                    .iter()
                    .chain(&lhs.fee_debits[..fee_cursor]),
            );
        if order != Ordering::Equal {
            return Ok(order);
        }
    }
    for (lhs, rhs) in left.outcomes.iter().zip(&right.outcomes) {
        for (left_row, right_row) in lhs.resources.iter().zip(&rhs.resources) {
            let order = left_row.cmp(right_row);
            if order != Ordering::Equal {
                return Ok(order);
            }
        }
    }
    Ok(Ordering::Equal)
}

pub fn optimize_funding_family(
    problem: FundingFamilyOptimizationProblem<'_>,
    limits: FundingFamilyLimits,
) -> Result<Option<FundingFamilyAllocation>, FundingFamilyError> {
    let (root, largest_charge) = validate(problem, limits)?;
    // Added by DR-131 (decision D-J): every accepted node holds at least the
    // charge of each case, so a charge above the exposure limit admits no node.
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): an exact comparison (D1): a charge
    // above U256::MAX exceeds the limit. It was: `if largest_charge > problem.exposure_limit {`
    if largest_charge.is_none_or(|charge| charge > problem.exposure_limit) {
        return Ok(None);
    }
    search_funding_family(problem, root, limits)
}

fn search_funding_family(
    problem: FundingFamilyOptimizationProblem<'_>,
    root: HoldBox,
    limits: FundingFamilyLimits,
) -> Result<Option<FundingFamilyAllocation>, FundingFamilyError> {
    let mut stack = Vec::new();
    push(&mut stack, root)?;
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22, the ruling of 2026-11-24): the
    // incumbent is a relaxed optimum with the hold total of its accepted node. It was:
    // `let mut best = None;`
    let mut best: Option<(RelaxedFamilyAllocation, U256)> = None;
    while let Some(bounds) = stack.pop() {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): an exact comparison of a U256
        // sum (D1): a sum that exceeds U256::MAX exceeds the limit. The u128 sum of u64 values
        // could not overflow. It was: `if sum(&bounds.lower)? > problem.exposure_limit {`
        if checked_amount_sum(&bounds.lower).is_none_or(|sum| sum > problem.exposure_limit) {
            continue;
        }
        let Some(relaxed) = relaxed_optimum(problem, &bounds, limits)? else {
            continue;
        };
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22, the ruling of 2026-11-24): the
        // incumbent sits beside its hold total. It was: `if let Some(incumbent) = &best {`
        if let Some((incumbent, _)) = &best {
            if compare(&relaxed, incumbent, problem.fee_cursor)? != Ordering::Less {
                continue;
            }
        }
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the padded total is an exact
        // U256 sum (D1): None means that it exceeds U256::MAX, which exceeds the limit. The u128
        // sum of u64 values could not overflow. After the ruling of 2026-11-24,
        // `accepted_hold_total` makes the padded check and only then computes the hold total.
        // let padded = relaxed.holds.iter().zip(&bounds.lower).try_fold(
        //     0_u128,
        //     |total, (actual, lower)| {
        //         total
        //             .checked_add(u128::from((*actual).max(*lower)))
        //             .ok_or(FundingSearchError::Overflow)
        //     },
        // )?;
        // if padded <= problem.exposure_limit {
        //     best = Some(relaxed);
        // } else {
        if let Some(total_held) =
            accepted_hold_total(&bounds.lower, &relaxed.holds, problem.exposure_limit)?
        {
            best = Some((relaxed, total_held));
        } else {
            drop(relaxed);
            split_hold_box(bounds, &mut stack)?;
        }
    }
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22, the ruling of 2026-11-24): the
    // selected relaxed optimum gets the hold total of its accepted node. It was: `Ok(best)`
    Ok(best.map(|(relaxed, total_held)| FundingFamilyAllocation {
        outcomes: relaxed.outcomes,
        holds: relaxed.holds,
        total_held,
        resource_priority: relaxed.resource_priority,
    }))
}

pub fn verify_funding_family_allocation(
    problem: FundingFamilyOptimizationProblem<'_>,
    proposal: FundingFamilyProposal<'_>,
    limits: FundingFamilyLimits,
) -> Result<bool, FundingFamilyError> {
    let Some(expected) = optimize_funding_family(problem, limits)? else {
        return Ok(false);
    };
    let n = problem.capacities.len();
    if proposal.holds != expected.holds || proposal.outcomes.len() != expected.outcomes.len() {
        return Ok(false);
    }
    for (supplied, correct) in proposal.outcomes.iter().zip(&expected.outcomes) {
        if supplied.fee_debits != correct.fee_debits || supplied.resources.len() != n {
            return Ok(false);
        }
        for (row, expected_row) in supplied.resources.iter().zip(&correct.resources) {
            if row != expected_row {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

#[cfg(test)]
#[path = "funding_family_optimizer_tests.rs"]
mod tests;
