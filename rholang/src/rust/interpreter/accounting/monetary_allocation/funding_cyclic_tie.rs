// Added by the dev merge of 2026-11-18 (DR-138 item 22): dev's token amount.
use shared::rust::u256::U256;

// Added by the dev merge of 2026-11-18 (DR-138 item 22): the checked U256 midpoint.
use super::ceil_midpoint;
use super::funding_feasibility::filled_vec;
use super::{
    check_lower_funding_cut, solve_box_funding_feasibility, FundingAssignmentTotals,
    FundingBoxFeasibility, FundingBoxProblem, FundingOptimalDomain, FundingSearchError,
    FundingSearchLimits,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FundingPrefixExclusion {
    Capacity,
    LowerCut { selected_sources: Vec<bool> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FundingCyclicTieCertificate {
    exclusions: Vec<FundingPrefixExclusion>,
}

impl FundingCyclicTieCertificate {
    pub fn exclusions(&self) -> &[FundingPrefixExclusion] { &self.exclusions }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FundingCyclicTieSelection {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the assignment cells are U256 token
    // amounts (D1). It was: `pub assignment: Vec<Vec<u64>>,`
    pub assignment: Vec<Vec<U256>>,
    pub totals: FundingAssignmentTotals,
    pub certificate: FundingCyclicTieCertificate,
}

fn copied_bounds(
    domain: &FundingOptimalDomain,
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the bounds are U256 token amounts (D1).
    // It was: `) -> Result<(Vec<u64>, Vec<u64>), FundingSearchError> {`
) -> Result<(Vec<U256>, Vec<U256>), FundingSearchError> {
    let problem = domain.problem();
    let count = problem.upper.len();
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the bounds are U256 token amounts
    // (D1).
    // let mut lower = filled_vec(count, 0_u64)?;
    // let mut upper = filled_vec(count, 0_u64)?;
    let mut lower = filled_vec(count, U256::ZERO)?;
    let mut upper = filled_vec(count, U256::ZERO)?;
    lower.copy_from_slice(problem.lower);
    upper.copy_from_slice(problem.upper);
    Ok((lower, upper))
}

pub fn check_funding_cyclic_tie_certificate(
    domain: &FundingOptimalDomain,
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the assignment cells are U256 token
    // amounts (D1). It was: `assignment: &[Vec<u64>],`
    assignment: &[Vec<U256>],
    cursor: usize,
    exclusions: &[FundingPrefixExclusion],
    limits: FundingSearchLimits,
) -> Result<bool, FundingSearchError> {
    let count = domain.problem().upper.len();
    if cursor >= count {
        return Err(FundingSearchError::InvalidPriorityCursor);
    }
    let totals = domain.check_assignment(assignment, limits)?;
    if exclusions.len() != count {
        return Ok(false);
    }
    let (mut lower, mut upper) = copied_bounds(domain)?;
    let mut position = cursor;
    for exclusion in exclusions {
        let selected = totals.source_debits()[position];
        match exclusion {
            FundingPrefixExclusion::Capacity => {
                if selected != upper[position] {
                    return Ok(false);
                }
            }
            FundingPrefixExclusion::LowerCut { selected_sources } => {
                if selected >= upper[position] {
                    return Ok(false);
                }
                lower[position] = selected
                    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the bound is a U256
                    // token amount (D1). It was: `.checked_add(1)`
                    .checked_add(U256::ONE)
                    .ok_or(FundingSearchError::Overflow)?;
                let probe = FundingBoxProblem {
                    lower: &lower,
                    upper: &upper,
                    ..domain.problem()
                };
                if !check_lower_funding_cut(probe, selected_sources, limits)? {
                    return Ok(false);
                }
            }
        }
        lower[position] = selected;
        upper[position] = selected;
        position = if position == count - 1 {
            0
        } else {
            position + 1
        };
    }
    Ok(true)
}

pub fn select_funding_cyclic_tie(
    domain: &FundingOptimalDomain,
    cursor: usize,
    limits: FundingSearchLimits,
) -> Result<FundingCyclicTieSelection, FundingSearchError> {
    let count = domain.problem().upper.len();
    if cursor >= count {
        return Err(FundingSearchError::InvalidPriorityCursor);
    }
    let (mut assignment, mut totals) =
        match solve_box_funding_feasibility(domain.problem(), limits)? {
            FundingBoxFeasibility::Feasible { assignment, totals } => (assignment, totals),
            FundingBoxFeasibility::UpperDeficit { .. }
            | FundingBoxFeasibility::LowerDeficit { .. } => {
                return Err(FundingSearchError::InvalidResult)
            }
        };
    let (mut lower, mut upper) = copied_bounds(domain)?;
    let mut exclusions = Vec::new();
    exclusions
        .try_reserve_exact(count)
        .map_err(|_| FundingSearchError::AllocationFailed)?;
    let mut position = cursor;
    for _ in 0..count {
        let mut low = totals.source_debits()[position];
        let mut high = upper[position].min(totals.total());
        while low < high {
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a checked U256 midpoint
            // (D1). Its guard (low < high) makes the check unreachable. A position takes at most
            // bit_length(high - low) <= 256 iterations. It was: `let middle = low + (high -
            // low).div_ceil(2);`
            let middle = ceil_midpoint(low, high).ok_or(FundingSearchError::InvalidResult)?;
            lower[position] = middle;
            match solve_box_funding_feasibility(
                FundingBoxProblem {
                    lower: &lower,
                    upper: &upper,
                    ..domain.problem()
                },
                limits,
            )? {
                FundingBoxFeasibility::Feasible {
                    assignment: next,
                    totals: next_totals,
                } => {
                    let value = next_totals.source_debits()[position];
                    if value < middle || value > high {
                        return Err(FundingSearchError::InvalidResult);
                    }
                    low = value;
                    assignment = next;
                    totals = next_totals;
                }
                // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a checked U256 decrement
                // (D1). The midpoint exceeds `low`, so the check is unreachable. It was:
                // `FundingBoxFeasibility::LowerDeficit { .. } => high = middle - 1,`
                FundingBoxFeasibility::LowerDeficit { .. } => {
                    high = middle
                        .checked_sub(U256::ONE)
                        .ok_or(FundingSearchError::InvalidResult)?
                }
                FundingBoxFeasibility::UpperDeficit { .. } => {
                    return Err(FundingSearchError::InvalidResult)
                }
            }
        }
        if totals.source_debits()[position] != low {
            return Err(FundingSearchError::InvalidResult);
        }
        let exclusion = if low == upper[position] {
            FundingPrefixExclusion::Capacity
        } else {
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the bound is a U256 token
            // amount (D1). It was: `lower[position] =
            // low.checked_add(1).ok_or(FundingSearchError::Overflow)?;`
            lower[position] = low
                .checked_add(U256::ONE)
                .ok_or(FundingSearchError::Overflow)?;
            match solve_box_funding_feasibility(
                FundingBoxProblem {
                    lower: &lower,
                    upper: &upper,
                    ..domain.problem()
                },
                limits,
            )? {
                FundingBoxFeasibility::LowerDeficit { selected_sources } => {
                    FundingPrefixExclusion::LowerCut { selected_sources }
                }
                FundingBoxFeasibility::Feasible { .. }
                | FundingBoxFeasibility::UpperDeficit { .. } => {
                    return Err(FundingSearchError::InvalidResult)
                }
            }
        };
        exclusions.push(exclusion);
        lower[position] = low;
        upper[position] = low;
        position = if position == count - 1 {
            0
        } else {
            position + 1
        };
    }
    if domain.check_assignment(&assignment, limits)? != totals
        || !check_funding_cyclic_tie_certificate(domain, &assignment, cursor, &exclusions, limits)?
    {
        return Err(FundingSearchError::InvalidResult);
    }
    Ok(FundingCyclicTieSelection {
        assignment,
        totals,
        certificate: FundingCyclicTieCertificate { exclusions },
    })
}
