use std::num::NonZeroUsize;

// Added by the dev merge of 2026-11-18 (DR-138 item 22): the BigInt reference.
use num_bigint::BigInt;
use proptest::prelude::*;

use super::*;
use crate::rust::interpreter::accounting::monetary_allocation::{
    FundingMinimaxProblem, FundingSearchLimits,
};
// Added by the dev merge of 2026-11-18 (DR-138 item 22): the token-amount test helpers.
use crate::rust::interpreter::accounting::test_support::{
    amount, amount_total, amounts, exact, exact_sum, small_amount,
};

fn limits() -> FundingFamilyLimits {
    FundingFamilyLimits {
        search: FundingSearchLimits {
            source_cap: NonZeroUsize::new(129).unwrap(),
            obligation_cap: NonZeroUsize::new(16).unwrap(),
        },
        case_cap: NonZeroUsize::new(16).unwrap(),
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the draws and the fee debits are U256
// token amounts (D1).
// #[derive(Clone, Debug, PartialEq, Eq)]
// struct Candidate {
//     draws: Vec<u64>,
//     fees: Vec<u64>,
// }
#[derive(Clone, Debug, PartialEq, Eq)]
struct Candidate {
    draws: Vec<U256>,
    fees: Vec<U256>,
}

fn candidates(
    outcome: FundingOutcomeProblem<'_>,
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the common capacities are U256 token
    // amounts (D1). It was: `capacities: &[u64],`
    capacities: &[U256],
    constraint: FundingResourceConstraint<'_>,
    forced: Option<usize>,
) -> Vec<Candidate> {
    fn visit(
        outcome: FundingOutcomeProblem<'_>,
        cell: usize,
        available: &mut [u64],
        remaining: &mut [u64],
        matrix: &mut [Vec<u64>],
        output: &mut Vec<Candidate>,
    ) {
        if cell == available.len() * remaining.len() {
            if remaining.iter().any(|amount| *amount != 0) {
                return;
            }
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the candidates hold U256
            // token amounts (D1); the u64 unit counts widen.
            // let draws: Vec<u64> = matrix.iter().map(|row| row.iter().sum()).collect();
            // if let Some(eligible) = outcome.unit_fee_eligible {
            //     for payer in 0..available.len() {
            //         if eligible[payer] && available[payer] > 0 {
            //             let mut fees = vec![0; available.len()];
            //             fees[payer] = 1;
            let draws = amounts(
                &matrix
                    .iter()
                    .map(|row| row.iter().sum())
                    .collect::<Vec<u64>>(),
            );
            if let Some(eligible) = outcome.unit_fee_eligible {
                for payer in 0..available.len() {
                    if eligible[payer] && available[payer] > 0 {
                        let mut fees = vec![U256::ZERO; available.len()];
                        fees[payer] = U256::ONE;
                        output.push(Candidate {
                            draws: draws.clone(),
                            fees,
                        });
                    }
                }
            } else {
                output.push(Candidate {
                    draws,
                    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the fee debits are
                    // U256 token amounts (D1). It was: `fees: vec![0; available.len()],`
                    fees: vec![U256::ZERO; available.len()],
                });
            }
            return;
        }
        let i = cell / remaining.len();
        let j = cell % remaining.len();
        let maximum = if outcome.resources.eligible[i][j] {
            available[i].min(remaining[j])
        } else {
            0
        };
        for amount in 0..=maximum {
            available[i] -= amount;
            remaining[j] -= amount;
            matrix[i][j] = amount;
            visit(outcome, cell + 1, available, remaining, matrix, output);
            available[i] += amount;
            remaining[j] += amount;
        }
        matrix[i][j] = 0;
    }
    let n = capacities.len();
    let mut available: Vec<_> = capacities
        .iter()
        .zip(outcome.resources.capacities)
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities are U256 token
        // amounts (D1); the unit enumeration narrows the small test amounts. It was: `.map(|(a, b)|
        // (*a).min(*b))`
        .map(|(a, b)| small_amount((*a).min(*b)))
        .collect();
    let mut result = Vec::new();
    visit(
        outcome,
        0,
        &mut available,
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the obligations are U256 token
        // amounts (D1); the unit enumeration narrows the small test amounts. It was: `&mut
        // outcome.resources.obligations.to_vec(),`
        &mut outcome
            .resources
            .obligations
            .iter()
            .copied()
            .map(small_amount)
            .collect::<Vec<_>>(),
        &mut vec![vec![0; outcome.resources.obligations.len()]; n],
        &mut result,
    );
    result.retain(|candidate| {
        let matches = match constraint {
            FundingResourceConstraint::Fixed(draws) => candidate.draws == draws,
            FundingResourceConstraint::Rank(rank) => {
                let mut actual = candidate.draws.clone();
                actual.sort_unstable_by(|a, b| b.cmp(a));
                actual == rank
            }
        };
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the fee debits are U256 token
        // amounts (D1). It was: `matches && forced.is_none_or(|payer| candidate.fees[payer] == 1)`
        matches && forced.is_none_or(|payer| candidate.fees[payer] == U256::ONE)
    });
    result
}

fn assert_oracle(
    problem: FundingFamilyOptimizationProblem<'_>,
    constraints: &[FundingResourceConstraint<'_>],
    forced: &[Option<usize>],
) {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the holds and the exposure limit are
    // compared as BigInt values instead of u128 values (D1, design section 6.4).
    // fn exists(
    //     alternatives: &[Vec<Candidate>],
    //     depth: usize,
    //     holds: &[u64],
    //     exposure: u128,
    // ) -> bool {
    //     if depth == alternatives.len() {
    //         return true;
    //     }
    //     alternatives[depth].iter().any(|candidate| {
    //         let next: Vec<_> = holds
    //             .iter()
    //             .enumerate()
    //             .map(|(i, held)| (*held).max(candidate.draws[i] + candidate.fees[i]))
    //             .collect();
    //         next.iter().map(|held| u128::from(*held)).sum::<u128>() <= exposure
    //             && exists(alternatives, depth + 1, &next, exposure)
    //     })
    // }
    fn exists(
        alternatives: &[Vec<Candidate>],
        depth: usize,
        holds: &[BigInt],
        exposure: &BigInt,
    ) -> bool {
        if depth == alternatives.len() {
            return true;
        }
        alternatives[depth].iter().any(|candidate| {
            let next: Vec<BigInt> = holds
                .iter()
                .enumerate()
                .map(|(i, held)| {
                    held.clone()
                        .max(exact(candidate.draws[i]) + exact(candidate.fees[i]))
                })
                .collect();
            next.iter().sum::<BigInt>() <= *exposure
                && exists(alternatives, depth + 1, &next, exposure)
        })
    }
    let alternatives: Vec<_> = problem
        .outcomes
        .iter()
        .enumerate()
        .map(|(i, outcome)| candidates(*outcome, problem.capacities, constraints[i], forced[i]))
        .collect();
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the holds start at the BigInt zero
    // and the limit is the exact U256 limit (D1).
    // let expected = exists(
    //     &alternatives,
    //     0,
    //     &vec![0; problem.capacities.len()],
    //     problem.exposure_limit,
    // );
    let expected = exists(
        &alternatives,
        0,
        &vec![BigInt::from(0_u8); problem.capacities.len()],
        &exact(problem.exposure_limit),
    );
    let result = solve_funding_family_slice(problem, constraints, forced, limits()).unwrap();
    assert_eq!(result.is_some(), expected);
    if let Some(result) = result {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the witness holds are U256 token
        // amounts (D1); the reference holds and their sum are BigInt values instead of u64 and u128
        // values (design section 6.4).
        // let mut holds = vec![0_u64; problem.capacities.len()];
        // for (i, options) in alternatives.iter().enumerate() {
        //     assert!(options.contains(&Candidate {
        //         draws: result.draws[i].clone(),
        //         fees: result.fees[i].clone()
        //     }));
        //     for (source, held) in holds.iter_mut().enumerate() {
        //         *held = (*held).max(result.draws[i][source] + result.fees[i][source]);
        //     }
        // }
        // assert_eq!(result.holds, holds);
        // assert!(holds.iter().map(|held| u128::from(*held)).sum::<u128>() <= problem.exposure_limit);
        let mut holds = vec![BigInt::from(0_u8); problem.capacities.len()];
        for (i, options) in alternatives.iter().enumerate() {
            assert!(options.contains(&Candidate {
                draws: result.draws[i].clone(),
                fees: result.fees[i].clone()
            }));
            for (source, held) in holds.iter_mut().enumerate() {
                *held = held
                    .clone()
                    .max(exact(result.draws[i][source]) + exact(result.fees[i][source]));
            }
        }
        assert_eq!(
            result
                .holds
                .iter()
                .map(|held| exact(*held))
                .collect::<Vec<_>>(),
            holds
        );
        assert!(holds.iter().sum::<BigInt>() <= exact(problem.exposure_limit));
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities [2, 2], the obligations
// [1], the exposure limits 1 to 4 and the rank [1, 0] are U256 token amounts (D1), so the literal
// amounts widen.
#[test]
fn every_small_two_source_rank_fee_and_exposure_domain_matches_oracle() {
    let caps = amounts(&[2, 2]);
    for edges in 0..16 {
        let first = [vec![edges & 1 != 0], vec![edges & 2 != 0]];
        let second = [vec![edges & 4 != 0], vec![edges & 8 != 0]];
        for fees in 0..16 {
            let fee_a = [fees & 1 != 0, fees & 2 != 0];
            let fee_b = [fees & 4 != 0, fees & 8 != 0];
            let outcomes = [
                FundingOutcomeProblem {
                    resources: FundingMinimaxProblem {
                        capacities: &caps,
                        obligations: &[U256::ONE],
                        eligible: &first,
                    },
                    unit_fee_eligible: Some(&fee_a),
                },
                FundingOutcomeProblem {
                    resources: FundingMinimaxProblem {
                        capacities: &caps,
                        obligations: &[U256::ONE],
                        eligible: &second,
                    },
                    unit_fee_eligible: Some(&fee_b),
                },
            ];
            for exposure_limit in (1..=4).map(amount) {
                assert_oracle(
                    FundingFamilyOptimizationProblem {
                        capacities: &caps,
                        outcomes: &outcomes,
                        exposure_limit,
                        resource_cursor: 0,
                        fee_cursor: 1,
                    },
                    &[
                        FundingResourceConstraint::Rank(&amounts(&[1, 0])),
                        FundingResourceConstraint::Rank(&amounts(&[1, 0])),
                    ],
                    &[None, None],
                );
            }
        }
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities [2, 2], the obligations
// [2] and [1, 1], the exposure limit 2, the ranks [2, 0] and [1, 1] and the draws are U256 token
// amounts (D1), so the literal amounts widen.
#[test]
fn family_rank_need_not_be_locally_minimax_and_still_requires_resource_flow() {
    let caps = amounts(&[2, 2]);
    let all = [vec![true], vec![true]];
    let outcomes = [FundingOutcomeProblem {
        resources: FundingMinimaxProblem {
            capacities: &caps,
            obligations: &[amount(2)],
            eligible: &all,
        },
        unit_fee_eligible: None,
    }];
    let problem = FundingFamilyOptimizationProblem {
        capacities: &caps,
        outcomes: &outcomes,
        exposure_limit: amount(2),
        resource_cursor: 0,
        fee_cursor: 0,
    };
    let top_rank = amounts(&[2, 0]);
    let selected = solve_funding_family_slice(
        problem,
        &[FundingResourceConstraint::Rank(&top_rank)],
        &[None],
        limits(),
    )
    .unwrap()
    .unwrap();
    assert_eq!(selected.draws, [amounts(&[2, 0])]);
    assert_oracle(problem, &[FundingResourceConstraint::Rank(&top_rank)], &[
        None,
    ]);
    let diagonal = [vec![true, false], vec![false, true]];
    let restricted = [FundingOutcomeProblem {
        resources: FundingMinimaxProblem {
            obligations: &amounts(&[1, 1]),
            eligible: &diagonal,
            ..outcomes[0].resources
        },
        ..outcomes[0]
    }];
    let restricted_problem = FundingFamilyOptimizationProblem {
        outcomes: &restricted,
        ..problem
    };
    assert!(solve_funding_family_slice(
        restricted_problem,
        &[FundingResourceConstraint::Rank(&top_rank)],
        &[None],
        limits()
    )
    .unwrap()
    .is_none());
    assert_oracle(
        restricted_problem,
        &[FundingResourceConstraint::Rank(&top_rank)],
        &[None],
    );
    assert_oracle(
        restricted_problem,
        &[FundingResourceConstraint::Rank(&amounts(&[1, 1]))],
        &[None],
    );
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities [1, 1, 1], the
// obligations [1], the exposure limit 2, the constraints, the draws and the holds are U256 token
// amounts (D1), so the literal amounts widen.
#[test]
fn fixed_draws_forced_fees_and_cross_outcome_backtracking_preserve_feasibility() {
    let caps = amounts(&[1, 1, 1]);
    let first = [vec![true], vec![true], vec![false]];
    let second = [vec![false], vec![true], vec![false]];
    let fees = [false, false, true];
    let outcomes = [
        FundingOutcomeProblem {
            resources: FundingMinimaxProblem {
                capacities: &caps,
                obligations: &[U256::ONE],
                eligible: &first,
            },
            unit_fee_eligible: Some(&fees),
        },
        FundingOutcomeProblem {
            resources: FundingMinimaxProblem {
                capacities: &caps,
                obligations: &[U256::ONE],
                eligible: &second,
            },
            unit_fee_eligible: Some(&fees),
        },
    ];
    let problem = FundingFamilyOptimizationProblem {
        capacities: &caps,
        outcomes: &outcomes,
        exposure_limit: amount(2),
        resource_cursor: 0,
        fee_cursor: 0,
    };
    let first_rank = amounts(&[1, 0, 0]);
    let second_draws = amounts(&[0, 1, 0]);
    let constraints = [
        FundingResourceConstraint::Rank(&first_rank),
        FundingResourceConstraint::Fixed(&second_draws),
    ];
    let selected = solve_funding_family_slice(problem, &constraints, &[Some(2), None], limits())
        .unwrap()
        .unwrap();
    assert_eq!(selected.draws, [amounts(&[0, 1, 0]), amounts(&[0, 1, 0])]);
    assert_eq!(selected.holds, amounts(&[0, 1, 1]));
    assert_oracle(problem, &constraints, &[Some(2), None]);
    assert_oracle(problem, &constraints, &[Some(1), None]);
}

#[test]
fn duplicate_rank_values_large_cohorts_and_full_width_fees_need_no_token_iteration() {
    for n in [3, 65, 129] {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the rank, the
        // obligation and the exposure limit are U256 token amounts (D1), so the literal amounts
        // widen.
        // let caps = vec![1; n];
        // let rank = vec![1; n];
        // let edges = vec![vec![true]; n];
        // let amounts = [n as u64];
        let caps = vec![U256::ONE; n];
        let rank = vec![U256::ONE; n];
        let edges = vec![vec![true]; n];
        let amounts = [amount(n as u64)];
        let outcomes = [FundingOutcomeProblem {
            resources: FundingMinimaxProblem {
                capacities: &caps,
                obligations: &amounts,
                eligible: &edges,
            },
            unit_fee_eligible: None,
        }];
        let selected = solve_funding_family_slice(
            FundingFamilyOptimizationProblem {
                capacities: &caps,
                outcomes: &outcomes,
                // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the exposure limit is a
                // U256 token amount (D1). It was: `exposure_limit: n as u128,`
                exposure_limit: amount(n as u64),
                resource_cursor: n - 1,
                fee_cursor: n - 1,
            },
            &[FundingResourceConstraint::Rank(&rank)],
            &[None],
            limits(),
        )
        .unwrap()
        .unwrap();
        assert_eq!(selected.draws, [rank]);
        assert_eq!(selected.holds, caps);
    }
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the obligation, the
    // rank, the exposure limit, the draws, the fees and the holds are U256 token amounts (D1). The
    // case at the old maximum, 2^64 - 1, keeps its outcome; at the U256 maximum the holds sum to
    // MAX + 1, above the U256 maximum, so the same family is over the limit MAX (design section
    // 6.3).
    // let caps = [u64::MAX, 1, 1];
    // let edges = [vec![true], vec![true], vec![true]];
    // let outcomes = [FundingOutcomeProblem {
    //     resources: FundingMinimaxProblem {
    //         capacities: &caps,
    //         obligations: &[u64::MAX],
    //         eligible: &edges,
    //     },
    //     unit_fee_eligible: Some(&[true, false, false]),
    // }];
    // let selected = solve_funding_family_slice(
    //     FundingFamilyOptimizationProblem {
    //         capacities: &caps,
    //         outcomes: &outcomes,
    //         exposure_limit: u128::from(u64::MAX) + 1,
    //         resource_cursor: 0,
    //         fee_cursor: 0,
    //     },
    //     &[FundingResourceConstraint::Rank(&[u64::MAX - 2, 1, 1])],
    //     &[Some(0)],
    //     limits(),
    // )
    // .unwrap()
    // .unwrap();
    // assert_eq!(selected.draws, [vec![u64::MAX - 2, 1, 1]]);
    // assert_eq!(selected.fees, [vec![1, 0, 0]]);
    // assert_eq!(selected.holds, [u64::MAX - 1, 1, 1]);
    let top = amount(u64::MAX);
    let caps = [top, U256::ONE, U256::ONE];
    let edges = [vec![true], vec![true], vec![true]];
    let outcomes = [FundingOutcomeProblem {
        resources: FundingMinimaxProblem {
            capacities: &caps,
            obligations: &[top],
            eligible: &edges,
        },
        unit_fee_eligible: Some(&[true, false, false]),
    }];
    let rank = [amount(u64::MAX - 2), U256::ONE, U256::ONE];
    let selected = solve_funding_family_slice(
        FundingFamilyOptimizationProblem {
            capacities: &caps,
            outcomes: &outcomes,
            exposure_limit: U256::from_u128(u128::from(u64::MAX) + 1),
            resource_cursor: 0,
            fee_cursor: 0,
        },
        &[FundingResourceConstraint::Rank(&rank)],
        &[Some(0)],
        limits(),
    )
    .unwrap()
    .unwrap();
    assert_eq!(selected.draws, [rank.to_vec()]);
    assert_eq!(selected.fees, [vec![U256::ONE, U256::ZERO, U256::ZERO]]);
    assert_eq!(selected.holds, [amount(u64::MAX - 1), U256::ONE, U256::ONE]);
    let below = |distance: u64| {
        U256::MAX
            .checked_sub(amount(distance))
            .expect("the maximum exceeds a small distance")
    };
    let caps = [U256::MAX, U256::ONE, U256::ONE];
    let outcomes = [FundingOutcomeProblem {
        resources: FundingMinimaxProblem {
            capacities: &caps,
            obligations: &[U256::MAX],
            eligible: &edges,
        },
        unit_fee_eligible: Some(&[true, false, false]),
    }];
    let rank = [below(2), U256::ONE, U256::ONE];
    assert!(exact(below(1)) + 2_u32 > exact(U256::MAX));
    assert_eq!(
        solve_funding_family_slice(
            FundingFamilyOptimizationProblem {
                capacities: &caps,
                outcomes: &outcomes,
                exposure_limit: U256::MAX,
                resource_cursor: 0,
                fee_cursor: 0,
            },
            &[FundingResourceConstraint::Rank(&rank)],
            &[Some(0)],
            limits(),
        )
        .map(|witness| witness.is_none()),
        Ok(true)
    );
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities [0, 0], the obligation
// [1], the exposure limit 0 and the ranks [1, 0] and [0, 1] are U256 token amounts (D1), so the
// literal amounts widen.
#[test]
fn malformed_later_constraints_are_errors() {
    let caps = amounts(&[0, 0]);
    let edges = [vec![true], vec![true]];
    let case = FundingOutcomeProblem {
        resources: FundingMinimaxProblem {
            capacities: &caps,
            obligations: &[U256::ONE],
            eligible: &edges,
        },
        unit_fee_eligible: None,
    };
    let outcomes = [case, case];
    let problem = FundingFamilyOptimizationProblem {
        capacities: &caps,
        outcomes: &outcomes,
        exposure_limit: U256::ZERO,
        resource_cursor: 0,
        fee_cursor: 0,
    };
    assert!(matches!(
        solve_funding_family_slice(
            problem,
            &[
                FundingResourceConstraint::Rank(&amounts(&[1, 0])),
                FundingResourceConstraint::Rank(&amounts(&[0, 1]))
            ],
            &[None, None],
            limits()
        ),
        Err(FundingFamilyError::Search(
            FundingSearchError::InvalidResult
        ))
    ));
}

// Added by the dev merge of 2026-11-18 (DR-138 item 22): the B sites of the family slice at the
// U256 maximum (design section 6.5). The first outcome holds MAX at source 0 and the second needs
// MAX at source 1, so every family holds MAX + MAX, which sums above the U256 maximum and is over
// the limit MAX, as the BigInt sum is. The fixed total, the incremental rank exposure and the
// starting exposure of a forced fee each see the sum above the maximum and reject the family.
#[test]
fn exposure_sums_above_token_max_are_over_the_limit() {
    let caps = [U256::MAX, U256::MAX];
    let first = [vec![true], vec![false]];
    let second = [vec![false], vec![true]];
    let below = U256::MAX
        .checked_sub(U256::ONE)
        .expect("the maximum is positive");
    let outcomes = [
        FundingOutcomeProblem {
            resources: FundingMinimaxProblem {
                capacities: &caps,
                obligations: &[U256::MAX],
                eligible: &first,
            },
            unit_fee_eligible: None,
        },
        FundingOutcomeProblem {
            resources: FundingMinimaxProblem {
                capacities: &caps,
                obligations: &[U256::MAX],
                eligible: &second,
            },
            unit_fee_eligible: None,
        },
    ];
    let charged = [outcomes[0], FundingOutcomeProblem {
        resources: FundingMinimaxProblem {
            capacities: &caps,
            obligations: &[below],
            eligible: &second,
        },
        unit_fee_eligible: Some(&[false, true]),
    }];
    let problem = FundingFamilyOptimizationProblem {
        capacities: &caps,
        outcomes: &outcomes,
        exposure_limit: U256::MAX,
        resource_cursor: 0,
        fee_cursor: 0,
    };
    let left = [U256::MAX, U256::ZERO];
    let right = [U256::ZERO, U256::MAX];
    let rank = [U256::MAX, U256::ZERO];
    let charged_rank = [below, U256::ZERO];
    assert!(exact_sum(&left) + exact_sum(&right) > exact(problem.exposure_limit));
    for constraints in [
        [
            FundingResourceConstraint::Fixed(&left),
            FundingResourceConstraint::Fixed(&right),
        ],
        [
            FundingResourceConstraint::Fixed(&left),
            FundingResourceConstraint::Rank(&rank),
        ],
    ] {
        assert_eq!(
            solve_funding_family_slice(problem, &constraints, &[None, None], limits())
                .map(|witness| witness.is_none()),
            Ok(true)
        );
    }
    assert!(exact(U256::MAX) + 1_u32 > exact(problem.exposure_limit));
    assert_eq!(
        solve_funding_family_slice(
            FundingFamilyOptimizationProblem {
                outcomes: &charged,
                ..problem
            },
            &[
                FundingResourceConstraint::Fixed(&left),
                FundingResourceConstraint::Rank(&charged_rank),
            ],
            &[None, Some(1)],
            limits(),
        )
        .map(|witness| witness.is_none()),
        Ok(true)
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]
    #[test]
    fn generated_fixed_and_rank_slices_match_complete_assignment_oracle(
        data in (1_usize..4,1_usize..4).prop_flat_map(|(n,k)| (
            Just((n,k)),prop::collection::vec(0_u64..4,n),prop::collection::vec(0_u64..4,n*k),
            prop::collection::vec(0_u64..3,n*k),prop::collection::vec(any::<bool>(),n*k),
            prop::collection::vec(any::<bool>(),n*k),prop::collection::vec(any::<bool>(),k),
            prop::collection::vec(any::<bool>(),k),prop::collection::vec(0_usize..=n,k),
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the exposure limit is a U256
            // token amount (D1); the small generated value widens below. It was:
            // `0_u128..10,0_usize..n,0_usize..n,`
            0_u64..10,0_usize..n,0_usize..n,
        ))
    ) {
        let ((n,k),caps,case_caps,draws,edges,fees,charged,fixed,forced,exposure_limit,resource_cursor,fee_cursor)=data;
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the draws and
        // the exposure limit are U256 token amounts (D1); the small generated values widen, and the
        // obligations are checked U256 sums.
        // let amounts:Vec<_>=(0..k).map(|i| vec![draws[i*n..(i+1)*n].iter().sum()]).collect();
        let caps: Vec<U256> = caps.iter().copied().map(amount).collect();
        let case_caps: Vec<U256> = case_caps.iter().copied().map(amount).collect();
        let draws: Vec<U256> = draws.iter().copied().map(amount).collect();
        let exposure_limit = amount(exposure_limit);
        let amounts:Vec<_>=(0..k).map(|i| vec![amount_total(&draws[i*n..(i+1)*n])]).collect();
        let eligibility:Vec<Vec<Vec<_>>>=(0..k).map(|i| (0..n).map(|j| vec![edges[i*n+j]]).collect()).collect();
        let ranked:Vec<Vec<_>>=(0..k).map(|i| {let mut values=draws[i*n..(i+1)*n].to_vec();values.sort_unstable_by(|a,b| b.cmp(a));values}).collect();
        let constraints:Vec<_>=(0..k).map(|i| if fixed[i] {FundingResourceConstraint::Fixed(&draws[i*n..(i+1)*n])}else{FundingResourceConstraint::Rank(&ranked[i])}).collect();
        let forced:Vec<_>=(0..k).map(|i| (charged[i]&&forced[i]<n).then_some(forced[i])).collect();
        let outcomes:Vec<_>=(0..k).map(|i| FundingOutcomeProblem {resources:FundingMinimaxProblem {capacities:&case_caps[i*n..(i+1)*n],obligations:&amounts[i],eligible:&eligibility[i]},unit_fee_eligible:charged[i].then_some(&fees[i*n..(i+1)*n])}).collect();
        assert_oracle(FundingFamilyOptimizationProblem {capacities:&caps,outcomes:&outcomes,exposure_limit,resource_cursor,fee_cursor},&constraints,&forced);
    }
}
