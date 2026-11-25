use std::num::NonZeroU64;

use shared::rust::u256::U256;
use thiserror::Error;

use super::{CapturedPhloObligation, PhloObligationKey};
use crate::rust::interpreter::accounting::monetary_allocation::{filled_vec, FundingSearchError};

#[derive(Clone, Copy, Debug)]
pub struct RetainedCellBackingLimits {
    pub cells: usize,
    pub contributions: usize,
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): a U256 amount (D1). It was a `u64`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetainedCellContribution {
    pub source_index: usize,
    pub amount: U256,
}

#[derive(Debug)]
pub struct CapturedRetainedCellBacking<'c, 'a> {
    obligation: CapturedPhloObligation<'c, 'a>,
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a U256 (D1). It was a `u64`.
    unit_value: U256,
    split: CellBacking,
}

#[derive(Debug, PartialEq, Eq)]
struct CellBacking {
    offsets: Vec<usize>,
    contributions: Vec<RetainedCellContribution>,
}

impl<'c, 'a> CapturedRetainedCellBacking<'c, 'a> {
    pub fn obligation(&self) -> CapturedPhloObligation<'c, 'a> { self.obligation }
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a U256 (D1).
    pub fn unit_value(&self) -> U256 { self.unit_value }
    pub fn contribution_count(&self) -> usize { self.split.contributions.len() }
    pub fn cells(&self) -> impl ExactSizeIterator<Item = &[RetainedCellContribution]> {
        self.split
            .offsets
            .windows(2)
            .map(|range| &self.split.contributions[range[0]..range[1]])
    }
}

