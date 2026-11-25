// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the cursor compares sums with bounds
// through the exact `checked_amount_sum` of the parent module, so it no longer imports the family
// `sum`.
// use super::funding_family::{push, split_hold_box, sum, vector, HoldBox};
use super::funding_family::{push, split_hold_box, vector, HoldBox};
use super::funding_family_slice::{
    solve_funding_family_slice, FundingFamilySliceWitness, FundingResourceConstraint,
};
use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FundingOutcomeCursorTransition {
    resource_next_cursor: Option<usize>,
    fee_next_cursor: Option<usize>,
    resource_unrestricted: bool,
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the restriction witness holds U256
    // token amounts (D1). It was: `resource_restriction_witness: Option<Vec<u64>>,`
    resource_restriction_witness: Option<Vec<U256>>,
    possible_fee_payers: Vec<bool>,
}

impl FundingOutcomeCursorTransition {
    pub fn resource_next_cursor(&self) -> Option<usize> { self.resource_next_cursor }
    pub fn fee_next_cursor(&self) -> Option<usize> { self.fee_next_cursor }
    pub fn resource_unrestricted(&self) -> bool { self.resource_unrestricted }
    pub fn possible_fee_payers(&self) -> &[bool] { &self.possible_fee_payers }
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the restriction witness holds U256
    // token amounts (D1). It was: `pub fn resource_restriction_witness(&self) -> Option<&[u64]> {`
    pub fn resource_restriction_witness(&self) -> Option<&[U256]> {
        self.resource_restriction_witness.as_deref()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FundingFamilyPolicySelection {
    allocation: FundingFamilyAllocation,
    transitions: Vec<FundingOutcomeCursorTransition>,
}

impl FundingFamilyPolicySelection {
    pub fn allocation(&self) -> &FundingFamilyAllocation { &self.allocation }
    pub fn transitions(&self) -> &[FundingOutcomeCursorTransition] { &self.transitions }
    pub fn into_parts(self) -> (FundingFamilyAllocation, Vec<FundingOutcomeCursorTransition>) {
        (self.allocation, self.transitions)
    }
}

fn array<T: Clone>(n: usize, value: T) -> Result<Vec<T>, FundingSearchError> {
    filled_vec(n, value)
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): a copy of U256 token amounts (D1). It
// was: `fn copy(values: &[u64]) -> Result<Vec<u64>, FundingSearchError> {`
fn copy(values: &[U256]) -> Result<Vec<U256>, FundingSearchError> {
    let mut output = vector(values.len())?;
    output.copy_from_slice(values);
    Ok(output)
}

fn group_representatives(
    problem: FundingFamilyOptimizationProblem<'_>,
    groups: &[usize],
    limits: FundingFamilyLimits,
) -> Result<Vec<usize>, FundingFamilyError> {
    let n = problem.capacities.len();
    let k = problem.outcomes.len();
    if n == 0 {
        return Err(FundingSearchError::from(FundingAssignmentError::EmptySources).into());
    }
    if n > limits.search.source_cap.get() {
        return Err(FundingSearchError::from(FundingAssignmentError::TooManySources).into());
    }
    if k == 0 {
        return Err(FundingFamilyError::EmptyCases);
    }
    if k > limits.case_cap.get() {
        return Err(FundingFamilyError::TooManyCases);
    }
    if groups.len() != k || groups[0] != 0 {
        return Err(FundingFamilyError::InvalidOutcomeGroups);
    }
    let mut representatives = array(k, 0_usize)?;
    let mut count = 0;
    for (i, case) in problem.outcomes.iter().enumerate() {
        let m = case.resources.obligations.len();
        if m > limits.search.obligation_cap.get() {
            return Err(
                FundingSearchError::from(FundingAssignmentError::TooManyObligations).into(),
            );
        }
        if case.resources.capacities.len() != n
            || case.resources.eligible.len() != n
            || case.resources.eligible.iter().any(|row| row.len() != m)
            || case.unit_fee_eligible.is_some_and(|mask| mask.len() != n)
        {
            return Err(FundingSearchError::from(FundingAssignmentError::InvalidDimensions).into());
        }
        if i == 0 || groups[i] != groups[i - 1] {
            if groups[i] != count {
                return Err(FundingFamilyError::InvalidOutcomeGroups);
            }
            representatives[count] = i;
            count += 1;
        } else {
            let previous = problem.outcomes[representatives[count - 1]];
            if case.resources.capacities != previous.resources.capacities
                || case.resources.obligations != previous.resources.obligations
                || case.resources.eligible != previous.resources.eligible
                || case.unit_fee_eligible != previous.unit_fee_eligible
            {
                return Err(FundingFamilyError::InvalidOutcomeGroups);
            }
        }
    }
    representatives.truncate(count);
    Ok(representatives)
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the bounds, the total and the draws are
// U256 token amounts (D1). Both bound checks are exact: a lower sum above U256::MAX exceeds the
// total, and `sum_at_least` compares the exact upper sum. The differences are checked; the box
// invariant (lower <= upper) and the bound checks make the checks unreachable. The narrowing to u64
// is gone (D3); the addition keeps its Overflow error, which the upper bound makes unreachable.
// fn fill_cell(bounds: &HoldBox, total: u64) -> Result<Option<Vec<u64>>, FundingSearchError> {
//     let low = sum(&bounds.lower)?;
//     if low > u128::from(total) || sum(&bounds.upper)? < u128::from(total) {
//         return Ok(None);
//     }
//     let mut draw = copy(&bounds.lower)?;
//     let mut remaining = u128::from(total) - low;
//     for (value, upper) in draw.iter_mut().zip(&bounds.upper) {
//         let add = u128::from(*upper - *value).min(remaining);
//         *value += u64::try_from(add).map_err(|_| FundingSearchError::Overflow)?;
//         remaining -= add;
//     }
//     if remaining != 0 {
//         return Err(FundingSearchError::InvalidResult);
//     }
//     Ok(Some(draw))
// }
fn fill_cell(bounds: &HoldBox, total: U256) -> Result<Option<Vec<U256>>, FundingSearchError> {
    let Some(low) = checked_amount_sum(&bounds.lower).filter(|low| *low <= total) else {
        return Ok(None);
    };
    if !U256::sum_at_least(&bounds.upper, total) {
        return Ok(None);
    }
    let mut draw = copy(&bounds.lower)?;
    let mut remaining = total
        .checked_sub(low)
        .ok_or(FundingSearchError::InvalidResult)?;
    for (value, upper) in draw.iter_mut().zip(&bounds.upper) {
        let add = upper
            .checked_sub(*value)
            .ok_or(FundingSearchError::InvalidResult)?
            .min(remaining);
        *value = value.checked_add(add).ok_or(FundingSearchError::Overflow)?;
        remaining = remaining
            .checked_sub(add)
            .ok_or(FundingSearchError::InvalidResult)?;
    }
    if !remaining.is_zero() {
        return Err(FundingSearchError::InvalidResult);
    }
    Ok(Some(draw))
}

struct CursorContext<'a> {
    problem: FundingFamilyOptimizationProblem<'a>,
    selected: &'a [&'a FundingOutcomeAllocation],
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the ranks hold U256 token amounts
    // (D1). It was: `ranks: &'a [Vec<u64>],`
    ranks: &'a [Vec<U256>],
    limits: FundingFamilyLimits,
}

impl CursorContext<'_> {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities are U256 token
    // amounts (D1). It was: `fn effective_capacities(&self, target: usize) -> Result<Vec<u64>,
    // FundingSearchError> {`
    fn effective_capacities(&self, target: usize) -> Result<Vec<U256>, FundingSearchError> {
        let mut caps = vector(self.problem.capacities.len())?;
        for ((cap, common), local) in caps
            .iter_mut()
            .zip(self.problem.capacities)
            .zip(self.problem.outcomes[target].resources.capacities)
        {
            *cap = (*common).min(*local);
        }
        Ok(caps)
    }

