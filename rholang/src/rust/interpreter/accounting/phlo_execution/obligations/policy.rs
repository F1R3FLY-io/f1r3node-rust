use super::*;
use crate::rust::interpreter::accounting::monetary_allocation::{
    canonicalize_funding_problem, filled_vec, FundingIdentityError, FundingMinimaxProblem,
    FundingPolicyResult, FundingSearchError, FundingSearchLimits,
};

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities are U256 REV
// amounts (D1, R7). They were `u64`.
#[derive(Clone, Copy, Debug)]
pub struct PhloObligationFundingInput<'a> {
    pub source_keys: &'a [&'a [u8]],
    pub capacities: &'a [U256],
    pub eligible: &'a [Vec<bool>],
    pub canonical_resource_cursor: usize,
    pub canonical_fee_cursor: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct PhloObligationFundingLimits {
    pub search: FundingSearchLimits,
    pub keys: PhloObligationKeyLimits,
    pub aggregate_key_bytes: usize,
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the assignment cells are U256 REV
// amounts (D1, R7). They were `u64`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PhloObligationFunding {
    assignment: Vec<Vec<U256>>,
    totals: FundingAssignmentTotals,
    resource_next_cursor: Option<usize>,
    fee_next_cursor: Option<usize>,
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the assignment cells are U256 REV
// amounts (D1, R7). They were `u64`.
#[derive(Clone, Copy, Debug)]
pub struct PhloObligationFundingProposal<'a> {
    pub assignment: &'a [Vec<U256>],
    pub resource_next_cursor: Option<usize>,
    pub fee_next_cursor: Option<usize>,
}

impl PhloObligationFunding {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): U256 cells (D1).
    pub fn assignment(&self) -> &[Vec<U256>] { &self.assignment }
    pub fn totals(&self) -> &FundingAssignmentTotals { &self.totals }
    pub fn resource_next_cursor(&self) -> Option<usize> { self.resource_next_cursor }
    pub fn fee_next_cursor(&self) -> Option<usize> { self.fee_next_cursor }
}

#[derive(Debug, Error)]
pub enum PhloObligationFundingError {
    #[error(transparent)]
    Obligations(#[from] PhloObligationError),
    #[error(transparent)]
    Identity(#[from] FundingIdentityError),
    #[error(transparent)]
    Search(#[from] FundingSearchError),
}

impl CheckedPhloObligations<'_> {
    pub fn verify_funding(
        &self,
        input: PhloObligationFundingInput<'_>,
        proposed: PhloObligationFundingProposal<'_>,
        limits: PhloObligationFundingLimits,
    ) -> Result<bool, PhloObligationFundingError> {
        let Some(selected) = self.select_funding(input, limits)? else {
            return Ok(false);
        };
        Ok(selected.assignment() == proposed.assignment
            && selected.resource_next_cursor() == proposed.resource_next_cursor
            && selected.fee_next_cursor() == proposed.fee_next_cursor)
    }

    pub fn select_funding(
        &self,
        input: PhloObligationFundingInput<'_>,
        limits: PhloObligationFundingLimits,
    ) -> Result<Option<PhloObligationFunding>, PhloObligationFundingError> {
        let count = input.capacities.len();
        let columns = self.amounts.len();
        if count == 0 {
            return Err(FundingSearchError::from(FundingAssignmentError::EmptySources).into());
        }
        if count > limits.search.source_cap.get() {
            return Err(FundingSearchError::from(FundingAssignmentError::TooManySources).into());
        }
        if columns > limits.search.obligation_cap.get() {
            return Err(
                FundingSearchError::from(FundingAssignmentError::TooManyObligations).into(),
            );
        }
        if input.eligible.len() != count || input.eligible.iter().any(|row| row.len() != columns) {
            return Err(FundingSearchError::from(FundingAssignmentError::InvalidDimensions).into());
        }
        if input.canonical_resource_cursor >= count || input.canonical_fee_cursor >= count {
            return Err(FundingSearchError::InvalidPriorityCursor.into());
        }
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the fee amount is a U256
        // compared with U256::ONE. It was compared with the literal 1.
        if self.keys.first() != Some(&PhloObligationKey::Fee)
            || self
                .amounts
                .first()
                .is_none_or(|amount| *amount > U256::ONE)
        {
            return Err(FundingSearchError::InvalidResult.into());
        }
        let mut resource_edges = filled_vec(count, Vec::new())?;
        let mut fee_eligible = filled_vec(count, false)?;
        for i in 0..count {
            resource_edges[i] = filled_vec(columns - 1, false)?;
            resource_edges[i].copy_from_slice(&input.eligible[i][1..]);
            fee_eligible[i] = input.eligible[i][0];
        }
        let encoded = self.encoded_keys(limits.keys, limits.aggregate_key_bytes)?;
        let mut keys = filled_vec(columns - 1, &[][..])?;
        for (key, encoded) in keys.iter_mut().zip(&encoded[1..]) {
            *key = encoded;
        }
        let problem = canonicalize_funding_problem(
            FundingMinimaxProblem {
                capacities: input.capacities,
                obligations: &self.amounts[1..],
                eligible: &resource_edges,
            },
            input.source_keys,
            &keys,
            limits.search,
        )?;
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the unit fee is U256::ONE. It
        // was the literal 1.
        let (resource_assignment, fee, resource_next_cursor, fee_next_cursor) =
            if self.amounts[0] == U256::ONE {
                let Some(selected) = problem.select_with_unit_fee(
                    &fee_eligible,
                    input.canonical_resource_cursor,
                    input.canonical_fee_cursor,
                    limits.search,
                )?
                else {
                    return Ok(None);
                };
                (
                    problem.restore_assignment(selected.resource_assignment())?,
                    Some(selected.fee().debits.clone()),
                    selected.resource_next_cursor(),
                    Some(selected.fee().next_cursor),
                )
            } else {
                let FundingPolicyResult::Selected(selected) =
                    problem.select(input.canonical_resource_cursor, limits.search)?
                else {
                    return Ok(None);
                };
                (
                    problem.restore_assignment(selected.assignment())?,
                    None,
                    selected.next_cursor(),
                    None,
                )
            };
        let mut assignment = filled_vec(count, Vec::new())?;
        for (canonical, original) in problem
            .original_source_positions()
            .iter()
            .copied()
            .enumerate()
        {
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the cells start at U256::ZERO
            // and a missing fee is U256::ZERO. Both were the `u64` 0.
            assignment[original] = filled_vec(columns, U256::ZERO)?;
            assignment[original][0] = fee.as_ref().map_or(U256::ZERO, |debits| debits[canonical]);
            assignment[original][1..].copy_from_slice(&resource_assignment[original]);
        }
        let totals = self
            .check_assignment(
                input.capacities,
                input.eligible,
                &assignment,
                limits.search.source_cap,
                limits.search.obligation_cap,
            )
            .map_err(FundingSearchError::from)?;
        Ok(Some(PhloObligationFunding {
            assignment,
            totals,
            resource_next_cursor,
            fee_next_cursor,
        }))
    }
}
