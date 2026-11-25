use std::cmp::Ordering;

// Added by the dev merge of 2026-11-18 (DR-138 item 22): dev's token amount.
use shared::rust::u256::U256;

use super::{
    filled_vec, FundingAssignmentError, FundingFamilyError, FundingFamilyLimits, FundingSearchError,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FundingFamilyResourcePriority {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the ranks, the ties and the amounts
    // are U256 token amounts (D1).
    // ranks: Vec<u64>,
    // ties: Vec<u64>,
    // amounts: Vec<u64>,
    ranks: Vec<U256>,
    ties: Vec<U256>,
    amounts: Vec<U256>,
    sources: usize,
    cursor: usize,
}

impl FundingFamilyResourcePriority {
    pub fn from_canonical_resource_draws(
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the resource draws are U256
        // token amounts (D1). It was: `outcomes: &[&[u64]],`
        outcomes: &[&[U256]],
        cursor: usize,
        limits: FundingFamilyLimits,
    ) -> Result<Self, FundingFamilyError> {
        let Some(first) = outcomes.first() else {
            return Err(FundingFamilyError::EmptyCases);
        };
        let sources = first.len();
        if outcomes.len() > limits.case_cap.get() {
            return Err(FundingFamilyError::TooManyCases);
        }
        if sources == 0 {
            return Err(FundingSearchError::from(FundingAssignmentError::EmptySources).into());
        }
        if sources > limits.search.source_cap.get() {
            return Err(FundingSearchError::from(FundingAssignmentError::TooManySources).into());
        }
        if cursor >= sources {
            return Err(FundingSearchError::InvalidPriorityCursor.into());
        }
        if outcomes.iter().any(|row| row.len() != sources) {
            return Err(FundingSearchError::from(FundingAssignmentError::InvalidDimensions).into());
        }
        let cells = sources
            .checked_mul(outcomes.len())
            .ok_or(FundingSearchError::Overflow)?;
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the ranks, the ties and the
        // amounts are U256 token amounts (D1).
        // let mut ranks = filled_vec(cells, 0)?;
        // let mut ties = filled_vec(cells, 0)?;
        // let mut amounts = filled_vec(outcomes.len(), 0_u64)?;
        let mut ranks = filled_vec(cells, U256::ZERO)?;
        let mut ties = filled_vec(cells, U256::ZERO)?;
        let mut amounts = filled_vec(outcomes.len(), U256::ZERO)?;
        for (index, row) in outcomes.iter().enumerate() {
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the draws are U256 token
            // amounts (D1). Overflow now fires above U256::MAX. It was: `amounts[index] =
            // row.iter().try_fold(0_u64, |total, value| {`
            amounts[index] = row.iter().try_fold(U256::ZERO, |total, value| {
                total
                    .checked_add(*value)
                    .ok_or(FundingSearchError::Overflow)
            })?;
            let start = index * sources;
            let rank = &mut ranks[start..start + sources];
            rank.copy_from_slice(row);
            rank.sort_unstable_by(|a, b| b.cmp(a));
            for (target, value) in ties[start..start + sources]
                .iter_mut()
                .zip(row[cursor..].iter().chain(&row[..cursor]))
            {
                *target = *value;
            }
        }
        Ok(Self {
            ranks,
            ties,
            amounts,
            sources,
            cursor,
        })
    }

    pub fn compare(&self, other: &Self) -> Result<Ordering, FundingFamilyError> {
        if self.sources != other.sources
            || self.cursor != other.cursor
            || self.amounts != other.amounts
        {
            return Err(FundingFamilyError::IncompatiblePriorityContext);
        }
        Ok(self
            .ranks
            .cmp(&other.ranks)
            .then_with(|| other.ties.cmp(&self.ties)))
    }
}

#[cfg(test)]
#[path = "funding_family_priority_tests.rs"]
mod tests;