    fn extension(
        &self,
        target: usize,
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the draws are U256 token amounts
        // (D1). It was: `draws: &[u64],`
        draws: &[U256],
    ) -> Result<Option<FundingFamilySliceWitness>, FundingFamilyError> {
        let k = self.problem.outcomes.len();
        let mut constraints = array(k, FundingResourceConstraint::Fixed(draws))?;
        let fees = array(k, None)?;
        for (i, constraint) in constraints.iter_mut().enumerate() {
            *constraint = FundingResourceConstraint::Fixed(if i == target {
                draws
            } else {
                self.selected[i].resource_totals().source_debits()
            });
        }
        if let Some(witness) =
            solve_funding_family_slice(self.problem, &constraints, &fees, self.limits)?
        {
            return Ok(Some(witness));
        }
        for (i, constraint) in constraints.iter_mut().enumerate().skip(target + 1) {
            *constraint = FundingResourceConstraint::Rank(&self.ranks[i]);
        }
        solve_funding_family_slice(self.problem, &constraints, &fees, self.limits)
    }

    fn covers(
        &self,
        target: usize,
        bounds: &HoldBox,
        witness: &FundingFamilySliceWitness,
    ) -> Result<bool, FundingFamilyError> {
        let n = self.problem.capacities.len();
        let mut others = vector(n)?;
        for (i, (draws, fees)) in witness.draws.iter().zip(&witness.fees).enumerate() {
            if i == target {
                continue;
            }
            for ((hold, draw), fee) in others.iter_mut().zip(draws).zip(fees) {
                *hold = (*hold).max(draw.checked_add(*fee).ok_or(FundingSearchError::Overflow)?);
            }
        }
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the debits and both exposure
        // bounds are U256 token amounts (D1), and the comparisons are exact: a debit above
        // U256::MAX exceeds the capacity, and a bound that is None exceeds U256::MAX, which exceeds
        // the limit. The old test `min(coordinate, additive) > limit` holds exactly when both
        // bounds exceed the limit. The u128 sums of u64 values could not overflow, so their
        // Overflow errors could not occur.
        // let mut coordinate_bound = 0_u128;
        // for (i, upper) in bounds.upper.iter().enumerate() {
        //     let debit = u128::from(*upper) + u128::from(witness.fees[target][i]);
        //     if debit
        //         > u128::from(
        //             self.problem.capacities[i]
        //                 .min(self.problem.outcomes[target].resources.capacities[i]),
        //         )
        //     {
        //         return Ok(false);
        //     }
        //     coordinate_bound = coordinate_bound
        //         .checked_add(debit.max(u128::from(others[i])))
        //         .ok_or(FundingSearchError::Overflow)?;
        // }
        // let total = self.selected[target].resource_totals().total();
        // let additive_bound = sum(&others)?
        //     .checked_add(u128::from(total))
        //     .and_then(|v| {
        //         v.checked_add(u128::from(
        //             self.problem.outcomes[target].unit_fee_eligible.is_some(),
        //         ))
        //     })
        //     .ok_or(FundingSearchError::Overflow)?;
        // if coordinate_bound.min(additive_bound) > self.problem.exposure_limit {
        //     return Ok(false);
        // }
        let mut coordinate_bound = Some(U256::ZERO);
        for (i, upper) in bounds.upper.iter().enumerate() {
            let capacity = self.problem.capacities[i]
                .min(self.problem.outcomes[target].resources.capacities[i]);
            let Some(debit) = upper
                .checked_add(witness.fees[target][i])
                .filter(|debit| *debit <= capacity)
            else {
                return Ok(false);
            };
            coordinate_bound =
                coordinate_bound.and_then(|bound| bound.checked_add(debit.max(others[i])));
        }
        let total = self.selected[target].resource_totals().total();
        let unit_fee = U256::from_u64(u64::from(
            self.problem.outcomes[target].unit_fee_eligible.is_some(),
        ));
        let additive_bound = checked_amount_sum(&others)
            .and_then(|sum| sum.checked_add(total))
            .and_then(|sum| sum.checked_add(unit_fee));
        let exceeds =
            |bound: Option<U256>| bound.is_none_or(|value| value > self.problem.exposure_limit);
        if exceeds(coordinate_bound) && exceeds(additive_bound) {
            return Ok(false);
        }
        let case = self.problem.outcomes[target].resources;
        Ok(matches!(
            classify_fixed_funding_domain(
                &bounds.upper,
                case.obligations,
                case.eligible,
                self.limits.search,
            )?,
            FundingDomainClassification::Unrestricted { .. }
        ))
    }

