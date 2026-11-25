use std::num::NonZeroUsize;

// Added by the dev merge of 2026-11-18 (DR-138 item 22): dev's token amount.
use shared::rust::u256::U256;
use thiserror::Error;

use super::FundingAssignmentTotals;

#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum FundingReservationError {
    #[error("funding reservation requires physical sources")]
    EmptySources,
    #[error("funding reservation exceeds the configured source cap")]
    TooManySources,
    #[error("funding reservation requires certified branches")]
    EmptyBranches,
    #[error("funding reservation exceeds the configured branch cap")]
    TooManyBranches,
    #[error("funding reservation dimensions do not match")]
    InvalidDimensions,
    #[error("funding reservation exceeds source capacity")]
    InsufficientCapacity,
    #[error("funding reservation exceeds permitted source exposure")]
    ExposureExceeded,
    #[error("funding settlement selects an unknown branch")]
    UnknownBranch,
    #[error("funding reservation arithmetic overflow")]
    Overflow,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FundingBranchReservation {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the holds, the total held and the
    // maximum charge are U256 token amounts (D1). The total was a `u128`.
    // source_holds: Vec<u64>,
    // branches: Vec<FundingAssignmentTotals>,
    // total_held: u128,
    // maximum_charge: u64,
    source_holds: Vec<U256>,
    branches: Vec<FundingAssignmentTotals>,
    total_held: U256,
    maximum_charge: U256,
}