#[derive(Debug, Error)]
pub enum RetainedCellBackingError {
    #[error("cell backing requires a retained-resource obligation")]
    NotRetained,
    #[error("cell backing requires a positive quantity and an exact unit value")]
    InvalidQuantity,
    #[error("cell backing exceeds its structural limit")]
    Limit,
    #[error("cell backing does not preserve the checked source and cell totals")]
    InconsistentAmounts,
    #[error(transparent)]
    Work(#[from] FundingSearchError),
}

impl<'c, 'a> CapturedPhloObligation<'c, 'a> {
    pub fn split_retained_cells(
        self,
        limits: RetainedCellBackingLimits,
    ) -> Result<CapturedRetainedCellBacking<'c, 'a>, RetainedCellBackingError> {
        if !matches!(self.key(), PhloObligationKey::RetainedResource(_)) {
            return Err(RetainedCellBackingError::NotRetained);
        }
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the unit value is the exact
        // U256 quotient of the amount by the `u64` quantity; a zero quantity or a nonzero
        // remainder still returns InvalidQuantity (D1). It was:
        // let quantity = self.quantity();
        // if quantity == 0 || !self.amount().is_multiple_of(quantity) {
        //     return Err(RetainedCellBackingError::InvalidQuantity);
        // }
        // let unit_value = self.amount() / quantity;
        let quantity = self.quantity();
        let Some(units) = NonZeroU64::new(quantity) else {
            return Err(RetainedCellBackingError::InvalidQuantity);
        };
        let (unit_value, remainder) = self.amount().div_rem_u64(units);
        if remainder != 0 {
            return Err(RetainedCellBackingError::InvalidQuantity);
        }
        let split = split_backing(
            quantity,
            unit_value,
            self.contributions().map(|(_, amount)| amount),
            limits,
        )?;
        Ok(CapturedRetainedCellBacking {
            obligation: self,
            unit_value,
            split,
        })
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the unit value, the source amounts and
// the total are U256 (D1); the quantity stays a `u64` count. The total is
// `unit_value.mul_u64(quantity)`. The head was:
// fn split_backing(
//     quantity: u64,
//     unit_value: u64,
//     sources: impl ExactSizeIterator<Item = u64>,
//     limits: RetainedCellBackingLimits,
// ) -> Result<CellBacking, RetainedCellBackingError> {
//     let count = usize::try_from(quantity).map_err(|_| RetainedCellBackingError::Limit)?;
//     if count == 0 || count > limits.cells {
//         return Err(RetainedCellBackingError::Limit);
//     }
//     let total = quantity
//         .checked_mul(unit_value)
//         .ok_or(FundingSearchError::Overflow)?;
//     let offset_count = count.checked_add(1).ok_or(FundingSearchError::Overflow)?;
//     let maximum = if unit_value == 0 {
fn split_backing(
    quantity: u64,
    unit_value: U256,
    sources: impl ExactSizeIterator<Item = U256>,
    limits: RetainedCellBackingLimits,
) -> Result<CellBacking, RetainedCellBackingError> {
    let count = usize::try_from(quantity).map_err(|_| RetainedCellBackingError::Limit)?;
    if count == 0 || count > limits.cells {
        return Err(RetainedCellBackingError::Limit);
    }
    let total = unit_value
        .mul_u64(quantity)
        .ok_or(FundingSearchError::Overflow)?;
    let offset_count = count.checked_add(1).ok_or(FundingSearchError::Overflow)?;
    let maximum = if unit_value.is_zero() {
        0
    } else {
        count
            .checked_add(sources.len())
            .and_then(|n| n.checked_sub(1))
            .ok_or(FundingSearchError::Overflow)?
            .min(limits.contributions)
    };
    let mut result = CellBacking {
        offsets: filled_vec(offset_count, 0usize)?,
        contributions: Vec::new(),
    };
    result
        .contributions
        .try_reserve_exact(maximum)
        .map_err(|_| FundingSearchError::AllocationFailed)?;
    let mut cell = 0usize;
    let mut unfilled = unit_value;
    let mut remaining_total = total;
    for (source_index, mut amount) in sources.enumerate() {
        remaining_total = remaining_total
            .checked_sub(amount)
            .ok_or(RetainedCellBackingError::InconsistentAmounts)?;
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): U256 has no `-=`, so each step
        // is a `checked_sub`. The contribution is the minimum of both operands, so the failure is
        // unreachable; it returns InconsistentAmounts instead of a wrap or a panic. The zero tests
        // use `is_zero` (D1). The loop was:
        // while amount > 0 {
        //     if cell >= count || unfilled == 0 {
        //         return Err(RetainedCellBackingError::InconsistentAmounts);
        //     }
        //     if result.contributions.len() >= maximum {
        //         return Err(RetainedCellBackingError::Limit);
        //     }
        //     let contribution = amount.min(unfilled);
        //     result.contributions.push(RetainedCellContribution {
        //         source_index,
        //         amount: contribution,
        //     });
        //     amount -= contribution;
        //     unfilled -= contribution;
        //     if unfilled == 0 {
        //         cell += 1;
        //         result.offsets[cell] = result.contributions.len();
        //         unfilled = unit_value;
        //     }
        // }
        while !amount.is_zero() {
            if cell >= count || unfilled.is_zero() {
                return Err(RetainedCellBackingError::InconsistentAmounts);
            }
            if result.contributions.len() >= maximum {
                return Err(RetainedCellBackingError::Limit);
            }
            let contribution = amount.min(unfilled);
            result.contributions.push(RetainedCellContribution {
                source_index,
                amount: contribution,
            });
            amount = amount
                .checked_sub(contribution)
                .ok_or(RetainedCellBackingError::InconsistentAmounts)?;
            unfilled = unfilled
                .checked_sub(contribution)
                .ok_or(RetainedCellBackingError::InconsistentAmounts)?;
            if unfilled.is_zero() {
                cell += 1;
                result.offsets[cell] = result.contributions.len();
                unfilled = unit_value;
            }
        }
    }
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the zero tests use `is_zero` (D1).
    // It was: `if remaining_total != 0 || (unit_value != 0 && cell != count) {`
    if !remaining_total.is_zero() || (!unit_value.is_zero() && cell != count) {
        return Err(RetainedCellBackingError::InconsistentAmounts);
    }
    Ok(result)
}

#[cfg(test)]
mod tests;