    fn local_restriction(
        &self,
        target: usize,
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the
        // restriction witness are U256 token amounts (D1).
        // caps: &[u64],
        //     ) -> Result<Option<Vec<u64>>, FundingFamilyError> {
        caps: &[U256],
    ) -> Result<Option<Vec<U256>>, FundingFamilyError> {
        let case = self.problem.outcomes[target];
        match classify_fixed_funding_domain(
            caps,
            case.resources.obligations,
            case.resources.eligible,
            self.limits.search,
        )? {
            FundingDomainClassification::Restricted { counterexample, .. } => {
                return Ok(Some(copy(counterexample.view().contributions)?))
            }
            FundingDomainClassification::Infeasible { .. } => {
                return Err(FundingSearchError::InvalidResult.into())
            }
            FundingDomainClassification::Unrestricted { .. } => {}
        }
        let Some(allowed) = case.unit_fee_eligible else {
            return Ok(None);
        };
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the fee capacity is an exact
        // U256 sum (D1): None means that it exceeds U256::MAX, which exceeds the total. The u128
        // sum of u64 capacities could not overflow, so its Overflow error could not occur.
        // let capacity = caps
        //     .iter()
        //     .zip(allowed)
        //     .try_fold(0_u128, |sum, (cap, eligible)| {
        //         sum.checked_add(if *eligible { u128::from(*cap) } else { 0 })
        //             .ok_or(FundingSearchError::Overflow)
        //     })?;
        // let total = self.selected[target].resource_totals().total();
        // if capacity > u128::from(total) {
        let capacity = caps
            .iter()
            .zip(allowed)
            .filter(|(_, eligible)| **eligible)
            .try_fold(U256::ZERO, |sum, (cap, _)| sum.checked_add(*cap));
        let total = self.selected[target].resource_totals().total();
        if capacity.is_none_or(|capacity| capacity > total) {
            return Ok(None);
        }
        let mut draws = vector(caps.len())?;
        let mut remaining = total;
        for (i, eligible) in allowed.iter().enumerate() {
            if *eligible {
                draws[i] = caps[i];
                remaining = remaining
                    .checked_sub(caps[i])
                    .ok_or(FundingSearchError::InvalidResult)?;
            }
        }
        for (i, eligible) in allowed.iter().enumerate() {
            if !eligible {
                draws[i] = caps[i].min(remaining);
                // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a checked U256
                // difference (D1). The draw is at most the remaining amount, so the check is
                // unreachable. It was: `remaining -= draws[i];`
                remaining = remaining
                    .checked_sub(draws[i])
                    .ok_or(FundingSearchError::InvalidResult)?;
            }
        }
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the remaining amount is a U256
        // token amount (D1). It was: `if remaining != 0 {`
        if !remaining.is_zero() {
            return Err(FundingSearchError::InvalidResult.into());
        }
        Ok(Some(draws))
    }

