use mettail_elab::canonical::RhoValue;
use mettail_grammar_core::DynamicValue;
use mettail_oslf_image::{Literal, Term};
use mettail_rholang_codegen::{
    decode_dynamic_native_label, ground_marker_tag_par, is_marked_object_label,
    parse_reflected_tag, reflected_tag_string, ReflectedCodecBudget,
};
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{Expr, GBigRational, GFixedPoint, Par};
use models::rust::rholang::implicits::GPrivateBuilder;
use models::rust::utils::{new_elist_par, union};
use prost::Message;

const LEAF_WORK: u64 = 1 << 32;
const LEAF_BYTES: usize = 1 << 28;
const STACK_RED_ZONE: usize = 128 * 1024;
const STACK_GROW_SIZE: usize = 1024 * 1024;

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

pub fn scalar(par: &Par) -> Option<&ExprInstance> {
    let instance = only_expr(par)?;
    matches!(
        instance,
        ExprInstance::GBool(_)
            | ExprInstance::GInt(_)
            | ExprInstance::GString(_)
            | ExprInstance::GUri(_)
            | ExprInstance::GByteArray(_)
            | ExprInstance::GInt32(_)
            | ExprInstance::GUint8(_)
            | ExprInstance::GUint16(_)
            | ExprInstance::GUint32(_)
            | ExprInstance::GUint64(_)
            | ExprInstance::GBigInt(_)
            | ExprInstance::GBigRat(_)
            | ExprInstance::GFixedPoint(_)
            | ExprInstance::GDouble(_)
            | ExprInstance::GFloat32(_)
    )
    .then_some(instance)
}

pub const SCALAR_SORTS: [&str; 15] = [
    "Bool",
    "Int",
    "String",
    "Uri",
    "ByteArray",
    "Int32",
    "UInt8",
    "UInt16",
    "UInt32",
    "UInt64",
    "BigInt",
    "BigRat",
    "FixedPoint",
    "Float64",
    "Float32",
];

pub const PROCESS_SORT: &str = "F1r3langProc";

pub fn is_ground_sort(sort: &str) -> bool {
    sort == PROCESS_SORT || SCALAR_SORTS.contains(&sort)
}

pub fn is_scalar(par: &Par) -> bool {
    scalar(par).is_some()
}

pub fn scalar_par(instance: ExprInstance) -> Par {
    Par::default().with_exprs(vec![Expr {
        expr_instance: Some(instance),
    }])
}

const URI: &str = "uri";
const BYTES: &str = "bytes";
const INT32: &str = "int32";
const UINT8: &str = "uint8";
const UINT16: &str = "uint16";
const UINT32: &str = "uint32";
const UINT64: &str = "uint64";
const BIG_INT: &str = "bigint";
const BIG_RAT: &str = "bigrat";
const FIXED_POINT: &str = "fixedpoint";
const DOUBLE: &str = "double";
const FLOAT32: &str = "float32";

fn other(kind: &str, value: RhoValue) -> Term {
    Term::Other {
        kind: kind.to_string(),
        value,
    }
}

