//! The theory check (tranche T-3d): the second stage a program with typed
//! channels or foreign-language terms must pass, after the sort check.
//!
//! For every term the normalizer meets, this module charges for the term's
//! body, looks the term's theory up by its installed name, parses the body
//! with that theory's parser, and hands back the term's stored form: a value
//! for a term in use, a pattern with one free variable per hole for a term
//! pattern. For every typed channel it checks that the theory, and the type
//! within it if one is written, exist.
//!
//! The stage runs only inside [`within`], which the interpreter enters at
//! its compile step with the theories installed in its space
//! ([`InstalledTheories`]). Outside it the normalizer's two "not yet
//! checked" refusals stand as before.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use models::rhoapi::Par;
use rholang_parser::ast::{ForeignTerm, TheoryRef};
use rholang_parser::SourceSpan;

use crate::rust::interpreter::accounting::rev_stack::HotStoreCells;
use crate::rust::interpreter::errors::InterpreterError;
use crate::rust::interpreter::f1r3lang_ddl::{
    category, parse_term_template, reflect_receive_pattern, reflect_stored_value,
    template_ground_term, FltHole, FltPatternReflection, GroundTerm, InstalledTheory,
    ParserImageCache, ReflectionAllowance, RuntimeTemplateHole, RuntimeTemplatePiece,
};

/// Where installed theories are found. The name is the one a program writes:
/// the selector of a term, the first segment of a channel's theory path.
/// `Ok(None)`: no theory has that name. `Err`: one has, and it cannot be
/// read.
pub trait TheoryLookup {
    fn theory(&self, name: &str) -> Result<Option<Arc<InstalledTheory>>, String>;
}

/// The theories installed in a space (Session B's T-3c install): a name is
/// read from the space's store by `lookup_theory`, and the parser for its
/// stored value comes from the parser image cache.
///
/// The cache is one per process and keyed by the stored value's hash, so it
/// holds the same parser for the same value whichever runtime asks, in play
/// and in replay.
pub struct InstalledTheories(pub HotStoreCells);

fn parser_images() -> &'static ParserImageCache {
    static IMAGES: OnceLock<ParserImageCache> = OnceLock::new();
    IMAGES.get_or_init(ParserImageCache::new)
}

impl TheoryLookup for InstalledTheories {
    fn theory(&self, name: &str) -> Result<Option<Arc<InstalledTheory>>, String> {
        parser_images().image_by_name(&self.0, name)
    }
}

/// Charges for parsing one term body. Fails when the deploy cannot pay.
pub type ChargeForBody = Arc<dyn Fn(&str) -> Result<(), InterpreterError>>;

#[derive(Clone)]
pub struct TheoryContext {
    pub lookup: Arc<dyn TheoryLookup>,
    pub charge: ChargeForBody,
    /// The bound on converting one parsed term to its stored form, for each
    /// byte of the term's body.
    pub allowance_per_byte: ReflectionAllowance,
}

/// The most work, and the most bytes, converting one parsed term to its
/// stored form may take, for each byte of its body. A bound that makes the
/// conversion stop, not a charge: the charge is on the body's bytes, taken
/// before parsing. Session B measured 31 to 34 work and about 162 bytes for
/// each constructor. The multipliers are applied to the body's bytes plus
/// one.
pub const CONVERSION_ALLOWANCE_PER_BYTE: ReflectionAllowance = ReflectionAllowance {
    work: 34,
    bytes: 162,
};

thread_local! {
    static CONTEXT: RefCell<Option<TheoryContext>> = const { RefCell::new(None) };
}

/// Run `f` with the theory check active (or, with `None`, inactive).
pub fn within<R>(context: Option<TheoryContext>, f: impl FnOnce() -> R) -> R {
    let previous = CONTEXT.with(|cell| cell.replace(context));
    let result = f();
    CONTEXT.with(|cell| cell.replace(previous));
    result
}

pub fn is_active() -> bool {
    CONTEXT.with(|cell| cell.borrow().is_some())
}

fn current() -> TheoryContext {
    CONTEXT
        .with(|cell| cell.borrow().clone())
        .expect("the theory check is called only while it is active")
}

fn error(
    theory: &str,
    ty: &str,
    problem: impl Into<String>,
    source_span: SourceSpan,
) -> InterpreterError {
    InterpreterError::TheoryError {
        theory: theory.to_string(),
        ty: ty.to_string(),
        problem: problem.into(),
        source_span,
    }
}

fn installed(
    theory: &str,
    ty: &str,
    span: SourceSpan,
) -> Result<Arc<InstalledTheory>, InterpreterError> {
    current()
        .lookup
        .theory(theory)
        .map_err(|why| {
            error(
                theory,
                ty,
                format!("the installed theory {theory} cannot be read: {why}"),
                span,
            )
        })?
        .ok_or_else(|| {
            error(
                theory,
                ty,
                format!("no theory named {theory} is installed"),
                span,
            )
        })
}

/// `new s : path`: the theory exists and, if the path names a type, so does
/// the type.
pub fn declared_channel(theory: &TheoryRef<'_>) -> Result<(), InterpreterError> {
    let (name, ty) = match theory.path.split_once('.') {
        Some((name, ty)) => (name, Some(ty)),
        None => (theory.path, None),
    };
    let found = installed(name, ty.unwrap_or(""), theory.span)?;
    match ty {
        Some(ty) if category(&found, ty).is_none() => Err(error(
            name,
            ty,
            format!("theory {name} has no type named {ty}"),
            theory.span,
        )),
        _ => Ok(()),
    }
}

