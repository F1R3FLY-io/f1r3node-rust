use std::num::NonZeroUsize;

// Added by the dev merge of 2026-11-18 (DR-138 item 22): dev's token amount.
use shared::rust::u256::U256;
use thiserror::Error;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FundingAssignmentTotals {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the debits and the total are U256
    // token amounts (D1).
    // source_debits: Vec<u64>,
    // total: u64,
    source_debits: Vec<U256>,
    total: U256,
}

impl FundingAssignmentTotals {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): U256 token amounts (D1).
    // pub fn source_debits(&self) -> &[u64] { &self.source_debits }
    //
    // pub fn total(&self) -> u64 { self.total }
    pub fn source_debits(&self) -> &[U256] { &self.source_debits }

    pub fn total(&self) -> U256 { self.total }
}

#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum FundingAssignmentError {
    #[error("funding assignment requires at least one physical source")]
    EmptySources,
    #[error("funding assignment exceeds the configured source cap")]
    TooManySources,
    #[error("funding assignment exceeds the configured obligation cap")]
    TooManyObligations,
    #[error("funding assignment dimensions do not match sources and obligations")]
    InvalidDimensions,
    #[error("funding assignment uses an ineligible source-to-obligation edge")]
    IneligibleDraw,
    #[error("funding assignment exceeds a source capacity")]
    InsufficientSourceCapacity,
    #[error("funding assignment does not exactly cover an obligation")]
    ObligationMismatch,
    #[error("funding assignment arithmetic overflow")]
    Overflow,
}

pub fn check_funding_assignment(
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, obligations and
    // assignment cells are U256 token amounts (D1).
    // capacities: &[u64],
    // obligations: &[u64],
    // eligible: &[Vec<bool>],
    // assignment: &[Vec<u64>],
    capacities: &[U256],
    obligations: &[U256],
    eligible: &[Vec<bool>],
    assignment: &[Vec<U256>],
    source_cap: NonZeroUsize,
    obligation_cap: NonZeroUsize,
) -> Result<FundingAssignmentTotals, FundingAssignmentError> {
    let sources = capacities.len();
    let count = obligations.len();
    if sources == 0 {
        return Err(FundingAssignmentError::EmptySources);
    }
    if sources > source_cap.get() {
        return Err(FundingAssignmentError::TooManySources);
    }
    if count > obligation_cap.get() {
        return Err(FundingAssignmentError::TooManyObligations);
    }
    if eligible.len() != sources
        || assignment.len() != sources
        || eligible.iter().any(|row| row.len() != count)
        || assignment.iter().any(|row| row.len() != count)
    {
        return Err(FundingAssignmentError::InvalidDimensions);
    }

    let mut source_debits = Vec::with_capacity(sources);
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the funded amounts and the total are
    // U256 token amounts (D1). The checked sums below keep FundingAssignmentError::Overflow, which
    // now fires above U256::MAX.
    // let mut funded = vec![0_u64; count];
    // let mut total = 0_u64;
    let mut funded = vec![U256::ZERO; count];
    let mut total = U256::ZERO;
    for ((row, permitted), capacity) in assignment.iter().zip(eligible).zip(capacities) {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the debit of a source is a U256
        // token amount (D1).
        // let mut debit = 0_u64;
        let mut debit = U256::ZERO;
        for ((amount, allowed), obligation_total) in row.iter().zip(permitted).zip(&mut funded) {
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the amount is a U256 token
            // amount (D1). It was: `if *amount != 0 && !allowed {`
            if !amount.is_zero() && !allowed {
                return Err(FundingAssignmentError::IneligibleDraw);
            }
            debit = debit
                .checked_add(*amount)
                .ok_or(FundingAssignmentError::Overflow)?;
            *obligation_total = obligation_total
                .checked_add(*amount)
                .ok_or(FundingAssignmentError::Overflow)?;
        }
        if debit > *capacity {
            return Err(FundingAssignmentError::InsufficientSourceCapacity);
        }
        total = total
            .checked_add(debit)
            .ok_or(FundingAssignmentError::Overflow)?;
        source_debits.push(debit);
    }
    if funded != obligations {
        return Err(FundingAssignmentError::ObligationMismatch);
    }
    Ok(FundingAssignmentTotals {
        source_debits,
        total,
    })
}

