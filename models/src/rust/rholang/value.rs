//! Finished values: evaluation, substitution and sorting give them back as they are.

use std::cmp::Ordering;

use shared::rust::stack::with_stack_headroom;

use crate::rhoapi::expr::ExprInstance;
use crate::rhoapi::g_unforgeable::UnfInstance;
use crate::rhoapi::{Expr, Par};

/// Whether `par` is known to be a closed value in sorted form: at most one
/// ground term, name, bundle or collection of such values in each `Par`, and
/// no recorded free variables. `false` only means that it is not known.
pub fn is_sorted_value(par: &Par) -> bool {
    par.locally_free.is_empty() && is_sorted_value_but_for_free(par)
}

/// [`is_sorted_value`] for any `locally_free` of `par` itself, where the
/// evaluation of a variable leaves the index of the variable.
pub fn is_sorted_value_but_for_free(par: &Par) -> bool {
    if par.connective_used
        || par.exprs.len() + par.unforgeables.len() + par.bundles.len() > 1
        || !par.sends.is_empty()
        || !par.receives.is_empty()
        || !par.news.is_empty()
        || !par.matches.is_empty()
        || !par.connectives.is_empty()
        || !par.conditionals.is_empty()
        || !par.cost_signed_terms.is_empty()
        || !par.cost_stacks.is_empty()
        || !par.use_blocks.is_empty()
    {
        return false;
    }
    match (par.exprs.first(), par.bundles.first()) {
        (Some(expr), _) => is_sorted_expr(expr),
        // Substitution merges a bundle in a bundle.
        (_, Some(bundle)) => bundle
            .body
            .as_ref()
            .is_some_and(|body| body.bundles.is_empty() && is_sorted_value(body)),
        _ => true,
    }
}

fn is_sorted_expr(expr: &Expr) -> bool {
    let all = |ps: &[Par]| with_stack_headroom(|| ps.iter().all(is_sorted_value));
    match &expr.expr_instance {
        Some(
            ExprInstance::GBool(_)
            | ExprInstance::GInt(_)
            | ExprInstance::GString(_)
            | ExprInstance::GUri(_)
            | ExprInstance::GByteArray(_),
        ) => true,
        Some(ExprInstance::EListBody(list)) => {
            list.locally_free.is_empty()
                && !list.connective_used
                && list.remainder.is_none()
                && all(&list.ps)
        }
        Some(ExprInstance::ETupleBody(tuple)) => {
            tuple.locally_free.is_empty() && !tuple.connective_used && all(&tuple.ps)
        }
        Some(ExprInstance::ESetBody(set)) => {
            set.locally_free.is_empty()
                && !set.connective_used
                && set.remainder.is_none()
                && all(&set.ps)
                && set.ps.is_sorted_by(comes_before)
        }
        Some(ExprInstance::EMapBody(map)) => {
            let sorted = |par: &Option<Par>| par.as_ref().is_some_and(is_sorted_value);
            map.locally_free.is_empty()
                && !map.connective_used
                && map.remainder.is_none()
                && with_stack_headroom(|| {
                    (map.kvs.iter()).all(|kv| sorted(&kv.key) && sorted(&kv.value))
                })
                && (map.kvs.iter().flat_map(|kv| &kv.key)).is_sorted_by(|a, b| comes_before(a, b))
        }
        _ => false,
    }
}

fn comes_before(a: &Par, b: &Par) -> bool { order(a, b) == Some(Ordering::Less) }

/// The order in which the sorter puts two finished values, if it is known
/// without their scores: for numbers, strings, private names, and bundles,
/// lists and tuples of these.
fn order(a: &Par, b: &Par) -> Option<Ordering> {
    if let ([a], [b]) = (&a.exprs[..], &b.exprs[..]) {
        return match (a.expr_instance.as_ref()?, b.expr_instance.as_ref()?) {
            (ExprInstance::GInt(a), ExprInstance::GInt(b)) => Some(a.cmp(b)),
            (ExprInstance::GString(a), ExprInstance::GString(b)) => Some(a.cmp(b)),
            (ExprInstance::EListBody(a), ExprInstance::EListBody(b)) => order_all(&a.ps, &b.ps),
            (ExprInstance::ETupleBody(a), ExprInstance::ETupleBody(b)) => order_all(&a.ps, &b.ps),
            _ => None,
        };
    }
    if let ([a], [b]) = (&a.bundles[..], &b.bundles[..]) {
        let same_flags = (a.write_flag, a.read_flag) == (b.write_flag, b.read_flag);
        return same_flags.then(|| order(a.body.as_ref()?, b.body.as_ref()?))?;
    }
    match (&a.unforgeables[..], &b.unforgeables[..]) {
        ([a], [b]) => match (a.unf_instance.as_ref()?, b.unf_instance.as_ref()?) {
            (UnfInstance::GPrivateBody(a), UnfInstance::GPrivateBody(b)) => Some(a.id.cmp(&b.id)),
            _ => None,
        },
        _ => None,
    }
}

fn order_all(a: &[Par], b: &[Par]) -> Option<Ordering> {
    for (a, b) in a.iter().zip(b) {
        match order(a, b)? {
            Ordering::Equal => {}
            unequal => return Some(unequal),
        }
    }
    Some(a.len().cmp(&b.len()))
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::rhoapi::{Bundle, EList, ETuple, GPrivate, GUnforgeable};
    use crate::rust::rholang::sorter::par_sort_matcher::ParSortMatcher;
    use crate::rust::rholang::sorter::score_tree::compare_score_trees;
    use crate::rust::rholang::sorter::sortable::Sortable;

    fn expr(instance: ExprInstance) -> Par {
        Par::default().with_exprs(vec![Expr {
            expr_instance: Some(instance),
        }])
    }

    fn key() -> impl Strategy<Value = Par> {
        let leaf = prop_oneof![
            Just(Par::default()),
            any::<bool>().prop_map(|x| expr(ExprInstance::GBool(x))),
            prop_oneof![-2i64..3, any::<i64>()].prop_map(|x| expr(ExprInstance::GInt(x))),
            "[abé]{0,2}".prop_map(|x| expr(ExprInstance::GString(x))),
            prop::collection::vec(0u8..3, 1..3).prop_map(|id| {
                Par::default().with_unforgeables(vec![GUnforgeable {
                    unf_instance: Some(UnfInstance::GPrivateBody(GPrivate { id })),
                }])
            }),
        ];
        leaf.prop_recursive(3, 12, 3, |inner| {
            let some = prop::collection::vec(inner.clone(), 0..3);
            prop_oneof![
                some.clone().prop_map(|ps| {
                    expr(ExprInstance::EListBody(EList {
                        ps,
                        ..Default::default()
                    }))
                }),
                some.prop_map(|ps| {
                    expr(ExprInstance::ETupleBody(ETuple {
                        ps,
                        ..Default::default()
                    }))
                }),
                (inner, any::<bool>(), any::<bool>()).prop_map(|(body, write_flag, read_flag)| {
                    Par::default().with_bundles(vec![Bundle {
                        body: Some(body),
                        write_flag,
                        read_flag,
                    }])
                }),
            ]
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(20_000))]

        #[test]
        fn the_order_is_that_of_the_sorter(a in key(), b in key()) {
            let score = |par| ParSortMatcher::sort_match(par).score;
            if let Some(order) = order(&a, &b) {
                prop_assert_eq!(order, compare_score_trees(&score(&a), &score(&b)));
            }
        }
    }
}
