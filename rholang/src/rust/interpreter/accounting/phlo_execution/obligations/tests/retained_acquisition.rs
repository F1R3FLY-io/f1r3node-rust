// Added by the dev merge of 2026-11-18 (DR-138 item 22): the nonzero limit that divides the U256
// maximum.
use std::num::NonZeroU64;

// Added by the dev merge of 2026-11-18 (DR-138 item 22): the BigInt oracle of the column sums.
use num_bigint::BigInt;

use super::*;
use crate::rust::interpreter::accounting::phlo_execution::{
    check_phlo_family_consent, check_phlo_funding_family, DecodedPhloFamilyIntent,
    PhloConsentLimits, PhloFundingCase, PhloFundingLimits, PhloFundingSource, PhloResourceAmount,
    PhloSourceConsent,
};
// Added by the dev merge of 2026-11-18 (DR-138 item 22): the token-amount test helpers.
use crate::rust::interpreter::accounting::test_support::{amounts, exact, exact_sum};

#[test]
fn retained_acquisition_is_a_separate_funded_obligation_not_a_comm() {
    let authority = Sig::Ground(vec![1]);
    let required = [resource(&authority)];
    let retained = [PhloResourceAmount {
        resource: required[0],
        quantity: 3,
    }];
    let base = execution(&SCHEDULES, &[], &required, &required);
    let checked = base.with_retained_acquisitions(&retained).unwrap();
    assert_eq!(checked.usage(), base.usage());
    assert_eq!(checked.fresh_usage(), base.fresh_usage());
    assert_eq!(base.retained_usage(), 0);
    assert_eq!(checked.retained_usage(), 3);
    assert_eq!(checked.witness(), base.witness());
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): token amounts are U256 (D1), so the
    // literal amounts widen. It was: `assert_eq!(checked.retained_acquisition_value(), 6);`
    assert_eq!(checked.retained_acquisition_value(), U256::from_u64(6));
    let obligations =
        project_phlo_obligations(checked, PhloOutcome::Accepted(&[]), cap(3)).unwrap();
    assert_eq!(obligations.keys(), &[
        PhloObligationKey::Fee,
        PhloObligationKey::Resource(required[0]),
        PhloObligationKey::RetainedResource(required[0])
    ]);
    assert_eq!(obligations.quantities(), &[1, 1, 3]);
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the obligation amounts are U256
    // token amounts (D1), so the literal amounts widen. It was: `assert_eq!(obligations.amounts(),
    // &[1, 2, 6]);`
    assert_eq!(obligations.amounts(), amounts(&[1, 2, 6]));
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): token amounts are U256 (D1), so the
    // literal amounts widen. It was: `assert_eq!(obligations.total(), 9);`
    assert_eq!(obligations.total(), U256::from_u64(9));
    let keys = obligations.encoded_keys(wire_limits(), 65_536).unwrap();
    assert_ne!(keys[1], keys[2]);
    assert!(matches!(
        PhloObligationKeyV1::decode(&keys[2], wire_limits()).unwrap(),
        PhloObligationKeyV1::RetainedResource(_)
    ));
    for outcome in [
        PhloOutcome::AdmissionRejected,
        PhloOutcome::Accepted(&[PhloFailure::User]),
        PhloOutcome::Accepted(&[PhloFailure::Platform]),
        PhloOutcome::Accepted(&[PhloFailure::Certificate]),
        PhloOutcome::Accepted(&[PhloFailure::Unclassified]),
        PhloOutcome::Accepted(&[PhloFailure::User, PhloFailure::Platform]),
    ] {
        assert_eq!(
            project_phlo_obligations(checked, outcome, cap(3)),
            Err(PhloObligationError::RetainedResourcesOnFailure)
        );
    }
    assert_eq!(
        project_phlo_obligations(checked, PhloOutcome::Accepted(&[]), cap(2)),
        Err(PhloObligationError::TooManyObligations)
    );
    let prepaid = execution(&SCHEDULES, &required, &required, &[])
        .with_retained_acquisitions(&retained)
        .unwrap();
    assert_eq!(
        project_phlo_obligations(prepaid, PhloOutcome::Accepted(&[]), cap(2))
            .unwrap()
            .amounts(),
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the obligation amounts are U256
        // token amounts (D1), so the literal amounts widen.
        // &[1, 6]
        amounts(&[1, 6])
    );
}

