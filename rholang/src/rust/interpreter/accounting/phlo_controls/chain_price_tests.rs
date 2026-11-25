// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the prices, ceilings, minimum prices
// and machine maximums are U256 token amounts; the oracle multiplies in BigInt.
use num_bigint::BigInt;
use proptest::prelude::*;

use super::*;
use crate::rust::interpreter::accounting::test_support::{amount, amounts, token_amount};

const ENV: PhloEnvironment<'static> = PhloEnvironment {
    protocol_version: 6,
    network: b"network",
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

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the literal amounts are U256 values,
// and the machine maximum is the token maximum 2^256 - 1 (it was u64::MAX).
#[test]
fn high_signed_ceiling_does_not_authorize_below_minimum_tariff() {
    let selected = schedule(amount(2));
    let permitted = [selected];
    let owners = amounts(&[100, 200, 300]);
    let terms = SignedPhloControls {
        limit: 10,
        price_ceiling: amount(100),
        required_owner_ceilings: &owners,
        permitted_schedules: &permitted,
    };
    assert!(check_numeric_phlo_bounds(U256::MAX, 10, amount(100), amount(2), 10, &owners).is_ok());
    assert_eq!(
        check_phlo_controls(ENV, amount(3), U256::MAX, terms, selected, 10),
        Err(PhloControlsError::BelowMinimumPrice)
    );
    let checked = check_phlo_controls(ENV, amount(2), U256::MAX, terms, selected, 10)
        .expect("the minimum tariff is met");
    assert_eq!(checked.minimum_price(), amount(2));
    assert_eq!(checked.numeric().schedule_charge_bound(), amount(21));
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the literal amounts are U256 values,
// and the machine maximum is the token maximum 2^256 - 1 (it was u64::MAX).
#[test]
fn captured_minimum_does_not_replace_the_actual_price_or_owner_ceilings() {
    let selected = schedule(amount(3));
    let permitted = [selected];
    let owners = amounts(&[3, 5]);
    let lowered_owners = amounts(&[2, 5]);
    let terms = SignedPhloControls {
        limit: 10,
        price_ceiling: amount(5),
        required_owner_ceilings: &owners,
        permitted_schedules: &permitted,
    };
    let first = check_phlo_controls(ENV, amount(1), U256::MAX, terms, selected, 10)
        .expect("the first minimum is met");
    let second = check_phlo_controls(ENV, amount(2), U256::MAX, terms, selected, 10)
        .expect("the second minimum is met");
    assert_ne!(first, second);
    assert_eq!(first.numeric(), second.numeric());
    assert_eq!(first.numeric().schedule_charge_bound(), amount(31));
    assert_eq!(first.minimum_price(), amount(1));
    assert_eq!(second.minimum_price(), amount(2));
    let denied = SignedPhloControls {
        required_owner_ceilings: &lowered_owners,
        ..terms
    };
    assert_eq!(
        check_phlo_controls(ENV, amount(1), U256::MAX, denied, selected, 10),
        Err(PhloControlsError::Numeric(
            PhloBoundsError::OwnerPriceCeilingExceeded
        ))
    );
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the loop amounts are passed as U256
// values, and the expected minimum and charge are U256 values.
#[test]
fn small_price_domain_matches_the_complete_chain_acceptance_predicate() {
    for minimum in 0..=4 {
        for price in 0..=4 {
            for ceiling in 0..=4 {
                for first in 0..=4 {
                    for second in 0..=4 {
                        for bound in 0..=4 {
                            let selected = schedule(amount(price));
                            let permitted = [selected];
                            let owners = [amount(first), amount(second)];
                            let terms = SignedPhloControls {
                                limit: 3,
                                price_ceiling: amount(ceiling),
                                required_owner_ceilings: &owners,
                                permitted_schedules: &permitted,
                            };
                            let expected = minimum <= price
                                && price <= ceiling
                                && price <= first
                                && price <= second
                                && bound <= 3
                                && 3 * ceiling < 10;
                            let result = check_phlo_controls(
                                ENV,
                                amount(minimum),
                                amount(10),
                                terms,
                                selected,
                                bound,
                            );
                            assert_eq!(
                                result.is_ok(),
                                expected,
                                "{minimum}/{price}/{ceiling}/{first}/{second}/{bound}"
                            );
                            if let Ok(checked) = result {
                                assert_eq!(checked.minimum_price(), amount(minimum));
                                assert_eq!(
                                    checked.numeric().schedule_charge_bound(),
                                    amount(bound * price + 1)
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the minimum, price, ceiling,
    // machine maximum and owner ceilings range over the whole token range (each was
    // any::<u64>()), and the oracle multiplies in BigInt (it used u128).
    #[test]
    fn native_chain_check_matches_unbounded_arithmetic_specification(
        minimum in token_amount(), price in token_amount(), ceiling in token_amount(),
        limit in any::<u64>(), bound in any::<u64>(), machine_max in token_amount(),
        owners in prop::collection::vec(token_amount(), 0..20),
    ) {
        let selected = schedule(price);
        let permitted = [selected];
        let terms = SignedPhloControls { limit, price_ceiling: ceiling, required_owner_ceilings: &owners, permitted_schedules: &permitted };
        let expected = minimum <= price && price <= ceiling && bound <= limit && !owners.is_empty()
            && owners.iter().all(|owner| price <= *owner)
            && BigInt::from(limit) * BigInt::from(ceiling) < BigInt::from(machine_max);
        prop_assert_eq!(check_phlo_controls(ENV, minimum, machine_max, terms, selected, bound).is_ok(), expected);
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the generated amounts are U256
    // values, and the machine maximum is the token maximum 2^256 - 1 (it was u64::MAX).
    #[test]
    fn raising_the_chain_floor_cannot_add_admissions(
        first in 0u64..100, second in 0u64..100, price in 0u64..100,
        ceiling in 0u64..100, owners in prop::collection::vec(0u64..100, 1..20),
    ) {
        let selected = schedule(amount(price));
        let permitted = [selected];
        let owners = amounts(&owners);
        let terms = SignedPhloControls { limit: 10, price_ceiling: amount(ceiling), required_owner_ceilings: &owners, permitted_schedules: &permitted };
        let lower = check_phlo_controls(ENV, amount(first.min(second)), U256::MAX, terms, selected, 10);
        let higher = check_phlo_controls(ENV, amount(first.max(second)), U256::MAX, terms, selected, 10);
        if higher.is_ok() { prop_assert!(lower.is_ok()); }
        let zero = check_phlo_controls(ENV, U256::ZERO, U256::MAX, terms, selected, 10);
        let numeric = check_numeric_phlo_bounds(U256::MAX, 10, amount(ceiling), amount(price), 10, &owners);
        prop_assert_eq!(zero.map(|checked| checked.numeric()), numeric.map_err(PhloControlsError::Numeric));
    }
}