pub fn scalar_term(par: &Par) -> Option<Term> {
    Some(match scalar(par)? {
        ExprInstance::GBool(value) => Term::Literal(Literal::Boolean(*value)),
        ExprInstance::GInt(value) => Term::Literal(Literal::Integer(i128::from(*value))),
        ExprInstance::GString(text) => Term::Literal(Literal::String(text.clone())),
        ExprInstance::GUri(text) => other(URI, RhoValue::String(text.clone())),
        ExprInstance::GByteArray(bytes) => other(BYTES, RhoValue::Bytes(bytes.clone())),
        ExprInstance::GInt32(value) => other(INT32, RhoValue::Integer(i128::from(*value))),
        ExprInstance::GUint8(value) => other(UINT8, RhoValue::Integer(i128::from(*value))),
        ExprInstance::GUint16(value) => other(UINT16, RhoValue::Integer(i128::from(*value))),
        ExprInstance::GUint32(value) => other(UINT32, RhoValue::Integer(i128::from(*value))),
        ExprInstance::GUint64(value) => other(UINT64, RhoValue::Integer(i128::from(*value))),
        ExprInstance::GBigInt(bytes) => other(BIG_INT, RhoValue::BigInt(bytes.clone())),
        ExprInstance::GBigRat(value) => other(
            BIG_RAT,
            RhoValue::BigRat {
                numerator: value.numerator.clone(),
                denominator: value.denominator.clone(),
            },
        ),
        ExprInstance::GFixedPoint(value) => other(
            FIXED_POINT,
            RhoValue::FixedPoint {
                unscaled: value.unscaled.clone(),
                scale: value.scale,
            },
        ),
        ExprInstance::GDouble(bits) => other(DOUBLE, RhoValue::FloatBits(*bits)),
        ExprInstance::GFloat32(bits) => other(FLOAT32, RhoValue::FloatBits(u64::from(*bits))),
        _ => return None,
    })
}

pub fn term_scalar(term: &Term) -> Option<Par> {
    let instance = match term {
        Term::Literal(Literal::Boolean(value)) => ExprInstance::GBool(*value),
        Term::Literal(Literal::Integer(value)) => ExprInstance::GInt(i64::try_from(*value).ok()?),
        Term::Literal(Literal::String(text)) => ExprInstance::GString(text.clone()),
        Term::Other { kind, value } => match (kind.as_str(), value) {
            (URI, RhoValue::String(text)) => ExprInstance::GUri(text.clone()),
            (BYTES, RhoValue::Bytes(bytes)) => ExprInstance::GByteArray(bytes.clone()),
            (INT32, RhoValue::Integer(value)) => ExprInstance::GInt32(i32::try_from(*value).ok()?),
            (UINT8, RhoValue::Integer(value)) => {
                ExprInstance::GUint8(u32::from(u8::try_from(*value).ok()?))
            }
            (UINT16, RhoValue::Integer(value)) => {
                ExprInstance::GUint16(u32::from(u16::try_from(*value).ok()?))
            }
            (UINT32, RhoValue::Integer(value)) => {
                ExprInstance::GUint32(u32::try_from(*value).ok()?)
            }
            (UINT64, RhoValue::Integer(value)) => {
                ExprInstance::GUint64(u64::try_from(*value).ok()?)
            }
            (BIG_INT, RhoValue::BigInt(bytes)) => ExprInstance::GBigInt(bytes.clone()),
            (BIG_RAT, RhoValue::BigRat { numerator, denominator }) => {
                ExprInstance::GBigRat(GBigRational {
                    numerator: numerator.clone(),
                    denominator: denominator.clone(),
                })
            }
            (FIXED_POINT, RhoValue::FixedPoint { unscaled, scale }) => {
                ExprInstance::GFixedPoint(GFixedPoint {
                    unscaled: unscaled.clone(),
                    scale: *scale,
                })
            }
            (DOUBLE, RhoValue::FloatBits(bits)) => ExprInstance::GDouble(*bits),
            (FLOAT32, RhoValue::FloatBits(bits)) => {
                ExprInstance::GFloat32(u32::try_from(*bits).ok()?)
            }
            _ => return None,
        },
        _ => return None,
    };
    Some(scalar_par(instance))
}

pub fn is_ground_child(label: &str, child: &Par) -> bool {
    if is_scalar(child) {
        return true;
    }
    matches!(
        only_expr(child),
        Some(ExprInstance::EListBody(list))
            if list.ps.get(1) == Some(&ground_marker_tag_par(label, true))
    )
}

