use models::rhoapi::expr::ExprInstance;
use models::rhoapi::{
    CostSignature, CostSignedTerm, EList, EMap, ESet, ETuple, Expr, KeyValuePair,
    ListParWithRandom, Par, TaggedContinuation,
};
use prost::Message;
use rho_pure_eval::{
    Collections, Env as PureEnv, EvalError, Matched, Meter, Operated, Operation, Order, Ordered,
    Stopped, Work,
};
use rspace_plus_plus::rspace::guard_pass::{GuardBudget, GuardVerdict, GuardWork};

use super::accounting::_cost;
use super::accounting::costs::{
    boolean_and_cost, boolean_or_cost, collection_eval_cost, comparison_cost, division_cost,
    equality_check_cost, modulo_cost, multiplication_cost, op_call_cost, string_comparison_cost,
    subtraction_cost, sum_cost, var_eval_cost, Cost,
};
use super::accounting::membrane::{priced, MembraneMeter};
use super::accounting::rev_stack::region::signature_owner_among;
use super::accounting::rev_stack::seal::{SealKind, SealRecord};
use super::accounting::rev_stack::{seal, RevAmount, RevStackError, WalletOwner};
use super::comparison::{self, Comparator};
use super::errors::InterpreterError;
use super::operation::{self, Operator};
use super::storage::charging_rspace::is_reissue;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Holds,
    DoesNotHold,
    Undecided,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Decision {
    pub verdict: Verdict,
    pub cost: Cost,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Payer<'a> {
    Named(&'a CostSignature),
    Enclosing,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Guard<'a> {
    pub condition: &'a Par,
    pub payer: Payer<'a>,
}

pub trait Decide {
    fn decide(&self, condition: &Par, candidate: &[Par], budget: &Cost) -> Decision;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Expressions {
    pub collections: Collections,
}

impl Expressions {
    pub fn evaluating() -> Self {
        Expressions {
            collections: Collections::Evaluate,
        }
    }

    pub fn legacy() -> Self { Expressions::default() }

    pub fn of_continuation(continuation: &TaggedContinuation) -> Self {
        Expressions {
            collections: collections_of(continuation),
        }
    }
}

pub fn collections_of(continuation: &TaggedContinuation) -> Collections {
    if continuation.guard_collections {
        Collections::Evaluate
    } else {
        Collections::PassThrough
    }
}

pub fn unlimited() -> Cost { Cost::create(i64::MAX, "guard budget") }

pub fn sealed(guard: &Par) -> Option<&CostSignedTerm> {
    let [term] = guard.cost_signed_terms.as_slice() else {
        return None;
    };
    let alone = guard.sends.is_empty()
        && guard.receives.is_empty()
        && guard.news.is_empty()
        && guard.exprs.is_empty()
        && guard.matches.is_empty()
        && guard.unforgeables.is_empty()
        && guard.bundles.is_empty()
        && guard.connectives.is_empty()
        && guard.conditionals.is_empty()
        && guard.cost_stacks.is_empty();
    alone.then_some(term)
}

pub fn recognise(guard: &Par) -> Option<Guard<'_>> {
    if guard == &Par::default() {
        return None;
    }
    let named = sealed(guard).and_then(|term| {
        Some(Guard {
            condition: term.body.as_ref()?,
            payer: Payer::Named(term.signature.as_ref()?),
        })
    });
    Some(named.unwrap_or(Guard {
        condition: guard,
        payer: Payer::Enclosing,
    }))
}

pub fn of_continuation(continuation: &TaggedContinuation) -> Option<Guard<'_>> {
    continuation.guard.as_ref().and_then(recognise)
}

pub fn candidate(matched: &[ListParWithRandom]) -> Vec<Par> {
    matched
        .iter()
        .flat_map(|m| m.pars.iter().cloned())
        .collect()
}

pub fn price(work: Work<'_>) -> Cost {
    match work {
        Work::Variable(value) => var_eval_cost(value),
        Work::And => boolean_and_cost(),
        Work::Or => boolean_or_cost(),
        Work::Equality { left, right } => {
            let (left, right) = (substituted(left), substituted(right));
            let substitution = left.encoded_len() as i64 + right.encoded_len() as i64;
            Cost::create(
                substitution + equality_check_cost(&left, &right).value,
                "equality check",
            )
        }
        Work::Comparison => comparison_cost(),
        Work::StringComparison { left, right } => string_comparison_cost(left, right),
        Work::Sum => sum_cost(),
        Work::Subtraction => subtraction_cost(),
        Work::Multiplication => multiplication_cost(),
        Work::Division => division_cost(),
        Work::Modulo => modulo_cost(),
        Work::Collection { elements } => collection_eval_cost(elements),
    }
}

