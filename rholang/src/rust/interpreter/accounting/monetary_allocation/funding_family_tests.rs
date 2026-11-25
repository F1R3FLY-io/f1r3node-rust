// Added by the dev merge of 2026-11-18 (DR-138 item 22): the BigInt references.
use num_bigint::BigInt;
use proptest::prelude::*;

use super::*;
// Added by the dev merge of 2026-11-18 (DR-138 item 22): the token-amount test helpers.
// `from_exact` and `token_amount` serve the hold-total property of the ruling of 2026-11-24.
use crate::rust::interpreter::accounting::test_support::{
    amount, amount_total, amounts, exact, exact_sum, from_exact, small_amount, token_amount,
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

fn assert_witness(problem: FundingFamilyProblem<'_>, witness: &FundingFamilyWitness) {
    assert_eq!(problem.cases.len(), witness.assignments().len());
    assert_eq!(problem.cases.len(), witness.totals().len());
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the holds are U256 token amounts
    // (D1). It was: `let mut holds = vec![0; problem.capacities.len()];`
    let mut holds = vec![U256::ZERO; problem.capacities.len()];
    for ((case, matrix), totals) in problem
        .cases
        .iter()
        .zip(witness.assignments())
        .zip(witness.totals())
    {
        assert_eq!(matrix.len(), problem.capacities.len());
        for (i, row) in matrix.iter().enumerate() {
            assert_eq!(row.len(), case.obligations.len());
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the cells are U256 token
            // amounts (D1), so the draw is their checked U256 sum. It was: `let draw: u64 =
            // row.iter().sum();`
            let draw = amount_total(row);
            assert!(draw >= case.lower[i]);
            assert!(draw <= case.upper[i]);
            assert!(draw <= problem.capacities[i]);
            assert_eq!(draw, totals.source_debits()[i]);
            holds[i] = holds[i].max(draw);
            for (j, amount) in row.iter().enumerate() {
                // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the cells are U256 token
                // amounts (D1). It was: `assert!(*amount == 0 || case.eligible[i][j]);`
                assert!(amount.is_zero() || case.eligible[i][j]);
            }
        }
        for (j, required) in case.obligations.iter().enumerate() {
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the cells and the
            // obligations are U256 token amounts (D1), so each column sum is an exact BigInt sum.
            // It was: `assert_eq!(matrix.iter().map(|row| row[j]).sum::<u64>(), *required);`
            assert_eq!(
                matrix.iter().map(|row| exact(row[j])).sum::<BigInt>(),
                exact(*required)
            );
        }
    }
    assert_eq!(witness.holds(), holds);
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the hold total is a U256 token
    // amount (D1); it is compared with the exact BigInt sum of the holds instead of the u128 sum
    // (design section 6.4, line 45).
    // assert_eq!(
    //     witness.total_held(),
    //     holds.iter().map(|x| u128::from(*x)).sum::<u128>()
    // );
    assert_eq!(exact(witness.total_held()), exact_sum(&holds));
    assert!(witness.total_held() <= problem.exposure_limit);
}

fn case_oracle(case: FundingBoxProblem<'_>, holds: &[u64]) -> bool {
    fn visit(
        case: FundingBoxProblem<'_>,
        cell: usize,
        draws: &mut [u64],
        remaining: &mut [u64],
        holds: &[u64],
    ) -> bool {
        if cell == holds.len() * remaining.len() {
            return remaining.iter().all(|x| *x == 0)
                && draws
                    .iter()
                    .zip(case.lower)
                    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the lower bounds are
                    // U256 token amounts (D1); the unit enumeration narrows the small test amounts.
                    // It was: `.all(|(draw, lower)| draw >= lower);`
                    .all(|(draw, lower)| *draw >= small_amount(*lower));
        }
        let i = cell / remaining.len();
        let j = cell % remaining.len();
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the upper bounds are U256 token
        // amounts (D1); the unit enumeration narrows the small test amounts. It was: `let cap =
        // holds[i].min(case.upper[i]);`
        let cap = holds[i].min(small_amount(case.upper[i]));
        let upper = if case.eligible[i][j] {
            (cap - draws[i]).min(remaining[j])
        } else {
            0
        };
        for amount in 0..=upper {
            draws[i] += amount;
            remaining[j] -= amount;
            let found = visit(case, cell + 1, draws, remaining, holds);
            draws[i] -= amount;
            remaining[j] += amount;
            if found {
                return true;
            }
        }
        false
    }
    visit(
        case,
        0,
        &mut vec![0; holds.len()],
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the obligations are U256 token
        // amounts (D1); the unit enumeration narrows the small test amounts. It was: `&mut
        // case.obligations.to_vec(),`
        &mut case
            .obligations
            .iter()
            .copied()
            .map(small_amount)
            .collect::<Vec<_>>(),
        holds,
    )
}

fn family_oracle(problem: FundingFamilyProblem<'_>) -> bool {
    fn visit(problem: FundingFamilyProblem<'_>, i: usize, holds: &mut [u64]) -> bool {
        if i == holds.len() {
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the exposure limit is a U256
            // token amount (D1); the enumerated holds are summed as a BigInt value instead of a
            // u128 value (design section 6.4, line 97). It was: `return holds.iter().map(|x|
            // u128::from(*x)).sum::<u128>() <= problem.exposure_limit`
            return holds.iter().map(|x| BigInt::from(*x)).sum::<BigInt>()
                <= exact(problem.exposure_limit)
                && problem.cases.iter().all(|case| case_oracle(*case, holds));
        }
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities are U256 token
        // amounts (D1); the unit enumeration narrows the small test amounts. It was: `for amount in
        // 0..=problem.capacities[i] {`
        for amount in 0..=small_amount(problem.capacities[i]) {
            holds[i] = amount;
            if visit(problem, i + 1, holds) {
                return true;
            }
        }
        false
    }
    visit(problem, 0, &mut vec![0; problem.capacities.len()])
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities [2, 2, 2, 2, 1], the
// lower bounds, the obligations [1, 1, 1] and [1, 1, 2] and the exposure limits 0 to 5 are U256
// token amounts (D1), so the literal amounts widen.
#[test]
fn family_search_recovers_the_incompatible_independent_ties() {
    let capacities = amounts(&[2, 2, 2, 2, 1]);
    let lower = [U256::ZERO; 5];
    let alpha = vec![
        vec![false, false, false],
        vec![false, true, false],
        vec![false, true, true],
        vec![false, true, false],
        vec![true, false, false],
    ];
    let beta = vec![
        vec![false, true, false],
        vec![false, true, false],
        vec![false, false, true],
        vec![false, false, true],
        vec![true, false, false],
    ];
    let cases = [
        FundingBoxProblem {
            lower: &lower,
            upper: &capacities,
            obligations: &amounts(&[1, 1, 1]),
            eligible: &alpha,
        },
        FundingBoxProblem {
            lower: &lower,
            upper: &capacities,
            obligations: &amounts(&[1, 1, 2]),
            eligible: &beta,
        },
    ];
    for limit in 0..=5 {
        let problem = FundingFamilyProblem {
            capacities: &capacities,
            cases: &cases,
            exposure_limit: amount(limit),
        };
        let selected = solve_funding_family_feasibility(problem, limits()).unwrap();
        assert_eq!(selected.is_some(), limit >= 4);
        if let Some(witness) = selected {
            assert_witness(problem, &witness);
        }
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities [1, 1], the lower bounds,
// the obligations [1], the exposure limit 1 and the holds are U256 token amounts (D1), so the
// literal amounts widen.
#[test]
fn family_search_does_not_reject_a_feasible_family_after_one_bad_witness() {
    let capacities = [U256::ONE; 2];
    let flexible = vec![vec![true], vec![true]];
    let restricted = vec![vec![false], vec![true]];
    let cases = [
        FundingBoxProblem {
            lower: &[U256::ZERO; 2],
            upper: &capacities,
            obligations: &[U256::ONE],
            eligible: &flexible,
        },
        FundingBoxProblem {
            lower: &[U256::ZERO; 2],
            upper: &capacities,
            obligations: &[U256::ONE],
            eligible: &restricted,
        },
    ];
    let problem = FundingFamilyProblem {
        capacities: &capacities,
        cases: &cases,
        exposure_limit: U256::ONE,
    };
    let selected = solve_funding_family_feasibility(problem, limits())
        .unwrap()
        .unwrap();
    assert_eq!(selected.holds(), [U256::ZERO, U256::ONE]);
    assert_witness(problem, &selected);
}

#[test]
fn family_search_supports_full_width_amounts_and_large_cohorts() {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the lower bounds,
    // the obligation and the exposure limit are U256 token amounts (D1). The cohorts run at the old
    // maximum, 2^64 - 1, and at the U256 maximum (design section 6.2).
    // for n in [1, 3, 65, 129] {
    //     let capacities = vec![u64::MAX; n];
    //     let lower = vec![0; n];
    //     let eligible = vec![vec![true]; n];
    //     let cases = [FundingBoxProblem {
    //         lower: &lower,
    //         upper: &capacities,
    //         obligations: &[u64::MAX],
    //         eligible: &eligible,
    //     }];
    //     let problem = FundingFamilyProblem {
    //         capacities: &capacities,
    //         cases: &cases,
    //         exposure_limit: u128::from(u64::MAX),
    //     };
    //     let selected = solve_funding_family_feasibility(problem, limits())
    //         .unwrap()
    //         .unwrap();
    //     assert_witness(problem, &selected);
    // }
    for n in [1, 3, 65, 129] {
        for top in [amount(u64::MAX), U256::MAX] {
            let capacities = vec![top; n];
            let lower = vec![U256::ZERO; n];
            let eligible = vec![vec![true]; n];
            let cases = [FundingBoxProblem {
                lower: &lower,
                upper: &capacities,
                obligations: &[top],
                eligible: &eligible,
            }];
            let problem = FundingFamilyProblem {
                capacities: &capacities,
                cases: &cases,
                exposure_limit: top,
            };
            let selected = solve_funding_family_feasibility(problem, limits())
                .unwrap()
                .unwrap();
            assert_witness(problem, &selected);
        }
    }
}

#[test]
fn family_full_width_conflict_requires_range_search_not_token_iteration() {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the lower bounds,
    // the obligations, the exposure limit and the holds are U256 token amounts (D1). The conflict
    // runs at the old maximum, 2^64 - 1, and at the U256 maximum (design section 6.2). At the U256
    // maximum the restricted first outcome holds MAX at source 0 and the second outcome holds MAX
    // at source 1, so the relaxed holds of the root sum above the U256 maximum. The search computes
    // the hold total only after the padded check (design section 7, behavior change 3, the
    // alternative that the user selected on 2026-11-24). So the root fails the limit, the box
    // splits, and the search gives no family, as the exact BigInt decision does.
    // let capacities = [u64::MAX, u64::MAX];
    // let flexible = vec![vec![true], vec![true]];
    // let only_b = vec![vec![false], vec![true]];
    // let only_a = vec![vec![true], vec![false]];
    // for first in [&flexible, &only_a] {
    //     let cases = [
    //         FundingBoxProblem {
    //             lower: &[0, 0],
    //             upper: &capacities,
    //             obligations: &[u64::MAX],
    //             eligible: first,
    //         },
    //         FundingBoxProblem {
    //             lower: &[0, 0],
    //             upper: &capacities,
    //             obligations: &[u64::MAX],
    //             eligible: &only_b,
    //         },
    //     ];
    //     let problem = FundingFamilyProblem {
    //         capacities: &capacities,
    //         cases: &cases,
    //         exposure_limit: u128::from(u64::MAX),
    //     };
    //     let selected = solve_funding_family_feasibility(problem, limits()).unwrap();
    //     assert_eq!(selected.is_some(), first == &flexible);
    //     if let Some(witness) = selected {
    //         assert_eq!(witness.holds(), [0, u64::MAX]);
    //         assert_witness(problem, &witness);
    //     }
    // }
    let flexible = vec![vec![true], vec![true]];
    let only_b = vec![vec![false], vec![true]];
    let only_a = vec![vec![true], vec![false]];
    for top in [amount(u64::MAX), U256::MAX] {
        let capacities = [top, top];
        for first in [&flexible, &only_a] {
            let cases = [
                FundingBoxProblem {
                    lower: &[U256::ZERO; 2],
                    upper: &capacities,
                    obligations: &[top],
                    eligible: first,
                },
                FundingBoxProblem {
                    lower: &[U256::ZERO; 2],
                    upper: &capacities,
                    obligations: &[top],
                    eligible: &only_b,
                },
            ];
            let problem = FundingFamilyProblem {
                capacities: &capacities,
                cases: &cases,
                exposure_limit: top,
            };
            let result = solve_funding_family_feasibility(problem, limits());
            if first == &only_a && top == U256::MAX {
                assert!(exact(top) + exact(top) > exact(problem.exposure_limit));
                // Changed by the dev merge of 2026-11-18 (DR-138 item 22, the ruling of
                // 2026-11-24): the hold total comes only after the padded check, so the search
                // gives no family. Before the ruling, the checked hold total of the relaxed witness
                // refused with Overflow. It was:
                // assert_eq!(
                //     result,
                //     Err(FundingFamilyError::Search(FundingSearchError::Overflow))
                // );
                assert_eq!(result, Ok(None));
                continue;
            }
            let selected = result.unwrap();
            assert_eq!(selected.is_some(), first == &flexible);
            if let Some(witness) = selected {
                assert_eq!(witness.holds(), [U256::ZERO, top]);
                assert_witness(problem, &witness);
            }
        }
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities [2, 2, 2, 2, 1], the
// alternative draws, the obligations [1, 1, 1] and [1, 1, 2] and the exposure limit 4 are U256
// token amounts (D1), so the literal amounts widen, and the unit fee comes off the draws with a
// checked subtraction instead of `-= 1`.
#[test]
fn family_feasibility_and_canonical_priority_agree_on_the_approved_alternative() {
    use crate::rust::interpreter::accounting::monetary_allocation::FundingFamilyResourcePriority;

    let capacities = amounts(&[2, 2, 2, 2, 1]);
    let alpha = vec![
        vec![false, false, false],
        vec![false, true, false],
        vec![false, true, true],
        vec![false, true, false],
        vec![true, false, false],
    ];
    let beta = vec![
        vec![false, true, false],
        vec![false, true, false],
        vec![false, false, true],
        vec![false, false, true],
        vec![true, false, false],
    ];
    let alternatives = [[[0, 1, 1, 0, 1], [0, 1, 1, 1, 1]], [[0, 0, 1, 1, 1], [
        1, 0, 1, 1, 1,
    ]]]
    .map(|outcomes| outcomes.map(|draws| draws.map(amount)));
    let mut keys = Vec::new();
    for draws in alternatives {
        let cases = [
            FundingBoxProblem {
                lower: &draws[0],
                upper: &draws[0],
                obligations: &amounts(&[1, 1, 1]),
                eligible: &alpha,
            },
            FundingBoxProblem {
                lower: &draws[1],
                upper: &draws[1],
                obligations: &amounts(&[1, 1, 2]),
                eligible: &beta,
            },
        ];
        let problem = FundingFamilyProblem {
            capacities: &capacities,
            cases: &cases,
            exposure_limit: amount(4),
        };
        let witness = solve_funding_family_feasibility(problem, limits())
            .unwrap()
            .unwrap();
        assert_witness(problem, &witness);
        let mut resources = draws;
        for outcome in &mut resources {
            outcome[4] = outcome[4]
                .checked_sub(U256::ONE)
                .expect("each alternative draws a unit at source 4");
        }
        keys.push(
            FundingFamilyResourcePriority::from_canonical_resource_draws(
                &[&resources[0], &resources[1]],
                0,
                limits(),
            )
            .unwrap(),
        );
    }
    assert_eq!(keys[0].compare(&keys[1]).unwrap(), std::cmp::Ordering::Less);
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the lower and upper bounds, the
// obligations, the capacities and the exposure limits are U256 token amounts (D1), so the literal
// amounts widen.
#[test]
fn family_validation_precedes_infeasibility() {
    let eligible = vec![vec![true]];
    let valid = FundingBoxProblem {
        lower: &[U256::ZERO],
        upper: &[U256::ONE],
        obligations: &[U256::ONE],
        eligible: &eligible,
    };
    let malformed = FundingBoxProblem {
        lower: &[],
        ..valid
    };
    let cases = [valid, malformed];
    let problem = FundingFamilyProblem {
        capacities: &[U256::ZERO],
        cases: &cases,
        exposure_limit: U256::ZERO,
    };
    assert!(matches!(
        solve_funding_family_feasibility(problem, limits()),
        Err(FundingFamilyError::Search(
            FundingSearchError::InvalidProblem(FundingAssignmentError::InvalidDimensions)
        ))
    ));
    let cases = [valid];
    let problem = FundingFamilyProblem {
        capacities: &[U256::ONE],
        cases: &cases,
        exposure_limit: U256::ONE,
    };
    assert_eq!(
        solve_funding_family_feasibility(
            FundingFamilyProblem {
                cases: &[],
                ..problem
            },
            limits()
        ),
        Err(FundingFamilyError::EmptyCases)
    );
    assert_eq!(
        solve_funding_family_feasibility(
            FundingFamilyProblem {
                cases: &[valid, valid],
                ..problem
            },
            FundingFamilyLimits {
                case_cap: NonZeroUsize::new(1).unwrap(),
                ..limits()
            }
        ),
        Err(FundingFamilyError::TooManyCases)
    );
}

#[test]
fn parallel_family_searches_have_no_shared_mutable_funding_state() {
    std::thread::scope(|scope| {
        let jobs: Vec<_> = (0..4)
            .map(|_| {
                scope.spawn(family_search_does_not_reject_a_feasible_family_after_one_bad_witness)
            })
            .collect();
        for job in jobs {
            job.join().unwrap();
        }
    });
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the lower bounds, the
// obligations and the exposure limits are U256 token amounts (D1); the enumerated u64 values widen.
#[test]
fn family_exhaustive_two_source_two_outcome_domains() {
    for a in 0..=2 {
        for b in 0..=2 {
            for first in 0..=3 {
                for second in 0..=3 {
                    for mask in 0_u8..16 {
                        let alpha = vec![vec![mask & 1 != 0], vec![mask & 2 != 0]];
                        let beta = vec![vec![mask & 4 != 0], vec![mask & 8 != 0]];
                        let capacities = [amount(a), amount(b)];
                        let first_demand = [amount(first)];
                        let second_demand = [amount(second)];
                        let cases = [
                            FundingBoxProblem {
                                lower: &[U256::ZERO; 2],
                                upper: &capacities,
                                obligations: &first_demand,
                                eligible: &alpha,
                            },
                            FundingBoxProblem {
                                lower: &[U256::ZERO; 2],
                                upper: &capacities,
                                obligations: &second_demand,
                                eligible: &beta,
                            },
                        ];
                        for exposure_limit in (0..=4).map(amount) {
                            let problem = FundingFamilyProblem {
                                capacities: &capacities,
                                cases: &cases,
                                exposure_limit,
                            };
                            let result =
                                solve_funding_family_feasibility(problem, limits()).unwrap();
                            assert_eq!(result.is_some(), family_oracle(problem), "capacity={capacities:?}, demands={first},{second}, mask={mask}, exposure={exposure_limit}");
                            if let Some(witness) = result {
                                assert_witness(problem, &witness);
                            }
                        }
                    }
                }
            }
        }
    }
}

// Added by the dev merge of 2026-11-18 (DR-138 item 22): the lower-bound B site of the family
// search at the U256 maximum (design section 6.5). The first outcome must draw MAX from source 0
// and the second outcome must draw MAX from source 1, so the lower bounds of the root sum to
// MAX + MAX, above the U256 maximum. The search treats that sum as over the limit MAX, as the
// BigInt sum is, and returns no family before it computes a relaxed witness.
#[test]
fn exposure_sums_above_token_max_are_over_the_limit() {
    let capacities = [U256::MAX, U256::MAX];
    let eligible = vec![vec![true], vec![true]];
    let first_lower = [U256::MAX, U256::ZERO];
    let second_lower = [U256::ZERO, U256::MAX];
    let cases = [
        FundingBoxProblem {
            lower: &first_lower,
            upper: &capacities,
            obligations: &[U256::MAX],
            eligible: &eligible,
        },
        FundingBoxProblem {
            lower: &second_lower,
            upper: &capacities,
            obligations: &[U256::MAX],
            eligible: &eligible,
        },
    ];
    let problem = FundingFamilyProblem {
        capacities: &capacities,
        cases: &cases,
        exposure_limit: U256::MAX,
    };
    assert!(exact(first_lower[0]) + exact(second_lower[1]) > exact(problem.exposure_limit));
    assert_eq!(
        solve_funding_family_feasibility(problem, limits()),
        Ok(None)
    );
}

// Added by the dev merge of 2026-11-18 (DR-138 item 22, the ruling of 2026-11-24): the padded check
// and the hold total of a node (design section 7, behavior change 3, and its alternative). An
// accepted node reports the sum of its holds, not its padded total. A padded total above the limit,
// or above the U256 maximum, rejects the node. Holds that sum above the U256 maximum reject the node
// too, because their padded total is at least their sum. Their checked sum alone, which the search
// computed first before the ruling, fails with Overflow.
#[test]
fn accepted_hold_total_checks_the_padded_total_before_the_hold_total() {
    assert_eq!(
        accepted_hold_total(&amounts(&[1, 0]), &amounts(&[0, 2]), amount(3)),
        Ok(Some(amount(2)))
    );
    assert_eq!(
        accepted_hold_total(&amounts(&[2, 0]), &amounts(&[0, 2]), amount(3)),
        Ok(None)
    );
    assert_eq!(
        accepted_hold_total(&[U256::ZERO; 2], &[U256::MAX, U256::ZERO], U256::MAX),
        Ok(Some(U256::MAX))
    );
    assert_eq!(
        accepted_hold_total(
            &[U256::MAX, U256::ZERO],
            &[U256::ZERO, U256::ONE],
            U256::MAX
        ),
        Ok(None)
    );
    let full_width = [U256::MAX, U256::MAX];
    assert!(exact_sum(&full_width) > exact(U256::MAX));
    assert_eq!(sum(&full_width), Err(FundingSearchError::Overflow));
    assert_eq!(
        accepted_hold_total(&[U256::ZERO; 2], &full_width, U256::MAX),
        Ok(None)
    );
}

// Added by the dev merge of 2026-11-18 (DR-138 item 22, the ruling of 2026-11-24): over the whole
// token range, the padded check and the hold total of a node equal the exact BigInt decision
// (U256Settlement.hold_total_after_check_matches_exact). The check never fails. It accepts exactly
// when the BigInt padded total is at most the limit, and the hold total of an accepted node is the
// BigInt sum of its holds.
proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]
    #[test]
    fn accepted_hold_total_matches_the_exact_decision(
        node in (1_usize..=4).prop_flat_map(|n| (
            prop::collection::vec(token_amount(), n),
            prop::collection::vec(token_amount(), n),
        )),
        limit in token_amount(),
    ) {
        let (lower, holds) = node;
        let padded: BigInt = lower
            .iter()
            .zip(&holds)
            .map(|(lo, actual)| exact((*lo).max(*actual)))
            .sum();
        let expected = (padded <= exact(limit)).then(|| from_exact(&exact_sum(&holds)));
        prop_assert_eq!(accepted_hold_total(&lower, &holds, limit), Ok(expected));
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]
    #[test]
    fn family_feasibility_matches_complete_small_integer_oracle(
        data in (1_usize..4, 1_usize..4, 0_usize..3).prop_flat_map(|(n, k, m)| (
            Just((n, k, m)),
            prop::collection::vec(0_u64..3, n),
            prop::collection::vec(0_u64..3, k * m),
            prop::collection::vec(any::<bool>(), k * n * m),
            prop::collection::vec((0_u64..3, 0_u64..3), k * n),
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the exposure limit is a U256
            // token amount (D1); the small generated value widens below. It was: `0_u128..10,`
            0_u64..10,
        ))
    ) {
        let ((n, k, m), capacities, demands, edges, bounds, exposure_limit) = data;
        // Added by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the obligations
        // and the exposure limit are U256 token amounts (D1); the small generated values widen.
        let capacities: Vec<U256> = capacities.iter().copied().map(amount).collect();
        let demands: Vec<U256> = demands.iter().copied().map(amount).collect();
        let exposure_limit = amount(exposure_limit);
        let mut lower = Vec::new();
        let mut upper = Vec::new();
        let mut eligible = Vec::new();
        for o in 0..k {
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the lower bounds are U256
            // token amounts (D1); the small generated values widen. It was:
            // `lower.push((0..n).map(|i|
            // bounds[o*n+i].0.min(bounds[o*n+i].1)).collect::<Vec<_>>());`
            lower.push((0..n).map(|i| amount(bounds[o*n+i].0.min(bounds[o*n+i].1))).collect::<Vec<_>>());
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the upper bounds are U256
            // token amounts (D1); the small generated values widen. It was:
            // `upper.push((0..n).map(|i|
            // bounds[o*n+i].0.max(bounds[o*n+i].1)).collect::<Vec<_>>());`
            upper.push((0..n).map(|i| amount(bounds[o*n+i].0.max(bounds[o*n+i].1))).collect::<Vec<_>>());
            eligible.push((0..n).map(|i| edges[(o*n+i)*m..(o*n+i+1)*m].to_vec()).collect::<Vec<_>>());
        }
        let cases: Vec<_> = (0..k).map(|o| FundingBoxProblem { lower: &lower[o], upper: &upper[o], obligations: &demands[o*m..(o+1)*m], eligible: &eligible[o] }).collect();
        let problem = FundingFamilyProblem { capacities: &capacities, cases: &cases, exposure_limit };
        let result = solve_funding_family_feasibility(problem, limits()).unwrap();
        prop_assert_eq!(result.is_some(), family_oracle(problem));
        if let Some(witness) = &result { assert_witness(problem, witness); }
        let reversed: Vec<_> = cases.iter().rev().copied().collect();
        let reordered = solve_funding_family_feasibility(FundingFamilyProblem { cases: &reversed, ..problem }, limits()).unwrap();
        prop_assert_eq!(result.is_some(), reordered.is_some());
        let reversed_capacities: Vec<_> = capacities.iter().rev().copied().collect();
        let reversed_lower: Vec<Vec<_>> = lower.iter().map(|row| row.iter().rev().copied().collect()).collect();
        let reversed_upper: Vec<Vec<_>> = upper.iter().map(|row| row.iter().rev().copied().collect()).collect();
        let reversed_edges: Vec<Vec<_>> = eligible.iter().map(|rows| rows.iter().rev().cloned().collect()).collect();
        let source_permuted: Vec<_> = (0..k).map(|o| FundingBoxProblem {
            lower: &reversed_lower[o], upper: &reversed_upper[o], obligations: &demands[o*m..(o+1)*m], eligible: &reversed_edges[o],
        }).collect();
        let permuted_problem = FundingFamilyProblem { capacities: &reversed_capacities, cases: &source_permuted, exposure_limit };
        let permuted = solve_funding_family_feasibility(permuted_problem, limits()).unwrap();
        prop_assert_eq!(result.is_some(), permuted.is_some());
        if let Some(witness) = &permuted { assert_witness(permuted_problem, witness); }
    }
}
