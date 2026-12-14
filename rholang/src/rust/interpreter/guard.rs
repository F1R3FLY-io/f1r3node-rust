use models::rhoapi::expr::ExprInstance;
use models::rhoapi::{CostSignature, CostSignedTerm, ListParWithRandom, Par, TaggedContinuation};
use prost::Message;
use rho_pure_eval::Env as PureEnv;
use rspace_plus_plus::rspace::search_charge::SearchWork;

use super::accounting::costs::search_cost;
use super::accounting::rev_stack::region::signature_owner_among;
use super::accounting::rev_stack::seal;
use super::accounting::rev_stack::{RevStackError, WalletOwner};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Holds,
    DoesNotHold,
    Undecided,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decision {
    pub verdict: Verdict,
    pub steps: u64,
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
    fn decide(&self, condition: &Par, candidate: &[Par], budget: u64) -> Decision;
}

pub struct Expressions;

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

pub fn expression_steps(condition: &Par, candidate: &[Par]) -> u64 {
    let references = rho_pure_eval::variable_references(condition) as u64;
    let bound: u64 = candidate.iter().map(|par| par.encoded_len() as u64).sum();
    let bytes = (condition.encoded_len() as u64)
        .saturating_add(bound.saturating_mul(references.saturating_add(1)));
    search_cost(SearchWork {
        candidates: 1,
        bytes,
    })
    .value
    .max(0) as u64
}

impl Decide for Expressions {
    fn decide(&self, condition: &Par, candidate: &[Par], budget: u64) -> Decision {
        let steps = expression_steps(condition, candidate);
        if steps > budget {
            return Decision {
                verdict: Verdict::Undecided,
                steps: 0,
            };
        }
        let env = PureEnv::new().extended(candidate.iter().cloned());
        let holds = rho_pure_eval::eval(condition, &env)
            .ok()
            .and_then(|result| as_bool(&result))
            == Some(true);
        Decision {
            verdict: if holds {
                Verdict::Holds
            } else {
                Verdict::DoesNotHold
            },
            steps,
        }
    }
}

pub fn decide(
    procedure: &dyn Decide,
    continuation: &TaggedContinuation,
    matched: &[ListParWithRandom],
    budget: u64,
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
        assert_eq!(decide(&Expressions, &waiting(None), &datum(1), u64::MAX), None);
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
        let decision = decide(&Expressions, &continuation, &datum(1), u64::MAX).unwrap();
        assert_eq!(decision.verdict, Verdict::DoesNotHold);
    }

    #[test]
    fn both_spellings_decide_the_same_condition_with_the_same_steps() {
        let condition = equals(bound(0), int(1));
        let plain = waiting(Some(condition.clone()));
        let sealed = waiting(Some(sealed_guard(condition, named(private(7)))));
        for (value, verdict) in [(1, Verdict::Holds), (2, Verdict::DoesNotHold)] {
            let of_plain = decide(&Expressions, &plain, &datum(value), u64::MAX).unwrap();
            let of_sealed = decide(&Expressions, &sealed, &datum(value), u64::MAX).unwrap();
            assert_eq!(of_plain.verdict, verdict);
            assert_eq!(of_plain, of_sealed);
            assert!(of_plain.steps > 0);
        }
    }

    #[test]
    fn a_condition_that_is_not_a_boolean_does_not_hold() {
        let continuation = waiting(Some(int(3)));
        let decision = decide(&Expressions, &continuation, &datum(1), u64::MAX).unwrap();
        assert_eq!(decision.verdict, Verdict::DoesNotHold);
    }

    #[test]
    fn a_budget_below_the_steps_leaves_the_guard_undecided_and_uses_nothing() {
        let condition = equals(bound(0), int(1));
        let continuation = waiting(Some(condition.clone()));
        let steps = expression_steps(&condition, &candidate(&datum(1)));
        assert_eq!(
            decide(&Expressions, &continuation, &datum(1), steps - 1),
            Some(Decision {
                verdict: Verdict::Undecided,
                steps: 0,
            })
        );
        assert_eq!(
            decide(&Expressions, &continuation, &datum(1), steps),
            Some(Decision {
                verdict: Verdict::Holds,
                steps,
            })
        );
    }

    #[test]
    fn steps_do_not_depend_on_the_verdict() {
        let condition = equals(bound(0), int(1));
        assert_eq!(
            expression_steps(&condition, &candidate(&datum(1))),
            expression_steps(&condition, &candidate(&datum(2)))
        );
    }
}