fn substituted(value: &Par) -> Par {
    Par {
        locally_free: Vec::new(),
        exprs: value.exprs.iter().map(substituted_expr).collect(),
        ..value.clone()
    }
}

fn substituted_expr(expr: &Expr) -> Expr {
    let all = |ps: &[Par]| ps.iter().map(substituted).collect::<Vec<_>>();
    let instance = match expr.expr_instance.as_ref() {
        Some(ExprInstance::EListBody(list)) => Some(ExprInstance::EListBody(EList {
            ps: all(&list.ps),
            locally_free: Vec::new(),
            ..list.clone()
        })),
        Some(ExprInstance::ETupleBody(tuple)) => Some(ExprInstance::ETupleBody(ETuple {
            ps: all(&tuple.ps),
            locally_free: Vec::new(),
            ..tuple.clone()
        })),
        Some(ExprInstance::ESetBody(set)) => Some(ExprInstance::ESetBody(ESet {
            ps: all(&set.ps),
            locally_free: Vec::new(),
            ..set.clone()
        })),
        Some(ExprInstance::EMapBody(map)) => Some(ExprInstance::EMapBody(EMap {
            kvs: map
                .kvs
                .iter()
                .map(|kv| KeyValuePair {
                    key: kv.key.as_ref().map(substituted),
                    value: kv.value.as_ref().map(substituted),
                })
                .collect(),
            locally_free: Vec::new(),
            ..map.clone()
        })),
        other => other.cloned(),
    };
    Expr {
        expr_instance: instance,
    }
}

struct Schedule {
    spent: i64,
    budget: i64,
    collections: Collections,
}

impl Meter for Schedule {
    fn work(&mut self, work: Work<'_>) -> Result<(), Stopped> {
        let next = self.spent.saturating_add(price(work).value);
        if next > self.budget {
            return Err(Stopped);
        }
        self.spent = next;
        Ok(())
    }

    fn collections(&self) -> Collections { self.collections }

    fn ordered(
        &mut self,
        order: Order,
        left: &ExprInstance,
        right: &ExprInstance,
    ) -> Result<Ordered, Stopped> {
        if self.collections == Collections::PassThrough {
            return Ok(Ordered::NotProvided);
        }
        let mut stopped = false;
        let compared = comparison::ordered(comparator_of(order), left, right, |cost| {
            let next = self.spent.saturating_add(cost.value);
            if next > self.budget {
                stopped = true;
                return Err(InterpreterError::OutOfPhlogistonsError);
            }
            self.spent = next;
            Ok(())
        });
        match compared {
            _ if stopped => Err(Stopped),
            Ok(_) if operation::not_a_number(left) || operation::not_a_number(right) => {
                Ok(Ordered::NotDefined)
            }
            Ok(holds) => Ok(Ordered::Holds(holds)),
            Err(_) => Ok(Ordered::NotDefined),
        }
    }

    fn refuses_not_a_number(&self) -> bool { self.collections == Collections::Evaluate }

    fn negated(&mut self, value: &ExprInstance) -> Result<Operated, Stopped> {
        if self.collections == Collections::PassThrough {
            return Ok(Operated::NotProvided);
        }
        let mut stopped = false;
        let negated = operation::negate(value.clone(), |cost| {
            let next = self.spent.saturating_add(cost.value);
            if next > self.budget {
                stopped = true;
                return Err(InterpreterError::OutOfPhlogistonsError);
            }
            self.spent = next;
            Ok(())
        });
        match negated {
            _ if stopped => Err(Stopped),
            Ok(Expr {
                expr_instance: Some(instance),
            }) => Ok(Operated::Value(instance)),
            _ => Ok(Operated::NotDefined),
        }
    }

    fn concatenates(&mut self) -> Result<bool, Stopped> {
        if self.collections == Collections::PassThrough {
            return Ok(false);
        }
        let next = self.spent.saturating_add(op_call_cost().value);
        if next > self.budget {
            return Err(Stopped);
        }
        self.spent = next;
        Ok(true)
    }

