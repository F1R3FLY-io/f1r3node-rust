use std::collections::BTreeMap;
use std::num::NonZeroUsize;

use proptest::prelude::*;

use super::*;
use crate::rust::interpreter::accounting::monetary_allocation::FundingSearchLimits;
// Added by the dev merge of 2026-11-18 (DR-138 item 22): the token-amount test helpers.
use crate::rust::interpreter::accounting::test_support::{amount, amount_rows, amounts};

fn limits() -> FundingFamilyLimits {
    FundingFamilyLimits {
        search: FundingSearchLimits {
            source_cap: NonZeroUsize::new(129).unwrap(),
            obligation_cap: NonZeroUsize::new(16).unwrap(),
        },
        case_cap: NonZeroUsize::new(16).unwrap(),
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the draws are U256 token amounts (D1).
// It was: `fn key(rows: &[&[u64]], cursor: usize) -> FundingFamilyResourcePriority {`
fn key(rows: &[&[U256]], cursor: usize) -> FundingFamilyResourcePriority {
    FundingFamilyResourcePriority::from_canonical_resource_draws(rows, cursor, limits()).unwrap()
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the draws are U256 token amounts (D1),
// so the literal rows widen.
#[test]
fn family_priority_later_rank_wins_over_earlier_residual_tie() {
    let fair = key(&[&amounts(&[0, 1]), &amounts(&[1, 1])], 0);
    let early_tie = key(&[&amounts(&[1, 0]), &amounts(&[2, 0])], 0);
    assert_eq!(fair.compare(&early_tie).unwrap(), Ordering::Less);
    assert_eq!(early_tie.compare(&fair).unwrap(), Ordering::Greater);
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the draws are U256 token amounts (D1),
// so the literal rows widen.
#[test]
fn family_priority_selects_alpha_tie_after_all_fairness_ranks() {
    let alpha = key(&[&amounts(&[0, 1, 1, 0, 0]), &amounts(&[0, 1, 1, 1, 0])], 0);
    let beta = key(&[&amounts(&[0, 0, 1, 1, 0]), &amounts(&[1, 0, 1, 1, 0])], 0);
    assert_eq!(alpha.compare(&beta).unwrap(), Ordering::Less);
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the draws are U256 token amounts (D1),
// so the literal rows widen.
#[test]
fn family_priority_is_not_worst_case_liability_minimization() {
    let x = key(&[&amounts(&[2, 0]), &amounts(&[2, 2])], 0);
    let y = key(&[&amounts(&[1, 1]), &amounts(&[3, 1])], 0);
    assert_eq!(y.compare(&x).unwrap(), Ordering::Less);
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the draws are U256 token amounts (D1),
// so the literal rows widen.
#[test]
fn family_priority_rejects_incompatible_and_unbounded_inputs() {
    let base = key(&[&amounts(&[1, 0])], 0);
    for other in [
        key(&[&amounts(&[2, 0])], 0),
        key(&[&amounts(&[1, 0])], 1),
        key(&[&amounts(&[1, 0, 0])], 0),
        key(&[&amounts(&[1, 0]), &amounts(&[0, 0])], 0),
    ] {
        assert_eq!(
            base.compare(&other),
            Err(FundingFamilyError::IncompatiblePriorityContext)
        );
    }
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the row [2^64 - 1, 1] sums to 2^64,
    // an ordinary U256 value now (D1), so the overflow case moves to the U256 maximum and expects
    // Overflow, and the old row is accepted (design section 6.3).
    // assert!(
    //     FundingFamilyResourcePriority::from_canonical_resource_draws(
    //         &[&[u64::MAX, 1]],
    //         0,
    //         limits()
    //     )
    //     .is_err()
    // );
    assert_eq!(
        FundingFamilyResourcePriority::from_canonical_resource_draws(
            &[&[U256::MAX, U256::ONE]],
            0,
            limits()
        )
        .err(),
        Some(FundingSearchError::Overflow.into())
    );
    assert!(
        FundingFamilyResourcePriority::from_canonical_resource_draws(
            &[&[amount(u64::MAX), U256::ONE]],
            0,
            limits()
        )
        .is_ok()
    );
    assert!(
        FundingFamilyResourcePriority::from_canonical_resource_draws(
            &[&amounts(&[1, 0]), &[U256::ONE]],
            0,
            limits()
        )
        .is_err()
    );
}

#[test]
fn family_priority_supports_large_source_counts_without_amount_iteration() {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the draws are U256 token amounts
    // (D1). The large draw runs at the old maximum, 2^64 - 1, and at the U256 maximum (design
    // section 6.2).
    // for n in [1, 3, 65, 129] {
    //     let mut amounts = vec![0; n];
    //     amounts[n - 1] = u64::MAX;
    //     for cursor in [0, n - 1] {
    //         let value = key(&[&amounts], cursor);
    //         assert_eq!(value.compare(&value).unwrap(), Ordering::Equal);
    //     }
    // }
    for n in [1, 3, 65, 129] {
        for top in [amount(u64::MAX), U256::MAX] {
            let mut draws = vec![U256::ZERO; n];
            draws[n - 1] = top;
            for cursor in [0, n - 1] {
                let value = key(&[&draws], cursor);
                assert_eq!(value.compare(&value).unwrap(), Ordering::Equal);
            }
        }
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the draws are U256 token amounts (D1).
// It was: `fn oracle(left: &[Vec<u64>], right: &[Vec<u64>], cursor: usize) -> Ordering {`
fn oracle(left: &[Vec<U256>], right: &[Vec<U256>], cursor: usize) -> Ordering {
    for (lhs, rhs) in left.iter().zip(right) {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the histogram counts U256 draws
        // (D1). It was: `let mut histogram = BTreeMap::<u64, (usize, usize)>::new();`
        let mut histogram = BTreeMap::<U256, (usize, usize)>::new();
        for value in lhs {
            histogram.entry(*value).or_default().0 += 1;
        }
        for value in rhs {
            histogram.entry(*value).or_default().1 += 1;
        }
        for (l, r) in histogram.values().rev() {
            if l != r {
                return l.cmp(r);
            }
        }
    }
    for (lhs, rhs) in left.iter().zip(right) {
        for offset in 0..lhs.len() {
            let i = (cursor + offset) % lhs.len();
            if lhs[i] != rhs[i] {
                return rhs[i].cmp(&lhs[i]);
            }
        }
    }
    Ordering::Equal
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]
    #[test]
    fn family_priority_matches_histogram_oracle_and_order_laws(
        data in (1_usize..7, 1_usize..5).prop_flat_map(|(n, k)| (
            Just((n, k)), prop::collection::vec(0_u64..17, k),
            prop::collection::vec(0_usize..n, k*16*3), 0_usize..n,
        ))
    ) {
        let ((n, k), amounts, recipients, cursor) = data;
        let mut candidates = vec![vec![vec![0_u64; n]; k]; 3];
        for c in 0..3 {
            for o in 0..k {
                for unit in 0..amounts[o] as usize { candidates[c][o][recipients[(c*k+o)*16+unit]] += 1; }
            }
        }
        // Added by the dev merge of 2026-11-18 (DR-138 item 22): the draws are U256 token amounts
        // (D1); the generated unit counts widen.
        let candidates: Vec<Vec<Vec<U256>>> = candidates.iter().map(|rows| amount_rows(rows)).collect();
        let keys: Vec<_> = candidates.iter().map(|rows| key(&rows.iter().map(Vec::as_slice).collect::<Vec<_>>(), cursor)).collect();
        for a in 0..3 {
            for b in 0..3 {
                let comparison = keys[a].compare(&keys[b]).unwrap();
                prop_assert_eq!(comparison, oracle(&candidates[a], &candidates[b], cursor));
                prop_assert_eq!(comparison.reverse(), keys[b].compare(&keys[a]).unwrap());
                if comparison == Ordering::Equal { prop_assert_eq!(&candidates[a], &candidates[b]); }
                for c in 0..3 {
                    if comparison != Ordering::Greater && keys[b].compare(&keys[c]).unwrap() != Ordering::Greater {
                        prop_assert_ne!(keys[a].compare(&keys[c]).unwrap(), Ordering::Greater);
                    }
                }
            }
        }
    }
}
