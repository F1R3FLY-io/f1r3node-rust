use mettail_elab::canonical::RhoValue;
use mettail_grammar_core::DynamicValue;
use mettail_oslf_image::{Literal, Term};
use mettail_rholang_codegen::{
    decode_dynamic_native_label, ground_marker_tag_par, is_marked_object_label,
    parse_reflected_tag, reflected_tag_string, FltPatternReflection, ReflectedCodecBudget,
    BOUND_VAR_REFLECT_LABEL,
};
use models::rhoapi::var::VarInstance;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{EMethod, Expr, GBigRational, GFixedPoint, Par};
use models::rust::rholang::implicits::GPrivateBuilder;
use models::rust::utils::{new_elist_par, new_freevar_par, union};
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

pub fn sort_of(instance: &ExprInstance) -> Option<&'static str> {
    Some(match instance {
        ExprInstance::GBool(_) => "Bool",
        ExprInstance::GInt(_) => "Int",
        ExprInstance::GString(_) => "String",
        ExprInstance::GUri(_) => "Uri",
        ExprInstance::GByteArray(_) => "ByteArray",
        ExprInstance::GInt32(_) => "Int32",
        ExprInstance::GUint8(_) => "UInt8",
        ExprInstance::GUint16(_) => "UInt16",
        ExprInstance::GUint32(_) => "UInt32",
        ExprInstance::GUint64(_) => "UInt64",
        ExprInstance::GBigInt(_) => "BigInt",
        ExprInstance::GBigRat(_) => "BigRat",
        ExprInstance::GFixedPoint(_) => "FixedPoint",
        ExprInstance::GDouble(_) => "Float64",
        ExprInstance::GFloat32(_) => "Float32",
        _ => return None,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FormulaKind {
    pub sort: &'static str,
    pub scale: Option<u32>,
}

impl std::fmt::Display for FormulaKind {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.scale {
            Some(scale) => write!(formatter, "{} of scale {scale}", self.sort),
            None => formatter.write_str(self.sort),
        }
    }
}

pub fn formula_kind(par: &Par) -> Option<FormulaKind> {
    let instance = scalar(par)?;
    let scale = match instance {
        ExprInstance::GFixedPoint(value) => Some(value.scale),
        _ => None,
    };
    Some(FormulaKind { sort: sort_of(instance)?, scale })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WrittenScalar {
    pub slot: String,
    pub kind: String,
    pub written: String,
}

pub fn written_value(kind: &str, written: &str) -> Result<Par, String> {
    match std::panic::catch_unwind(|| value_of_text(kind, written)) {
        Ok(result) => result,
        Err(_) => Err(format!(
            "`{written}` is not a {kind}: rholang's compiler stopped on it"
        )),
    }
}

fn value_of_text(kind: &str, written: &str) -> Result<Par, String> {
    use crate::rust::interpreter::compiler::compiler::preprocess_floats;
    use crate::rust::interpreter::compiler::normalizer::ground_normalize_matcher::normalize_ground;

    let refused = |why: String| format!("`{written}` is not a {kind}: {why}");
    let source = preprocess_floats(written);
    let parser = rholang_parser::RholangParser::new();
    let procs = match parser.parse(&source) {
        validated::Validated::Good(procs) => procs,
        validated::Validated::Fail(failures) => {
            return Err(refused(format!("rholang does not read it ({failures:?})")))
        }
    };
    let [proc] = procs.as_slice() else {
        return Err(refused(format!("it is {} processes", procs.len())));
    };
    let expr = normalize_ground(proc.proc).map_err(|error| match error {
        crate::rust::interpreter::errors::InterpreterError::BugFoundError(_) => {
            refused("it is not a ground value".to_string())
        }
        other => refused(other.to_string()),
    })?;
    let instance = expr
        .expr_instance
        .ok_or_else(|| refused("it has no value".to_string()))?;
    match sort_of(&instance) {
        Some(actual) if actual == kind => Ok(scalar_par(instance)),
        Some(actual) => Err(refused(format!("rholang reads it as a {actual}"))),
        None => Err(refused("it is not a ground value".to_string())),
    }
}

struct Filled {
    par: Par,
    has_hole: bool,
    ground: bool,
}

struct SlotFill<'a> {
    label: &'a str,
    levels: &'a [Option<i32>],
    values: &'a [Option<Par>],
}

impl SlotFill<'_> {
    fn walk(&self, par: &Par) -> Filled {
        stacker::maybe_grow(STACK_RED_ZONE, STACK_GROW_SIZE, || self.walk_at(par))
    }

    fn walk_at(&self, par: &Par) -> Filled {
        let unchanged = |ground: bool| Filled {
            par: par.clone(),
            has_hole: false,
            ground,
        };
        match only_expr(par) {
            Some(ExprInstance::EVarBody(var)) => {
                match var.v.as_ref().and_then(|v| v.var_instance.as_ref()) {
                    Some(VarInstance::FreeVar(level)) => {
                        let level = *level as usize;
                        match (&self.values[level], self.levels[level]) {
                            (Some(value), _) => Filled {
                                par: value.clone(),
                                has_hole: false,
                                ground: true,
                            },
                            (None, Some(renumbered)) => Filled {
                                par: new_freevar_par(renumbered, Vec::new()),
                                has_hole: true,
                                ground: false,
                            },
                            (None, None) => unchanged(false),
                        }
                    }
                    _ => unchanged(false),
                }
            }
            Some(ExprInstance::EListBody(list)) => {
                let ground_marker = ground_marker_tag_par(self.label, true);
                let not_ground_marker = ground_marker_tag_par(self.label, false);
                match list.ps.get(1) {
                    Some(marker) if marker == &ground_marker => return unchanged(true),
                    Some(marker) if marker == &not_ground_marker => return unchanged(false),
                    _ => {}
                }
                let constructor = list
                    .ps
                    .first()
                    .and_then(tag_of)
                    .and_then(|tag| parse_reflected_tag(&tag).map(|(_, c)| c.to_string()));
                let marked = list.ps.get(1).is_some_and(is_wildcard);
                let first_child = if marked { 2 } else { 1 }.min(list.ps.len());
                let mut elements: Vec<Par> = list.ps[..first_child].to_vec();
                let mut has_hole = false;
                let mut ground = constructor.as_deref() != Some(BOUND_VAR_REFLECT_LABEL);
                for child in &list.ps[first_child..] {
                    let child = self.walk(child);
                    has_hole |= child.has_hole;
                    ground &= child.ground;
                    elements.push(child.par);
                }
                if has_hole {
                    let mut pattern = par.clone();
                    if let Some(ExprInstance::EListBody(list)) =
                        pattern.exprs[0].expr_instance.as_mut()
                    {
                        list.ps = elements;
                    }
                    return Filled {
                        par: pattern,
                        has_hole: true,
                        ground: false,
                    };
                }
                if marked {
                    elements[1] = ground_marker_tag_par(self.label, ground);
                }
                let locally_free = elements.iter().fold(Vec::new(), |free, element| {
                    union(free, element.locally_free.clone())
                });
                Filled {
                    par: new_elist_par(
                        elements,
                        locally_free.clone(),
                        false,
                        None,
                        locally_free,
                        false,
                    ),
                    has_hole: false,
                    ground,
                }
            }
            _ => unchanged(is_scalar(par)),
        }
    }
}

