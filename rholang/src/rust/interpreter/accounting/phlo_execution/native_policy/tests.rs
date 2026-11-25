use proptest::prelude::*;
// Added by the dev merge of 2026-11-18 (DR-138 item 22): dev's token amount.
use shared::rust::u256::U256;

use super::*;
// Added by the dev merge of 2026-11-18 (DR-138 item 22): the BigInt oracle and the full-range
// token-amount strategy.
use crate::rust::interpreter::accounting::test_support::{exact, token_amount};

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the holds are U256 and reach Rholang as
// BigInt terms (D14), so the i64 hold check `check_native_holds` and its `OutOfRange` error are
// gone, and this test of them is gone. The full-width source amounts are tested by
// `every_branch_partition_of_a_hold_fits_the_native_amounts` below and by the native amount tests
// of `phlo_execution::funding`.
// #[test]
// fn native_family_preflight_bounds_each_hold_without_bounding_the_sum() {
//     let maximum = i64::MAX as u64;
//     for holds in [vec![0], vec![maximum], vec![maximum; 129]] {
//         check_native_holds(&holds).unwrap();
//     }
//     for too_large in [maximum + 1, u64::MAX] {
//         for position in 0..129 {
//             let mut holds = vec![0; 129];
//             holds[position] = too_large;
//             assert!(matches!(
//                 check_native_holds(&holds),
//                 Err(NativePhloPolicyError::Amount(
//                     NativePhloAmountError::OutOfRange
//                 ))
//             ));
//         }
//     }
// }

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the holds are U256 and reach Rholang
    // as BigInt terms (D14), so the i64 hold check `check_native_holds` and its `OutOfRange` error
    // are gone, and this test of them is gone. The full-width source amounts are tested by
    // `every_branch_partition_of_a_hold_fits_the_native_amounts` below and by the native amount
    // tests of `phlo_execution::funding`.
    // #[test]
    // fn native_family_preflight_accepts_exactly_representable_holds(
    //     holds in prop::collection::vec(any::<u64>(), 1..130),
    // ) {
    //     let original = holds.clone();
    //     let result = check_native_holds(&holds);
    //     prop_assert_eq!(result.is_ok(), holds.iter().all(|hold| *hold <= i64::MAX as u64));
    //     prop_assert_eq!(holds, original);
    // }
    //
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the holds, debits and fees are U256
    // token amounts (D1) over the full range, and the BigInt oracle checks the parts. The i64 hold
    // check is gone (D14), so the test no longer calls it, and its name no longer names it.
    // #[test]
    // fn native_family_preflight_implies_all_bounded_branch_partitions_fit(
    //     holds in prop::collection::vec(0_u64..=i64::MAX as u64, 1..130),
    //     branches in prop::collection::vec((any::<u64>(), any::<u64>()), 1..17),
    // ) {
    //     check_native_holds(&holds).unwrap();
    //     for (index, hold) in holds.iter().copied().enumerate() {
    //         let custody = index.to_be_bytes();
    //         for (debit_seed, fee_seed) in &branches {
    //             let debit = debit_seed % (hold + 1);
    //             let fee = fee_seed % (debit + 1);
    //             let amounts = NativePhloSourceAmounts::checked(&custody, hold, debit, fee).unwrap();
    //             prop_assert_eq!(amounts.custody(), custody.as_slice());
    //             prop_assert_eq!(amounts.acquisition() as u64, debit - fee);
    //             prop_assert_eq!(amounts.refund() as u64, hold - debit);
    //             prop_assert_eq!(amounts.fee() as u64, fee);
    //             prop_assert_eq!(
    //                 amounts.acquisition() as u128 + amounts.fee() as u128 + amounts.refund() as u128,
    //                 u128::from(hold)
    //             );
    //         }
    //     }
    // }
    #[test]
    fn every_branch_partition_of_a_hold_fits_the_native_amounts(
        holds in prop::collection::vec(token_amount(), 1..130),
        branches in prop::collection::vec((token_amount(), token_amount()), 1..17),
    ) {
        for (index, hold) in holds.iter().copied().enumerate() {
            let custody = index.to_be_bytes();
            for (debit_seed, fee_seed) in &branches {
                let debit = U256::try_from(&(exact(*debit_seed) % (exact(hold) + 1_u32)))
                    .expect("the debit is at most the hold");
                let fee = U256::try_from(&(exact(*fee_seed) % (exact(debit) + 1_u32)))
                    .expect("the fee is at most the debit");
                let amounts = NativePhloSourceAmounts::checked(&custody, hold, debit, fee).unwrap();
                prop_assert_eq!(amounts.custody(), custody.as_slice());
                prop_assert_eq!(exact(amounts.acquisition()), exact(debit) - exact(fee));
                prop_assert_eq!(exact(amounts.refund()), exact(hold) - exact(debit));
                prop_assert_eq!(amounts.fee(), fee);
                prop_assert_eq!(
                    exact(amounts.acquisition()) + exact(amounts.fee()) + exact(amounts.refund()),
                    exact(hold)
                );
            }
        }
    }
}
