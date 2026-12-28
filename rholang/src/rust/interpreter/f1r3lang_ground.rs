use mettail_grammar_core::DynamicValue;
use mettail_oslf_image::{Literal, Term};
use mettail_rholang_codegen::{
    decode_dynamic_native_label, ground_marker_tag_par, is_marked_object_label,
    parse_reflected_tag, reflected_tag_string, FltPatternReflection, ReflectedCodecBudget,
    BOUND_VAR_REFLECT_LABEL,
};
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::var::VarInstance;
use models::rhoapi::{EList, EMethod, EPathMap, ETuple, Expr, KeyValuePair, Par};
use models::rust::par_map::ParMap;
use models::rust::par_map_type_mapper::ParMapTypeMapper;
use models::rust::par_set::ParSet;
use models::rust::par_set_type_mapper::ParSetTypeMapper;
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

pub fn is_ground_sort(sort: &str) -> bool { sort == PROCESS_SORT || SCALAR_SORTS.contains(&sort) }

pub fn is_scalar(par: &Par) -> bool { scalar(par).is_some() }

pub fn scalar_par(instance: ExprInstance) -> Par {
    Par::default().with_exprs(vec![Expr {
        expr_instance: Some(instance),
    }])
}

pub const SCALAR_LABEL: &str = "^scalar/";
pub const PROCESS_LABEL: &str = "^process";
pub const PROCESS_WRAPPER: &str = "^proc/1";

fn hex_leaf(label: String, bytes: &[u8]) -> Term {
    Term::Apply(label, vec![Term::Literal(Literal::String(hex::encode(
        bytes,
    )))])
}