/// A parsed term: its theory, its ground form, and its holes by name in
/// order of first appearance.
struct Parsed {
    theory: Arc<InstalledTheory>,
    term: GroundTerm,
    holes: Vec<String>,
}

/// The body as template pieces: the text between holes, and each hole by
/// the index of its name among the distinct names.
fn pieces(
    term: &ForeignTerm<'_>,
    span: SourceSpan,
) -> Result<(Vec<RuntimeTemplatePiece>, Vec<String>), InterpreterError> {
    let mut pieces = Vec::new();
    let mut names: Vec<String> = Vec::new();
    let mut rest = term.body;
    for hole in &term.holes {
        let written = format!("${{{}}}", hole.name);
        let at = rest.find(&written).ok_or_else(|| {
            error(
                term.selector.name,
                term.ty.path,
                format!("hole `{written}` is not where the parser recorded it"),
                span,
            )
        })?;
        if at > 0 {
            pieces.push(RuntimeTemplatePiece::Text(rest[..at].to_string()));
        }
        let name = hole.name.trim();
        let id = match names.iter().position(|known| known == name) {
            Some(id) => id,
            None => {
                names.push(name.to_string());
                names.len() - 1
            }
        };
        pieces.push(RuntimeTemplatePiece::Hole(id as u32));
        rest = &rest[at + written.len()..];
    }
    if !rest.is_empty() {
        pieces.push(RuntimeTemplatePiece::Text(rest.to_string()));
    }
    Ok((pieces, names))
}

fn parsed(term: &ForeignTerm<'_>, span: SourceSpan) -> Result<Parsed, InterpreterError> {
    let name = term.selector.name;
    let ty = term.ty.path;
    // Charged before anything is looked up or parsed.
    (current().charge)(term.body)?;
    let theory = installed(name, ty, span)?;
    let of_type = category(&theory, ty).ok_or_else(|| {
        error(
            name,
            ty,
            format!("theory {name} has no type named {ty}"),
            span,
        )
    })?;
    let (pieces, holes) = pieces(term, span)?;
    let template_holes: Vec<RuntimeTemplateHole> = (0..holes.len() as u32)
        .map(|id| RuntimeTemplateHole { id, category: None })
        .collect();
    let parse = parse_term_template(&theory, of_type, &pieces, &template_holes).map_err(|why| {
        error(
            name,
            ty,
            format!("the term does not parse as a {name}:{ty}: {why}"),
            span,
        )
    })?;
    let hole_names: BTreeMap<u32, String> = holes
        .iter()
        .enumerate()
        .map(|(id, hole)| (id as u32, hole.clone()))
        .collect();
    // One byte more than the body: the smallest term, one constructor in one
    // byte, measures 39 work, over the 34 a single byte would allow.
    let per_byte = current().allowance_per_byte;
    let counted = term.body.len() + 1;
    let allowance = ReflectionAllowance {
        work: per_byte.work.saturating_mul(counted as _),
        bytes: per_byte.bytes.saturating_mul(counted as _),
    };
    let (ground, _used) = template_ground_term(&theory, &parse, &hole_names, allowance)
        .map_err(|why| {
            error(
                name,
                ty,
                format!(
                    "the term has no stored form: {why} (the conversion allowance is {} work and {} bytes)",
                    allowance.work, allowance.bytes
                ),
                span,
            )
        })?;
    Ok(Parsed {
        theory,
        term: ground,
        holes,
    })
}

/// The stored form of a term in use.
pub fn stored_value(term: &ForeignTerm<'_>, span: SourceSpan) -> Result<Par, InterpreterError> {
    let parsed = parsed(term, span)?;
    if !parsed.holes.is_empty() {
        return Err(error(
            term.selector.name,
            term.ty.path,
            "a term with holes outside a pattern is not yet supported: its stored form depends on the values the holes take at run time",
            span,
        ));
    }
    Ok(reflect_stored_value(&parsed.theory, &parsed.term))
}

/// The stored form of a term pattern: the pattern, and the variable each
/// free-variable level of it binds, in level order from zero.
pub fn receive_pattern(
    term: &ForeignTerm<'_>,
    span: SourceSpan,
) -> Result<(Par, Vec<String>), InterpreterError> {
    let parsed = parsed(term, span)?;
    let holes: Vec<FltHole> = parsed.holes.iter().map(FltHole::new).collect();
    let FltPatternReflection {
        pattern,
        free_count,
        hole_bindings,
        linearity_guards,
    } = reflect_receive_pattern(&parsed.theory, &parsed.term, &holes).map_err(|why| {
        error(
            term.selector.name,
            term.ty.path,
            format!("the term pattern has no stored form: {why}"),
            span,
        )
    })?;
    if !linearity_guards.is_empty() {
        return Err(error(
            term.selector.name,
            term.ty.path,
            "a hole that appears more than once in a term pattern is not yet supported",
            span,
        ));
    }
    let mut by_level: Vec<(i32, String)> = hole_bindings
        .into_iter()
        .map(|(name, level)| (level, name))
        .collect();
    by_level.sort();
    let in_order = by_level
        .iter()
        .enumerate()
        .all(|(index, (level, _))| *level == index as i32);
    if !in_order || by_level.len() as i32 != free_count {
        return Err(error(
            term.selector.name,
            term.ty.path,
            "the term pattern's free variables are not numbered from zero, one per hole",
            span,
        ));
    }
    Ok((
        pattern,
        by_level.into_iter().map(|(_, name)| name).collect(),
    ))
}
