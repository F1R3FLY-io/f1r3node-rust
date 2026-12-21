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

pub const SCALAR_LABEL: &str = "^scalar/";
pub const PROCESS_LABEL: &str = "^process";
pub const PROCESS_WRAPPER: &str = "^proc/1";

fn hex_leaf(label: String, bytes: &[u8]) -> Term {
    Term::Apply(label, vec![Term::Literal(Literal::String(hex::encode(bytes)))])
}

fn hex_of(arguments: &[Term]) -> Option<&str> {
    match arguments {
        [Term::Literal(Literal::String(text))]
            if text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')) =>
        {
            Some(text)
        }
        _ => None,
    }
}

pub fn scalar_term(par: &Par) -> Option<Term> {
    let instance = scalar(par)?;
    Some(match instance {
        ExprInstance::GBool(value) => Term::Literal(Literal::Boolean(*value)),
        ExprInstance::GInt(value) => Term::Literal(Literal::Integer(i128::from(*value))),
        ExprInstance::GString(text) => Term::Literal(Literal::String(text.clone())),
        other => hex_leaf(format!("{SCALAR_LABEL}{}", sort_of(other)?), &par.encode_to_vec()),
    })
}

fn scalar_of_hex(kind: &str, text: &str) -> Option<Par> {
    let bytes = hex::decode(text).ok()?;
    let par = Par::decode(bytes.as_slice()).ok()?;
    let instance = scalar(&par)?;
    let plain = matches!(
        instance,
        ExprInstance::GBool(_) | ExprInstance::GInt(_) | ExprInstance::GString(_)
    );
    (!plain && sort_of(instance) == Some(kind) && par.encode_to_vec() == bytes).then_some(par)
}

pub fn term_scalar(term: &Term) -> Option<Par> {
    let instance = match term {
        Term::Literal(Literal::Boolean(value)) => ExprInstance::GBool(*value),
        Term::Literal(Literal::Integer(value)) => ExprInstance::GInt(i64::try_from(*value).ok()?),
        Term::Literal(Literal::String(text)) => ExprInstance::GString(text.clone()),
        Term::Apply(label, arguments) => {
            return scalar_of_hex(label.strip_prefix(SCALAR_LABEL)?, hex_of(arguments)?)
        }
        _ => return None,
    };
    Some(scalar_par(instance))
}

#[derive(Default)]
pub struct Processes {
    kept: std::sync::Mutex<std::collections::BTreeMap<String, Par>>,
}

impl Processes {
    pub fn keep(&self, process: &Par) -> String {
        let hash = blake3::hash(&process.encode_to_vec()).to_hex().to_string();
        self.kept
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .entry(hash.clone())
            .or_insert_with(|| process.clone());
        hash
    }

    pub fn kept(&self, hash: &str) -> Option<Par> {
        self.kept
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(hash)
            .cloned()
    }

    pub fn len(&self) -> usize {
        self.kept
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

fn wrapped_process<'p>(label: &str, par: &'p Par) -> Option<&'p Par> {
    let ExprInstance::EListBody(list) = only_expr(par)? else {
        return None;
    };
    let [head, process] = list.ps.as_slice() else {
        return None;
    };
    if list.remainder.is_some() {
        return None;
    }
    let tag = tag_of(head)?;
    (parse_reflected_tag(&tag)? == (label, PROCESS_WRAPPER)).then_some(process)
}

pub fn process_wrapper(label: &str, process: Par) -> Par {
    node(label, PROCESS_WRAPPER, vec![process])
}

pub fn leaf_term(label: &str, par: &Par, processes: &Processes) -> Option<Term> {
    scalar_term(par).or_else(|| {
        let process = wrapped_process(label, par)?;
        Some(Term::Apply(
            PROCESS_LABEL.to_string(),
            vec![Term::Literal(Literal::String(processes.keep(process)))],
        ))
    })
}

fn term_leaf(label: &str, term: &Term, processes: Option<&Processes>) -> Option<Par> {
    match term {
        Term::Apply(constructor, arguments) if constructor == PROCESS_LABEL => {
            let process = processes?.kept(hex_of(arguments)?)?;
            Some(process_wrapper(label, process))
        }
        _ => term_scalar(term),
    }
}

