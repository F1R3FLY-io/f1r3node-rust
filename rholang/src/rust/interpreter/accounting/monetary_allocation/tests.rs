// Added by the dev merge of 2026-11-18 (DR-138 item 22): the BigInt oracle.
use num_bigint::BigInt;
use proptest::prelude::*;

use super::*;
// Added by the dev merge of 2026-11-18 (DR-138 item 22): the token-amount test helpers.
use crate::rust::interpreter::accounting::test_support::{
    amount_total, amounts, exact, exact_sum, from_exact, small_amount, token_amount,
};

fn cap(count: usize) -> NonZeroUsize { NonZeroUsize::new(count).unwrap() }

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the amount and the
// debits are U256 token amounts (D1). The unit oracles still count units in u64, so they narrow the
// small test amounts on entry and widen the debits on exit. It was: `fn unit_oracle(capacities:
// &[u64], amount: u64, cursor: usize) -> Vec<u64> {`
fn unit_oracle(capacities: &[U256], amount: U256, cursor: usize) -> Vec<U256> {
    let capacities = capacities
        .iter()
        .copied()
        .map(small_amount)
        .collect::<Vec<_>>();
    let amount = small_amount(amount);
    let mut debits = vec![0; capacities.len()];
    for _ in 0..amount {
        let minimum = debits
            .iter()
            .enumerate()
            .filter(|(index, value)| **value < capacities[*index])
            .map(|(_, value)| *value)
            .min()
            .unwrap();
        let payer = (cursor..capacities.len())
            .chain(0..cursor)
            .find(|index| debits[*index] == minimum && debits[*index] < capacities[*index])
            .unwrap();
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the amount and the
        // debits are U256 token amounts (D1). The unit oracles still count units in u64, so they narrow
        // the small test amounts on entry and widen the debits on exit.
        //     debits[payer] += 1;
        // }
        // debits
        // }
        debits[payer] += 1;
    }
    amounts(&debits)
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the amount and the
// debits are U256 token amounts (D1). The unit oracles still count units in u64, so they narrow the
// small test amounts on entry and widen the debits on exit. It was: `fn round_oracle(capacities:
// &[u64], mut amount: u64, cursor: usize) -> MonetaryAllocation {`
fn round_oracle(capacities: &[U256], amount: U256, cursor: usize) -> MonetaryAllocation {
    let capacities = capacities
        .iter()
        .copied()
        .map(small_amount)
        .collect::<Vec<_>>();
    let mut amount = small_amount(amount);
    let mut debits = vec![0; capacities.len()];
    let mut next_cursor = cursor;
    while amount > 0 {
        let eligible: Vec<_> = (cursor..capacities.len())
            .chain(0..cursor)
            .filter(|index| debits[*index] < capacities[*index])
            .collect();
        assert!(!eligible.is_empty());
        if amount >= eligible.len() as u64 {
            for payer in &eligible {
                debits[*payer] += 1;
            }
            amount -= eligible.len() as u64;
        } else {
            for payer in eligible.into_iter().take(amount as usize) {
                debits[payer] += 1;
                next_cursor = (payer + 1) % capacities.len();
            }
            amount = 0;
        }
    }
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the amount and the
    // debits are U256 token amounts (D1). The unit oracles still count units in u64, so they narrow
    // the small test amounts on entry and widen the debits on exit.
    // MonetaryAllocation {
    //     debits,
    //     next_cursor,
    // }
    MonetaryAllocation {
        debits: amounts(&debits),
        next_cursor,
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the amount and the
// debits are U256 token amounts (D1), so the invariants compute in BigInt instead of u128.
// fn assert_invariants(capacities: &[u64], amount: u64, cursor: usize, plan: &MonetaryAllocation) {
//     assert_eq!(plan.debits.len(), capacities.len());
//     assert_eq!(
//         plan.debits
//             .iter()
//             .map(|value| u128::from(*value))
//             .sum::<u128>(),
//         u128::from(amount)
//     );
//     assert!(plan.next_cursor < capacities.len());
//     for (payer, debit) in plan.debits.iter().enumerate() {
//         assert!(*debit <= capacities[payer]);
//         if *debit < capacities[payer] {
//             for other in &plan.debits {
//                 assert!(u128::from(*other) <= u128::from(*debit) + 1);
//             }
//         }
//     }
//     if amount == 0 {
//         assert_eq!(plan.next_cursor, cursor);
//     }
// }
fn assert_invariants(capacities: &[U256], amount: U256, cursor: usize, plan: &MonetaryAllocation) {
    assert_eq!(plan.debits.len(), capacities.len());
    assert_eq!(exact_sum(&plan.debits), exact(amount));
    assert!(plan.next_cursor < capacities.len());
    for (payer, debit) in plan.debits.iter().enumerate() {
        assert!(*debit <= capacities[payer]);
        if *debit < capacities[payer] {
            for other in &plan.debits {
                assert!(exact(*other) <= exact(*debit) + 1_u32);
            }
        }
    }
    if amount.is_zero() {
        assert_eq!(plan.next_cursor, cursor);
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the amounts and the
// debits are U256 token amounts (D1), so the literal amounts widen: the amounts 0, 1 and `count as
// u64`, and the unit capacities and debits.
#[test]
fn every_configured_arity_rejects_empty_excess_and_invalid_cursor() {
    for limit in 1..=64 {
        assert_eq!(
            allocate_capped_max_min(&[], U256::ZERO, 0, cap(limit)),
            Err(MonetaryAllocationError::EmptyPayers)
        );
        assert_eq!(
            allocate_capped_max_min(&vec![U256::ONE; limit + 1], U256::ONE, 0, cap(limit)),
            Err(MonetaryAllocationError::TooManyPayers)
        );
        for count in 1..=limit {
            assert_eq!(
                allocate_capped_max_min(&vec![U256::ONE; count], U256::ONE, count, cap(limit)),
                Err(MonetaryAllocationError::InvalidCursor)
            );
            let plan = allocate_capped_max_min(
                &vec![U256::ONE; count],
                U256::from_u64(count as u64),
                0,
                cap(limit),
            )
            .unwrap();
            assert_eq!(plan.debits, vec![U256::ONE; count]);
        }
    }
}

#[test]
fn exhaustive_small_allocations_match_unit_oracle() {
    for encoded in 0..256_u64 {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the amounts
        // are U256 token amounts (D1). The enumerated u64 capacities and amounts widen; the total
        // stays a small u64 for the loop.
        // let capacities: Vec<_> = (0..4).map(|index| (encoded >> (index * 2)) & 3).collect();
        // let total = capacities.iter().sum::<u64>();
        // for cursor in 0..4 {
        //     for amount in 0..=total {
        //         let plan = allocate_capped_max_min(&capacities, amount, cursor, cap(64)).unwrap();
        let capacities = amounts(
            &(0..4)
                .map(|index| (encoded >> (index * 2)) & 3)
                .collect::<Vec<_>>(),
        );
        let total = small_amount(amount_total(&capacities));
        for cursor in 0..4 {
            for amount in 0..=total {
                let amount = U256::from_u64(amount);
                let plan = allocate_capped_max_min(&capacities, amount, cursor, cap(64)).unwrap();
                assert_invariants(&capacities, amount, cursor, &plan);
                assert_eq!(plan.debits, unit_oracle(&capacities, amount, cursor));
                assert_eq!(plan, round_oracle(&capacities, amount, cursor));
            }
            assert_eq!(
                // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the amount is a U256
                // token amount (D1). It was: `allocate_capped_max_min(&capacities, total + 1,
                // cursor, cap(64)),`
                allocate_capped_max_min(&capacities, U256::from_u64(total + 1), cursor, cap(64)),
                Err(MonetaryAllocationError::InsufficientCapacity)
            );
        }
    }
}

#[test]
fn one_total_fee_rotates_through_every_payer() {
    for count in 1..=64 {
        for initial in 0..count {
            let mut cursor = initial;
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the paid
            // totals and the fee are U256 token amounts (D1). U256 has no `-=` or `+=`, so the
            // updates are checked.
            // let mut paid = vec![0_u64; count];
            // let mut capacities = vec![4_u64; count];
            // for _ in 0..(3 * count) {
            //     let plan = allocate_capped_max_min(&capacities, 1, cursor, cap(64)).unwrap();
            //     assert_invariants(&capacities, 1, cursor, &plan);
            //     for payer in 0..count {
            //         capacities[payer] -= plan.debits[payer];
            //         paid[payer] += plan.debits[payer];
            //     }
            //     cursor = plan.next_cursor;
            // }
            // assert_eq!(paid, vec![3; count]);
            let mut paid = vec![U256::ZERO; count];
            let mut capacities = vec![U256::from_u64(4); count];
            for _ in 0..(3 * count) {
                let plan =
                    allocate_capped_max_min(&capacities, U256::ONE, cursor, cap(64)).unwrap();
                assert_invariants(&capacities, U256::ONE, cursor, &plan);
                for payer in 0..count {
                    capacities[payer] = capacities[payer]
                        .checked_sub(plan.debits[payer])
                        .expect("a debit is at most its capacity");
                    paid[payer] = paid[payer]
                        .checked_add(plan.debits[payer])
                        .expect("a small paid total");
                }
                cursor = plan.next_cursor;
            }
            assert_eq!(paid, vec![U256::from_u64(3); count]);
            assert_eq!(cursor, initial);
        }
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities [0, 9, 0, 9], the amount
// 3 and the debits [0, 1, 0, 2] are U256 token amounts (D1), so the literal amounts widen.
#[test]
fn saturated_payers_are_skipped_without_removing_their_positions() {
    let plan =
        allocate_capped_max_min(&amounts(&[0, 9, 0, 9]), U256::from_u64(3), 2, cap(64)).unwrap();
    assert_eq!(plan.debits, amounts(&[0, 1, 0, 2]));
    assert_eq!(plan.next_cursor, 0);
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities [0, 5, 0, 0], [2, 2, 2,
// 2] and [0, 3, 0, 3] and the amount are U256 token amounts (D1), so the literal amounts widen and
// the zero test uses `is_zero`.
#[test]
fn no_residual_preserves_cursor_even_when_the_charge_is_positive() {
    for capacities in [
        amounts(&[0, 5, 0, 0]),
        amounts(&[2, 2, 2, 2]),
        amounts(&[0, 3, 0, 3]),
    ] {
        for cursor in 0..capacities.len() {
            let amount = U256::from_u64(
                capacities
                    .iter()
                    .filter(|capacity| !capacity.is_zero())
                    .count() as u64,
            );
            let plan = allocate_capped_max_min(&capacities, amount, cursor, cap(64)).unwrap();
            assert_eq!(plan.next_cursor, cursor);
            assert_eq!(plan, round_oracle(&capacities, amount, cursor));
        }
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities [4, 0, 4, 4, 0], the
// amount 2 and the debits [1, 0, 0, 1, 0] are U256 token amounts (D1), so the literal amounts
// widen.
#[test]
fn multiple_residual_recipients_cross_the_cohort_boundary() {
    let plan =
        allocate_capped_max_min(&amounts(&[4, 0, 4, 4, 0]), U256::from_u64(2), 3, cap(64)).unwrap();
    assert_eq!(plan.debits, amounts(&[1, 0, 0, 1, 0]));
    assert_eq!(plan.next_cursor, 1);
}

#[test]
fn maximum_obligation_does_not_overflow_the_aggregate() {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the obligation
    // are U256 token amounts (D1). The case runs at the old maximum, 2^64 - 1, and at the U256
    // maximum.
    // for count in 1..=64 {
    //     let capacities = vec![u64::MAX; count];
    //     let plan = allocate_capped_max_min(&capacities, u64::MAX, count - 1, cap(64)).unwrap();
    //     assert_invariants(&capacities, u64::MAX, count - 1, &plan);
    // }
    for top in [U256::from_u64(u64::MAX), U256::MAX] {
        for count in 1..=64 {
            let capacities = vec![top; count];
            let plan = allocate_capped_max_min(&capacities, top, count - 1, cap(64)).unwrap();
            assert_invariants(&capacities, top, count - 1, &plan);
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn generated_allocations_preserve_formal_invariants(
        capacities in prop::collection::vec(any::<u64>(), 1..=64),
        requested in any::<u64>(), cursor_seed in any::<usize>(),
    ) {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the amounts
        // are U256 token amounts (D1); the generated u64 values widen, and the u128 sums are BigInt
        // sums.
        // let available = capacities.iter().map(|value| u128::from(*value)).sum::<u128>();
        // let amount = u128::from(requested).min(available) as u64;
        // let cursor = cursor_seed % capacities.len();
        // let plan = allocate_capped_max_min(&capacities, amount, cursor, cap(64)).unwrap();
        // assert_invariants(&capacities, amount, cursor, &plan);
        let capacities = amounts(&capacities);
        let available = exact_sum(&capacities);
        let amount = from_exact(&BigInt::from(requested).min(available));
        let cursor = cursor_seed % capacities.len();
        let plan = allocate_capped_max_min(&capacities, amount, cursor, cap(64)).unwrap();
        assert_invariants(&capacities, amount, cursor, &plan);
        prop_assert_eq!(&plan, &allocate_capped_max_min(&capacities, amount, cursor, cap(64)).unwrap());
    }

    #[test]
    fn generated_small_allocations_match_independent_oracle(
        capacities in prop::collection::vec(0_u64..32, 1..=64),
        requested in 0_u64..1024, cursor_seed in any::<usize>(),
    ) {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the amounts
        // are U256 token amounts (D1); the small generated u64 values widen after the u64 sum.
        // let amount = requested.min(capacities.iter().sum());
        // let cursor = cursor_seed % capacities.len();
        // let plan = allocate_capped_max_min(&capacities, amount, cursor, cap(64)).unwrap();
        // prop_assert_eq!(plan.debits, unit_oracle(&capacities, amount, cursor));
        let amount = U256::from_u64(requested.min(capacities.iter().sum()));
        let capacities = amounts(&capacities);
        let cursor = cursor_seed % capacities.len();
        let plan = allocate_capped_max_min(&capacities, amount, cursor, cap(64)).unwrap();
        prop_assert_eq!(plan.debits, unit_oracle(&capacities, amount, cursor));
    }

    #[test]
    fn reservation_bounded_settlement_preserves_caps_and_refunds(
        capacities in prop::collection::vec(any::<u64>(), 1..=64),
        requested in any::<u64>(), realized in any::<u64>(),
        cursor_seed in any::<usize>(),
    ) {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the amounts
        // are U256 token amounts (D1); the generated u64 values widen, and the u128 sums are BigInt
        // sums.
        // let available = capacities.iter().map(|value| u128::from(*value)).sum::<u128>();
        // let maximum = u128::from(requested).min(available) as u64;
        // let actual = realized.min(maximum);
        // let cursor = cursor_seed % capacities.len();
        // let reserved = allocate_capped_max_min(&capacities, maximum, cursor, cap(64)).unwrap();
        // let settled = allocate_capped_max_min(&reserved.debits, actual, cursor, cap(64)).unwrap();
        // assert_invariants(&reserved.debits, actual, cursor, &settled);
        // let mut refund_total = 0_u128;
        // for ((capacity, held), debit) in capacities.iter().zip(&reserved.debits).zip(&settled.debits) {
        //     prop_assert!(*debit <= *held && *held <= *capacity);
        //     let refund = held.checked_sub(*debit).unwrap();
        //     prop_assert_eq!(u128::from(refund) + u128::from(*debit), u128::from(*held));
        //     refund_total += u128::from(refund);
        // }
        // prop_assert_eq!(refund_total + u128::from(actual), u128::from(maximum));
        let capacities = amounts(&capacities);
        let available = exact_sum(&capacities);
        let maximum = from_exact(&BigInt::from(requested).min(available));
        let actual = U256::from_u64(realized).min(maximum);
        let cursor = cursor_seed % capacities.len();
        let reserved = allocate_capped_max_min(&capacities, maximum, cursor, cap(64)).unwrap();
        let settled = allocate_capped_max_min(&reserved.debits, actual, cursor, cap(64)).unwrap();
        assert_invariants(&reserved.debits, actual, cursor, &settled);
        let mut refund_total = BigInt::from(0_u8);
        for ((capacity, held), debit) in capacities.iter().zip(&reserved.debits).zip(&settled.debits) {
            prop_assert!(*debit <= *held && *held <= *capacity);
            let refund = held.checked_sub(*debit).unwrap();
            prop_assert_eq!(exact(refund) + exact(*debit), exact(*held));
            refund_total += exact(refund);
        }
        prop_assert_eq!(refund_total + exact(actual), exact(maximum));
    }

    #[test]
    fn reservation_bounded_settlement_matches_independent_oracle(
        capacities in prop::collection::vec(0_u64..12, 1..=64),
        requested in 0_u64..768, realized in 0_u64..768,
        cursor_seed in any::<usize>(),
    ) {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the amounts
        // are U256 token amounts (D1); the small generated u64 values widen after the u64 sum.
        // let maximum = requested.min(capacities.iter().sum());
        // let actual = realized.min(maximum);
        // let cursor = cursor_seed % capacities.len();
        let maximum = U256::from_u64(requested.min(capacities.iter().sum()));
        let actual = U256::from_u64(realized).min(maximum);
        let capacities = amounts(&capacities);
        let cursor = cursor_seed % capacities.len();
        let reserved = allocate_capped_max_min(&capacities, maximum, cursor, cap(64)).unwrap();
        prop_assert_eq!(&reserved.debits, &unit_oracle(&capacities, maximum, cursor));
        let settled = allocate_capped_max_min(&reserved.debits, actual, cursor, cap(64)).unwrap();
        prop_assert_eq!(settled.debits, unit_oracle(&reserved.debits, actual, cursor));
    }

    #[test]
    fn cyclic_reindexing_preserves_allocation_and_cursor(
        capacities in prop::collection::vec(any::<u64>(), 1..=64),
        requested in any::<u64>(), cursor_seed in any::<usize>(), shift_seed in any::<usize>(),
    ) {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the amounts
        // are U256 token amounts (D1); the generated u64 values widen, and the u128 sums are BigInt
        // sums.
        // let count = capacities.len();
        // let cursor = cursor_seed % count;
        // let shift = shift_seed % count;
        // let available = capacities.iter().map(|value| u128::from(*value)).sum::<u128>();
        // let amount = u128::from(requested).min(available) as u64;
        let capacities = amounts(&capacities);
        let count = capacities.len();
        let cursor = cursor_seed % count;
        let shift = shift_seed % count;
        let available = exact_sum(&capacities);
        let amount = from_exact(&BigInt::from(requested).min(available));
        let mut expected = allocate_capped_max_min(&capacities, amount, cursor, cap(64)).unwrap();
        let mut rotated = capacities;
        rotated.rotate_left(shift);
        expected.debits.rotate_left(shift);
        expected.next_cursor = (expected.next_cursor + count - shift) % count;
        let actual = allocate_capped_max_min(&rotated, amount, (cursor + count - shift) % count, cap(64)).unwrap();
        prop_assert_eq!(actual, expected);
    }

    #[test]
    fn changed_capacities_follow_the_full_round_oracle(
        changes in prop::collection::vec((0_usize..8, 0_u64..32, 0_u64..32), 0..40),
        initial_cursor in 0_usize..8,
    ) {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the amounts
        // are U256 token amounts (D1). The generated u64 values widen, and U256 has no `-=`, so
        // each balance update is a checked difference.
        // let mut capacities = vec![5_u64; 8];
        // let mut cursor = initial_cursor;
        // for (payer, capacity, requested) in changes {
        //     capacities[payer] = capacity;
        //     let amount = requested.min(capacities.iter().sum());
        //     let plan = allocate_capped_max_min(&capacities, amount, cursor, cap(64)).unwrap();
        //     prop_assert_eq!(&plan, &round_oracle(&capacities, amount, cursor));
        //     for (balance, debit) in capacities.iter_mut().zip(&plan.debits) {
        //         *balance -= debit;
        //     }
        let mut capacities = vec![U256::from_u64(5); 8];
        let mut cursor = initial_cursor;
        for (payer, capacity, requested) in changes {
            capacities[payer] = U256::from_u64(capacity);
            let amount = U256::from_u64(requested).min(amount_total(&capacities));
            let plan = allocate_capped_max_min(&capacities, amount, cursor, cap(64)).unwrap();
            prop_assert_eq!(&plan, &round_oracle(&capacities, amount, cursor));
            for (balance, debit) in capacities.iter_mut().zip(&plan.debits) {
                *balance = balance.checked_sub(*debit).expect("a debit is at most its balance");
            }
            cursor = plan.next_cursor;
        }
    }
    // Added by the dev merge of 2026-11-18 (DR-138 item 22): the shared U256 helpers of the
    // solver agree with BigInt over the full token range (design section 6.5). A capped or
    // checked sum is the exact total when it fits and None above the U256 maximum, and the
    // midpoints are the exact floor and ceiling of (low + high) / 2 when low <= high.
    #[test]
    fn capped_sum_is_the_exact_total_or_none(
        capacities in prop::collection::vec(token_amount(), 0..=8),
        level in token_amount(),
    ) {
        let total: BigInt = capacities.iter().map(|capacity| exact((*capacity).min(level))).sum();
        let expected = (total <= exact(U256::MAX)).then(|| from_exact(&total));
        prop_assert_eq!(capped_sum(&capacities, level), expected);
    }

    #[test]
    fn checked_amount_sum_is_the_exact_total_or_none(
        values in prop::collection::vec(token_amount(), 0..=8),
    ) {
        let total = exact_sum(&values);
        let expected = (total <= exact(U256::MAX)).then(|| from_exact(&total));
        prop_assert_eq!(checked_amount_sum(&values), expected);
    }

    #[test]
    fn midpoints_are_the_exact_floor_and_ceiling(low in token_amount(), high in token_amount()) {
        if low <= high {
            let width = exact(high) - exact(low);
            let floor = exact(low) + &width / 2_u32;
            let ceiling = exact(low) + (&width + 1_u32) / 2_u32;
            prop_assert_eq!(floor_midpoint(low, high), Some(from_exact(&floor)));
            prop_assert_eq!(ceil_midpoint(low, high), Some(from_exact(&ceiling)));
        } else {
            prop_assert_eq!(floor_midpoint(low, high), None);
            prop_assert_eq!(ceil_midpoint(low, high), None);
        }
    }

    // Added by the dev merge of 2026-11-18 (DR-138 item 22): over full-range capacities and
    // obligations, the allocator refuses with InsufficientCapacity exactly when the BigInt sum of
    // the capacities is below the obligation, and otherwise its plan keeps the exact invariants
    // (design section 6.5).
    #[test]
    fn full_range_allocations_keep_the_exact_invariants(
        capacities in prop::collection::vec(token_amount(), 1..=16),
        obligation in token_amount(),
        cursor_seed in any::<usize>(),
    ) {
        let cursor = cursor_seed % capacities.len();
        let result = allocate_capped_max_min(&capacities, obligation, cursor, cap(64));
        if exact_sum(&capacities) < exact(obligation) {
            prop_assert_eq!(result, Err(MonetaryAllocationError::InsufficientCapacity));
        } else {
            let plan = result.expect("the capacities cover the obligation");
            assert_invariants(&capacities, obligation, cursor, &plan);
        }
    }
}
