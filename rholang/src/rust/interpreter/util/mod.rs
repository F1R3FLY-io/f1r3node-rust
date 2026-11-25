use std::collections::HashMap;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{
    Bundle, Connective, CostSignedTerm, CostStack, Expr, GPrivate, GUnforgeable, If, Match, New,
    Par, Receive, Send,
};
use models::rust::utils::union;
use prost::Message;

use super::env::Env;
use super::errors::InterpreterError;
use super::matcher::has_locally_free::HasLocallyFree;
use super::rho_type::{RhoExpression, RhoUnforgeable};

pub mod address_tools;
pub mod base58;
pub mod vault_address;
#[cfg(feature = "chromadb")]
pub mod sbert_embeddings;

// Helper enum. This is 'GeneratedMessage' in Scala
#[derive(Clone, Debug)]
pub enum GeneratedMessage {
    Send(Send),
    Receive(Receive),
    New(New),
    Match(Match),
    Bundle(Bundle),
    Expr(Expr),
    If(If),
    CostSignedTerm(CostSignedTerm),
    CostStack(CostStack),
}

impl GeneratedMessage {
    pub fn encoded_len(&self) -> usize {
        match self {
            Self::Send(value) => value.encoded_len(),
            Self::Receive(value) => value.encoded_len(),
            Self::New(value) => value.encoded_len(),
            Self::Match(value) => value.encoded_len(),
            Self::Bundle(value) => value.encoded_len(),
            Self::Expr(value) => value.encoded_len(),
            Self::If(value) => value.encoded_len(),
            Self::CostSignedTerm(value) => value.encoded_len(),
            Self::CostStack(value) => value.encoded_len(),
        }
    }
}

pub fn evaluation_terms(par: &Par) -> Vec<GeneratedMessage> {
    vec![
        par.sends
            .iter()
            .cloned()
            .map(GeneratedMessage::Send)
            .collect::<Vec<_>>(),
        par.receives
            .iter()
            .cloned()
            .map(GeneratedMessage::Receive)
            .collect(),
        par.news
            .iter()
            .cloned()
            .map(GeneratedMessage::New)
            .collect(),
        par.matches
            .iter()
            .cloned()
            .map(GeneratedMessage::Match)
            .collect(),
        par.conditionals
            .iter()
            .cloned()
            .map(GeneratedMessage::If)
            .collect(),
        par.bundles
            .iter()
            .cloned()
            .map(GeneratedMessage::Bundle)
            .collect(),
        par.exprs
            .iter()
            .filter(|expr| {
                matches!(
                    expr.expr_instance,
                    Some(ExprInstance::EVarBody(_)) | Some(ExprInstance::EMethodBody(_))
                )
            })
            .cloned()
            .map(GeneratedMessage::Expr)
            .collect(),
        par.cost_signed_terms
            .iter()
            .cloned()
            .map(GeneratedMessage::CostSignedTerm)
            .collect(),
        par.cost_stacks
            .iter()
            .cloned()
            .map(GeneratedMessage::CostStack)
            .collect(),
    ]
    .into_iter()
    .flatten()
    .collect()
}

pub fn owned_evaluation_terms(par: Par) -> Vec<GeneratedMessage> {
    vec![
        par.sends
            .into_iter()
            .map(GeneratedMessage::Send)
            .collect::<Vec<_>>(),
        par.receives
            .into_iter()
            .map(GeneratedMessage::Receive)
            .collect(),
        par.news.into_iter().map(GeneratedMessage::New).collect(),
        par.matches
            .into_iter()
            .map(GeneratedMessage::Match)
            .collect(),
        par.conditionals
            .into_iter()
            .map(GeneratedMessage::If)
            .collect(),
        par.bundles
            .into_iter()
            .map(GeneratedMessage::Bundle)
            .collect(),
        par.exprs
            .into_iter()
            .filter(|expr| {
                matches!(
                    expr.expr_instance,
                    Some(ExprInstance::EVarBody(_)) | Some(ExprInstance::EMethodBody(_))
                )
            })
            .map(GeneratedMessage::Expr)
            .collect(),
        par.cost_signed_terms
            .into_iter()
            .map(GeneratedMessage::CostSignedTerm)
            .collect(),
        par.cost_stacks
            .into_iter()
            .map(GeneratedMessage::CostStack)
            .collect(),
    ]
    .into_iter()
    .flatten()
    .collect()
}