    fn restriction(
        &self,
        target: usize,
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities and the
        // restriction witness are U256 token amounts (D1).
        // caps: &[u64],
        //     ) -> Result<Option<Vec<u64>>, FundingFamilyError> {
        caps: &[U256],
    ) -> Result<Option<Vec<U256>>, FundingFamilyError> {
        let total = self.selected[target].resource_totals().total();
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the total is a U256 token amount
        // (D1). It was: `if total == 0 {`
        if total.is_zero() {
            return Ok(None);
        }
        if let Some(witness) = self.local_restriction(target, caps)? {
            return Ok(Some(witness));
        }
        let mut upper = copy(caps)?;
        for value in &mut upper {
            *value = (*value).min(total);
        }
        let mut pending = Vec::new();
        push(&mut pending, HoldBox {
            lower: vector(caps.len())?,
            upper,
        })?;
        while let Some(bounds) = pending.pop() {
            let Some(draws) = fill_cell(&bounds, total)? else {
                continue;
            };
            let Some(witness) = self.extension(target, &draws)? else {
                return Ok(Some(draws));
            };
            if !self.covers(target, &bounds, &witness)? {
                split_hold_box(bounds, &mut pending)?;
            }
        }
        Ok(None)
    }

    fn fee_mask(&self, target: usize) -> Result<Vec<bool>, FundingFamilyError> {
        let n = self.problem.capacities.len();
        let k = self.problem.outcomes.len();
        let mut mask = array(n, false)?;
        let Some(allowed) = self.problem.outcomes[target].unit_fee_eligible else {
            return Ok(mask);
        };
        let mut constraints = array(k, FundingResourceConstraint::Fixed(&[]))?;
        let mut fees = array(k, None)?;
        for (i, constraint) in constraints.iter_mut().enumerate() {
            *constraint = FundingResourceConstraint::Fixed(
                self.selected[i].resource_totals().source_debits(),
            );
            if i < target {
                // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the fee debits are U256
                // token amounts (D1). It was: `fees[i] =
                // self.selected[i].fee_debits().iter().position(|x| *x == 1);`
                fees[i] = self.selected[i]
                    .fee_debits()
                    .iter()
                    .position(|x| *x == U256::ONE);
            }
        }
        for (payer, possible) in mask.iter_mut().enumerate() {
            if !allowed[payer] {
                continue;
            }
            fees[target] = Some(payer);
            *possible = solve_funding_family_slice(self.problem, &constraints, &fees, self.limits)?
                .is_some();
        }
        Ok(mask)
    }
}

