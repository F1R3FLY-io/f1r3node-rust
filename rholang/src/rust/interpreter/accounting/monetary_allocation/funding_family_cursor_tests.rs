use std::collections::BTreeSet;
use std::num::NonZeroUsize;

// Added by the dev merge of 2026-11-18 (DR-138 item 22): the BigInt reference.
use num_bigint::BigInt;
use proptest::prelude::*;

use super::*;
// Added by the dev merge of 2026-11-18 (DR-138 item 22): the token-amount test helpers.
use crate::rust::interpreter::accounting::test_support::{
    amount, amount_total, amounts, exact, exact_sum, small_amount,
};

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the draws and the fee debits are U256
// token amounts (D1).
// #[derive(Clone, Debug)]
// struct Candidate {
//     draws: Vec<u64>,
//     fee: Vec<u64>,
// }
#[derive(Clone, Debug)]
struct Candidate {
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
// amounts (D1). It was: `fn outcome_candidates(problem: FundingOutcomeProblem<'_>, common: &[u64])
// -> Vec<Candidate> {`
fn outcome_candidates(problem: FundingOutcomeProblem<'_>, common: &[U256]) -> Vec<Candidate> {
    fn assign(
        problem: FundingOutcomeProblem<'_>,
        cell: usize,
        remaining: &mut [u64],
        available: &mut [u64],
        draws: &mut [u64],
        out: &mut Vec<Candidate>,
    ) {
        if cell == remaining.len() * available.len() {
            if remaining.iter().any(|x| *x != 0) {
                return;
            }
            if let Some(eligible) = problem.unit_fee_eligible {
                for payer in 0..available.len() {
                    if eligible[payer] && available[payer] > 0 {
                        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the candidates
                        // hold U256 token amounts (D1); the u64 unit counts widen.
                        // let mut fee = vec![0; available.len()];
                        // fee[payer] = 1;
                        // out.push(Candidate {
                        //     draws: draws.to_vec(),
                        //     fee,
                        // });
                        let mut fee = vec![U256::ZERO; available.len()];
                        fee[payer] = U256::ONE;
                        out.push(Candidate {
                            draws: amounts(draws),
                            fee,
                        });
                    }
                }
            } else {
                // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the candidates hold U256
                // token amounts (D1); the u64 unit counts widen.
                // out.push(Candidate {
                //     draws: draws.to_vec(),
                //     fee: vec![0; available.len()],
                // });
                out.push(Candidate {
                    draws: amounts(draws),
                    fee: vec![U256::ZERO; available.len()],
                });
            }
            return;
        }
        let source = cell / remaining.len();
        let obligation = cell % remaining.len();
        let maximum = if problem.resources.eligible[source][obligation] {
            available[source].min(remaining[obligation])
        } else {
            0
        };
        for amount in 0..=maximum {
            available[source] -= amount;
            remaining[obligation] -= amount;
            draws[source] += amount;
            assign(problem, cell + 1, remaining, available, draws, out);
            available[source] += amount;
            remaining[obligation] += amount;
            draws[source] -= amount;
        }
    }
    let mut out = Vec::new();
    let mut available: Vec<_> = common
        .iter()
        .zip(problem.resources.capacities)
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities are U256 token
        // amounts (D1); the unit enumeration narrows the small test amounts. It was: `.map(|(a, b)|
        // (*a).min(*b))`
        .map(|(a, b)| small_amount((*a).min(*b)))
        .collect();
    assign(
        problem,
        0,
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
        &mut available,
        &mut vec![0; common.len()],
        &mut out,
    );
    out
}

fn feasible_families(problem: FundingFamilyOptimizationProblem<'_>) -> Vec<Vec<Candidate>> {
    fn extend(
        alternatives: &[Vec<Candidate>],
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the exposure limit and the
        // debits are U256 token amounts (D1), so the family exposure is a BigInt sum instead of a
        // u128 sum (design section 6.4).
        // exposure: u128,
        // prefix: &mut Vec<Candidate>,
        // out: &mut Vec<Vec<Candidate>>,
        //     ) {
        // if prefix.len() == alternatives.len() {
        //     let n = prefix[0].draws.len();
        //     let total: u128 = (0..n)
        //         .map(|i| {
        //             u128::from(
        //                 prefix
        //                     .iter()
        //                     .map(|case| case.draws[i] + case.fee[i])
        //                     .max()
        //                     .unwrap(),
        //             )
        //         })
        //         .sum();
        //     if total <= exposure {
        exposure: U256,
        prefix: &mut Vec<Candidate>,
        out: &mut Vec<Vec<Candidate>>,
    ) {
        if prefix.len() == alternatives.len() {
            let n = prefix[0].draws.len();
            let total: BigInt = (0..n)
                .map(|i| {
                    prefix
                        .iter()
                        .map(|case| exact(case.draws[i]) + exact(case.fee[i]))
                        .max()
                        .unwrap()
                })
                .sum();
            if total <= exact(exposure) {
                out.push(prefix.clone());
            }
            return;
        }
        for candidate in &alternatives[prefix.len()] {
            prefix.push(candidate.clone());
            extend(alternatives, exposure, prefix, out);
            prefix.pop();
        }
    }
    let alternatives: Vec<_> = problem
        .outcomes
        .iter()
        .map(|case| outcome_candidates(*case, problem.capacities))
        .collect();
    let mut out = Vec::new();
    extend(
        &alternatives,
        problem.exposure_limit,
        &mut Vec::new(),
        &mut out,
    );
    out
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the draws are U256 token amounts (D1).
// It was: `fn rank(draws: &[u64]) -> Vec<u64> {`
fn rank(draws: &[U256]) -> Vec<U256> {
    let mut sorted = draws.to_vec();
    sorted.sort_unstable_by(|a, b| b.cmp(a));
    sorted
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the total and the points
// are U256 token amounts (D1); the unit enumeration narrows the small test amounts and widens its
// points. It was: `fn simplex(capacities: &[u64], total: u64) -> BTreeSet<Vec<u64>> {`
fn simplex(capacities: &[U256], total: U256) -> BTreeSet<Vec<U256>> {
    fn extend(capacities: &[u64], left: u64, prefix: &mut Vec<u64>, out: &mut BTreeSet<Vec<u64>>) {
        if prefix.len() == capacities.len() {
            if left == 0 {
                out.insert(prefix.clone());
            }
            return;
        }
        for amount in 0..=capacities[prefix.len()].min(left) {
            prefix.push(amount);
            extend(capacities, left - amount, prefix, out);
            prefix.pop();
        }
    }
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the unit enumeration narrows the
    // small U256 test amounts and widens its points (D1).
    // let mut out = BTreeSet::new();
    // extend(capacities, total, &mut Vec::new(), &mut out);
    // out
    // }
    let mut out = BTreeSet::new();
    let small: Vec<u64> = capacities.iter().copied().map(small_amount).collect();
    extend(&small, small_amount(total), &mut Vec::new(), &mut out);
    out.iter().map(|point| amounts(point)).collect()
}

fn capped_cursor(capacities: &[u64], total: u64, cursor: usize) -> usize {
    let mut level = 0;
    while capacities
        .iter()
        .map(|cap| (*cap).min(level + 1))
        .sum::<u64>()
        <= total
        && level < total
    {
        level += 1;
    }
    let mut residual = total - capacities.iter().map(|cap| (*cap).min(level)).sum::<u64>();
    let mut next = cursor;
    for offset in 0..capacities.len() {
        let payer = (cursor + offset) % capacities.len();
        if residual > 0 && capacities[payer] > level {
            residual -= 1;
            next = (payer + 1) % capacities.len();
        }
    }
    assert_eq!(residual, 0);
    next
}

fn assert_projection_oracle(problem: FundingFamilyOptimizationProblem<'_>) {
    let groups: Vec<_> = (0..problem.outcomes.len()).collect();
    let families = feasible_families(problem);
    let actual = select_funding_family_policy(problem, &groups, limits()).unwrap();
    assert_eq!(actual.is_some(), !families.is_empty());
    let Some(actual) = actual else {
        return;
    };
    let chosen = actual.allocation().outcomes();
    assert!(families.iter().any(|family| family
        .iter()
        .zip(chosen)
        .all(|(candidate, selected)| candidate.draws
            == selected.resource_totals().source_debits()
            && candidate.fee == selected.fee_debits())));
    assert_eq!(actual.transitions().len(), problem.outcomes.len());
    for target in 0..problem.outcomes.len() {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the obligations are U256 token
        // amounts (D1), so the total is a checked U256 sum.
        // let total = problem.outcomes[target]
        //     .resources
        //     .obligations
        //     .iter()
        //     .sum::<u64>();
        let total = amount_total(problem.outcomes[target].resources.obligations);
        let projection: BTreeSet<_> = families
            .iter()
            .filter(|family| {
                family.iter().enumerate().all(|(i, candidate)| {
                    (i == target
                        || rank(&candidate.draws)
                            == rank(chosen[i].resource_totals().source_debits()))
                        && (i >= target
                            || candidate.draws == chosen[i].resource_totals().source_debits())
                })
            })
            .map(|family| family[target].draws.clone())
            .collect();
        let capacities: Vec<_> = problem
            .capacities
            .iter()
            .zip(problem.outcomes[target].resources.capacities)
            .map(|(common, local)| (*common).min(*local))
            .collect();
        let full_simplex = simplex(&capacities, total);
        let unrestricted = projection == full_simplex;
        assert_eq!(
            actual.transitions()[target].resource_unrestricted(),
            unrestricted,
            "target={target}, capacities={capacities:?}, total={total}, projection={projection:?}"
        );
        match actual.transitions()[target].resource_restriction_witness() {
            Some(witness) => {
                assert!(!unrestricted);
                assert!(full_simplex.contains(witness));
                assert!(!projection.contains(witness));
            }
            None => assert!(unrestricted),
        }
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the total is a U256 token amount
        // (D1). It was: `let resource_next = (total > 0).then(|| {`
        let resource_next = (!total.is_zero()).then(|| {
            if unrestricted {
                // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the
                // total are U256 token amounts (D1); the small-domain level search narrows them. It
                // was: `capped_cursor(&capacities, total, problem.resource_cursor)`
                capped_cursor(
                    &capacities
                        .iter()
                        .copied()
                        .map(small_amount)
                        .collect::<Vec<_>>(),
                    small_amount(total),
                    problem.resource_cursor,
                )
            } else {
                (problem.resource_cursor + 1) % capacities.len()
            }
        });
        assert_eq!(
            actual.transitions()[target].resource_next_cursor(),
            resource_next
        );
        let mut possible_fee_payers = vec![false; capacities.len()];
        for family in &families {
            if family.iter().enumerate().all(|(i, candidate)| {
                candidate.draws == chosen[i].resource_totals().source_debits()
                    && (i >= target || candidate.fee == chosen[i].fee_debits())
            }) {
                for (possible, debit) in possible_fee_payers.iter_mut().zip(&family[target].fee) {
                    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the fee debits are
                    // U256 token amounts (D1). It was: `*possible |= *debit == 1;`
                    *possible |= *debit == U256::ONE;
                }
            }
        }
        assert_eq!(
            actual.transitions()[target].possible_fee_payers(),
            possible_fee_payers
        );
        let expected_fee_next = possible_fee_payers.iter().any(|payer| *payer).then(|| {
            let fee_capacities: Vec<_> = possible_fee_payers
                .iter()
                .map(|payer| u64::from(*payer))
                .collect();
            capped_cursor(&fee_capacities, 1, problem.fee_cursor)
        });
        assert_eq!(
            actual.transitions()[target].fee_next_cursor(),
            expected_fee_next
        );
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities [0, 1, 0], the obligation
// [0] and the exposure limit 1 are U256 token amounts (D1), so the literal amounts widen.
#[test]
fn single_feasible_fee_payer_preserves_the_captured_cursor() {
    let capacities = amounts(&[0, 1, 0]);
    let edges = vec![vec![false]; 3];
    let fees = [true, true, true];
    let outcomes = [FundingOutcomeProblem {
        resources: FundingMinimaxProblem {
            capacities: &capacities,
            obligations: &[U256::ZERO],
            eligible: &edges,
        },
        unit_fee_eligible: Some(&fees),
    }];
    let problem = FundingFamilyOptimizationProblem {
        capacities: &capacities,
        outcomes: &outcomes,
        exposure_limit: U256::ONE,
        resource_cursor: 0,
        fee_cursor: 0,
    };
    assert_projection_oracle(problem);
    let selected = select_funding_family_policy(problem, &[0], limits())
        .unwrap()
        .unwrap();
    assert_eq!(selected.transitions()[0].possible_fee_payers(), &[
        false, true, false
    ]);
    assert_eq!(selected.transitions()[0].fee_next_cursor(), Some(0));
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities [3, 3, 3], the
// obligations [2] and [3], the exposure limit 4 and the debits [0, 1, 1] are U256 token amounts
// (D1), so the literal amounts widen.
#[test]
fn family_cursor_uses_complete_marginals_instead_of_temporary_optimizer_caps() {
    let capacities = amounts(&[3, 3, 3]);
    let edges = vec![vec![true]; 3];
    let first_fee = [true, false, false];
    let second_fee = [false, true, false];
    let outcomes = [
        FundingOutcomeProblem {
            resources: FundingMinimaxProblem {
                capacities: &capacities,
                obligations: &[amount(2)],
                eligible: &edges,
            },
            unit_fee_eligible: Some(&first_fee),
        },
        FundingOutcomeProblem {
            resources: FundingMinimaxProblem {
                capacities: &capacities,
                obligations: &[amount(3)],
                eligible: &edges,
            },
            unit_fee_eligible: Some(&second_fee),
        },
    ];
    let problem = FundingFamilyOptimizationProblem {
        capacities: &capacities,
        outcomes: &outcomes,
        exposure_limit: amount(4),
        resource_cursor: 0,
        fee_cursor: 0,
    };
    assert_projection_oracle(problem);
    let selected = select_funding_family_policy(problem, &[0, 1], limits())
        .unwrap()
        .unwrap();
    assert_eq!(
        selected.allocation().outcomes()[0]
            .resource_totals()
            .source_debits(),
        amounts(&[0, 1, 1])
    );
    assert!(!selected.transitions()[0].resource_unrestricted());
    assert_eq!(selected.transitions()[0].resource_next_cursor(), Some(1));
    let standalone =
        select_funding_with_unit_fee(outcomes[0].resources, &first_fee, 0, 0, limits().search)
            .unwrap()
            .unwrap();
    assert_eq!(standalone.resource_next_cursor(), Some(2));
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities [2, 2, 2], the obligation
// [2] and the exposure limit 3 are U256 token amounts (D1), so the literal amounts widen.
#[test]
fn duplicate_semantic_outcomes_reuse_one_projection_and_cursor_transition() {
    let capacities = amounts(&[2, 2, 2]);
    let edges = vec![vec![true]; 3];
    let fee = [true, true, true];
    let single = [FundingOutcomeProblem {
        resources: FundingMinimaxProblem {
            capacities: &capacities,
            obligations: &[amount(2)],
            eligible: &edges,
        },
        unit_fee_eligible: Some(&fee),
    }];
    let duplicates = [single[0], single[0], single[0]];
    let problem = FundingFamilyOptimizationProblem {
        capacities: &capacities,
        outcomes: &single,
        exposure_limit: amount(3),
        resource_cursor: 1,
        fee_cursor: 2,
    };
    let once = select_funding_family_policy(problem, &[0], limits())
        .unwrap()
        .unwrap();
    let repeated = select_funding_family_policy(
        FundingFamilyOptimizationProblem {
            outcomes: &duplicates,
            ..problem
        },
        &[0, 0, 0],
        limits(),
    )
    .unwrap()
    .unwrap();
    assert_eq!(repeated.allocation().holds(), once.allocation().holds());
    assert_eq!(repeated.transitions().len(), 3);
    for transition in repeated.transitions() {
        assert_eq!(
            transition.resource_unrestricted(),
            once.transitions()[0].resource_unrestricted()
        );
        assert_eq!(
            transition.resource_next_cursor(),
            once.transitions()[0].resource_next_cursor()
        );
        assert_eq!(
            transition.fee_next_cursor(),
            once.transitions()[0].fee_next_cursor()
        );
        assert_eq!(
            transition.possible_fee_payers(),
            once.transitions()[0].possible_fee_payers()
        );
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities [2, 2], the obligations
// [1] and [2] and the exposure limit 4 are U256 token amounts (D1), so the literal amounts widen.
#[test]
fn malformed_semantic_groups_are_errors() {
    let capacities = amounts(&[2, 2]);
    let edges = vec![vec![true]; 2];
    let outcomes = [
        FundingOutcomeProblem {
            resources: FundingMinimaxProblem {
                capacities: &capacities,
                obligations: &[U256::ONE],
                eligible: &edges,
            },
            unit_fee_eligible: None,
        },
        FundingOutcomeProblem {
            resources: FundingMinimaxProblem {
                capacities: &capacities,
                obligations: &[amount(2)],
                eligible: &edges,
            },
            unit_fee_eligible: None,
        },
    ];
    let problem = FundingFamilyOptimizationProblem {
        capacities: &capacities,
        outcomes: &outcomes,
        exposure_limit: amount(4),
        resource_cursor: 0,
        fee_cursor: 0,
    };
    for groups in [&[0][..], &[0, 0][..], &[1, 2][..], &[0, 2][..], &[1, 0][..]] {
        assert!(select_funding_family_policy(problem, groups, limits()).is_err());
    }
}

// Added by the dev merge of 2026-11-18 (DR-138 item 22): one outcome draws MAX - 1 with a unit fee
// from the capacities [MAX, MAX] under the limit MAX. The fee-eligible capacity and the coordinate
// bound of the cursor search sum above the U256 maximum, so they exceed the total and the limit,
// as their BigInt sums do, and the additive bound, MAX, keeps the box covered. The cursors and the
// draws match the standalone policy (design section 6.5).
#[test]
fn exposure_sums_above_token_max_are_over_the_limit() {
    let capacities = [U256::MAX, U256::MAX];
    let below = U256::MAX
        .checked_sub(U256::ONE)
        .expect("the maximum is positive");
    let edges = [vec![true], vec![true]];
    let fees = [true, true];
    let resources = FundingMinimaxProblem {
        capacities: &capacities,
        obligations: &[below],
        eligible: &edges,
    };
    let outcomes = [FundingOutcomeProblem {
        resources,
        unit_fee_eligible: Some(&fees),
    }];
    let problem = FundingFamilyOptimizationProblem {
        capacities: &capacities,
        outcomes: &outcomes,
        exposure_limit: U256::MAX,
        resource_cursor: 0,
        fee_cursor: 0,
    };
    assert!(exact_sum(&capacities) > exact(below));
    assert!(exact(below) + exact(below) > exact(problem.exposure_limit));
    let family = select_funding_family_policy(problem, &[0], limits())
        .unwrap()
        .unwrap();
    let standalone = select_funding_with_unit_fee(resources, &fees, 0, 0, limits().search)
        .unwrap()
        .unwrap();
    assert!(family.transitions()[0].resource_unrestricted());
    assert_eq!(
        family.transitions()[0].resource_next_cursor(),
        standalone.resource_next_cursor()
    );
    assert_eq!(
        family.transitions()[0].fee_next_cursor(),
        Some(standalone.fee().next_cursor)
    );
    assert_eq!(
        family.allocation().outcomes()[0].resources(),
        standalone.resource_assignment()
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]
    #[test]
    fn generated_complete_family_marginals_match_independent_enumeration(
        capacities in prop::collection::vec(0_u64..=3, 2..=3),
        case_capacities in prop::array::uniform2(prop::array::uniform3(0_u64..=3)),
        demands in prop::array::uniform2(0_u64..=3),
        resource_bits in prop::array::uniform2(any::<u8>()),
        fee_bits in prop::array::uniform2(any::<u8>()),
        fee_present in prop::array::uniform2(any::<bool>()),
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the exposure limit is a U256
        // token amount (D1); the small generated value widens below. It was: `exposure in
        // 0_u128..=7,`
        exposure in 0_u64..=7,
        resource_cursor in any::<usize>(),
        fee_cursor in any::<usize>(),
    ) {
        let edges: Vec<Vec<Vec<bool>>> = resource_bits.iter().map(|bits| (0..capacities.len()).map(|i| vec![(bits & (1 << i)) != 0]).collect()).collect();
        let fee: Vec<Vec<bool>> = fee_bits.iter().map(|bits| (0..capacities.len()).map(|i| (bits & (1 << i)) != 0).collect()).collect();
        // Added by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the obligations
        // and the exposure limit are U256 token amounts (D1); the small generated values widen.
        let capacities: Vec<U256> = capacities.iter().copied().map(amount).collect();
        let case_capacities = case_capacities.map(|row| row.map(amount));
        let demands = demands.map(amount);
        let exposure = amount(exposure);
        let outcomes: Vec<_> = (0..2).map(|i| FundingOutcomeProblem {
            resources: FundingMinimaxProblem { capacities: &case_capacities[i][..capacities.len()], obligations: &demands[i..i+1], eligible: &edges[i] },
            unit_fee_eligible: fee_present[i].then_some(fee[i].as_slice()),
        }).collect();
        assert_projection_oracle(FundingFamilyOptimizationProblem {
            capacities: &capacities, outcomes: &outcomes, exposure_limit: exposure,
            resource_cursor: resource_cursor % capacities.len(), fee_cursor: fee_cursor % capacities.len(),
        });
    }

    #[test]
    fn generated_single_outcome_cursors_match_existing_policy(
        capacities in prop::collection::vec(0_u64..=3, 1..=4),
        demand in 0_u64..=4,
        resource_bits in any::<u8>(), fee_bits in any::<u8>(),
        resource_seed in any::<usize>(), fee_seed in any::<usize>(),
    ) {
        let edges: Vec<_> = (0..capacities.len()).map(|i| vec![(resource_bits & (1 << i)) != 0]).collect();
        let fees: Vec<_> = (0..capacities.len()).map(|i| (fee_bits & (1 << i)) != 0).collect();
        // Added by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the obligation
        // are U256 token amounts (D1); the small generated values widen.
        let capacities: Vec<U256> = capacities.iter().copied().map(amount).collect();
        let demand = amount(demand);
        let resources = FundingMinimaxProblem { capacities: &capacities, obligations: &[demand], eligible: &edges };
        let outcomes = [FundingOutcomeProblem { resources, unit_fee_eligible: Some(&fees) }];
        let resource_cursor = resource_seed % capacities.len();
        let fee_cursor = fee_seed % capacities.len();
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the exposure limit is the
        // checked U256 sum of the capacities (D1) instead of their u128 sum.
        // let family = select_funding_family_policy(FundingFamilyOptimizationProblem {
        //     capacities: &capacities, outcomes: &outcomes, exposure_limit: capacities.iter().map(|v| u128::from(*v)).sum(), resource_cursor, fee_cursor,
        let family = select_funding_family_policy(FundingFamilyOptimizationProblem {
            capacities: &capacities, outcomes: &outcomes, exposure_limit: amount_total(&capacities), resource_cursor, fee_cursor,
        }, &[0], limits()).unwrap();
        let standalone = select_funding_with_unit_fee(resources, &fees, resource_cursor, fee_cursor, limits().search).unwrap();
        prop_assert_eq!(family.is_some(), standalone.is_some());
        if let (Some(family), Some(standalone)) = (family, standalone) {
            prop_assert_eq!(family.transitions()[0].resource_next_cursor(), standalone.resource_next_cursor());
            prop_assert_eq!(family.transitions()[0].fee_next_cursor(), Some(standalone.fee().next_cursor));
            prop_assert_eq!(family.allocation().outcomes()[0].resources(), standalone.resource_assignment());
        }
    }
}