pub fn evaluation_random(
    rand: &Blake2b512Random,
    index: usize,
    term_count: usize,
) -> Result<Blake2b512Random, InterpreterError> {
    if term_count > i16::MAX as usize || index >= term_count {
        return Err(InterpreterError::ReduceError(format!(
            "The number of terms in the Par is {}, which exceeds the limit of {}",
            term_count,
            i16::MAX
        )));
    }
    if term_count == 1 {
        Ok(rand.clone())
    } else if term_count > 256 {
        Ok(rand.split_short(index as u16 as i16))
    } else {
        Ok(rand.split_byte(index as u8))
    }
}

pub fn allocate_new_bindings(
    new: &New,
    env: &Env<Par>,
    rand: &mut Blake2b512Random,
    urn_map: &HashMap<String, Par>,
) -> Result<Env<Par>, InterpreterError> {
    let bind_count = usize::try_from(new.bind_count).map_err(|_| {
        InterpreterError::ReduceError("new binding count cannot be negative".to_string())
    })?;
    let simple_count = bind_count.checked_sub(new.uri.len()).ok_or_else(|| {
        InterpreterError::ReduceError(
            "new URI binding count exceeds the total binding count".to_string(),
        )
    })?;
    let mut result = env.clone();
    for _ in 0..simple_count {
        result = result.put(Par::default().with_unforgeables(vec![GUnforgeable {
            unf_instance: Some(UnfInstance::GPrivateBody(GPrivate {
                id: rand.next().into_iter().map(|byte| byte as u8).collect(),
            })),
        }]));
    }
    for urn in &new.uri {
        let value = match urn_map.get(urn) {
            Some(value) => value.clone(),
            None => match new.injections.get(urn) {
                Some(value) => {
                    if value == &Par::default() {
                        Par::default()
                    } else if let Some(unforgeable) = RhoUnforgeable::unapply(value) {
                        let instance = unforgeable.unf_instance.ok_or_else(|| {
                            InterpreterError::BugFoundError(
                                "unf_instance field is None".to_string(),
                            )
                        })?;
                        Par::default().with_unforgeables(vec![GUnforgeable {
                            unf_instance: Some(instance),
                        }])
                    } else if let Some(expression) = RhoExpression::unapply(value) {
                        let instance = expression.expr_instance.ok_or_else(|| {
                            InterpreterError::BugFoundError(
                                "expr_instance field is None".to_string(),
                            )
                        })?;
                        Par::default().with_exprs(vec![Expr {
                            expr_instance: Some(instance),
                        }])
                    } else {
                        return Err(InterpreterError::BugFoundError(
                            "invalid injection".to_string(),
                        ));
                    }
                }
                None => {
                    return Err(InterpreterError::BugFoundError(format!(
                    "No value set for {}. This is a bug in the normalizer or on the path from it.",
                    urn
                )))
                }
            },
        };
        result = result.put(value);
    }
    Ok(result)
}

// These two functions need to be under 'rholang' dir because of HasLocallyFree Trait.
// This trait should, I think, be moved to models

// See models/src/main/scala/coop/rchain/models/rholang/implicits.scala - prepend
pub fn prepend_connective(mut p: Par, c: Connective, depth: i32) -> Par {
    p.locally_free = c.locally_free(depth);
    p.connective_used |= c.connective_used();
    p.connectives.insert(0, c);
    p
}

pub fn prepend_expr(mut p: Par, e: Expr, depth: i32) -> Par {
    p.locally_free = union(std::mem::take(&mut p.locally_free), e.locally_free(depth));
    p.connective_used |= e.connective_used();
    p.exprs.insert(0, e);
    p
}

pub fn prepend_new(mut p: Par, n: New) -> Par {
    p.locally_free = union(std::mem::take(&mut p.locally_free), n.locally_free.clone());
    p.connective_used |= n.connective_used();
    p.news.insert(0, n);
    p
}

pub fn prepend_bundle(mut p: Par, b: Bundle) -> Par {
    let body = b.body.as_ref().expect("a bundle always has a body");
    p.locally_free = union(
        std::mem::take(&mut p.locally_free),
        body.locally_free.clone(),
    );
    p.bundles.insert(0, b);
    p
}

