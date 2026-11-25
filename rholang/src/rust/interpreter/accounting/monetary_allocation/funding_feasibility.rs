use std::num::NonZeroUsize;

// Added by the dev merge of 2026-11-18 (DR-138 item 22): dev's token amount.
use shared::rust::u256::U256;
use thiserror::Error;

use super::funding_adjacency::advance_adjacency;
#[cfg(test)]
use super::funding_arithmetic::checked_residual_transfer;
use super::funding_augmentation::augment_edge;
use super::funding_discovery::discover_parent;
use super::funding_graph::add_edge;
#[cfg(test)]
use super::funding_graph::ResidualEdge;
use super::{
    check_funding_assignment, check_funding_deficit, FundingAssignmentError,
    FundingAssignmentTotals,
};

#[cfg(test)]
#[path = "funding_search_properties.rs"]
mod search_properties;
#[cfg(test)]
#[path = "funding_domain_properties.rs"]
mod domain_properties;

#[derive(Clone, Copy, Debug)]
pub struct FundingSearchLimits {
    pub source_cap: NonZeroUsize,
    pub obligation_cap: NonZeroUsize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FundingFeasibility {
    Feasible {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the assignment cells are U256
        // token amounts (D1). It was: `assignment: Vec<Vec<u64>>,`
        assignment: Vec<Vec<U256>>,
        totals: FundingAssignmentTotals,
    },
    Infeasible {
        selected_obligations: Vec<bool>,
    },
}

#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum FundingSearchError {
    #[error(transparent)]
    InvalidProblem(#[from] FundingAssignmentError),
    #[error("funding search allocation failed")]
    AllocationFailed,
    #[error("funding search arithmetic overflow")]
    Overflow,
    #[error("funding search result failed independent verification")]
    InvalidResult,
    #[error("funding source lower bound exceeds its upper bound")]
    InvalidSourceBounds,
    #[error("funding priority cursor is outside the source cohort")]
    InvalidPriorityCursor,
    #[error("funding assignment entry is outside the captured matrix")]
    InvalidAssignmentCell,
    #[error("exact funding contributions do not equal the total obligation")]
    UnequalFundingTotals,
}

const ABSENT: usize = usize::MAX;

fn reserved_vec<T>(capacity: usize) -> Result<Vec<T>, FundingSearchError> {
    let mut result = Vec::new();
    result
        .try_reserve_exact(capacity)
        .map_err(|_| FundingSearchError::AllocationFailed)?;
    Ok(result)
}

pub(in crate::rust::interpreter::accounting) fn filled_vec<T: Clone>(
    count: usize,
    value: T,
) -> Result<Vec<T>, FundingSearchError> {
    let mut result = reserved_vec(count)?;
    result.resize(count, value);
    Ok(result)
}

pub fn solve_funding_feasibility(
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the obligations
    // are U256 token amounts (D1).
    // capacities: &[u64],
    // obligations: &[u64],
    capacities: &[U256],
    obligations: &[U256],
    eligible: &[Vec<bool>],
    limits: FundingSearchLimits,
) -> Result<FundingFeasibility, FundingSearchError> {
    let sources = capacities.len();
    let count = obligations.len();
    if sources == 0 {
        return Err(FundingAssignmentError::EmptySources.into());
    }
    if sources > limits.source_cap.get() {
        return Err(FundingAssignmentError::TooManySources.into());
    }
    if count > limits.obligation_cap.get() {
        return Err(FundingAssignmentError::TooManyObligations.into());
    }
    let vertices = sources
        .checked_add(count)
        .and_then(|n| n.checked_add(2))
        .ok_or(FundingSearchError::Overflow)?;
    if eligible.len() != sources || eligible.iter().any(|row| row.len() != count) {
        return Err(FundingAssignmentError::InvalidDimensions.into());
    }
    let total = obligations
        .iter()
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the obligations are U256 token
        // amounts (D1). Overflow now fires above U256::MAX. It was: `.try_fold(0_u64, |sum, amount|
        // sum.checked_add(*amount))`
        .try_fold(U256::ZERO, |sum, amount| sum.checked_add(*amount))
        .ok_or(FundingAssignmentError::Overflow)?;
    let allowed = eligible
        .iter()
        .flatten()
        .filter(|permitted| **permitted)
        .count();
    let directed_edges = allowed
        .checked_add(sources)
        .and_then(|n| n.checked_add(count))
        .and_then(|n| n.checked_mul(2))
        .ok_or(FundingSearchError::Overflow)?;
    let mut edges = reserved_vec(directed_edges)?;
    let mut heads = filled_vec(vertices, ABSENT)?;
    let first_obligation = sources + 1;
    let sink = vertices - 1;
    for (i, capacity) in capacities.iter().enumerate() {
        add_edge(&mut edges, &mut heads, 0, i + 1, (*capacity).min(total));
    }
    for (i, row) in eligible.iter().enumerate() {
        for (j, permitted) in row.iter().enumerate() {
            if *permitted {
                add_edge(&mut edges, &mut heads, i + 1, first_obligation + j, total);
            }
        }
    }
    for (j, amount) in obligations.iter().enumerate() {
        add_edge(&mut edges, &mut heads, first_obligation + j, sink, *amount);
    }
    let mut parents = filled_vec(vertices, ABSENT)?;
    let mut queue = reserved_vec(vertices)?;
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the funded amount is a U256 token
    // amount (D1). It was: `let mut funded = 0_u64;`
    let mut funded = U256::ZERO;
    #[cfg(test)]
    let mut progress = search_properties::FundingProgress::new(funded, total);
    #[cfg(test)]
    tests::assert_residual_state(capacities, obligations, eligible, &edges, &heads, funded);
    while funded < total {
        parents.fill(ABSENT);
        parents[0] = 0;
        queue.clear();
        queue.push(0);
        let mut cursor = 0;
        #[cfg(test)]
        search_properties::assert_search_state(&edges, &heads, &parents, &queue, cursor);
        while cursor < queue.len() && parents[sink] == ABSENT {
            #[cfg(test)]
            let scan = search_properties::SearchStepSnapshot::new(&queue, cursor);
            let node = queue[cursor];
            cursor += 1;
            let mut adjacency_cursor = heads[node];
            while adjacency_cursor != ABSENT {
                let index = advance_adjacency(&edges, &mut adjacency_cursor)
                    .ok_or(FundingSearchError::InvalidResult)?;
                let edge = &edges[index];
                discover_parent(edge, index, &mut parents, &mut queue);
            }
            #[cfg(test)]
            scan.assert_completed(&queue, cursor);
            #[cfg(test)]
            search_properties::assert_search_state(&edges, &heads, &parents, &queue, cursor);
        }
        if parents[sink] == ABSENT {
            #[cfg(test)]
            assert_eq!(
                cursor,
                queue.len(),
                "unsuccessful search must exhaust its queue"
            );
            #[cfg(test)]
            tests::assert_closed_cut(capacities, obligations, eligible, &edges, &parents, funded);
            let mut selected = reserved_vec(count)?;
            selected.extend((0..count).map(|j| parents[first_obligation + j] == ABSENT));
            match check_funding_deficit(
                capacities,
                obligations,
                eligible,
                &selected,
                limits.source_cap,
                limits.obligation_cap,
            ) {
                Ok(true) => {
                    return Ok(FundingFeasibility::Infeasible {
                        selected_obligations: selected,
                    })
                }
                _ => return Err(FundingSearchError::InvalidResult),
            }
        }
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a checked U256 difference (D1).
        // Its guard (funded < total) makes the check unreachable. It was: `let mut amount = total -
        // funded;`
        let remaining = total
            .checked_sub(funded)
            .ok_or(FundingSearchError::InvalidResult)?;
        let mut amount = remaining;
        let mut node = sink;
        while node != 0 {
            let index = parents[node];
            amount = amount.min(edges[index].capacity);
            node = edges[index ^ 1].to;
        }
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the path amount is a U256 token
        // amount (D1). It was: `if amount == 0 {`
        if amount.is_zero() {
            return Err(FundingSearchError::InvalidResult);
        }
        #[cfg(test)]
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the checked remaining amount
        // (D1). It was: `tests::assert_augmenting_path(&edges, &parents, sink, amount, total -
        // funded);`
        tests::assert_augmenting_path(&edges, &parents, sink, amount, remaining);
        #[cfg(test)]
        let augmentation =
            search_properties::AugmentationSnapshot::new(&edges, &parents, sink, amount);
        node = sink;
        while node != 0 {
            let index = parents[node];
            node =
                augment_edge(&mut edges, index, amount).ok_or(FundingSearchError::InvalidResult)?;
        }
        funded = funded
            .checked_add(amount)
            .ok_or(FundingSearchError::InvalidResult)?;
        #[cfg(test)]
        progress.record(funded, amount);
        #[cfg(test)]
        augmentation.assert_completed(&edges);
        #[cfg(test)]
        tests::assert_residual_state(capacities, obligations, eligible, &edges, &heads, funded);
    }
    let mut assignment = reserved_vec(sources)?;
    for _ in 0..sources {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the assignment cells are U256
        // token amounts (D1). It was: `assignment.push(filled_vec(count, 0_u64)?);`
        assignment.push(filled_vec(count, U256::ZERO)?);
    }
    for index in (0..edges.len()).step_by(2) {
        let from = edges[index ^ 1].to;
        let to = edges[index].to;
        if (1..first_obligation).contains(&from) && (first_obligation..sink).contains(&to) {
            assignment[from - 1][to - first_obligation] = edges[index ^ 1].capacity;
        }
    }
    let totals = check_funding_assignment(
        capacities,
        obligations,
        eligible,
        &assignment,
        limits.source_cap,
        limits.obligation_cap,
    )
    .map_err(|_| FundingSearchError::InvalidResult)?;
    Ok(FundingFeasibility::Feasible { assignment, totals })
}

#[cfg(test)]
mod tests {
    // Added by the dev merge of 2026-11-18 (DR-138 item 22): the BigInt references.
    use num_bigint::BigInt;
    use proptest::prelude::*;

