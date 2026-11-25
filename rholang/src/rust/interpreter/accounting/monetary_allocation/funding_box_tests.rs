// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the U256 divisor and the BigInt oracle.
// The std import was: `use std::num::NonZeroUsize;`
use std::num::{NonZeroU64, NonZeroUsize};

use num_bigint::BigInt;
use proptest::prelude::*;

use super::*;
use crate::rust::interpreter::accounting::monetary_allocation::check_funding_deficit;
// Added by the dev merge of 2026-11-18 (DR-138 item 22): the token-amount test helpers.
use crate::rust::interpreter::accounting::test_support::{
    amount, amount_rows, amount_total, amounts, bounded_amounts, exact, exact_sum, from_exact,
    small_amount, token_amount,
};

fn limits(problem: FundingBoxProblem<'_>) -> FundingSearchLimits {
    FundingSearchLimits {
        source_cap: NonZeroUsize::new(problem.upper.len().max(1)).unwrap(),
        obligation_cap: NonZeroUsize::new(problem.obligations.len().max(1)).unwrap(),
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the cells are U256 token amounts (D1);
// U256 has no `+`, so `amount_total` sums each row.
// fn row_sums(matrix: &[Vec<u64>]) -> Vec<u64> { matrix.iter().map(|row| row.iter().sum()).collect() }
fn row_sums(matrix: &[Vec<U256>]) -> Vec<U256> {
    matrix.iter().map(|row| amount_total(row)).collect()
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the cells, the bounds and the moved
// amount are U256 token amounts (D1). The transition model computes in BigInt instead of i128 and
// u128, the column sums use the BigInt oracle, and the lower-bound deficit is the BigInt max(0, ·)
// of the old `saturating_sub`, not `monus` (D9).
// pub(super) fn assert_transition(
//     problem: FundingBoxProblem<'_>,
//     before: &[Vec<u64>],
//     after: &[Vec<u64>],
//     receiver: usize,
//     donor: usize,
//     amount: u64,
//     path: &[(usize, usize, usize)],
// ) {
//     assert_ne!(receiver, donor);
//     assert!(amount > 0);
//     let old = row_sums(before);
//     let new = row_sums(after);
//     let mut sources = std::collections::BTreeSet::from([receiver]);
//     let mut obligations = std::collections::BTreeSet::new();
//     let mut expected: Vec<Vec<i128>> = before
//         .iter()
//         .map(|row| row.iter().map(|x| i128::from(*x)).collect())
//         .collect();
//     let mut node = receiver;
//     for &(prior, j, next) in path.iter().rev() {
//         assert_eq!(prior, node);
//         assert!(sources.insert(next));
//         assert!(obligations.insert(j));
//         assert!(problem.eligible[prior][j]);
//         assert!(before[next][j] >= amount);
//         expected[prior][j] += i128::from(amount);
//         expected[next][j] -= i128::from(amount);
//         node = next;
//     }
//     assert_eq!(node, donor);
//     for i in 0..old.len() {
//         for j in 0..problem.obligations.len() {
//             assert_eq!(i128::from(after[i][j]), expected[i][j]);
//             assert!(problem.eligible[i][j] || after[i][j] == 0);
//         }
//         assert!(new[i] <= problem.upper[i]);
//         assert!(new[i] >= old[i].min(problem.lower[i]));
//         assert_eq!(
//             i128::from(new[i]) - i128::from(old[i]),
//             if i == receiver {
//                 i128::from(amount)
//             } else if i == donor {
//                 -i128::from(amount)
//             } else {
//                 0
//             }
//         );
//     }
//     for (j, required) in problem.obligations.iter().enumerate() {
//         assert_eq!(after.iter().map(|row| row[j]).sum::<u64>(), *required);
//     }
//     let deficit = |rows: &[u64]| -> u128 {
//         rows.iter()
//             .zip(problem.lower)
//             .map(|(value, lower)| u128::from(lower.saturating_sub(*value)))
//             .sum()
//     };
//     assert_eq!(deficit(&old) - deficit(&new), u128::from(amount));
// }
pub(super) fn assert_transition(
    problem: FundingBoxProblem<'_>,
    before: &[Vec<U256>],
    after: &[Vec<U256>],
    receiver: usize,
    donor: usize,
    amount: U256,
    path: &[(usize, usize, usize)],
) {
    assert_ne!(receiver, donor);
    assert!(!amount.is_zero());
    let old = row_sums(before);
    let new = row_sums(after);
    let mut sources = std::collections::BTreeSet::from([receiver]);
    let mut obligations = std::collections::BTreeSet::new();
    let mut expected: Vec<Vec<BigInt>> = before
        .iter()
        .map(|row| row.iter().map(|x| exact(*x)).collect())
        .collect();
    let mut node = receiver;
    for &(prior, j, next) in path.iter().rev() {
        assert_eq!(prior, node);
        assert!(sources.insert(next));
        assert!(obligations.insert(j));
        assert!(problem.eligible[prior][j]);
        assert!(before[next][j] >= amount);
        expected[prior][j] += exact(amount);
        expected[next][j] -= exact(amount);
        node = next;
    }
    assert_eq!(node, donor);
    for i in 0..old.len() {
        for j in 0..problem.obligations.len() {
            assert_eq!(exact(after[i][j]), expected[i][j]);
            assert!(problem.eligible[i][j] || after[i][j].is_zero());
        }
        assert!(new[i] <= problem.upper[i]);
        assert!(new[i] >= old[i].min(problem.lower[i]));
        assert_eq!(
            exact(new[i]) - exact(old[i]),
            if i == receiver {
                exact(amount)
            } else if i == donor {
                -exact(amount)
            } else {
                BigInt::from(0_u8)
            }
        );
    }
    for (j, required) in problem.obligations.iter().enumerate() {
        let column = after.iter().map(|row| row[j]).collect::<Vec<_>>();
        assert_eq!(exact_sum(&column), exact(*required));
    }
    let deficit = |rows: &[U256]| -> BigInt {
        rows.iter()
            .zip(problem.lower)
            .map(|(value, lower)| (exact(*lower) - exact(*value)).max(BigInt::from(0_u8)))
            .sum()
    };
    assert_eq!(deficit(&old) - deficit(&new), exact(amount));
}

fn validate_result(problem: FundingBoxProblem<'_>, result: FundingBoxFeasibility) -> bool {
    match result {
        FundingBoxFeasibility::Feasible { assignment, totals } => {
            assert_eq!(
                check_funding_assignment(
                    problem.upper,
                    problem.obligations,
                    problem.eligible,
                    &assignment,
                    limits(problem).source_cap,
                    limits(problem).obligation_cap,
                ),
                Ok(totals.clone())
            );
            assert!(totals
                .source_debits()
                .iter()
                .zip(problem.lower)
                .all(|(x, lo)| x >= lo));
            true
        }
        FundingBoxFeasibility::UpperDeficit {
            selected_obligations,
        } => {
            assert!(check_funding_deficit(
                problem.upper,
                problem.obligations,
                problem.eligible,
                &selected_obligations,
                limits(problem).source_cap,
                limits(problem).obligation_cap,
            )
            .unwrap());
            false
        }
        FundingBoxFeasibility::LowerDeficit { selected_sources } => {
            assert!(check_lower_funding_cut(problem, &selected_sources, limits(problem)).unwrap());
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the bounds and the
            // obligations are U256 token amounts (D1), so the requested and available totals are
            // BigInt sums instead of u128 sums.
            // let requested: u128 = problem
            //     .lower
            //     .iter()
            //     .zip(&selected_sources)
            //     .filter(|(_, selected)| **selected)
            //     .map(|(value, _)| u128::from(*value))
            //     .sum();
            // let available: u128 = problem
            let requested: BigInt = problem
                .lower
                .iter()
                .zip(&selected_sources)
                .filter(|(_, selected)| **selected)
                .map(|(value, _)| exact(*value))
                .sum();
            let available: BigInt = problem
                .obligations
                .iter()
                .enumerate()
                .filter(|(j, _)| {
                    selected_sources
                        .iter()
                        .enumerate()
                        .any(|(i, selected)| *selected && problem.eligible[i][*j])
                })
                // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the obligations are
                // BigInt terms of the available total.
                // .map(|(_, value)| u128::from(*value))
                // .sum();
                //             assert!(requested > available);
                .map(|(_, value)| exact(*value))
                .sum();
            assert!(requested > available);
            false
        }
    }
}

fn oracle(problem: FundingBoxProblem<'_>, draws: &mut [u64], remaining: &mut [u64]) -> bool {
    let Some(j) = remaining.iter().position(|x| *x > 0) else {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the problem amounts are U256
        // token amounts (D1). The exhaustive oracle still enumerates units in u64, so it narrows
        // the small test bounds. It was: `return draws.iter().zip(problem.lower).all(|(x, lo)| x >=
        // lo);`
        return draws
            .iter()
            .zip(problem.lower)
            .all(|(x, lo)| *x >= small_amount(*lo));
    };
    remaining[j] -= 1;
    for i in 0..draws.len() {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the problem amounts are U256
        // token amounts (D1). The exhaustive oracle still enumerates units in u64, so it narrows
        // the small test bounds. It was: `if problem.eligible[i][j] && draws[i] < problem.upper[i]
        // {`
        if problem.eligible[i][j] && draws[i] < small_amount(problem.upper[i]) {
            draws[i] += 1;
            let result = oracle(problem, draws, remaining);
            draws[i] -= 1;
            if result {
                remaining[j] += 1;
                return true;
            }
        }
    }
    remaining[j] += 1;
    false
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the amounts are U256 token amounts (D1),
// so the literal amounts widen: the bounds [1, 1, 0] and [1, 1, 1], the obligations [1, 1], the
// assignments [[0, 0], [1, 0], [0, 1]] and [[1, 0], [0, 1], [0, 0]], and the debits [1, 1, 0].
#[test]
fn exact_lower_bounds_require_alternating_reassignment_through_a_full_source() {
    let problem = FundingBoxProblem {
        lower: &amounts(&[1, 1, 0]),
        upper: &amounts(&[1, 1, 1]),
        obligations: &amounts(&[1, 1]),
        eligible: &[vec![true, false], vec![true, true], vec![false, true]],
    };
    let initial = amount_rows(&[vec![0, 0], vec![1, 0], vec![0, 1]]);
    let totals = problem
        .verify_assignment(&initial, limits(problem))
        .unwrap();
    let result = rebalance(problem, initial, totals, limits(problem)).unwrap();
    let FundingBoxFeasibility::Feasible { assignment, totals } = result else {
        panic!("the two-edge alternating path must satisfy both lower bounds");
    };
    assert_eq!(
        assignment,
        amount_rows(&[vec![1, 0], vec![0, 1], vec![0, 0]])
    );
    assert_eq!(totals.source_debits(), amounts(&[1, 1, 0]));
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the amounts are U256 token amounts (D1),
// so the literal amounts widen: the bounds [2, 0], [2, 2] and [1, 0], and the obligations [1, 1].
#[test]
fn unrelated_obligations_cannot_satisfy_a_source_lower_bound() {
    let problem = FundingBoxProblem {
        lower: &amounts(&[2, 0]),
        upper: &amounts(&[2, 2]),
        obligations: &amounts(&[1, 1]),
        eligible: &[vec![true, false], vec![false, true]],
    };
    assert_eq!(
        solve_box_funding_feasibility(problem, limits(problem)),
        Ok(FundingBoxFeasibility::LowerDeficit {
            selected_sources: vec![true, false]
        })
    );
    assert!(!check_lower_funding_cut(problem, &[true, true], limits(problem)).unwrap());
    let sufficient = FundingBoxProblem {
        lower: &amounts(&[1, 0]),
        ..problem
    };
    assert!(!check_lower_funding_cut(sufficient, &[true, false], limits(problem)).unwrap());
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the bounds and the obligations are U256
// token amounts (D1); the enumerated u64 values widen, and the unit oracle keeps them in u64.
#[test]
fn exhaustive_two_source_boxes_match_independent_unit_oracle() {
    let mut cases = 0;
    for mask in 0..16 {
        let edges = [vec![mask & 1 != 0, mask & 2 != 0], vec![
            mask & 4 != 0,
            mask & 8 != 0,
        ]];
        for u0 in 0..=2 {
            for u1 in 0..=2 {
                for l0 in 0..=u0 {
                    for l1 in 0..=u1 {
                        for q0 in 0..=2 {
                            for q1 in 0..=2 {
                                let problem = FundingBoxProblem {
                                    lower: &amounts(&[l0, l1]),
                                    upper: &amounts(&[u0, u1]),
                                    obligations: &amounts(&[q0, q1]),
                                    eligible: &edges,
                                };
                                let expected = oracle(problem, &mut [0, 0], &mut [q0, q1]);
                                let result =
                                    solve_box_funding_feasibility(problem, limits(problem))
                                        .unwrap();
                                assert_eq!(
                                    validate_result(problem, result),
                                    expected,
                                    "{problem:?}"
                                );
                                cases += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    assert_eq!(cases, 5184);
}

#[test]
fn full_width_amounts_do_not_expand_to_per_token_work() {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the amounts are U256 token amounts
    // (D1). The case also runs at half of the new full width, the U256 maximum. The loop variable
    // `amount` shadows the `amount` helper, so the list uses `U256::from_u64`.
    // for amount in [1, 1_000_000, u64::MAX / 2] {
    //     let problem = FundingBoxProblem {
    //         lower: &[amount, amount, 0],
    //         upper: &[amount; 3],
    //         obligations: &[amount; 2],
    //         eligible: &[vec![true, false], vec![true, true], vec![false, true]],
    //     };
    //     let initial = vec![vec![0, 0], vec![amount, 0], vec![0, amount]];
    let half = U256::MAX
        .div_rem_u64(NonZeroU64::new(2).expect("two is nonzero"))
        .0;
    for amount in [
        U256::from_u64(1),
        U256::from_u64(1_000_000),
        U256::from_u64(u64::MAX / 2),
        half,
    ] {
        let problem = FundingBoxProblem {
            lower: &[amount, amount, U256::ZERO],
            upper: &[amount; 3],
            obligations: &[amount; 2],
            eligible: &[vec![true, false], vec![true, true], vec![false, true]],
        };
        let initial = vec![
            vec![U256::ZERO, U256::ZERO],
            vec![amount, U256::ZERO],
            vec![U256::ZERO, amount],
        ];
        let totals = problem
            .verify_assignment(&initial, limits(problem))
            .unwrap();
        let result = rebalance(problem, initial, totals, limits(problem)).unwrap();
        assert!(validate_result(problem, result));
    }
}

#[test]
fn wide_lower_sums_empty_demands_and_arbitrary_cohorts_are_supported() {
    for count in [1, 2, 3, 64, 65, 129] {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the bounds and the obligation
        // are U256 token amounts at the new full width, the U256 maximum (D1); the lower bound is
        // the maximum divided by the cohort size.
        // let upper = vec![u64::MAX; count];
        // let lower = vec![u64::MAX / count as u64; count];
        // let eligible = vec![vec![true]; count];
        // let problem = FundingBoxProblem {
        //     lower: &lower,
        //     upper: &upper,
        //     obligations: &[u64::MAX],
        let upper = vec![U256::MAX; count];
        let divisor =
            NonZeroU64::new(u64::try_from(count).expect("a small cohort")).expect("a cohort");
        let lower = vec![U256::MAX.div_rem_u64(divisor).0; count];
        let eligible = vec![vec![true]; count];
        let problem = FundingBoxProblem {
            lower: &lower,
            upper: &upper,
            obligations: &[U256::MAX],
            eligible: &eligible,
        };
        let result = solve_box_funding_feasibility(problem, limits(problem)).unwrap();
        assert!(validate_result(problem, result));
        let impossible = FundingBoxProblem {
            lower: &upper,
            ..problem
        };
        let result = solve_box_funding_feasibility(impossible, limits(impossible)).unwrap();
        assert_eq!(validate_result(impossible, result), count == 1);
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the lower bounds are U256 token
        // amounts (D1). It was: `let zeros = vec![0; count];`
        let zeros = vec![U256::ZERO; count];
        let empty_edges = vec![vec![]; count];
        let empty = FundingBoxProblem {
            lower: &zeros,
            upper: &upper,
            obligations: &[],
            eligible: &empty_edges,
        };
        let result = solve_box_funding_feasibility(empty, limits(empty)).unwrap();
        assert!(validate_result(empty, result));
        let impossible = FundingBoxProblem {
            lower: &upper,
            ..empty
        };
        let result = solve_box_funding_feasibility(impossible, limits(impossible)).unwrap();
        assert!(!validate_result(impossible, result));
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the amounts are U256 token amounts (D1),
// so the literal amounts widen: the bounds [0], [1] and [2], and the obligations [1]. The overflow
// case moves to the U256 maximum: the obligations [2^64 - 1, 1] now sum to an ordinary value, and
// [U256::MAX, 1] overflow.
#[test]
fn malformed_bounds_and_amount_overflow_are_input_errors() {
    let problem = FundingBoxProblem {
        lower: &[U256::ZERO],
        upper: &[U256::ONE],
        obligations: &[U256::ONE],
        eligible: &[vec![true]],
    };
    assert_eq!(
        solve_box_funding_feasibility(
            FundingBoxProblem {
                lower: &[amount(2)],
                ..problem
            },
            limits(problem)
        ),
        Err(FundingSearchError::InvalidSourceBounds)
    );
    assert_eq!(
        solve_box_funding_feasibility(
            FundingBoxProblem {
                lower: &[],
                ..problem
            },
            limits(problem)
        ),
        Err(FundingAssignmentError::InvalidDimensions.into())
    );
    assert_eq!(
        check_lower_funding_cut(problem, &[], limits(problem)),
        Err(FundingAssignmentError::InvalidDimensions.into())
    );
    let overflow = FundingBoxProblem {
        lower: &[U256::ZERO],
        upper: &[U256::MAX],
        obligations: &[U256::MAX, U256::ONE],
        eligible: &[vec![true; 2]],
    };
    assert_eq!(
        solve_box_funding_feasibility(overflow, limits(overflow)),
        Err(FundingAssignmentError::Overflow.into())
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn arbitrary_initial_assignments_match_every_lower_cut(
        count in 1_usize..9,
        width in 0_usize..5,
        cells in prop::collection::vec(0_u64..4, 32),
        allowed in prop::collection::vec(any::<bool>(), 32),
        extra in prop::collection::vec(0_u64..4, 8),
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the lower bounds are drawn over
        // the full U256 range (D1) and reduced modulo upper + 1 in BigInt.
        // raw_lower in prop::collection::vec(any::<u64>(), 8),
        raw_lower in prop::collection::vec(token_amount(), 8),
    ) {
        let eligible: Vec<Vec<_>> = (0..count).map(|i| (0..width).map(|j| allowed[i * 4 + j]).collect()).collect();
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the cells, the bounds and the
        // demands are U256 token amounts (D1). `row + extra` and `lower % (upper + 1)` compute in
        // BigInt, and `amount_total` sums each demand column.
        // let initial: Vec<Vec<_>> = (0..count).map(|i| (0..width).map(|j| if eligible[i][j] { cells[i * 4 + j] } else { 0 }).collect()).collect();
        // let rows = row_sums(&initial);
        // let upper: Vec<_> = rows.iter().zip(extra).map(|(row, extra)| row + extra).collect();
        // let lower: Vec<_> = upper.iter().zip(raw_lower).map(|(upper, lower)| lower % (upper + 1)).collect();
        // let demand: Vec<u64> = (0..width).map(|j| initial.iter().map(|row| row[j]).sum()).collect();
        let initial: Vec<Vec<_>> = (0..count).map(|i| (0..width).map(|j| if eligible[i][j] { amount(cells[i * 4 + j]) } else { U256::ZERO }).collect()).collect();
        let rows = row_sums(&initial);
        let upper: Vec<_> = rows.iter().zip(extra).map(|(row, extra)| from_exact(&(exact(*row) + extra))).collect();
        let lower: Vec<_> = upper.iter().zip(raw_lower).map(|(upper, lower)| from_exact(&(exact(lower) % (exact(*upper) + 1_u32)))).collect();
        let demand: Vec<U256> = (0..width).map(|j| amount_total(&initial.iter().map(|row| row[j]).collect::<Vec<_>>())).collect();
        let problem = FundingBoxProblem { lower: &lower, upper: &upper, obligations: &demand, eligible: &eligible };
        let totals = problem.verify_assignment(&initial, limits(problem)).unwrap();
        let result = rebalance(problem, initial, totals, limits(problem)).unwrap();
        let actual = validate_result(problem, result);
        let mut every_cut = true;
        for mask in 0..(1_usize << count) {
            let selected: Vec<_> = (0..count).map(|i| mask & (1 << i) != 0).collect();
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the requested and supplied
            // totals are BigInt sums of U256 token amounts (D1).
            // let requested: u64 = lower.iter().zip(&selected).filter(|(_, chosen)| **chosen).map(|(value, _)| *value).sum();
            // let supplied: u64 = demand.iter().enumerate().filter(|(j, _)| (0..count).any(|i| selected[i] && eligible[i][*j])).map(|(_, value)| *value).sum();
            let requested: BigInt = lower.iter().zip(&selected).filter(|(_, chosen)| **chosen).map(|(value, _)| exact(*value)).sum();
            let supplied: BigInt = demand.iter().enumerate().filter(|(j, _)| (0..count).any(|i| selected[i] && eligible[i][*j])).map(|(_, value)| exact(*value)).sum();
            let failed = requested > supplied;
            prop_assert_eq!(check_lower_funding_cut(problem, &selected, limits(problem)).unwrap(), failed);
            every_cut &= !failed;
        }
        prop_assert_eq!(actual, every_cut);
    }

    #[test]
    fn generated_boxes_agree_with_the_complete_oracle_and_permutations(
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the bounds and the demands are
        // U256 token amounts (D1); the small generated values widen, and the unit oracle narrows
        // them back.
        // upper in prop::collection::vec(0_u64..4, 1..6),
        // demand in prop::collection::vec(0_u64..3, 0..4),
        // raw_lower in prop::collection::vec(0_u64..4, 5),
        upper in prop::collection::vec((0_u64..4).prop_map(U256::from_u64), 1..6),
        demand in prop::collection::vec((0_u64..3).prop_map(U256::from_u64), 0..4),
        raw_lower in prop::collection::vec((0_u64..4).prop_map(U256::from_u64), 5),
        bits in prop::collection::vec(any::<bool>(), 15),
    ) {
        let lower: Vec<_> = upper.iter().zip(raw_lower).map(|(hi, lo)| lo.min(*hi)).collect();
        let eligible: Vec<Vec<_>> = (0..upper.len()).map(|i| (0..demand.len()).map(|j| bits[i * 3 + j]).collect()).collect();
        let problem = FundingBoxProblem { lower: &lower, upper: &upper, obligations: &demand, eligible: &eligible };
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the unit oracle enumerates the
        // small demands in u64. It was: `let expected = oracle(problem, &mut vec![0; upper.len()],
        // &mut demand.clone());`
        let expected = oracle(problem, &mut vec![0; upper.len()], &mut demand.iter().copied().map(small_amount).collect::<Vec<_>>());
        let result = solve_box_funding_feasibility(problem, limits(problem)).unwrap();
        prop_assert_eq!(validate_result(problem, result), expected);
        let reversed_upper: Vec<_> = upper.iter().rev().copied().collect();
        let reversed_lower: Vec<_> = lower.iter().rev().copied().collect();
        let reversed_demand: Vec<_> = demand.iter().rev().copied().collect();
        let reversed_edges: Vec<Vec<_>> = eligible.iter().rev().map(|row| row.iter().rev().copied().collect()).collect();
        let reversed = FundingBoxProblem { lower: &reversed_lower, upper: &reversed_upper, obligations: &reversed_demand, eligible: &reversed_edges };
        let result = solve_box_funding_feasibility(reversed, limits(reversed)).unwrap();
        prop_assert_eq!(validate_result(reversed, result), expected);
    }
    // Added by the dev merge of 2026-11-18 (DR-138 item 22): the lower-cut check over full-range
    // U256 token amounts agrees with the BigInt decision `requested > available` (design section
    // 6.5). A requested total above the U256 maximum fails the cut without an Overflow refusal.
    #[test]
    fn lower_cuts_match_the_exact_requested_and_available_totals(
        count in 1_usize..5,
        width in 0_usize..4,
        bounds in prop::collection::vec((token_amount(), token_amount()), 4),
        obligations in bounded_amounts(3),
        allowed in prop::collection::vec(any::<bool>(), 12),
        mask in any::<u8>(),
    ) {
        let eligible: Vec<Vec<_>> = (0..count).map(|i| (0..width).map(|j| allowed[i * 3 + j]).collect()).collect();
        let (lower, upper): (Vec<_>, Vec<_>) = bounds[..count].iter().map(|(a, b)| ((*a).min(*b), (*a).max(*b))).unzip();
        let demand = &obligations[..width];
        let problem = FundingBoxProblem { lower: &lower, upper: &upper, obligations: demand, eligible: &eligible };
        let selected: Vec<_> = (0..count).map(|i| mask & (1 << i) != 0).collect();
        let requested: BigInt = lower.iter().zip(&selected).filter(|(_, chosen)| **chosen).map(|(value, _)| exact(*value)).sum();
        let available: BigInt = demand.iter().enumerate().filter(|(j, _)| (0..count).any(|i| selected[i] && eligible[i][*j])).map(|(_, value)| exact(*value)).sum();
        prop_assert_eq!(check_lower_funding_cut(problem, &selected, limits(problem)), Ok(requested > available));
    }
}