    fn operated(
        &mut self,
        operation: Operation,
        left: &ExprInstance,
        right: &ExprInstance,
    ) -> Result<Operated, Stopped> {
        if self.collections == Collections::PassThrough {
            return Ok(Operated::NotProvided);
        }
        let mut stopped = false;
        let (spent, budget) = (&mut self.spent, self.budget);
        let value = by_the_reducer(operation, left, right, |cost| {
            let next = spent.saturating_add(cost.value);
            if next > budget {
                stopped = true;
                return Err(InterpreterError::OutOfPhlogistonsError);
            }
            *spent = next;
            Ok(())
        });
        match value {
            _ if stopped => Err(Stopped),
            Ok(_) if wraps(operation, left, right) => Ok(Operated::NotDefined),
            Ok(Expr {
                expr_instance: Some(instance),
            }) => Ok(Operated::Value(instance)),
            _ => Ok(Operated::NotDefined),
        }
    }

    fn matched(&mut self, target: &Par, pattern: &Par) -> Result<Matched, Stopped> {
        if self.collections == Collections::PassThrough {
            return Ok(Matched::NotProvided);
        }
        let available = (self.budget - self.spent).max(0) as usize;
        let matched = operation::matched(target, pattern.clone(), available);
        self.spent = self
            .spent
            .saturating_add(operation::match_cost(matched.steps).value);
        if !matched.holds && matched.exhausted {
            return Err(Stopped);
        }
        Ok(Matched::Holds(matched.holds))
    }
}

fn wraps(operation: Operation, left: &ExprInstance, right: &ExprInstance) -> bool {
    operator_of(operation).is_some_and(|operator| operation::wraps(operator, left, right))
}

fn by_the_reducer<F>(
    operation: Operation,
    left: &ExprInstance,
    right: &ExprInstance,
    mut charge: F,
) -> Result<Expr, InterpreterError>
where
    F: FnMut(Cost) -> Result<(), InterpreterError>,
{
    let (left, right) = (left.clone(), right.clone());
    match operation {
        Operation::Difference => operation::difference(left, right, charge),
        Operation::Interpolation => operation::interpolated(left, right, charge),
        _ => {
            let operator = operator_of(operation).ok_or_else(|| {
                InterpreterError::BugFoundError("an operation with no operator".to_string())
            })?;
            match operation::operate(operator, left, right, &mut charge)? {
                operation::Operated::Value(value) => Ok(value),
                operation::Operated::ByMethod(left, right) => {
                    operation::on_collections(operator, left, right, charge)
                }
            }
        }
    }
}

fn operator_of(operation: Operation) -> Option<Operator> {
    match operation {
        Operation::Sum => Some(Operator::Plus),
        Operation::Subtraction => Some(Operator::Minus),
        Operation::Multiplication => Some(Operator::Mult),
        Operation::Division => Some(Operator::Div),
        Operation::Modulo => Some(Operator::Mod),
        Operation::Concatenation => Some(Operator::PlusPlus),
        Operation::Difference | Operation::Interpolation => None,
    }
}

pub struct CaseGuard;