    use super::*;
    // Added by the dev merge of 2026-11-18 (DR-138 item 22): the token-amount test helpers and the
    // divisor 2.
    use crate::rust::interpreter::accounting::monetary_allocation::TWO;
    use crate::rust::interpreter::accounting::test_support::{
        amount, amount_rows, amount_total, amounts, exact, exact_sum, from_exact, token_amount,
    };

    fn residual_assignment(
        edges: &[ResidualEdge],
        sources: usize,
        obligations: usize,
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the assignment cells are U256 token
        // amounts (D1). It was: `) -> Vec<Vec<u64>> {`
    ) -> Vec<Vec<U256>> {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the assignment cells are U256
        // token amounts (D1). It was: `let mut assignment = vec![vec![0; obligations]; sources];`
        let mut assignment = vec![vec![U256::ZERO; obligations]; sources];
        for index in (0..edges.len()).step_by(2) {
            let from = edges[index ^ 1].to;
            let to = edges[index].to;
            if (1..=sources).contains(&from)
                && (sources + 1..sources + 1 + obligations).contains(&to)
            {
                assignment[from - 1][to - sources - 1] = edges[index ^ 1].capacity;
            }
        }
        assignment
    }

    pub(super) fn assert_residual_state(
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the obligations
        // and the funded amount are U256 token amounts (D1). The production caller checked that the
        // obligations sum to a token amount.
        // capacities: &[u64],
        // obligations: &[u64],
        // eligible: &[Vec<bool>],
        // edges: &[ResidualEdge],
        // heads: &[usize],
        // funded: u64,
        //     ) {
        // let sources = capacities.len();
        // let count = obligations.len();
        // let total: u64 = obligations.iter().sum();
        capacities: &[U256],
        obligations: &[U256],
        eligible: &[Vec<bool>],
        edges: &[ResidualEdge],
        heads: &[usize],
        funded: U256,
    ) {
        let sources = capacities.len();
        let count = obligations.len();
        let total = amount_total(obligations);
        let sink = sources + count + 1;
        search_properties::assert_unique_funding_pairs(edges);
        let mut expected = Vec::new();
        for (i, capacity) in capacities.iter().enumerate() {
            expected.push((0, i + 1, (*capacity).min(total)));
        }
        for (i, row) in eligible.iter().enumerate() {
            for (j, permitted) in row.iter().enumerate() {
                if *permitted {
                    expected.push((i + 1, sources + 1 + j, total));
                }
            }
        }
        for (j, demand) in obligations.iter().enumerate() {
            expected.push((sources + 1 + j, sink, *demand));
        }
        assert_eq!(edges.len(), 2 * expected.len());
        for (index, (from, to, capacity)) in expected.into_iter().enumerate() {
            let forward = &edges[2 * index];
            let reverse = &edges[2 * index + 1];
            assert_eq!(forward.to, to);
            assert_eq!(reverse.to, from);
            assert_eq!(
                // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the paired capacities
                // are U256 token amounts (D1), so their sum is a BigInt sum instead of a u128 sum.
                // u128::from(forward.capacity) + u128::from(reverse.capacity),
                // u128::from(capacity),
                exact(forward.capacity) + exact(reverse.capacity),
                exact(capacity),
                "paired residual capacities must conserve original capacity"
            );
        }
        let mut seen = vec![false; edges.len()];
        assert_eq!(heads.len(), sink + 1);
        for (node, head) in heads.iter().enumerate() {
            let mut index = *head;
            while index != ABSENT {
                assert!(
                    !seen[index],
                    "each residual edge belongs to exactly one adjacency list"
                );
                seen[index] = true;
                assert_eq!(edges[index ^ 1].to, node);
                index = edges[index].next;
            }
        }
        assert!(seen.into_iter().all(|value| value));
        let assignment = residual_assignment(edges, sources, count);
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the cells, the capacities and
        // the funded amount are U256 token amounts (D1), so the row, column and funded sums are
        // BigInt sums instead of u128 sums.
        // let mut columns = vec![0_u128; count];
        // let mut sum = 0_u128;
        // for (i, row) in assignment.iter().enumerate() {
        //     let draw: u128 = row.iter().copied().map(u128::from).sum();
        //     assert!(draw <= u128::from(capacities[i].min(total)));
        //     assert_eq!(
        //         draw,
        //         u128::from(edges[2 * i + 1].capacity),
        //         "source flow must equal assigned row"
        //     );
        //     sum += draw;
        //     for (j, amount) in row.iter().enumerate() {
        //         assert!(*amount == 0 || eligible[i][j]);
        //         columns[j] += u128::from(*amount);
        //     }
        // }
        // let sink_edges_start = edges.len() - 2 * count;
        // for (j, (draw, demand)) in columns.iter().zip(obligations).enumerate() {
        //     assert!(*draw <= u128::from(*demand));
        //     assert_eq!(
        //         *draw,
        //         u128::from(edges[sink_edges_start + 2 * j + 1].capacity)
        //     );
        // }
        // assert_eq!(sum, columns.iter().sum::<u128>());
        // assert_eq!(
        //     sum,
        //     u128::from(funded),
        //     "funded counter must equal projected assignment"
        // );
        let mut columns = vec![BigInt::from(0_u8); count];
        let mut sum = BigInt::from(0_u8);
        for (i, row) in assignment.iter().enumerate() {
            let draw = exact_sum(row);
            assert!(draw <= exact(capacities[i].min(total)));
            assert_eq!(
                draw,
                exact(edges[2 * i + 1].capacity),
                "source flow must equal assigned row"
            );
            sum += &draw;
            for (j, amount) in row.iter().enumerate() {
                assert!(amount.is_zero() || eligible[i][j]);
                columns[j] += exact(*amount);
            }
        }
        let sink_edges_start = edges.len() - 2 * count;
        for (j, (draw, demand)) in columns.iter().zip(obligations).enumerate() {
            assert!(*draw <= exact(*demand));
            assert_eq!(*draw, exact(edges[sink_edges_start + 2 * j + 1].capacity));
        }
        assert_eq!(sum, columns.iter().sum::<BigInt>());
        assert_eq!(
            sum,
            exact(funded),
            "funded counter must equal projected assignment"
        );
        assert!(funded <= total);
        search_properties::assert_projection_identities(edges, sources, count);
        search_properties::assert_graph_relation(
            capacities,
            obligations,
            eligible,
            &assignment,
            edges,
        );
    }

