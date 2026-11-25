use proptest::prelude::*;

use super::*;
// Added by the dev merge of 2026-11-18 (DR-138 item 22): the token-amount test helpers.
use crate::rust::interpreter::accounting::test_support::{amount, amounts};

fn limits(query: FundingCellQuery<'_>) -> FundingSearchLimits {
    FundingSearchLimits {
        source_cap: NonZeroUsize::new(query.exact.capacities.len().max(1)).unwrap(),
        obligation_cap: NonZeroUsize::new(query.exact.obligations.len().max(1)).unwrap(),
    }
}

fn oracle(query: FundingCellQuery<'_>, rows: &mut [u64], columns: &mut [u64], cell: u64) -> bool {
    let Some(j) = columns.iter().position(|amount| *amount > 0) else {
        return rows.iter().all(|amount| *amount == 0);
    };
    columns[j] -= 1;
    for i in 0..rows.len() {
        let bounded = i == query.source && j == query.obligation;
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the bound is a U256 token amount
        // (D1); the unit oracle still counts the cell in u64. It was: `if rows[i] == 0 ||
        // !query.exact.eligible[i][j] || (bounded && cell == query.maximum) {`
        if rows[i] == 0
            || !query.exact.eligible[i][j]
            || (bounded && U256::from_u64(cell) == query.maximum)
        {
            continue;
        }
        rows[i] -= 1;
        let found = oracle(query, rows, columns, cell + u64::from(bounded));
        rows[i] += 1;
        if found {
            columns[j] += 1;
            return true;
        }
    }
    columns[j] += 1;
    false
}

