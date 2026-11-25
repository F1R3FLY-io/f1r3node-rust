use proptest::prelude::*;

use super::*;
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the schedule price, the ceilings, the
// minimum price and the machine maximum are U256 token amounts.
use crate::rust::interpreter::accounting::test_support::{amount, amounts, token_amount};

// Added by the dev merge of 2026-11-18 (DR-138 item 22): the owner ceilings of the fixture terms,
// as a constant so that a reference to it lives for `'static` (the literal `&[3, 4]` was a
// promoted u64 slice).
const OWNER_CEILINGS: [U256; 2] = [U256::from_u64(3), U256::from_u64(4)];

const ENV: PhloEnvironment<'static> = PhloEnvironment {
    protocol_version: 6,
    network: b"network",
    shard: b"shard",
    asset: b"REV",
    unit: b"native",
    decimal_scale: 8,
};
const SCHEDULES: [PhloSchedule<'static>; 1] = [PhloSchedule {
    commitment: [1; 32],
    environment: ENV,
    weights: &[1],
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the price is U256. It was
    // `actual_price: 2,`.
    actual_price: U256::from_u64(2),
}];

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the minimum price, the machine maximum
// (the token maximum; it was u64::MAX), the price ceiling 3 and the owner ceilings `&[3, 4]` are
// U256 values.
fn checked() -> CheckedPhloControls<'static> {
    check_phlo_controls(
        ENV,
        U256::ZERO,
        U256::MAX,
        SignedPhloControls {
            limit: 10,
            price_ceiling: amount(3),
            required_owner_ceilings: &OWNER_CEILINGS,
            permitted_schedules: &SCHEDULES,
        },
        SCHEDULES[0],
        8,
    )
    .unwrap()
}

fn terms() -> PhloFundingTerms<'static> {
    PhloFundingTerms {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the owner ceilings are U256.
        // They were `&[3, 4]`.
        required_owner_ceilings: &OWNER_CEILINGS,
        asset: b"REV",
        schedule_commitment: [1; 32],
    }
}

#[test]
fn funding_terms_bind_actual_execution_without_changing_checked_costs() {
    let controls = checked();
    let result = check_phlo_funding_terms(controls, terms()).unwrap();
    assert_eq!(result.controls(), controls);
    assert_eq!(result.terms(), terms());
    assert_eq!(result.controls().numeric(), controls.numeric());
    assert_eq!(result.controls().resource_bound(), 8);
}

#[test]
fn declared_schedule_alias_cannot_replace_actual_execution_commitment() {
    let declared = PhloFundingTerms {
        schedule_commitment: [7; 32],
        ..terms()
    };
    assert_eq!(
        check_phlo_funding_terms(checked(), declared),
        Err(PhloFundingTermsError::ScheduleMismatch)
    );
    assert_eq!(checked().schedule().commitment, [1; 32]);
    for byte in 0..32 {
        for bit in 0..8 {
            let mut changed = terms();
            changed.schedule_commitment[byte] ^= 1 << bit;
            assert_eq!(
                check_phlo_funding_terms(checked(), changed),
                Err(PhloFundingTermsError::ScheduleMismatch)
            );
        }
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the altered owner ceilings are U256
// values made from the same literals.
#[test]
fn terms_reject_asset_substitution_and_missing_or_altered_owner_ceilings() {
    let changed = PhloFundingTerms {
        asset: b"another asset",
        ..terms()
    };
    assert_eq!(
        check_phlo_funding_terms(checked(), changed),
        Err(PhloFundingTermsError::AssetMismatch)
    );
    for ceilings in [vec![], vec![3], vec![3, 5], vec![4, 3], vec![3, 4, 1]] {
        let ceilings = amounts(&ceilings);
        let changed = PhloFundingTerms {
            required_owner_ceilings: &ceilings,
            ..terms()
        };
        assert_eq!(
            check_phlo_funding_terms(checked(), changed),
            Err(PhloFundingTermsError::OwnerCeilingsMismatch)
        );
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the owner ceilings range over
    // [2, 2^256 - 1] (they were `2u64..=u64::MAX`), the minimum price, the machine maximum (the
    // token maximum; it was u64::MAX) and the price ceiling 3 are U256 values, and an altered
    // ceiling flips its lowest bit through its bytes (it was `^= 1`).
    #[test]
    fn generated_funding_terms_require_exact_context_for_arbitrary_owner_cohorts(
        ceilings in prop::collection::vec(token_amount().prop_map(|ceiling| ceiling.max(amount(2))), 1..130),
        commitment in any::<[u8; 32]>(), asset in prop::collection::vec(any::<u8>(), 1..65),
        offset in any::<usize>(),
    ) {
        let environment = PhloEnvironment {asset: &asset, ..ENV};
        let schedules = [PhloSchedule {commitment, environment, ..SCHEDULES[0]}];
        let controls = check_phlo_controls(environment, U256::ZERO, U256::MAX, SignedPhloControls {
            limit: 10, price_ceiling: amount(3), required_owner_ceilings: &ceilings,
            permitted_schedules: &schedules,
        }, schedules[0], 8).unwrap();
        let terms = PhloFundingTerms {required_owner_ceilings: &ceilings, asset: &asset, schedule_commitment: commitment};
        prop_assert_eq!(check_phlo_funding_terms(controls, terms).unwrap().controls(), controls);
        let mut bad_commitment = commitment; bad_commitment[offset % 32] ^= 1;
        prop_assert_eq!(check_phlo_funding_terms(controls, PhloFundingTerms {schedule_commitment: bad_commitment, ..terms}), Err(PhloFundingTermsError::ScheduleMismatch));
        let mut bad_asset = asset.clone(); bad_asset.push(0);
        prop_assert_eq!(check_phlo_funding_terms(controls, PhloFundingTerms {asset: &bad_asset, ..terms}), Err(PhloFundingTermsError::AssetMismatch));
        let mut bad_ceilings = ceilings.clone(); let index = offset % bad_ceilings.len();
        let mut bytes = bad_ceilings[index].to_be_bytes(); bytes[31] ^= 1; bad_ceilings[index] = U256::from_be_bytes(bytes);
        prop_assert_eq!(check_phlo_funding_terms(controls, PhloFundingTerms {required_owner_ceilings: &bad_ceilings, ..terms}), Err(PhloFundingTermsError::OwnerCeilingsMismatch));
    }
}