pub fn is_ground_child(label: &str, child: &Par) -> bool {
    if is_scalar(child) || wrapped_process(label, child).is_some() {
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
    written_with(label, term, None)
}

pub fn written_with(label: &str, term: &Term, processes: Option<&Processes>) -> Option<Par> {
    stacker::maybe_grow(STACK_RED_ZONE, STACK_GROW_SIZE, || match term {
        Term::Apply(constructor, _) if constructor.starts_with('^') => {
            term_leaf(label, term, processes)
        }
        Term::Apply(constructor, arguments) => arguments
            .iter()
            .map(|argument| written_with(label, argument, processes))
            .collect::<Option<Vec<_>>>()
            .map(|children| node(label, constructor, children)),
        Term::Literal(_) => term_scalar(term),
        Term::Variable(_) | Term::Hole | Term::Other { .. } => None,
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

fn leaf_text(label: &str, par: &Par) -> Option<String> {
    match only_expr(par)? {
        ExprInstance::GString(text) => Some(text.clone()),
        _ => match only_expr(&leaf_scalar(label, par)?)? {
            ExprInstance::GString(text) => Some(text.clone()),
            _ => None,
        },
    }
}

fn leaf_integer(label: &str, par: &Par) -> Option<Par> {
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
    if theory != label {
        return None;
    }
    let mut work = 0;
    let mut cancelled = || false;
    let mut budget = ReflectedCodecBudget::new(&mut work, LEAF_WORK, LEAF_BYTES, &mut cancelled);
    match decode_dynamic_native_label(constructor, &mut budget).ok()?? {
        DynamicValue::Integer(value) => {
            Some(scalar_par(ExprInstance::GInt(i64::try_from(value).ok()?)))
        }
        _ => None,
    }
}

fn leaf_value(label: &str, par: &Par, processes: Option<&Processes>) -> Option<Par> {
    if let Some(value) = leaf_scalar(label, par).or_else(|| leaf_integer(label, par)) {
        return Some(value);
    }
    let ExprInstance::EListBody(list) = only_expr(par)? else {
        return None;
    };
    let [head, argument] = list.ps.as_slice() else {
        return None;
    };
    if list.remainder.is_some() {
        return None;
    }
    let tag = tag_of(head)?;
    let (theory, constructor) = parse_reflected_tag(&tag)?;
    if theory != label {
        return None;
    }
    if constructor == PROCESS_LABEL {
        let process = processes?.kept(&leaf_text(label, argument)?)?;
        return Some(process_wrapper(label, process));
    }
    scalar_of_hex(constructor.strip_prefix(SCALAR_LABEL)?, &leaf_text(label, argument)?)
}

fn with_value_leaves(label: &str, par: &Par, processes: Option<&Processes>) -> Option<Par> {
    stacker::maybe_grow(STACK_RED_ZONE, STACK_GROW_SIZE, || {
        let ExprInstance::EListBody(list) = only_expr(par)? else {
            return None;
        };
        let mut changed: Option<Vec<Par>> = None;
        for (index, element) in list.ps.iter().enumerate() {
            let replaced = leaf_value(label, element, processes)
                .or_else(|| with_value_leaves(label, element, processes));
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

pub fn value_leaves(label: &str, par: Par, processes: Option<&Processes>) -> Par {
    with_value_leaves(label, &par, processes).unwrap_or(par)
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

pub const ELEMENT_SORT: &str = "F1r3langTerm";

pub const BAG_LABEL: &str = "^dynamic-bag";

pub const REFUSED_BAG: &str =
    "a term may not hold a bag: Bag is not a ground type, because rholang has no bag value";

pub fn holds_a_bag(term: &mettail_rholang_codegen::GroundTerm) -> bool {
    stacker::maybe_grow(STACK_RED_ZONE, STACK_GROW_SIZE, || {
        term.constructor == BAG_LABEL || term.children.iter().any(holds_a_bag)
    })
}

pub fn element_checked(value: Par) -> Par {
    let locally_free = value.locally_free.clone();
    let mut checked = scalar_par(ExprInstance::EMethodBody(EMethod {
        method_name: super::element_ground::METHOD.to_string(),
        target: Some(value),
        arguments: Vec::new(),
        locally_free: locally_free.clone(),
        connective_used: false,
    }));
    checked.locally_free = locally_free;
    checked
}
