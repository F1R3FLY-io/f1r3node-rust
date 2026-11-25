// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the level-iteration recorder and the U256
// divisor. The std::num import was: `use std::num::NonZeroUsize;`
use std::cell::RefCell;
use std::num::{NonZeroU64, NonZeroUsize};

use proptest::prelude::*;

use super::*;
use crate::rust::interpreter::accounting::monetary_allocation::{
    check_funding_deficit, check_funding_minimax_certificate, FundingBurdenRank, FundingExcessCut,
};
// Added by the dev merge of 2026-11-18 (DR-138 item 22): the token-amount test helpers.
use crate::rust::interpreter::accounting::test_support::{
    amount, amount_rows, amounts, exact, exact_sum, small_amount, token_amount,
};

fn limits(problem: FundingMinimaxProblem<'_>) -> FundingSearchLimits {
    FundingSearchLimits {
        source_cap: NonZeroUsize::new(problem.capacities.len().max(1)).unwrap(),
        obligation_cap: NonZeroUsize::new(problem.obligations.len().max(1)).unwrap(),
    }
}

fn oracle(
    problem: FundingMinimaxProblem<'_>,
    remaining: &mut [u64],
    draws: &mut [u64],
    best: &mut Option<Vec<u64>>,
) {
    let Some(j) = remaining.iter().position(|value| *value > 0) else {
        let mut rank = draws.to_vec();
        rank.sort_unstable_by(|a, b| b.cmp(a));
        if best.as_ref().is_none_or(|prior| rank < *prior) {
            *best = Some(rank);
        }
        return;
    };
    remaining[j] -= 1;
    for i in 0..draws.len() {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the problem amounts are U256
        // token amounts (D1). The exhaustive oracle still enumerates units in u64, so it narrows
        // the small test amounts. It was: `if problem.eligible[i][j] && draws[i] <
        // problem.capacities[i] {`
        if problem.eligible[i][j] && draws[i] < small_amount(problem.capacities[i]) {
            draws[i] += 1;
            oracle(problem, remaining, draws, best);
            draws[i] -= 1;
        }
    }
    remaining[j] += 1;
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the problem amounts are U256 token
// amounts (D1). The exhaustive oracle still enumerates units in u64, so it narrows the small test
// amounts. The oracle's rank widens back to U256 amounts.
// fn expected(problem: FundingMinimaxProblem<'_>) -> Option<Vec<u64>> {
//     let mut best = None;
//     oracle(
//         problem,
//         &mut problem.obligations.to_vec(),
//         &mut vec![0; problem.capacities.len()],
//         &mut best,
//     );
//     best
// }
fn expected(problem: FundingMinimaxProblem<'_>) -> Option<Vec<U256>> {
    let mut best = None;
    oracle(
        problem,
        &mut problem
            .obligations
            .iter()
            .copied()
            .map(small_amount)
            .collect::<Vec<_>>(),
        &mut vec![0; problem.capacities.len()],
        &mut best,
    );
    best.map(|rank| amounts(&rank))
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the rank holds U256 token amounts (D1).
// It was: `fn actual(problem: FundingMinimaxProblem<'_>) -> Option<Vec<u64>> {`
fn actual(problem: FundingMinimaxProblem<'_>) -> Option<Vec<U256>> {
    match solve_fixed_funding_minimax_rank(problem, limits(problem)).unwrap() {
        FundingMinimaxRankResult::Optimal {
            assignment,
            totals,
            certificate,
        } => {
            assert_eq!(
                problem.check_assignment(&assignment, limits(problem)),
                Ok(totals.clone())
            );
            assert!(check_funding_minimax_certificate(
                problem,
                &assignment,
                certificate.cuts(),
                limits(problem)
            )
            .unwrap());
            Some(
                FundingBurdenRank::from_assignment(&totals)
                    .descending_contributions()
                    .to_vec(),
            )
        }
        FundingMinimaxRankResult::Infeasible {
            selected_obligations,
        } => {
            assert!(check_funding_deficit(
                problem.capacities,
                problem.obligations,
                problem.eligible,
                &selected_obligations,
                limits(problem).source_cap,
                limits(problem).obligation_cap
            )
            .unwrap());
            None
        }
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the amounts are U256 token amounts (D1),
// so the literal amounts widen: the capacities [5, 5, 5], the obligations [5, 5], the rank [5, 3,
// 2], the assignment [[5, 0], [0, 4], [0, 1]] and the thresholds 0, 3 and 4.
#[test]
fn lower_rank_levels_are_optimized_after_the_forced_maximum() {
    let problem = FundingMinimaxProblem {
        capacities: &amounts(&[5, 5, 5]),
        obligations: &amounts(&[5, 5]),
        eligible: &[vec![true, false], vec![false, true], vec![false, true]],
    };
    assert_eq!(actual(problem), Some(amounts(&[5, 3, 2])));
    let wrong = amount_rows(&[vec![5, 0], vec![0, 4], vec![0, 1]]);
    assert_eq!(
        certify_funding_minimax(problem, &wrong, limits(problem)),
        Ok(None)
    );
    let maximum_only = [
        FundingExcessCut {
            threshold: U256::ZERO,
            selected_obligations: vec![true, true],
        },
        FundingExcessCut {
            threshold: amount(3),
            selected_obligations: vec![true, false],
        },
        FundingExcessCut {
            threshold: amount(4),
            selected_obligations: vec![true, false],
        },
    ];
    assert!(
        !check_funding_minimax_certificate(problem, &wrong, &maximum_only, limits(problem))
            .unwrap()
    );
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the amounts are U256 token amounts (D1),
// so the literal amounts widen: the capacities [5, 5, 5], the obligations [5, 5] and the assignment
// [[5, 0], [0, 3], [0, 2]]. U256 has no `+=`, so the forged threshold is a checked increment.
#[test]
fn certificates_cannot_omit_or_reorder_levels_or_forge_capacity() {
    let problem = FundingMinimaxProblem {
        capacities: &amounts(&[5, 5, 5]),
        obligations: &amounts(&[5, 5]),
        eligible: &[vec![true, false], vec![false, true], vec![false, true]],
    };
    let assignment = amount_rows(&[vec![5, 0], vec![0, 3], vec![0, 2]]);
    let certificate = certify_funding_minimax(problem, &assignment, limits(problem))
        .unwrap()
        .unwrap();
    for index in 0..certificate.cuts().len() {
        let mut shortened = certificate.cuts().to_vec();
        shortened.remove(index);
        assert!(!check_funding_minimax_certificate(
            problem,
            &assignment,
            &shortened,
            limits(problem)
        )
        .unwrap());
        let mut altered = certificate.cuts().to_vec();
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the threshold is a U256 token
        // amount (D1), and U256 has no `+=`. It was: `altered[index].threshold += 1;`
        altered[index].threshold = altered[index]
            .threshold
            .checked_add(U256::ONE)
            .expect("a small threshold");
        assert!(!check_funding_minimax_certificate(
            problem,
            &assignment,
            &altered,
            limits(problem)
        )
        .unwrap());
        altered = certificate.cuts().to_vec();
        if altered[index]
            .selected_obligations
            .iter()
            .any(|selected| *selected)
        {
            altered[index].selected_obligations.fill(false);
            assert!(!check_funding_minimax_certificate(
                problem,
                &assignment,
                &altered,
                limits(problem)
            )
            .unwrap());
        }
    }
    let mut reversed = certificate.cuts().to_vec();
    reversed.reverse();
    assert!(
        !check_funding_minimax_certificate(problem, &assignment, &reversed, limits(problem))
            .unwrap()
    );
    let unrestricted = FundingMinimaxProblem {
        eligible: &[vec![true; 2], vec![true; 2], vec![true; 2]],
        ..problem
    };
    assert!(!check_funding_minimax_certificate(
        unrestricted,
        &assignment,
        certificate.cuts(),
        limits(unrestricted)
    )
    .unwrap());
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the obligations are
// U256 token amounts (D1); the enumerated u64 values widen.
#[test]
fn exhaustive_two_source_graphs_match_global_rank_oracle() {
    let mut cases = 0;
    for mask in 0..16 {
        let edges = [vec![mask & 1 != 0, mask & 2 != 0], vec![
            mask & 4 != 0,
            mask & 8 != 0,
        ]];
        for c0 in 0..=2 {
            for c1 in 0..=2 {
                for q0 in 0..=2 {
                    for q1 in 0..=2 {
                        let problem = FundingMinimaxProblem {
                            capacities: &amounts(&[c0, c1]),
                            obligations: &amounts(&[q0, q1]),
                            eligible: &edges,
                        };
                        assert_eq!(actual(problem), expected(problem), "{problem:?}");
                        cases += 1;
                    }
                }
            }
        }
    }
    assert_eq!(cases, 1296);
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the obligations are
// U256 token amounts (D1); the enumerated u64 values widen.
#[test]
fn exhaustive_three_source_graphs_match_global_rank_oracle() {
    let mut cases = 0;
    for mask in 0..64 {
        let edges: Vec<Vec<_>> = (0..3)
            .map(|i| (0..2).map(|j| mask & (1 << (i * 2 + j)) != 0).collect())
            .collect();
        for code in 0..27 {
            let capacity = amounts(&[code % 3, (code / 3) % 3, code / 9]);
            for q0 in 0..=2 {
                for q1 in 0..=2 {
                    let problem = FundingMinimaxProblem {
                        capacities: &capacity,
                        obligations: &amounts(&[q0, q1]),
                        eligible: &edges,
                    };
                    assert_eq!(actual(problem), expected(problem), "{problem:?}");
                    cases += 1;
                }
            }
        }
    }
    assert_eq!(cases, 15_552);
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the amounts are U256 token amounts (D1),
// so the literal amounts widen: the capacities [15; 6], the obligations [9, 5, 1] and the rank [5,
// 4, 3, 2, 1, 0].
#[test]
fn successive_tight_groups_preserve_three_distinct_rank_levels() {
    let problem = FundingMinimaxProblem {
        capacities: &[amount(15); 6],
        obligations: &amounts(&[9, 5, 1]),
        eligible: &[
            vec![true, false, false],
            vec![true, false, false],
            vec![false, true, false],
            vec![false, true, false],
            vec![false, false, true],
            vec![false, false, true],
        ],
    };
    assert_eq!(actual(problem), Some(amounts(&[5, 4, 3, 2, 1, 0])));
}

#[test]
fn full_width_amounts_and_large_cohorts_have_certified_rank() {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the amounts are U256 token amounts
    // (D1). The cases run at the old full width, 2^64 - 1, and at the new one, the U256 maximum.
    // The BigInt oracle sums the rank, the spread is a checked difference, and the halves use
    // `div_rem_u64`.
    // for count in [1, 2, 3, 64, 65, 129] {
    //     let capacity = vec![u64::MAX; count];
    //     let eligible = vec![vec![true]; count];
    //     let problem = FundingMinimaxProblem {
    //         capacities: &capacity,
    //         obligations: &[u64::MAX],
    //         eligible: &eligible,
    //     };
    //     let rank = actual(problem).unwrap();
    //     assert_eq!(
    //         rank.iter().map(|x| u128::from(*x)).sum::<u128>(),
    //         u128::from(u64::MAX)
    //     );
    //     assert!(rank[0] - rank[count - 1] <= 1);
    // }
    // let amount = u64::MAX / 2;
    // let problem = FundingMinimaxProblem {
    //     capacities: &[u64::MAX; 3],
    //     obligations: &[amount, u64::MAX - amount],
    //     eligible: &[vec![true, false], vec![false, true], vec![false, true]],
    // };
    // let rank = actual(problem).unwrap();
    // assert_eq!(rank, vec![
    //     amount,
    //     (u64::MAX - amount) / 2,
    //     (u64::MAX - amount) / 2
    // ]);
    let two = NonZeroU64::new(2).expect("two is nonzero");
    for top in [amount(u64::MAX), U256::MAX] {
        for count in [1, 2, 3, 64, 65, 129] {
            let capacity = vec![top; count];
            let eligible = vec![vec![true]; count];
            let problem = FundingMinimaxProblem {
                capacities: &capacity,
                obligations: &[top],
                eligible: &eligible,
            };
            let rank = actual(problem).unwrap();
            assert_eq!(exact_sum(&rank), exact(top));
            assert!(
                rank[0]
                    .checked_sub(rank[count - 1])
                    .expect("the rank descends")
                    <= U256::ONE
            );
        }
        let half = top.div_rem_u64(two).0;
        let rest = top.checked_sub(half).expect("half of the top fits");
        let problem = FundingMinimaxProblem {
            capacities: &[top; 3],
            obligations: &[half, rest],
            eligible: &[vec![true, false], vec![false, true], vec![false, true]],
        };
        let rank = actual(problem).unwrap();
        let share = rest.div_rem_u64(two).0;
        assert_eq!(rank, vec![half, share, share]);
    }
}

#[test]
fn zero_demand_has_no_positive_level_certificates() {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities are U256 token
    // amounts (D1), so the literal amounts widen, and the case also runs with the U256 maximum.
    // let problem = FundingMinimaxProblem {
    //     capacities: &[0, u64::MAX, 2],
    //     obligations: &[],
    //     eligible: &[vec![], vec![], vec![]],
    // };
    // let result = solve_fixed_funding_minimax_rank(problem, limits(problem)).unwrap();
    // let FundingMinimaxRankResult::Optimal {
    //     totals,
    //     certificate,
    //     ..
    // } = result
    // else {
    //     panic!("zero demand is feasible");
    // };
    // assert_eq!(totals.source_debits(), &[0, 0, 0]);
    // assert!(certificate.cuts().is_empty());
    for top in [amount(u64::MAX), U256::MAX] {
        let problem = FundingMinimaxProblem {
            capacities: &[U256::ZERO, top, amount(2)],
            obligations: &[],
            eligible: &[vec![], vec![], vec![]],
        };
        let result = solve_fixed_funding_minimax_rank(problem, limits(problem)).unwrap();
        let FundingMinimaxRankResult::Optimal {
            totals,
            certificate,
            ..
        } = result
        else {
            panic!("zero demand is feasible");
        };
        assert_eq!(totals.source_debits(), &[U256::ZERO; 3]);
        assert!(certificate.cuts().is_empty());
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn generated_restricted_ranks_and_permutations_match_full_oracle(
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the demands
        // are U256 token amounts (D1); the small generated values widen.
        // capacity in prop::collection::vec(0_u64..5, 1..6),
        // demand in prop::collection::vec(0_u64..3, 0..4),
        capacity in prop::collection::vec((0_u64..5).prop_map(U256::from_u64), 1..6),
        demand in prop::collection::vec((0_u64..3).prop_map(U256::from_u64), 0..4),
        bits in prop::collection::vec(any::<bool>(), 15),
    ) {
        let eligible: Vec<Vec<_>> = (0..capacity.len()).map(|i| (0..demand.len()).map(|j| bits[i * 3 + j]).collect()).collect();
        let problem = FundingMinimaxProblem { capacities: &capacity, obligations: &demand, eligible: &eligible };
        let oracle = expected(problem);
        prop_assert_eq!(actual(problem), oracle.clone());
        let reversed_capacity: Vec<_> = capacity.iter().rev().copied().collect();
        let reversed_demand: Vec<_> = demand.iter().rev().copied().collect();
        let reversed_edges: Vec<Vec<_>> = eligible.iter().rev().map(|row| row.iter().rev().copied().collect()).collect();
        let reversed = FundingMinimaxProblem { capacities: &reversed_capacity, obligations: &reversed_demand, eligible: &reversed_edges };
        prop_assert_eq!(actual(reversed), oracle);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn wide_generated_feasible_domains_return_independently_certified_ranks(
        count in 1_usize..10,
        width in 1_usize..7,
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the amounts are full-range U256
        // token amounts (D1), and the remainder starts at the U256 maximum. `>> 6` is a division by
        // 64, the sums are checked, and the spare capacity clamps at the U256 maximum, as the old
        // `saturating_add` clamped at the u64 maximum. The clamp is local to this generator; the
        // solver has no saturating arithmetic (D9).
        // values in prop::collection::vec(any::<u64>(), 54),
        // additional in prop::collection::vec(any::<bool>(), 54),
        // spare in prop::collection::vec(any::<u64>(), 9),
        //     ) {
        // let mut remaining = u64::MAX;
        // let mut capacities = vec![0_u64; count];
        // let mut obligations = vec![0_u64; width];
        // let mut eligible = vec![vec![false; width]; count];
        // for i in 0..count {
        //     for (j, obligation) in obligations.iter_mut().enumerate() {
        //         eligible[i][j] = additional[i * 6 + j];
        //         let amount = if eligible[i][j] { (values[i * 6 + j] >> 6).min(remaining) } else { 0 };
        //         remaining -= amount;
        //         capacities[i] += amount;
        //         *obligation += amount;
        //     }
        //     capacities[i] = capacities[i].saturating_add(spare[i]);
        // }
        values in prop::collection::vec(token_amount(), 54),
        additional in prop::collection::vec(any::<bool>(), 54),
        spare in prop::collection::vec(token_amount(), 9),
    ) {
        let sixty_four = NonZeroU64::new(64).expect("64 is nonzero");
        let mut remaining = U256::MAX;
        let mut capacities = vec![U256::ZERO; count];
        let mut obligations = vec![U256::ZERO; width];
        let mut eligible = vec![vec![false; width]; count];
        for i in 0..count {
            for (j, obligation) in obligations.iter_mut().enumerate() {
                eligible[i][j] = additional[i * 6 + j];
                let amount = if eligible[i][j] { values[i * 6 + j].div_rem_u64(sixty_four).0.min(remaining) } else { U256::ZERO };
                remaining = remaining.checked_sub(amount).expect("the amount is at most the remainder");
                capacities[i] = capacities[i].checked_add(amount).expect("the capacities sum to at most the maximum");
                *obligation = obligation.checked_add(amount).expect("the obligations sum to at most the maximum");
            }
            capacities[i] = capacities[i].checked_add(spare[i]).unwrap_or(U256::MAX);
        }
        let problem = FundingMinimaxProblem { capacities: &capacities, obligations: &obligations, eligible: &eligible };
        prop_assert!(actual(problem).is_some());
    }
}

// Added by the dev merge of 2026-11-18 (DR-138 item 22): the minimax level search records the
// iterations of each level in test builds (design section 6.5). A binary search over the levels
// 0..=high takes at most bit_length(high) <= 256 iterations, so every minimax run in the test suite
// checks the bound.
thread_local! {
    static LEVEL_ITERATIONS: RefCell<Vec<(U256, u32)>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn record_level_iterations(high: U256, iterations: u32) {
    assert!(
        u64::from(iterations) <= exact(high).bits(),
        "a level search takes at most bit_length(max debit) steps"
    );
    assert!(iterations <= 256, "a level search takes at most 256 steps");
    LEVEL_ITERATIONS.with(|levels| levels.borrow_mut().push((high, iterations)));
}

fn take_level_iterations() -> Vec<(U256, u32)> { LEVEL_ITERATIONS.with(|levels| levels.take()) }

// Added by the dev merge of 2026-11-18 (DR-138 item 22): not every edge is eligible, so the level
// search runs. The first level searches up to 2^255 for the optimum 2^255 - 1, so it takes more
// than the 64 iterations that a u64 search could take, and no level takes more than 256.
#[test]
fn full_width_level_search_takes_at_most_256_iterations_per_level() {
    let half = U256::MAX
        .div_rem_u64(NonZeroU64::new(2).expect("two is nonzero"))
        .0;
    let capacities = [U256::MAX; 3];
    let obligations = [half, U256::MAX.checked_sub(half).expect("half fits")];
    let eligible = vec![vec![true, false], vec![false, true], vec![false, true]];
    let problem = FundingMinimaxProblem {
        capacities: &capacities,
        obligations: &obligations,
        eligible: &eligible,
    };
    take_level_iterations();
    let result = solve_fixed_funding_minimax_rank(problem, limits(problem))
        .expect("the full-width problem solves");
    assert!(matches!(result, FundingMinimaxRankResult::Optimal { .. }));
    let levels = take_level_iterations();
    assert!(!levels.is_empty());
    assert!(levels.iter().all(|(_, iterations)| *iterations <= 256));
    assert!(levels.iter().any(|(_, iterations)| *iterations > 64));
}

// Added by the dev merge of 2026-11-18 (DR-138 item 22): a cut whose supply exceeds the U256
// maximum is not exact (design section 6.5). The supply sum overflows, and the check returns
// false, which is the BigInt decision, instead of an Overflow refusal.
#[test]
fn cut_supply_above_token_max_is_not_exact() {
    let capacities = [U256::MAX; 2];
    let obligations = [U256::MAX];
    let eligible = [vec![true], vec![true]];
    let problem = FundingMinimaxProblem {
        capacities: &capacities,
        obligations: &obligations,
        eligible: &eligible,
    };
    let assignment = [vec![U256::MAX], vec![U256::ZERO]];
    let below = U256::MAX
        .checked_sub(U256::ONE)
        .expect("the maximum is positive");
    let cuts = [
        FundingExcessCut {
            threshold: below,
            selected_obligations: vec![true],
        },
        FundingExcessCut {
            threshold: U256::MAX,
            selected_obligations: vec![false],
        },
    ];
    let supply = exact(below) * 2_u32;
    let excess = exact(U256::MAX) - exact(below);
    assert!(supply > exact(U256::MAX));
    assert_ne!(exact(U256::MAX) - supply, excess);
    assert!(
        !check_funding_minimax_certificate(problem, &assignment, &cuts, limits(problem))
            .expect("the cut check runs")
    );
}