// Rust port of Scala's `locallyFree.from(boundCount).map(x => x - boundCount)`:
// keep bits at positions >= bound_count, shift them down by bound_count.
//
// The bitset representation here is byte-per-bit (`Vec<u8>`, `bitset_contains`
// returns `v[i] != 0`). An earlier port iterated positions and emitted the
// shifted *index* as the output byte, ignoring each input byte's value —
// losing bits set at position exactly `bound_count` and inventing phantom
// bits above it. Slicing from `bound_count` preserves values byte-for-byte.
pub(crate) fn filter_and_adjust_bitset(bitset: Vec<u8>, bound_count: usize) -> Vec<u8> {
    if bitset.len() <= bound_count {
        return Vec::new();
    }
    bitset[bound_count..].to_vec()
}

#[cfg(test)]
mod filter_and_adjust_bitset_tests {
    use models::create_bit_vector;

    use super::filter_and_adjust_bitset;

    fn is_set(v: &[u8], i: usize) -> bool { v.get(i).copied().unwrap_or(0) != 0 }

    fn bits(v: &[u8]) -> Vec<usize> { (0..v.len()).filter(|&i| is_set(v, i)).collect() }

    #[test]
    fn bit_at_exactly_bound_count_shifts_to_zero() {
        // bit 2 set, bound_count = 2 → bit 0 of output must be set.
        let out = filter_and_adjust_bitset(create_bit_vector(&[2]), 2);
        assert!(is_set(&out, 0), "bit 0 must be set, got {out:?}");
        assert_eq!(bits(&out), vec![0]);
    }

    #[test]
    fn bits_below_bound_count_are_dropped() {
        // bits 0 and 1 set, bound_count = 2 → output has no set bits.
        let out = filter_and_adjust_bitset(create_bit_vector(&[0, 1]), 2);
        assert!(bits(&out).is_empty(), "no bits should survive, got {out:?}");
    }

    #[test]
    fn bits_above_bound_count_shift_down() {
        // bits 1, 3 set, bound_count = 2 → output has bit 1 set only.
        let out = filter_and_adjust_bitset(create_bit_vector(&[1, 3]), 2);
        assert_eq!(bits(&out), vec![1]);
    }

    #[test]
    fn empty_input_stays_empty() {
        let out = filter_and_adjust_bitset(Vec::new(), 2);
        assert!(out.is_empty());
    }

    #[test]
    fn input_shorter_than_bound_is_empty() {
        let out = filter_and_adjust_bitset(vec![1, 0], 5);
        assert!(out.is_empty());
    }

    #[test]
    fn chain_of_binders_preserves_bit() {
        // bit 5 set → filter_and_adjust(_, 5) → bit 0 set → filter_and_adjust(_, 1) → empty.
        // That's correct: bit 5 at the leaf shifts to bit 0 after crossing 5 binders,
        // then is captured (dropped) by the 6th binder.
        let after5 = filter_and_adjust_bitset(create_bit_vector(&[5]), 5);
        assert_eq!(bits(&after5), vec![0]);
        let after6 = filter_and_adjust_bitset(after5, 1);
        assert!(bits(&after6).is_empty());

        // bit 5 → cross 4 binders → bit 1 remains set; cross 1 more → bit 0 set.
        let after4 = filter_and_adjust_bitset(create_bit_vector(&[5]), 4);
        assert_eq!(bits(&after4), vec![1]);
        let after5b = filter_and_adjust_bitset(after4, 1);
        assert_eq!(bits(&after5b), vec![0]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluation_random_covers_the_complete_byte_index_domain() {
        let random = Blake2b512Random::create_from_bytes(&[7; 64]);
        for index in [0, 127, 128, 255] {
            assert_eq!(
                evaluation_random(&random, index, 256).unwrap(),
                random.split_byte(index as u8)
            );
        }
    }

    #[test]
    fn evaluation_random_switches_to_short_indices_above_256_terms() {
        let random = Blake2b512Random::create_from_bytes(&[11; 64]);
        for index in [0, 255, 256, i16::MAX as usize - 1] {
            assert_eq!(
                evaluation_random(&random, index, i16::MAX as usize).unwrap(),
                random.split_short(index as u16 as i16)
            );
        }
    }

    #[test]
    fn evaluation_random_rejects_out_of_range_indices_and_term_counts() {
        let random = Blake2b512Random::create_from_bytes(&[13; 64]);
        assert!(evaluation_random(&random, 1, 1).is_err());
        assert!(evaluation_random(&random, 0, i16::MAX as usize + 1).is_err());
    }
}