fn one_group(
    context: &CursorContext<'_>,
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capacities are U256 token
    // amounts (D1). It was: `caps: &[u64],`
    caps: &[U256],
) -> Result<(bool, Option<usize>, Vec<bool>), FundingFamilyError> {
    let outcome = context.problem.outcomes[0];
    let resource = FundingMinimaxProblem {
        capacities: caps,
        ..outcome.resources
    };
    let cursor = context.problem.resource_cursor;
    let mut fee_mask = array(caps.len(), false)?;
    if let Some(allowed) = outcome.unit_fee_eligible {
        let selected = select_funding_with_unit_fee(
            resource,
            allowed,
            cursor,
            context.problem.fee_cursor,
            context.limits.search,
        )?
        .ok_or(FundingSearchError::InvalidResult)?;
        if selected.resource_totals() != context.selected[0].resource_totals() {
            return Err(FundingSearchError::InvalidResult.into());
        }
        for (i, possible) in fee_mask.iter_mut().enumerate() {
            *possible =
                allowed[i] && context.selected[0].resource_totals().source_debits()[i] < caps[i];
        }
        Ok((
            selected.resource_unrestricted(),
            selected.resource_next_cursor(),
            fee_mask,
        ))
    } else {
        let FundingPolicyResult::Selected(selected) =
            select_fixed_funding_policy(resource, cursor, context.limits.search)?
        else {
            return Err(FundingSearchError::InvalidResult.into());
        };
        if selected.totals() != context.selected[0].resource_totals() {
            return Err(FundingSearchError::InvalidResult.into());
        }
        Ok((
            matches!(selected.fragment(), FundingPolicyFragment::Unrestricted),
            selected.next_cursor(),
            fee_mask,
        ))
    }
}

