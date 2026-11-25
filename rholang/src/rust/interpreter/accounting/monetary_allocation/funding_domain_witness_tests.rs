use std::num::NonZeroUsize;

// Added by the dev merge of 2026-11-18 (DR-138 item 22): the BigInt reference.
use num_bigint::BigInt;
use proptest::prelude::*;

use super::*;
// Added by the dev merge of 2026-11-18 (DR-138 item 22): the token-amount test helpers.
use crate::rust::interpreter::accounting::test_support::{
    amount, amounts, bounded_amounts, exact, exact_sum, token_amount,
};

fn limits() -> FundingSearchLimits {
    FundingSearchLimits {
        source_cap: NonZeroUsize::new(256).unwrap(),
        obligation_cap: NonZeroUsize::new(256).unwrap(),
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the demands and the
// contributions are U256 token amounts (D1).
// fn check(
//     capacity: &[u64],
//     demand: &[u64],
//     edges: &[Vec<bool>],
//     contribution: &[u64],
fn check(
    capacity: &[U256],
    demand: &[U256],
    edges: &[Vec<bool>],
    contribution: &[U256],
    selected: &[bool],
) -> Result<bool, FundingSearchError> {
    check_funding_domain_counterexample(
        capacity,
        demand,
        edges,
        FundingDomainCounterexampleView {
            contributions: contribution,
            selected_obligations: selected,
        },
        limits(),
    )
}

#[test]
fn combined_restriction_returns_the_formal_capped_counterexample() {
    let edges = [vec![false, false, true], vec![true, true, true]];
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities [3, 6], the demands
    // [2, 2, 2] and the contributions [3, 3], [4, 2], [3, 2] and [2, 4] are U256 token amounts
    // (D1), so the literal amounts widen.
    // let witness =
    //     build_funding_domain_counterexample(&[3, 6], &[2, 2, 2], &edges, &[true, false], limits())
    //         .unwrap()
    //         .unwrap();
    // assert_eq!(witness.view().contributions, &[3, 3]);
    // assert_eq!(witness.view().selected_obligations, &[true, true, false]);
    // assert_eq!(
    //     check(&[3, 6], &[2, 2, 2], &edges, &[3, 3], &[true, true, false]),
    //     Ok(true)
    // );
    // assert_eq!(
    //     check(&[3, 6], &[2, 2, 2], &edges, &[4, 2], &[true, true, false]),
    //     Ok(false)
    // );
    // assert_eq!(
    //     check(&[3, 6], &[2, 2, 2], &edges, &[3, 2], &[true, true, false]),
    //     Ok(false)
    // );
    // assert_eq!(
    //     check(&[3, 6], &[2, 2, 2], &edges, &[2, 4], &[true, true, false]),
    //     Ok(false)
    // );
    // assert_eq!(
    //     check(&[3, 6], &[2, 2, 2], &edges, &[3, 3], &[false, false, false]),
    //     Ok(false)
    // );
    // assert_eq!(
    //     check(
    //         &[3, 6],
    //         &[2, 2, 2],
    //         &[vec![true, true, true], vec![true, true, true]],
    //         &[3, 3],
    //         &[true, true, false]
    //     ),
    //     Ok(false)
    // );
    let capacity = amounts(&[3, 6]);
    let demand = amounts(&[2, 2, 2]);
    let witness =
        build_funding_domain_counterexample(&capacity, &demand, &edges, &[true, false], limits())
            .unwrap()
            .unwrap();
    assert_eq!(witness.view().contributions, amounts(&[3, 3]));
    assert_eq!(witness.view().selected_obligations, &[true, true, false]);
    assert_eq!(
        check(&capacity, &demand, &edges, &amounts(&[3, 3]), &[
            true, true, false
        ]),
        Ok(true)
    );
    assert_eq!(
        check(&capacity, &demand, &edges, &amounts(&[4, 2]), &[
            true, true, false
        ]),
        Ok(false)
    );
    assert_eq!(
        check(&capacity, &demand, &edges, &amounts(&[3, 2]), &[
            true, true, false
        ]),
        Ok(false)
    );
    assert_eq!(
        check(&capacity, &demand, &edges, &amounts(&[2, 4]), &[
            true, true, false
        ]),
        Ok(false)
    );
    assert_eq!(
        check(&capacity, &demand, &edges, &amounts(&[3, 3]), &[
            false, false, false
        ]),
        Ok(false)
    );
    assert_eq!(
        check(
            &capacity,
            &demand,
            &[vec![true, true, true], vec![true, true, true]],
            &amounts(&[3, 3]),
            &[true, true, false]
        ),
        Ok(false)
    );
}

#[test]
fn witnesses_preserve_wide_capacity_arithmetic_and_zero_semantics() {
    let edges = [vec![false, true], vec![true, true]];
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the demands and the
    // contributions are U256 token amounts (D1), so the literal amounts widen. The contributions
    // [2^64 - 1, 2^64 - 1] sum to 2^65 - 2, an ordinary value now, so the check keeps its outcome
    // but reaches it through `funded != total` (design section 7.7).
    // `contribution_sum_above_token_max_is_rejected` checks the overflow path at the U256 maximum.
    // let witness = build_funding_domain_counterexample(
    //     &[u64::MAX, u64::MAX],
    //     &[1, u64::MAX - 1],
    //     &edges,
    //     &[true, false],
    //     limits(),
    // )
    // .unwrap()
    // .unwrap();
    // assert_eq!(witness.view().contributions, &[u64::MAX, 0]);
    // assert_eq!(
    //     check(
    //         &[u64::MAX, u64::MAX],
    //         &[1, u64::MAX - 1],
    //         &edges,
    //         &[u64::MAX, u64::MAX],
    //         &[true, false]
    //     ),
    //     Ok(false)
    // );
    // assert_eq!(
    //     build_funding_domain_counterexample(
    //         &[u64::MAX, u64::MAX],
    //         &[],
    //         &[vec![], vec![]],
    //         &[true, false],
    //         limits()
    //     ),
    //     Ok(None)
    // );
    // assert_eq!(
    //     build_funding_domain_counterexample(
    //         &[1, 1],
    //         &[1, 1],
    //         &[vec![true, false], vec![true, true]],
    //         &[true, false],
    //         limits()
    //     ),
    //     Ok(None)
    // );
    let top = amount(u64::MAX);
    let wide = [top, top];
    let demand = [U256::ONE, amount(u64::MAX - 1)];
    let witness =
        build_funding_domain_counterexample(&wide, &demand, &edges, &[true, false], limits())
            .unwrap()
            .unwrap();
    assert_eq!(witness.view().contributions, &[top, U256::ZERO]);
    assert_eq!(
        check(&wide, &demand, &edges, &wide, &[true, false]),
        Ok(false)
    );
    assert_eq!(
        build_funding_domain_counterexample(
            &wide,
            &[],
            &[vec![], vec![]],
            &[true, false],
            limits()
        ),
        Ok(None)
    );
    let ones = amounts(&[1, 1]);
    assert_eq!(
        build_funding_domain_counterexample(
            &ones,
            &ones,
            &[vec![true, false], vec![true, true]],
            &[true, false],
            limits()
        ),
        Ok(None)
    );
}

#[test]
fn malformed_witnesses_and_insufficient_aggregate_capacity_are_explicit_errors() {
    let edges = [vec![false], vec![true]];
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the demands and the
    // contributions are U256 token amounts (D1), so the literal amounts 0, 1 and 3 widen, and the
    // overflow case moves to the U256 maximum (design section 6.3).
    // assert_eq!(
    //     check(&[1, 1], &[1], &edges, &[1], &[true]),
    //     Err(FundingAssignmentError::InvalidDimensions.into())
    // );
    // assert_eq!(
    //     check(&[1, 1], &[1], &edges, &[1, 0], &[]),
    //     Err(FundingAssignmentError::InvalidDimensions.into())
    // );
    // assert_eq!(
    //     check(&[1, 1], &[1], &[vec![], vec![true]], &[1, 0], &[true]),
    //     Err(FundingAssignmentError::InvalidDimensions.into())
    // );
    // assert_eq!(
    //     check(&[], &[], &[], &[], &[]),
    //     Err(FundingAssignmentError::EmptySources.into())
    // );
    // assert_eq!(
    //     build_funding_domain_counterexample(&[1, 1], &[3], &edges, &[true, false], limits()),
    //     Err(FundingAssignmentError::InsufficientSourceCapacity.into())
    // );
    // assert_eq!(
    //     build_funding_domain_counterexample(&[1, 1], &[1], &edges, &[true], limits()),
    //     Err(FundingAssignmentError::InvalidDimensions.into())
    // );
    // assert_eq!(
    //     build_funding_domain_counterexample(
    //         &[1],
    //         &[u64::MAX, 1],
    //         &[vec![true, true]],
    //         &[true],
    //         limits()
    //     ),
    //     Err(FundingAssignmentError::Overflow.into())
    // );
    // let tiny = FundingSearchLimits {
    //     source_cap: NonZeroUsize::new(1).unwrap(),
    //     obligation_cap: NonZeroUsize::new(1).unwrap(),
    // };
    // assert_eq!(
    //     build_funding_domain_counterexample(&[1, 1], &[1], &edges, &[true, false], tiny),
    //     Err(FundingAssignmentError::TooManySources.into())
    // );
    // assert_eq!(
    //     build_funding_domain_counterexample(&[1], &[1, 1], &[vec![true, true]], &[true], tiny),
    //     Err(FundingAssignmentError::TooManyObligations.into())
    // );
    let one = [U256::ONE];
    let ones = [U256::ONE, U256::ONE];
    let draws = [U256::ONE, U256::ZERO];
    assert_eq!(
        check(&ones, &one, &edges, &one, &[true]),
        Err(FundingAssignmentError::InvalidDimensions.into())
    );
    assert_eq!(
        check(&ones, &one, &edges, &draws, &[]),
        Err(FundingAssignmentError::InvalidDimensions.into())
    );
    assert_eq!(
        check(&ones, &one, &[vec![], vec![true]], &draws, &[true]),
        Err(FundingAssignmentError::InvalidDimensions.into())
    );
    assert_eq!(
        check(&[], &[], &[], &[], &[]),
        Err(FundingAssignmentError::EmptySources.into())
    );
    assert_eq!(
        build_funding_domain_counterexample(&ones, &[amount(3)], &edges, &[true, false], limits()),
        Err(FundingAssignmentError::InsufficientSourceCapacity.into())
    );
    assert_eq!(
        build_funding_domain_counterexample(&ones, &one, &edges, &[true], limits()),
        Err(FundingAssignmentError::InvalidDimensions.into())
    );
    assert_eq!(
        build_funding_domain_counterexample(
            &one,
            &[U256::MAX, U256::ONE],
            &[vec![true, true]],
            &[true],
            limits()
        ),
        Err(FundingAssignmentError::Overflow.into())
    );
    let tiny = FundingSearchLimits {
        source_cap: NonZeroUsize::new(1).unwrap(),
        obligation_cap: NonZeroUsize::new(1).unwrap(),
    };
    assert_eq!(
        build_funding_domain_counterexample(&ones, &one, &edges, &[true, false], tiny),
        Err(FundingAssignmentError::TooManySources.into())
    );
    assert_eq!(
        build_funding_domain_counterexample(&one, &ones, &[vec![true, true]], &[true], tiny),
        Err(FundingAssignmentError::TooManyObligations.into())
    );
}

// Added by the dev merge of 2026-11-18 (DR-138 item 22): the contributions [MAX, MAX] sum above
// the U256 maximum, so the checker rejects them through its checked contribution sum (design
// sections 6.3 and 7.7).
#[test]
fn contribution_sum_above_token_max_is_rejected() {
    let edges = [vec![false, true], vec![true, true]];
    let wide = [U256::MAX, U256::MAX];
    let below = U256::MAX
        .checked_sub(U256::ONE)
        .expect("the maximum is positive");
    assert!(exact_sum(&wide) > exact(U256::MAX));
    assert_eq!(
        check(&wide, &[U256::ONE, below], &edges, &wide, &[true, false]),
        Ok(false)
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn arbitrary_cut_witnesses_match_wide_integer_bounds(
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the demands
        // are full-range U256 token amounts (D1), and the bounds are BigInt sums instead of u128
        // sums (design sections 6.2 and 6.5). Half of the demand vectors sum to at most 2^256 - 1;
        // the other half are unbounded, so the reference expects Overflow exactly when the BigInt
        // sum of the demands exceeds the U256 maximum.
        // capacity in prop::collection::vec(any::<u64>(), 1..130),
        // demand in prop::collection::vec(0_u64..1_000_000, 0..9),
        // selectors in prop::collection::vec(any::<bool>(), 129),
        // bits in prop::collection::vec(any::<bool>(), 1032),
        //     ) {
        // let edges: Vec<Vec<bool>> = (0..capacity.len()).map(|i|
        //     (0..demand.len()).map(|j| bits[i * 8 + j]).collect()).collect();
        // let selected = &selectors[..capacity.len()];
        // let total: u128 = demand.iter().copied().map(u128::from).sum();
        // let available: u128 = capacity.iter().copied().map(u128::from).sum();
        // let outcome = build_funding_domain_counterexample(&capacity, &demand, &edges, selected, limits());
        // if available < total {
        //     prop_assert_eq!(outcome, Err(FundingAssignmentError::InsufficientSourceCapacity.into()));
        // } else {
        //     let selected_capacity: u128 = capacity.iter().zip(selected).filter(|(_, selected)| **selected)
        //         .map(|(amount, _)| u128::from(*amount)).sum();
        //     let neighbor_demand: u128 = demand.iter().enumerate().filter(|(j, _)|
        //         selected.iter().zip(&edges).any(|(selected, row)| *selected && row[*j]))
        //         .map(|(_, amount)| u128::from(*amount)).sum();
        //     let witness = outcome.unwrap();
        //     if total.min(selected_capacity) > neighbor_demand {
        //         prop_assert!(witness.is_some());
        //     }
        //     if let Some(witness) = witness {
        //         let view = witness.view();
        //         prop_assert_eq!(view.contributions.iter().copied().map(u128::from).sum::<u128>(), total);
        //         prop_assert!(view.contributions.iter().zip(&capacity).all(|(draw, cap)| draw <= cap));
        //         let selected_draw: u128 = view.contributions.iter().zip(selected).filter(|(_, selected)| **selected)
        //             .map(|(draw, _)| u128::from(*draw)).sum();
        //         prop_assert_eq!(selected_draw, total.min(selected_capacity));
        //         let unfunded_demand: u128 = demand.iter().zip(view.selected_obligations).filter(|(_, chosen)| **chosen)
        //             .map(|(amount, _)| u128::from(*amount)).sum();
        //         let neighboring_supply: u128 = view.contributions.iter().zip(&edges).filter(|(_, row)|
        //             row.iter().zip(view.selected_obligations).any(|(allowed, chosen)| *allowed && *chosen))
        //             .map(|(amount, _)| u128::from(*amount)).sum();
        capacity in prop::collection::vec(token_amount(), 1..130),
        demand in (0_usize..9).prop_flat_map(|count| prop_oneof![
            bounded_amounts(count),
            prop::collection::vec(token_amount(), count),
        ]),
        selectors in prop::collection::vec(any::<bool>(), 129),
        bits in prop::collection::vec(any::<bool>(), 1032),
    ) {
        let edges: Vec<Vec<bool>> = (0..capacity.len()).map(|i|
            (0..demand.len()).map(|j| bits[i * 8 + j]).collect()).collect();
        let selected = &selectors[..capacity.len()];
        let total = exact_sum(&demand);
        let available = exact_sum(&capacity);
        let outcome = build_funding_domain_counterexample(&capacity, &demand, &edges, selected, limits());
        if total > exact(U256::MAX) {
            prop_assert_eq!(outcome, Err(FundingAssignmentError::Overflow.into()));
        } else if available < total {
            prop_assert_eq!(outcome, Err(FundingAssignmentError::InsufficientSourceCapacity.into()));
        } else {
            let selected_capacity: BigInt = capacity.iter().zip(selected).filter(|(_, selected)| **selected)
                .map(|(amount, _)| exact(*amount)).sum();
            let neighbor_demand: BigInt = demand.iter().enumerate().filter(|(j, _)|
                selected.iter().zip(&edges).any(|(selected, row)| *selected && row[*j]))
                .map(|(_, amount)| exact(*amount)).sum();
            let witness = outcome.unwrap();
            if total.clone().min(selected_capacity.clone()) > neighbor_demand {
                prop_assert!(witness.is_some());
            }
            if let Some(witness) = witness {
                let view = witness.view();
                prop_assert_eq!(exact_sum(view.contributions), total.clone());
                prop_assert!(view.contributions.iter().zip(&capacity).all(|(draw, cap)| draw <= cap));
                let selected_draw: BigInt = view.contributions.iter().zip(selected).filter(|(_, selected)| **selected)
                    .map(|(draw, _)| exact(*draw)).sum();
                prop_assert_eq!(selected_draw, total.clone().min(selected_capacity));
                let unfunded_demand: BigInt = demand.iter().zip(view.selected_obligations).filter(|(_, chosen)| **chosen)
                    .map(|(amount, _)| exact(*amount)).sum();
                let neighboring_supply: BigInt = view.contributions.iter().zip(&edges).filter(|(_, row)|
                    row.iter().zip(view.selected_obligations).any(|(allowed, chosen)| *allowed && *chosen))
                    .map(|(amount, _)| exact(*amount)).sum();
                prop_assert!(neighboring_supply < unfunded_demand);
            }
        }
    }
}