#[test]
fn retained_acquisition_requires_distinct_backing_and_signed_resource_permission() {
    let authority = Sig::Ground(vec![1]);
    let required = [resource(&authority)];
    let retained = [PhloResourceAmount {
        resource: required[0],
        quantity: 3,
    }];
    let checked = execution(&SCHEDULES, &[], &required, &required)
        .with_retained_acquisitions(&retained)
        .unwrap();
    let obligations =
        project_phlo_obligations(checked, PhloOutcome::Accepted(&[]), cap(3)).unwrap();
    for n in [1usize, 3, 65] {
        let identities = (0..n).map(|i| (i as u64).to_be_bytes()).collect::<Vec<_>>();
        let keys = identities
            .iter()
            .map(|id| id.as_slice())
            .collect::<Vec<_>>();
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the source capacities are U256
        // token amounts (D1). It was: `let capacity = vec![9u64; n];`
        let capacity = vec![U256::from_u64(9); n];
        let eligible = vec![vec![true; 3]; n];
        let input = PhloObligationFundingInput {
            source_keys: &keys,
            capacities: &capacity,
            eligible: &eligible,
            canonical_resource_cursor: 0,
            canonical_fee_cursor: 0,
        };
        let selection = obligations
            .select_funding(input, selection_limits())
            .unwrap()
            .unwrap();
        for (column, expected) in [1u64, 2, 6].into_iter().enumerate() {
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the assignment cells are
            // U256 token amounts (D1); the BigInt oracle sums each column, because U256 has no `+`.
            // assert_eq!(
            //     selection
            //         .assignment()
            //         .iter()
            //         .map(|row| row[column])
            //         .sum::<u64>(),
            //     expected
            // );
            assert_eq!(
                exact_sum(
                    &selection
                        .assignment()
                        .iter()
                        .map(|row| row[column])
                        .collect::<Vec<_>>()
                ),
                BigInt::from(expected)
            );
        }
        let sources = keys
            .iter()
            .map(|custody| PhloFundingSource {
                custody,
                // Changed by the dev merge of 2026-11-18 (DR-138 item 22): token amounts are U256
                // (D1), so the literal amounts widen. It was: `capacity: 9,` `exposure_limit: 9,`
                // `debit_limit: 9,`
                capacity: U256::from_u64(9),
                exposure_limit: U256::from_u64(9),
                debit_limit: U256::from_u64(9),
            })
            .collect::<Vec<_>>();
        let cases = [PhloFundingCase {
            obligations: &obligations,
            eligible: &eligible,
            assignment: selection.assignment(),
        }];
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): token amounts are U256 (D1), so
        // the literal amounts widen. It was: `let family = check_phlo_funding_family(&sources,
        // &cases, 9, PhloFundingLimits {`
        let family =
            check_phlo_funding_family(&sources, &cases, U256::from_u64(9), PhloFundingLimits {
                sources: cap(65),
                cases: cap(1),
                obligations: cap(3),
                assignment_cells: 195,
                custody_bytes: 1024,
            })
            .unwrap();
        let policies = keys
            .iter()
            .map(|custody| PhloSourceConsent {
                custody,
                // Changed by the dev merge of 2026-11-18 (DR-138 item 22): token amounts are U256
                // (D1), so the literal amounts widen. It was: `hold_cap: 9,` `debit_cap: 9,`
                hold_cap: U256::from_u64(9),
                debit_cap: U256::from_u64(9),
                fee_permitted: true,
                resources: &required,
            })
            .collect::<Vec<_>>();
        let intent = DecodedPhloFamilyIntent {
            controls: checked.controls().terms(),
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): token amounts are U256 (D1),
            // so the literal amounts widen. It was: `total_exposure: 9,`
            total_exposure: U256::from_u64(9),
            sources: &policies,
        };
        let consent_limits = PhloConsentLimits {
            sources: 65,
            permission_entries: 65,
            case_cells: 195,
            authority_nodes: 1024,
            key_bytes: 1_048_576,
        };
        assert!(check_phlo_family_consent(&family, intent, consent_limits).is_ok());
        let denied = keys
            .iter()
            .map(|custody| PhloSourceConsent {
                custody,
                // Changed by the dev merge of 2026-11-18 (DR-138 item 22): token amounts are U256
                // (D1), so the literal amounts widen. It was: `hold_cap: 9,` `debit_cap: 9,`
                hold_cap: U256::from_u64(9),
                debit_cap: U256::from_u64(9),
                fee_permitted: true,
                resources: &[],
            })
            .collect::<Vec<_>>();
        assert!(check_phlo_family_consent(
            &family,
            DecodedPhloFamilyIntent {
                sources: &denied,
                ..intent
            },
            consent_limits
        )
        .is_err());
        assert!(
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): token amounts are U256 (D1),
            // so the literal amounts widen. It was: `check_phlo_funding_family(&sources, &cases, 8,
            // PhloFundingLimits {`
            check_phlo_funding_family(&sources, &cases, U256::from_u64(8), PhloFundingLimits {
                sources: cap(65),
                cases: cap(1),
                obligations: cap(3),
                assignment_cells: 195,
                custody_bytes: 1024,
            })
            .is_err()
        );
    }
}

