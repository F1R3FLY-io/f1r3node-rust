use mettail_rholang_codegen::{ground_marker_tag_par, is_marked_object_label, parse_reflected_tag};
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{KeyValuePair, Par};
use prost::Message;

use super::errors::InterpreterError;

pub const METHOD: &str = "^elementGround";

pub const NOT_GROUND: &str =
    "a term in a collection is not ground: a term taken from under a binder cannot be an element";

fn only_expr(par: &Par) -> Option<&ExprInstance> {
    let [expr] = par.exprs.as_slice() else {
        return None;
    };
    let alone = par.sends.is_empty()
        && par.receives.is_empty()
        && par.news.is_empty()
        && par.matches.is_empty()
        && par.unforgeables.is_empty()
        && par.bundles.is_empty()
        && par.connectives.is_empty()
        && par.conditionals.is_empty()
        && par.cost_signed_terms.is_empty()
        && par.cost_stacks.is_empty();
    if alone {
        expr.expr_instance.as_ref()
    } else {
        None
    }
}

fn bare_name(par: &Par) -> Option<String> {
    let [unforgeable] = par.unforgeables.as_slice() else {
        return None;
    };
    let alone = par.exprs.is_empty()
        && par.sends.is_empty()
        && par.receives.is_empty()
        && par.news.is_empty()
        && par.matches.is_empty()
        && par.bundles.is_empty()
        && par.connectives.is_empty()
        && par.conditionals.is_empty()
        && par.cost_signed_terms.is_empty()
        && par.cost_stacks.is_empty();
    if !alone {
        return None;
    }
    match unforgeable.unf_instance.as_ref()? {
        UnfInstance::GPrivateBody(private) => String::decode(private.id.as_slice()).ok(),
        _ => None,
    }
}

pub fn theory_of_term(elements: &[Par]) -> Option<String> {
    let tag = bare_name(elements.first()?)?;
    let (theory, _) = parse_reflected_tag(&tag)?;
    Some(theory.to_string())
}

enum Children<'a> {
    Pars(std::slice::Iter<'a, Par>),
    Pairs(std::slice::Iter<'a, KeyValuePair>, Option<&'a Par>),
}

impl<'a> Iterator for Children<'a> {
    type Item = &'a Par;

    fn next(&mut self) -> Option<&'a Par> {
        match self {
            Children::Pars(pars) => pars.next(),
            Children::Pairs(pairs, value) => {
                if let Some(value) = value.take() {
                    return Some(value);
                }
                let pair = pairs.next()?;
                *value = pair.value.as_ref();
                match pair.key.as_ref() {
                    Some(key) => Some(key),
                    None => value.take(),
                }
            }
        }
    }
}

enum Class<'a> {
    Ground,
    NotGround,
    Collection(Children<'a>),
    Other,
}

enum Head {
    Marked(bool),
    Reserved,
}

fn term_head(elements: &[Par]) -> Option<Head> {
    let tag = bare_name(elements.first()?)?;
    let (theory, label) = parse_reflected_tag(&tag)?;
    if !is_marked_object_label(label) {
        return Some(Head::Reserved);
    }
    Some(Head::Marked(
        elements.get(1) == Some(&ground_marker_tag_par(theory, true)),
    ))
}

fn classify(value: &Par) -> Class<'_> {
    match only_expr(value) {
        Some(ExprInstance::EListBody(list)) => match term_head(&list.ps) {
            Some(Head::Marked(true)) => Class::Ground,
            Some(Head::Marked(false)) => Class::NotGround,
            Some(Head::Reserved) => Class::Other,
            None => Class::Collection(Children::Pars(list.ps.iter())),
        },
        Some(ExprInstance::ETupleBody(tuple)) => Class::Collection(Children::Pars(tuple.ps.iter())),
        Some(ExprInstance::ESetBody(set)) => Class::Collection(Children::Pars(set.ps.iter())),
        Some(ExprInstance::EPathmapBody(map)) => Class::Collection(Children::Pars(map.ps.iter())),
        Some(ExprInstance::EMapBody(map)) => {
            Class::Collection(Children::Pairs(map.kvs.iter(), None))
        }
        _ => Class::Other,
    }
}

fn not_ground() -> InterpreterError { InterpreterError::ReduceError(NOT_GROUND.to_string()) }

