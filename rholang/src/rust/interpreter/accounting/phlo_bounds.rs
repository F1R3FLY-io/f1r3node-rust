use shared::rust::u256::U256;
use thiserror::Error;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NumericPhloBounds {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): both charges are REV amounts in
    // dev's 256-bit token range. The fields were:
    // signed_charge_ceiling: u64,
    // schedule_charge_bound: u64,
    signed_charge_ceiling: U256,
    schedule_charge_bound: U256,
}

impl NumericPhloBounds {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the charges are U256. The getters
    // were:
    // pub fn signed_charge_ceiling(self) -> u64 { self.signed_charge_ceiling }
    // pub fn schedule_charge_bound(self) -> u64 { self.schedule_charge_bound }
    pub fn signed_charge_ceiling(self) -> U256 { self.signed_charge_ceiling }

    pub fn schedule_charge_bound(self) -> U256 { self.schedule_charge_bound }
}

#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum PhloBoundsError {
    #[error("phlo bounds require owner price consent")]
    MissingOwnerConsent,
    #[error("resource bound exceeds the signed phlo limit")]
    LimitExceeded,
    #[error("schedule price exceeds the signed phlo price ceiling")]
    PriceCeilingExceeded,
    #[error("schedule price exceeds a required owner's price ceiling")]
    OwnerPriceCeilingExceeded,
    #[error("phlo charge arithmetic overflow")]
    ChargeOverflow,
    #[error("signed charge ceiling exceeds the machine maximum")]
    MachineMaximumExceeded,
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the machine maximum, the price
// ceiling, the actual price and the owner ceilings are token amounts (U256); the limit and the
// resource bound stay phlo units (u64). Each charge is the exact product plus the fixed fee of
// one, and a product or sum above 2^256 - 1 is ChargeOverflow, as a u64 overflow was. The
// signature was:
// pub fn check_numeric_phlo_bounds(
//     machine_max: u64,
//     limit: u64,
//     ceiling: u64,
//     price: u64,
//     bound: u64,
//     owners: &[u64],
// ) -> Result<NumericPhloBounds, PhloBoundsError> {
pub fn check_numeric_phlo_bounds(
    machine_max: U256,
    limit: u64,
    ceiling: U256,
    price: U256,
    bound: u64,
    owners: &[U256],
) -> Result<NumericPhloBounds, PhloBoundsError> {
    if owners.is_empty() {
        return Err(PhloBoundsError::MissingOwnerConsent);
    }
    if bound > limit {
        return Err(PhloBoundsError::LimitExceeded);
    }
    if price > ceiling {
        return Err(PhloBoundsError::PriceCeilingExceeded);
    }
    if owners.iter().any(|owner| price > *owner) {
        return Err(PhloBoundsError::OwnerPriceCeilingExceeded);
    }
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): U256::mul_u64 and checked_add
    // replace the u64 arithmetic. The charge was:
    // let signed_charge_ceiling = limit
    //     .checked_mul(ceiling)
    //     .and_then(|amount| amount.checked_add(1))
    //     .ok_or(PhloBoundsError::ChargeOverflow)?;
    let signed_charge_ceiling = ceiling
        .mul_u64(limit)
        .and_then(|amount| amount.checked_add(U256::ONE))
        .ok_or(PhloBoundsError::ChargeOverflow)?;
    if signed_charge_ceiling > machine_max {
        return Err(PhloBoundsError::MachineMaximumExceeded);
    }
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): U256::mul_u64 and checked_add
    // replace the u64 arithmetic. The bound was:
    // let schedule_charge_bound = bound
    //     .checked_mul(price)
    //     .and_then(|amount| amount.checked_add(1))
    //     .ok_or(PhloBoundsError::ChargeOverflow)?;
    let schedule_charge_bound = price
        .mul_u64(bound)
        .and_then(|amount| amount.checked_add(U256::ONE))
        .ok_or(PhloBoundsError::ChargeOverflow)?;
    Ok(NumericPhloBounds {
        signed_charge_ceiling,
        schedule_charge_bound,
    })
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU64;

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the oracle is BigInt, and the
    // token-amount arguments are U256 values from the accounting test helpers.
    use num_bigint::BigInt;
    use proptest::prelude::*;

    use super::*;
    use crate::rust::interpreter::accounting::test_support::{
        amount, amounts, exact, token_amount,
    };

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the oracle computes in BigInt, so
    // it stays exact over the 256-bit token range. It was:
    // fn reference(
    //     machine_max: u64,
    //     limit: u64,
    //     ceiling: u64,
    //     price: u64,
    //     bound: u64,
    //     owners: &[u64],
    // ) -> Option<(u128, u128)> {
    //     let signed = u128::from(limit) * u128::from(ceiling) + 1;
    //     let scheduled = u128::from(bound) * u128::from(price) + 1;
    //     (!owners.is_empty()
    //         && bound <= limit
    //         && price <= ceiling
    //         && owners.iter().all(|owner| price <= *owner)
    //         && signed <= u128::from(machine_max))
    //     .then_some((signed, scheduled))
    // }
    fn reference(
        machine_max: U256,
        limit: u64,
        ceiling: U256,
        price: U256,
        bound: u64,
        owners: &[U256],
    ) -> Option<(BigInt, BigInt)> {
        let signed = BigInt::from(limit) * exact(ceiling) + 1;
        let scheduled = BigInt::from(bound) * exact(price) + 1;
        (!owners.is_empty()
            && bound <= limit
            && price <= ceiling
            && owners.iter().all(|owner| price <= *owner)
            && signed <= exact(machine_max))
        .then_some((signed, scheduled))
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the charges are compared as
    // BigInt values. It was:
    // fn values(result: Result<NumericPhloBounds, PhloBoundsError>) -> Option<(u128, u128)> {
    //     result.ok().map(|checked| {
    //         (
    //             u128::from(checked.signed_charge_ceiling()),
    //             u128::from(checked.schedule_charge_bound()),
    //         )
    //     })
    // }
    fn values(result: Result<NumericPhloBounds, PhloBoundsError>) -> Option<(BigInt, BigInt)> {
        result.ok().map(|checked| {
            (
                exact(checked.signed_charge_ceiling()),
                exact(checked.schedule_charge_bound()),
            )
        })
    }

    // Added by the dev merge of 2026-11-18 (DR-138 item 22): passes the small literal amounts
    // of the tests below to check_numeric_phlo_bounds as U256 values.
    fn check(
        machine_max: u64,
        limit: u64,
        ceiling: u64,
        price: u64,
        bound: u64,
        owners: &[u64],
    ) -> Result<NumericPhloBounds, PhloBoundsError> {
        check_numeric_phlo_bounds(
            amount(machine_max),
            limit,
            amount(ceiling),
            amount(price),
            bound,
            &amounts(owners),
        )
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the cases call `check` with the
    // same literals, and the expected charges are U256 values.
    #[test]
    fn signed_and_actual_price_bounds_remain_distinct() {
        let checked = check(31, 10, 3, 2, 10, &[3, 5, 8]).expect("the bounds are admitted");
        assert_eq!(checked.signed_charge_ceiling(), amount(31));
        assert_eq!(checked.schedule_charge_bound(), amount(21));
        let tighter = check(31, 10, 3, 2, 6, &[3, 5, 8]).expect("the tighter bound is admitted");
        assert_eq!(tighter.signed_charge_ceiling(), amount(31));
        assert_eq!(tighter.schedule_charge_bound(), amount(13));
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the cases call `check` with the
    // same literals.
    #[test]
    fn required_owner_count_never_multiplies_the_bill() {
        let expected = check(31, 10, 3, 2, 10, &[3]);
        for count in 1..=256 {
            assert_eq!(check(31, 10, 3, 2, 10, &vec![3; count]), expected);
        }
        assert_eq!(
            check(31, 10, 3, 2, 10, &[]),
            Err(PhloBoundsError::MissingOwnerConsent),
        );
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the cases call `check` with the
    // same literals.
    #[test]
    fn every_required_owner_can_reject_an_otherwise_funded_draw() {
        for count in [1, 2, 3, 64, 65, 129] {
            for position in 0..count {
                let mut owners = vec![3; count];
                owners[position] = 1;
                assert_eq!(
                    check(31, 10, 3, 2, 10, &owners),
                    Err(PhloBoundsError::OwnerPriceCeilingExceeded),
                );
            }
        }
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the first three cases call
    // `check` with the same literals. The two overflow cases were
    // `(u64::MAX, u64::MAX, 2, 0, 0, &[0])` and `(u64::MAX, u64::MAX, 1, 0, 0, &[0])`, both
    // ChargeOverflow because the u64 charge overflowed. In U256 their charges, 2^65 - 1 and 2^64,
    // fit the token range and exceed the u64 machine maximum, so they are now
    // MachineMaximumExceeded. The overflow cases move to the token maximum: a limit of u64::MAX
    // or 1 with a price ceiling of 2^256 - 1 overflows the product or the fee.
    #[test]
    fn each_numeric_rejection_is_explicit() {
        assert_eq!(
            check(31, 10, 3, 2, 11, &[3]),
            Err(PhloBoundsError::LimitExceeded),
        );
        assert_eq!(
            check(31, 10, 3, 4, 10, &[4]),
            Err(PhloBoundsError::PriceCeilingExceeded),
        );
        assert_eq!(
            check(30, 10, 3, 2, 10, &[3]),
            Err(PhloBoundsError::MachineMaximumExceeded),
        );
        assert_eq!(
            check(u64::MAX, u64::MAX, 2, 0, 0, &[0]),
            Err(PhloBoundsError::MachineMaximumExceeded),
        );
        assert_eq!(
            check(u64::MAX, u64::MAX, 1, 0, 0, &[0]),
            Err(PhloBoundsError::MachineMaximumExceeded),
        );
        assert_eq!(
            check_numeric_phlo_bounds(U256::MAX, u64::MAX, U256::MAX, U256::ZERO, 0, &[U256::ZERO]),
            Err(PhloBoundsError::ChargeOverflow),
        );
        assert_eq!(
            check_numeric_phlo_bounds(U256::MAX, 1, U256::MAX, U256::ZERO, 0, &[U256::ZERO]),
            Err(PhloBoundsError::ChargeOverflow),
        );
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the full-width case was
    // `check_numeric_phlo_bounds(u64::MAX, u64::MAX - 1, 1, 1, u64::MAX - 1, &[1])`, whose charges
    // were both u64::MAX. It is now a limit and bound of 1 with price and ceiling 2^256 - 2, whose
    // charges are both the token maximum 2^256 - 1. The zero-fee cases used u64::MAX for the
    // ceiling and the price; they use 2^256 - 1. The limits and bounds stay u64.
    #[test]
    fn fee_zero_limits_and_full_width_boundaries_are_exact() {
        let below_maximum = U256::MAX
            .checked_sub(U256::ONE)
            .expect("2^256 - 1 exceeds one");
        let maximum = check_numeric_phlo_bounds(U256::MAX, 1, below_maximum, below_maximum, 1, &[
            below_maximum,
        ])
        .expect("both charges are exactly the token maximum");
        assert_eq!(maximum.signed_charge_ceiling(), U256::MAX);
        assert_eq!(maximum.schedule_charge_bound(), U256::MAX);
        for (limit, ceiling, price, bound) in [
            (0, U256::MAX, U256::MAX, 0),
            (u64::MAX, U256::ZERO, U256::ZERO, u64::MAX),
            (0, U256::ZERO, U256::ZERO, 0),
        ] {
            let checked =
                check_numeric_phlo_bounds(U256::ONE, limit, ceiling, price, bound, &[price])
                    .expect("each charge is the fee of one");
            assert_eq!(checked.signed_charge_ceiling(), U256::ONE);
            assert_eq!(checked.schedule_charge_bound(), U256::ONE);
            assert_eq!(
                check_numeric_phlo_bounds(U256::ZERO, limit, ceiling, price, bound, &[price]),
                Err(PhloBoundsError::MachineMaximumExceeded),
            );
        }
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the cases call `check` with the
    // same literals, and the oracle takes the amounts as U256 values.
    #[test]
    fn exhaustive_small_inputs_match_the_formal_predicate() {
        for limit in 0..=5 {
            for ceiling in 0..=5 {
                for price in 0..=5 {
                    for bound in 0..=5 {
                        for machine_max in 0..=26 {
                            for owners in [vec![], vec![0], vec![2, 5, 3], vec![5; 4]] {
                                assert_eq!(
                                    values(check(
                                        machine_max,
                                        limit,
                                        ceiling,
                                        price,
                                        bound,
                                        &owners,
                                    )),
                                    reference(
                                        amount(machine_max),
                                        limit,
                                        amount(ceiling),
                                        amount(price),
                                        bound,
                                        &amounts(&owners),
                                    ),
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the machine maximum, the
        // ceiling, the price and the owner ceilings range over the whole token range, and the
        // oracle is BigInt. Every generator was any::<u64>().
        #[test]
        fn full_width_inputs_match_wide_integer_reference(
            machine_max in token_amount(),
            limit in any::<u64>(),
            ceiling in token_amount(),
            price in token_amount(),
            bound in any::<u64>(),
            owners in prop::collection::vec(token_amount(), 0..257),
        ) {
            prop_assert_eq!(
                values(check_numeric_phlo_bounds(machine_max, limit, ceiling, price, bound, &owners)),
                reference(machine_max, limit, ceiling, price, bound, &owners),
            );
        }

        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the machine maximum is the
        // token maximum 2^256 - 1 (it was u64::MAX), the amounts are U256 values, the expected
        // charges are BigInt values (they were u128), and the machine maximum one below the
        // signed charge uses checked_sub (it was `- 1`).
        #[test]
        fn admitted_bounds_conserve_limits_under_owner_reordering(
            limit in any::<u32>(),
            ceiling in any::<u32>(),
            price_seed in any::<u64>(),
            bound_seed in any::<u64>(),
            owner_offsets in prop::collection::vec(any::<u32>(), 1..257),
        ) {
            let limit = u64::from(limit);
            let ceiling = u64::from(ceiling);
            let price = price_seed % (ceiling + 1);
            let bound = bound_seed % (limit + 1);
            let owners: Vec<_> = owner_offsets.iter().map(|offset| amount(price + u64::from(*offset))).collect();
            let expected = check_numeric_phlo_bounds(U256::MAX, limit, amount(ceiling), amount(price), bound, &owners)
                .expect("generated bounds are admitted");
            prop_assert_eq!(exact(expected.signed_charge_ceiling()), BigInt::from(limit) * ceiling + 1);
            prop_assert_eq!(exact(expected.schedule_charge_bound()), BigInt::from(bound) * price + 1);
            prop_assert!(expected.schedule_charge_bound() <= expected.signed_charge_ceiling());
            let mut reordered = owners.clone();
            reordered.reverse();
            prop_assert_eq!(check_numeric_phlo_bounds(U256::MAX, limit, amount(ceiling), amount(price), bound, &reordered), Ok(expected));
            reordered.extend_from_slice(&owners);
            prop_assert_eq!(check_numeric_phlo_bounds(U256::MAX, limit, amount(ceiling), amount(price), bound, &reordered), Ok(expected));
            let below_charge = expected
                .signed_charge_ceiling()
                .checked_sub(U256::ONE)
                .expect("a signed charge includes the fee of one");
            prop_assert_eq!(check_numeric_phlo_bounds(below_charge, limit, amount(ceiling), amount(price), bound, &owners), Err(PhloBoundsError::MachineMaximumExceeded));
        }

        // Added by the dev merge of 2026-11-18 (DR-138 item 22): with the token maximum as the
        // machine maximum, the largest admitted price ceiling for a limit is
        // floor((2^256 - 2) / limit), whose signed charge is at most 2^256 - 1. One unit more
        // makes the charge exceed 2^256 - 1, which is ChargeOverflow. At limit 1 the boundary is
        // the ceiling 2^256 - 2 (admitted) against 2^256 - 1 (refused).
        #[test]
        fn the_token_maximum_bounds_the_signed_charge_exactly(limit in 1_u64..=u64::MAX) {
            let below_maximum = U256::MAX.checked_sub(U256::ONE).expect("2^256 - 1 exceeds one");
            let (largest, _) = below_maximum.div_rem_u64(NonZeroU64::new(limit).expect("the limit is positive"));
            let admitted = check_numeric_phlo_bounds(U256::MAX, limit, largest, U256::ZERO, 0, &[U256::ZERO])
                .expect("the largest ceiling is admitted");
            prop_assert_eq!(exact(admitted.signed_charge_ceiling()), BigInt::from(limit) * exact(largest) + 1);
            prop_assert!(exact(admitted.signed_charge_ceiling()) <= exact(U256::MAX));
            let above = largest.checked_add(U256::ONE).expect("the quotient is below 2^256 - 1");
            prop_assert_eq!(
                check_numeric_phlo_bounds(U256::MAX, limit, above, U256::ZERO, 0, &[U256::ZERO]),
                Err(PhloBoundsError::ChargeOverflow),
            );
        }
    }
}
