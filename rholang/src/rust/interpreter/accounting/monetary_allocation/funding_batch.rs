use std::num::NonZeroUsize;

// Added by the dev merge of 2026-11-18 (DR-138 item 22): dev's token amount.
use shared::rust::u256::U256;
use thiserror::Error;

use super::{
    check_funding_assignment, filled_vec, FundingAssignmentError, FundingSearchError,
    FundingSearchLimits,
};

#[derive(Clone, Copy, Debug)]
pub struct FixedFundingBatchEntry<'a> {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the obligations and the assignment
    // cells are U256 token amounts (D1).
    // pub obligations: &'a [u64],
    // pub eligible: &'a [Vec<bool>],
    // pub assignment: &'a [Vec<u64>],
    pub obligations: &'a [U256],
    pub eligible: &'a [Vec<bool>],
    pub assignment: &'a [Vec<U256>],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckedFixedFundingBatch {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the remaining capacities, the debits
    // and the total are U256 token amounts (D1). The total was a `u128`.
    // remaining: Vec<u64>,
    // debits: Vec<u64>,
    // total: u128,
    remaining: Vec<U256>,
    debits: Vec<U256>,
    total: U256,
}

impl CheckedFixedFundingBatch {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): U256 token amounts (D1).
    // pub fn remaining(&self) -> &[u64] { &self.remaining }
    // pub fn source_debits(&self) -> &[u64] { &self.debits }
    // pub fn total(&self) -> u128 { self.total }
    pub fn remaining(&self) -> &[U256] { &self.remaining }
    pub fn source_debits(&self) -> &[U256] { &self.debits }
    pub fn total(&self) -> U256 { self.total }
}

#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum FundingBatchError {
    #[error("funding batch exceeds its entry limit")]
    TooManyEntries,
    #[error(transparent)]
    Check(#[from] FundingSearchError),
}

pub fn check_fixed_funding_batch(
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities are U256 token
    // amounts (D1). It was: `capacities: &[u64],`
    capacities: &[U256],
    entries: &[FixedFundingBatchEntry<'_>],
    limits: FundingSearchLimits,
    entry_cap: NonZeroUsize,
) -> Result<CheckedFixedFundingBatch, FundingBatchError> {
    let sources = capacities.len();
    if sources == 0 {
        return Err(FundingSearchError::from(FundingAssignmentError::EmptySources).into());
    }
    if sources > limits.source_cap.get() {
        return Err(FundingSearchError::from(FundingAssignmentError::TooManySources).into());
    }
    if entries.len() > entry_cap.get() {
        return Err(FundingBatchError::TooManyEntries);
    }
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the remaining capacities are U256
    // token amounts (D1). It was: `let mut remaining = filled_vec(sources, 0_u64)?;`
    let mut remaining = filled_vec(sources, U256::ZERO)?;
    remaining.copy_from_slice(capacities);
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the batch total is a U256 token
    // amount (D1). It fails with Overflow only when the entry totals sum past U256::MAX, which
    // needs capacities that sum past U256::MAX. It was: `let mut total = 0_u128;`
    let mut total = U256::ZERO;
    for entry in entries {
        let obligations = entry.obligations.len();
        if obligations > limits.obligation_cap.get() {
            return Err(
                FundingSearchError::from(FundingAssignmentError::TooManyObligations).into(),
            );
        }
        let checked = check_funding_assignment(
            &remaining,
            entry.obligations,
            entry.eligible,
            entry.assignment,
            limits.source_cap,
            limits.obligation_cap,
        )
        .map_err(FundingSearchError::from)?;
        for (balance, debit) in remaining.iter_mut().zip(checked.source_debits()) {
            *balance = balance
                .checked_sub(*debit)
                .ok_or(FundingSearchError::InvalidResult)?;
        }
        total = total
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the entry total is a U256
            // token amount (D1). It was: `.checked_add(u128::from(checked.total()))`
            .checked_add(checked.total())
            .ok_or(FundingSearchError::Overflow)?;
    }
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the debits are U256 token amounts
    // (D1). It was: `let mut debits = filled_vec(sources, 0_u64)?;`
    let mut debits = filled_vec(sources, U256::ZERO)?;
    for ((debit, capacity), residual) in debits.iter_mut().zip(capacities).zip(&remaining) {
        *debit = capacity
            .checked_sub(*residual)
            .ok_or(FundingSearchError::InvalidResult)?;
    }
    Ok(CheckedFixedFundingBatch {
        remaining,
        debits,
        total,
    })
}

// Added by the dev merge of 2026-11-18 (DR-138 item 22): the batch total is the exact BigInt sum
// of the entry totals when it is a token amount, and the batch fails with Overflow above the U256
// maximum, which needs capacities that sum past it (design sections 6.5 and 7.3). Entry i draws
// all of capacity i into its single obligation, so every entry is valid on its own.
#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::rust::interpreter::accounting::test_support::{
        exact, exact_sum, from_exact, token_amount,
    };

    fn cap(value: usize) -> NonZeroUsize { NonZeroUsize::new(value).expect("a positive cap") }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn batch_totals_match_the_exact_sum_or_overflow(
            capacities in prop::collection::vec(token_amount(), 1..=8),
        ) {
            let count = capacities.len();
            let obligations: Vec<[U256; 1]> = capacities.iter().map(|capacity| [*capacity]).collect();
            let eligible = vec![vec![true]; count];
            let assignments: Vec<Vec<Vec<U256>>> = (0..count).map(|entry| {
                (0..count).map(|source| vec![if source == entry { capacities[source] } else { U256::ZERO }]).collect()
            }).collect();
            let entries: Vec<FixedFundingBatchEntry<'_>> = (0..count).map(|entry| FixedFundingBatchEntry {
                obligations: &obligations[entry],
                eligible: &eligible,
                assignment: &assignments[entry],
            }).collect();
            let limits = FundingSearchLimits { source_cap: cap(count), obligation_cap: cap(1) };
            let result = check_fixed_funding_batch(&capacities, &entries, limits, cap(count));
            let total = exact_sum(&capacities);
            if total <= exact(U256::MAX) {
                let batch = result.expect("the capacities sum to a token amount");
                prop_assert_eq!(batch.total(), from_exact(&total));
                prop_assert_eq!(batch.source_debits(), capacities.as_slice());
                prop_assert!(batch.remaining().iter().all(|balance| balance.is_zero()));
            } else {
                prop_assert_eq!(result, Err(FundingBatchError::Check(FundingSearchError::Overflow)));
            }
        }
    }
}