pub fn check<F>(value: &Par, mut charge: F) -> Result<(), InterpreterError>
where F: FnMut() -> Result<(), InterpreterError> {
    let mut open = match classify(value) {
        Class::NotGround => return Err(not_ground()),
        Class::Collection(children) => vec![children],
        Class::Ground | Class::Other => return Ok(()),
    };
    while let Some(children) = open.last_mut() {
        let Some(element) = children.next() else {
            open.pop();
            continue;
        };
        charge()?;
        match classify(element) {
            Class::NotGround => return Err(not_ground()),
            Class::Collection(children) => open.push(children),
            Class::Ground | Class::Other => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use mettail_rholang_codegen::reflected_tag_string;
    use models::rhoapi::{EList, EMap, EPathMap, ESet, ETuple, Expr, Send};
    use models::rust::rholang::implicits::GPrivateBuilder;

    use super::*;

    fn expr(instance: ExprInstance) -> Par {
        Par::default().with_exprs(vec![Expr {
            expr_instance: Some(instance),
        }])
    }

    fn int(value: i64) -> Par { expr(ExprInstance::GInt(value)) }

    fn list(ps: Vec<Par>) -> Par {
        expr(ExprInstance::EListBody(EList {
            ps,
            ..Default::default()
        }))
    }

    fn tuple(ps: Vec<Par>) -> Par {
        expr(ExprInstance::ETupleBody(ETuple {
            ps,
            ..Default::default()
        }))
    }

    fn set(ps: Vec<Par>) -> Par {
        expr(ExprInstance::ESetBody(ESet {
            ps,
            ..Default::default()
        }))
    }

    fn path_map(ps: Vec<Par>) -> Par {
        expr(ExprInstance::EPathmapBody(EPathMap {
            ps,
            ..Default::default()
        }))
    }

    fn map(kvs: Vec<(Par, Par)>) -> Par {
        expr(ExprInstance::EMapBody(EMap {
            kvs: kvs
                .into_iter()
                .map(|(key, value)| KeyValuePair {
                    key: Some(key),
                    value: Some(value),
                })
                .collect(),
            ..Default::default()
        }))
    }

    fn tag(theory: &str, label: &str) -> Par {
        GPrivateBuilder::new_par_from_string(reflected_tag_string(theory, label))
    }

    fn term(theory: &str, marker_of: &str, ground: bool) -> Par {
        list(vec![
            tag(theory, "Leaf"),
            ground_marker_tag_par(marker_of, ground),
            int(7),
        ])
    }

    fn gnd() -> Par { term("thA", "thA", true) }

    fn nog() -> Par { term("thA", "thA", false) }

    fn process() -> Par {
        Par::default().with_sends(vec![Send {
            chan: Some(int(1)),
            data: vec![nog()],
            ..Default::default()
        }])
    }

    fn visits(value: &Par) -> (Result<(), InterpreterError>, usize) {
        let mut count = 0;
        let result = check(value, || {
            count += 1;
            Ok(())
        });
        (result, count)
    }

    fn fails(value: &Par) -> bool {
        matches!(visits(value).0, Err(InterpreterError::ReduceError(text)) if text == NOT_GROUND)
    }

    fn wrap(kind: usize, inner: Par) -> Par {
        match kind {
            0 => list(vec![int(0), inner]),
            1 => tuple(vec![int(0), inner]),
            2 => set(vec![int(0), inner]),
            3 => path_map(vec![int(0), inner]),
            4 => map(vec![(int(0), int(1)), (inner, int(2))]),
            _ => map(vec![(int(0), int(1)), (int(2), inner)]),
        }
    }

    #[test]
    fn every_kind_of_collection_with_ground_terms_scalars_and_processes_passes() {
        for kind in 0..6 {
            for inner in [gnd(), int(3), process(), Par::default()] {
                let value = wrap(kind, inner);
                let before = value.encode_to_vec();
                assert!(visits(&value).0.is_ok(), "kind {kind}");
                assert_eq!(value.encode_to_vec(), before);
            }
        }
    }

    #[test]
    fn a_term_that_is_not_ground_fails_at_depth_one_and_three_in_each_kind() {
        for kind in 0..6 {
            assert!(fails(&wrap(kind, nog())), "kind {kind} depth 1");
            for middle in 0..6 {
                let deep = wrap(kind, wrap(middle, wrap(kind, nog())));
                assert!(fails(&deep), "kind {kind} through {middle} depth 3");
            }
        }
    }

    #[test]
    fn the_top_value_as_a_term_is_tested_and_not_charged() {
        assert!(matches!(visits(&gnd()), (Ok(()), 0)));
        let (result, count) = visits(&nog());
        assert!(matches!(result, Err(InterpreterError::ReduceError(text)) if text == NOT_GROUND));
        assert_eq!(count, 0);
        assert!(matches!(visits(&int(1)), (Ok(()), 0)));
        assert!(matches!(visits(&process()), (Ok(()), 0)));
    }

    #[test]
    fn one_visit_is_charged_for_each_value_below_the_top() {
        for n in [0usize, 1, 5, 40] {
            let flat = list((0..n).map(|i| int(i as i64)).collect());
            assert_eq!(visits(&flat).1, n);
        }
        let nested = list(vec![
            int(1),
            list(vec![int(2), tuple(vec![int(3), int(4)])]),
            gnd(),
        ]);
        assert_eq!(visits(&nested).1, 7);
        let keyed = map(vec![(int(1), gnd()), (int(2), list(vec![int(3)]))]);
        assert_eq!(visits(&keyed).1, 5);
        let terms = list(vec![gnd(), gnd()]);
        assert_eq!(visits(&terms).1, 2);
    }

    #[test]
    fn the_walk_stops_at_the_first_failure_and_charges_up_to_it() {
        for k in 1..=6usize {
            let mut elements: Vec<Par> = (0..6).map(|i| int(i)).collect();
            elements[k - 1] = nog();
            let (result, count) = visits(&list(elements));
            assert!(result.is_err());
            assert_eq!(count, k);
        }
        let in_order = map(vec![(int(1), int(2)), (nog(), nog())]);
        assert_eq!(visits(&in_order).1, 3);
        let value_side = map(vec![(int(1), nog()), (nog(), int(2))]);
        assert_eq!(visits(&value_side).1, 2);
    }

    #[test]
    fn the_charge_is_taken_before_the_value_is_looked_at() {
        for k in 1..=4usize {
            let value = list(vec![int(0), int(1), int(2), nog()]);
            let mut count = 0;
            let result = check(&value, || {
                count += 1;
                if count == k {
                    Err(InterpreterError::OutOfPhlogistonsError)
                } else {
                    Ok(())
                }
            });
            assert!(matches!(
                result,
                Err(InterpreterError::OutOfPhlogistonsError)
            ));
            assert_eq!(count, k);
        }
    }

    #[test]
    fn a_term_must_carry_the_ground_marker_of_its_own_theory() {
        assert!(visits(&list(vec![term("thB", "thB", true)])).0.is_ok());
        assert!(fails(&list(vec![term("thA", "thB", true)])));
        assert!(fails(&term("thA", "thB", true)));
        assert!(fails(&list(vec![list(vec![tag("thA", "Leaf")])])));
        assert!(fails(&list(vec![list(vec![tag("thA", "Leaf"), int(7)])])));
    }

    #[test]
    fn a_list_that_starts_with_a_name_that_is_not_a_tag_is_a_collection() {
        let plain = GPrivateBuilder::new_par_from_string("not a tag".to_string());
        let (result, count) = visits(&list(vec![plain.clone(), int(1), gnd()]));
        assert!(result.is_ok());
        assert_eq!(count, 3);
        assert!(fails(&list(vec![plain, nog()])));
    }

    #[test]
    fn a_list_headed_by_a_term_tag_with_a_reserved_label_is_passed_whole() {
        let marker_first = list(vec![ground_marker_tag_par("thA", false), int(1), nog()]);
        assert!(matches!(visits(&marker_first), (Ok(()), 0)));
        let leaf = list(vec![tag("thA", "^dynamic-leaf"), nog()]);
        assert!(matches!(visits(&leaf), (Ok(()), 0)));
        let (result, count) = visits(&list(vec![int(0), leaf, marker_first, int(1)]));
        assert!(result.is_ok());
        assert_eq!(count, 4);
        let bound = list(vec![
            tag("thA", mettail_rholang_codegen::BOUND_VAR_REFLECT_LABEL),
            ground_marker_tag_par("thA", false),
            int(0),
        ]);
        assert!(fails(&list(vec![bound])));
    }

    #[test]
    fn a_process_is_not_gone_into() {
        let (result, count) = visits(&list(vec![process()]));
        assert!(result.is_ok());
        assert_eq!(count, 1);
        let mixed = Par {
            exprs: list(vec![nog()]).exprs,
            sends: process().sends,
            ..Default::default()
        };
        assert!(matches!(visits(&mixed), (Ok(()), 0)));
    }

    #[test]
    fn deep_nesting_does_not_use_the_native_stack() {
        let mut value = list(vec![nog()]);
        for _ in 0..200_000 {
            value = list(vec![value]);
        }
        let (result, count) = visits(&value);
        assert!(result.is_err());
        assert_eq!(count, 200_001);
        let mut value = value;
        loop {
            let Some(ExprInstance::EListBody(inner)) =
                value.exprs.pop().and_then(|expr| expr.expr_instance)
            else {
                break;
            };
            let Some(next) = inner.ps.into_iter().next() else {
                break;
            };
            value = next;
        }
    }
}