#[cfg(test)]
mod tests {
    // Added by the dev merge of 2026-11-18 (DR-138 item 22): the BigInt oracle.
    use num_bigint::BigInt;
    use proptest::prelude::*;

    use super::*;
    // Added by the dev merge of 2026-11-18 (DR-138 item 22): the token-amount test helpers.
    use crate::rust::interpreter::accounting::test_support::{
        amount, amount_rows, amounts, bounded_amounts, exact, exact_sum, from_exact, token_amount,
    };

    fn cap(value: usize) -> NonZeroUsize { NonZeroUsize::new(value).unwrap() }

    fn check(
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the obligations
        // and the cells are U256 token amounts (D1).
        // capacities: &[u64],
        // obligations: &[u64],
        // eligible: &[Vec<bool>],
        // assignment: &[Vec<u64>],
        //     ) -> Result<FundingAssignmentTotals, FundingAssignmentError> {
        capacities: &[U256],
        obligations: &[U256],
        eligible: &[Vec<bool>],
        assignment: &[Vec<U256>],
    ) -> Result<FundingAssignmentTotals, FundingAssignmentError> {
        check_funding_assignment(
            capacities,
            obligations,
            eligible,
            assignment,
            cap(64),
            cap(64),
        )
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the amounts are U256 token amounts
    // (D1), so the reference computes in BigInt instead of u128, and the total bound is the U256
    // maximum.
    // fn reference_valid(
    //     capacities: &[u64],
    //     obligations: &[u64],
    //     eligible: &[Vec<bool>],
    //     assignment: &[Vec<u64>],
    // ) -> bool {
    //     let rows: Vec<u128> = assignment
    //         .iter()
    //         .map(|row| row.iter().copied().map(u128::from).sum())
    //         .collect();
    //     let columns: Vec<u128> = (0..obligations.len())
    //         .map(|column| assignment.iter().map(|row| u128::from(row[column])).sum())
    //         .collect();
    //     rows.iter().sum::<u128>() <= u128::from(u64::MAX)
    //         && rows
    //             .iter()
    //             .zip(capacities)
    //             .all(|(draw, cap)| *draw <= u128::from(*cap))
    //         && columns
    //             .iter()
    //             .zip(obligations)
    //             .all(|(draw, need)| *draw == u128::from(*need))
    //         && assignment.iter().zip(eligible).all(|(row, allowed)| {
    //             row.iter()
    //                 .zip(allowed)
    //                 .all(|(amount, permitted)| *amount == 0 || *permitted)
    //         })
    // }
    fn reference_valid(
        capacities: &[U256],
        obligations: &[U256],
        eligible: &[Vec<bool>],
        assignment: &[Vec<U256>],
    ) -> bool {
        let rows: Vec<BigInt> = assignment.iter().map(|row| exact_sum(row)).collect();
        let columns: Vec<BigInt> = (0..obligations.len())
            .map(|column| assignment.iter().map(|row| exact(row[column])).sum())
            .collect();
        rows.iter().sum::<BigInt>() <= exact(U256::MAX)
            && rows
                .iter()
                .zip(capacities)
                .all(|(draw, cap)| *draw <= exact(*cap))
            && columns
                .iter()
                .zip(obligations)
                .all(|(draw, need)| *draw == exact(*need))
            && assignment.iter().zip(eligible).all(|(row, allowed)| {
                row.iter()
                    .zip(allowed)
                    .all(|(amount, permitted)| amount.is_zero() || *permitted)
            })
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the amounts are U256 token amounts
    // (D1), so the literal amounts widen: the capacities and obligations [1, 1], the assignments
    // [[0, 1], [1, 0]] and [[1, 1], [0, 0]], the debits [1, 1] and the total 2.
    #[test]
    fn greedy_failure_does_not_imply_infeasibility() {
        let eligible = vec![vec![true, true], vec![true, false]];
        let ones = amounts(&[1, 1]);
        let valid = check(
            &ones,
            &ones,
            &eligible,
            &amount_rows(&[vec![0, 1], vec![1, 0]]),
        )
        .unwrap();
        assert_eq!(valid.source_debits(), ones);
        assert_eq!(valid.total(), amount(2));
        assert_eq!(
            check(
                &ones,
                &ones,
                &eligible,
                &amount_rows(&[vec![1, 1], vec![0, 0]])
            ),
            Err(FundingAssignmentError::InsufficientSourceCapacity)
        );
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the amounts are U256 token amounts
    // (D1), so the literal amounts widen: the capacities [2, 10], the obligations [2, 1], the
    // assignments [[2, 0], [0, 1]] and [[1, 0], [1, 1]], and the debits [2, 1].
    #[test]
    fn aggregate_equal_shares_do_not_override_eligibility() {
        let eligible = vec![vec![true, true], vec![false, true]];
        let capacities = amounts(&[2, 10]);
        let obligations = amounts(&[2, 1]);
        let valid = check(
            &capacities,
            &obligations,
            &eligible,
            &amount_rows(&[vec![2, 0], vec![0, 1]]),
        )
        .unwrap();
        assert_eq!(valid.source_debits(), amounts(&[2, 1]));
        assert_eq!(
            check(
                &capacities,
                &obligations,
                &eligible,
                &amount_rows(&[vec![1, 0], vec![1, 1]])
            ),
            Err(FundingAssignmentError::IneligibleDraw)
        );
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the amounts are U256 token amounts
    // (D1), so the literal amounts widen: the capacities [1, 1] and [1, 0], the obligation [1], the
    // assignments [[1], [0]] and [[0], [1]], and the totals 1 and 2. U256 has no `+`, so the
    // reserve is the BigInt sum of the maximums.
    #[test]
    fn restricted_exclusive_branches_need_distinct_reservations() {
        let first = vec![vec![true], vec![false]];
        let second = vec![vec![false], vec![true]];
        let ones = amounts(&[1, 1]);
        let a = check(
            &ones,
            &[U256::ONE],
            &first,
            &amount_rows(&[vec![1], vec![0]]),
        )
        .unwrap();
        let b = check(
            &ones,
            &[U256::ONE],
            &second,
            &amount_rows(&[vec![0], vec![1]]),
        )
        .unwrap();
        assert_eq!(a.total(), U256::ONE);
        assert_eq!(b.total(), U256::ONE);
        let reserve: BigInt = a
            .source_debits()
            .iter()
            .zip(b.source_debits())
            .map(|(a, b)| exact((*a).max(*b)))
            .sum();
        assert_eq!(reserve, BigInt::from(2_u8));
        assert!(check(
            &amounts(&[1, 0]),
            &[U256::ONE],
            &second,
            &amount_rows(&[vec![0], vec![1]])
        )
        .is_err());
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the amounts are U256 token amounts
    // (D1), so the literal amounts 0, 1 and 2 widen.
    #[test]
    fn dimensions_and_independent_caps_are_enforced() {
        assert_eq!(
            check(&[], &[], &[], &[]),
            Err(FundingAssignmentError::EmptySources)
        );
        assert_eq!(
            check(&[U256::ONE], &[U256::ONE], &[], &[vec![U256::ONE]]),
            Err(FundingAssignmentError::InvalidDimensions)
        );
        assert_eq!(
            check(&[U256::ONE], &[U256::ONE], &[vec![true]], &[vec![]]),
            Err(FundingAssignmentError::InvalidDimensions)
        );
        assert_eq!(
            check(&[U256::ONE], &[U256::ONE], &[vec![]], &[vec![U256::ONE]]),
            Err(FundingAssignmentError::InvalidDimensions)
        );
        assert_eq!(
            check_funding_assignment(
                &[U256::ONE, U256::ONE],
                &[],
                &[vec![], vec![]],
                &[vec![], vec![]],
                cap(1),
                cap(2)
            ),
            Err(FundingAssignmentError::TooManySources)
        );
        assert_eq!(
            check_funding_assignment(
                &[amount(2)],
                &[U256::ONE, U256::ONE],
                &[vec![true, true]],
                &[vec![U256::ONE, U256::ONE]],
                cap(1),
                cap(1)
            ),
            Err(FundingAssignmentError::TooManyObligations)
        );
        assert_eq!(
            check(&[U256::ZERO], &[], &[vec![]], &[vec![]])
                .unwrap()
                .total(),
            U256::ZERO
        );
    }

    #[test]
    fn arithmetic_does_not_wrap_or_saturate() {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the amounts are U256 token
        // amounts (D1), so the boundary moves to the U256 maximum. At the old maximum, 2^64 - 1,
        // the three overflow cases are ordinary values now;
        // `u64_boundary_amounts_are_ordinary_values` checks them.
        // let max = u64::MAX;
        // assert_eq!(
        //     check(&[max], &[max], &[vec![true]], &[vec![max]])
        //         .unwrap()
        //         .total(),
        //     max
        // );
        // assert_eq!(
        //     check(&[max], &[max, 1], &[vec![true, true]], &[vec![max, 1]]),
        //     Err(FundingAssignmentError::Overflow)
        // );
        // assert_eq!(
        //     check(&[max, 1], &[max], &[vec![true], vec![true]], &[
        //         vec![max],
        //         vec![1]
        //     ]),
        //     Err(FundingAssignmentError::Overflow)
        // );
        // assert_eq!(
        //     check(
        //         &[max, 1],
        //         &[max, 1],
        //         &[vec![true, true], vec![true, true]],
        //         &[vec![max, 0], vec![0, 1]]
        //     ),
        //     Err(FundingAssignmentError::Overflow)
        // );
        //     }
        let max = U256::MAX;
        let one = U256::ONE;
        let zero = U256::ZERO;
        assert_eq!(
            check(&[max], &[max], &[vec![true]], &[vec![max]])
                .unwrap()
                .total(),
            max
        );
        assert_eq!(
            check(&[max], &[max, one], &[vec![true, true]], &[vec![max, one]]),
            Err(FundingAssignmentError::Overflow)
        );
        assert_eq!(
            check(&[max, one], &[max], &[vec![true], vec![true]], &[
                vec![max],
                vec![one]
            ]),
            Err(FundingAssignmentError::Overflow)
        );
        assert_eq!(
            check(
                &[max, one],
                &[max, one],
                &[vec![true, true], vec![true, true]],
                &[vec![max, zero], vec![zero, one]]
            ),
            Err(FundingAssignmentError::Overflow)
        );
    }

    // Added by the dev merge of 2026-11-18 (DR-138 item 22): the three overflow cases of
    // `arithmetic_does_not_wrap_or_saturate` at the old maximum, 2^64 - 1, are ordinary values now
    // (design section 6.3): the capacity check, the coverage check and a total of 2^64.
    #[test]
    fn u64_boundary_amounts_are_ordinary_values() {
        let max = amount(u64::MAX);
        let one = U256::ONE;
        let zero = U256::ZERO;
        assert_eq!(
            check(&[max], &[max, one], &[vec![true, true]], &[vec![max, one]]),
            Err(FundingAssignmentError::InsufficientSourceCapacity)
        );
        assert_eq!(
            check(&[max, one], &[max], &[vec![true], vec![true]], &[
                vec![max],
                vec![one]
            ]),
            Err(FundingAssignmentError::ObligationMismatch)
        );
        assert_eq!(
            check(
                &[max, one],
                &[max, one],
                &[vec![true, true], vec![true, true]],
                &[vec![max, zero], vec![zero, one]]
            )
            .unwrap()
            .total(),
            U256::from_u128(1_u128 << 64)
        );
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the amounts are U256 token amounts
    // (D1), so the literal amounts 0, 2, 3 and 4 widen.
    #[test]
    fn obligation_coverage_is_exact() {
        assert_eq!(
            check(&[amount(4)], &[amount(3)], &[vec![true]], &[vec![amount(
                2
            )]]),
            Err(FundingAssignmentError::ObligationMismatch)
        );
        assert_eq!(
            check(&[amount(4)], &[amount(3)], &[vec![true]], &[vec![amount(
                4
            )]]),
            Err(FundingAssignmentError::ObligationMismatch)
        );
        assert_eq!(
            check(&[U256::ZERO], &[U256::ZERO], &[vec![false]], &[vec![
                U256::ZERO
            ]])
            .unwrap()
            .total(),
            U256::ZERO
        );
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the amounts are U256 token amounts
    // (D1), so the literal amounts widen: the capacities 3 and 0, the cells [1, 2], the obligations
    // `count as u64` and `2 * count as u64`, and the total `3 * count as u64`.
    #[test]
    fn every_configured_source_arity_is_supported() {
        for maximum in [1, 3, 64, 128] {
            for count in 1..=maximum {
                let count_amount = u64::try_from(count).expect("a small count");
                let capacities = vec![amount(3); count];
                let obligations = [amount(count_amount), amount(2 * count_amount)];
                let eligible = vec![vec![true, true]; count];
                let assignment = vec![amounts(&[1, 2]); count];
                let result = check_funding_assignment(
                    &capacities,
                    &obligations,
                    &eligible,
                    &assignment,
                    cap(maximum),
                    cap(2),
                )
                .unwrap();
                assert_eq!(result.source_debits(), capacities);
                assert_eq!(result.total(), amount(3 * count_amount));
            }
            assert_eq!(
                check_funding_assignment(
                    &vec![U256::ZERO; maximum + 1],
                    &[],
                    &vec![vec![]; maximum + 1],
                    &vec![vec![]; maximum + 1],
                    cap(maximum),
                    cap(2),
                ),
                Err(FundingAssignmentError::TooManySources)
            );
        }
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the obligations and
    // the flows are U256 token amounts (D1); the enumerated u64 values widen, and the total 2
    // widens.
    #[test]
    fn complete_small_candidate_sets_match_the_formal_feasibility_oracle() {
        for left in 0_u64..=2 {
            for right in 0_u64..=2 {
                for graph in 0_u8..16 {
                    let a = graph & 1 != 0;
                    let b = graph & 2 != 0;
                    let c = graph & 4 != 0;
                    let d = graph & 8 != 0;
                    let eligible = vec![vec![a, b], vec![c, d]];
                    let expected = (left >= 2 && a && b)
                        || (right >= 2 && c && d)
                        || (left >= 1 && right >= 1 && ((a && d) || (b && c)));
                    let mut accepted = 0;
                    for encoded in 0_u64..81 {
                        let flows = amount_rows(&[vec![encoded % 3, (encoded / 3) % 3], vec![
                            (encoded / 9) % 3,
                            (encoded / 27) % 3,
                        ]]);
                        let capacities = amounts(&[left, right]);
                        let ones = amounts(&[1, 1]);
                        let checked = check(&capacities, &ones, &eligible, &flows);
                        assert_eq!(
                            checked.is_ok(),
                            reference_valid(&capacities, &ones, &eligible, &flows)
                        );
                        if let Ok(candidate) = checked {
                            accepted += 1;
                            assert_eq!(candidate.total(), amount(2));
                            assert!(flows
                                .iter()
                                .flatten()
                                .all(|amount| *amount <= candidate.total()));
                        }
                    }
                    assert_eq!(
                        accepted > 0,
                        expected,
                        "capacities=({left},{right}), graph={graph}"
                    );
                }
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn assignments_match_independent_wide_integer_oracle(
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the flows, the capacities
            // and the demands are full-range U256 token amounts (D1), and the reference computes in
            // BigInt. They were u8, u16 and u16 values.
            // raw in any::<[[u8; 3]; 3]>(), allowed in any::<[[bool; 3]; 3]>(),
            // capacities in any::<[u16; 3]>(), demands in any::<[u16; 3]>()
            //         ) {
            // let flows: Vec<Vec<u64>> = raw.iter().map(|row| row.iter().map(|v| u64::from(*v)).collect()).collect();
            // let eligible: Vec<Vec<bool>> = allowed.iter().map(|row| row.to_vec()).collect();
            // let caps: Vec<u64> = capacities.iter().map(|v| u64::from(*v)).collect();
            // let needs: Vec<u64> = demands.iter().map(|v| u64::from(*v)).collect();
            flows in proptest::collection::vec(proptest::collection::vec(token_amount(), 3), 3),
            allowed in any::<[[bool; 3]; 3]>(),
            caps in proptest::collection::vec(token_amount(), 3),
            needs in proptest::collection::vec(token_amount(), 3)
        ) {
            let eligible: Vec<Vec<bool>> = allowed.iter().map(|row| row.to_vec()).collect();
            prop_assert_eq!(check(&caps, &needs, &eligible, &flows).is_ok(), reference_valid(&caps, &needs, &eligible, &flows));
        }

        #[test]
        fn feasible_witnesses_conserve_and_reorder(
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the flows and the slack are
            // full-range U256 token amounts (D1). The nine flows sum to at most 2^256 - 1, each
            // capacity clamps its row sum plus the slack at the U256 maximum, and the sums are
            // BigInt sums. They were u8 values.
            // raw in any::<[[u8; 3]; 3]>(), extra in any::<[u8; 3]>()
            //         ) {
            // let mut flows: Vec<Vec<u64>> = raw.iter().map(|row| row.iter().map(|v| u64::from(*v)).collect()).collect();
            // let mut eligible: Vec<Vec<bool>> = flows.iter().map(|row| row.iter().map(|v| *v != 0).collect()).collect();
            // let mut caps: Vec<u64> = flows.iter().zip(extra).map(|(row, slack)| row.iter().sum::<u64>() + u64::from(slack)).collect();
            // let mut needs: Vec<u64> = (0..3).map(|col| flows.iter().map(|row| row[col]).sum()).collect();
            // let before = check(&caps, &needs, &eligible, &flows).unwrap();
            // prop_assert_eq!(before.total(), needs.iter().sum::<u64>());
            raw in bounded_amounts(9), extra in proptest::collection::vec(token_amount(), 3)
        ) {
            let mut flows: Vec<Vec<U256>> = raw.chunks(3).map(|row| row.to_vec()).collect();
            let mut eligible: Vec<Vec<bool>> = flows.iter().map(|row| row.iter().map(|v| !v.is_zero()).collect()).collect();
            let mut caps: Vec<U256> = flows.iter().zip(extra).map(|(row, slack)| from_exact(&(exact_sum(row) + exact(slack)).min(exact(U256::MAX)))).collect();
            let mut needs: Vec<U256> = (0..3).map(|col| from_exact(&exact_sum(&flows.iter().map(|row| row[col]).collect::<Vec<_>>()))).collect();
            let before = check(&caps, &needs, &eligible, &flows).unwrap();
            prop_assert_eq!(exact(before.total()), exact_sum(&needs));
            prop_assert!(reference_valid(&caps, &needs, &eligible, &flows));
            caps.reverse(); flows.reverse(); eligible.reverse(); needs.reverse();
            for row in &mut flows { row.reverse(); }
            for row in &mut eligible { row.reverse(); }
            let after = check(&caps, &needs, &eligible, &flows).unwrap();
            let mut expected = before.source_debits().to_vec(); expected.reverse();
            prop_assert_eq!(after.source_debits(), expected.as_slice());
            prop_assert_eq!(before.total(), after.total());
        }
    }
}