impl Meter for CaseGuard {
    fn work(&mut self, _work: Work<'_>) -> Result<(), Stopped> { Ok(()) }

    fn collections(&self) -> Collections { Collections::Evaluate }

    fn ordered(
        &mut self,
        order: Order,
        left: &ExprInstance,
        right: &ExprInstance,
    ) -> Result<Ordered, Stopped> {
        if operation::not_a_number(left) || operation::not_a_number(right) {
            return Ok(Ordered::NotDefined);
        }
        Ok(
            match comparison::ordered(comparator_of(order), left, right, |_| Ok(())) {
                Ok(holds) => Ordered::Holds(holds),
                Err(_) => Ordered::NotDefined,
            },
        )
    }

    fn refuses_not_a_number(&self) -> bool { true }

    fn negated(&mut self, value: &ExprInstance) -> Result<Operated, Stopped> {
        Ok(match operation::negate(value.clone(), |_| Ok(())) {
            Ok(Expr {
                expr_instance: Some(instance),
            }) => Operated::Value(instance),
            _ => Operated::NotDefined,
        })
    }

    fn concatenates(&mut self) -> Result<bool, Stopped> { Ok(true) }

    fn operated(
        &mut self,
        operation: Operation,
        left: &ExprInstance,
        right: &ExprInstance,
    ) -> Result<Operated, Stopped> {
        if wraps(operation, left, right) {
            return Ok(Operated::NotDefined);
        }
        Ok(match by_the_reducer(operation, left, right, |_| Ok(())) {
            Ok(Expr {
                expr_instance: Some(instance),
            }) => Operated::Value(instance),
            _ => Operated::NotDefined,
        })
    }

    fn matched(&mut self, target: &Par, pattern: &Par) -> Result<Matched, Stopped> {
        let matched = operation::matched(target, pattern.clone(), usize::MAX);
        Ok(Matched::Holds(matched.holds))
    }
}

fn comparator_of(order: Order) -> Comparator {
    match order {
        Order::Lt => Comparator::Lt,
        Order::Lte => Comparator::Lte,
        Order::Gt => Comparator::Gt,
        Order::Gte => Comparator::Gte,
    }
}

impl Decide for Expressions {
    fn decide(&self, condition: &Par, candidate: &[Par], budget: &Cost) -> Decision {
        let mut schedule = Schedule {
            spent: 0,
            budget: budget.value.max(0),
            collections: self.collections,
        };
        let env = PureEnv::new().extended(candidate.iter().cloned());
        let verdict = match rho_pure_eval::eval_metered(condition, &env, &mut schedule) {
            Ok(result) if as_bool(&result) == Some(true) => Verdict::Holds,
            Err(EvalError::Stopped) => Verdict::Undecided,
            _ => Verdict::DoesNotHold,
        };
        Decision {
            verdict,
            cost: Cost::create(schedule.spent, "guard"),
        }
    }
}

pub fn decide(
    continuation: &TaggedContinuation,
    matched: &[ListParWithRandom],
    budget: &Cost,
) -> Option<Decision> {
    decide_by(
        &Expressions::of_continuation(continuation),
        continuation,
        matched,
        budget,
    )
}

pub fn decide_by(
    procedure: &dyn Decide,
    continuation: &TaggedContinuation,
    matched: &[ListParWithRandom],
    budget: &Cost,
) -> Option<Decision> {
    let guard = of_continuation(continuation)?;
    Some(procedure.decide(guard.condition, &candidate(matched), budget))
}

pub fn payer(continuation: &TaggedContinuation) -> Result<Option<WalletOwner>, RevStackError> {
    let Some(guard) = of_continuation(continuation) else {
        return Ok(None);
    };
    let record = seal::of_continuation(continuation)?;
    match guard.payer {
        Payer::Enclosing => Ok(record.map(|record| record.owner.clone())),
        Payer::Named(signature) => {
            let signers = record
                .map(|record| record.origin.signers.clone())
                .unwrap_or_default();
            signature_owner_among(signature, &signers).map(Some)
        }
    }
}

pub fn budget(
    continuation: &TaggedContinuation,
    meter: Option<&MembraneMeter>,
) -> Result<Option<i64>, RevStackError> {
    budget_within(continuation, meter, None)
}

pub fn budget_within(
    continuation: &TaggedContinuation,
    meter: Option<&MembraneMeter>,
    phlo_left_on_the_counter: Option<i64>,
) -> Result<Option<i64>, RevStackError> {
    let (Some(meter), Some(record)) = (meter, payer_record(continuation)?) else {
        return Ok(None);
    };
    let price = record.price();
    if price == 0 {
        return Ok(None);
    }
    if !meter.gates(&record) {
        return Ok(phlo_left_on_the_counter.map(|left| left.max(0)));
    }
    let phlo = seal::purse_of(&record.owner)
        .iter()
        .map(|wallet| meter.available(wallet))
        .min()
        .unwrap_or(RevAmount::ZERO)
        .div_u64(price);
    Ok(Some(phlo.to_i64().unwrap_or(i64::MAX)))
}

tokio::task_local! {
    static LEDGER: _cost;
}

pub async fn accounted<F: std::future::Future>(cost: _cost, operation: F) -> F::Output {
    LEDGER.scope(cost, operation).await
}

pub fn payer_record(
    continuation: &TaggedContinuation,
) -> Result<Option<SealRecord>, RevStackError> {
    let Some(record) = seal::of_continuation(continuation)? else {
        return Ok(None);
    };
    let Some(owner) = payer(continuation)? else {
        return Ok(None);
    };
    if owner == record.owner {
        return Ok(Some(record));
    }
    Ok(Some(SealRecord::new(
        owner,
        SealKind::Process,
        record.origin.clone(),
    )))
}

pub fn arrival_budget(continuation: &TaggedContinuation) -> GuardBudget {
    if is_reissue() {
        return GuardBudget::NotAnArrival;
    }
    let left = LEDGER.try_with(|cost| cost.left()).ok();
    match budget_within(continuation, seal::meter().as_deref(), left) {
        Ok(None) => GuardBudget::Unbounded,
        Ok(Some(phlo)) => GuardBudget::Phlo(phlo),
        Err(_) => GuardBudget::Phlo(0),
    }
}

pub fn charge(continuation: &TaggedContinuation, phlo: i64) -> bool {
    let charged = charge_on(seal::meter().as_deref(), continuation, phlo);
    if let Some(record) = &charged {
        let _ = LEDGER.try_with(|cost| cost.comm_ledger().on_work_of(Some(record), phlo));
    }
    charged.is_some()
}

pub fn charge_on(
    meter: Option<&MembraneMeter>,
    continuation: &TaggedContinuation,
    phlo: i64,
) -> Option<SealRecord> {
    let Ok(Some(record)) = payer_record(continuation) else {
        return None;
    };
    if let Some(meter) = meter {
        let price = record.price();
        if price > 0 && meter.gates(&record) {
            let owed = priced(phlo, price);
            let needs = seal::purse_of(&record.owner)
                .iter()
                .map(|wallet| (wallet.canonical_bytes(), owed))
                .collect();
            if !meter.hold(&needs) {
                return None;
            }
        }
    }
    Some(record)
}

pub fn charges(continuation: &TaggedContinuation) -> bool {
    continuation.guard_collections
        && continuation.seal.is_some()
        && of_continuation(continuation).is_some()
}

pub fn work(
    continuation: &TaggedContinuation,
    matched: &[ListParWithRandom],
    budget: i64,
) -> Option<GuardWork> {
    if !charges(continuation) {
        return None;
    }
    let decision = decide(continuation, matched, &Cost::create(budget, "guard budget"))?;
    Some(GuardWork {
        verdict: match decision.verdict {
            Verdict::Holds => GuardVerdict::Holds,
            Verdict::DoesNotHold => GuardVerdict::DoesNotHold,
            Verdict::Undecided => GuardVerdict::Undecided,
        },
        phlo: decision.cost.value,
    })
}

fn as_bool(par: &Par) -> Option<bool> {
    let only_exprs = par.sends.is_empty()
        && par.receives.is_empty()
        && par.news.is_empty()
        && par.matches.is_empty()
        && par.bundles.is_empty()
        && par.unforgeables.is_empty()
        && par.connectives.is_empty()
        && par.conditionals.is_empty()
        && par.cost_signed_terms.is_empty()
        && par.cost_stacks.is_empty();
    match par.exprs.as_slice() {
        [expr] if only_exprs => match expr.expr_instance.as_ref()? {
            ExprInstance::GBool(b) => Some(*b),
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use models::rhoapi::cost_signature::Value;
    use models::rhoapi::g_unforgeable::UnfInstance;
    use models::rhoapi::var::VarInstance;
    use models::rhoapi::{BindPattern, EEq, EVar, Expr, GPrivate, GUnforgeable, Var};
    use models::rust::utils::new_freevar_par;
    use rspace_plus_plus::rspace::guard_pass::{pass, Outcome};
    use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
    use rspace_plus_plus::rspace::internal::Datum;
    use rspace_plus_plus::rspace::r#match::Match;
    use rspace_plus_plus::rspace::trace::event::Produce;

    use super::*;
    use crate::rust::interpreter::accounting::membrane::Funding;
    use crate::rust::interpreter::accounting::rev_stack::seal::Origin;
    use crate::rust::interpreter::matcher::r#match::Matcher;

    fn int(n: i64) -> Par {
        Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::GInt(n)),
        }])
    }

    fn bound(index: i32) -> Par {
        Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EVarBody(EVar {
                v: Some(Var {
                    var_instance: Some(VarInstance::BoundVar(index)),
                }),
            })),
        }])
    }

    fn equals(left: Par, right: Par) -> Par {
        Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EEqBody(EEq {
                p1: Some(left),
                p2: Some(right),
            })),
        }])
    }

    fn private(id: u8) -> Par {
        Par::default().with_unforgeables(vec![GUnforgeable {
            unf_instance: Some(UnfInstance::GPrivateBody(GPrivate { id: vec![id; 32] })),
        }])
    }

    fn named(name: Par) -> CostSignature {
        CostSignature {
            value: Some(Value::Name(name)),
        }
    }

    fn sealed_guard(condition: Par, seal: CostSignature) -> Par {
        Par {
            cost_signed_terms: vec![CostSignedTerm {
                body: Some(condition),
                signature: Some(seal),
                seal: None,
            }],
            ..Par::default()
        }
    }

    fn waiting(guard: Option<Par>) -> TaggedContinuation {
        TaggedContinuation {
            tagged_cont: None,
            guard,
            seal: None,
            guard_collections: false,
            starved: false,
        }
    }

    fn datum(value: i64) -> Vec<ListParWithRandom> {
        vec![ListParWithRandom {
            pars: vec![int(value)],
            random_state: vec![],
            seal: None,
        }]
    }

    #[test]
    fn an_absent_or_empty_guard_is_no_guard() {
        assert_eq!(of_continuation(&waiting(None)), None);
        assert_eq!(of_continuation(&waiting(Some(Par::default()))), None);
        assert_eq!(decide(&waiting(None), &datum(1), &unlimited()), None);
    }

    #[test]
    fn an_undecorated_guard_is_its_own_condition_and_the_enclosing_seal_pays() {
        let condition = equals(bound(0), int(1));
        let continuation = waiting(Some(condition.clone()));
        assert_eq!(
            of_continuation(&continuation),
            Some(Guard {
                condition: &condition,
                payer: Payer::Enclosing,
            })
        );
        assert_eq!(payer(&continuation), Ok(None));
    }

    #[test]
    fn a_sealed_guard_gives_its_body_as_the_condition_and_its_seal_as_the_payer() {
        let condition = equals(bound(0), int(1));
        let seal = named(private(7));
        let continuation = waiting(Some(sealed_guard(condition.clone(), seal.clone())));
        assert_eq!(
            of_continuation(&continuation),
            Some(Guard {
                condition: &condition,
                payer: Payer::Named(&seal),
            })
        );
        assert_eq!(
            payer(&continuation),
            Ok(Some(WalletOwner::Unforgeable(vec![7; 32])))
        );
    }

    #[test]
    fn a_signed_term_beside_anything_else_is_not_a_sealed_guard() {
        let mut guard = sealed_guard(equals(bound(0), int(1)), named(private(7)));
        guard.exprs = int(1).exprs;
        let continuation = waiting(Some(guard.clone()));
        assert_eq!(
            of_continuation(&continuation),
            Some(Guard {
                condition: &guard,
                payer: Payer::Enclosing,
            })
        );
        let decision = decide(&continuation, &datum(1), &unlimited()).unwrap();
        assert_eq!(decision.verdict, Verdict::DoesNotHold);
    }

    #[test]
    fn both_spellings_decide_the_same_condition_at_the_same_cost() {
        let condition = equals(bound(0), int(1));
        let plain = waiting(Some(condition.clone()));
        let sealed = waiting(Some(sealed_guard(condition, named(private(7)))));
        for (value, verdict) in [(1, Verdict::Holds), (2, Verdict::DoesNotHold)] {
            let of_plain = decide(&plain, &datum(value), &unlimited()).unwrap();
            let of_sealed = decide(&sealed, &datum(value), &unlimited()).unwrap();
            assert_eq!(of_plain.verdict, verdict);
            assert_eq!(of_plain, of_sealed);
        }
    }

    #[test]
    fn the_cost_is_the_sum_of_the_schedule_entries_for_the_work_done() {
        let condition = equals(bound(0), int(1));
        let continuation = waiting(Some(condition));
        let decision = decide(&continuation, &datum(1), &unlimited()).unwrap();
        let value = int(1);
        let expected = var_eval_cost(&value).value
            + 2 * value.encoded_len() as i64
            + equality_check_cost(&value, &value).value;
        assert_eq!(decision.cost.value, expected);
    }

    #[test]
    fn a_condition_that_is_not_a_boolean_does_not_hold() {
        let continuation = waiting(Some(int(3)));
        let decision = decide(&continuation, &datum(1), &unlimited()).unwrap();
        assert_eq!(decision.verdict, Verdict::DoesNotHold);
        assert_eq!(decision.cost.value, 0);
    }

    #[test]
    fn a_budget_below_the_cost_leaves_the_guard_undecided_within_the_budget() {
        let condition = equals(bound(0), int(1));
        let continuation = waiting(Some(condition));
        let full = decide(&continuation, &datum(1), &unlimited()).unwrap();
        let short = Cost::create(full.cost.value - 1, "short");
        let stopped = decide(&continuation, &datum(1), &short).unwrap();
        assert_eq!(stopped.verdict, Verdict::Undecided);
        assert!(stopped.cost.value <= short.value);
        let exact = decide(&continuation, &datum(1), &full.cost).unwrap();
        assert_eq!(exact, full);
    }

    struct Limits(Vec<(WalletOwner, RevAmount)>);

    impl Funding for Limits {
        fn gates(&self, record: &SealRecord) -> bool {
            record.owner != WalletOwner::Unforgeable(vec![9; 32])
        }

        fn limit(&self, wallet: &WalletOwner) -> RevAmount {
            self.0
                .iter()
                .find(|(owner, _)| owner == wallet)
                .map_or(RevAmount::ZERO, |(_, limit)| *limit)
        }
    }

    fn wallet(id: u8) -> WalletOwner { WalletOwner::Unforgeable(vec![id; 32]) }

    fn sealed_by(owner: u8, price: u64, guard: Par) -> TaggedContinuation {
        let record = SealRecord::new(wallet(owner), SealKind::Process, Origin {
            envelope: vec![9; 64],
            signers: vec![wallet(1)],
            phlo_price: price,
            phlo_limit: 0,
        });
        TaggedContinuation {
            tagged_cont: None,
            guard: Some(guard),
            seal: Some(record.to_proto()),
            guard_collections: true,
            starved: false,
        }
    }

    fn meter(limits: &[(u8, u64)]) -> Arc<MembraneMeter> {
        MembraneMeter::play(Arc::new(Limits(
            limits
                .iter()
                .map(|(id, limit)| (wallet(*id), RevAmount::from(*limit)))
                .collect(),
        )))
    }

    #[test]
    fn guard_holds_and_budgets_preserve_wide_balances() {
        let owner = wallet(5);
        let price = u64::MAX;
        let balance = RevAmount::from(3 * u128::from(price));
        let funded = MembraneMeter::play(Arc::new(Limits(vec![(owner.clone(), balance)])));
        let continuation = sealed_by(5, price, equals(bound(0), int(1)));
        assert_eq!(budget(&continuation, Some(&funded)), Ok(Some(3)));
        assert!(charge_on(Some(&funded), &continuation, 2).is_some());
        assert_eq!(funded.available(&owner), RevAmount::from(price));
        assert_eq!(budget(&continuation, Some(&funded)), Ok(Some(1)));
        let large = MembraneMeter::play(Arc::new(Limits(vec![(owner, RevAmount::MAX)])));
        assert_eq!(budget(&continuation, Some(&large)), Ok(Some(i64::MAX)));
    }

    #[test]
    fn the_budget_of_an_undecorated_guard_is_what_the_enclosing_seal_holds_over_the_price() {
        let continuation = sealed_by(5, 3, equals(bound(0), int(1)));
        let funded = meter(&[(5, 100), (7, 1_000)]);
        assert_eq!(budget(&continuation, Some(&funded)), Ok(Some(33)));
    }

    #[test]
    fn the_budget_of_a_sealed_guard_is_what_its_own_seal_holds_over_the_price() {
        let guard = sealed_guard(equals(bound(0), int(1)), named(private(7)));
        let continuation = sealed_by(5, 3, guard);
        let funded = meter(&[(5, 100), (7, 1_000)]);
        assert_eq!(budget(&continuation, Some(&funded)), Ok(Some(333)));
    }

    #[test]
    fn what_the_run_already_holds_comes_off_the_budget() {
        let continuation = sealed_by(5, 3, equals(bound(0), int(1)));
        let funded = meter(&[(5, 100)]);
        assert!(funded.hold(
            &[(wallet(5).canonical_bytes(), RevAmount::from_u64(40))]
                .into_iter()
                .collect()
        ));
        assert_eq!(budget(&continuation, Some(&funded)), Ok(Some(20)));
    }

    #[test]
    fn at_price_zero_the_budget_has_no_bound_even_for_an_empty_wallet() {
        let continuation = sealed_by(5, 0, equals(bound(0), int(1)));
        let empty = meter(&[]);
        assert_eq!(budget(&continuation, Some(&empty)), Ok(None));
    }

    #[test]
    fn an_empty_wallet_at_a_price_gives_an_empty_budget() {
        let continuation = sealed_by(5, 3, equals(bound(0), int(1)));
        let empty = meter(&[]);
        assert_eq!(budget(&continuation, Some(&empty)), Ok(Some(0)));
    }

    #[test]
    fn without_a_meter_or_a_seal_record_or_a_gate_the_budget_has_no_bound() {
        let continuation = sealed_by(5, 3, equals(bound(0), int(1)));
        assert_eq!(budget(&continuation, None), Ok(None));
        let unsealed = TaggedContinuation {
            seal: None,
            ..continuation.clone()
        };
        assert_eq!(budget(&unsealed, Some(&meter(&[]))), Ok(None));
        let ungated = sealed_by(9, 3, equals(bound(0), int(1)));
        assert_eq!(budget(&ungated, Some(&meter(&[]))), Ok(None));
        assert_eq!(
            budget_within(&ungated, Some(&meter(&[])), Some(40)),
            Ok(Some(40))
        );
        assert_eq!(
            budget_within(&ungated, Some(&meter(&[])), Some(-3)),
            Ok(Some(0))
        );
        assert_eq!(
            budget_within(&unsealed, Some(&meter(&[])), Some(40)),
            Ok(None)
        );
    }

    #[test]
    fn only_a_guard_marked_for_the_new_protocol_version_is_charged() {
        let marked = sealed_by(5, 3, equals(bound(0), int(1)));
        let legacy = TaggedContinuation {
            guard_collections: false,
            starved: false,
            ..marked.clone()
        };
        assert!(charges(&marked));
        assert!(!charges(&legacy));
        assert!(!charges(&waiting(None)));
        assert_eq!(work(&legacy, &datum(1), 1_000), None);
        let done = work(&marked, &datum(1), 1_000).unwrap();
        assert_eq!(done.verdict, GuardVerdict::Holds);
        assert!(done.phlo > 0);
        let stopped = work(&marked, &datum(1), done.phlo - 1).unwrap();
        assert_eq!(stopped.verdict, GuardVerdict::Undecided);
        assert!(stopped.phlo < done.phlo);
    }

    fn bind() -> BindPattern {
        BindPattern {
            patterns: vec![new_freevar_par(0, Vec::new())],
            remainder: None,
            free_count: 1,
        }
    }

    fn stored(value: i64, byte: u8) -> Datum<ListParWithRandom> {
        Datum {
            a: datum(value).remove(0),
            persist: false,
            source: Produce::new(
                Blake2b256Hash::from_bytes(vec![0; 32]),
                Blake2b256Hash::from_bytes(vec![byte; 32]),
                false,
            ),
            size: 1,
        }
    }

    fn arrival_pass(continuation: &TaggedContinuation, funded: &MembraneMeter) -> Outcome {
        let data = [stored(1, 1), stored(2, 2), stored(3, 3)];
        pass(
            &Matcher,
            &["c"],
            &[bind()],
            continuation,
            &[data.iter().collect()],
            None,
            budget(continuation, Some(funded)).unwrap(),
        )
        .unwrap()
    }

    fn one_check() -> i64 {
        let continuation = sealed_by(5, 1, equals(bound(0), int(1)));
        work(&continuation, &datum(1), i64::MAX).unwrap().phlo
    }

    #[test]
    fn at_price_zero_no_receive_is_starved_whatever_the_wallet_holds() {
        let continuation = sealed_by(5, 0, equals(bound(0), int(1)));
        let outcome = arrival_pass(&continuation, &meter(&[]));
        assert_eq!(outcome.candidates, 3);
        assert_eq!(outcome.phlo, 3 * one_check());
        assert!(!outcome.starved);
    }

    #[test]
    fn a_funded_receive_is_charged_for_every_new_candidate_and_is_not_starved() {
        let continuation = sealed_by(5, 2, equals(bound(0), int(1)));
        let enough = 2 * 3 * one_check() as u64;
        let outcome = arrival_pass(&continuation, &meter(&[(5, enough)]));
        assert_eq!(outcome.phlo, 3 * one_check());
        assert!(!outcome.starved);
    }

    #[test]
    fn an_underfunded_receive_is_drained_for_the_work_done_and_starved() {
        let continuation = sealed_by(5, 2, equals(bound(0), int(1)));
        let short = 2 * (3 * one_check() - 1) as u64;
        let outcome = arrival_pass(&continuation, &meter(&[(5, short)]));
        assert!(outcome.starved);
        assert!(outcome.phlo >= 2 * one_check());
        assert!(outcome.phlo < 3 * one_check());
        assert!(2 * outcome.phlo as u64 <= short);
    }

    #[test]
    fn an_arrival_at_an_empty_wallet_does_no_guard_work_and_charges_nothing() {
        let continuation = sealed_by(5, 2, equals(bound(0), int(1)));
        let outcome = arrival_pass(&continuation, &meter(&[]));
        assert_eq!(outcome.phlo, 0);
        assert!(outcome.starved);
    }

    #[test]
    fn the_matcher_marks_and_clears_starvation_and_holds_a_starved_receive_back() {
        let waiting = sealed_by(5, 2, equals(bound(0), int(1)));
        assert!(!Matcher.is_starved(&waiting));
        assert!(Matcher.admits_waiting(&waiting));
        let starved = Matcher.marked_starved(&waiting, true).unwrap();
        assert!(Matcher.is_starved(&starved));
        assert!(!Matcher.admits_waiting(&starved));
        assert_ne!(starved, waiting);
        assert_eq!(Matcher.marked_starved(&starved, false).unwrap(), waiting);
    }
}
