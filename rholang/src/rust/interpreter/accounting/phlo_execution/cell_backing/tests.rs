// Added by the dev merge of 2026-11-18 (DR-138 item 22): the divisor of the full-range unit value.
use std::num::NonZeroU64;

// Added by the dev merge of 2026-11-18 (DR-138 item 22): the BigInt oracle of the interval model.
use num_bigint::BigInt;
use proptest::prelude::*;

use super::*;
// Added by the dev merge of 2026-11-18 (DR-138 item 22): the token-amount test helpers.
use crate::rust::interpreter::accounting::test_support::{
    amount, amounts, exact, exact_sum, from_exact, token_amount,
};

fn limits() -> RetainedCellBackingLimits {
    RetainedCellBackingLimits {
        cells: 4096,
        contributions: 16384,
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the unit value, the source amounts and
// the contributions are U256 token amounts (D1). The interval model computes in BigInt instead of
// u128, the cell sum uses the BigInt oracle, and the overlap is the BigInt max(0, ·) of the old
// `saturating_sub`, not `monus` (D9).
// fn check(quantity: u64, value: u64, sources: &[u64]) -> CellBacking {
//     let actual = split_backing(quantity, value, sources.iter().copied(), limits()).unwrap();
//     assert_eq!(actual.offsets.len(), quantity as usize + 1);
//     let mut totals = vec![0u64; sources.len()];
//     for (cell, bounds) in actual.offsets.windows(2).enumerate() {
//         let rows = &actual.contributions[bounds[0]..bounds[1]];
//         assert!(rows
//             .windows(2)
//             .all(|pair| pair[0].source_index < pair[1].source_index));
//         assert!(rows.iter().all(|row| row.amount > 0));
//         assert_eq!(rows.iter().map(|row| row.amount).sum::<u64>(), value);
//         let mut start = 0u128;
//         for (source, amount) in sources.iter().copied().enumerate() {
//             let end = start + u128::from(amount);
//             let cell_start = cell as u128 * u128::from(value);
//             let cell_end = cell_start + u128::from(value);
//             let expected = end.min(cell_end).saturating_sub(start.max(cell_start)) as u64;
//             let observed = rows
//                 .iter()
//                 .find(|row| row.source_index == source)
//                 .map_or(0, |row| row.amount);
//             assert_eq!(observed, expected);
//             totals[source] = totals[source].checked_add(observed).unwrap();
//             start = end;
//         }
//     }
//     assert_eq!(totals, sources);
//     if value == 0 {
//         assert!(actual.contributions.is_empty());
//     } else {
//         let positive = sources.iter().filter(|amount| **amount > 0).count();
//         assert!(actual.contributions.len() < positive + quantity as usize);
//     }
//     actual
// }
fn check(quantity: u64, value: U256, sources: &[U256]) -> CellBacking {
    let actual = split_backing(quantity, value, sources.iter().copied(), limits()).unwrap();
    assert_eq!(actual.offsets.len(), quantity as usize + 1);
    let mut totals = vec![U256::ZERO; sources.len()];
    for (cell, bounds) in actual.offsets.windows(2).enumerate() {
        let rows = &actual.contributions[bounds[0]..bounds[1]];
        assert!(rows
            .windows(2)
            .all(|pair| pair[0].source_index < pair[1].source_index));
        assert!(rows.iter().all(|row| !row.amount.is_zero()));
        let cell_amounts = rows.iter().map(|row| row.amount).collect::<Vec<_>>();
        assert_eq!(exact_sum(&cell_amounts), exact(value));
        let mut start = BigInt::from(0_u8);
        for (source, amount) in sources.iter().copied().enumerate() {
            let end = &start + exact(amount);
            let cell_start = BigInt::from(cell) * exact(value);
            let cell_end = &cell_start + exact(value);
            let overlap = (&end).min(&cell_end) - (&start).max(&cell_start);
            let expected = from_exact(&overlap.max(BigInt::from(0_u8)));
            let observed = rows
                .iter()
                .find(|row| row.source_index == source)
                .map_or(U256::ZERO, |row| row.amount);
            assert_eq!(observed, expected);
            totals[source] = totals[source]
                .checked_add(observed)
                .expect("a source total is a token amount");
            start = end;
        }
    }
    assert_eq!(totals, sources);
    if value.is_zero() {
        assert!(actual.contributions.is_empty());
    } else {
        let positive = sources.iter().filter(|amount| !amount.is_zero()).count();
        assert!(actual.contributions.len() < positive + quantity as usize);
    }
    actual
}

#[test]
fn retained_cell_backing_preserves_source_and_cell_totals_without_dense_expansion() {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the unit value and the source
    // amounts are U256 token amounts (D1), so the literal amounts widen. The full-width cases also
    // run at the U256 maximum: two halves and one unit, and three thirds (3 divides 2^256 - 1).
    // let actual = check(3, 5, &[4, 7, 4]);
    // assert_eq!(actual.offsets, [0, 2, 3, 5]);
    // check(1, u64::MAX, &[i64::MAX as u64, 0, i64::MAX as u64, 1]);
    // check(3, u64::MAX / 3, &[u64::MAX]);
    // for count in [1usize, 3, 65, 1000] {
    //     for quantity in [1, 3, 31] {
    //         let total = quantity * 17;
    //         let sources = (0..count)
    //             .map(|i| total / count as u64 + u64::from((i as u64) < total % count as u64))
    //             .collect::<Vec<_>>();
    //         check(quantity, 17, &sources);
    //         check(quantity, 0, &vec![0; count]);
    //     }
    // }
    let actual = check(3, amount(5), &amounts(&[4, 7, 4]));
    assert_eq!(actual.offsets, [0, 2, 3, 5]);
    check(
        1,
        amount(u64::MAX),
        &amounts(&[i64::MAX as u64, 0, i64::MAX as u64, 1]),
    );
    check(3, amount(u64::MAX / 3), &amounts(&[u64::MAX]));
    let half = U256::MAX
        .div_rem_u64(NonZeroU64::new(2).expect("two is nonzero"))
        .0;
    check(1, U256::MAX, &[half, U256::ZERO, half, U256::ONE]);
    let third = U256::MAX
        .div_rem_u64(NonZeroU64::new(3).expect("three is nonzero"))
        .0;
    check(3, third, &[U256::MAX]);
    for count in [1usize, 3, 65, 1000] {
        for quantity in [1, 3, 31] {
            let total = quantity * 17;
            let sources = (0..count)
                .map(|i| total / count as u64 + u64::from((i as u64) < total % count as u64))
                .collect::<Vec<_>>();
            check(quantity, amount(17), &amounts(&sources));
            check(quantity, U256::ZERO, &vec![U256::ZERO; count]);
        }
    }
}

#[test]
fn retained_cell_backing_rejects_amount_mismatch_overflow_and_limits() {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the unit value and the source
    // amounts are U256 token amounts (D1), so the literal amounts widen. The overflow case moves to
    // the U256 maximum. Its old amounts, two cells of 2^64 - 1, are an ordinary value now, and the
    // `check` after the table accepts them.
    // for (quantity, value, sources) in [
    //     (3, 5, vec![4, 7, 3]),
    //     (3, 5, vec![4, 7, 5]),
    //     (3, 0, vec![0, 1]),
    //     (2, u64::MAX, vec![u64::MAX, u64::MAX]),
    //     (0, 0, vec![]),
    //     (u64::MAX, 0, vec![0]),
    // ] {
    //     assert!(split_backing(quantity, value, sources.into_iter(), limits()).is_err());
    // }
    for (quantity, value, sources) in [
        (3, amount(5), amounts(&[4, 7, 3])),
        (3, amount(5), amounts(&[4, 7, 5])),
        (3, U256::ZERO, amounts(&[0, 1])),
        (2, U256::MAX, vec![U256::MAX, U256::MAX]),
        (0, U256::ZERO, Vec::new()),
        (u64::MAX, U256::ZERO, amounts(&[0])),
    ] {
        assert!(split_backing(quantity, value, sources.into_iter(), limits()).is_err());
    }
    check(2, amount(u64::MAX), &amounts(&[u64::MAX, u64::MAX]));
    for bound in [
        RetainedCellBackingLimits {
            cells: 2,
            ..limits()
        },
        RetainedCellBackingLimits {
            contributions: 4,
            ..limits()
        },
    ] {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the unit value and the source
        // amounts are U256 token amounts (D1), so the literal amounts widen. It was:
        // `assert!(split_backing(3, 5, [4, 7, 4].into_iter(), bound).is_err());`
        assert!(split_backing(3, amount(5), amounts(&[4, 7, 4]).into_iter(), bound).is_err());
    }
    let exact = RetainedCellBackingLimits {
        cells: 3,
        contributions: 5,
    };
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the unit value and the source
    // amounts are U256 token amounts (D1), so the literal amounts widen. It was:
    // `assert!(split_backing(3, 5, [4, 7, 4].into_iter(), exact).is_ok());`
    assert!(split_backing(3, amount(5), amounts(&[4, 7, 4]).into_iter(), exact).is_ok());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the unit value and the cuts are
    // full-range U256 token amounts (D1). The value is divided by the quantity, so the total stays
    // at most 2^256 - 1. The cuts reduce modulo total + 1 in BigInt, and the source amounts are
    // checked differences of the sorted cuts. The value was `0u64..100_000` and the cuts were
    // `any::<u64>()`.
    // #[test]
    // fn retained_cell_backing_matches_interval_model_for_arbitrary_partitions(
    //     quantity in 1u64..65,
    //     value in 0u64..100_000,
    //     mut cuts in prop::collection::vec(any::<u64>(), 0..130),
    // ) {
    //     let total = quantity * value;
    //     cuts.iter_mut().for_each(|cut| *cut %= total + 1);
    //     cuts.extend([0, total]);
    //     cuts.sort_unstable();
    //     let sources = cuts.windows(2).map(|pair| pair[1] - pair[0]).collect::<Vec<_>>();
    //     check(quantity, value, &sources);
    // }
    #[test]
    fn retained_cell_backing_matches_interval_model_for_arbitrary_partitions(
        quantity in 1u64..65,
        value in token_amount(),
        cuts in prop::collection::vec(token_amount(), 0..130),
    ) {
        let value = value
            .div_rem_u64(NonZeroU64::new(quantity).expect("a positive quantity"))
            .0;
        let total = value.mul_u64(quantity).expect("the divided value fits the quantity");
        let mut cuts = cuts
            .into_iter()
            .map(|cut| from_exact(&(exact(cut) % (exact(total) + 1_u32))))
            .collect::<Vec<_>>();
        cuts.extend([U256::ZERO, total]);
        cuts.sort_unstable();
        let sources = cuts
            .windows(2)
            .map(|pair| pair[1].checked_sub(pair[0]).expect("the cuts are sorted"))
            .collect::<Vec<_>>();
        check(quantity, value, &sources);
    }
}