fn hex_of(arguments: &[Term]) -> Option<&str> {
    match arguments {
        [Term::Literal(Literal::String(text))]
            if text
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')) =>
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
        other => hex_leaf(
            format!("{SCALAR_LABEL}{}", sort_of(other)?),
            &par.encode_to_vec(),
        ),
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

pub fn written_terms(
    written: &[WrittenScalar],
) -> Result<std::collections::BTreeMap<String, Term>, String> {
    written
        .iter()
        .map(|scalar| {
            let value = written_value(&scalar.kind, &scalar.written)?;
            let term = scalar_term(&value)
                .ok_or_else(|| format!("`{}` is not a {}", scalar.written, scalar.kind))?;
            Ok((scalar.slot.clone(), term))
        })
        .collect()
}

pub fn with_written(term: Term, written: &std::collections::BTreeMap<String, Term>) -> Term {
    stacker::maybe_grow(STACK_RED_ZONE, STACK_GROW_SIZE, || match term {
        Term::Variable(name) => match written.get(&name) {
            Some(value) => value.clone(),
            None => Term::Variable(name),
        },
        Term::Apply(label, arguments) => Term::Apply(
            label,
            arguments
                .into_iter()
                .map(|argument| with_written(argument, written))
                .collect(),
        ),
        other => other,
    })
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

    pub fn is_empty(&self) -> bool { self.len() == 0 }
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
        Some(Term::Apply(PROCESS_LABEL.to_string(), vec![Term::Literal(
            Literal::String(processes.keep(process)),
        )]))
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
    stacker::maybe_grow(STACK_RED_ZONE, STACK_GROW_SIZE, || match only_expr(child) {
        Some(ExprInstance::EListBody(list)) if list.ps.first().and_then(tag_of).is_some() => {
            list.ps.get(1) == Some(&ground_marker_tag_par(label, true))
        }
        Some(_) => rho_collection(child).is_some_and(|collection| {
            collection
                .elements()
                .all(|element| is_ground_element(label, element))
        }),
        None => false,
    })
}

fn is_ground_element(label: &str, element: &Par) -> bool {
    if is_ground_child(label, element) {
        return true;
    }
    let other = match only_expr(element) {
        Some(ExprInstance::EListBody(_) | ExprInstance::EVarBody(_)) => false,
        Some(_) => rho_collection(element).is_none(),
        None => true,
    };
    other && !element.connective_used && element.locally_free.is_empty()
}

pub const LIST_LABEL: &str = "^dynamic-list";
pub const SET_LABEL: &str = "^dynamic-set";
pub const MAP_LABEL: &str = "^dynamic-map";
pub const MAP_ENTRY_LABEL: &str = "^kv";
pub const PATH_MAP_LABEL: &str = "^dynamic-pathmap";
pub use mettail_grammar_core::{
    LIST_CONSTRUCTOR, MAP_CONSTRUCTOR, PATH_MAP_CONSTRUCTOR, SET_CONSTRUCTOR, TUPLE_CONSTRUCTOR,
};
pub const CAST_PREFIX: &str = "F1r3lang";

pub fn cast_constructor(sort: &str) -> String { format!("{CAST_PREFIX}{sort}") }

pub fn cast_sort(constructor: &str) -> Option<&'static str> {
    let sort = constructor.strip_prefix(CAST_PREFIX)?;
    SCALAR_SORTS.iter().copied().find(|name| *name == sort)
}

pub enum RhoCollection<'p> {
    List(&'p [Par]),
    Tuple(&'p [Par]),
    Set(&'p [Par]),
    Map(&'p [KeyValuePair]),
    PathMap(&'p [Par]),
}

impl<'p> RhoCollection<'p> {
    pub fn elements(&self) -> Box<dyn Iterator<Item = &'p Par> + 'p> {
        match self {
            RhoCollection::List(ps)
            | RhoCollection::Tuple(ps)
            | RhoCollection::Set(ps)
            | RhoCollection::PathMap(ps) => Box::new(ps.iter()),
            RhoCollection::Map(kvs) => Box::new(
                kvs.iter()
                    .flat_map(|entry| entry.key.iter().chain(entry.value.iter())),
            ),
        }
    }
}

pub fn rho_collection(par: &Par) -> Option<RhoCollection<'_>> {
    match only_expr(par)? {
        ExprInstance::EListBody(list)
            if list.remainder.is_none() && list.ps.first().and_then(tag_of).is_none() =>
        {
            Some(RhoCollection::List(&list.ps))
        }
        ExprInstance::ETupleBody(tuple) => Some(RhoCollection::Tuple(&tuple.ps)),
        ExprInstance::ESetBody(set) if set.remainder.is_none() => Some(RhoCollection::Set(&set.ps)),
        ExprInstance::EMapBody(map)
            if map.remainder.is_none()
                && map
                    .kvs
                    .iter()
                    .all(|entry| entry.key.is_some() && entry.value.is_some()) =>
        {
            Some(RhoCollection::Map(&map.kvs))
        }
        ExprInstance::EPathmapBody(path_map) if path_map.remainder.is_none() => {
            Some(RhoCollection::PathMap(&path_map.ps))
        }
        _ => None,
    }
}

fn is_zipper(par: &Par) -> bool { matches!(only_expr(par), Some(ExprInstance::EZipperBody(_))) }

fn element_term(
    label: &str,
    par: &Par,
    processes: &Processes,
    stored: &dyn Fn(&Par) -> Option<Term>,
) -> Option<Term> {
    if let Some(instance) = scalar(par) {
        return Some(Term::Apply(cast_constructor(sort_of(instance)?), vec![
            scalar_term(par)?,
        ]));
    }
    if let Some(read) = collection_term(label, par, processes, stored) {
        return read;
    }
    let is_node = matches!(
        only_expr(par),
        Some(ExprInstance::EListBody(list)) if list.ps.first().and_then(tag_of).is_some()
    );
    if is_node {
        return stored(par);
    }
    if is_zipper(par) || par.connective_used || !par.locally_free.is_empty() {
        return None;
    }
    Some(Term::Apply(PROCESS_LABEL.to_string(), vec![Term::Literal(
        Literal::String(processes.keep(par)),
    )]))
}

pub fn collection_term(
    label: &str,
    par: &Par,
    processes: &Processes,
    stored: &dyn Fn(&Par) -> Option<Term>,
) -> Option<Option<Term>> {
    let collection = rho_collection(par)?;
    Some(stacker::maybe_grow(STACK_RED_ZONE, STACK_GROW_SIZE, || {
        let read = |ps: &[Par]| {
            ps.iter()
                .map(|element| element_term(label, element, processes, stored))
                .collect::<Option<Vec<_>>>()
        };
        let listed = |elements: Vec<Term>| Term::Apply(LIST_LABEL.to_string(), elements);
        Some(match collection {
            RhoCollection::List(ps) => listed(read(ps)?),
            RhoCollection::Set(ps) => Term::Apply(SET_LABEL.to_string(), read(ps)?),
            RhoCollection::Tuple(ps) => {
                let mut elements = read(ps)?.into_iter();
                let first = elements.next()?;
                Term::Apply(TUPLE_CONSTRUCTOR.to_string(), vec![
                    first,
                    listed(elements.collect()),
                ])
            }
            RhoCollection::PathMap(ps) => {
                Term::Apply(PATH_MAP_CONSTRUCTOR.to_string(), vec![listed(read(ps)?)])
            }
            RhoCollection::Map(entries) => Term::Apply(
                MAP_LABEL.to_string(),
                entries
                    .iter()
                    .map(|entry| {
                        Some(Term::Apply(MAP_ENTRY_LABEL.to_string(), vec![
                            element_term(label, entry.key.as_ref()?, processes, stored)?,
                            element_term(label, entry.value.as_ref()?, processes, stored)?,
                        ]))
                    })
                    .collect::<Option<Vec<_>>>()?,
            ),
        })
    }))
}

fn bare_element(label: &str, element: Par) -> Par {
    match wrapped_process(label, &element) {
        Some(process) => process.clone(),
        None => element,
    }
}

fn collection_par(original: &Par, instance: ExprInstance, elements: &[&Par]) -> Par {
    let locally_free = elements.iter().fold(Vec::new(), |free, element| {
        union(free, element.locally_free.clone())
    });
    let mut par = original.clone();
    par.exprs = vec![Expr {
        expr_instance: Some(instance),
    }];
    par.locally_free = locally_free;
    par.connective_used = elements.iter().any(|element| element.connective_used);
    par
}

fn list_par(original: &Par, ps: Vec<Par>) -> Par {
    let refs: Vec<&Par> = ps.iter().collect();
    let locally_free = refs.iter().fold(Vec::new(), |free, element| {
        union(free, element.locally_free.clone())
    });
    let connective_used = refs.iter().any(|element| element.connective_used);
    let list = EList {
        ps: ps.clone(),
        locally_free,
        connective_used,
        remainder: None,
    };
    collection_par(original, ExprInstance::EListBody(list), &refs)
}

fn tuple_par(original: &Par, ps: Vec<Par>) -> Par {
    let refs: Vec<&Par> = ps.iter().collect();
    let locally_free = refs.iter().fold(Vec::new(), |free, element| {
        union(free, element.locally_free.clone())
    });
    let connective_used = refs.iter().any(|element| element.connective_used);
    let tuple = ETuple {
        ps: ps.clone(),
        locally_free,
        connective_used,
    };
    collection_par(original, ExprInstance::ETupleBody(tuple), &refs)
}

fn set_par(original: &Par, ps: Vec<Par>, remainder: Option<models::rhoapi::Var>) -> Par {
    let set = ParSetTypeMapper::par_set_to_eset(ParSet::create_from_vec_and_remainder(
        ps.clone(),
        remainder,
    ));
    let refs: Vec<&Par> = ps.iter().collect();
    collection_par(original, ExprInstance::ESetBody(set), &refs)
}

fn map_par(
    original: &Par,
    entries: Vec<(Par, Par)>,
    remainder: Option<models::rhoapi::Var>,
) -> Par {
    let mut first: Vec<(Par, Par)> = Vec::with_capacity(entries.len());
    for (key, value) in entries {
        if !first.iter().any(|(kept, _)| kept == &key) {
            first.push((key, value));
        }
    }
    let mut map = ParMap::create_from_vec(first.clone());
    map.remainder = remainder;
    let map = ParMapTypeMapper::par_map_to_emap(map);
    let refs: Vec<&Par> = first.iter().flat_map(|(key, value)| [key, value]).collect();
    collection_par(original, ExprInstance::EMapBody(map), &refs)
}

fn path_map_par(original: &Par, ps: Vec<Par>) -> Par {
    let refs: Vec<&Par> = ps.iter().collect();
    let locally_free = refs.iter().fold(Vec::new(), |free, element| {
        union(free, element.locally_free.clone())
    });
    let connective_used = refs.iter().any(|element| element.connective_used);
    let path_map = EPathMap {
        ps: ps.clone(),
        locally_free,
        connective_used,
        remainder: None,
    };
    collection_par(original, ExprInstance::EPathmapBody(path_map), &refs)
}

fn list_elements(par: &Par) -> Option<&[Par]> {
    match rho_collection(par)? {
        RhoCollection::List(ps) => Some(ps),
        _ => None,
    }
}

fn final_node(label: &str, par: &Par, list: &EList, constructor: &str) -> Option<Par> {
    let marked = is_marked_object_label(constructor);
    let first_child = if marked { 2 } else { 1 }.min(list.ps.len());
    let mut changed = false;
    let children: Vec<Par> = list.ps[first_child..]
        .iter()
        .map(|child| match final_form(label, child) {
            Some(rewritten) => {
                changed = true;
                rewritten
            }
            None => child.clone(),
        })
        .collect();
    let elements = match constructor {
        LIST_LABEL | SET_LABEL | PATH_MAP_LABEL | MAP_ENTRY_LABEL => children.len(),
        TUPLE_CONSTRUCTOR => 1,
        _ => 0,
    };
    let children: Vec<Par> = children
        .into_iter()
        .enumerate()
        .map(|(index, child)| {
            if index < elements && wrapped_process(label, &child).is_some() {
                changed = true;
                bare_element(label, child)
            } else {
                child
            }
        })
        .collect();
    match constructor {
        LIST_LABEL => return Some(list_par(par, children)),
        SET_LABEL => return Some(set_par(par, children, None)),
        PATH_MAP_LABEL => return Some(path_map_par(par, children)),
        MAP_LABEL => {
            let entries = children
                .iter()
                .map(|entry| match only_expr(entry)? {
                    ExprInstance::EListBody(entry) => match entry.ps.as_slice() {
                        [head, key, value]
                            if tag_of(head).as_deref().and_then(parse_reflected_tag)
                                == Some((label, MAP_ENTRY_LABEL)) =>
                        {
                            Some((key.clone(), value.clone()))
                        }
                        _ => None,
                    },
                    _ => None,
                })
                .collect::<Option<Vec<_>>>();
            if let Some(entries) = entries {
                return Some(map_par(par, entries, None));
            }
        }
        TUPLE_CONSTRUCTOR => {
            if let [first, rest] = children.as_slice() {
                if let Some(rest) = list_elements(rest) {
                    let mut elements = Vec::with_capacity(rest.len() + 1);
                    elements.push(first.clone());
                    elements.extend(rest.iter().cloned());
                    return Some(tuple_par(par, elements));
                }
            }
        }
        PATH_MAP_CONSTRUCTOR => {
            if let [only] = children.as_slice() {
                if let Some(elements) = list_elements(only) {
                    return Some(path_map_par(par, elements.to_vec()));
                }
            }
        }
        LIST_CONSTRUCTOR => {
            if let [only] = children.as_slice() {
                if list_elements(only).is_some() {
                    return Some(only.clone());
                }
            }
        }
        SET_CONSTRUCTOR => {
            if let [only] = children.as_slice() {
                match rho_collection(only) {
                    Some(RhoCollection::Set(_)) => return Some(only.clone()),
                    Some(RhoCollection::List(elements)) => {
                        return Some(set_par(par, elements.to_vec(), None))
                    }
                    _ => {}
                }
            }
        }
        MAP_CONSTRUCTOR => {
            if let [only] = children.as_slice() {
                if matches!(rho_collection(only), Some(RhoCollection::Map(_))) {
                    return Some(only.clone());
                }
            }
        }
        _ => {
            if let (Some(sort), [value]) = (cast_sort(constructor), children.as_slice()) {
                if scalar(value).and_then(sort_of) == Some(sort) {
                    return Some(value.clone());
                }
            }
        }
    }
    let ground = ground_marker_tag_par(label, true);
    let upgraded = marked
        && list.ps.get(1) == Some(&ground_marker_tag_par(label, false))
        && constructor != BOUND_VAR_REFLECT_LABEL
        && children.iter().all(|child| is_ground_child(label, child));
    if !changed && !upgraded {
        return None;
    }
    let mut elements: Vec<Par> = list.ps[..first_child].to_vec();
    if upgraded {
        elements[1] = ground;
    }
    elements.extend(children);
    let mut rewritten = par.clone();
    if let Some(ExprInstance::EListBody(list)) = rewritten.exprs[0].expr_instance.as_mut() {
        list.ps = elements;
    }
    Some(rewritten)
}

fn final_elements(label: &str, ps: &[Par]) -> Option<Vec<Par>> {
    let mut changed: Option<Vec<Par>> = None;
    for (index, element) in ps.iter().enumerate() {
        if let Some(rewritten) = final_form(label, element) {
            changed.get_or_insert_with(|| ps.to_vec())[index] = rewritten;
        }
    }
    changed
}

fn final_form(label: &str, par: &Par) -> Option<Par> {
    stacker::maybe_grow(STACK_RED_ZONE, STACK_GROW_SIZE, || match only_expr(par)? {
        ExprInstance::EListBody(list) => {
            let tagged = list.ps.first().and_then(tag_of).and_then(|tag| {
                parse_reflected_tag(&tag).map(|(theory, c)| (theory == label, c.to_string()))
            });
            match tagged {
                Some((true, constructor)) => final_node(label, par, list, &constructor),
                Some((false, _)) => None,
                None if list.remainder.is_some() => None,
                None => final_elements(label, &list.ps).map(|ps| list_par(par, ps)),
            }
        }
        ExprInstance::ETupleBody(tuple) => {
            final_elements(label, &tuple.ps).map(|ps| tuple_par(par, ps))
        }
        ExprInstance::EPathmapBody(path_map) if path_map.remainder.is_none() => {
            final_elements(label, &path_map.ps).map(|ps| path_map_par(par, ps))
        }
        ExprInstance::ESetBody(set) => {
            let ps = final_elements(label, &set.ps).unwrap_or_else(|| set.ps.clone());
            let canonical = set_par(par, ps, set.remainder.clone());
            (&canonical != par).then_some(canonical)
        }
        ExprInstance::EMapBody(map) => {
            let entries = map
                .kvs
                .iter()
                .map(|entry| {
                    let key = entry.key.as_ref()?;
                    let value = entry.value.as_ref()?;
                    Some((
                        final_form(label, key).unwrap_or_else(|| key.clone()),
                        final_form(label, value).unwrap_or_else(|| value.clone()),
                    ))
                })
                .collect::<Option<Vec<_>>>()?;
            let canonical = map_par(par, entries, map.remainder.clone());
            (&canonical != par).then_some(canonical)
        }
        _ => None,
    })
}

pub fn collections_final(label: &str, par: Par) -> Par { final_form(label, &par).unwrap_or(par) }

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
    new_elist_par(
        elements,
        locally_free.clone(),
        false,
        None,
        locally_free,
        false,
    )
}

pub fn written(label: &str, term: &Term) -> Option<Par> { written_with(label, term, None) }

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

fn checker_literal(label: &str, par: &Par) -> Option<Par> {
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
        DynamicValue::Integer(value) => ExprInstance::GInt(i64::try_from(*value).ok()?),
        _ => return None,
    };
    Some(scalar_par(instance))
}

fn leaf_text(label: &str, par: &Par) -> Option<String> {
    match only_expr(par)? {
        ExprInstance::GString(text) => Some(text.clone()),
        _ => match only_expr(&checker_literal(label, par)?)? {
            ExprInstance::GString(text) => Some(text.clone()),
            _ => None,
        },
    }
}

fn leaf_value(label: &str, par: &Par, processes: Option<&Processes>) -> Option<Par> {
    if let Some(value) = checker_literal(label, par) {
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
    scalar_of_hex(
        constructor.strip_prefix(SCALAR_LABEL)?,
        &leaf_text(label, argument)?,
    )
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
    Some(FormulaKind {
        sort: sort_of(instance)?,
        scale,
    })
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
            Some(ExprInstance::ESetBody(set)) => {
                let (elements, has_hole, ground) = self.walk_all(set.ps.iter());
                self.collection(
                    set_par(par, elements, set.remainder.clone()),
                    has_hole,
                    ground,
                )
            }
            Some(ExprInstance::ETupleBody(tuple)) => {
                let (elements, has_hole, ground) = self.walk_all(tuple.ps.iter());
                self.collection(tuple_par(par, elements), has_hole, ground)
            }
            Some(ExprInstance::EPathmapBody(path_map)) if path_map.remainder.is_none() => {
                let (elements, has_hole, ground) = self.walk_all(path_map.ps.iter());
                self.collection(path_map_par(par, elements), has_hole, ground)
            }
            Some(ExprInstance::EMapBody(map))
                if map
                    .kvs
                    .iter()
                    .all(|entry| entry.key.is_some() && entry.value.is_some()) =>
            {
                let (elements, has_hole, ground) = self.walk_all(
                    map.kvs
                        .iter()
                        .flat_map(|entry| entry.key.iter().chain(entry.value.iter())),
                );
                let mut elements = elements.into_iter();
                let mut entries = Vec::with_capacity(map.kvs.len());
                while let (Some(key), Some(value)) = (elements.next(), elements.next()) {
                    entries.push((key, value));
                }
                self.collection(
                    map_par(par, entries, map.remainder.clone()),
                    has_hole,
                    ground,
                )
            }
            _ => unchanged(is_scalar(par)),
        }
    }

    fn walk_all<'p>(&self, elements: impl Iterator<Item = &'p Par>) -> (Vec<Par>, bool, bool) {
        let mut walked = Vec::new();
        let mut has_hole = false;
        let mut ground = true;
        for element in elements {
            let element = self.walk(element);
            has_hole |= element.has_hole;
            ground &= element.ground;
            walked.push(element.par);
        }
        (walked, has_hole, ground)
    }

    fn collection(&self, par: Par, has_hole: bool, ground: bool) -> Filled {
        Filled {
            par,
            has_hole,
            ground: ground && !has_hole,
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
        let at = usize::try_from(*level)
            .ok()
            .filter(|at| *at < count)
            .ok_or_else(|| format!("the hole {name} has the level {level} of {count}"))?;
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