fn is_wildcard(par: &Par) -> bool {
    matches!(
        only_expr(par),
        Some(ExprInstance::EVarBody(var)) if matches!(
            var.v.as_ref().and_then(|v| v.var_instance.as_ref()),
            Some(VarInstance::Wildcard(_))
        )
    )
}

pub fn fill_written(
    label: &str,
    reflected: FltPatternReflection,
    written: &[WrittenScalar],
) -> Result<FltPatternReflection, String> {
    if written.is_empty() {
        return Ok(reflected);
    }
    let count = usize::try_from(reflected.free_count).map_err(|_| "a negative count")?;
    let mut values: Vec<Option<Par>> = vec![None; count];
    let mut levels: Vec<Option<i32>> = vec![None; count];
    let mut hole_bindings = Vec::new();
    let mut seen = Vec::new();
    for (name, level) in &reflected.hole_bindings {
        let at = usize::try_from(*level).ok().filter(|at| *at < count).ok_or_else(|| {
            format!("the hole {name} has the level {level} of {count}")
        })?;
        match written.iter().find(|scalar| &scalar.slot == name) {
            Some(scalar) => {
                if seen.contains(&name) {
                    return Err(format!("the slot {name} stands at two places"));
                }
                seen.push(name);
                values[at] = Some(written_value(&scalar.kind, &scalar.written)?);
            }
            None => {
                let renumbered = hole_bindings.len() as i32;
                levels[at] = Some(renumbered);
                hole_bindings.push((name.clone(), renumbered));
            }
        }
    }
    if let Some(missing) = written.iter().find(|scalar| !seen.contains(&&scalar.slot)) {
        return Err(format!("the slot {} is not in the term", missing.slot));
    }
    let renumber = |level: i32| {
        usize::try_from(level)
            .ok()
            .and_then(|at| levels.get(at).copied().flatten())
            .ok_or_else(|| format!("a guard names the level {level}, which is a slot"))
    };
    let linearity_guards = reflected
        .linearity_guards
        .iter()
        .map(|(first, repeat)| Ok((renumber(*first)?, renumber(*repeat)?)))
        .collect::<Result<Vec<_>, String>>()?;
    let fill = SlotFill {
        label,
        levels: &levels,
        values: &values,
    };
    Ok(FltPatternReflection {
        pattern: fill.walk(&reflected.pattern).par,
        free_count: hole_bindings.len() as i32,
        hole_bindings,
        linearity_guards,
    })
}

pub const ELEMENT_GROUND_METHOD: &str = "^elementGround";

pub const ELEMENT_SORT: &str = "F1r3langTerm";

pub fn element_checked(value: Par) -> Par {
    let locally_free = value.locally_free.clone();
    let mut checked = scalar_par(ExprInstance::EMethodBody(EMethod {
        method_name: ELEMENT_GROUND_METHOD.to_string(),
        target: Some(value),
        arguments: Vec::new(),
        locally_free: locally_free.clone(),
        connective_used: false,
    }));
    checked.locally_free = locally_free;
    checked
}