fn validate(query: FundingCellQuery<'_>, result: FundingFeasibility) -> bool {
    match result {
        FundingFeasibility::Feasible { assignment, totals } => {
            assert_eq!(assignment.len(), query.exact.capacities.len());
            assert_eq!(totals.source_debits(), query.exact.capacities);
            assert_eq!(
                query.exact.check_assignment(&assignment, limits(query)),
                Ok(totals)
            );
            assert!(assignment[query.source][query.obligation] <= query.maximum);
            true
        }
        FundingFeasibility::Infeasible {
            selected_obligations,
        } => {
            assert!(
                check_funding_cell_deficit(query, &selected_obligations, limits(query)).unwrap()
            );
            false
        }
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the obligations [2,
// 2] and the bounds are U256 token amounts (D1), so the literal amounts widen, and the bounds add
// the U256 maximum to 0, 1, 2 and 2^64 - 1 (design section 6.2).
#[test]
fn entry_bounds_preserve_wallet_totals_without_forcing_exact_entry_amounts() {
    let problem = FundingMinimaxProblem {
        capacities: &amounts(&[2, 2]),
        obligations: &amounts(&[2, 2]),
        eligible: &[vec![true, true], vec![true, true]],
    };
    for source in 0..2 {
        for obligation in 0..2 {
            for maximum in [
                U256::ZERO,
                U256::ONE,
                amount(2),
                amount(u64::MAX),
                U256::MAX,
            ] {
                let query = FundingCellQuery {
                    exact: problem,
                    source,
                    obligation,
                    maximum,
                };
                assert!(validate(
                    query,
                    solve_funding_cell_bound(query, limits(query)).unwrap()
                ));
            }
        }
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the obligations [2,
// 2] and the bounds 1 and 2 are U256 token amounts (D1), so the literal amounts widen.
#[test]
fn a_deficit_is_bound_to_the_exact_entry_and_does_not_relax_eligibility() {
    let problem = FundingMinimaxProblem {
        capacities: &amounts(&[2, 2]),
        obligations: &amounts(&[2, 2]),
        eligible: &[vec![true, false], vec![false, true]],
    };
    let query = FundingCellQuery {
        exact: problem,
        source: 0,
        obligation: 0,
        maximum: U256::ONE,
    };
    let FundingFeasibility::Infeasible {
        selected_obligations,
    } = solve_funding_cell_bound(query, limits(query)).unwrap()
    else {
        panic!("the diagonal entry requires two units");
    };
    assert!(check_funding_cell_deficit(query, &selected_obligations, limits(query)).unwrap());
    for alternative in [FundingCellQuery { source: 1, ..query }, FundingCellQuery {
        maximum: amount(2),
        ..query
    }] {
        assert!(!check_funding_cell_deficit(
            alternative,
            &selected_obligations,
            limits(alternative)
        )
        .unwrap());
        assert!(validate(
            alternative,
            solve_funding_cell_bound(alternative, limits(alternative)).unwrap()
        ));
    }
    assert_eq!(
        check_funding_cell_deficit(query, &[], limits(query)),
        Err(FundingAssignmentError::InvalidDimensions.into())
    );
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the obligations and the
// bounds are U256 token amounts (D1). The enumerated u64 values widen for the solver, and the unit
// oracle gets the u64 values.
#[test]
fn exhaustive_balanced_graphs_match_the_complete_entry_bound_oracle() {
    let mut queries = 0;
    for mask in 0..16 {
        let eligible = [vec![mask & 1 != 0, mask & 2 != 0], vec![
            mask & 4 != 0,
            mask & 8 != 0,
        ]];
        for c0 in 0..=2 {
            for c1 in 0..=2 {
                for q0 in 0..=2 {
                    for q1 in 0..=2 {
                        if c0 + c1 != q0 + q1 {
                            continue;
                        }
                        let problem = FundingMinimaxProblem {
                            capacities: &amounts(&[c0, c1]),
                            obligations: &amounts(&[q0, q1]),
                            eligible: &eligible,
                        };
                        for source in 0..2 {
                            for obligation in 0..2 {
                                for maximum in 0..=2 {
                                    let query = FundingCellQuery {
                                        exact: problem,
                                        source,
                                        obligation,
                                        maximum: U256::from_u64(maximum),
                                    };
                                    let expected = oracle(query, &mut [c0, c1], &mut [q0, q1], 0);
                                    let actual =
                                        solve_funding_cell_bound(query, limits(query)).unwrap();
                                    assert_eq!(validate(query, actual), expected, "{query:?}");
                                    queries += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    assert_eq!(queries, 3648);
}

#[test]
fn wide_totals_and_arbitrary_cohorts_do_not_create_an_extra_wallet() {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the obligations and
    // the bounds are U256 token amounts (D1). The wide cases run at the old maximum, 2^64 - 1, and
    // at the U256 maximum (design section 6.2).
    // for count in [1, 2, 3, 64, 65, 129] {
    //     let mut capacity = vec![0; count];
    //     capacity[count - 1] = u64::MAX;
    //     let eligible = vec![vec![true; 2]; count];
    //     let problem = FundingMinimaxProblem {
    //         capacities: &capacity,
    //         obligations: &[u64::MAX - 1, 1],
    //         eligible: &eligible,
    //     };
    //     for maximum in [u64::MAX - 2, u64::MAX - 1, u64::MAX] {
    //         let query = FundingCellQuery {
    //             exact: problem,
    //             source: count - 1,
    //             obligation: 0,
    //             maximum,
    //         };
    //         let result = solve_funding_cell_bound(query, limits(query)).unwrap();
    //         assert_eq!(validate(query, result), maximum >= u64::MAX - 1);
    //     }
    // }
    for top in [U256::from_u64(u64::MAX), U256::MAX] {
        let below = |distance: u64| {
            top.checked_sub(U256::from_u64(distance))
                .expect("the top exceeds the distance")
        };
        for count in [1, 2, 3, 64, 65, 129] {
            let mut capacity = vec![U256::ZERO; count];
            capacity[count - 1] = top;
            let eligible = vec![vec![true; 2]; count];
            let problem = FundingMinimaxProblem {
                capacities: &capacity,
                obligations: &[below(1), U256::ONE],
                eligible: &eligible,
            };
            for maximum in [below(2), below(1), top] {
                let query = FundingCellQuery {
                    exact: problem,
                    source: count - 1,
                    obligation: 0,
                    maximum,
                };
                let result = solve_funding_cell_bound(query, limits(query)).unwrap();
                assert_eq!(validate(query, result), maximum >= below(1));
            }
        }
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the obligations and the
// bound are U256 token amounts (D1), so the literal amounts 0, 1 and 2 widen, and the overflow case
// moves to the U256 maximum (design section 6.3). At the old maximum,
// `u64_boundary_totals_are_compared_exactly` checks the old overflow case.
#[test]
fn malformed_inputs_and_nonexact_contributions_are_errors_not_deficits() {
    let problem = FundingMinimaxProblem {
        capacities: &[U256::ONE],
        obligations: &[U256::ONE],
        eligible: &[vec![true]],
    };
    let query = FundingCellQuery {
        exact: problem,
        source: 0,
        obligation: 0,
        maximum: U256::ZERO,
    };
    for altered in [FundingCellQuery { source: 1, ..query }, FundingCellQuery {
        obligation: usize::MAX,
        ..query
    }] {
        assert_eq!(
            solve_funding_cell_bound(altered, limits(altered)),
            Err(FundingSearchError::InvalidAssignmentCell)
        );
    }
    let wrong = FundingCellQuery {
        exact: FundingMinimaxProblem {
            capacities: &[amount(2)],
            ..problem
        },
        ..query
    };
    assert_eq!(
        solve_funding_cell_bound(wrong, limits(wrong)),
        Err(FundingSearchError::UnequalFundingTotals)
    );
    let wrong = FundingCellQuery {
        exact: FundingMinimaxProblem {
            eligible: &[vec![]],
            ..problem
        },
        ..query
    };
    assert_eq!(
        solve_funding_cell_bound(wrong, limits(wrong)),
        Err(FundingAssignmentError::InvalidDimensions.into())
    );
    let wrong = FundingCellQuery {
        exact: FundingMinimaxProblem {
            capacities: &[U256::MAX, U256::ONE],
            obligations: &[U256::MAX],
            eligible: &[vec![true], vec![true]],
        },
        ..query
    };
    assert_eq!(
        solve_funding_cell_bound(wrong, limits(wrong)),
        Err(FundingAssignmentError::Overflow.into())
    );
}

// Added by the dev merge of 2026-11-18 (DR-138 item 22): at the old maximum, 2^64 - 1, the
// contribution total 2^64 is an ordinary value now (design section 6.3). The solver compares it
// exactly with the demand: unequal totals are refused, and equal totals give a valid bounded
// assignment.
#[test]
fn u64_boundary_totals_are_compared_exactly() {
    let top = amount(u64::MAX);
    let unequal = FundingCellQuery {
        exact: FundingMinimaxProblem {
            capacities: &[top, U256::ONE],
            obligations: &[top],
            eligible: &[vec![true], vec![true]],
        },
        source: 0,
        obligation: 0,
        maximum: top,
    };
    assert_eq!(
        solve_funding_cell_bound(unequal, limits(unequal)),
        Err(FundingSearchError::UnequalFundingTotals)
    );
    let equal = FundingCellQuery {
        exact: FundingMinimaxProblem {
            capacities: &[top, U256::ONE],
            obligations: &[top, U256::ONE],
            eligible: &[vec![true, true], vec![true, true]],
        },
        source: 0,
        obligation: 0,
        maximum: top,
    };
    assert!(validate(
        equal,
        solve_funding_cell_bound(equal, limits(equal)).expect("the totals are equal")
    ));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn generated_exact_graphs_and_relabelings_match_the_assignment_oracle(
        sources in 1_usize..4, obligations in 1_usize..3,
        entries in prop::collection::vec(0_u64..2, 6),
        edges in prop::collection::vec(any::<bool>(), 6),
        source_index in any::<usize>(), obligation_index in any::<usize>(), maximum in 0_u64..5,
    ) {
        let eligible: Vec<Vec<_>> = (0..sources).map(|i| (0..obligations).map(|j| edges[i * 2 + j]).collect()).collect();
        let assignment: Vec<Vec<_>> = (0..sources).map(|i| (0..obligations).map(|j| if eligible[i][j] { entries[i * 2 + j] } else { 0 }).collect()).collect();
        let capacities: Vec<u64> = assignment.iter().map(|row| row.iter().sum()).collect();
        let demand: Vec<u64> = (0..obligations).map(|j| assignment.iter().map(|row| row[j]).sum()).collect();
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the obligations
        // and the bound are U256 token amounts (D1). The small generated u64 values widen for the
        // solver, and the unit oracle gets the u64 values.
        // let problem = FundingMinimaxProblem { capacities: &capacities, obligations: &demand, eligible: &eligible };
        // let query = FundingCellQuery { exact: problem, source: source_index % sources, obligation: obligation_index % obligations, maximum };
        // let expected = oracle(query, &mut capacities.clone(), &mut demand.clone(), 0);
        // let result = solve_funding_cell_bound(query, limits(query)).unwrap();
        // prop_assert_eq!(validate(query, result), expected);
        // let reversed_capacity: Vec<_> = capacities.iter().rev().copied().collect();
        // let reversed_demand: Vec<_> = demand.iter().rev().copied().collect();
        // let reversed_edges: Vec<Vec<_>> = eligible.iter().rev().map(|row| row.iter().rev().copied().collect()).collect();
        // let reversed = FundingCellQuery {
        //     exact: FundingMinimaxProblem { capacities: &reversed_capacity, obligations: &reversed_demand, eligible: &reversed_edges },
        //     source: sources - 1 - query.source, obligation: obligations - 1 - query.obligation, maximum,
        // };
        let wide_capacities = amounts(&capacities);
        let wide_demand = amounts(&demand);
        let problem = FundingMinimaxProblem { capacities: &wide_capacities, obligations: &wide_demand, eligible: &eligible };
        let query = FundingCellQuery { exact: problem, source: source_index % sources, obligation: obligation_index % obligations, maximum: U256::from_u64(maximum) };
        let expected = oracle(query, &mut capacities.clone(), &mut demand.clone(), 0);
        let result = solve_funding_cell_bound(query, limits(query)).unwrap();
        prop_assert_eq!(validate(query, result), expected);
        let reversed_capacity: Vec<_> = wide_capacities.iter().rev().copied().collect();
        let reversed_demand: Vec<_> = wide_demand.iter().rev().copied().collect();
        let reversed_edges: Vec<Vec<_>> = eligible.iter().rev().map(|row| row.iter().rev().copied().collect()).collect();
        let reversed = FundingCellQuery {
            exact: FundingMinimaxProblem { capacities: &reversed_capacity, obligations: &reversed_demand, eligible: &reversed_edges },
            source: sources - 1 - query.source, obligation: obligations - 1 - query.obligation, maximum: query.maximum,
        };
        let result = solve_funding_cell_bound(reversed, limits(reversed)).unwrap();
        prop_assert_eq!(validate(reversed, result), expected);
    }
}