impl FundingBranchReservation {
    pub fn from_plans(
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the exposure
        // limits are U256 token amounts (D1).
        // capacities: &[u64],
        // exposure_limits: &[u64],
        capacities: &[U256],
        exposure_limits: &[U256],
        branches: Vec<FundingAssignmentTotals>,
        source_cap: NonZeroUsize,
        branch_cap: NonZeroUsize,
    ) -> Result<Self, FundingReservationError> {
        let count = capacities.len();
        if count == 0 {
            return Err(FundingReservationError::EmptySources);
        }
        if count > source_cap.get() {
            return Err(FundingReservationError::TooManySources);
        }
        if branches.is_empty() {
            return Err(FundingReservationError::EmptyBranches);
        }
        if branches.len() > branch_cap.get() {
            return Err(FundingReservationError::TooManyBranches);
        }
        if exposure_limits.len() != count
            || branches
                .iter()
                .any(|plan| plan.source_debits().len() != count)
        {
            return Err(FundingReservationError::InvalidDimensions);
        }
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the holds and the maximum charge
        // are U256 token amounts (D1).
        // let mut source_holds = vec![0_u64; count];
        // let mut maximum_charge = 0;
        let mut source_holds = vec![U256::ZERO; count];
        let mut maximum_charge = U256::ZERO;
        for branch in &branches {
            maximum_charge = maximum_charge.max(branch.total());
            for (held, debit) in source_holds.iter_mut().zip(branch.source_debits()) {
                *held = (*held).max(*debit);
            }
        }
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the total held is a U256 token
        // amount (D1). It fails with Overflow only when the holds sum past U256::MAX; holds are at
        // most the capacities of distinct custodies. It was: `let mut total_held = 0_u128;`
        let mut total_held = U256::ZERO;
        for ((held, capacity), permitted) in
            source_holds.iter().zip(capacities).zip(exposure_limits)
        {
            if held > capacity {
                return Err(FundingReservationError::InsufficientCapacity);
            }
            if held > permitted {
                return Err(FundingReservationError::ExposureExceeded);
            }
            total_held = total_held
                // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the hold is a U256 token
                // amount (D1). It was: `.checked_add(u128::from(*held))`
                .checked_add(*held)
                .ok_or(FundingReservationError::Overflow)?;
        }
        Ok(Self {
            source_holds,
            branches,
            total_held,
            maximum_charge,
        })
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the holds are U256 token amounts
    // (D1). It was: `pub fn source_holds(&self) -> &[u64] { &self.source_holds }`
    pub fn source_holds(&self) -> &[U256] { &self.source_holds }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the total held is a U256 token
    // amount (D1). It was: `pub fn total_held(&self) -> u128 { self.total_held }`
    pub fn total_held(&self) -> U256 { self.total_held }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the maximum charge is a U256 token
    // amount (D1). It was: `pub fn maximum_charge(&self) -> u64 { self.maximum_charge }`
    pub fn maximum_charge(&self) -> U256 { self.maximum_charge }

    pub fn branch(
        &self,
        selected: usize,
    ) -> Result<&FundingAssignmentTotals, FundingReservationError> {
        self.branches
            .get(selected)
            .ok_or(FundingReservationError::UnknownBranch)
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the refunds are U256 token amounts
    // (D1). It was: `pub fn refunds(&self, selected: usize) -> Result<Vec<u64>,
    // FundingReservationError> {`
    pub fn refunds(&self, selected: usize) -> Result<Vec<U256>, FundingReservationError> {
        let branch = self.branch(selected)?;
        self.source_holds
            .iter()
            .zip(branch.source_debits())
            .map(|(held, debit)| {
                held.checked_sub(*debit)
                    .ok_or(FundingReservationError::InsufficientCapacity)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::rust::interpreter::accounting::monetary_allocation::check_funding_assignment;
    // Added by the dev merge of 2026-11-18 (DR-138 item 22): the token-amount test helpers.
    use crate::rust::interpreter::accounting::test_support::{
        amount, amount_rows, amounts, bounded_amounts, exact, exact_sum, from_exact, token_amount,
    };

    fn cap(value: usize) -> NonZeroUsize { NonZeroUsize::new(value).unwrap() }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the draws are U256 token amounts
    // (D1); the obligation is their exact sum.
    // fn plan(draws: &[u64]) -> FundingAssignmentTotals {
    //     let assignment: Vec<_> = draws.iter().map(|draw| vec![*draw]).collect();
    //     check_funding_assignment(
    //         draws,
    //         &[draws.iter().sum()],
    fn plan(draws: &[U256]) -> FundingAssignmentTotals {
        let assignment: Vec<_> = draws.iter().map(|draw| vec![*draw]).collect();
        check_funding_assignment(
            draws,
            &[from_exact(&exact_sum(draws))],
            &vec![vec![true]; draws.len()],
            &assignment,
            cap(draws.len()),
            cap(1),
        )
        .unwrap()
    }

    fn reserve(
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the exposure
        // limits are U256 token amounts (D1).
        // capacities: &[u64],
        // exposure: &[u64],
        capacities: &[U256],
        exposure: &[U256],
        branches: Vec<FundingAssignmentTotals>,
    ) -> Result<FundingBranchReservation, FundingReservationError> {
        FundingBranchReservation::from_plans(capacities, exposure, branches, cap(129), cap(64))
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the amounts are U256 token amounts
    // (D1), so the literal amounts widen: the capacities [1, 1], the obligation [1], the
    // assignments [[1], [0]] and [[0], [1]], the exposure limits [1, 0] and [1, 1], the holds [1,
    // 1], the charge 1, the total 2 and the refunds [0, 1] and [1, 0].
    #[test]
    fn restricted_branches_preserve_each_original_sources_refund() {
        let left = check_funding_assignment(
            &amounts(&[1, 1]),
            &[U256::ONE],
            &[vec![true], vec![false]],
            &amount_rows(&[vec![1], vec![0]]),
            cap(2),
            cap(1),
        )
        .unwrap();
        let right = check_funding_assignment(
            &amounts(&[1, 1]),
            &[U256::ONE],
            &[vec![false], vec![true]],
            &amount_rows(&[vec![0], vec![1]]),
            cap(2),
            cap(1),
        )
        .unwrap();
        let branches = vec![left, right];
        assert_eq!(
            reserve(&amounts(&[1, 1]), &amounts(&[1, 0]), branches.clone()),
            Err(FundingReservationError::ExposureExceeded),
        );
        let reservation = reserve(&amounts(&[1, 1]), &amounts(&[1, 1]), branches).unwrap();
        assert_eq!(reservation.source_holds(), amounts(&[1, 1]));
        assert_eq!(reservation.maximum_charge(), U256::ONE);
        assert_eq!(reservation.total_held(), amount(2));
        assert_eq!(reservation.refunds(0).unwrap(), amounts(&[0, 1]));
        assert_eq!(reservation.refunds(1).unwrap(), amounts(&[1, 0]));
        assert_eq!(
            reservation.refunds(2),
            Err(FundingReservationError::UnknownBranch)
        );
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the holds, the charge and the
    // refunds are U256 token amounts (D1); the total of the two u64 maximums is 2^65 - 2 as a U256.
    // #[test]
    // fn wide_reservation_totals_do_not_expand_the_retained_charge() {
    //     let reservation = reserve(&[u64::MAX, u64::MAX], &[u64::MAX, u64::MAX], vec![
    //         plan(&[u64::MAX, 0]),
    //         plan(&[0, u64::MAX]),
    //     ])
    //     .unwrap();
    //     assert_eq!(reservation.total_held(), 2 * u128::from(u64::MAX));
    //     assert_eq!(reservation.maximum_charge(), u64::MAX);
    //     assert_eq!(reservation.refunds(0).unwrap(), vec![0, u64::MAX]);
    //     assert_eq!(reservation.refunds(1).unwrap(), vec![u64::MAX, 0]);
    // }
    #[test]
    fn wide_reservation_totals_do_not_expand_the_retained_charge() {
        let wide = amounts(&[u64::MAX, u64::MAX]);
        let reservation = reserve(&wide, &wide, vec![
            plan(&amounts(&[u64::MAX, 0])),
            plan(&amounts(&[0, u64::MAX])),
        ])
        .unwrap();
        assert_eq!(
            reservation.total_held(),
            U256::from_u128(2 * u128::from(u64::MAX))
        );
        assert_eq!(reservation.maximum_charge(), amount(u64::MAX));
        assert_eq!(reservation.refunds(0).unwrap(), amounts(&[0, u64::MAX]));
        assert_eq!(reservation.refunds(1).unwrap(), amounts(&[u64::MAX, 0]));
    }

    // Added by the dev merge of 2026-11-18 (DR-138 item 22): two holds at the U256 maximum sum
    // above it, so the reservation refuses with Overflow (design section 6.3).
    #[test]
    fn reservation_total_above_token_max_is_refused() {
        let maximum = [U256::MAX, U256::MAX];
        assert_eq!(
            reserve(&maximum, &maximum, vec![
                plan(&[U256::MAX, U256::ZERO]),
                plan(&[U256::ZERO, U256::MAX]),
            ]),
            Err(FundingReservationError::Overflow)
        );
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the exposure limits
    // and the draws are U256 token amounts (D1), so the literal amounts 0 and 1 widen.
    #[test]
    fn reservation_validates_dimensions_caps_capacity_and_exposure() {
        assert_eq!(
            reserve(&[], &[], vec![]),
            Err(FundingReservationError::EmptySources)
        );
        assert_eq!(
            reserve(&[U256::ONE], &[U256::ONE], vec![]),
            Err(FundingReservationError::EmptyBranches)
        );
        assert_eq!(
            reserve(&[U256::ONE], &[], vec![plan(&[U256::ONE])]),
            Err(FundingReservationError::InvalidDimensions)
        );
        assert_eq!(
            reserve(&[U256::ONE], &[U256::ONE], vec![plan(&[
                U256::ONE,
                U256::ZERO
            ])]),
            Err(FundingReservationError::InvalidDimensions)
        );
        assert_eq!(
            reserve(&[U256::ZERO], &[U256::ONE], vec![plan(&[U256::ONE])]),
            Err(FundingReservationError::InsufficientCapacity)
        );
        assert_eq!(
            reserve(&[U256::ONE], &[U256::ZERO], vec![plan(&[U256::ONE])]),
            Err(FundingReservationError::ExposureExceeded)
        );
        assert_eq!(
            FundingBranchReservation::from_plans(
                &[U256::ONE, U256::ONE],
                &[U256::ONE, U256::ONE],
                vec![plan(&[U256::ONE, U256::ZERO])],
                cap(1),
                cap(1)
            ),
            Err(FundingReservationError::TooManySources)
        );
        assert_eq!(
            FundingBranchReservation::from_plans(
                &[U256::ONE],
                &[U256::ONE],
                vec![plan(&[U256::ONE]), plan(&[U256::ONE])],
                cap(1),
                cap(1)
            ),
            Err(FundingReservationError::TooManyBranches)
        );
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the draws, the refunds, the totals
    // and the charge are U256 token amounts (D1), so the literal amounts 0 and 1 and the total
    // `count as u128` widen.
    #[test]
    fn reservation_supports_all_source_counts_through_the_configured_cap() {
        for count in 1..=129 {
            let draws = vec![U256::ONE; count];
            let reservation = reserve(&draws, &draws, vec![plan(&draws)]).unwrap();
            assert_eq!(reservation.source_holds(), draws);
            assert_eq!(reservation.refunds(0).unwrap(), vec![U256::ZERO; count]);
            assert_eq!(reservation.total_held(), amount(count as u64));
        }
        let zero = reserve(&[U256::ZERO], &[U256::ZERO], vec![plan(&[U256::ZERO])]).unwrap();
        assert_eq!(zero.total_held(), U256::ZERO);
        assert_eq!(zero.maximum_charge(), U256::ZERO);
        assert_eq!(zero.refunds(0).unwrap(), vec![U256::ZERO]);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn branch_reservations_match_maximum_and_refund_oracles(
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the draws are full-range
            // U256 token amounts (D1). Each branch draws at most 2^256 - 1 divided by the source
            // count from each source, so every sum of maximums is a token amount. The u128 sums are
            // BigInt sums, and U256 has no `+` or `-=`.
            // rows in (1_usize..33, 1_usize..9).prop_flat_map(|(sources, branches)|
            //     proptest::collection::vec(proptest::collection::vec(0_u64..100, sources), branches)),
            //         ) {
            // let sources = rows[0].len();
            // let expected: Vec<u64> = (0..sources).map(|source| rows.iter().map(|row| row[source]).max().unwrap()).collect();
            // let plans: Vec<_> = rows.iter().map(|row| plan(row)).collect();
            // let before = plans.clone();
            // let reservation = reserve(&expected, &expected, plans).unwrap();
            // prop_assert_eq!(reservation.source_holds(), expected.as_slice());
            // prop_assert_eq!(reservation.total_held(), expected.iter().map(|amount| u128::from(*amount)).sum::<u128>());
            // for (index, row) in rows.iter().enumerate() {
            //     let refund = reservation.refunds(index).unwrap();
            //     for source in 0..sources {
            //         prop_assert_eq!(refund[source] + row[source], expected[source]);
            //     }
            //     prop_assert_eq!(refund.iter().map(|amount| u128::from(*amount)).sum::<u128>() + u128::from(reservation.branch(index).unwrap().total()), reservation.total_held());
            //     prop_assert_eq!(reservation.branch(index).unwrap(), &before[index]);
            // }
            // let mut reversed = before;
            // reversed.reverse();
            // let reordered = reserve(&expected, &expected, reversed).unwrap();
            // prop_assert_eq!(reordered.source_holds(), reservation.source_holds());
            // prop_assert_eq!(reordered.maximum_charge(), reservation.maximum_charge());
            // for (source, held) in expected.iter().enumerate() {
            //     if *held > 0 {
            //         let mut insufficient = expected.clone();
            //         insufficient[source] -= 1;
            rows in (1_usize..33, 1_usize..9).prop_flat_map(|(sources, branches)|
                proptest::collection::vec(bounded_amounts(sources), branches)),
        ) {
            let sources = rows[0].len();
            let expected: Vec<U256> = (0..sources).map(|source| rows.iter().map(|row| row[source]).max().unwrap()).collect();
            let plans: Vec<_> = rows.iter().map(|row| plan(row)).collect();
            let before = plans.clone();
            let reservation = reserve(&expected, &expected, plans).unwrap();
            prop_assert_eq!(reservation.source_holds(), expected.as_slice());
            prop_assert_eq!(exact(reservation.total_held()), exact_sum(&expected));
            for (index, row) in rows.iter().enumerate() {
                let refund = reservation.refunds(index).unwrap();
                for source in 0..sources {
                    prop_assert_eq!(exact(refund[source]) + exact(row[source]), exact(expected[source]));
                }
                prop_assert_eq!(exact_sum(&refund) + exact(reservation.branch(index).unwrap().total()), exact(reservation.total_held()));
                prop_assert_eq!(reservation.branch(index).unwrap(), &before[index]);
            }
            let mut reversed = before;
            reversed.reverse();
            let reordered = reserve(&expected, &expected, reversed).unwrap();
            prop_assert_eq!(reordered.source_holds(), reservation.source_holds());
            prop_assert_eq!(reordered.maximum_charge(), reservation.maximum_charge());
            for (source, held) in expected.iter().enumerate() {
                if !held.is_zero() {
                    let mut insufficient = expected.clone();
                    insufficient[source] = insufficient[source].checked_sub(U256::ONE).expect("a positive hold");
                    prop_assert_eq!(reserve(&expected, &insufficient, rows.iter().map(|row| plan(row)).collect()), Err(FundingReservationError::ExposureExceeded));
                }
            }
        }
        // Added by the dev merge of 2026-11-18 (DR-138 item 22): the total of the holds is the
        // exact BigInt sum when it is a token amount, and the reservation refuses with Overflow
        // above the U256 maximum (design section 6.5). Branch i draws the hold of source i only,
        // so each plan is valid while the holds sum above the maximum.
        #[test]
        fn reservation_totals_match_the_exact_sum_or_overflow(
            holds in proptest::collection::vec(token_amount(), 1..=8),
        ) {
            let plans: Vec<_> = (0..holds.len()).map(|branch| {
                let draws: Vec<_> = holds.iter().enumerate().map(|(source, held)| if source == branch { *held } else { U256::ZERO }).collect();
                plan(&draws)
            }).collect();
            let result = reserve(&holds, &holds, plans);
            let total = exact_sum(&holds);
            if total <= exact(U256::MAX) {
                let reservation = result.expect("the holds sum to a token amount");
                prop_assert_eq!(reservation.total_held(), from_exact(&total));
                prop_assert_eq!(reservation.source_holds(), holds.as_slice());
            } else {
                prop_assert_eq!(result, Err(FundingReservationError::Overflow));
            }
        }
    }
}
