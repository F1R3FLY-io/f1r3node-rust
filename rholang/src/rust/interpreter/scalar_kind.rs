use models::rhoapi::expr::ExprInstance;
use models::rhoapi::Par;

use super::errors::InterpreterError;
use super::f1r3lang_ground::{scalar, sort_of, SCALAR_SORTS};

pub const METHOD: &str = "^scalarOfKind";

pub fn not_of_kind(expected: &str, found: &str) -> String {
    format!("a hole of the scalar kind {expected} was given {found}")
}

pub fn not_a_kind() -> String {
    format!("{METHOD}: the argument is not the name of a scalar kind")
}

pub fn kind_named(argument: &Par) -> Option<&'static str> {
    match scalar(argument)? {
        ExprInstance::GString(name) => SCALAR_SORTS.iter().copied().find(|kind| kind == name),
        _ => None,
    }
}

pub fn kind_of_sort(
    sort: &str,
    carrier: Option<&mettail_grammar_core::Carrier>,
) -> Option<&'static str> {
    use mettail_grammar_core::{BuiltinCarrier, Carrier};

    if let Some(kind) = SCALAR_SORTS.iter().copied().find(|kind| *kind == sort) {
        return Some(kind);
    }
    match carrier? {
        Carrier::Builtin(BuiltinCarrier::Boolean) => Some("Bool"),
        Carrier::Builtin(BuiltinCarrier::String) => Some("String"),
        Carrier::Builtin(BuiltinCarrier::Bytes) => Some("ByteArray"),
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

fn alone(par: &Par) -> bool {
    par.sends.is_empty()
        && par.receives.is_empty()
        && par.news.is_empty()
        && par.matches.is_empty()
        && par.bundles.is_empty()
        && par.connectives.is_empty()
        && par.conditionals.is_empty()
        && par.cost_signed_terms.is_empty()
        && par.cost_stacks.is_empty()
}

pub fn found(value: &Par) -> String {
    if let Some(kind) = scalar(value).and_then(sort_of) {
        return format!("a value of the kind {kind}");
    }
    if *value == Par::default() {
        return "the empty process".to_string();
    }
    if !alone(value) {
        return "a process".to_string();
    }
    let what = match (value.exprs.as_slice(), value.unforgeables.as_slice()) {
        ([], [_]) => "an unforgeable name",
        ([expr], []) => match expr.expr_instance.as_ref() {
            Some(ExprInstance::EListBody(_)) => "a list",
            Some(ExprInstance::ETupleBody(_)) => "a tuple",
            Some(ExprInstance::ESetBody(_)) => "a set",
            Some(ExprInstance::EMapBody(_)) => "a map",
            Some(ExprInstance::EPathmapBody(_)) => "a path map",
            Some(ExprInstance::EZipperBody(_)) => "a zipper",
            _ => "an expression that is not a scalar",
        },
        _ => "a process",
    };
    what.to_string()
}

pub fn check(value: &Par, kind: &Par) -> Result<(), InterpreterError> {
    let expected = kind_named(kind).ok_or_else(|| InterpreterError::ReduceError(not_a_kind()))?;
    if scalar(value).and_then(sort_of) == Some(expected) {
        Ok(())
    } else {
        Err(InterpreterError::ReduceError(not_of_kind(expected, &found(value))))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use models::rhoapi::{EList, Expr, GBigRational, GFixedPoint, GPrivate, GUnforgeable, Send};
    use models::rhoapi::g_unforgeable::UnfInstance;
    use prost::Message;

    use super::*;

    fn expr(instance: ExprInstance) -> Par {
        Par::default().with_exprs(vec![Expr {
            expr_instance: Some(instance),
        }])
    }

    fn text(value: &str) -> Par { expr(ExprInstance::GString(value.to_string())) }

    pub(crate) fn one_of_each() -> Vec<(&'static str, Par)> {
        vec![
            ("Bool", expr(ExprInstance::GBool(false))),
            ("Int", expr(ExprInstance::GInt(-7))),
            ("String", text("Int")),
            ("Uri", expr(ExprInstance::GUri("rho:id:x".to_string()))),
            ("ByteArray", expr(ExprInstance::GByteArray(vec![0, 255]))),
            ("Int32", expr(ExprInstance::GInt32(-7))),
            ("UInt8", expr(ExprInstance::GUint8(7))),
            ("UInt16", expr(ExprInstance::GUint16(7))),
            ("UInt32", expr(ExprInstance::GUint32(7))),
            ("UInt64", expr(ExprInstance::GUint64(7))),
            ("BigInt", expr(ExprInstance::GBigInt(vec![7]))),
            (
                "BigRat",
                expr(ExprInstance::GBigRat(GBigRational {
                    numerator: vec![7],
                    denominator: vec![2],
                })),
            ),
            (
                "FixedPoint",
                expr(ExprInstance::GFixedPoint(GFixedPoint {
                    unscaled: vec![7],
                    scale: 3,
                })),
            ),
            ("Float64", expr(ExprInstance::GDouble(1.5f64.to_bits()))),
            ("Float32", expr(ExprInstance::GFloat32(1.5f32.to_bits()))),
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
    fn the_samples_cover_the_fifteen_kinds_once_each() {
        let names: Vec<&str> = one_of_each().iter().map(|(kind, _)| *kind).collect();
        assert_eq!(names, SCALAR_SORTS.to_vec());
    }

    #[test]
    fn a_value_passes_as_its_own_kind_and_as_no_other() {
        for (kind, value) in one_of_each() {
            let before = value.encode_to_vec();
            for expected in SCALAR_SORTS {
                let refused = refusal(&value, expected);
                if expected == kind {
                    assert_eq!(refused, None, "{kind} as {expected}");
                } else {
                    assert_eq!(
                        refused,
                        Some(format!(
                            "a hole of the scalar kind {expected} was given a value of the kind {kind}"
                        )),
                        "{kind} as {expected}"
                    );
                }
            }
            assert_eq!(value.encode_to_vec(), before);
        }
    }

    #[test]
    fn a_fixed_point_number_of_any_scale_is_a_fixed_point_number() {
        for scale in [0u32, 1, 18, 4_000_000_000] {
            let value = expr(ExprInstance::GFixedPoint(GFixedPoint {
                unscaled: vec![1],
                scale,
            }));
            assert_eq!(refusal(&value, "FixedPoint"), None);
        }
    }

    #[test]
    fn what_is_not_a_scalar_is_refused_and_named() {
        let list = expr(ExprInstance::EListBody(EList {
            ps: vec![expr(ExprInstance::GInt(1))],
            ..Default::default()
        }));
        let name = Par::default().with_unforgeables(vec![GUnforgeable {
            unf_instance: Some(UnfInstance::GPrivateBody(GPrivate { id: vec![1] })),
        }]);
        let process = Par::default().with_sends(vec![Send {
            chan: Some(text("c")),
            data: vec![],
            ..Default::default()
        }]);
        let mixed = Par {
            exprs: expr(ExprInstance::GInt(1)).exprs,
            sends: process.sends.clone(),
            ..Default::default()
        };
        let two = Par {
            exprs: vec![
                expr(ExprInstance::GInt(1)).exprs[0].clone(),
                expr(ExprInstance::GInt(2)).exprs[0].clone(),
            ],
            ..Default::default()
        };
        for (value, what) in [
            (list, "a list"),
            (name, "an unforgeable name"),
            (process, "a process"),
            (mixed, "a process"),
            (two, "a process"),
            (Par::default(), "the empty process"),
        ] {
            assert_eq!(
                refusal(&value, "Int"),
                Some(format!("a hole of the scalar kind Int was given {what}"))
            );
        }
    }

    #[test]
    fn a_sort_of_another_name_tests_as_the_kind_of_its_carrier() {
        use mettail_grammar_core::{BuiltinCarrier, Carrier};

        let boolean = Carrier::Builtin(BuiltinCarrier::Boolean);
        let string = Carrier::Builtin(BuiltinCarrier::String);
        let bytes = Carrier::Builtin(BuiltinCarrier::Bytes);
        assert_eq!(kind_of_sort("Flag", Some(&boolean)), Some("Bool"));
        assert_eq!(kind_of_sort("Label", Some(&string)), Some("String"));
        assert_eq!(kind_of_sort("Blob", Some(&bytes)), Some("ByteArray"));
        for kind in SCALAR_SORTS {
            assert_eq!(kind_of_sort(kind, None), Some(kind));
            assert_eq!(kind_of_sort(kind, Some(&Carrier::Dynamic)), Some(kind));
        }
        assert_eq!(kind_of_sort("Flag", None), None);
        assert_eq!(kind_of_sort("Flag", Some(&Carrier::Dynamic)), None);
        for wide in [
            BuiltinCarrier::Integer,
            BuiltinCarrier::Rational,
            BuiltinCarrier::FixedPoint,
            BuiltinCarrier::Float,
        ] {
            assert_eq!(kind_of_sort("Level", Some(&Carrier::Builtin(wide))), None);
        }
        let flag = kind_of_sort("Flag", Some(&boolean)).expect("a kind");
        assert_eq!(refusal(&expr(ExprInstance::GBool(true)), flag), None);
        assert_eq!(
            refusal(&expr(ExprInstance::GInt(1)), flag),
            Some("a hole of the scalar kind Bool was given a value of the kind Int".to_string())
        );
        assert_eq!(refusal(&expr(ExprInstance::GBool(true)), "Flag"), Some(not_a_kind()));
    }

    #[test]
    fn the_call_holds_the_value_and_the_name_of_the_kind() {
        let mut value = expr(ExprInstance::GInt(1));
        value.locally_free = vec![5];
        let made = call(value.clone(), "Int");
        assert_eq!(made.method_name, METHOD);
        assert_eq!(made.target, Some(value.clone()));
        assert_eq!(made.arguments.len(), 1);
        assert_eq!(kind_named(&made.arguments[0]), Some("Int"));
        assert_eq!(made.locally_free, vec![5]);
        assert!(!made.connective_used);
        assert!(check(&value, &made.arguments[0]).is_ok());
    }

    #[test]
    fn a_scalar_beside_a_name_is_not_a_scalar() {
        let name = GUnforgeable {
            unf_instance: Some(UnfInstance::GPrivateBody(GPrivate { id: vec![1] })),
        };
        let beside = Par {
            exprs: expr(ExprInstance::GInt(1)).exprs,
            unforgeables: vec![name],
            ..Default::default()
        };
        assert_eq!(
            refusal(&beside, "Int"),
            Some("a hole of the scalar kind Int was given a process".to_string())
        );
    }

    #[test]
    fn the_kind_is_one_of_the_fifteen_names_and_nothing_else() {
        let value = expr(ExprInstance::GBool(true));
        for name in ["Level", "bool", "F1r3langProc", "F1r3langTerm", "List", ""] {
            assert_eq!(refusal(&value, name), Some(not_a_kind()), "{name}");
        }
        assert!(matches!(
            check(&value, &expr(ExprInstance::GInt(1))),
            Err(InterpreterError::ReduceError(message)) if message == not_a_kind()
        ));
        assert!(matches!(
            check(&value, &Par::default()),
            Err(InterpreterError::ReduceError(message)) if message == not_a_kind()
        ));
    }
}
