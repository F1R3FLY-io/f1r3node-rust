use std::num::NonZeroUsize;

// Added by the dev merge of 2026-11-18 (DR-138 item 22): dev's token amount.
use shared::rust::u256::U256;

use super::{FundingAssignmentError, FundingSearchError};

pub fn can_complete_unit_fee(
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the resource
    // draws are U256 token amounts (D1).
    // capacities: &[u64],
    // resource_draws: &[u64],
    capacities: &[U256],
    resource_draws: &[U256],
    fee_eligible: &[bool],
    source_cap: NonZeroUsize,
) -> Result<bool, FundingSearchError> {
    let count = capacities.len();
    if count == 0 {
        return Err(FundingAssignmentError::EmptySources.into());
    }
    if count > source_cap.get() {
        return Err(FundingAssignmentError::TooManySources.into());
    }
    if resource_draws.len() != count || fee_eligible.len() != count {
        return Err(FundingAssignmentError::InvalidDimensions.into());
    }
    let mut payable = false;
    for ((capacity, draw), eligible) in capacities.iter().zip(resource_draws).zip(fee_eligible) {
        if draw > capacity {
            return Err(FundingAssignmentError::InsufficientSourceCapacity.into());
        }
        payable |= *eligible && draw < capacity;
    }
    Ok(payable)
}

#[cfg(test)]
#[path = "funding_fee_completion_tests.rs"]
mod tests;
