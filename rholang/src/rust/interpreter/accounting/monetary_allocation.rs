// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the midpoint helpers divide by the
// nonzero two.
// use std::num::NonZeroUsize;
use std::num::{NonZeroU64, NonZeroUsize};

// Added by the dev merge of 2026-11-18 (DR-138 item 22): the verified funding kernels name
// dev's token amount through this module, so their Verus entry crates can supply the same
// type from the U256 core.
use shared::rust::u256::U256;
use thiserror::Error;

mod cohort;
mod cursor;
mod evidence;
mod funding_adjacency;
mod funding_arithmetic;
mod funding_augmentation;
mod funding_assignment;
mod funding_box;
mod funding_cell_bound;
mod funding_witness;
mod funding_deficit;
mod funding_discovery;
mod funding_domain;
mod funding_domain_witness;
mod funding_feasibility;
mod funding_graph;
mod funding_minimax;
mod funding_minimax_certificate;
mod funding_optimal_domain;
mod funding_cyclic_tie;
mod funding_rank;
mod funding_policy;
mod funding_fee_completion;
mod funding_fee_policy;
mod funding_family;
mod funding_family_priority;
mod funding_family_optimizer;
mod funding_family_slice;
mod funding_family_cursor;
pub use funding_family_cursor::{
    select_funding_family_policy, FundingFamilyPolicySelection, FundingOutcomeCursorTransition,
};
mod funding_identity;
mod funding_reservation;
mod funding_batch;
pub use cohort::{
    scope_for_custodies as monetary_scope_for_custodies, AllToAllContributionPlan, MonetaryCohort,
    MonetaryCohortAllocation, MonetaryCohortError, MonetaryCohortPlan, MonetaryPayer,
};
pub use cursor::{MonetaryCursor, MonetaryCursorError, MonetaryCursorTransition};
pub use evidence::{MonetaryFeeEvidence, MonetaryFeeFields, MONETARY_FEE_POLICY_VERSION};
pub use funding_assignment::{
    check_funding_assignment, FundingAssignmentError, FundingAssignmentTotals,
};
pub use funding_batch::{
    check_fixed_funding_batch, CheckedFixedFundingBatch, FixedFundingBatchEntry, FundingBatchError,
};
pub use funding_box::{
    check_lower_funding_cut, solve_box_funding_feasibility, FundingBoxFeasibility,
    FundingBoxProblem,
};
pub use funding_cell_bound::{
    check_funding_cell_deficit, solve_funding_cell_bound, FundingCellQuery,
};
pub use funding_cyclic_tie::{
    check_funding_cyclic_tie_certificate, select_funding_cyclic_tie, FundingCyclicTieCertificate,
    FundingCyclicTieSelection, FundingPrefixExclusion,
};
pub use funding_deficit::check_funding_deficit;
pub use funding_domain::{classify_fixed_funding_domain, FundingDomainClassification};
pub use funding_domain_witness::{
    build_funding_domain_counterexample, check_funding_domain_counterexample,
    FundingDomainCounterexample, FundingDomainCounterexampleView,
};
pub use funding_family::{
    solve_funding_family_feasibility, FundingFamilyError, FundingFamilyLimits,
    FundingFamilyProblem, FundingFamilyWitness,
};
pub use funding_family_optimizer::{
    optimize_funding_family, verify_funding_family_allocation, FundingFamilyAllocation,
    FundingFamilyOptimizationProblem, FundingFamilyProposal, FundingOutcomeAllocation,
    FundingOutcomeProblem, FundingOutcomeProposal,
};
pub use funding_family_priority::FundingFamilyResourcePriority;
pub(super) use funding_feasibility::filled_vec;
pub use funding_feasibility::{
    solve_funding_feasibility, FundingFeasibility, FundingSearchError, FundingSearchLimits,
};
pub use funding_fee_completion::can_complete_unit_fee;
pub use funding_fee_policy::{select_funding_with_unit_fee, FundingFeeSelection};
pub use funding_identity::{
    canonicalize_funding_problem, key_order as canonical_funding_key_order,
    CanonicalFundingProblem, FundingFeeProposal, FundingIdentityError,
};
pub use funding_minimax::{solve_fixed_funding_minimax_rank, FundingMinimaxRankResult};
pub use funding_minimax_certificate::{
    certify_funding_minimax, check_funding_minimax_certificate, FundingExcessCut,
    FundingMinimaxCertificate, FundingMinimaxProblem,
};
pub use funding_optimal_domain::{derive_funding_optimal_domain, FundingOptimalDomain};
pub use funding_policy::{
    select_fixed_funding_policy, FundingPolicyFragment, FundingPolicyResult, FundingPolicySelection,
};
pub use funding_rank::{FundingBurdenError, FundingBurdenRank};
pub use funding_reservation::{FundingBranchReservation, FundingReservationError};
pub use funding_witness::{
    check_fixed_funding_witness, select_fixed_funding_witness, FundingEntryMinimum,
    FundingWitnessCertificate, FundingWitnessResult,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonetaryAllocation {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the debits of an allocation are U256
    // token amounts (D1).
    // pub debits: Vec<u64>,
    pub debits: Vec<U256>,
    pub next_cursor: usize,
}

#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum MonetaryAllocationError {
    #[error("monetary allocation requires at least one payer")]
    EmptyPayers,
    #[error("monetary allocation exceeds the configured payer cap")]
    TooManyPayers,
    #[error("monetary allocation cursor is outside the payer cohort")]
    InvalidCursor,
    #[error("monetary allocation exceeds available payer capacity")]
    InsufficientCapacity,
    #[error("monetary allocation arithmetic overflow")]
    Overflow,
}

