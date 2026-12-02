use std::num::NonZeroUsize;

// Added by the dev merge of 2026-11-18 (DR-138 item 22): the BigInt references.
use num_bigint::BigInt;
use proptest::prelude::*;

use super::*;
use crate::rust::interpreter::accounting::monetary_allocation::FundingSearchLimits;
// Added by the dev merge of 2026-11-18 (DR-138 item 22): the token-amount test helpers.
use crate::rust::interpreter::accounting::test_support::{
    amount, amount_rows, amounts, exact, small_amount,
};

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the cells, the draws and the fee debits
// are U256 token amounts (D1).
// #[derive(Clone, Debug, PartialEq, Eq)]
// struct Candidate {
//     resources: Vec<Vec<u64>>,
//     draws: Vec<u64>,
//     fee: Vec<u64>,
// }
#[derive(Clone, Debug, PartialEq, Eq)]
struct Candidate {
    resources: Vec<Vec<U256>>,
    draws: Vec<U256>,
    fee: Vec<U256>,
}

fn limits() -> FundingFamilyLimits {
    FundingFamilyLimits {
        search: FundingSearchLimits {
            source_cap: NonZeroUsize::new(129).unwrap(),
            obligation_cap: NonZeroUsize::new(16).unwrap(),
        },
        case_cap: NonZeroUsize::new(16).unwrap(),
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the common capacities are U256 token
// amounts (D1). It was: `fn candidates(problem: FundingOutcomeProblem<'_>, capacities: &[u64]) ->
// Vec<Candidate> {`
fn candidates(problem: FundingOutcomeProblem<'_>, capacities: &[U256]) -> Vec<Candidate> {
    fn visit(
        problem: FundingOutcomeProblem<'_>,
        cell: usize,
        available: &mut [u64],
        remaining: &mut [u64],
        matrix: &mut [Vec<u64>],
        output: &mut Vec<Candidate>,
    ) {
        if cell == available.len() * remaining.len() {
            if remaining.iter().any(|x| *x != 0) {
                return;
            }
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the candidates hold U256
            // token amounts (D1); the u64 unit counts widen. It was: `let draws: Vec<_> =
            // matrix.iter().map(|row| row.iter().sum()).collect();`
            let draws: Vec<U256> = matrix.iter().map(|row| amount(row.iter().sum())).collect();
            if let Some(allowed) = problem.unit_fee_eligible {
                for payer in 0..available.len() {
                    if allowed[payer] && available[payer] > 0 {
                        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the fee debits
                        // are U256 token amounts (D1). It was: `let mut fee = vec![0;
                        // available.len()];`
                        let mut fee = vec![U256::ZERO; available.len()];
                        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the fee debits
                        // are U256 token amounts (D1). It was: `fee[payer] = 1;`
                        fee[payer] = U256::ONE;
                        output.push(Candidate {
                            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the cells
                            // are U256 token amounts (D1); the u64 unit counts widen. It was:
                            // `resources: matrix.to_vec(),`
                            resources: amount_rows(matrix),
                            draws: draws.clone(),
                            fee,
                        });
                    }
                }
            } else {
                output.push(Candidate {
                    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the cells are U256
                    // token amounts (D1); the u64 unit counts widen. It was: `resources:
                    // matrix.to_vec(),`
                    resources: amount_rows(matrix),
                    draws,
                    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the fee debits are
                    // U256 token amounts (D1). It was: `fee: vec![0; available.len()],`
                    fee: vec![U256::ZERO; available.len()],
                });
            }
            return;
        }
        let i = cell / remaining.len();
        let j = cell % remaining.len();
        let cap = if problem.resources.eligible[i][j] {
            available[i].min(remaining[j])
        } else {
            0
        };
        for amount in 0..=cap {
            available[i] -= amount;
            remaining[j] -= amount;
            matrix[i][j] = amount;
            visit(problem, cell + 1, available, remaining, matrix, output);
            available[i] += amount;
            remaining[j] += amount;
        }
        matrix[i][j] = 0;
    }
    let mut output = Vec::new();
    let mut available: Vec<_> = capacities
        .iter()
        .zip(problem.resources.capacities)
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities are U256 token
        // amounts (D1); the unit enumeration narrows the small test amounts. It was: `.map(|(a, b)|
        // (*a).min(*b))`
        .map(|(a, b)| small_amount((*a).min(*b)))
        .collect();
    visit(
        problem,
        0,
        &mut available,
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the obligations are U256 token
        // amounts (D1); the unit enumeration narrows the small test amounts. It was: `&mut
        // problem.resources.obligations.to_vec(),`
        &mut problem
            .resources
            .obligations
            .iter()
            .copied()
            .map(small_amount)
            .collect::<Vec<_>>(),
        &mut vec![vec![0; problem.resources.obligations.len()]; capacities.len()],
        &mut output,
    );
    output
}

fn ordered(
    left: &[Candidate],
    right: &[Candidate],
    resource_cursor: usize,
    fee_cursor: usize,
) -> Ordering {
    for (lhs, rhs) in left.iter().zip(right) {
        let mut a = lhs.draws.clone();
        let mut b = rhs.draws.clone();
        a.sort_unstable_by(|a, b| b.cmp(a));
        b.sort_unstable_by(|a, b| b.cmp(a));
        if a != b {
            return a.cmp(&b);
        }
    }
    for (lhs, rhs) in left.iter().zip(right) {
        for offset in 0..lhs.draws.len() {
            let i = (resource_cursor + offset) % lhs.draws.len();
            if lhs.draws[i] != rhs.draws[i] {
                return rhs.draws[i].cmp(&lhs.draws[i]);
            }
        }
    }
    for (lhs, rhs) in left.iter().zip(right) {
        for offset in 0..lhs.fee.len() {
            let i = (fee_cursor + offset) % lhs.fee.len();
            if lhs.fee[i] != rhs.fee[i] {
                return rhs.fee[i].cmp(&lhs.fee[i]);
            }
        }
    }
    for (lhs, rhs) in left.iter().zip(right) {
        if lhs.resources != rhs.resources {
            return lhs.resources.cmp(&rhs.resources);
        }
    }
    Ordering::Equal
}

fn oracle(problem: FundingFamilyOptimizationProblem<'_>) -> Option<Vec<Candidate>> {
    fn visit(
        problem: FundingFamilyOptimizationProblem<'_>,
        alternatives: &[Vec<Candidate>],
        selected: &mut Vec<Candidate>,
        best: &mut Option<Vec<Candidate>>,
    ) {
        if selected.len() == alternatives.len() {
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the holds of the oracle are
            // exact BigInt values instead of u64 values (D1, design section 6.4). It was: `let mut
            // holds = vec![0_u64; problem.capacities.len()];`
            let mut holds = vec![BigInt::from(0_u8); problem.capacities.len()];
            for outcome in selected.iter() {
                for (i, hold) in holds.iter_mut().enumerate() {
                    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the draws and the
                    // fees are U256 token amounts (D1), so each debit is an exact BigInt sum. It
                    // was: `*hold = (*hold).max(outcome.draws[i] + outcome.fee[i]);`
                    *hold = hold
                        .clone()
                        .max(exact(outcome.draws[i]) + exact(outcome.fee[i]));
                }
            }
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the exposure limit is a U256
            // token amount (D1); the holds sum as a BigInt value instead of a u128 value (design
            // section 6.4, line 147). It was: `if holds.iter().map(|x|
            // u128::from(*x)).sum::<u128>() > problem.exposure_limit {`
            if holds.iter().sum::<BigInt>() > exact(problem.exposure_limit) {
                return;
            }
            if best.as_ref().is_none_or(|current| {
                ordered(
                    selected,
                    current,
                    problem.resource_cursor,
                    problem.fee_cursor,
                ) == Ordering::Less
            }) {
                *best = Some(selected.clone());
            }
            return;
        }
        for candidate in &alternatives[selected.len()] {
            selected.push(candidate.clone());
            visit(problem, alternatives, selected, best);
            selected.pop();
        }
    }
    let alternatives: Vec<_> = problem
        .outcomes
        .iter()
        .map(|outcome| candidates(*outcome, problem.capacities))
        .collect();
    let mut best = None;
    visit(problem, &alternatives, &mut Vec::new(), &mut best);
    best
}

fn assert_oracle(problem: FundingFamilyOptimizationProblem<'_>) {
    let expected = oracle(problem);
    let actual = optimize_funding_family(problem, limits()).unwrap();
    assert_eq!(actual.is_some(), expected.is_some());
    if let (Some(actual), Some(expected)) = (actual, expected) {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the reference holds are exact
        // BigInt values (D1, design section 6.4). It was: `let mut holds = vec![0;
        // problem.capacities.len()];`
        let mut holds = vec![BigInt::from(0_u8); problem.capacities.len()];
        for (selected, expected) in actual.outcomes().iter().zip(expected) {
            assert_eq!(selected.resources(), expected.resources);
            assert_eq!(selected.resource_totals().source_debits(), expected.draws);
            assert_eq!(selected.fee_debits(), expected.fee);
            for (i, hold) in holds.iter_mut().enumerate() {
                // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the draws and the fees
                // are U256 token amounts (D1), so each debit is an exact BigInt sum. It was: `*hold
                // = (*hold).max(expected.draws[i] + expected.fee[i]);`
                *hold = hold
                    .clone()
                    .max(exact(expected.draws[i]) + exact(expected.fee[i]));
            }
        }
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the allocated holds and the hold
        // total are U256 token amounts (D1); they are compared with the exact BigInt holds and
        // their BigInt sum instead of the u128 sum (design section 6.4, line 195).
        // assert_eq!(actual.holds(), holds);
        // assert_eq!(
        //     actual.total_held(),
        //     holds.iter().map(|x| u128::from(*x)).sum::<u128>()
        // );
        assert_eq!(
            actual
                .holds()
                .iter()
                .map(|held| exact(*held))
                .collect::<Vec<_>>(),
            holds
        );
        assert_eq!(exact(actual.total_held()), holds.iter().sum::<BigInt>());
        assert!(actual.total_held() <= problem.exposure_limit);
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities [2, 2, 2, 2, 1], the
// obligations [1, 1] and [1, 2], the exposure limit 4, the holds and the debits are U256 token
// amounts (D1), so the literal amounts widen.
#[test]
fn family_optimizer_selects_the_approved_five_source_family() {
    let capacities = amounts(&[2, 2, 2, 2, 1]);
    let alpha = vec![
        vec![false, false],
        vec![true, false],
        vec![true, true],
        vec![true, false],
        vec![false, false],
    ];
    let beta = vec![
        vec![true, false],
        vec![true, false],
        vec![false, true],
        vec![false, true],
        vec![false, false],
    ];
    let fee = [false, false, false, false, true];
    let outcomes = [
        FundingOutcomeProblem {
            resources: FundingMinimaxProblem {
                capacities: &capacities,
                obligations: &amounts(&[1, 1]),
                eligible: &alpha,
            },
            unit_fee_eligible: Some(&fee),
        },
        FundingOutcomeProblem {
            resources: FundingMinimaxProblem {
                capacities: &capacities,
                obligations: &amounts(&[1, 2]),
                eligible: &beta,
            },
            unit_fee_eligible: Some(&fee),
        },
    ];
    let problem = FundingFamilyOptimizationProblem {
        capacities: &capacities,
        outcomes: &outcomes,
        exposure_limit: amount(4),
        resource_cursor: 0,
        fee_cursor: 0,
    };
    let selected = optimize_funding_family(problem, limits()).unwrap().unwrap();
    assert_eq!(selected.holds(), amounts(&[0, 1, 1, 1, 1]));
    assert_eq!(
        selected.outcomes()[0].resource_totals().source_debits(),
        amounts(&[0, 1, 1, 0, 0])
    );
    assert_eq!(
        selected.outcomes()[1].resource_totals().source_debits(),
        amounts(&[0, 1, 1, 1, 0])
    );
    assert_oracle(problem);
    assert_oracle(FundingFamilyOptimizationProblem {
        outcomes: &[outcomes[1], outcomes[0]],
        ..problem
    });
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities [1, 1], the obligations
// [1] and the exposure limits 1 and 2 are U256 token amounts (D1), so the literal amounts widen.
#[test]
fn family_optimizer_checks_every_small_two_source_fee_pattern() {
    let capacities = [U256::ONE; 2];
    for mask in 0_u8..16 {
        let a = vec![vec![mask & 1 != 0], vec![mask & 2 != 0]];
        let b = vec![vec![mask & 4 != 0], vec![mask & 8 != 0]];
        for fees in 0_u8..16 {
            let fa = [fees & 1 != 0, fees & 2 != 0];
            let fb = [fees & 4 != 0, fees & 8 != 0];
            let outcomes = [
                FundingOutcomeProblem {
                    resources: FundingMinimaxProblem {
                        capacities: &capacities,
                        obligations: &[U256::ONE],
                        eligible: &a,
                    },
                    unit_fee_eligible: Some(&fa),
                },
                FundingOutcomeProblem {
                    resources: FundingMinimaxProblem {
                        capacities: &capacities,
                        obligations: &[U256::ONE],
                        eligible: &b,
                    },
                    unit_fee_eligible: Some(&fb),
                },
            ];
            for resource_cursor in 0..2 {
                for fee_cursor in 0..2 {
                    for exposure_limit in (1..=2).map(amount) {
                        assert_oracle(FundingFamilyOptimizationProblem {
                            capacities: &capacities,
                            outcomes: &outcomes,
                            exposure_limit,
                            resource_cursor,
                            fee_cursor,
                        });
                    }
                }
            }
        }
    }
}

#[test]
fn family_optimizer_handles_zero_charges_wide_amounts_and_many_sources() {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the obligations, the
    // exposure limits, the debits and the hold totals are U256 token amounts (D1). The wide amounts
    // run at the old maximum, 2^64 - 1, and at the U256 maximum, since "wide" now means 256 bits
    // (design section 6.6); the old `u128::from(u64::MAX)` limit and total become the maximum of
    // each pass (design section 6.2).
    // for n in [1, 3, 65, 129] {
    //     let capacities = vec![u64::MAX; n];
    //     let eligible = vec![vec![true]; n];
    //     let fee = vec![true; n];
    //     let outcomes = [FundingOutcomeProblem {
    //         resources: FundingMinimaxProblem {
    //             capacities: &capacities,
    //             obligations: &[1],
    //             eligible: &eligible,
    //         },
    //         unit_fee_eligible: Some(&fee),
    //     }];
    //     let problem = FundingFamilyOptimizationProblem {
    //         capacities: &capacities,
    //         outcomes: &outcomes,
    //         exposure_limit: 2,
    //         resource_cursor: n - 1,
    //         fee_cursor: 0,
    //     };
    //     let selected = optimize_funding_family(problem, limits()).unwrap().unwrap();
    //     assert_eq!(selected.total_held(), 2);
    //     assert_eq!(
    //         selected.outcomes()[0].resource_totals().source_debits()[n - 1],
    //         1
    //     );
    // }
    // let eligible = vec![vec![true]];
    // let outcomes = [FundingOutcomeProblem {
    //     resources: FundingMinimaxProblem {
    //         capacities: &[u64::MAX],
    //         obligations: &[u64::MAX],
    //         eligible: &eligible,
    //     },
    //     unit_fee_eligible: None,
    // }];
    // let problem = FundingFamilyOptimizationProblem {
    //     capacities: &[u64::MAX],
    //     outcomes: &outcomes,
    //     exposure_limit: u128::from(u64::MAX),
    //     resource_cursor: 0,
    //     fee_cursor: 0,
    // };
    // assert_eq!(
    //     optimize_funding_family(problem, limits())
    //         .unwrap()
    //         .unwrap()
    //         .total_held(),
    //     u128::from(u64::MAX)
    // );
    // let outcomes = [FundingOutcomeProblem {
    //     resources: FundingMinimaxProblem {
    //         obligations: &[0],
    //         ..outcomes[0].resources
    //     },
    //     unit_fee_eligible: None,
    // }];
    // assert_oracle(FundingFamilyOptimizationProblem {
    //     capacities: &[1],
    //     outcomes: &outcomes,
    //     exposure_limit: 0,
    //     ..problem
    // });
    for top in [amount(u64::MAX), U256::MAX] {
        for n in [1, 3, 65, 129] {
            let capacities = vec![top; n];
            let eligible = vec![vec![true]; n];
            let fee = vec![true; n];
            let outcomes = [FundingOutcomeProblem {
                resources: FundingMinimaxProblem {
                    capacities: &capacities,
                    obligations: &[U256::ONE],
                    eligible: &eligible,
                },
                unit_fee_eligible: Some(&fee),
            }];
            let problem = FundingFamilyOptimizationProblem {
                capacities: &capacities,
                outcomes: &outcomes,
                exposure_limit: amount(2),
                resource_cursor: n - 1,
                fee_cursor: 0,
            };
            let selected = optimize_funding_family(problem, limits()).unwrap().unwrap();
            assert_eq!(selected.total_held(), amount(2));
            assert_eq!(
                selected.outcomes()[0].resource_totals().source_debits()[n - 1],
                U256::ONE
            );
        }
        let eligible = vec![vec![true]];
        let outcomes = [FundingOutcomeProblem {
            resources: FundingMinimaxProblem {
                capacities: &[top],
                obligations: &[top],
                eligible: &eligible,
            },
            unit_fee_eligible: None,
        }];
        let problem = FundingFamilyOptimizationProblem {
            capacities: &[top],
            outcomes: &outcomes,
            exposure_limit: top,
            resource_cursor: 0,
            fee_cursor: 0,
        };
        assert_eq!(
            optimize_funding_family(problem, limits())
                .unwrap()
                .unwrap()
                .total_held(),
            top
        );
        let outcomes = [FundingOutcomeProblem {
            resources: FundingMinimaxProblem {
                obligations: &[U256::ZERO],
                ..outcomes[0].resources
            },
            unit_fee_eligible: None,
        }];
        assert_oracle(FundingFamilyOptimizationProblem {
            capacities: &[U256::ONE],
            outcomes: &outcomes,
            exposure_limit: U256::ZERO,
            ..problem
        });
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the obligation and the
// exposure limit are U256 token amounts (D1), so the literal amounts widen.
#[test]
fn family_optimizer_validates_all_inputs_before_reporting_infeasibility() {
    let eligible = vec![vec![true]];
    let valid = FundingOutcomeProblem {
        resources: FundingMinimaxProblem {
            capacities: &[U256::ONE],
            obligations: &[U256::ONE],
            eligible: &eligible,
        },
        unit_fee_eligible: None,
    };
    let malformed = FundingOutcomeProblem {
        unit_fee_eligible: Some(&[]),
        ..valid
    };
    let problem = FundingFamilyOptimizationProblem {
        capacities: &[U256::ZERO],
        outcomes: &[valid, malformed],
        exposure_limit: U256::ZERO,
        resource_cursor: 0,
        fee_cursor: 0,
    };
    assert!(matches!(
        optimize_funding_family(problem, limits()),
        Err(FundingFamilyError::Search(
            FundingSearchError::InvalidProblem(FundingAssignmentError::InvalidDimensions)
        ))
    ));
    assert!(matches!(
        optimize_funding_family(
            FundingFamilyOptimizationProblem {
                outcomes: &[valid],
                ..problem
            },
            limits(),
        ),
        Ok(None)
    ));
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the obligation 2^40
// and the exposure limit 2^40 - 1 are U256 token amounts (D1); the limit uses `U256::from_u128`
// (design section 6.2, line 424).
#[test]
fn family_optimizer_reports_no_allocation_when_a_charge_exceeds_the_exposure() {
    let capacities = [amount(1_u64 << 40), amount(1_u64 << 40)];
    let eligible = [vec![true], vec![true]];
    let outcomes = [FundingOutcomeProblem {
        resources: FundingMinimaxProblem {
            capacities: &capacities,
            obligations: &[amount(1_u64 << 40)],
            eligible: &eligible,
        },
        unit_fee_eligible: None,
    }];
    let problem = FundingFamilyOptimizationProblem {
        capacities: &capacities,
        outcomes: &outcomes,
        exposure_limit: U256::from_u128((1_u128 << 40) - 1),
        resource_cursor: 0,
        fee_cursor: 0,
    };
    let result = optimize_funding_family(problem, limits());
    assert!(matches!(result, Ok(None)), "{result:?}");
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities [2, 2], the obligation
// [1], the exposure limit 2, the holds, the cells and the fee debits are U256 token amounts (D1),
// so the literal amounts widen.
#[test]
fn family_verifier_rejects_altered_and_feasible_noncanonical_proposals() {
    let capacities = amounts(&[2, 2]);
    let eligible = vec![vec![true], vec![true]];
    let outcomes = [FundingOutcomeProblem {
        resources: FundingMinimaxProblem {
            capacities: &capacities,
            obligations: &[U256::ONE],
            eligible: &eligible,
        },
        unit_fee_eligible: Some(&[false, true]),
    }];
    let problem = FundingFamilyOptimizationProblem {
        capacities: &capacities,
        outcomes: &outcomes,
        exposure_limit: amount(2),
        resource_cursor: 0,
        fee_cursor: 0,
    };
    let selected = optimize_funding_family(problem, limits()).unwrap().unwrap();
    let proposed = [FundingOutcomeProposal {
        resources: selected.outcomes()[0].resources(),
        fee_debits: selected.outcomes()[0].fee_debits(),
    }];
    let proposal = FundingFamilyProposal {
        outcomes: &proposed,
        holds: selected.holds(),
    };
    assert!(verify_funding_family_allocation(problem, proposal, limits()).unwrap());
    assert!(!verify_funding_family_allocation(
        problem,
        FundingFamilyProposal {
            holds: &[U256::ZERO, amount(2)],
            ..proposal
        },
        limits(),
    )
    .unwrap());
    let alternative = [FundingOutcomeProposal {
        resources: &[vec![U256::ZERO], vec![U256::ONE]],
        fee_debits: &[U256::ZERO, U256::ONE],
    }];
    assert!(!verify_funding_family_allocation(
        problem,
        FundingFamilyProposal {
            outcomes: &alternative,
            holds: &[U256::ZERO, amount(2)]
        },
        limits(),
    )
    .unwrap());
    let altered = [FundingOutcomeProposal {
        fee_debits: &[U256::ONE, U256::ZERO],
        ..proposed[0]
    }];
    assert!(!verify_funding_family_allocation(
        problem,
        FundingFamilyProposal {
            outcomes: &altered,
            ..proposal
        },
        limits(),
    )
    .unwrap());
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities [2^64 - 1, 1], the
// obligation 2^64 - 1, the exposure limit 2^64, the debits, the fee debits and the hold total are
// U256 token amounts (D1); the limit and the hold total use `U256::from_u128` (design section 6.2,
// lines 519 and 537). At the U256 maximum the charge is MAX + 1, above every U256 limit, so that
// case is family_charge_above_token_max_reports_no_allocation.
#[test]
fn single_outcome_family_preserves_full_width_resources_plus_unit_fee() {
    let capacities = [amount(u64::MAX), U256::ONE];
    let eligible = [vec![true], vec![true]];
    let fees = [true, false];
    let resources = FundingMinimaxProblem {
        capacities: &capacities,
        obligations: &[amount(u64::MAX)],
        eligible: &eligible,
    };
    let existing = select_funding_with_unit_fee(resources, &fees, 0, 0, limits().search)
        .unwrap()
        .unwrap();
    let outcomes = [FundingOutcomeProblem {
        resources,
        unit_fee_eligible: Some(&fees),
    }];
    let selected = optimize_funding_family(
        FundingFamilyOptimizationProblem {
            capacities: &capacities,
            outcomes: &outcomes,
            exposure_limit: U256::from_u128(u128::from(u64::MAX) + 1),
            resource_cursor: 0,
            fee_cursor: 0,
        },
        limits(),
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        selected.outcomes()[0].resources(),
        existing.resource_assignment()
    );
    assert_eq!(selected.outcomes()[0].resource_totals().source_debits(), [
        amount(u64::MAX - 1),
        U256::ONE
    ]);
    assert_eq!(selected.outcomes()[0].fee_debits(), [U256::ONE, U256::ZERO]);
    assert_eq!(selected.holds(), capacities);
    assert_eq!(
        selected.total_held(),
        U256::from_u128(u128::from(u64::MAX) + 1)
    );
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities [1, 1, 1], the
// obligations [1] and the exposure limit 2 are U256 token amounts (D1), so the literal amounts
// widen.
#[test]
fn duplicate_outcomes_preserve_allocations_and_shared_holds() {
    let capacities = [U256::ONE; 3];
    let alpha = [vec![false], vec![true], vec![false]];
    let beta = [vec![true], vec![true], vec![false]];
    let fees = [false, false, true];
    let outcomes = [
        FundingOutcomeProblem {
            resources: FundingMinimaxProblem {
                capacities: &capacities,
                obligations: &[U256::ONE],
                eligible: &alpha,
            },
            unit_fee_eligible: Some(&fees),
        },
        FundingOutcomeProblem {
            resources: FundingMinimaxProblem {
                capacities: &capacities,
                obligations: &[U256::ONE],
                eligible: &beta,
            },
            unit_fee_eligible: Some(&fees),
        },
    ];
    for resource_cursor in 0..3 {
        for fee_cursor in 0..3 {
            let problem = FundingFamilyOptimizationProblem {
                capacities: &capacities,
                outcomes: &outcomes,
                exposure_limit: amount(2),
                resource_cursor,
                fee_cursor,
            };
            let baseline = optimize_funding_family(problem, limits()).unwrap().unwrap();
            for order in [vec![0, 0, 1], vec![0, 1, 1], vec![0, 0, 1, 1]] {
                let duplicated: Vec<_> = order.iter().map(|i| outcomes[*i]).collect();
                let duplicated_problem = FundingFamilyOptimizationProblem {
                    outcomes: &duplicated,
                    ..problem
                };
                let selected = optimize_funding_family(duplicated_problem, limits())
                    .unwrap()
                    .unwrap();
                for (outcome, original) in selected.outcomes().iter().zip(&order) {
                    assert_eq!(outcome, &baseline.outcomes()[*original]);
                }
                assert_eq!(selected.holds(), baseline.holds());
                assert_eq!(selected.total_held(), baseline.total_held());
                assert_oracle(duplicated_problem);
            }
        }
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities [2, 2, 2, 1], the
// obligations [1], the exposure limit 3, the candidate cells, draws and fees, the debits, the holds
// and the hold total are U256 token amounts (D1), so the literal amounts widen and the candidate
// holds are exact BigInt values instead of u64 and u128 values (design section 6.4, line 650).
#[test]
fn complete_family_priority_differs_from_an_unrestricted_outcome_projection() {
    let capacities = [2, 2, 2, 1].map(amount);
    let first_edges = [vec![false], vec![true], vec![true], vec![false]];
    let second_edges = [vec![true], vec![true], vec![true], vec![true]];
    let first_fee = [false, false, false, true];
    let second_fee = [false, false, true, false];
    let outcomes = [
        FundingOutcomeProblem {
            resources: FundingMinimaxProblem {
                capacities: &capacities,
                obligations: &[U256::ONE],
                eligible: &first_edges,
            },
            unit_fee_eligible: Some(&first_fee),
        },
        FundingOutcomeProblem {
            resources: FundingMinimaxProblem {
                capacities: &capacities,
                obligations: &[U256::ONE],
                eligible: &second_edges,
            },
            unit_fee_eligible: Some(&second_fee),
        },
    ];
    let problem = FundingFamilyOptimizationProblem {
        capacities: &capacities,
        outcomes: &outcomes,
        exposure_limit: amount(3),
        resource_cursor: 0,
        fee_cursor: 0,
    };
    let first_candidates = candidates(outcomes[0], &capacities);
    let second_candidates = candidates(outcomes[1], &capacities);
    let first_witness = Candidate {
        resources: amount_rows(&[vec![0], vec![0], vec![1], vec![0]]),
        draws: amounts(&[0, 0, 1, 0]),
        fee: amounts(&[0, 0, 0, 1]),
    };
    assert!(first_candidates.contains(&first_witness));
    for payer in 0..capacities.len() {
        let mut draws = vec![U256::ZERO; capacities.len()];
        draws[payer] = U256::ONE;
        let second_witness = Candidate {
            resources: draws.iter().map(|draw| vec![*draw]).collect(),
            draws,
            fee: amounts(&[0, 0, 1, 0]),
        };
        assert!(second_candidates.contains(&second_witness));
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the candidate draws and fees are
        // U256 token amounts (D1), so the candidate holds and their sum are exact BigInt values
        // instead of u64 and u128 values (design section 6.4, line 650).
        // let holds: Vec<_> = (0..capacities.len())
        //     .map(|source| {
        //         (first_witness.draws[source] + first_witness.fee[source])
        //             .max(second_witness.draws[source] + second_witness.fee[source])
        //     })
        //     .collect();
        // assert!(holds.iter().zip(capacities).all(|(hold, cap)| *hold <= cap));
        // assert!(holds.iter().map(|hold| u128::from(*hold)).sum::<u128>() <= 3);
        let holds: Vec<BigInt> = (0..capacities.len())
            .map(|source| {
                (exact(first_witness.draws[source]) + exact(first_witness.fee[source]))
                    .max(exact(second_witness.draws[source]) + exact(second_witness.fee[source]))
            })
            .collect();
        assert!(holds
            .iter()
            .zip(capacities)
            .all(|(hold, cap)| *hold <= exact(cap)));
        assert!(holds.iter().sum::<BigInt>() <= BigInt::from(3_u8));
    }
    let independent =
        select_funding_with_unit_fee(outcomes[1].resources, &second_fee, 0, 0, limits().search)
            .unwrap()
            .unwrap();
    assert!(independent.resource_unrestricted());
    assert_eq!(
        independent.resource_totals().source_debits(),
        amounts(&[1, 0, 0, 0])
    );
    let selected = optimize_funding_family(problem, limits()).unwrap().unwrap();
    assert_eq!(
        selected.outcomes()[0].resource_totals().source_debits(),
        amounts(&[0, 1, 0, 0])
    );
    assert_eq!(
        selected.outcomes()[1].resource_totals().source_debits(),
        amounts(&[0, 1, 0, 0])
    );
    assert_eq!(selected.outcomes()[0].fee_debits(), amounts(&[0, 0, 0, 1]));
    assert_eq!(selected.outcomes()[1].fee_debits(), amounts(&[0, 0, 1, 0]));
    assert_eq!(selected.holds(), amounts(&[0, 1, 1, 1]));
    assert_eq!(selected.total_held(), amount(3));
    assert_ne!(
        selected.outcomes()[1].resource_totals().source_debits(),
        independent.resource_totals().source_debits()
    );
    assert_oracle(problem);
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities [3, 2, 1], the debit
// limits [2, 3, 1], the effective capacities [2, 2, 1], the obligations [2, 1], the exposure limit
// 4 and the fee debits are U256 token amounts (D1), so the literal amounts widen.
#[test]
fn single_outcome_family_preserves_existing_resource_and_fee_allocations() {
    let capacities = [3, 2, 1].map(amount);
    let debit_limits = [2, 3, 1].map(amount);
    let effective = [2, 2, 1].map(amount);
    let eligible = vec![vec![true, true], vec![true, true], vec![true, true]];
    let fees = [true, false, true];
    for charged in [false, true] {
        for resource_cursor in 0..3 {
            for fee_cursor in 0..3 {
                let resources = FundingMinimaxProblem {
                    capacities: &debit_limits,
                    obligations: &amounts(&[2, 1]),
                    eligible: &eligible,
                };
                let outcomes = [FundingOutcomeProblem {
                    resources,
                    unit_fee_eligible: charged.then_some(fees.as_slice()),
                }];
                let problem = FundingFamilyOptimizationProblem {
                    capacities: &capacities,
                    outcomes: &outcomes,
                    exposure_limit: amount(4),
                    resource_cursor,
                    fee_cursor,
                };
                let selected = optimize_funding_family(problem, limits()).unwrap().unwrap();
                let effective_problem = FundingMinimaxProblem {
                    capacities: &effective,
                    ..resources
                };
                if charged {
                    let existing = select_funding_with_unit_fee(
                        effective_problem,
                        &fees,
                        resource_cursor,
                        fee_cursor,
                        limits().search,
                    )
                    .unwrap()
                    .unwrap();
                    assert_eq!(
                        selected.outcomes()[0].resources(),
                        existing.resource_assignment()
                    );
                    assert_eq!(selected.outcomes()[0].fee_debits(), existing.fee().debits);
                } else {
                    let FundingPolicyResult::Selected(existing) = select_fixed_funding_policy(
                        effective_problem,
                        resource_cursor,
                        limits().search,
                    )
                    .unwrap() else {
                        panic!("fundable outcome");
                    };
                    assert_eq!(selected.outcomes()[0].resources(), existing.assignment());
                    assert_eq!(selected.outcomes()[0].fee_debits(), [U256::ZERO; 3]);
                }
            }
        }
    }
}

// Added by the dev merge of 2026-11-18 (DR-138 item 22): the B sites of the family optimizer at
// the U256 maximum (design section 6.5). The outcome needs MAX at source 1, so every family holds
// MAX there. The optimizer selects the family that holds MAX only at source 1. The two hold-box
// roots then make the lower-bound sum and the padded sum exceed the U256 maximum, and the search
// treats each sum as over the limit MAX, as the BigInt sum is. The relaxed holds of each root sum
// to MAX. `family_optimizer_full_width_conflict_requires_range_search` covers relaxed holds that
// sum above the U256 maximum.
#[test]
fn exposure_sums_above_token_max_are_over_the_limit() {
    let capacities = [U256::MAX, U256::MAX];
    let eligible = [vec![false], vec![true]];
    let outcomes = [FundingOutcomeProblem {
        resources: FundingMinimaxProblem {
            capacities: &capacities,
            obligations: &[U256::MAX],
            eligible: &eligible,
        },
        unit_fee_eligible: None,
    }];
    let problem = FundingFamilyOptimizationProblem {
        capacities: &capacities,
        outcomes: &outcomes,
        exposure_limit: U256::MAX,
        resource_cursor: 0,
        fee_cursor: 0,
    };
    let selected = optimize_funding_family(problem, limits())
        .expect("the wide family is valid")
        .expect("the outcome fits under the limit at source 1");
    assert_eq!(selected.holds(), [U256::ZERO, U256::MAX]);
    assert_eq!(selected.total_held(), U256::MAX);
    let lower_over = HoldBox {
        lower: vec![U256::MAX, U256::MAX],
        upper: vec![U256::MAX, U256::MAX],
    };
    assert!(
        exact(lower_over.lower[0]) + exact(lower_over.lower[1]) > exact(problem.exposure_limit)
    );
    assert_eq!(
        search_funding_family(problem, lower_over, limits()),
        Ok(None)
    );
    let padded_over = HoldBox {
        lower: vec![U256::MAX, U256::ZERO],
        upper: vec![U256::MAX, U256::MAX],
    };
    assert!(exact(padded_over.lower[0]) + exact(U256::MAX) > exact(problem.exposure_limit));
    assert_eq!(
        search_funding_family(problem, padded_over, limits()),
        Ok(None)
    );
}

// Added by the dev merge of 2026-11-18 (DR-138 item 22, the ruling of 2026-11-24): the full-width
// conflict of the feasibility search, run through the optimizer (design section 7, behavior change
// 3, and its alternative). The first outcome can draw only from source 0, or from either source;
// the second outcome can draw only from source 1. Each obligation is the maximum `top`. At the
// U256 maximum with the first outcome restricted, the relaxed optimum of the root holds MAX at
// both sources, so its holds sum above the U256 maximum. The optimizer computes the hold total
// only after the padded check, so the root fails the limit and the box splits. The optimizer then
// reports no allocation when the first outcome can draw only from source 0, as the exact BigInt
// decision does. Otherwise it reports the allocation that holds `top` at source 1 only. Before
// the ruling, the checked hold total of the relaxed optimum refused with Overflow.
#[test]
fn family_optimizer_full_width_conflict_requires_range_search() {
    let flexible = [vec![true], vec![true]];
    let only_a = [vec![true], vec![false]];
    let only_b = [vec![false], vec![true]];
    for top in [amount(u64::MAX), U256::MAX] {
        let capacities = [top, top];
        for first in [&flexible, &only_a] {
            let outcomes = [
                FundingOutcomeProblem {
                    resources: FundingMinimaxProblem {
                        capacities: &capacities,
                        obligations: &[top],
                        eligible: first,
                    },
                    unit_fee_eligible: None,
                },
                FundingOutcomeProblem {
                    resources: FundingMinimaxProblem {
                        capacities: &capacities,
                        obligations: &[top],
                        eligible: &only_b,
                    },
                    unit_fee_eligible: None,
                },
            ];
            let problem = FundingFamilyOptimizationProblem {
                capacities: &capacities,
                outcomes: &outcomes,
                exposure_limit: top,
                resource_cursor: 0,
                fee_cursor: 0,
            };
            let selected =
                optimize_funding_family(problem, limits()).expect("the full-width family is valid");
            if first == &only_a {
                assert!(exact(top) + exact(top) > exact(problem.exposure_limit));
                assert_eq!(selected, None);
                continue;
            }
            let selected = selected.expect("the first outcome can draw from source 1");
            assert_eq!(selected.holds(), [U256::ZERO, top]);
            assert_eq!(selected.total_held(), top);
        }
    }
}

// Added by the dev merge of 2026-11-18 (DR-138 item 22): the largest-charge B site at the U256
// maximum (design section 7, behavior change 6). The obligation is MAX and the outcome pays a unit
// fee, so its charge is MAX + 1, above the U256 maximum. The optimizer reports no allocation, as
// the BigInt comparison with the limit MAX does. This is the U256-maximum case of the full-width
// single-outcome test with a unit fee.
#[test]
fn family_charge_above_token_max_reports_no_allocation() {
    let capacities = [U256::MAX, U256::ONE];
    let eligible = [vec![true], vec![true]];
    let fees = [true, false];
    let outcomes = [FundingOutcomeProblem {
        resources: FundingMinimaxProblem {
            capacities: &capacities,
            obligations: &[U256::MAX],
            eligible: &eligible,
        },
        unit_fee_eligible: Some(&fees),
    }];
    let problem = FundingFamilyOptimizationProblem {
        capacities: &capacities,
        outcomes: &outcomes,
        exposure_limit: U256::MAX,
        resource_cursor: 0,
        fee_cursor: 0,
    };
    assert!(exact(U256::MAX) + 1_u32 > exact(problem.exposure_limit));
    assert_eq!(optimize_funding_family(problem, limits()), Ok(None));
}

type SmallFamily = (
    (usize, usize, usize),
    Vec<u64>,
    Vec<u64>,
    Vec<u64>,
    Vec<bool>,
    Vec<bool>,
    Vec<bool>,
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the exposure limit is a U256 token
    // amount (D1); the small generated value widens in `with_small_family`, and the oracle compares
    // the holds as BigInt values (design sections 6.2 and 6.4, line 747). It was: `u128,`
    u64,
    usize,
    usize,
);

fn small_family() -> impl Strategy<Value = SmallFamily> {
    (1_usize..4, 1_usize..4, 0_usize..3).prop_flat_map(|(n, k, m)| {
        (
            Just((n, k, m)),
            prop::collection::vec(0_u64..3, n),
            prop::collection::vec(0_u64..4, k * n),
            prop::collection::vec(0_u64..3, k * m),
            prop::collection::vec(any::<bool>(), k * n * m),
            prop::collection::vec(any::<bool>(), k * n),
            prop::collection::vec(any::<bool>(), k),
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the small exposure limit
            // widens in `with_small_family` (design section 6.2, line 762). It was: `0_u128..7,`
            0_u64..7,
            0_usize..n,
            0_usize..n,
        )
    })
}

fn with_small_family(data: SmallFamily, check: impl FnOnce(FundingFamilyOptimizationProblem<'_>)) {
    let (
        (n, k, m),
        capacities,
        outcome_caps,
        amounts,
        edges,
        fees,
        charged,
        exposure_limit,
        resource_cursor,
        fee_cursor,
    ) = data;
    // Added by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the obligations and
    // the exposure limit are U256 token amounts (D1); the small generated values widen.
    let capacities: Vec<U256> = capacities.iter().copied().map(amount).collect();
    let outcome_caps: Vec<U256> = outcome_caps.iter().copied().map(amount).collect();
    let amounts: Vec<U256> = amounts.iter().copied().map(amount).collect();
    let exposure_limit = amount(exposure_limit);
    let eligibility: Vec<Vec<Vec<_>>> = (0..k)
        .map(|o| {
            (0..n)
                .map(|i| edges[(o * n + i) * m..(o * n + i + 1) * m].to_vec())
                .collect()
        })
        .collect();
    let outcomes: Vec<_> = (0..k)
        .map(|o| FundingOutcomeProblem {
            resources: FundingMinimaxProblem {
                capacities: &outcome_caps[o * n..(o + 1) * n],
                obligations: &amounts[o * m..(o + 1) * m],
                eligible: &eligibility[o],
            },
            unit_fee_eligible: charged[o].then_some(&fees[o * n..(o + 1) * n]),
        })
        .collect();
    check(FundingFamilyOptimizationProblem {
        capacities: &capacities,
        outcomes: &outcomes,
        exposure_limit,
        resource_cursor,
        fee_cursor,
    });
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]
    #[test]
    fn family_optimizer_matches_complete_multi_outcome_oracle(data in small_family()) {
        with_small_family(data, assert_oracle);
    }
}

// Added by DR-131 (decision D-J): the early exit returns the result of the
// search loop alone, on every small family, with or without a charge above the
// exposure limit.
proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]
    #[test]
    fn family_optimizer_early_exit_matches_the_search_loop(data in small_family()) {
        with_small_family(data, |problem| {
            let (root, _) = validate(problem, limits()).expect("generated families are valid");
            let searched = search_funding_family(problem, root, limits())
                .expect("the search loop completes on a valid small family");
            let optimized = optimize_funding_family(problem, limits())
                .expect("the optimizer completes on a valid small family");
            assert_eq!(optimized, searched);
        });
    }
}

/// Added by DR-131 (decision D-K): times one funding search at the protocol
/// size limits. Each of the protocol's sources is eligible for every
/// obligation and for the unit fee. The obligation count grows by a factor of
/// 4 from 16 to the protocol's obligation limit. The policy rejects a case with
/// more than `funding_case.cells` cells before the search, so the points above
/// that product are beyond production. A point that takes more than 600
/// seconds ends the sweep. The test is a measurement, so it is ignored. Run it
/// alone with `--ignored --nocapture`, pinned to one core.
#[test]
#[ignore = "DR-131 decision D-K: a measurement that can take hours"]
fn funding_search_time_at_the_protocol_size_limits() {
    // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.3): the
    // funding-case limits retire with the native evidence sections; the measurement keeps their
    // values. It was:
    // let protocol = models::rust::cost_protocol_limits::offered_funded_v6_limits();
    // let n = protocol.funding_case.sources;
    // let obligation_limit = protocol.funding_case.obligations;
    let n = 64;
    let obligation_limit = 4_096;
    let limits = FundingFamilyLimits {
        search: FundingSearchLimits {
            source_cap: NonZeroUsize::new(n).expect("a positive source limit"),
            obligation_cap: NonZeroUsize::new(obligation_limit)
                .expect("a positive obligation limit"),
        },
        case_cap: NonZeroUsize::new(1).expect("one case"),
    };
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities are U256 token
    // amounts (D1); the measurement keeps its u64 scale (design section 6.2). It was: `let
    // capacities = vec![u64::MAX; n];`
    let capacities = vec![U256::from_u64(u64::MAX); n];
    let fee = vec![true; n];
    let mut m = 16;
    while m <= obligation_limit {
        let count = u64::try_from(m).expect("an obligation count fits in u64");
        let amount = u64::MAX / count;
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the obligations are U256 token
        // amounts (D1); the measurement keeps its u64 scale. It was: `let obligations =
        // vec![amount; m];`
        let obligations = vec![U256::from_u64(amount); m];
        let eligible = vec![vec![true; m]; n];
        let outcomes = [FundingOutcomeProblem {
            resources: FundingMinimaxProblem {
                capacities: &capacities,
                obligations: &obligations,
                eligible: &eligible,
            },
            unit_fee_eligible: Some(&fee),
        }];
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the charge is a U256 token
        // amount (D1); it is the checked product of the u64-scale share and the count plus the unit
        // fee, using `mul_u64` instead of u128 arithmetic (design section 6.2).
        // let charge = u128::from(amount) * u128::from(count) + 1;
        let charge = U256::from_u64(amount)
            .mul_u64(count)
            .expect("the resource total of the measurement is below the U256 maximum")
            .checked_add(U256::ONE)
            .expect("the charge of the measurement is below the U256 maximum");
        let problem = FundingFamilyOptimizationProblem {
            capacities: &capacities,
            outcomes: &outcomes,
            exposure_limit: charge,
            resource_cursor: 0,
            fee_cursor: 0,
        };
        let started = std::time::Instant::now();
        let selected = optimize_funding_family(problem, limits)
            .expect("the search completes")
            .expect("the search returns an allocation");
        let elapsed = started.elapsed();
        assert_eq!(selected.total_held(), charge);
        println!(
            "D-K sources={n} obligations={m} cells={} cell_limit={} charge={charge} seconds={:.3}",
            n * m,
            // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.3):
            // the cell limit of the retired funding-case limits. It was:
            // `protocol.funding_case.cells,`
            65_536,
            elapsed.as_secs_f64()
        );
        if elapsed > std::time::Duration::from_secs(600) {
            println!("D-K stopped after obligations={m}: the point took more than 600 seconds");
            break;
        }
        m *= 4;
    }
}
