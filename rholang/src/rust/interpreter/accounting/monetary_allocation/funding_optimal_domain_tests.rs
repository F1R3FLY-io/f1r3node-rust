// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the U256 total divides by a NonZeroU64
// cohort size (D1). It was: `use std::num::NonZeroUsize;`
use std::num::{NonZeroU64, NonZeroUsize};

use proptest::prelude::*;

use super::*;
use crate::rust::interpreter::accounting::monetary_allocation::{
    certify_funding_minimax, check_funding_cyclic_tie_certificate, select_funding_cyclic_tie,
    FundingPrefixExclusion,
};
// Added by the dev merge of 2026-11-18 (DR-138 item 22): the token-amount test helpers.
use crate::rust::interpreter::accounting::test_support::{
    amount, amount_rows, amount_total, amounts, small_amount,
};

fn limits(problem: FundingMinimaxProblem<'_>) -> FundingSearchLimits {
    FundingSearchLimits {
        source_cap: NonZeroUsize::new(problem.capacities.len().max(1)).unwrap(),
        obligation_cap: NonZeroUsize::new(problem.obligations.len().max(1)).unwrap(),
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the reference cells are U256 token
// amounts (D1). It was: `fn domain(problem: FundingMinimaxProblem<'_>, reference: &[Vec<u64>]) ->
// FundingOptimalDomain {`
fn domain(problem: FundingMinimaxProblem<'_>, reference: &[Vec<U256>]) -> FundingOptimalDomain {
    let certificate = certify_funding_minimax(problem, reference, limits(problem))
        .unwrap()
        .unwrap();
    derive_funding_optimal_domain(problem, reference, certificate.cuts(), limits(problem)).unwrap()
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the cells and the contributions are U256
// token amounts (D1), so the row sums are checked U256 sums.
// fn contributions(matrix: &[Vec<u64>]) -> Vec<u64> {
//     matrix.iter().map(|row| row.iter().sum()).collect()
// }
fn contributions(matrix: &[Vec<U256>]) -> Vec<U256> {
    matrix.iter().map(|row| amount_total(row)).collect()
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the contributions are U256 token amounts
// (D1). It was: `fn rank(matrix: &[Vec<u64>]) -> Vec<u64> {`
fn rank(matrix: &[Vec<U256>]) -> Vec<U256> {
    let mut result = contributions(matrix);
    result.sort_unstable_by(|a, b| b.cmp(a));
    result
}

fn enumerate(
    problem: FundingMinimaxProblem<'_>,
    position: usize,
    matrix: &mut [Vec<u64>],
    row_left: &mut [u64],
    column_left: &mut [u64],
    results: &mut Vec<Vec<Vec<u64>>>,
) {
    let width = column_left.len();
    if position == row_left.len() * width {
        if column_left.iter().all(|x| *x == 0) {
            results.push(matrix.to_vec());
        }
        return;
    }
    let i = position / width;
    let j = position % width;
    let maximum = if problem.eligible[i][j] {
        row_left[i].min(column_left[j])
    } else {
        0
    };
    for value in 0..=maximum {
        matrix[i][j] = value;
        row_left[i] -= value;
        column_left[j] -= value;
        enumerate(
            problem,
            position + 1,
            matrix,
            row_left,
            column_left,
            results,
        );
        row_left[i] += value;
        column_left[j] += value;
    }
    matrix[i][j] = 0;
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the obligations and the
// cells are U256 token amounts (D1). The complete enumeration still counts units in u64, so it
// narrows the small test amounts on entry and widens the assignments on exit; the order of the
// widened assignments is the same.
// fn oracle(problem: FundingMinimaxProblem<'_>) -> Vec<Vec<Vec<u64>>> {
//     let mut result = Vec::new();
//     enumerate(
//         problem,
//         0,
//         &mut vec![vec![0; problem.obligations.len()]; problem.capacities.len()],
//         &mut problem.capacities.to_vec(),
//         &mut problem.obligations.to_vec(),
//         &mut result,
//     );
//     result
// }
fn oracle(problem: FundingMinimaxProblem<'_>) -> Vec<Vec<Vec<U256>>> {
    let mut result = Vec::new();
    enumerate(
        problem,
        0,
        &mut vec![vec![0; problem.obligations.len()]; problem.capacities.len()],
        &mut problem
            .capacities
            .iter()
            .copied()
            .map(small_amount)
            .collect::<Vec<_>>(),
        &mut problem
            .obligations
            .iter()
            .copied()
            .map(small_amount)
            .collect::<Vec<_>>(),
        &mut result,
    );
    result.iter().map(|matrix| amount_rows(matrix)).collect()
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the contributions are U256 token amounts
// (D1). It was: `fn cyclic_key(matrix: &[Vec<u64>], cursor: usize) -> Vec<u64> {`
fn cyclic_key(matrix: &[Vec<U256>], cursor: usize) -> Vec<U256> {
    let draws = contributions(matrix);
    draws[cursor..]
        .iter()
        .chain(&draws[..cursor])
        .copied()
        .collect()
}

fn assert_exact_domain_and_ties(problem: FundingMinimaxProblem<'_>) {
    let assignments = oracle(problem);
    let Some(best) = assignments.iter().map(|matrix| rank(matrix)).min() else {
        return;
    };
    let optima: Vec<_> = assignments
        .iter()
        .filter(|matrix| rank(matrix) == best)
        .collect();
    for reference in [optima[0], *optima.last().unwrap()] {
        let captured = domain(problem, reference);
        for matrix in &assignments {
            assert_eq!(
                captured.check_assignment(matrix, limits(problem)).is_ok(),
                rank(matrix) == best,
                "problem={problem:?} reference={reference:?} matrix={matrix:?} domain={captured:?}"
            );
        }
        for cursor in 0..problem.capacities.len() {
            let selected = select_funding_cyclic_tie(&captured, cursor, limits(problem)).unwrap();
            let expected = optima
                .iter()
                .map(|matrix| cyclic_key(matrix, cursor))
                .max()
                .unwrap();
            assert_eq!(
                cyclic_key(&selected.assignment, cursor),
                expected,
                "problem={problem:?} cursor={cursor}"
            );
            for matrix in &optima {
                let accepted = check_funding_cyclic_tie_certificate(
                    &captured,
                    matrix,
                    cursor,
                    selected.certificate.exclusions(),
                    limits(problem),
                )
                .unwrap();
                if accepted {
                    assert_eq!(cyclic_key(matrix, cursor), expected);
                }
            }
        }
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities [6, 6], the obligation
// [6], the bounds [3, 3] and the cells are U256 token amounts (D1), so the literal amounts widen.
#[test]
fn paired_breakpoints_exclude_a_worse_rank_with_equal_predecessor_excess() {
    let problem = FundingMinimaxProblem {
        capacities: &amounts(&[6, 6]),
        obligations: &[amount(6)],
        eligible: &[vec![true], vec![true]],
    };
    let reference = amount_rows(&[vec![3], vec![3]]);
    let captured = domain(problem, &reference);
    assert_eq!(captured.problem().upper, amounts(&[3, 3]));
    assert!(problem
        .check_assignment(&amount_rows(&[vec![4], vec![2]]), limits(problem))
        .is_ok());
    assert!(captured
        .check_assignment(&amount_rows(&[vec![4], vec![2]]), limits(problem))
        .is_err());
    assert!(captured
        .check_assignment(&reference, limits(problem))
        .is_ok());
    assert_exact_domain_and_ties(problem);
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities [10, 10, 10], the
// obligations [7, 2], the thresholds 1 to 4 and the cells are U256 token amounts (D1), so the
// literal amounts widen.
#[test]
fn tight_cut_removes_cross_obligation_draws_not_excluded_by_source_bounds() {
    let problem = FundingMinimaxProblem {
        capacities: &amounts(&[10, 10, 10]),
        obligations: &amounts(&[7, 2]),
        eligible: &[vec![true, true], vec![true, false], vec![false, true]],
    };
    let reference = amount_rows(&[vec![4, 0], vec![3, 0], vec![0, 2]]);
    let cuts = [
        FundingExcessCut {
            threshold: U256::ONE,
            selected_obligations: vec![true, true],
        },
        FundingExcessCut {
            threshold: amount(2),
            selected_obligations: vec![true, false],
        },
        FundingExcessCut {
            threshold: amount(3),
            selected_obligations: vec![true, false],
        },
        FundingExcessCut {
            threshold: amount(4),
            selected_obligations: vec![false, false],
        },
    ];
    let captured =
        derive_funding_optimal_domain(problem, &reference, &cuts, limits(problem)).unwrap();
    assert!(!captured.problem().eligible[0][1]);
    let wrong = amount_rows(&[vec![3, 1], vec![4, 0], vec![0, 1]]);
    let draws = contributions(&wrong);
    assert!(draws
        .iter()
        .zip(captured.problem().lower)
        .all(|(x, low)| x >= low));
    assert!(draws
        .iter()
        .zip(captured.problem().upper)
        .all(|(x, high)| x <= high));
    assert!(captured.check_assignment(&wrong, limits(problem)).is_err());
    let generated = domain(problem, &reference);
    for matrix in oracle(problem) {
        assert_eq!(
            captured.check_assignment(&matrix, limits(problem)).is_ok(),
            generated.check_assignment(&matrix, limits(problem)).is_ok()
        );
    }
    assert_exact_domain_and_ties(problem);
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities [10, 10], the obligation
// [3], the threshold 2 and the cells are U256 token amounts (D1), so the literal amounts widen.
#[test]
fn zero_excess_requires_a_tight_cut_not_truncated_oversupply() {
    let problem = FundingMinimaxProblem {
        capacities: &amounts(&[10, 10]),
        obligations: &[amount(3)],
        eligible: &[vec![true], vec![true]],
    };
    let reference = amount_rows(&[vec![2], vec![1]]);
    let certificate = certify_funding_minimax(problem, &reference, limits(problem))
        .unwrap()
        .unwrap();
    let mut cuts = certificate.cuts().to_vec();
    let last = cuts.last_mut().unwrap();
    assert_eq!(last.threshold, amount(2));
    assert_eq!(last.selected_obligations, vec![false]);
    last.selected_obligations.fill(true);
    assert!(
        !check_funding_minimax_certificate(problem, &reference, &cuts, limits(problem)).unwrap()
    );
    assert_eq!(
        derive_funding_optimal_domain(problem, &reference, &cuts, limits(problem)),
        Err(FundingSearchError::InvalidResult)
    );
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities [10, 10], the obligation
// [3], the debits and the cells are U256 token amounts (D1), so the literal amounts widen.
#[test]
fn cyclic_certificate_cannot_freeze_future_wallets_to_fake_a_maximum() {
    let problem = FundingMinimaxProblem {
        capacities: &amounts(&[10, 10]),
        obligations: &[amount(3)],
        eligible: &[vec![true], vec![true]],
    };
    let captured = domain(problem, &amount_rows(&[vec![2], vec![1]]));
    for (cursor, expected) in [(0, amounts(&[2, 1])), (1, amounts(&[1, 2]))] {
        let selected = select_funding_cyclic_tie(&captured, cursor, limits(problem)).unwrap();
        assert_eq!(selected.totals.source_debits(), expected);
    }
    let wrong = amount_rows(&[vec![1], vec![2]]);
    let forged = [
        FundingPrefixExclusion::LowerCut {
            selected_sources: vec![true, true],
        },
        FundingPrefixExclusion::Capacity,
    ];
    assert!(
        !check_funding_cyclic_tie_certificate(&captured, &wrong, 0, &forged, limits(problem))
            .unwrap()
    );
    assert!(!check_funding_cyclic_tie_certificate(
        &captured,
        &wrong,
        0,
        &[
            FundingPrefixExclusion::Capacity,
            FundingPrefixExclusion::Capacity
        ],
        limits(problem)
    )
    .unwrap());
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities [3, 3], the obligation
// [3] and the cells are U256 token amounts (D1), so the literal amounts widen.
#[test]
fn cyclic_certificates_reject_missing_entries_and_invalid_cursors() {
    let problem = FundingMinimaxProblem {
        capacities: &amounts(&[3, 3]),
        obligations: &[amount(3)],
        eligible: &[vec![true], vec![true]],
    };
    let captured = domain(problem, &amount_rows(&[vec![2], vec![1]]));
    let selected = select_funding_cyclic_tie(&captured, 0, limits(problem)).unwrap();
    let proof = selected.certificate.exclusions();
    for index in 0..proof.len() {
        let mut short = proof.to_vec();
        short.remove(index);
        assert!(!check_funding_cyclic_tie_certificate(
            &captured,
            &selected.assignment,
            0,
            &short,
            limits(problem)
        )
        .unwrap());
    }
    for cursor in [2, usize::MAX] {
        assert_eq!(
            select_funding_cyclic_tie(&captured, cursor, limits(problem)),
            Err(FundingSearchError::InvalidPriorityCursor)
        );
        assert_eq!(
            check_funding_cyclic_tie_certificate(
                &captured,
                &selected.assignment,
                cursor,
                proof,
                limits(problem)
            ),
            Err(FundingSearchError::InvalidPriorityCursor)
        );
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the obligations are
// U256 token amounts (D1); the enumerated u64 values widen.
#[test]
fn exhaustive_small_graphs_preserve_exactly_every_optimal_assignment_and_cyclic_maximum() {
    let mut cases = 0;
    for mask in 0..16 {
        let eligible = [vec![mask & 1 != 0, mask & 2 != 0], vec![
            mask & 4 != 0,
            mask & 8 != 0,
        ]];
        for c0 in 0..=2 {
            for c1 in 0..=2 {
                for q0 in 0..=2 {
                    for q1 in 0..=2 {
                        assert_exact_domain_and_ties(FundingMinimaxProblem {
                            capacities: &amounts(&[c0, c1]),
                            obligations: &amounts(&[q0, q1]),
                            eligible: &eligible,
                        });
                        cases += 1;
                    }
                }
            }
        }
    }
    assert_eq!(cases, 1296);
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities [4, 4, 4], the obligation
// [5] and the cells are U256 token amounts (D1), so the literal amounts widen.
#[test]
fn parallel_selectors_share_no_funding_state() {
    let problem = FundingMinimaxProblem {
        capacities: &amounts(&[4, 4, 4]),
        obligations: &[amount(5)],
        eligible: &[vec![true], vec![true], vec![true]],
    };
    let captured = domain(problem, &amount_rows(&[vec![2], vec![2], vec![1]]));
    let before = captured.clone();
    let expected: Vec<_> = (0..3)
        .map(|cursor| select_funding_cyclic_tie(&captured, cursor, limits(problem)).unwrap())
        .collect();
    let results = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..3)
            .map(|cursor| {
                let captured = &captured;
                scope.spawn(move || select_funding_cyclic_tie(captured, cursor, limits(problem)))
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect::<Vec<_>>()
    });
    for (actual, expected) in results.into_iter().zip(&expected) {
        assert_eq!(&actual.expect("a concurrent selection succeeds"), expected);
    }
    assert_eq!(captured, before);
}

#[test]
fn arbitrary_cohorts_and_maximum_total_keep_cyclic_residual_order() {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the totals and the
    // debits are U256 token amounts (D1). The cohort share uses `div_rem_u64` instead of `/` and
    // `%`, and the cohorts run at the old maximum, 2^64 - 1, and at the U256 maximum (design
    // section 6.2, lines 373-401).
    // for count in [1, 2, 3, 64, 65, 129] {
    //     for total in [0, 1, u64::MAX] {
    //         let capacity = vec![u64::MAX; count];
    //         let eligible = vec![vec![true]; count];
    //         let problem = FundingMinimaxProblem {
    //             capacities: &capacity,
    //             obligations: &[total],
    //             eligible: &eligible,
    //         };
    //         let base = total / count as u64;
    //         let residual = (total % count as u64) as usize;
    //         let reference: Vec<_> = (0..count)
    //             .map(|i| vec![base + u64::from(i < residual)])
    //             .collect();
    //         let captured = domain(problem, &reference);
    //         for cursor in [0, count / 2, count - 1] {
    //             let selected =
    //                 select_funding_cyclic_tie(&captured, cursor, limits(problem)).unwrap();
    //             let expected: Vec<_> = (0..count)
    //                 .map(|i| base + u64::from((i + count - cursor) % count < residual))
    //                 .collect();
    //             assert_eq!(selected.totals.source_debits(), expected);
    //             assert_eq!(selected.totals.total(), total);
    //         }
    //     }
    // }
    for count in [1, 2, 3, 64, 65, 129] {
        let divisor = NonZeroU64::new(count as u64).expect("a cohort has a source");
        for top in [amount(u64::MAX), U256::MAX] {
            for total in [U256::ZERO, U256::ONE, top] {
                let capacity = vec![top; count];
                let eligible = vec![vec![true]; count];
                let problem = FundingMinimaxProblem {
                    capacities: &capacity,
                    obligations: &[total],
                    eligible: &eligible,
                };
                let (base, residual) = total.div_rem_u64(divisor);
                let residual = residual as usize;
                let share = |extra: bool| {
                    if extra {
                        base.checked_add(U256::ONE)
                            .expect("a share with a residual unit is below the maximum")
                    } else {
                        base
                    }
                };
                let reference: Vec<_> = (0..count).map(|i| vec![share(i < residual)]).collect();
                let captured = domain(problem, &reference);
                for cursor in [0, count / 2, count - 1] {
                    let selected =
                        select_funding_cyclic_tie(&captured, cursor, limits(problem)).unwrap();
                    let expected: Vec<_> = (0..count)
                        .map(|i| share((i + count - cursor) % count < residual))
                        .collect();
                    assert_eq!(selected.totals.source_debits(), expected);
                    assert_eq!(selected.totals.total(), total);
                }
            }
        }
    }
}

#[test]
fn zero_total_search_work_does_not_grow_with_unused_capacity() {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the obligation and
    // the debits are U256 token amounts (D1). The unused capacity runs at 1, at the old maximum,
    // 2^64 - 1, and at the U256 maximum (design section 6.2, lines 403-420).
    // for count in [1, 3, 65] {
    //     for ceiling in [1, u64::MAX] {
    //         let capacity = vec![ceiling; count];
    //         let eligible = vec![vec![true]; count];
    //         let problem = FundingMinimaxProblem {
    //             capacities: &capacity,
    //             obligations: &[0],
    //             eligible: &eligible,
    //         };
    //         let captured = domain(problem, &vec![vec![0]; count]);
    //         let selected =
    //             select_funding_cyclic_tie(&captured, count - 1, limits(problem)).unwrap();
    //         assert_eq!(selected.totals.source_debits(), vec![0; count]);
    //     }
    // }
    for count in [1, 3, 65] {
        for ceiling in [U256::ONE, amount(u64::MAX), U256::MAX] {
            let capacity = vec![ceiling; count];
            let eligible = vec![vec![true]; count];
            let problem = FundingMinimaxProblem {
                capacities: &capacity,
                obligations: &[U256::ZERO],
                eligible: &eligible,
            };
            let captured = domain(problem, &vec![vec![U256::ZERO]; count]);
            let selected =
                select_funding_cyclic_tie(&captured, count - 1, limits(problem)).unwrap();
            assert_eq!(selected.totals.source_debits(), vec![U256::ZERO; count]);
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn generated_domains_and_all_cursors_match_complete_assignment_oracle(
        capacity in prop::collection::vec(0_u64..4, 1..5),
        demand in prop::collection::vec(0_u64..3, 0..3),
        bits in prop::collection::vec(any::<bool>(), 8),
    ) {
        let eligible: Vec<Vec<_>> = (0..capacity.len()).map(|i| (0..demand.len()).map(|j| bits[i * 2 + j]).collect()).collect();
        // Added by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the obligations
        // are U256 token amounts (D1); the small generated values widen.
        let capacity: Vec<U256> = capacity.iter().copied().map(amount).collect();
        let demand: Vec<U256> = demand.iter().copied().map(amount).collect();
        assert_exact_domain_and_ties(FundingMinimaxProblem { capacities: &capacity, obligations: &demand, eligible: &eligible });
        let reversed_capacity: Vec<_> = capacity.iter().rev().copied().collect();
        let reversed_demand: Vec<_> = demand.iter().rev().copied().collect();
        let reversed_eligible: Vec<Vec<_>> = eligible.iter().rev().map(|row| row.iter().rev().copied().collect()).collect();
        assert_exact_domain_and_ties(FundingMinimaxProblem {
            capacities: &reversed_capacity, obligations: &reversed_demand, eligible: &reversed_eligible,
        });
    }
}
