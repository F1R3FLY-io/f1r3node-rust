use models::rhoapi::expr::ExprInstance;
use models::rhoapi::Par;

use super::errors::InterpreterError;
use super::f1r3lang_ground::scalar;
use super::scalar_kind::found;

pub const METHOD: &str = "^collectionOfKind";

pub const COLLECTION_KINDS: [&str; 6] = ["List", "Tuple", "Set", "Map", "PathMap", "Zipper"];

pub fn not_of_kind(expected: &str, found: &str) -> String {
    format!("a hole of the collection kind {expected} was given {found}")
}

pub fn not_a_kind() -> String {
    format!("{METHOD}: the argument is not the name of a collection kind")
}

pub fn kind_named(argument: &Par) -> Option<&'static str> {
    match scalar(argument)? {
        ExprInstance::GString(name) => COLLECTION_KINDS.iter().copied().find(|kind| kind == name),
        _ => None,
    }
}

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
    alone.then_some(expr.expr_instance.as_ref()).flatten()
}

pub fn kind_of(value: &Par) -> Option<&'static str> {
    match only_expr(value)? {
        ExprInstance::EListBody(_) => Some("List"),
        ExprInstance::ETupleBody(_) => Some("Tuple"),
        ExprInstance::ESetBody(_) => Some("Set"),
        ExprInstance::EMapBody(_) => Some("Map"),
        ExprInstance::EPathmapBody(_) => Some("PathMap"),
        ExprInstance::EZipperBody(_) => Some("Zipper"),
        _ => None,
    }
}

pub fn call(value: Par, kind: &'static str) -> models::rhoapi::EMethod {
    let locally_free = value.locally_free.clone();
    models::rhoapi::EMethod {
        method_name: METHOD.to_string(),
        target: Some(value),
        arguments: vec![Par::default().with_exprs(vec![models::rhoapi::Expr {
            expr_instance: Some(ExprInstance::GString(kind.to_string())),
        }])],
        locally_free,
        connective_used: false,
    }
}

pub fn term_of(theory: &str) -> String { format!("a term of {theory}") }

fn theory_of_stored_term(value: &Par) -> Option<String> {
    match only_expr(value)? {
        ExprInstance::EListBody(list) => super::element_ground::theory_of_term(&list.ps),
        _ => None,
    }
}