#[test]
fn retained_acquisition_checks_zero_quantities_and_overflow() {
    let authority = Sig::Ground(vec![1]);
    let base = execution(&SCHEDULES, &[], &[], &[]);
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the retained value is the U256
    // product of the u64 usage and the U256 price (D1), so the u64 maximum quantity at price 2 is
    // in range, and the product overflows only at the U256 scale. The zero quantity keeps its
    // check. The old case is a companion that checks the exact value. The overflow case takes the
    // largest price that the controls accept at the fixture limit of 100 000, and a quantity of 100
    // 001. The loop was:
    // for quantity in [0, u64::MAX] {
    //     let output = [PhloResourceAmount {
    //         resource: resource(&authority),
    //         quantity,
    //     }];
    //     assert!(base.with_retained_acquisitions(&output).is_err());
    // }
    let zero = [PhloResourceAmount {
        resource: resource(&authority),
        quantity: 0,
    }];
    assert_eq!(
        base.with_retained_acquisitions(&zero),
        Err(PhloExecutionError::ZeroQuantity)
    );
    let largest = [PhloResourceAmount {
        resource: resource(&authority),
        quantity: u64::MAX,
    }];
    let retained = base
        .with_retained_acquisitions(&largest)
        .expect("the u64 maximum quantity at price 2 is in range");
    assert_eq!(retained.retained_usage(), u64::MAX);
    assert_eq!(
        exact(retained.retained_acquisition_value()),
        BigInt::from(u64::MAX) * 2_u32
    );
    let limit = NonZeroU64::new(100_000).expect("the fixture limit is nonzero");
    let (price, _) = U256::MAX.div_rem_u64(limit);
    let schedules = [PhloSchedule {
        actual_price: price,
        ..SCHEDULES[0]
    }];
    let wide = execution(&schedules, &[], &[], &[]);
    let above = [PhloResourceAmount {
        resource: resource(&authority),
        quantity: limit.get() + 1,
    }];
    assert!(exact(price) * (limit.get() + 1) > exact(U256::MAX));
    assert_eq!(
        wide.with_retained_acquisitions(&above),
        Err(PhloExecutionError::ArithmeticOverflow)
    );
    let output = [PhloResourceAmount {
        resource: resource(&authority),
        quantity: 1,
    }];
    let unknown = [PhloResourceAmount {
        resource: PhloResource {
            class: 3,
            ..resource(&authority)
        },
        quantity: 1,
    }];
    assert!(base.with_retained_acquisitions(&unknown).is_err());
    let free = PhloResource {
        class: 2,
        ..resource(&authority)
    };
    let overflowing = [
        PhloResourceAmount {
            resource: free,
            quantity: u64::MAX,
        },
        PhloResourceAmount {
            resource: free,
            quantity: 1,
        },
    ];
    assert!(base.with_retained_acquisitions(&overflowing).is_err());
    let retained = base.with_retained_acquisitions(&output).unwrap();
    let cleared = retained.with_retained_acquisitions(&[]).unwrap();
    assert_eq!(cleared, base);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]
    #[test]
    fn retained_acquisition_projection_refines_separate_conservation(
        used in 0usize..10, fresh in 0usize..10, retained in 1u64..1000,
        split in any::<bool>(), price in 0u64..1000,
    ) {
        let authority = Sig::And(Box::new(Sig::Ground(vec![1])), Box::new(Sig::Ground(vec![2])));
        let resources = vec![resource(&authority); used + fresh];
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the schedule price, the total
        // and the amounts are U256 token amounts (D1); the generated u64 values are small, so the
        // u64 products widen. It was: `let schedules = [PhloSchedule { actual_price: price,
        // ..SCHEDULES[0] }];`
        let schedules = [PhloSchedule { actual_price: U256::from_u64(price), ..SCHEDULES[0] }];
        let base = execution(&schedules, &resources[..used], &resources, &resources[used..]);
        let outputs = if split && retained > 1 {
            vec![PhloResourceAmount { resource: resource(&authority), quantity: 1 },
                PhloResourceAmount { resource: resource(&authority), quantity: retained - 1 }]
        } else { vec![PhloResourceAmount { resource: resource(&authority), quantity: retained }] };
        let checked = base.with_retained_acquisitions(&outputs).unwrap();
        let obligations = project_phlo_obligations(checked, PhloOutcome::Accepted(&[]), cap(3)).unwrap();
        prop_assert_eq!(checked.usage(), 2 * (used + fresh) as u64);
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the schedule price, the total
        // and the amounts are U256 token amounts (D1); the generated u64 values are small, so the
        // u64 products widen. It was: `prop_assert_eq!(obligations.total(), 1 + 2 * (fresh as u64 +
        // retained) * price);`
        prop_assert_eq!(obligations.total(), U256::from_u64(1 + 2 * (fresh as u64 + retained) * price));
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the schedule price, the total
        // and the amounts are U256 token amounts (D1); the generated u64 values are small, so the
        // u64 products widen. It was: `prop_assert_eq!(obligations.amounts().last().copied(),
        // Some(2 * retained * price));`
        prop_assert_eq!(obligations.amounts().last().copied(), Some(U256::from_u64(2 * retained * price)));
        prop_assert_eq!(obligations.quantities().last().copied(), Some(retained));
        let mut reversed = outputs.clone(); reversed.reverse();
        let other = base.with_retained_acquisitions(&reversed).unwrap();
        let compared = project_phlo_obligations(other, PhloOutcome::Accepted(&[]), cap(3)).unwrap();
        prop_assert_eq!(obligations.amounts(), compared.amounts());
        prop_assert_eq!(obligations.encoded_keys(wire_limits(), 65_536).unwrap(), compared.encoded_keys(wire_limits(), 65_536).unwrap());
    }
}