pub fn node(label: &str, constructor: &str, children: Vec<Par>) -> Par {
    let tag = GPrivateBuilder::new_par_from_string(reflected_tag_string(label, constructor));
    let mut locally_free = tag.locally_free.clone();
    let mut elements = Vec::with_capacity(children.len() + 2);
    elements.push(tag);
    if is_marked_object_label(constructor) {
        let ground = children.iter().all(|child| is_ground_child(label, child));
        elements.push(ground_marker_tag_par(label, ground));
    }
    for child in children {
        locally_free = union(locally_free, child.locally_free.clone());
        elements.push(child);
    }
    new_elist_par(elements, locally_free.clone(), false, None, locally_free, false)
}

pub fn written(label: &str, term: &Term) -> Option<Par> {
    stacker::maybe_grow(STACK_RED_ZONE, STACK_GROW_SIZE, || match term {
        Term::Apply(constructor, arguments) => arguments
            .iter()
            .map(|argument| written(label, argument))
            .collect::<Option<Vec<_>>>()
            .map(|children| node(label, constructor, children)),
        Term::Literal(_) | Term::Other { .. } => term_scalar(term),
        Term::Variable(_) | Term::Hole => None,
    })
}

fn tag_of(par: &Par) -> Option<String> {
    let [unforgeable] = par.unforgeables.as_slice() else {
        return None;
    };
    if !par.exprs.is_empty() || !par.sends.is_empty() || !par.receives.is_empty() {
        return None;
    }
    match unforgeable.unf_instance.as_ref()? {
        UnfInstance::GPrivateBody(private) => String::decode(private.id.as_slice()).ok(),
        _ => None,
    }
}

fn leaf_scalar(label: &str, par: &Par) -> Option<Par> {
    let ExprInstance::EListBody(list) = only_expr(par)? else {
        return None;
    };
    let [head] = list.ps.as_slice() else {
        return None;
    };
    if list.remainder.is_some() {
        return None;
    }
    let tag = tag_of(head)?;
    let (theory, constructor) = parse_reflected_tag(&tag)?;
    if theory != label || !constructor.starts_with('^') {
        return None;
    }
    let mut work = 0;
    let mut cancelled = || false;
    let mut budget = ReflectedCodecBudget::new(&mut work, LEAF_WORK, LEAF_BYTES, &mut cancelled);
    let value = decode_dynamic_native_label(constructor, &mut budget).ok()??;
    let instance = match &value {
        DynamicValue::Boolean(value) => ExprInstance::GBool(*value),
        DynamicValue::Integer(value) => ExprInstance::GInt(i64::try_from(*value).ok()?),
        DynamicValue::Text(text) => ExprInstance::GString(text.clone()),
        DynamicValue::BigInt(bytes) => ExprInstance::GBigInt(bytes.clone()),
        DynamicValue::BigRat {
            numerator,
            denominator,
        } => ExprInstance::GBigRat(GBigRational {
            numerator: numerator.clone(),
            denominator: denominator.clone(),
        }),
        DynamicValue::FixedPoint { unscaled, scale } => ExprInstance::GFixedPoint(GFixedPoint {
            unscaled: unscaled.clone(),
            scale: *scale,
        }),
        _ => return None,
    };
    Some(scalar_par(instance))
}

fn with_scalar_leaves(label: &str, par: &Par) -> Option<Par> {
    stacker::maybe_grow(STACK_RED_ZONE, STACK_GROW_SIZE, || {
        let ExprInstance::EListBody(list) = only_expr(par)? else {
            return None;
        };
        let mut changed: Option<Vec<Par>> = None;
        for (index, element) in list.ps.iter().enumerate() {
            let replaced =
                leaf_scalar(label, element).or_else(|| with_scalar_leaves(label, element));
            if let Some(replaced) = replaced {
                changed.get_or_insert_with(|| list.ps.clone())[index] = replaced;
            }
        }
        let elements = changed?;
        let mut rewritten = par.clone();
        if let Some(ExprInstance::EListBody(list)) = rewritten.exprs[0].expr_instance.as_mut() {
            list.ps = elements;
        }
        Some(rewritten)
    })
}

pub fn scalar_leaves(label: &str, par: Par) -> Par {
    with_scalar_leaves(label, &par).unwrap_or(par)
}
