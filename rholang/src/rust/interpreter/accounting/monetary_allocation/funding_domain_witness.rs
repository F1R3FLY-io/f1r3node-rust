// Added by the dev merge of 2026-11-18 (DR-138 item 22): dev's token amount.
use shared::rust::u256::U256;

use super::funding_feasibility::filled_vec;
use super::{
    check_funding_deficit, FundingAssignmentError, FundingSearchError, FundingSearchLimits,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FundingDomainCounterexample {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the contributions are U256 token
    // amounts (D1). It was: `contributions: Vec<u64>,`
    contributions: Vec<U256>,
    selected_obligations: Vec<bool>,
}

#[derive(Clone, Copy, Debug)]
pub struct FundingDomainCounterexampleView<'a> {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the contributions are U256 token
    // amounts (D1). It was: `pub contributions: &'a [u64],`
    pub contributions: &'a [U256],
    pub selected_obligations: &'a [bool],
}

impl FundingDomainCounterexample {
    pub fn view(&self) -> FundingDomainCounterexampleView<'_> {
        FundingDomainCounterexampleView {
            contributions: &self.contributions,
            selected_obligations: &self.selected_obligations,
        }
    }
}

fn validate_problem(
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the obligations
    // are U256 token amounts (D1).
    // capacities: &[u64],
    // obligations: &[u64],
    capacities: &[U256],
    obligations: &[U256],
    eligible: &[Vec<bool>],
    limits: FundingSearchLimits,
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the total is a U256 token amount (D1).
    // It was: `) -> Result<u64, FundingSearchError> {`
) -> Result<U256, FundingSearchError> {
    if capacities.is_empty() {
        return Err(FundingAssignmentError::EmptySources.into());
    }
    if capacities.len() > limits.source_cap.get() {
        return Err(FundingAssignmentError::TooManySources.into());
    }
    if obligations.len() > limits.obligation_cap.get() {
        return Err(FundingAssignmentError::TooManyObligations.into());
    }
    if eligible.len() != capacities.len()
        || eligible.iter().any(|row| row.len() != obligations.len())
    {
        return Err(FundingAssignmentError::InvalidDimensions.into());
    }
    let total = obligations
        .iter()
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the obligations are U256 token
        // amounts (D1). Overflow now fires above U256::MAX. It was: `.try_fold(0_u64, |sum, amount|
        // sum.checked_add(*amount))`
        .try_fold(U256::ZERO, |sum, amount| sum.checked_add(*amount))
        .ok_or(FundingAssignmentError::Overflow)?;
    Ok(total)
}

pub fn check_funding_domain_counterexample(
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the obligations
    // are U256 token amounts (D1).
    // capacities: &[u64],
    // obligations: &[u64],
    capacities: &[U256],
    obligations: &[U256],
    eligible: &[Vec<bool>],
    witness: FundingDomainCounterexampleView<'_>,
    limits: FundingSearchLimits,
) -> Result<bool, FundingSearchError> {
    let total = validate_problem(capacities, obligations, eligible, limits)?;
    if witness.contributions.len() != capacities.len()
        || witness.selected_obligations.len() != obligations.len()
    {
        return Err(FundingAssignmentError::InvalidDimensions.into());
    }
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the funded amount is a U256 token
    // amount (D1); its checked sum stays exact. It was: `let mut funded = 0_u64;`
    let mut funded = U256::ZERO;
    for (&amount, &capacity) in witness.contributions.iter().zip(capacities) {
        if amount > capacity {
            return Ok(false);
        }
        let Some(next) = funded.checked_add(amount) else {
            return Ok(false);
        };
        funded = next;
    }
    if funded != total {
        return Ok(false);
    }
    check_funding_deficit(
        witness.contributions,
        obligations,
        eligible,
        witness.selected_obligations,
        limits.source_cap,
        limits.obligation_cap,
    )
    .map_err(Into::into)
}

pub fn build_funding_domain_counterexample(
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the obligations
    // are U256 token amounts (D1).
    // capacities: &[u64],
    // obligations: &[u64],
    capacities: &[U256],
    obligations: &[U256],
    eligible: &[Vec<bool>],
    selected_sources: &[bool],
    limits: FundingSearchLimits,
) -> Result<Option<FundingDomainCounterexample>, FundingSearchError> {
    let total = validate_problem(capacities, obligations, eligible, limits)?;
    if selected_sources.len() != capacities.len() {
        return Err(FundingAssignmentError::InvalidDimensions.into());
    }
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the contributions are U256 token
    // amounts (D1). It was: `let mut contributions = filled_vec(capacities.len(), 0_u64)?;`
    let mut contributions = filled_vec(capacities.len(), U256::ZERO)?;
    let mut remaining = total;
    for priority in [true, false] {
        for i in (0..capacities.len()).rev() {
            if selected_sources[i] == priority {
                let draw = capacities[i].min(remaining);
                contributions[i] = draw;
                // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a checked U256
                // difference (D1). The draw is at most the remaining amount, so the check is
                // unreachable. It was: `remaining -= draw;`
                remaining = remaining
                    .checked_sub(draw)
                    .ok_or(FundingSearchError::InvalidResult)?;
            }
        }
    }
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the remaining amount is a U256 token
    // amount (D1). It was: `if remaining != 0 {`
    if !remaining.is_zero() {
        return Err(FundingAssignmentError::InsufficientSourceCapacity.into());
    }
    let mut selected_obligations = filled_vec(obligations.len(), true)?;
    for (selected, row) in selected_sources.iter().zip(eligible) {
        if *selected {
            for (outside, allowed) in selected_obligations.iter_mut().zip(row) {
                *outside &= !allowed;
            }
        }
    }
    let witness = FundingDomainCounterexample {
        contributions,
        selected_obligations,
    };
    if check_funding_domain_counterexample(
        capacities,
        obligations,
        eligible,
        witness.view(),
        limits,
    )? {
        Ok(Some(witness))
    } else {
        Ok(None)
    }
}

#[cfg(test)]
#[path = "funding_domain_witness_tests.rs"]
mod tests;