pub fn select_funding_family_policy(
    problem: FundingFamilyOptimizationProblem<'_>,
    groups: &[usize],
    limits: FundingFamilyLimits,
) -> Result<Option<FundingFamilyPolicySelection>, FundingFamilyError> {
    let representatives = group_representatives(problem, groups, limits)?;
    let Some(allocation) = optimize_funding_family(problem, limits)? else {
        return Ok(None);
    };
    let k = representatives.len();
    let n = problem.capacities.len();
    let mut outcomes = array(k, problem.outcomes[0])?;
    let mut selected = array(k, &allocation.outcomes()[0])?;
    let mut ranks = array(k, Vec::new())?;
    for (group, index) in representatives.iter().copied().enumerate() {
        outcomes[group] = problem.outcomes[index];
        selected[group] = &allocation.outcomes()[index];
        ranks[group] = copy(selected[group].resource_totals().source_debits())?;
        ranks[group].sort_unstable_by(|a, b| b.cmp(a));
    }
    for (index, group) in groups.iter().copied().enumerate() {
        if allocation.outcomes()[index].resource_totals() != selected[group].resource_totals()
            || allocation.outcomes()[index].fee_debits() != selected[group].fee_debits()
        {
            return Err(FundingSearchError::InvalidResult.into());
        }
    }
    let context = CursorContext {
        problem: FundingFamilyOptimizationProblem {
            outcomes: &outcomes,
            ..problem
        },
        selected: &selected,
        ranks: &ranks,
        limits,
    };
    let empty = FundingOutcomeCursorTransition {
        resource_next_cursor: None,
        fee_next_cursor: None,
        resource_unrestricted: true,
        resource_restriction_witness: None,
        possible_fee_payers: Vec::new(),
    };
    let mut transitions = array(k, empty)?;
    for (target, transition) in transitions.iter_mut().enumerate() {
        let caps = context.effective_capacities(target)?;
        let total = selected[target].resource_totals().total();
        let (unrestricted, next, mask, excluded) = if k == 1 {
            let (unrestricted, next, mask) = one_group(&context, &caps)?;
            let excluded = if unrestricted {
                None
            } else {
                Some(
                    context
                        .local_restriction(target, &caps)?
                        .ok_or(FundingSearchError::InvalidResult)?,
                )
            };
            (unrestricted, next, mask, excluded)
        } else {
            let excluded = context.restriction(target, &caps)?;
            let unrestricted = excluded.is_none();
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the total is a U256 token
            // amount (D1). It was: `let next = if total == 0 {`
            let next = if total.is_zero() {
                None
            } else if unrestricted {
                let capped = allocate_capped_max_min(
                    &caps,
                    total,
                    problem.resource_cursor,
                    limits.search.source_cap,
                )
                .map_err(|_| FundingSearchError::InvalidResult)?;
                if capped.debits != selected[target].resource_totals().source_debits() {
                    return Err(FundingSearchError::InvalidResult.into());
                }
                Some(capped.next_cursor)
            } else {
                Some(if problem.resource_cursor == n - 1 {
                    0
                } else {
                    problem.resource_cursor + 1
                })
            };
            (unrestricted, next, context.fee_mask(target)?, excluded)
        };
        let fee_next = if outcomes[target].unit_fee_eligible.is_some() {
            let mut fee_caps = vector(n)?;
            for (cap, allowed) in fee_caps.iter_mut().zip(&mask) {
                // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a fee capacity is a U256
                // token amount (D1): one for an eligible payer, else zero. It was: `*cap =
                // u64::from(*allowed);`
                *cap = if *allowed { U256::ONE } else { U256::ZERO };
            }
            let fee =
                // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the unit fee is a U256
                // token amount (D1). It was: `allocate_capped_max_min(&fee_caps, 1,
                // problem.fee_cursor, limits.search.source_cap)`
                allocate_capped_max_min(
                    &fee_caps,
                    U256::ONE,
                    problem.fee_cursor,
                    limits.search.source_cap,
                )
                    .map_err(|_| FundingSearchError::InvalidResult)?;
            if fee.debits != selected[target].fee_debits() {
                return Err(FundingSearchError::InvalidResult.into());
            }
            Some(fee.next_cursor)
        } else {
            None
        };
        *transition = FundingOutcomeCursorTransition {
            resource_next_cursor: next,
            fee_next_cursor: fee_next,
            resource_unrestricted: unrestricted,
            resource_restriction_witness: excluded,
            possible_fee_payers: mask,
        };
    }
    let empty = FundingOutcomeCursorTransition {
        resource_next_cursor: None,
        fee_next_cursor: None,
        resource_unrestricted: true,
        resource_restriction_witness: None,
        possible_fee_payers: Vec::new(),
    };
    let mut expanded = array(groups.len(), empty)?;
    for (entry, group) in expanded.iter_mut().zip(groups) {
        let value = &transitions[*group];
        let mut mask = array(n, false)?;
        mask.copy_from_slice(&value.possible_fee_payers);
        *entry = FundingOutcomeCursorTransition {
            resource_next_cursor: value.resource_next_cursor,
            fee_next_cursor: value.fee_next_cursor,
            resource_unrestricted: value.resource_unrestricted,
            resource_restriction_witness: value
                .resource_restriction_witness
                .as_deref()
                .map(|draws| copy(draws))
                .transpose()?,
            possible_fee_payers: mask,
        };
    }
    Ok(Some(FundingFamilyPolicySelection {
        allocation,
        transitions: expanded,
    }))
}

#[cfg(test)]
#[path = "funding_family_cursor_tests.rs"]
mod tests;