// Added by the dev merge of 2026-11-18 (DR-138 item 22): checked U256 helpers of the solver. A
// sum of nonnegative terms that overflows exceeds every bound that is at most U256::MAX, so a
// comparison of `checked_amount_sum` with such a bound is exact. The midpoints return None only
// when `low > high`.
const TWO: NonZeroU64 = NonZeroU64::new(2).expect("two is nonzero");

fn checked_amount_sum(values: &[U256]) -> Option<U256> {
    values
        .iter()
        .try_fold(U256::ZERO, |total, value| total.checked_add(*value))
}

fn floor_midpoint(low: U256, high: U256) -> Option<U256> {
    low.checked_add(high.checked_sub(low)?.div_rem_u64(TWO).0)
}

fn ceil_midpoint(low: U256, high: U256) -> Option<U256> {
    high.checked_sub(high.checked_sub(low)?.div_rem_u64(TWO).0)
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the level are U256
// token amounts (D1). The sum is a checked U256 sum, and None means that the exact sum exceeds
// U256::MAX. The u128 sum of u64 terms could not overflow, so its Overflow error could not occur.
// fn capped_sum(capacities: &[u64], level: u64) -> Result<u128, MonetaryAllocationError> {
//     capacities.iter().try_fold(0_u128, |total, capacity| {
//         total
//             .checked_add(u128::from((*capacity).min(level)))
//             .ok_or(MonetaryAllocationError::Overflow)
//     })
// }
fn capped_sum(capacities: &[U256], level: U256) -> Option<U256> {
    capacities.iter().try_fold(U256::ZERO, |total, capacity| {
        total.checked_add((*capacity).min(level))
    })
}

pub fn allocate_capped_max_min(
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the obligation
    // are U256 token amounts (D1).
    // capacities: &[u64],
    // obligation: u64,
    capacities: &[U256],
    obligation: U256,
    cursor: usize,
    payer_cap: NonZeroUsize,
) -> Result<MonetaryAllocation, MonetaryAllocationError> {
    let count = capacities.len();
    if count == 0 {
        return Err(MonetaryAllocationError::EmptyPayers);
    }
    if count > payer_cap.get() {
        return Err(MonetaryAllocationError::TooManyPayers);
    }
    if cursor >= count {
        return Err(MonetaryAllocationError::InvalidCursor);
    }
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the search runs on U256 token
    // amounts (D1). A capped sum that is None exceeds U256::MAX, so it exceeds the obligation. The
    // midpoint and the decrement are checked; their guards (lower < upper, and middle > lower) make
    // the checks unreachable. The search takes at most bit_length(obligation) <= 256 iterations.
    // let target = u128::from(obligation);
    // if capped_sum(capacities, obligation)? < target {
    //     return Err(MonetaryAllocationError::InsufficientCapacity);
    // }
    //
    // let mut lower = 0_u64;
    // let mut upper = obligation;
    // while lower < upper {
    //     let middle = lower + (upper - lower).div_ceil(2);
    //     if capped_sum(capacities, middle)? <= target {
    //         lower = middle;
    //     } else {
    //         upper = middle - 1;
    //     }
    // }
    if capped_sum(capacities, obligation).is_some_and(|sum| sum < obligation) {
        return Err(MonetaryAllocationError::InsufficientCapacity);
    }

    let mut lower = U256::ZERO;
    let mut upper = obligation;
    while lower < upper {
        let middle = ceil_midpoint(lower, upper).ok_or(MonetaryAllocationError::Overflow)?;
        if capped_sum(capacities, middle).is_some_and(|sum| sum <= obligation) {
            lower = middle;
        } else {
            upper = middle
                .checked_sub(U256::ONE)
                .ok_or(MonetaryAllocationError::Overflow)?;
        }
    }

    let mut debits: Vec<_> = capacities
        .iter()
        .map(|capacity| (*capacity).min(lower))
        .collect();
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the residual is a checked U256
    // difference (D1). The capped sum at `lower` is at most the obligation, so the check is
    // unreachable.
    // let mut residual = target - capped_sum(capacities, lower)?;
    let mut residual = capped_sum(capacities, lower)
        .and_then(|sum| obligation.checked_sub(sum))
        .ok_or(MonetaryAllocationError::Overflow)?;
    let mut next_cursor = cursor;
    let mut payer = cursor;
    for _ in 0..count {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the residual is a U256 token
        // amount (D1).
        // if residual == 0 {
        if residual.is_zero() {
            break;
        }
        let following = if payer == count - 1 { 0 } else { payer + 1 };
        if capacities[payer] > lower {
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the debit and the residual
            // are U256 token amounts (D1). The decrement is checked; its guard (residual is not
            // zero) makes the check unreachable.
            // debits[payer] = debits[payer]
            //     .checked_add(1)
            //     .ok_or(MonetaryAllocationError::Overflow)?;
            // residual -= 1;
            debits[payer] = debits[payer]
                .checked_add(U256::ONE)
                .ok_or(MonetaryAllocationError::Overflow)?;
            residual = residual
                .checked_sub(U256::ONE)
                .ok_or(MonetaryAllocationError::Overflow)?;
            next_cursor = following;
        }
        payer = following;
    }
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the residual is a U256 token amount
    // (D1).
    // if residual != 0 {
    if !residual.is_zero() {
        return Err(MonetaryAllocationError::InsufficientCapacity);
    }
    Ok(MonetaryAllocation {
        debits,
        next_cursor,
    })
}

#[cfg(test)]
mod tests;
