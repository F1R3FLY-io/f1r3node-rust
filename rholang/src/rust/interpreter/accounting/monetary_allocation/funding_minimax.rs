// Added by the dev merge of 2026-11-18 (DR-138 item 22): dev's token amount.
use shared::rust::u256::U256;

// Added by the dev merge of 2026-11-18 (DR-138 item 22): the checked U256 midpoint.
use super::floor_midpoint;
use super::funding_feasibility::filled_vec;
use super::{
    allocate_capped_max_min, certify_funding_minimax, solve_box_funding_feasibility,
    solve_funding_feasibility, FundingAssignmentTotals, FundingBoxFeasibility, FundingBoxProblem,
    FundingFeasibility, FundingMinimaxCertificate, FundingMinimaxProblem, FundingSearchError,
    FundingSearchLimits,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FundingMinimaxRankResult {
    Optimal {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the assignment cells are U256
        // token amounts (D1). It was: `assignment: Vec<Vec<u64>>,`
        assignment: Vec<Vec<U256>>,
        totals: FundingAssignmentTotals,
        certificate: FundingMinimaxCertificate,
    },
    Infeasible {
        selected_obligations: Vec<bool>,
    },
}

fn exact_transfer(
    problem: FundingMinimaxProblem<'_>,
    totals: &FundingAssignmentTotals,
    receiver: usize,
    donor: usize,
    limits: FundingSearchLimits,
) -> Result<FundingFeasibility, FundingSearchError> {
    let count = problem.capacities.len();
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the proposed debits are U256 token
    // amounts (D1). It was: `let mut proposed = filled_vec(count, 0_u64)?;`
    let mut proposed = filled_vec(count, U256::ZERO)?;
    proposed.copy_from_slice(totals.source_debits());
    proposed[donor] = proposed[donor]
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the debit is a U256 token amount
        // (D1). It was: `.checked_sub(1)`
        .checked_sub(U256::ONE)
        .ok_or(FundingSearchError::InvalidResult)?;
    proposed[receiver] = proposed[receiver]
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the debit is a U256 token amount
        // (D1). It was: `.checked_add(1)`
        .checked_add(U256::ONE)
        .ok_or(FundingSearchError::InvalidResult)?;
    if proposed[receiver] > problem.capacities[receiver] {
        return Err(FundingSearchError::InvalidResult);
    }
    solve_funding_feasibility(&proposed, problem.obligations, problem.eligible, limits)
}

pub fn solve_fixed_funding_minimax_rank(
    problem: FundingMinimaxProblem<'_>,
    limits: FundingSearchLimits,
) -> Result<FundingMinimaxRankResult, FundingSearchError> {
    let (mut assignment, mut totals) = match solve_funding_feasibility(
        problem.capacities,
        problem.obligations,
        problem.eligible,
        limits,
    )? {
        FundingFeasibility::Feasible { assignment, totals } => (assignment, totals),
        FundingFeasibility::Infeasible {
            selected_obligations,
        } => {
            return Ok(FundingMinimaxRankResult::Infeasible {
                selected_obligations,
            });
        }
    };
    let count = problem.capacities.len();
    if problem.eligible.iter().flatten().all(|allowed| *allowed) {
        let allocation =
            allocate_capped_max_min(problem.capacities, totals.total(), 0, limits.source_cap)
                .map_err(|_| FundingSearchError::InvalidResult)?;
        match solve_funding_feasibility(
            &allocation.debits,
            problem.obligations,
            problem.eligible,
            limits,
        )? {
            FundingFeasibility::Feasible {
                assignment: next,
                totals: next_totals,
            } => {
                assignment = next;
                totals = next_totals;
            }
            FundingFeasibility::Infeasible { .. } => return Err(FundingSearchError::InvalidResult),
        }
    } else {
        let mut frozen = filled_vec(count, false)?;
        let mut block = filled_vec(count, false)?;
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the bounds are U256 token
        // amounts (D1).
        // let mut lower = filled_vec(count, 0_u64)?;
        // let mut upper = filled_vec(count, 0_u64)?;
        let mut lower = filled_vec(count, U256::ZERO)?;
        let mut upper = filled_vec(count, U256::ZERO)?;
        let mut remaining = count;
        while remaining > 0 {
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the level is a U256 token
            // amount (D1). It was: `let mut lo = 0_u64;`
            let mut lo = U256::ZERO;
            let mut hi = totals
                .source_debits()
                .iter()
                .zip(&frozen)
                .filter(|(_, fixed)| !**fixed)
                .map(|(value, _)| *value)
                .max()
                .ok_or(FundingSearchError::InvalidResult)?;
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the level search runs on
            // U256 token amounts (D1). The midpoint and the increment are checked; their guards (lo
            // < hi, and mid < hi) make the checks unreachable. Each step keeps half of the hi - lo
            // + 1 candidate levels, so a level takes at most bit_length(hi) <= 256 iterations; the
            // test build records the count of each level and checks this bound.
            // while lo < hi {
            //     let mid = lo + (hi - lo) / 2;
            #[cfg(test)]
            let initial_high = hi;
            #[cfg(test)]
            let mut iterations = 0_u32;
            while lo < hi {
                #[cfg(test)]
                {
                    iterations += 1;
                }
                let mid = floor_midpoint(lo, hi).ok_or(FundingSearchError::InvalidResult)?;
                for i in 0..count {
                    lower[i] = if frozen[i] {
                        totals.source_debits()[i]
                    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the lower bound is a
                    // U256 token amount (D1).
                    // } else {
                    //     0
                    // };
                    } else {
                        U256::ZERO
                    };
                    upper[i] = if frozen[i] {
                        lower[i]
                    } else {
                        problem.capacities[i].min(mid)
                    };
                }
                match solve_box_funding_feasibility(
                    FundingBoxProblem {
                        lower: &lower,
                        upper: &upper,
                        obligations: problem.obligations,
                        eligible: problem.eligible,
                    },
                    limits,
                )? {
                    FundingBoxFeasibility::Feasible {
                        assignment: next,
                        totals: next_totals,
                    } => {
                        hi = mid;
                        assignment = next;
                        totals = next_totals;
                    }
                    FundingBoxFeasibility::UpperDeficit { .. }
                    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a checked U256
                    // increment (D1); mid < hi, so the check is unreachable. After the search, the
                    // test build records the iteration count of the level.
                    // | FundingBoxFeasibility::LowerDeficit { .. } => lo = mid + 1,
                    //                 }
                    //             }
                    | FundingBoxFeasibility::LowerDeficit { .. } => {
                        lo = mid
                            .checked_add(U256::ONE)
                            .ok_or(FundingSearchError::InvalidResult)?
                    }
                }
            }
            #[cfg(test)]
            tests::record_level_iterations(initial_high, iterations);
            let level = lo;
            for donor in 0..count {
                if frozen[donor] || totals.source_debits()[donor] != level {
                    continue;
                }
                for receiver in 0..count {
                    if frozen[receiver]
                        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the level and
                        // the debit are U256 token amounts (D1). The floored difference uses
                        // `monus` at this named site (D9, L1). It was: `||
                        // level.saturating_sub(totals.source_debits()[receiver]) < 2`
                        || level.monus(totals.source_debits()[receiver]) < U256::from_u64(2)
                        || totals.source_debits()[receiver] == problem.capacities[receiver]
                    {
                        continue;
                    }
                    if let FundingFeasibility::Feasible {
                        assignment: next,
                        totals: next_totals,
                    } = exact_transfer(problem, &totals, receiver, donor, limits)?
                    {
                        assignment = next;
                        totals = next_totals;
                        break;
                    }
                }
            }
            block.fill(false);
            for donor in 0..count {
                if frozen[donor] || totals.source_debits()[donor] != level {
                    continue;
                }
                block[donor] = true;
                // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the level is a U256
                // token amount (D1). It was: `if level == 0 {`
                if level.is_zero() {
                    continue;
                }
                for receiver in 0..count {
                    if frozen[receiver]
                        || block[receiver]
                        || totals.source_debits()[receiver] == problem.capacities[receiver]
                    {
                        continue;
                    }
                    if let FundingFeasibility::Feasible { .. } =
                        exact_transfer(problem, &totals, receiver, donor, limits)?
                    {
                        block[receiver] = true;
                    }
                }
            }
            let before = remaining;
            for i in 0..count {
                if block[i] {
                    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the level and the
                    // debit are U256 token amounts (D1). The floored difference uses `monus` at
                    // this named site (D9, L1). It was: `if frozen[i] ||
                    // level.saturating_sub(totals.source_debits()[i]) > 1 {`
                    if frozen[i] || level.monus(totals.source_debits()[i]) > U256::ONE {
                        return Err(FundingSearchError::InvalidResult);
                    }
                    frozen[i] = true;
                    remaining -= 1;
                }
            }
            if before == remaining {
                return Err(FundingSearchError::InvalidResult);
            }
        }
    }
    let verified = problem.check_assignment(&assignment, limits)?;
    if verified != totals {
        return Err(FundingSearchError::InvalidResult);
    }
    let certificate = certify_funding_minimax(problem, &assignment, limits)?
        .ok_or(FundingSearchError::InvalidResult)?;
    Ok(FundingMinimaxRankResult::Optimal {
        assignment,
        totals,
        certificate,
    })
}

#[cfg(test)]
#[path = "funding_minimax_tests.rs"]
mod tests;