pub fn check(value: &Par, kind: &Par) -> Result<(), InterpreterError> {
    let expected = kind_named(kind).ok_or_else(|| InterpreterError::ReduceError(not_a_kind()))?;
    if kind_of(value) != Some(expected) {
        return Err(InterpreterError::ReduceError(not_of_kind(
            expected,
            &found(value),
        )));
    }
    match theory_of_stored_term(value) {
        Some(theory) => Err(InterpreterError::ReduceError(not_of_kind(
            expected,
            &term_of(&theory),
        ))),
        None => Ok(()),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use models::rhoapi::g_unforgeable::UnfInstance;
    use models::rhoapi::{
        EList, EMap, EPathMap, ESet, ETuple, EZipper, Expr, GPrivate, GUnforgeable, KeyValuePair,
    };
    use prost::Message;

    use super::*;

    fn expr(instance: ExprInstance) -> Par {
        Par::default().with_exprs(vec![Expr {
            expr_instance: Some(instance),
        }])
    }

    fn text(value: &str) -> Par { expr(ExprInstance::GString(value.to_string())) }

    fn int(value: i64) -> Par { expr(ExprInstance::GInt(value)) }

    pub(crate) fn one_of_each() -> Vec<(&'static str, &'static str, Par)> {
        let path_map = EPathMap {
            ps: vec![int(1)],
            ..Default::default()
        };
        vec![
            (
                "List",
                "a list",
                expr(ExprInstance::EListBody(EList {
                    ps: vec![int(1), int(2)],
                    ..Default::default()
                })),
            ),
            (
                "Tuple",
                "a tuple",
                expr(ExprInstance::ETupleBody(ETuple {
                    ps: vec![int(1), int(2)],
                    ..Default::default()
                })),
            ),
            (
                "Set",
                "a set",
                expr(ExprInstance::ESetBody(ESet {
                    ps: vec![int(1), int(2)],
                    ..Default::default()
                })),
            ),
            (
                "Map",
                "a map",
                expr(ExprInstance::EMapBody(EMap {
                    kvs: vec![KeyValuePair {
                        key: Some(int(1)),
                        value: Some(int(2)),
                    }],
                    ..Default::default()
                })),
            ),
            (
                "PathMap",
                "a path map",
                expr(ExprInstance::EPathmapBody(path_map.clone())),
            ),
            (
                "Zipper",
                "a zipper",
                expr(ExprInstance::EZipperBody(EZipper {
                    pathmap: Some(path_map),
                    ..Default::default()
                })),
            ),
        ]
    }

    fn refusal(value: &Par, kind: &str) -> Option<String> {
        match check(value, &text(kind)) {
            Ok(()) => None,
            Err(InterpreterError::ReduceError(message)) => Some(message),
            Err(other) => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_samples_cover_the_six_kinds_once_each() {
        let names: Vec<&str> = one_of_each().iter().map(|(kind, _, _)| *kind).collect();
        assert_eq!(names, COLLECTION_KINDS.to_vec());
    }

    #[test]
    fn a_collection_passes_as_its_own_kind_and_as_no_other() {
        for (kind, what, value) in one_of_each() {
            let before = value.encode_to_vec();
            for expected in COLLECTION_KINDS {
                let refused = refusal(&value, expected);
                if expected == kind {
                    assert_eq!(refused, None, "{kind} as {expected}");
                } else {
                    assert_eq!(
                        refused,
                        Some(format!(
                            "a hole of the collection kind {expected} was given {what}"
                        )),
                        "{kind} as {expected}"
                    );
                }
            }
            assert_eq!(value.encode_to_vec(), before);
        }
    }

    #[test]
    fn an_empty_collection_is_a_collection_of_its_kind() {
        let empty = [
            ("List", expr(ExprInstance::EListBody(EList::default()))),
            ("Tuple", expr(ExprInstance::ETupleBody(ETuple::default()))),
            ("Set", expr(ExprInstance::ESetBody(ESet::default()))),
            ("Map", expr(ExprInstance::EMapBody(EMap::default()))),
            (
                "PathMap",
                expr(ExprInstance::EPathmapBody(EPathMap::default())),
            ),
            (
                "Zipper",
                expr(ExprInstance::EZipperBody(EZipper::default())),
            ),
        ];
        for (kind, value) in empty {
            assert_eq!(refusal(&value, kind), None, "{kind}");
        }
    }

    #[test]
    fn the_elements_are_not_looked_at() {
        let name = Par::default().with_unforgeables(vec![GUnforgeable {
            unf_instance: Some(UnfInstance::GPrivateBody(GPrivate { id: vec![1] })),
        }]);
        let inner = expr(ExprInstance::ESetBody(ESet {
            ps: vec![name.clone()],
            ..Default::default()
        }));
        let list = expr(ExprInstance::EListBody(EList {
            ps: vec![name, inner, text("List")],
            ..Default::default()
        }));
        assert_eq!(refusal(&list, "List"), None);
        assert_eq!(
            refusal(&list, "Set"),
            Some("a hole of the collection kind Set was given a list".to_string())
        );
    }

    #[test]
    fn a_stored_term_is_not_a_list() {
        use mettail_rholang_codegen::{ground_marker_tag_par, reflected_tag_string};
        use models::rust::utils::new_gint_par;

        let tag = |label: &str| {
            models::rust::rholang::implicits::GPrivateBuilder::new_par_from_string(
                reflected_tag_string("thA", label),
            )
        };
        let list = |ps: Vec<Par>| {
            expr(ExprInstance::EListBody(EList {
                ps,
                ..Default::default()
            }))
        };
        let refused =
            Some("a hole of the collection kind List was given a term of thA".to_string());
        let ground = list(vec![tag("One"), ground_marker_tag_par("thA", true)]);
        let not_ground = list(vec![tag("One"), ground_marker_tag_par("thA", false)]);
        let leaf = list(vec![tag("^dynamic-leaf"), new_gint_par(1, vec![], false)]);
        let marker_first = list(vec![ground_marker_tag_par("thA", true), int(1)]);
        for term in [ground, not_ground, leaf, marker_first] {
            assert_eq!(refusal(&term, "List"), refused);
        }

        let name = Par::default().with_unforgeables(vec![GUnforgeable {
            unf_instance: Some(UnfInstance::GPrivateBody(GPrivate { id: vec![1, 2, 3] })),
        }]);
        let text_name = models::rust::rholang::implicits::GPrivateBuilder::new_par_from_string(
            "not a tag".to_string(),
        );
        assert_eq!(refusal(&list(vec![name.clone(), int(1)]), "List"), None);
        assert_eq!(refusal(&list(vec![text_name, int(1)]), "List"), None);
        assert_eq!(refusal(&list(vec![int(1), tag("One")]), "List"), None);
        let tuple = expr(ExprInstance::ETupleBody(ETuple {
            ps: vec![tag("One"), ground_marker_tag_par("thA", true)],
            ..Default::default()
        }));
        assert_eq!(refusal(&tuple, "Tuple"), None);
    }

    #[test]
    fn what_is_not_a_collection_is_refused_and_named() {
        let name = Par::default().with_unforgeables(vec![GUnforgeable {
            unf_instance: Some(UnfInstance::GPrivateBody(GPrivate { id: vec![1] })),
        }]);
        let list = one_of_each()[0].2.clone();
        let beside = Par {
            exprs: list.exprs.clone(),
            unforgeables: name.unforgeables.clone(),
            ..Default::default()
        };
        let two = Par {
            exprs: vec![list.exprs[0].clone(), list.exprs[0].clone()],
            ..Default::default()
        };
        for (value, what) in [
            (int(1), "a value of the kind Int"),
            (text("List"), "a value of the kind String"),
            (name, "an unforgeable name"),
            (beside, "a process"),
            (two, "a process"),
            (Par::default(), "the empty process"),
        ] {
            assert_eq!(
                refusal(&value, "List"),
                Some(format!(
                    "a hole of the collection kind List was given {what}"
                ))
            );
        }
    }

    #[test]
    fn the_kind_is_one_of_the_six_names_and_nothing_else() {
        let list = one_of_each()[0].2.clone();
        for kind in COLLECTION_KINDS {
            assert_eq!(kind_named(&text(kind)), Some(kind));
        }
        for argument in [text("list"), text("Int"), text(""), int(1), list.clone()] {
            assert_eq!(kind_named(&argument), None);
            assert!(matches!(
                check(&list, &argument),
                Err(InterpreterError::ReduceError(message)) if message == not_a_kind()
            ));
        }
    }

    #[test]
    fn the_call_holds_the_value_and_the_name_of_the_kind() {
        let mut value = one_of_each()[2].2.clone();
        value.locally_free = vec![5];
        let made = call(value.clone(), "Set");
        assert_eq!(made.method_name, METHOD);
        assert_eq!(made.target, Some(value.clone()));
        assert_eq!(made.arguments.len(), 1);
        assert_eq!(kind_named(&made.arguments[0]), Some("Set"));
        assert_eq!(made.locally_free, vec![5]);
        assert!(!made.connective_used);
        assert!(check(&value, &made.arguments[0]).is_ok());
    }
}
