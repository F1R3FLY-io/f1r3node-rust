use std::num::NonZeroUsize;

use proptest::prelude::*;

use super::*;
// Added by the dev merge of 2026-11-18 (DR-138 item 22): the token-amount test helpers.
use crate::rust::interpreter::accounting::test_support::{amount, amount_rows, amounts};

fn limits(n: usize, m: usize) -> FundingSearchLimits {
    FundingSearchLimits {
        source_cap: NonZeroUsize::new(n.max(1)).unwrap(),
        obligation_cap: NonZeroUsize::new(m.max(1)).unwrap(),
    }
}

fn permutations(values: &mut [usize], start: usize, result: &mut Vec<Vec<usize>>) {
    if start == values.len() {
        result.push(values.to_vec());
        return;
    }
    for index in start..values.len() {
        values.swap(start, index);
        permutations(values, start + 1, result);
        values.swap(start, index);
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities [2, 3, 2] and the
// obligations [1, 2, 1] are U256 token amounts (D1), so the literal amounts widen.
#[test]
fn every_source_and_obligation_permutation_selects_identical_named_results() {
    let source_keys: [&[u8]; 3] = [b"wallet:a", b"wallet:b", b"wallet:c"];
    let obligation_keys: [&[u8]; 3] = [b"resource:a", b"resource:b", b"resource:c"];
    let capacities = amounts(&[2, 3, 2]);
    let obligations = amounts(&[1, 2, 1]);
    let eligible = [vec![true, false, true], vec![true; 3], vec![
        false, true, true,
    ]];
    let original = FundingMinimaxProblem {
        capacities: &capacities,
        obligations: &obligations,
        eligible: &eligible,
    };
    let baseline =
        canonicalize_funding_problem(original, &source_keys, &obligation_keys, limits(3, 3))
            .unwrap();
    let mut orders = Vec::new();
    permutations(&mut [0, 1, 2], 0, &mut orders);
    for rows in &orders {
        for columns in &orders {
            let capacity: Vec<_> = rows.iter().map(|i| capacities[*i]).collect();
            let demand: Vec<_> = columns.iter().map(|j| obligations[*j]).collect();
            let edges: Vec<Vec<_>> = rows
                .iter()
                .map(|i| columns.iter().map(|j| eligible[*i][*j]).collect())
                .collect();
            let sources: Vec<_> = rows.iter().map(|i| source_keys[*i]).collect();
            let targets: Vec<_> = columns.iter().map(|j| obligation_keys[*j]).collect();
            let problem = FundingMinimaxProblem {
                capacities: &capacity,
                obligations: &demand,
                eligible: &edges,
            };
            let canonical =
                canonicalize_funding_problem(problem, &sources, &targets, limits(3, 3)).unwrap();
            assert_eq!(canonical.source_keys(), baseline.source_keys());
            assert_eq!(canonical.obligation_keys(), baseline.obligation_keys());
            for cursor in 0..3 {
                let actual = canonical.select(cursor, limits(3, 3)).unwrap();
                assert_eq!(actual, baseline.select(cursor, limits(3, 3)).unwrap());
                let FundingPolicyResult::Selected(selection) = actual else {
                    panic!("the captured graph is feasible");
                };
                let restored = canonical
                    .restore_assignment(selection.assignment())
                    .unwrap();
                assert!(canonical
                    .verify_assignment(cursor, &restored, selection.next_cursor(), limits(3, 3),)
                    .unwrap());
                let checked = problem.check_assignment(&restored, limits(3, 3)).unwrap();
                for (i, identity) in sources.iter().enumerate() {
                    let selected = canonical
                        .source_keys()
                        .iter()
                        .position(|key| key == identity)
                        .unwrap();
                    assert_eq!(
                        checked.source_debits()[i],
                        selection.totals().source_debits()[selected]
                    );
                }
            }
        }
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities [2, 2], the obligations
// [1, 1] and [1, 2] and the total 2 are U256 token amounts (D1), so the literal amounts widen.
#[test]
fn repeated_obligations_retain_multiplicity_but_cannot_hide_different_terms() {
    let problem = FundingMinimaxProblem {
        capacities: &amounts(&[2, 2]),
        obligations: &amounts(&[1, 1]),
        eligible: &[vec![true; 2], vec![true; 2]],
    };
    let keys: [&[u8]; 2] = [b"same-resource", b"same-resource"];
    let canonical =
        canonicalize_funding_problem(problem, &[b"b", b"a"], &keys, limits(2, 2)).unwrap();
    assert_eq!(canonical.obligation_keys().len(), 2);
    assert_eq!(canonical.problem().obligations, amounts(&[1, 1]));
    let FundingPolicyResult::Selected(selection) = canonical.select(0, limits(2, 2)).unwrap()
    else {
        panic!("two resource occurrences are funded");
    };
    assert_eq!(selection.totals().total(), amount(2));
    for changed in [
        FundingMinimaxProblem {
            obligations: &amounts(&[1, 2]),
            ..problem
        },
        FundingMinimaxProblem {
            eligible: &[vec![true, false], vec![true; 2]],
            ..problem
        },
    ] {
        assert_eq!(
            canonicalize_funding_problem(changed, &[b"a", b"b"], &keys, limits(2, 2)),
            Err(FundingIdentityError::InconsistentObligation)
        );
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities [1, 1] and the obligation
// [2] are U256 token amounts (D1), so the literal amounts widen.
#[test]
fn custody_aliases_must_be_resolved_before_canonical_allocation() {
    let problem = FundingMinimaxProblem {
        capacities: &amounts(&[1, 1]),
        obligations: &[amount(2)],
        eligible: &[vec![true], vec![true]],
    };
    assert_eq!(
        canonicalize_funding_problem(problem, &[b"same", b"same"], &[b"resource"], limits(2, 1)),
        Err(FundingIdentityError::DuplicateSource)
    );
    assert_eq!(
        canonicalize_funding_problem(problem, &[b"a"], &[b"resource"], limits(2, 1)),
        Err(FundingIdentityError::InvalidIdentityDimensions)
    );
    assert_eq!(
        canonicalize_funding_problem(problem, &[b"", b"b"], &[b"resource"], limits(2, 1)),
        Err(FundingIdentityError::EmptyIdentity)
    );
    assert!(matches!(
        canonicalize_funding_problem(problem, &[b"a", b"b"], &[b"resource"], limits(1, 1)),
        Err(FundingIdentityError::Search(
            FundingSearchError::InvalidProblem(FundingAssignmentError::TooManySources)
        ))
    ));
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacity [4], the obligations [1; 4]
// and the cells [7, 8, 9, 10] are U256 token amounts (D1), so the literal amounts widen.
#[test]
fn location_authority_and_provenance_bytes_remain_distinct() {
    let keys: [&[u8]; 4] = [
        b"slot:a|authority:x|terms:old",
        b"slot:b|authority:x|terms:old",
        b"slot:a|authority:y|terms:old",
        b"slot:a|authority:x|terms:new",
    ];
    let problem = FundingMinimaxProblem {
        capacities: &[amount(4)],
        obligations: &[U256::ONE; 4],
        eligible: &[vec![true; 4]],
    };
    let canonical =
        canonicalize_funding_problem(problem, &[b"wallet"], &keys, limits(1, 4)).unwrap();
    let mut sorted = keys.to_vec();
    sorted.sort();
    assert_eq!(canonical.obligation_keys(), sorted);
    assert_eq!(
        canonical
            .restore_assignment(&[amounts(&[7, 8, 9, 10])])
            .unwrap(),
        vec![keys
            .iter()
            .map(|key| amount(7 + sorted.iter().position(|value| value == key).unwrap() as u64))
            .collect::<Vec<_>>()]
    );
}

#[test]
fn empty_obligations_and_large_cohorts_preserve_source_identity() {
    for count in [1, 2, 3, 64, 65, 129] {
        let names: Vec<_> = (0..count as u64).rev().map(u64::to_be_bytes).collect();
        let keys: Vec<_> = names.iter().map(|key| key.as_slice()).collect();
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the cells are
        // U256 token amounts (D1). The full-capacity cohort runs at the old maximum, 2^64 - 1, and
        // at the U256 maximum (design section 6.2, lines 182-200).
        // let capacity = vec![u64::MAX; count];
        // let edges = vec![vec![]; count];
        // let canonical = canonicalize_funding_problem(
        //     FundingMinimaxProblem {
        //         capacities: &capacity,
        //         obligations: &[],
        //         eligible: &edges,
        //     },
        //     &keys,
        //     &[],
        //     limits(count, 0),
        // )
        // .unwrap();
        // assert_eq!(canonical.source_keys().len(), count);
        // assert!(canonical
        //     .source_keys()
        //     .windows(2)
        //     .all(|pair| pair[0] < pair[1]));
        // assert_eq!(
        //     canonical.restore_assignment(&vec![vec![]; count]).unwrap(),
        //     vec![Vec::<u64>::new(); count]
        // );
        // let FundingPolicyResult::Selected(selection) =
        //     canonical.select(count - 1, limits(count, 0)).unwrap()
        // else {
        //     panic!("zero funding is feasible");
        // };
        // assert_eq!(selection.next_cursor(), None);
        // assert!(canonical
        //     .verify_assignment(count - 1, &vec![vec![]; count], None, limits(count, 0),)
        //     .unwrap());
        // assert!(!canonical
        //     .verify_assignment(count - 1, &vec![vec![]; count], Some(0), limits(count, 0),)
        //     .unwrap());
        for top in [amount(u64::MAX), U256::MAX] {
            let capacity = vec![top; count];
            let edges = vec![vec![]; count];
            let canonical = canonicalize_funding_problem(
                FundingMinimaxProblem {
                    capacities: &capacity,
                    obligations: &[],
                    eligible: &edges,
                },
                &keys,
                &[],
                limits(count, 0),
            )
            .unwrap();
            assert_eq!(canonical.source_keys().len(), count);
            assert!(canonical
                .source_keys()
                .windows(2)
                .all(|pair| pair[0] < pair[1]));
            assert_eq!(
                canonical.restore_assignment(&vec![vec![]; count]).unwrap(),
                vec![Vec::<U256>::new(); count]
            );
            let FundingPolicyResult::Selected(selection) =
                canonical.select(count - 1, limits(count, 0)).unwrap()
            else {
                panic!("zero funding is feasible");
            };
            assert_eq!(selection.next_cursor(), None);
            assert!(canonical
                .verify_assignment(count - 1, &vec![vec![]; count], None, limits(count, 0))
                .unwrap());
            assert!(!canonical
                .verify_assignment(count - 1, &vec![vec![]; count], Some(0), limits(count, 0))
                .unwrap());
        }
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities [4, 4] and [1, 1], the
// obligations [3] and [1, 1] and the cells are U256 token amounts (D1), so the literal amounts
// widen.
#[test]
fn presentation_rejects_feasible_unfair_and_wrong_tie_assignments() {
    let canonical = canonicalize_funding_problem(
        FundingMinimaxProblem {
            capacities: &amounts(&[4, 4]),
            obligations: &[amount(3)],
            eligible: &[vec![true], vec![true]],
        },
        &[b"a", b"b"],
        &[b"q"],
        limits(2, 1),
    )
    .unwrap();
    let FundingPolicyResult::Selected(selected) = canonical.select(0, limits(2, 1)).unwrap() else {
        panic!("feasible fixture");
    };
    assert_eq!(selected.assignment(), amount_rows(&[vec![2], vec![1]]));
    for assignment in [
        amount_rows(&[vec![3], vec![0]]),
        amount_rows(&[vec![1], vec![2]]),
    ] {
        canonical
            .problem()
            .check_assignment(&assignment, limits(2, 1))
            .unwrap();
        assert!(!canonical
            .verify_assignment(0, &assignment, selected.next_cursor(), limits(2, 1))
            .unwrap());
    }
    assert!(!canonical
        .verify_assignment(0, selected.assignment(), None, limits(2, 1))
        .unwrap());
    assert!(!canonical
        .verify_assignment(0, &[vec![amount(2)]], selected.next_cursor(), limits(2, 1))
        .unwrap());
    assert!(!canonical
        .verify_assignment(
            0,
            &[amounts(&[2, 0]), vec![U256::ONE]],
            selected.next_cursor(),
            limits(2, 1)
        )
        .unwrap());

    let tied = canonicalize_funding_problem(
        FundingMinimaxProblem {
            capacities: &amounts(&[1, 1]),
            obligations: &amounts(&[1, 1]),
            eligible: &[vec![true; 2], vec![true; 2]],
        },
        &[b"a", b"b"],
        &[b"x", b"y"],
        limits(2, 2),
    )
    .unwrap();
    let FundingPolicyResult::Selected(selected) = tied.select(0, limits(2, 2)).unwrap() else {
        panic!("feasible fixture");
    };
    assert_eq!(
        selected.assignment(),
        amount_rows(&[vec![0, 1], vec![1, 0]])
    );
    let noncanonical = amount_rows(&[vec![1, 0], vec![0, 1]]);
    assert_eq!(
        tied.problem()
            .check_assignment(&noncanonical, limits(2, 2))
            .unwrap(),
        *selected.totals()
    );
    assert!(!tied
        .verify_assignment(0, &noncanonical, selected.next_cursor(), limits(2, 2))
        .unwrap());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]
    #[test]
    fn generated_presentations_match_the_recomputed_named_policy(
        capacities in prop::array::uniform2(0_u64..=4),
        obligations in prop::array::uniform2(0_u64..=3),
        edges in prop::array::uniform4(any::<bool>()),
        candidate in prop::array::uniform4(0_u64..=3),
        cursor in 0usize..2,
        next in prop::option::of(0usize..3),
    ) {
        let eligible = [edges[..2].to_vec(), edges[2..].to_vec()];
        // Added by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the obligations
        // and the proposed cells are U256 token amounts (D1); the small generated u64 values widen.
        let capacities = capacities.map(amount);
        let obligations = obligations.map(amount);
        let candidate = candidate.map(amount);
        let proposed = [candidate[..2].to_vec(), candidate[2..].to_vec()];
        let canonical = canonicalize_funding_problem(
            FundingMinimaxProblem { capacities: &capacities, obligations: &obligations, eligible: &eligible },
            &[b"b", b"a"], &[b"y", b"x"], limits(2, 2),
        ).unwrap();
        let expected = match canonical.select(cursor, limits(2, 2)).unwrap() {
            FundingPolicyResult::Infeasible { .. } => false,
            FundingPolicyResult::Selected(selection) => {
                let restored = canonical.restore_assignment(selection.assignment()).unwrap();
                prop_assert!(canonical.verify_assignment(cursor, &restored, selection.next_cursor(), limits(2, 2)).unwrap());
                let agrees = (0..2).all(|i| (0..2).all(|j| proposed[1-i][1-j] == selection.assignment()[i][j]));
                next == selection.next_cursor() && agrees
            }
        };
        prop_assert_eq!(canonical.verify_assignment(cursor, &proposed, next, limits(2, 2)).unwrap(), expected);
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacity [2] and the obligation [1]
// are U256 token amounts (D1), so the literal amounts widen.
#[test]
fn presentation_verification_accepts_the_selection_and_rejects_an_invalid_cursor() {
    let canonical = canonicalize_funding_problem(
        FundingMinimaxProblem {
            capacities: &[amount(2)],
            obligations: &[U256::ONE],
            eligible: &[vec![true]],
        },
        &[b"a"],
        &[b"q"],
        limits(1, 1),
    )
    .unwrap();
    let FundingPolicyResult::Selected(selected) = canonical.select(0, limits(1, 1)).unwrap() else {
        panic!("feasible fixture");
    };
    assert!(canonical
        .verify_assignment(
            0,
            selected.assignment(),
            selected.next_cursor(),
            limits(1, 1),
        )
        .unwrap());
    assert!(matches!(
        canonical.verify_assignment(
            1,
            selected.assignment(),
            selected.next_cursor(),
            limits(1, 1)
        ),
        Err(FundingSearchError::InvalidPriorityCursor)
    ));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]
    #[test]
    fn merge_order_matches_byte_order_and_preserves_every_occurrence(
        keys in prop::collection::vec(prop::collection::vec(any::<u8>(), 0..32), 0..130),
    ) {
        let references: Vec<_> = keys.iter().map(Vec::as_slice).collect();
        let order = key_order(&references).unwrap();
        let actual: Vec<_> = order.iter().map(|index| references[*index]).collect();
        let mut expected = references.clone(); expected.sort();
        prop_assert_eq!(actual, expected);
        let mut indices = order; indices.sort_unstable();
        prop_assert_eq!(indices, (0..keys.len()).collect::<Vec<_>>());
    }
}
