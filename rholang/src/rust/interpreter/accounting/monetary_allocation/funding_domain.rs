// Added by the dev merge of 2026-11-18 (DR-138 item 22): dev's token amount.
use shared::rust::u256::U256;

use super::funding_feasibility::filled_vec;
use super::{
    build_funding_domain_counterexample, solve_funding_feasibility, FundingAssignmentTotals,
    FundingDomainCounterexample, FundingFeasibility, FundingSearchError, FundingSearchLimits,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FundingDomainClassification {
    Infeasible {
        selected_obligations: Vec<bool>,
    },
    Unrestricted {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the assignment cells are U256
        // token amounts (D1). It was: `assignment: Vec<Vec<u64>>,`
        assignment: Vec<Vec<U256>>,
        totals: FundingAssignmentTotals,
    },
    Restricted {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the assignment cells are U256
        // token amounts (D1). It was: `assignment: Vec<Vec<u64>>,`
        assignment: Vec<Vec<U256>>,
        totals: FundingAssignmentTotals,
        counterexample: FundingDomainCounterexample,
    },
}

pub fn classify_fixed_funding_domain(
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the obligations
    // are U256 token amounts (D1).
    // capacities: &[u64],
    // obligations: &[u64],
    capacities: &[U256],
    obligations: &[U256],
    eligible: &[Vec<bool>],
    limits: FundingSearchLimits,
) -> Result<FundingDomainClassification, FundingSearchError> {
    let (assignment, totals) =
        match solve_funding_feasibility(capacities, obligations, eligible, limits)? {
            FundingFeasibility::Feasible { assignment, totals } => (assignment, totals),
            FundingFeasibility::Infeasible {
                selected_obligations,
            } => {
                return Ok(FundingDomainClassification::Infeasible {
                    selected_obligations,
                });
            }
        };
    let total = totals.total();
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the total is a U256 token amount
    // (D1). It was: `if total == 0 {`
    if total.is_zero() {
        return Ok(FundingDomainClassification::Unrestricted { assignment, totals });
    }
    let mut transposed = filled_vec(obligations.len(), Vec::new())?;
    for (j, row) in transposed.iter_mut().enumerate() {
        *row = filled_vec(capacities.len(), false)?;
        for (i, allowed) in row.iter_mut().enumerate() {
            *allowed = eligible[i][j];
        }
    }
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the excluded capacities are U256
    // token amounts (D1). It was: `let mut excluded = filled_vec(capacities.len(), 0_u64)?;`
    let mut excluded = filled_vec(capacities.len(), U256::ZERO)?;
    let mut selected_sources = filled_vec(capacities.len(), false)?;
    let transposed_limits = FundingSearchLimits {
        source_cap: limits.obligation_cap,
        obligation_cap: limits.source_cap,
    };
    for (j, amount) in obligations
        .iter()
        .enumerate()
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the obligation is a U256 token
        // amount (D1). It was: `.filter(|(_, amount)| **amount > 0)`
        .filter(|(_, amount)| !amount.is_zero())
    {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the excluded capacities are U256
        // token amounts (D1), and their comparison with the remainder is exact: None means that the
        // excluded total exceeds U256::MAX, which exceeds the remainder. The remainder is a checked
        // difference; the total of a feasible assignment equals the sum of the obligations, so the
        // check is unreachable. The u128 sum of u64 capacities could not overflow, so its Overflow
        // error could not occur.
        // let mut excluded_total = 0_u128;
        // for i in 0..capacities.len() {
        //     selected_sources[i] = !eligible[i][j];
        //     excluded[i] = if selected_sources[i] {
        //         capacities[i]
        //     } else {
        //         0
        //     };
        //     excluded_total = excluded_total
        //         .checked_add(u128::from(excluded[i]))
        //         .ok_or(FundingSearchError::Overflow)?;
        // }
        // if excluded_total <= u128::from(total - amount) {
        let mut excluded_total = Some(U256::ZERO);
        for i in 0..capacities.len() {
            selected_sources[i] = !eligible[i][j];
            excluded[i] = if selected_sources[i] {
                capacities[i]
            } else {
                U256::ZERO
            };
            excluded_total = excluded_total.and_then(|sum| sum.checked_add(excluded[i]));
        }
        let remainder = total
            .checked_sub(*amount)
            .ok_or(FundingSearchError::InvalidResult)?;
        if excluded_total.is_some_and(|sum| sum <= remainder) {
            match solve_funding_feasibility(obligations, &excluded, &transposed, transposed_limits)?
            {
                FundingFeasibility::Feasible { .. } => continue,
                FundingFeasibility::Infeasible {
                    selected_obligations,
                } => {
                    for (selected, certified) in
                        selected_sources.iter_mut().zip(selected_obligations)
                    {
                        *selected &= certified;
                    }
                }
            }
        }
        let counterexample = build_funding_domain_counterexample(
            capacities,
            obligations,
            eligible,
            &selected_sources,
            limits,
        )?
        .ok_or(FundingSearchError::InvalidResult)?;
        return Ok(FundingDomainClassification::Restricted {
            assignment,
            totals,
            counterexample,
        });
    }
    Ok(FundingDomainClassification::Unrestricted { assignment, totals })
}
