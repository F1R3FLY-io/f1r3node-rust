// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the offered price, the schedule price,
// the ceilings, the minimum price and the machine maximum are U256 token amounts; the oracles
// multiply in BigInt.
use num_bigint::BigInt;
use proptest::prelude::*;

use super::*;
use crate::rust::interpreter::accounting::phlo_bounds::PhloBoundsError;
use crate::rust::interpreter::accounting::test_support::{amount, amounts, exact, token_amount};

const ENV: PhloEnvironment<'static> = PhloEnvironment {
    protocol_version: 7,
    network: b"test",
    shard: b"root",
    asset: b"REV",
    unit: b"smallest REV unit",
    decimal_scale: 8,
};

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the schedule price is U256. The
// parameter was `price: u64`.
fn schedule(price: U256) -> PhloSchedule<'static> {
    PhloSchedule {
        commitment: [1; 32],
        environment: ENV,
        weights: &[1],
        actual_price: price,
    }
}

// Added by the dev merge of 2026-11-18 (DR-138 item 22): `check` with U256 amounts; the machine
// maximum is the token maximum 2^256 - 1 (it was u64::MAX).
fn check_with_amounts(
    offer: PhloOffer,
    minimum: U256,
    limit: u64,
    ceiling: U256,
    price: U256,
    owners: &[U256],
) -> Result<(), PhloOfferError> {
    let selected = schedule(price);
    let permitted = [selected];
    let terms = SignedPhloControls {
        limit,
        price_ceiling: ceiling,
        required_owner_ceilings: owners,
        permitted_schedules: &permitted,
    };
    check_offered_phlo_controls(ENV, minimum, U256::MAX, offer, terms, selected, 0).map(|_| ())
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): passes the small literal amounts to
// `check_with_amounts` as U256 values. The body was the body of `check_with_amounts`, with u64
// amounts and the machine maximum u64::MAX.
fn check(
    offer: PhloOffer,
    minimum: u64,
    limit: u64,
    ceiling: u64,
    price: u64,
    owners: &[u64],
) -> Result<(), PhloOfferError> {
    check_with_amounts(
        offer,
        amount(minimum),
        limit,
        amount(ceiling),
        amount(price),
        &amounts(owners),
    )
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the literal amounts (schedule price 3,
// ceiling 5, owner ceilings `&[5, 8, 9]`, minimum 2, machine maximum 100, offered prices 5 and 3,
// expected charge 19 and minimum 2) are U256 values.
#[test]
fn permitted_cheaper_schedule_cannot_replace_signed_offer() {
    let selected = schedule(amount(3));
    let permitted = [selected];
    let owners = amounts(&[5, 8, 9]);
    let terms = SignedPhloControls {
        limit: 10,
        price_ceiling: amount(5),
        required_owner_ceilings: &owners,
        permitted_schedules: &permitted,
    };
    assert!(check_phlo_controls(ENV, amount(2), amount(100), terms, selected, 6).is_ok());
    assert_eq!(
        check_offered_phlo_controls(
            ENV,
            amount(2),
            amount(100),
            PhloOffer {
                limit: 10,
                price: amount(5)
            },
            terms,
            selected,
            6
        ),
        Err(PhloOfferError::PriceMismatch)
    );
    let offer = PhloOffer {
        limit: 10,
        price: amount(3),
    };
    let checked =
        check_offered_phlo_controls(ENV, amount(2), amount(100), offer, terms, selected, 6)
            .expect("the signed offer is admitted");
    assert_eq!(checked.offer(), offer);
    assert_eq!(
        checked.controls().numeric().schedule_charge_bound(),
        amount(19)
    );
    assert_eq!(checked.controls().minimum_price(), amount(2));
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the literal amounts are U256 values.
// The case `PhloOffer { limit: 10, price: -1 }` expected NegativePrice; it is commented out
// because an unsigned token amount cannot be negative.
#[test]
fn binding_offer_preserves_the_original_checked_controls() {
    let selected = schedule(amount(3));
    let permitted = [selected];
    let owners = amounts(&[5, 8, 9]);
    let terms = SignedPhloControls {
        limit: 10,
        price_ceiling: amount(5),
        required_owner_ceilings: &owners,
        permitted_schedules: &permitted,
    };
    let controls = check_phlo_controls(ENV, amount(2), amount(51), terms, selected, 6)
        .expect("the controls are admitted");
    let offer = PhloOffer {
        limit: 10,
        price: amount(3),
    };
    let bound = controls.bind_offer(offer).expect("the signed offer binds");
    assert_eq!(bound.controls(), controls);
    assert_eq!(bound.offer(), offer);
    for (offer, expected) in [
        (
            PhloOffer {
                limit: -1,
                price: amount(3),
            },
            PhloOfferError::NegativeLimit,
        ),
        // (
        //     PhloOffer {
        //         limit: 10,
        //         price: -1,
        //     },
        //     PhloOfferError::NegativePrice,
        // ),
        (
            PhloOffer {
                limit: 9,
                price: amount(3),
            },
            PhloOfferError::LimitMismatch,
        ),
        (
            PhloOffer {
                limit: 10,
                price: amount(2),
            },
            PhloOfferError::PriceMismatch,
        ),
        (
            PhloOffer {
                limit: 10,
                price: amount(5),
            },
            PhloOfferError::PriceMismatch,
        ),
    ] {
        assert_eq!(controls.bind_offer(offer), Err(expected));
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the changed price ranges over the
    // whole token range (it was any::<i64>()), and the amounts are U256 values.
    #[test]
    fn bound_offer_refines_without_reconstructing_numeric_evidence(
        limit in 0_u64..=u32::MAX as u64,
        price in 0_u64..=u32::MAX as u64,
        owners in 1_usize..258,
        minimum_seed in any::<u64>(),
        bound_seed in any::<u64>(),
        changed_limit in any::<i64>(),
        changed_price in token_amount(),
    ) {
        let selected = schedule(amount(price));
        let permitted = [selected];
        let ceilings = vec![amount(price); owners];
        let terms = SignedPhloControls {
            limit, price_ceiling: amount(price), required_owner_ceilings: &ceilings,
            permitted_schedules: &permitted,
        };
        let minimum = minimum_seed % (price + 1);
        let bound = bound_seed % (limit + 1);
        let machine_max = limit * price + 1;
        let controls = check_phlo_controls(ENV, amount(minimum), amount(machine_max), terms, selected, bound)
            .expect("generated controls are admitted");
        let result = controls.bind_offer(PhloOffer { limit: changed_limit, price: changed_price });
        prop_assert_eq!(result.is_ok(), changed_limit == limit as i64 && changed_price == amount(price));
        let offered = controls
            .bind_offer(PhloOffer { limit: limit as i64, price: amount(price) })
            .expect("the signed offer binds");
        prop_assert_eq!(offered.controls(), controls);
        prop_assert_eq!(offered.controls().minimum_price(), amount(minimum));
        prop_assert_eq!(offered.controls().resource_bound(), bound);
        prop_assert_eq!(offered.controls().numeric(), controls.numeric());
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the offered prices are U256 values.
// The case `PhloOffer { limit: 1, price: -1 }` expected NegativePrice; it is commented out because
// an unsigned token amount cannot be negative. The widest price was i64::MAX; the token maximum
// 2^256 - 1 is now also admitted at limit 0.
#[test]
fn signed_scalar_domains_and_limit_equality_are_enforced() {
    assert_eq!(
        check(
            PhloOffer {
                limit: -1,
                price: amount(2)
            },
            0,
            1,
            3,
            2,
            &[3]
        ),
        Err(PhloOfferError::NegativeLimit)
    );
    // assert_eq!(
    //     check(
    //         PhloOffer {
    //             limit: 1,
    //             price: -1
    //         },
    //         0,
    //         1,
    //         3,
    //         2,
    //         &[3]
    //     ),
    //     Err(PhloOfferError::NegativePrice)
    // );
    assert_eq!(
        check(
            PhloOffer {
                limit: 1,
                price: amount(2)
            },
            0,
            2,
            3,
            2,
            &[3]
        ),
        Err(PhloOfferError::LimitMismatch)
    );
    assert_eq!(
        check(
            PhloOffer {
                limit: 0,
                price: U256::ZERO
            },
            0,
            0,
            0,
            0,
            &[0]
        ),
        Ok(())
    );
    assert_eq!(
        check(
            PhloOffer {
                limit: i64::MAX,
                price: U256::ZERO
            },
            0,
            i64::MAX as u64,
            0,
            0,
            &[0]
        ),
        Ok(())
    );
    assert_eq!(
        check(
            PhloOffer {
                limit: 0,
                price: amount(i64::MAX as u64)
            },
            0,
            0,
            i64::MAX as u64,
            i64::MAX as u64,
            &[u64::MAX]
        ),
        Ok(())
    );
    assert_eq!(
        check_with_amounts(
            PhloOffer {
                limit: 0,
                price: U256::MAX
            },
            U256::ZERO,
            0,
            U256::MAX,
            U256::MAX,
            &[U256::MAX]
        ),
        Ok(())
    );
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the offered price 3 is a U256 value.
#[test]
fn chain_minimum_and_each_owner_remain_independent_requirements() {
    let offer = PhloOffer {
        limit: 10,
        price: amount(3),
    };
    assert_eq!(
        check(offer, 4, 10, 100, 3, &[100; 257]),
        Err(PhloOfferError::Controls(
            PhloControlsError::BelowMinimumPrice
        ))
    );
    assert_eq!(check(offer, 3, 10, 100, 3, &[100; 257]), Ok(()));
    for position in 0..257 {
        let mut owners = vec![100; 257];
        owners[position] = 2;
        assert_eq!(
            check(offer, 2, 10, 100, 3, &owners),
            Err(PhloOfferError::Controls(PhloControlsError::Numeric(
                PhloBoundsError::OwnerPriceCeilingExceeded
            )))
        );
    }
    assert!(check(offer, 0, 10, 100, 3, &[]).is_err());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the offered price is a small value
    // or a value over the whole token range (it was `prop_oneof![0i64..10, any::<i64>()]`), the
    // amounts are U256 values, and the oracle multiplies in BigInt (it used u128). The oracle's
    // price test was `u64::try_from(offered_price) == Ok(price)`.
    #[test]
    fn offered_checker_matches_refinement_predicate(
        offered_limit in prop_oneof![0i64..30, any::<i64>()],
        offered_price in prop_oneof![(0u64..10).prop_map(amount), token_amount()],
        limit in 0u64..30, price in 0u64..10, ceiling in 0u64..12,
        minimum in 0u64..10, bound in 0u64..30, maximum in 0u64..400,
        owners in prop::collection::vec(0u64..12, 0..65),
    ) {
        let selected = schedule(amount(price));
        let permitted = [selected];
        let owner_amounts = amounts(&owners);
        let terms = SignedPhloControls { limit, price_ceiling: amount(ceiling), required_owner_ceilings: &owner_amounts, permitted_schedules: &permitted };
        let offer = PhloOffer { limit: offered_limit, price: offered_price };
        let expected = u64::try_from(offered_limit) == Ok(limit)
            && offered_price == amount(price)
            && minimum <= price && price <= ceiling && bound <= limit
            && !owners.is_empty() && owners.iter().all(|cap| price <= *cap)
            && BigInt::from(limit) * ceiling < BigInt::from(maximum);
        prop_assert_eq!(check_offered_phlo_controls(ENV, amount(minimum), amount(maximum), offer, terms, selected, bound).is_ok(), expected);
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the amounts are U256 values, the
    // machine maximum is the token maximum (it was u64::MAX), and the expected charge
    // `bound * price + 1` is a U256 value.
    #[test]
    fn arbitrary_owner_count_and_order_do_not_change_offered_charge(
        price in 0u64..100, limit in 0u64..100, owner_count in 1usize..513,
        extra in 0u64..100, work_seed in any::<u64>(),
    ) {
        let bound = work_seed % (limit + 1);
        let owners: Vec<_> = (0..owner_count).map(|index| amount(price + index as u64 + extra)).collect();
        let selected = schedule(amount(price));
        let permitted = [selected];
        let terms = SignedPhloControls { limit, price_ceiling: amount(price + extra), required_owner_ceilings: &owners, permitted_schedules: &permitted };
        let offer = PhloOffer { limit: limit as i64, price: amount(price) };
        let checked = check_offered_phlo_controls(ENV, amount(price), U256::MAX, offer, terms, selected, bound)
            .expect("generated offers are admitted");
        prop_assert_eq!(checked.controls().numeric().schedule_charge_bound(), amount(bound * price + 1));
        let reversed: Vec<_> = owners.iter().copied().rev().collect();
        let reversed_terms = SignedPhloControls { required_owner_ceilings: &reversed, ..terms };
        let reordered = check_offered_phlo_controls(ENV, amount(price), U256::MAX, offer, reversed_terms, selected, bound)
            .expect("reordered owners are admitted");
        prop_assert_eq!(checked.controls().numeric(), reordered.controls().numeric());
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the price ranges over the whole
    // token range (it was `0i64..=i64::MAX`), and the expected outcome is the BigInt test
    // limit * price < 2^256 - 1, that is, limit * price plus the one-unit fee is at most the
    // token maximum (it was the u128 test limit * price < u64::MAX against the machine maximum
    // u64::MAX).
    #[test]
    fn full_width_success_and_overflow_match_widened_arithmetic(
        limit in 0i64..=i64::MAX, price in token_amount(),
        owner_count in 1usize..65,
    ) {
        let owners = vec![price; owner_count];
        let result = check_with_amounts(PhloOffer { limit, price }, U256::ZERO, limit as u64, price, price, &owners);
        prop_assert_eq!(result.is_ok(), BigInt::from(limit) * exact(price) < exact(U256::MAX));
    }
}
