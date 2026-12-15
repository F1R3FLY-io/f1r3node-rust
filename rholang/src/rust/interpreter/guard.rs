use models::rhoapi::expr::ExprInstance;
use models::rhoapi::{
    CostSignature, CostSignedTerm, EList, EMap, ESet, ETuple, Expr, KeyValuePair,
    ListParWithRandom, Par, TaggedContinuation,
};
use prost::Message;
use rho_pure_eval::{Collections, Env as PureEnv, EvalError, Meter, Stopped, Work};

use super::accounting::costs::{
    boolean_and_cost, boolean_or_cost, collection_eval_cost, comparison_cost, division_cost,
    equality_check_cost, modulo_cost, multiplication_cost, string_comparison_cost,
    subtraction_cost, sum_cost, var_eval_cost, Cost,
};
use super::accounting::rev_stack::region::signature_owner_among;
use super::accounting::rev_stack::seal;
use super::accounting::rev_stack::{RevStackError, WalletOwner};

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
    matched.iter().flat_map(|m| m.pars.iter().cloned()).collect()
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
    use models::rhoapi::cost_signature::Value;
    use models::rhoapi::g_unforgeable::UnfInstance;
    use models::rhoapi::var::VarInstance;
    use models::rhoapi::{EEq, EVar, Expr, GPrivate, GUnforgeable, Var};

    use super::*;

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
}
