// Added by the dev merge of 2026-11-18 (DR-138 item 22): dev's token amount.
use shared::rust::u256::U256;

// Added by the dev merge of 2026-11-18 (DR-138 item 22): the checked U256 midpoint.
use super::floor_midpoint;
use super::funding_feasibility::filled_vec;
use super::{
    check_funding_cell_deficit, solve_funding_cell_bound, solve_funding_feasibility,
    FundingAssignmentError, FundingAssignmentTotals, FundingCellQuery, FundingFeasibility,
    FundingMinimaxProblem, FundingSearchError, FundingSearchLimits,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FundingEntryMinimum {
    Zero,
    Deficit { selected_obligations: Vec<bool> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FundingWitnessCertificate {
    entries: Vec<FundingEntryMinimum>,
}

impl FundingWitnessCertificate {
    pub fn entries(&self) -> &[FundingEntryMinimum] { &self.entries }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FundingWitnessResult {
    Canonical {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the assignment cells are U256
        // token amounts (D1). It was: `assignment: Vec<Vec<u64>>,`
        assignment: Vec<Vec<U256>>,
        totals: FundingAssignmentTotals,
        certificate: FundingWitnessCertificate,
    },
    Infeasible {
        selected_obligations: Vec<bool>,
    },
}

struct WitnessResidual {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the residual contributions and
    // obligations are U256 token amounts (D1).
    // contributions: Vec<u64>,
    // obligations: Vec<u64>,
    contributions: Vec<U256>,
    obligations: Vec<U256>,
    eligible: Vec<Vec<bool>>,
}

impl WitnessResidual {
    fn new(problem: FundingMinimaxProblem<'_>) -> Result<Self, FundingSearchError> {
        let n = problem.capacities.len();
        let m = problem.obligations.len();
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the residual contributions and
        // obligations are U256 token amounts (D1).
        // let mut contributions = filled_vec(n, 0_u64)?;
        // let mut obligations = filled_vec(m, 0_u64)?;
        let mut contributions = filled_vec(n, U256::ZERO)?;
        let mut obligations = filled_vec(m, U256::ZERO)?;
        let mut eligible = filled_vec(n, Vec::new())?;
        contributions.copy_from_slice(problem.capacities);
        obligations.copy_from_slice(problem.obligations);
        for (row, original) in eligible.iter_mut().zip(problem.eligible) {
            *row = filled_vec(m, false)?;
            row.copy_from_slice(original);
        }
        Ok(Self {
            contributions,
            obligations,
            eligible,
        })
    }

    fn problem(&self) -> FundingMinimaxProblem<'_> {
        FundingMinimaxProblem {
            capacities: &self.contributions,
            obligations: &self.obligations,
            eligible: &self.eligible,
        }
    }

    fn freeze(
        &mut self,
        source: usize,
        obligation: usize,
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the frozen amount is a U256
        // token amount (D1). It was: `amount: u64,`
        amount: U256,
    ) -> Result<(), FundingSearchError> {
        let contribution = self.contributions[source]
            .checked_sub(amount)
            .ok_or(FundingSearchError::InvalidResult)?;
        let demand = self.obligations[obligation]
            .checked_sub(amount)
            .ok_or(FundingSearchError::InvalidResult)?;
        self.contributions[source] = contribution;
        self.obligations[obligation] = demand;
        self.eligible[source][obligation] = false;
        Ok(())
    }
}

fn validate_exact_totals(
    problem: FundingMinimaxProblem<'_>,
    limits: FundingSearchLimits,
) -> Result<usize, FundingSearchError> {
    let n = problem.capacities.len();
    let m = problem.obligations.len();
    if n == 0 {
        return Err(FundingAssignmentError::EmptySources.into());
    }
    if n > limits.source_cap.get() {
        return Err(FundingAssignmentError::TooManySources.into());
    }
    if m > limits.obligation_cap.get() {
        return Err(FundingAssignmentError::TooManyObligations.into());
    }
    if problem.eligible.len() != n || problem.eligible.iter().any(|row| row.len() != m) {
        return Err(FundingAssignmentError::InvalidDimensions.into());
    }
    let rows = problem
        .capacities
        .iter()
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the
        // obligations are U256 token amounts (D1). The two sums are compared with each other, so
        // they keep FundingAssignmentError::Overflow, which now fires above U256::MAX (D15). It
        // was: `.try_fold(0_u64, |sum, value| sum.checked_add(*value))`
        .try_fold(U256::ZERO, |sum, value| sum.checked_add(*value))
        .ok_or(FundingAssignmentError::Overflow)?;
    let columns = problem
        .obligations
        .iter()
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the
        // obligations are U256 token amounts (D1). The two sums are compared with each other, so
        // they keep FundingAssignmentError::Overflow, which now fires above U256::MAX (D15). It
        // was: `.try_fold(0_u64, |sum, value| sum.checked_add(*value))`
        .try_fold(U256::ZERO, |sum, value| sum.checked_add(*value))
        .ok_or(FundingAssignmentError::Overflow)?;
    if rows != columns {
        return Err(FundingSearchError::UnequalFundingTotals);
    }
    n.checked_mul(m).ok_or(FundingSearchError::Overflow)
}

pub fn check_fixed_funding_witness(
    problem: FundingMinimaxProblem<'_>,
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the assignment cells are U256 token
    // amounts (D1). It was: `assignment: &[Vec<u64>],`
    assignment: &[Vec<U256>],
    entries: &[FundingEntryMinimum],
    limits: FundingSearchLimits,
) -> Result<bool, FundingSearchError> {
    let cells = validate_exact_totals(problem, limits)?;
    let totals = problem.check_assignment(assignment, limits)?;
    if entries.len() != cells || totals.source_debits() != problem.capacities {
        return Ok(false);
    }
    let mut residual = WitnessResidual::new(problem)?;
    let mut proofs = entries.iter();
    for (i, row) in assignment.iter().enumerate() {
        for (j, amount) in row.iter().copied().enumerate() {
            match proofs.next().ok_or(FundingSearchError::InvalidResult)? {
                FundingEntryMinimum::Zero => {
                    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the cell amount is a
                    // U256 token amount (D1). It was: `if amount != 0 {`
                    if !amount.is_zero() {
                        return Ok(false);
                    }
                }
                FundingEntryMinimum::Deficit {
                    selected_obligations,
                } => {
                    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the cell amount is a
                    // U256 token amount (D1). It was: `if amount == 0 {`
                    if amount.is_zero() {
                        return Ok(false);
                    }
                    let query = FundingCellQuery {
                        exact: residual.problem(),
                        source: i,
                        obligation: j,
                        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a checked U256
                        // decrement (D1). Its guard (the amount is not zero) makes the check
                        // unreachable. It was: `maximum: amount - 1,`
                        maximum: amount
                            .checked_sub(U256::ONE)
                            .ok_or(FundingSearchError::InvalidResult)?,
                    };
                    if !check_funding_cell_deficit(query, selected_obligations, limits)? {
                        return Ok(false);
                    }
                }
            }
            residual.freeze(i, j, amount)?;
        }
    }
    Ok(residual
        .contributions
        .iter()
        .chain(&residual.obligations)
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the residual amounts are U256
        // token amounts (D1). It was: `.all(|value| *value == 0))`
        .all(|value| value.is_zero()))
}

pub fn select_fixed_funding_witness(
    problem: FundingMinimaxProblem<'_>,
    limits: FundingSearchLimits,
) -> Result<FundingWitnessResult, FundingSearchError> {
    let cells = validate_exact_totals(problem, limits)?;
    let mut working = match solve_funding_feasibility(
        problem.capacities,
        problem.obligations,
        problem.eligible,
        limits,
    )? {
        FundingFeasibility::Feasible { assignment, .. } => assignment,
        FundingFeasibility::Infeasible {
            selected_obligations,
        } => {
            return Ok(FundingWitnessResult::Infeasible {
                selected_obligations,
            })
        }
    };
    let n = problem.capacities.len();
    let m = problem.obligations.len();
    let mut residual = WitnessResidual::new(problem)?;
    let mut assignment = filled_vec(n, Vec::new())?;
    for row in &mut assignment {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the assignment cells are U256
        // token amounts (D1). It was: `*row = filled_vec(m, 0_u64)?;`
        *row = filled_vec(m, U256::ZERO)?;
    }
    let mut entries = Vec::new();
    entries
        .try_reserve_exact(cells)
        .map_err(|_| FundingSearchError::AllocationFailed)?;
    for (i, row) in assignment.iter_mut().enumerate() {
        for (j, selected) in row.iter_mut().enumerate() {
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the cell bound is a U256
            // token amount (D1). It was: `let mut lower = 0;`
            let mut lower = U256::ZERO;
            let mut upper = working[i][j];
            while lower < upper {
                // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a checked U256 midpoint
                // (D1). Its guard (lower < upper) makes the check unreachable. A cell takes at most
                // bit_length(cell) <= 256 iterations. It was: `let middle = lower + (upper - lower)
                // / 2;`
                let middle =
                    floor_midpoint(lower, upper).ok_or(FundingSearchError::InvalidResult)?;
                let query = FundingCellQuery {
                    exact: residual.problem(),
                    source: i,
                    obligation: j,
                    maximum: middle,
                };
                match solve_funding_cell_bound(query, limits)? {
                    FundingFeasibility::Feasible {
                        assignment: next, ..
                    } => {
                        if next[i][j] < lower || next[i][j] > middle {
                            return Err(FundingSearchError::InvalidResult);
                        }
                        upper = next[i][j];
                        working = next;
                    }
                    FundingFeasibility::Infeasible { .. } => {
                        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the cell bound
                        // is a U256 token amount (D1). It was: `lower =
                        // middle.checked_add(1).ok_or(FundingSearchError::Overflow)?`
                        lower = middle
                            .checked_add(U256::ONE)
                            .ok_or(FundingSearchError::Overflow)?
                    }
                }
            }
            if working[i][j] != lower {
                return Err(FundingSearchError::InvalidResult);
            }
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the cell bound is a U256
            // token amount (D1). It was: `let proof = if lower == 0 {`
            let proof = if lower.is_zero() {
                FundingEntryMinimum::Zero
            } else {
                let query = FundingCellQuery {
                    exact: residual.problem(),
                    source: i,
                    obligation: j,
                    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a checked U256
                    // decrement (D1). Its guard (the bound is not zero) makes the check
                    // unreachable. It was: `maximum: lower - 1,`
                    maximum: lower
                        .checked_sub(U256::ONE)
                        .ok_or(FundingSearchError::InvalidResult)?,
                };
                match solve_funding_cell_bound(query, limits)? {
                    FundingFeasibility::Infeasible {
                        selected_obligations,
                    } => FundingEntryMinimum::Deficit {
                        selected_obligations,
                    },
                    FundingFeasibility::Feasible { .. } => {
                        return Err(FundingSearchError::InvalidResult)
                    }
                }
            };
            entries.push(proof);
            *selected = lower;
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the cell is a U256 token
            // amount (D1). It was: `working[i][j] = 0;`
            working[i][j] = U256::ZERO;
            residual.freeze(i, j, lower)?;
        }
    }
    let totals = problem.check_assignment(&assignment, limits)?;
    if !check_fixed_funding_witness(problem, &assignment, &entries, limits)? {
        return Err(FundingSearchError::InvalidResult);
    }
    Ok(FundingWitnessResult::Canonical {
        assignment,
        totals,
        certificate: FundingWitnessCertificate { entries },
    })
}

#[cfg(test)]
#[path = "funding_witness_tests.rs"]
mod tests;