    pub(super) fn assert_closed_cut(
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the obligations,
        // the cells and the funded amount are U256 token amounts (D1). The production caller
        // checked that the obligations sum to a token amount, and the row and column sums are
        // BigInt sums.
        // capacities: &[u64],
        // obligations: &[u64],
        // eligible: &[Vec<bool>],
        // edges: &[ResidualEdge],
        // parents: &[usize],
        // funded: u64,
        //     ) {
        // let sources = capacities.len();
        // let total: u64 = obligations.iter().sum();
        // assert!(funded < total);
        // let assignment = residual_assignment(edges, sources, obligations.len());
        // let mut columns = vec![0_u64; obligations.len()];
        // for (i, row) in assignment.iter().enumerate() {
        //     let draw: u64 = row.iter().sum();
        //     assert!(draw < total);
        //     if parents[i + 1] == ABSENT {
        //         assert_eq!(draw, capacities[i].min(total));
        //         assert_eq!(draw, capacities[i]);
        //     }
        //     for (j, amount) in row.iter().enumerate() {
        //         assert!(*amount < total);
        //         columns[j] += amount;
        capacities: &[U256],
        obligations: &[U256],
        eligible: &[Vec<bool>],
        edges: &[ResidualEdge],
        parents: &[usize],
        funded: U256,
    ) {
        let sources = capacities.len();
        let total = amount_total(obligations);
        assert!(funded < total);
        let assignment = residual_assignment(edges, sources, obligations.len());
        let mut columns = vec![BigInt::from(0_u8); obligations.len()];
        for (i, row) in assignment.iter().enumerate() {
            let draw = exact_sum(row);
            assert!(draw < exact(total));
            if parents[i + 1] == ABSENT {
                assert_eq!(draw, exact(capacities[i].min(total)));
                assert_eq!(draw, exact(capacities[i]));
            }
            for (j, amount) in row.iter().enumerate() {
                assert!(*amount < total);
                columns[j] += exact(*amount);
                if parents[i + 1] != ABSENT && eligible[i][j] {
                    assert_ne!(
                        parents[sources + 1 + j],
                        ABSENT,
                        "forward residual edge must preserve reachability"
                    );
                }
                // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the cell is a U256 token
                // amount (D1). It was: `if parents[sources + 1 + j] != ABSENT && *amount != 0 {`
                if parents[sources + 1 + j] != ABSENT && !amount.is_zero() {
                    assert_ne!(
                        parents[i + 1],
                        ABSENT,
                        "reverse residual edge must preserve reachability"
                    );
                }
                if parents[i + 1] == ABSENT && parents[sources + 1 + j] != ABSENT {
                    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the cell is a U256
                    // token amount (D1). It was: `assert_eq!(*amount, 0);`
                    assert_eq!(*amount, U256::ZERO);
                }
            }
        }
        for (j, draw) in columns.iter().enumerate() {
            if parents[sources + 1 + j] != ABSENT {
                assert_eq!(
                    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the column sum is a
                    // BigInt sum (D1). It was: `*draw, obligations[j],`
                    *draw,
                    exact(obligations[j]),
                    "reachable obligation must be saturated when the sink is unreachable"
                );
            }
        }
        let selected: Vec<bool> = (0..obligations.len())
            .map(|j| parents[sources + 1 + j] == ABSENT)
            .collect();
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the
        // obligations are U256 token amounts (D1), so the supply, delivered and required sums are
        // BigInt sums instead of u128 sums.
        // let mut supply = 0_u128;
        // for (i, capacity) in capacities.iter().enumerate() {
        //     if eligible[i]
        //         .iter()
        //         .zip(&selected)
        //         .any(|(allowed, chosen)| *allowed && *chosen)
        //     {
        //         assert_eq!(parents[i + 1], ABSENT);
        //         supply += u128::from(*capacity);
        //     }
        // }
        // let delivered: u128 = columns
        //     .iter()
        //     .zip(&selected)
        //     .filter(|(_, chosen)| **chosen)
        //     .map(|(amount, _)| u128::from(*amount))
        //     .sum();
        // let required: u128 = obligations
        //     .iter()
        //     .zip(&selected)
        //     .filter(|(_, chosen)| **chosen)
        //     .map(|(amount, _)| u128::from(*amount))
        //     .sum();
        let mut supply = BigInt::from(0_u8);
        for (i, capacity) in capacities.iter().enumerate() {
            if eligible[i]
                .iter()
                .zip(&selected)
                .any(|(allowed, chosen)| *allowed && *chosen)
            {
                assert_eq!(parents[i + 1], ABSENT);
                supply += exact(*capacity);
            }
        }
        let delivered: BigInt = columns
            .iter()
            .zip(&selected)
            .filter(|(_, chosen)| **chosen)
            .map(|(amount, _)| amount)
            .sum();
        let required: BigInt = obligations
            .iter()
            .zip(&selected)
            .filter(|(_, chosen)| **chosen)
            .map(|(amount, _)| exact(*amount))
            .sum();
        assert_eq!(supply, delivered);
        assert!(delivered < required);
    }

