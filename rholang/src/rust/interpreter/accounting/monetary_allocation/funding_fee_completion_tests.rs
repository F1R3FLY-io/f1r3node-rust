// Added by the dev merge of 2026-11-18 (DR-138 item 22): the BigInt reference.
use num_bigint::BigInt;
use proptest::prelude::*;

use super::super::{
    select_fixed_funding_policy, FundingMinimaxProblem, FundingPolicyResult, FundingSearchLimits,
};
use super::*;
// Added by the dev merge of 2026-11-18 (DR-138 item 22): the token-amount test helpers.
use crate::rust::interpreter::accounting::test_support::{
    amount, amount_rows, amounts, exact, token_amount,
};

fn cap(count: usize) -> NonZeroUsize { NonZeroUsize::new(count).unwrap() }

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the obligations and the
// draws are U256 token amounts (D1). It was: `fn selected(capacities: &[u64], obligations: &[u64],
// eligible: &[Vec<bool>]) -> Vec<Vec<u64>> {`
fn selected(capacities: &[U256], obligations: &[U256], eligible: &[Vec<bool>]) -> Vec<Vec<U256>> {
    let result = select_fixed_funding_policy(
        FundingMinimaxProblem {
            capacities,
            obligations,
            eligible,
        },
        0,
        FundingSearchLimits {
            source_cap: cap(capacities.len()),
            obligation_cap: cap(obligations.len()),
        },
    )
    .unwrap();
    match result {
        FundingPolicyResult::Selected(plan) => plan.assignment().to_vec(),
        FundingPolicyResult::Infeasible { .. } => panic!("feasible fixture"),
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities [10, 10], the obligations
// [2] and [1, 2] and the draws are U256 token amounts (D1), so the literal amounts widen.
#[test]
fn folding_the_fee_into_resource_fairness_changes_the_selected_resource_draws() {
    let capacities = amounts(&[10, 10]);
    let resources = selected(&capacities, &[amount(2)], &[vec![true], vec![true]]);
    assert_eq!(resources, amount_rows(&[vec![1], vec![1]]));
    let combined = selected(&capacities, &amounts(&[1, 2]), &[vec![true; 2], vec![
        true;
        2
    ]]);
    assert_eq!(combined, amount_rows(&[vec![0, 2], vec![1, 0]]));
    assert_ne!(
        combined.iter().map(|row| row[1]).collect::<Vec<_>>(),
        amounts(&[1, 1])
    );
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities [1, 1], the obligation
// [1] and the draws are U256 token amounts (D1), so the literal amounts widen.
#[test]
fn resource_only_selection_can_hide_a_jointly_feasible_plan() {
    let ones = amounts(&[1, 1]);
    let chosen = selected(&ones, &[U256::ONE], &[vec![true], vec![true]]);
    assert_eq!(chosen, amount_rows(&[vec![1], vec![0]]));
    assert!(!can_complete_unit_fee(&ones, &amounts(&[1, 0]), &[true, false], cap(2)).unwrap());
    assert!(can_complete_unit_fee(&ones, &amounts(&[0, 1]), &[true, false], cap(2)).unwrap());
}

#[test]
fn fee_completion_checks_every_source() {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the draws are
    // U256 token amounts (D1), so the literal amounts widen. The full-capacity case runs at the old
    // maximum, 2^64 - 1, and at the U256 maximum (design section 6.2).
    // assert!(matches!(
    //     can_complete_unit_fee(&[2, 0], &[0, 1], &[true; 2], cap(2)),
    //     Err(FundingSearchError::InvalidProblem(
    //         FundingAssignmentError::InsufficientSourceCapacity
    //     ))
    // ));
    // for count in [1, 2, 3, 64, 65, 129] {
    //     let capacities = vec![u64::MAX; count];
    //     for allowed in [false, true] {
    //         assert_eq!(
    //             can_complete_unit_fee(
    //                 &capacities,
    //                 &vec![0; count],
    //                 &vec![allowed; count],
    //                 cap(count)
    //             )
    //             .unwrap(),
    //             allowed
    //         );
    //         assert!(!can_complete_unit_fee(
    //             &capacities,
    //             &capacities,
    //             &vec![allowed; count],
    //             cap(count)
    //         )
    //         .unwrap());
    //     }
    // }
    // assert!(can_complete_unit_fee(&[], &[], &[], cap(1)).is_err());
    // assert!(can_complete_unit_fee(&[1, 1], &[0, 0], &[true; 2], cap(1)).is_err());
    // assert!(can_complete_unit_fee(&[1, 1], &[0], &[true; 2], cap(2)).is_err());
    // assert!(can_complete_unit_fee(&[1, 1], &[0, 0], &[true], cap(2)).is_err());
    assert!(matches!(
        can_complete_unit_fee(&amounts(&[2, 0]), &amounts(&[0, 1]), &[true; 2], cap(2)),
        Err(FundingSearchError::InvalidProblem(
            FundingAssignmentError::InsufficientSourceCapacity
        ))
    ));
    for count in [1, 2, 3, 64, 65, 129] {
        for top in [amount(u64::MAX), U256::MAX] {
            let capacities = vec![top; count];
            for allowed in [false, true] {
                assert_eq!(
                    can_complete_unit_fee(
                        &capacities,
                        &vec![U256::ZERO; count],
                        &vec![allowed; count],
                        cap(count)
                    )
                    .unwrap(),
                    allowed
                );
                assert!(!can_complete_unit_fee(
                    &capacities,
                    &capacities,
                    &vec![allowed; count],
                    cap(count)
                )
                .unwrap());
            }
        }
    }
    let ones = amounts(&[1, 1]);
    let zeros = amounts(&[0, 0]);
    assert!(can_complete_unit_fee(&[], &[], &[], cap(1)).is_err());
    assert!(can_complete_unit_fee(&ones, &zeros, &[true; 2], cap(1)).is_err());
    assert!(can_complete_unit_fee(&ones, &[U256::ZERO], &[true; 2], cap(2)).is_err());
    assert!(can_complete_unit_fee(&ones, &zeros, &[true], cap(2)).is_err());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]
    #[test]
    fn fee_completion_matches_the_independent_remaining_sum(
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the draws are
        // full-range U256 token amounts (D1), and the remaining capacity is a BigInt sum instead of
        // a u128 sum (design sections 6.2 and 6.5).
        // rows in prop::collection::vec((any::<u64>(), any::<u64>(), any::<bool>()), 1..=129),
        //     ) {
        // let capacities: Vec<_> = rows.iter().map(|row| row.0).collect();
        // let draws: Vec<_> = rows.iter().map(|row| row.1.min(row.0)).collect();
        // let eligible: Vec<_> = rows.iter().map(|row| row.2).collect();
        // let remaining: u128 = rows.iter().map(|(capacity, draw, eligible)| if *eligible {
        //     u128::from(*capacity) - u128::from((*draw).min(*capacity))
        // } else { 0 }).sum();
        // prop_assert_eq!(can_complete_unit_fee(&capacities, &draws, &eligible, cap(rows.len())).unwrap(), remaining > 0);
        rows in prop::collection::vec((token_amount(), token_amount(), any::<bool>()), 1..=129),
    ) {
        let capacities: Vec<_> = rows.iter().map(|row| row.0).collect();
        let draws: Vec<_> = rows.iter().map(|row| row.1.min(row.0)).collect();
        let eligible: Vec<_> = rows.iter().map(|row| row.2).collect();
        let remaining: BigInt = rows.iter().map(|(capacity, draw, eligible)| if *eligible {
            exact(*capacity) - exact((*draw).min(*capacity))
        } else { BigInt::from(0_u8) }).sum();
        prop_assert_eq!(can_complete_unit_fee(&capacities, &draws, &eligible, cap(rows.len())).unwrap(), remaining > BigInt::from(0_u8));
    }
}