    pub(super) fn assert_augmenting_path(
        edges: &[ResidualEdge],
        parents: &[usize],
        sink: usize,
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the path amount and the
        // remaining amount are U256 token amounts (D1), so the vertex balances are BigInt values
        // instead of i128 values.
        // amount: u64,
        // remaining: u64,
        //     ) {
        // assert!(amount > 0 && amount <= remaining);
        // let mut node = sink;
        // let mut seen = vec![false; parents.len()];
        // let mut boundary = vec![0_i128; parents.len()];
        amount: U256,
        remaining: U256,
    ) {
        assert!(!amount.is_zero() && amount <= remaining);
        let mut node = sink;
        let mut seen = vec![false; parents.len()];
        let mut boundary = vec![BigInt::from(0_u8); parents.len()];
        let mut bottleneck = remaining;
        let mut saturates_edge = false;
        while node != 0 {
            assert!(!seen[node], "an augmenting path must be simple");
            seen[node] = true;
            let index = parents[node];
            assert_eq!(edges[index].to, node);
            assert!(edges[index].capacity >= amount);
            bottleneck = bottleneck.min(edges[index].capacity);
            saturates_edge |= edges[index].capacity == amount;
            let previous = edges[index ^ 1].to;
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the vertex balances are
            // BigInt values (D1).
            // boundary[previous] += i128::from(amount);
            // boundary[node] -= i128::from(amount);
            boundary[previous] += exact(amount);
            boundary[node] -= exact(amount);
            node = previous;
        }
        assert_eq!(amount, bottleneck);
        assert!(
            amount == remaining || saturates_edge,
            "augmentation must complete demand or saturate a residual edge"
        );
        for (vertex, change) in boundary.into_iter().enumerate() {
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the vertex balances are
            // BigInt values (D1).
            // let expected = if vertex == 0 {
            //     i128::from(amount)
            // } else if vertex == sink {
            //     -i128::from(amount)
            // } else {
            //     0
            // };
            let expected = if vertex == 0 {
                exact(amount)
            } else if vertex == sink {
                -exact(amount)
            } else {
                BigInt::from(0_u8)
            };
            assert_eq!(
                change, expected,
                "a complete path changes only its endpoint balances"
            );
        }
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the edge capacities and the path
    // amounts 1 are U256 token amounts (D1).
    #[test]
    #[should_panic(expected = "an augmenting path must be simple")]
    fn parent_path_checks_detect_a_cycle_disconnected_from_the_root() {
        let mut edges = Vec::new();
        let mut heads = vec![ABSENT; 3];
        add_edge(&mut edges, &mut heads, 1, 2, U256::ONE);
        add_edge(&mut edges, &mut heads, 2, 1, U256::ONE);
        assert_augmenting_path(&edges, &[0, 2, 0], 2, U256::ONE, U256::ONE);
    }

    #[test]
    fn paired_transfer_matches_complete_small_arithmetic_reference() {
        for forward in 0_u64..=16 {
            for reverse in 0_u64..=16 {
                for amount in 0_u64..=32 {
                    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the residual
                    // capacities are U256 token amounts (D1), so the boundary moves to the U256
                    // maximum (design section 6.3). The enumerated u64 values widen. At the old
                    // maximum, 2^64 - 1, the reverse capacity 2^64 - 1 plus 1 is an ordinary value
                    // now.
                    // let expected = if amount <= forward {
                    //     Some((forward - amount, reverse + amount))
                    // } else {
                    //     None
                    // };
                    // assert_eq!(
                    //     checked_residual_transfer(forward, reverse, amount),
                    //     expected
                    // );
                    //                 }
                    //             }
                    //         }
                    //         assert_eq!(
                    //             checked_residual_transfer(u64::MAX, 0, u64::MAX),
                    //             Some((0, u64::MAX))
                    //         );
                    //         assert_eq!(
                    //             checked_residual_transfer(0, u64::MAX, 0),
                    //             Some((0, u64::MAX))
                    //         );
                    //         assert_eq!(checked_residual_transfer(1, u64::MAX, 1), None);
                    //         assert_eq!(checked_residual_transfer(0, 0, 1), None);
                    let expected = if amount <= forward {
                        Some((
                            U256::from_u64(forward - amount),
                            U256::from_u64(reverse + amount),
                        ))
                    } else {
                        None
                    };
                    assert_eq!(
                        checked_residual_transfer(
                            U256::from_u64(forward),
                            U256::from_u64(reverse),
                            U256::from_u64(amount)
                        ),
                        expected
                    );
                }
            }
        }
        let max = U256::MAX;
        let (zero, one) = (U256::ZERO, U256::ONE);
        assert_eq!(checked_residual_transfer(max, zero, max), Some((zero, max)));
        assert_eq!(
            checked_residual_transfer(zero, max, zero),
            Some((zero, max))
        );
        assert_eq!(checked_residual_transfer(one, max, one), None);
        assert_eq!(checked_residual_transfer(zero, zero, one), None);
        assert_eq!(
            checked_residual_transfer(one, U256::from_u64(u64::MAX), one),
            Some((zero, U256::from_u128(1_u128 << 64)))
        );
    }

    fn one_source_graph(
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the edge capacities are U256
        // token amounts (D1). The small u64 arguments widen, and U256 has no `-=`.
        // capacity: u64,
        // demand: u64,
        // funded: u64,
        //     ) -> (Vec<ResidualEdge>, Vec<usize>) {
        // let mut edges = Vec::new();
        // let mut heads = vec![ABSENT; 4];
        // add_edge(&mut edges, &mut heads, 0, 1, capacity.min(demand));
        // add_edge(&mut edges, &mut heads, 1, 2, demand);
        // add_edge(&mut edges, &mut heads, 2, 3, demand);
        // for index in (0..edges.len()).step_by(2) {
        //     edges[index].capacity -= funded;
        //     edges[index + 1].capacity = funded;
        // }
        capacity: u64,
        demand: u64,
        funded: u64,
    ) -> (Vec<ResidualEdge>, Vec<usize>) {
        let (capacity, demand, funded) = (amount(capacity), amount(demand), amount(funded));
        let mut edges = Vec::new();
        let mut heads = vec![ABSENT; 4];
        add_edge(&mut edges, &mut heads, 0, 1, capacity.min(demand));
        add_edge(&mut edges, &mut heads, 1, 2, demand);
        add_edge(&mut edges, &mut heads, 2, 3, demand);
        for index in (0..edges.len()).step_by(2) {
            edges[index].capacity = edges[index]
                .capacity
                .checked_sub(funded)
                .expect("the funded amount is at most each capacity");
            edges[index + 1].capacity = funded;
        }
        (edges, heads)
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the obligations, the
    // edge capacities and the funded amounts are U256 token amounts (D1), so the literal amounts 0,
    // 1 and 2 widen.
    #[test]
    #[should_panic(expected = "paired residual capacities must conserve original capacity")]
    fn invariant_checks_detect_a_missing_reverse_update() {
        let (mut edges, heads) = one_source_graph(1, 1, 0);
        edges[2].capacity = U256::ZERO;
        assert_residual_state(
            &[U256::ONE],
            &[U256::ONE],
            &[vec![true]],
            &edges,
            &heads,
            U256::ZERO,
        );
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the obligations, the
    // edge capacities and the funded amounts are U256 token amounts (D1), so the literal amounts 0,
    // 1 and 2 widen.
    #[test]
    #[should_panic(expected = "source flow must equal assigned row")]
    fn invariant_checks_detect_disconnected_source_funding() {
        let (mut edges, heads) = one_source_graph(1, 1, 0);
        edges[2].capacity = U256::ZERO;
        edges[3].capacity = U256::ONE;
        assert_residual_state(
            &[U256::ONE],
            &[U256::ONE],
            &[vec![true]],
            &edges,
            &heads,
            U256::ZERO,
        );
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the obligations, the
    // edge capacities and the funded amounts are U256 token amounts (D1), so the literal amounts 0,
    // 1 and 2 widen.
    #[test]
    #[should_panic(expected = "funded counter must equal projected assignment")]
    fn invariant_checks_detect_a_counter_without_funding() {
        let (edges, heads) = one_source_graph(1, 1, 0);
        assert_residual_state(
            &[U256::ONE],
            &[U256::ONE],
            &[vec![true]],
            &edges,
            &heads,
            U256::ONE,
        );
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the amount is a full-range U256
        // token amount divided by 2, so the two obligations sum to a token amount (design section
        // 6.2). It was a u64 in [1, 2^63 - 1]; the amount stays at least 1.
        // fn full_width_reverse_reassignment_increases_only_actual_funding(amount in 1_u64..=u64::MAX / 2) {
        fn full_width_reverse_reassignment_increases_only_actual_funding(
            amount in token_amount().prop_map(|value| value.div_rem_u64(TWO).0.max(U256::ONE)),
        ) {
            let result = solve(&[amount, amount], &[amount, amount], &[vec![false, true], vec![true, true]]);
            let FundingFeasibility::Feasible { assignment, totals } = result else {
                return Err(TestCaseError::fail("feasible reassignment rejected"));
            };
            prop_assert_eq!(assignment, vec![vec![U256::ZERO, amount], vec![amount, U256::ZERO]]);
            prop_assert_eq!(totals.source_debits(), &[amount, amount]);
        }
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the obligations, the
    // edge capacities and the funded amounts are U256 token amounts (D1), so the literal amounts 0,
    // 1 and 2 widen.
    #[test]
    #[should_panic(expected = "forward residual edge must preserve reachability")]
    fn invariant_checks_detect_incomplete_forward_search() {
        let (edges, _) = one_source_graph(1, 1, 0);
        assert_closed_cut(
            &[U256::ONE],
            &[U256::ONE],
            &[vec![true]],
            &edges,
            &[0, 0, ABSENT, ABSENT],
            U256::ZERO,
        );
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the obligations, the
    // edge capacities and the funded amounts are U256 token amounts (D1), so the literal amounts 0,
    // 1 and 2 widen.
    #[test]
    #[should_panic(expected = "reverse residual edge must preserve reachability")]
    fn invariant_checks_detect_incomplete_reverse_search() {
        let (edges, _) = one_source_graph(1, 2, 1);
        assert_closed_cut(
            &[U256::ONE],
            &[amount(2)],
            &[vec![true]],
            &edges,
            &[0, ABSENT, 2, ABSENT],
            U256::ONE,
        );
    }

    #[test]
    #[should_panic(
        expected = "reachable obligation must be saturated when the sink is unreachable"
    )]
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the obligations, the
    // edge capacities and the funded amounts are U256 token amounts (D1), so the literal amounts 0,
    // 1 and 2 widen.
    fn invariant_checks_detect_an_omitted_sink_path() {
        let (edges, _) = one_source_graph(2, 2, 1);
        assert_closed_cut(
            &[amount(2)],
            &[amount(2)],
            &[vec![true]],
            &edges,
            &[0, 0, 2, ABSENT],
            U256::ONE,
        );
    }

    fn limits() -> FundingSearchLimits {
        FundingSearchLimits {
            source_cap: NonZeroUsize::new(128).unwrap(),
            obligation_cap: NonZeroUsize::new(128).unwrap(),
        }
    }

    fn solve(
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the
        // obligations are U256 token amounts (D1).
        // capacities: &[u64],
        // obligations: &[u64],
        // eligible: &[Vec<bool>],
        //     ) -> FundingFeasibility {
        capacities: &[U256],
        obligations: &[U256],
        eligible: &[Vec<bool>],
    ) -> FundingFeasibility {
        solve_funding_feasibility(capacities, obligations, eligible, limits()).unwrap()
    }

    fn three_source_reference(
        capacities: [u64; 3],
        demands: &[u64],
        eligible: &[Vec<bool>],
        column: usize,
    ) -> bool {
        if column == demands.len() {
            return true;
        }
        let need = demands[column];
        (0..=need.min(capacities[0])).any(|a| {
            (0..=(need - a).min(capacities[1])).any(|b| {
                let c = need - a - b;
                c <= capacities[2]
                    && (a == 0 || eligible[0][column])
                    && (b == 0 || eligible[1][column])
                    && (c == 0 || eligible[2][column])
                    && three_source_reference(
                        [capacities[0] - a, capacities[1] - b, capacities[2] - c],
                        demands,
                        eligible,
                        column + 1,
                    )
            })
        })
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the obligations, the
    // cells and the debits are U256 token amounts (D1), so the literal amounts widen.
    #[test]
    fn reverse_residual_path_repairs_a_greedy_choice() {
        let ones = amounts(&[1, 1]);
        let result = solve(&ones, &ones, &[vec![false, true], vec![true, true]]);
        let FundingFeasibility::Feasible { assignment, totals } = result else {
            panic!("feasible problem rejected")
        };
        assert_eq!(assignment, amount_rows(&[vec![0, 1], vec![1, 0]]));
        assert_eq!(totals.source_debits(), ones);
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities [100, 1] and the
    // demands [1, 2] are U256 token amounts (D1).
    #[test]
    fn rejection_carries_an_independently_valid_deficit() {
        let capacities = amounts(&[100, 1]);
        let demands = amounts(&[1, 2]);
        let eligible = [vec![true, false], vec![true, true]];
        let FundingFeasibility::Infeasible {
            selected_obligations,
        } = solve(&capacities, &demands, &eligible)
        else {
            panic!("infeasible problem accepted")
        };
        assert_eq!(selected_obligations, vec![false, true]);
        assert_eq!(
            check_funding_deficit(
                &capacities,
                &demands,
                &eligible,
                &selected_obligations,
                limits().source_cap,
                limits().obligation_cap
            ),
            Ok(true)
        );
    }

    #[test]
    fn zero_demands_and_maximum_amounts_do_not_need_unit_expansion() {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities, the obligations
        // and the totals are U256 token amounts (D1). The maximum cases run at the old maximum,
        // 2^64 - 1, and at the U256 maximum (design section 6.3).
        // let FundingFeasibility::Feasible { totals, assignment } =
        //     solve(&[0, u64::MAX], &[], &[vec![], vec![]])
        // else {
        //     panic!("zero demand rejected")
        // };
        // assert_eq!(totals.total(), 0);
        // assert_eq!(assignment, vec![Vec::<u64>::new(), Vec::new()]);
        // for amount in [1, u64::MAX] {
        for top in [U256::from_u64(u64::MAX), U256::MAX] {
            let FundingFeasibility::Feasible { totals, assignment } =
                solve(&[U256::ZERO, top], &[], &[vec![], vec![]])
            else {
                panic!("zero demand rejected")
            };
            assert_eq!(totals.total(), U256::ZERO);
            assert_eq!(assignment, vec![Vec::<U256>::new(), Vec::new()]);
            assert!(matches!(
                solve(&[top], &[U256::ONE], &[vec![false]]),
                FundingFeasibility::Infeasible { .. }
            ));
        }
        for amount in [U256::ONE, U256::from_u64(u64::MAX), U256::MAX] {
            let result = solve_funding_feasibility(
                &[amount, amount],
                &[amount],
                &[vec![true], vec![true]],
                limits(),
            )
            .unwrap();
            let FundingFeasibility::Feasible { totals, .. } = result else {
                panic!("maximum amount rejected")
            };
            assert_eq!(totals.total(), amount);
        }
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the infeasible case runs at both
        // maximums in the loop above.
        // assert!(matches!(
        //     solve(&[u64::MAX], &[1], &[vec![false]]),
        //     FundingFeasibility::Infeasible { .. }
        // ));
    }

    #[test]
    fn invalid_dimensions_limits_and_total_are_rejected() {
        for (capacities, demands, eligible, expected) in [
            (vec![], vec![], vec![], FundingAssignmentError::EmptySources),
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the
            // demands are U256 token amounts (D1), so the literal amounts widen and the overflow
            // case moves to the U256 maximum (design section 6.3).
            // (
            //     vec![1],
            //     vec![1],
            //     vec![],
            //     FundingAssignmentError::InvalidDimensions,
            // ),
            // (
            //     vec![1],
            //     vec![1],
            //     vec![vec![]],
            //     FundingAssignmentError::InvalidDimensions,
            // ),
            // (
            //     vec![u64::MAX],
            //     vec![u64::MAX, 1],
            //     vec![vec![true, true]],
            //     FundingAssignmentError::Overflow,
            // ),
            // (
            //     vec![0; 129],
            //     vec![],
            //     vec![vec![]; 129],
            //     FundingAssignmentError::TooManySources,
            // ),
            // (
            //     vec![0],
            //     vec![0; 129],
            //     vec![vec![false; 129]],
            //     FundingAssignmentError::TooManyObligations,
            // ),
            (
                vec![U256::ONE],
                vec![U256::ONE],
                vec![],
                FundingAssignmentError::InvalidDimensions,
            ),
            (
                vec![U256::ONE],
                vec![U256::ONE],
                vec![vec![]],
                FundingAssignmentError::InvalidDimensions,
            ),
            (
                vec![U256::MAX],
                vec![U256::MAX, U256::ONE],
                vec![vec![true, true]],
                FundingAssignmentError::Overflow,
            ),
            (
                vec![U256::ZERO; 129],
                vec![],
                vec![vec![]; 129],
                FundingAssignmentError::TooManySources,
            ),
            (
                vec![U256::ZERO],
                vec![U256::ZERO; 129],
                vec![vec![false; 129]],
                FundingAssignmentError::TooManyObligations,
            ),
        ] {
            assert_eq!(
                solve_funding_feasibility(&capacities, &demands, &eligible, limits()),
                Err(FundingSearchError::InvalidProblem(expected))
            );
        }
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the obligations
    // are U256 token amounts (D1); the enumerated u64 values widen at the call.
    #[test]
    fn complete_two_source_problem_sets_match_allocation_enumeration() {
        for mask in 0..16 {
            let eligible = vec![vec![mask & 1 != 0, mask & 2 != 0], vec![
                mask & 4 != 0,
                mask & 8 != 0,
            ]];
            for c0 in 0..=2 {
                for c1 in 0..=2 {
                    for q0 in 0..=2 {
                        for q1 in 0..=2 {
                            let reference = (0..=q0).any(|a| {
                                (0..=q1).any(|b| {
                                    a + b <= c0
                                        && q0 - a + q1 - b <= c1
                                        && (a == 0 || eligible[0][0])
                                        && (b == 0 || eligible[0][1])
                                        && (a == q0 || eligible[1][0])
                                        && (b == q1 || eligible[1][1])
                                })
                            });
                            assert_eq!(
                                matches!(
                                    solve(&amounts(&[c0, c1]), &amounts(&[q0, q1]), &eligible),
                                    FundingFeasibility::Feasible { .. }
                                ),
                                reference
                            );
                        }
                    }
                }
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        fn ranked_parent_forests_produce_simple_capacity_bounded_paths(
            vertices in 2_usize..130,
            choices in prop::collection::vec(any::<u16>(), 1..129),
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the edge capacities and the
            // remaining amount are full-range U256 token amounts (D1, design section 6.2). They
            // were u64 values; the remaining amount stays at least 1.
            // capacities in prop::collection::vec(any::<u64>(), 1..129),
            // remaining in 1_u64..=u64::MAX,
            capacities in prop::collection::vec(token_amount(), 1..129),
            remaining in token_amount().prop_map(|value| value.max(U256::ONE)),
            force_chain in any::<bool>(),
            reverse_edges in any::<bool>(),
        ) {
            let mut edges = Vec::new();
            let mut heads = vec![ABSENT; vertices];
            let mut parents = vec![ABSENT; vertices];
            parents[0] = 0;
            for (node, parent_edge) in parents.iter_mut().enumerate().skip(1) {
                let predecessor = if force_chain { node - 1 } else { usize::from(choices[node % choices.len()]) % node };
                let capacity = capacities[node % capacities.len()].max(U256::ONE);
                if reverse_edges && choices[node % choices.len()] & 1 == 1 {
                    *parent_edge = edges.len() + 1;
                    add_edge(&mut edges, &mut heads, node, predecessor, capacity);
                    edges[*parent_edge - 1].capacity = U256::ZERO;
                    edges[*parent_edge].capacity = capacity;
                } else {
                    *parent_edge = edges.len();
                    add_edge(&mut edges, &mut heads, predecessor, node, capacity);
                }
            }
            let sink = vertices - 1;
            let mut node = sink;
            let mut bound = remaining;
            let mut length = 0;
            while node != 0 {
                let index = parents[node];
                bound = bound.min(edges[index].capacity);
                let predecessor = edges[index ^ 1].to;
                prop_assert!(predecessor < node);
                node = predecessor;
                length += 1;
            }
            prop_assert!(length <= sink);
            assert_augmenting_path(&edges, &parents, sink, bound, remaining);
            let snapshot = search_properties::AugmentationSnapshot::new(&edges, &parents, sink, bound);
            node = sink;
            let mut applied = 0;
            while node != 0 {
                node = augment_edge(&mut edges, parents[node], bound).expect("ranked feasible path must update");
                applied += 1;
            }
            prop_assert_eq!(applied, length);
            snapshot.assert_completed(&edges);
        }

        #[test]
        fn arbitrary_residual_transfer_histories_preserve_conservation_and_bounds(
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the residual pair, the total
            // and the transfers are full-range U256 token amounts (D1). The split is reduced in
            // BigInt (design section 6.2), and the conservation sums are BigInt sums instead of
            // u128 sums.
            // total in any::<u64>(),
            // split in any::<u64>(),
            // operations in prop::collection::vec((any::<bool>(), any::<u64>()), 0..257),
            //         ) {
            // let forward = (u128::from(split) % (u128::from(total) + 1)) as u64;
            // let mut pair = (forward, total - forward);
            total in token_amount(),
            split in token_amount(),
            operations in prop::collection::vec((any::<bool>(), token_amount()), 0..257),
        ) {
            let forward = from_exact(&(exact(split) % (exact(total) + 1_u32)));
            let mut pair = (forward, total.checked_sub(forward).expect("the split is at most the total"));
            for (reversed, amount) in operations {
                let before = pair;
                let (from, to) = if reversed { (pair.1, pair.0) } else { pair };
                let transferred = checked_residual_transfer(from, to, amount);
                prop_assert_eq!(transferred.is_some(), amount <= from);
                if let Some((next_from, next_to)) = transferred {
                    prop_assert_eq!(exact(next_from) + exact(next_to), exact(total));
                    prop_assert!(next_from <= total && next_to <= total);
                    prop_assert_eq!(checked_residual_transfer(next_to, next_from, amount), Some((to, from)));
                    pair = if reversed { (next_to, next_from) } else { (next_from, next_to) };
                } else {
                    prop_assert_eq!(pair, before);
                }
            }
            prop_assert_eq!(exact(pair.0) + exact(pair.1), exact(total));
        }

        #[test]
        fn arbitrary_pair_inputs_match_wide_checked_reference(
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the inputs are full-range
            // U256 token amounts (D1), and the reference computes in BigInt with the U256 maximum
            // as its bound (design sections 6.2 and 6.5).
            // forward in any::<u64>(), reverse in any::<u64>(), amount in any::<u64>(),
            //         ) {
            // let remaining = u128::from(forward).checked_sub(u128::from(amount));
            // let returned = u128::from(reverse) + u128::from(amount);
            // let expected = remaining.filter(|_| returned <= u128::from(u64::MAX))
            //     .map(|value| (value as u64, returned as u64));
            forward in token_amount(), reverse in token_amount(), amount in token_amount(),
        ) {
            let remaining = exact(forward) - exact(amount);
            let returned = exact(reverse) + exact(amount);
            let expected = (remaining >= BigInt::from(0_u8) && returned <= exact(U256::MAX))
                .then(|| (from_exact(&remaining), from_exact(&returned)));
            prop_assert_eq!(checked_residual_transfer(forward, reverse, amount), expected);
        }

        #[test]
        fn arbitrary_three_source_problems_match_independent_complete_search(
            capacities in prop::array::uniform3(0_u64..10),
            demands in prop::collection::vec(0_u64..5, 0..4),
            bits in prop::array::uniform9(any::<bool>()),
        ) {
            let eligible: Vec<Vec<bool>> = (0..3).map(|i| (0..demands.len()).map(|j| bits[i * 3 + j]).collect()).collect();
            let reference = three_source_reference(capacities, &demands, &eligible, 0);
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the
            // demands are U256 token amounts (D1). The complete search keeps the small u64 values;
            // the solver gets them widened, and the clipping total is their exact sum.
            // let first = solve(&capacities, &demands, &eligible);
            // prop_assert_eq!(matches!(first, FundingFeasibility::Feasible { .. }), reference);
            // let second = solve(&capacities, &demands, &eligible);
            // prop_assert_eq!(&first, &second);
            // let total: u64 = demands.iter().sum();
            // let clipped = capacities.map(|capacity| capacity.min(total));
            let capacities = amounts(&capacities);
            let demands = amounts(&demands);
            let first = solve(&capacities, &demands, &eligible);
            prop_assert_eq!(matches!(first, FundingFeasibility::Feasible { .. }), reference);
            let second = solve(&capacities, &demands, &eligible);
            prop_assert_eq!(&first, &second);
            let total = from_exact(&exact_sum(&demands));
            let clipped: Vec<U256> = capacities.iter().map(|capacity| (*capacity).min(total)).collect();
            prop_assert_eq!(&first, &solve(&clipped, &demands, &eligible));
            let mut reversed_capacities = capacities;
            reversed_capacities.reverse();
            let mut reversed = eligible;
            reversed.reverse();
            prop_assert_eq!(matches!(solve(&reversed_capacities, &demands, &reversed), FundingFeasibility::Feasible { .. }), reference);
        }

        #[test]
        fn feasible_assignments_through_128_sources_remain_feasible(
            sources in 1_usize..129,
            demands in prop::collection::vec(0_u64..1_000_000, 0..17),
            owners in prop::collection::vec(any::<u16>(), 1..33),
        ) {
            let mut capacities = vec![0_u64; sources];
            let mut eligible = vec![vec![false; demands.len()]; sources];
            for (j, amount) in demands.iter().enumerate() {
                let owner = usize::from(owners[j % owners.len()]) % sources;
                capacities[owner] += amount;
                eligible[owner][j] = true;
            }
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the
            // demands are U256 token amounts (D1); the generated u64 values widen at the call.
            // let result = solve(&capacities, &demands, &eligible);
            // prop_assert!(matches!(result, FundingFeasibility::Feasible { .. }), "a constructed feasible assignment must remain feasible");
            let result = solve(&amounts(&capacities), &amounts(&demands), &eligible);
            prop_assert!(matches!(result, FundingFeasibility::Feasible { .. }), "a constructed feasible assignment must remain feasible");
        }
    }
}
