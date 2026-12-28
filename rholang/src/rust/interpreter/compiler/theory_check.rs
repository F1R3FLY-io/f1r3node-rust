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
use std::sync::{Arc, Mutex, OnceLock};

use models::rhoapi::Par;
use rholang_parser::ast::{AnnProc, ForeignTerm, TheoryRef};
use rholang_parser::SourceSpan;

use super::sort_check::hole_parts;
use crate::rust::interpreter::accounting::rev_stack::HotStoreCells;
use crate::rust::interpreter::errors::InterpreterError;
use crate::rust::interpreter::f1r3lang_ddl::{
    category, ground_marker, reflect_receive_pattern_with, reflect_stored_value, FltHole,
    FltPatternReflection, GroundTerm, InstalledTheory, ParserImageCache, ReflectionAllowance,
    RuleTable, RuntimeTemplateHole, RuntimeTemplatePiece, PARSE_LIMIT,
};
use crate::rust::interpreter::f1r3lang_holes::{hole_choice, read_template, SortOrder};
use crate::rust::interpreter::f1r3lang_oslf::{LogicImages, TheoryLogic};
use crate::rust::interpreter::f1r3lang_theory_store::lookup_theory;

/// Where installed theories are found. The name is the one a program writes:
/// the selector of a term, the first segment of a channel's theory path.
/// `Ok(None)`: no theory has that name. `Err`: one has, and it cannot be
/// read.
pub trait TheoryLookup {
    fn theory(&self, name: &str) -> Result<Option<Arc<InstalledTheory>>, String>;

    fn sort_order(&self, name: &str) -> Result<Option<Arc<SortOrder>>, String>;

    fn where_parts(&self, _name: &str) -> Result<Option<WhereParts>, String> {
        Err("this lookup serves no where-conditions".to_string())
    }
}

#[derive(Clone)]
pub struct WhereParts {
    pub hash: [u8; 32],
    pub parser: Arc<InstalledTheory>,
    pub logic: Arc<TheoryLogic>,
}

fn logic_images() -> &'static LogicImages {
    static IMAGES: OnceLock<LogicImages> = OnceLock::new();
    IMAGES.get_or_init(LogicImages::new)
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

    fn sort_order(&self, name: &str) -> Result<Option<Arc<SortOrder>>, String> {
        let Some(theory) = lookup_theory(&self.0, name).map_err(|error| format!("{error:?}"))?
        else {
            return Ok(None);
        };
        static ORDERS: OnceLock<Mutex<BTreeMap<[u8; 32], Arc<SortOrder>>>> = OnceLock::new();
        let mut orders = ORDERS
            .get_or_init(Default::default)
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(order) = orders.get(&theory.hash) {
            return Ok(Some(order.clone()));
        }
        let order = Arc::new(SortOrder::of_theory(&theory)?);
        orders.insert(theory.hash, order.clone());
        Ok(Some(order))
    }

    fn where_parts(&self, name: &str) -> Result<Option<WhereParts>, String> {
        let Some(theory) = lookup_theory(&self.0, name).map_err(|error| format!("{error:?}"))?
        else {
            return Ok(None);
        };
        Ok(Some(WhereParts {
            hash: theory.hash,
            parser: parser_images().image(&theory)?,
            logic: logic_images().logic(&theory)?,
        }))
    }
}

struct OncePerDeploy {
    inner: Arc<dyn TheoryLookup>,
    theories: RefCell<BTreeMap<String, Result<Option<Arc<InstalledTheory>>, String>>>,
    orders: RefCell<BTreeMap<String, Result<Option<Arc<SortOrder>>, String>>>,
    parts: RefCell<BTreeMap<String, Result<Option<WhereParts>, String>>>,
}

impl OncePerDeploy {
    fn over(inner: Arc<dyn TheoryLookup>) -> Arc<OncePerDeploy> {
        #[allow(clippy::arc_with_non_send_sync)]
        Arc::new(OncePerDeploy {
            inner,
            theories: RefCell::default(),
            orders: RefCell::default(),
            parts: RefCell::default(),
        })
    }

    fn once<T: Clone>(
        kept: &RefCell<BTreeMap<String, Result<Option<T>, String>>>,
        name: &str,
        read: impl FnOnce() -> Result<Option<T>, String>,
    ) -> Result<Option<T>, String> {
        if let Some(found) = kept.borrow().get(name) {
            return found.clone();
        }
        let found = read();
        kept.borrow_mut().insert(name.to_string(), found.clone());
        found
    }
}

impl TheoryLookup for OncePerDeploy {
    fn theory(&self, name: &str) -> Result<Option<Arc<InstalledTheory>>, String> {
        Self::once(&self.theories, name, || self.inner.theory(name))
    }

    fn sort_order(&self, name: &str) -> Result<Option<Arc<SortOrder>>, String> {
        Self::once(&self.orders, name, || self.inner.sort_order(name))
    }

    fn where_parts(&self, name: &str) -> Result<Option<WhereParts>, String> {
        Self::once(&self.parts, name, || self.inner.where_parts(name))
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

pub const CONVERSION_ALLOWANCE_BASE: ReflectionAllowance = ReflectionAllowance {
    work: 1_024,
    bytes: 4_096,
};

pub const CONVERSION_ALLOWANCE_PER_RULE: ReflectionAllowance =
    ReflectionAllowance { work: 4, bytes: 10 };

pub const CONVERSION_ALLOWANCE_PER_LABEL_BYTE: ReflectionAllowance =
    ReflectionAllowance { work: 2, bytes: 2 };

pub fn conversion_base(table: RuleTable) -> ReflectionAllowance {
    let (rules, labels) = (table.rules, table.label_bytes);
    ReflectionAllowance {
        work: CONVERSION_ALLOWANCE_BASE
            .work
            .saturating_add(
                CONVERSION_ALLOWANCE_PER_RULE
                    .work
                    .saturating_mul(rules as _),
            )
            .saturating_add(
                CONVERSION_ALLOWANCE_PER_LABEL_BYTE
                    .work
                    .saturating_mul(labels as _),
            ),
        bytes: CONVERSION_ALLOWANCE_BASE
            .bytes
            .saturating_add(
                CONVERSION_ALLOWANCE_PER_RULE
                    .bytes
                    .saturating_mul(rules as _),
            )
            .saturating_add(
                CONVERSION_ALLOWANCE_PER_LABEL_BYTE
                    .bytes
                    .saturating_mul(labels as _),
            ),
    }
}

thread_local! {
    static CONTEXT: RefCell<Option<TheoryContext>> = const { RefCell::new(None) };
    static MEMO: RefCell<Option<Arc<OncePerDeploy>>> = const { RefCell::new(None) };
    static SOURCE: RefCell<Option<Arc<str>>> = const { RefCell::new(None) };
    static TERM_VARIABLES: RefCell<Option<Vec<TermVariable>>> = const { RefCell::new(None) };
    static ENCLOSING: RefCell<Vec<Earlier>> = const { RefCell::new(Vec::new()) };
}

#[derive(Clone, Debug, PartialEq)]
pub struct Earlier {
    pub variable: TermVariable,
    pub bound_at: SourceSpan,
}

pub fn within_a_receive<R>(variables: Vec<Earlier>, f: impl FnOnce() -> R) -> R {
    struct Restore(usize);
    impl Drop for Restore {
        fn drop(&mut self) { ENCLOSING.with(|cell| cell.borrow_mut().truncate(self.0)); }
    }
    let _restore = Restore(ENCLOSING.with(|cell| {
        let mut enclosing = cell.borrow_mut();
        let mark = enclosing.len();
        enclosing.extend(variables);
        mark
    }));
    f()
}

pub fn enclosing() -> Vec<Earlier> {
    ENCLOSING.with(|cell| cell.borrow().iter().rev().cloned().collect())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TermVariable {
    pub name: String,
    pub theory: String,
    pub sort: Option<String>,
}

pub fn with_source<R>(source: &str, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<Option<Arc<str>>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            if let Some(previous) = self.0.take() {
                SOURCE.with(|cell| cell.replace(previous));
            }
        }
    }
    let _restore = Restore(Some(
        SOURCE.with(|cell| cell.replace(Some(Arc::from(source)))),
    ));
    f()
}

pub(super) fn source() -> Option<Arc<str>> { SOURCE.with(|cell| cell.borrow().clone()) }

pub fn collecting_term_variables<R>(f: impl FnOnce() -> R) -> (R, Vec<TermVariable>) {
    struct Restore(Option<Option<Vec<TermVariable>>>);
    impl Restore {
        fn back(&mut self) -> Option<Vec<TermVariable>> {
            self.0
                .take()
                .and_then(|outer| TERM_VARIABLES.with(|cell| cell.replace(outer)))
        }
    }
    impl Drop for Restore {
        fn drop(&mut self) { self.back(); }
    }
    let mut restore = Restore(Some(
        TERM_VARIABLES.with(|cell| cell.replace(Some(Vec::new()))),
    ));
    let result = f();
    let variables = restore.back().unwrap_or_default();
    (result, variables)
}

fn term_variable(variable: TermVariable) {
    TERM_VARIABLES.with(|cell| {
        if let Some(variables) = cell.borrow_mut().as_mut() {
            variables.push(variable);
        }
    })
}

/// Run `f` with the theory check active (or, with `None`, inactive).
pub fn within<R>(context: Option<TheoryContext>, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<(Option<TheoryContext>, Option<Arc<OncePerDeploy>>)>);
    impl Drop for Restore {
        fn drop(&mut self) {
            if let Some((context, memo)) = self.0.take() {
                CONTEXT.with(|cell| cell.replace(context));
                MEMO.with(|cell| cell.replace(memo));
            }
        }
    }
    let memo = context
        .as_ref()
        .map(|context| OncePerDeploy::over(context.lookup.clone()));
    let context = context.map(|context| TheoryContext {
        lookup: match &memo {
            Some(memo) => memo.clone(),
            None => context.lookup,
        },
        ..context
    });
    let readings = context.as_ref().map(|_| Arc::default());
    let _restore = Restore(Some((
        CONTEXT.with(|cell| cell.replace(context)),
        MEMO.with(|cell| cell.replace(memo)),
    )));
    crate::rust::interpreter::f1r3lang_oslf::with_template_readings(readings, f)
}

pub fn is_active() -> bool { CONTEXT.with(|cell| cell.borrow().is_some()) || in_skeleton() }

// ---- the skeleton (G-1) ----

thread_local! {
    static SKELETON: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Compile with `f` to a program's skeleton: typed channels are accepted
/// without a theory, and every term is replaced by a placeholder, with no
/// theory looked up, no body parsed and nothing charged. A term pattern
/// binds one variable for each appearance of a hole, as the real pattern
/// does, so every other variable of the program keeps its place.
///
/// The skeleton is for reading what does not depend on any term: which
/// wallets a program names, whether it is sealed, whether it holds a bare
/// stack. It is never run.
pub fn as_skeleton<R>(f: impl FnOnce() -> R) -> R {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) { SKELETON.with(|cell| cell.set(self.0)); }
    }
    let _restore = Restore(SKELETON.with(|cell| cell.replace(true)));
    f()
}

pub(super) fn in_skeleton() -> bool { SKELETON.with(|cell| cell.get()) }

/// What stands where a term stood in a skeleton: an unforgeable name, which
/// no source text compiles to, so a placeholder is never equal to anything a
/// program wrote.
pub fn placeholder() -> Par {
    use models::rhoapi::g_unforgeable::UnfInstance;
    use models::rhoapi::{GPrivate, GUnforgeable};
    Par::default().with_unforgeables(vec![GUnforgeable {
        unf_instance: Some(UnfInstance::GPrivateBody(GPrivate {
            id: b"f1r3lang.skeleton.term".to_vec(),
        })),
    }])
}

/// The variables a term pattern binds, one for each appearance of a hole in
/// the order written: the first appearance of a hole by its name, a later
/// one by a name no program can write.
fn skeleton_variables(term: &ForeignTerm<'_>) -> Vec<PatternVariable> {
    let mut seen: Vec<&str> = Vec::new();
    term.holes
        .iter()
        .enumerate()
        .map(|(index, hole)| {
            let name = hole_parts(hole.name).0;
            if seen.contains(&name) {
                PatternVariable {
                    name: format!("{name}#{index}"),
                    must_equal: None,
                }
            } else {
                seen.push(name);
                term_variable(TermVariable {
                    name: name.to_string(),
                    theory: term.selector.name.to_string(),
                    sort: None,
                });
                PatternVariable {
                    name: name.to_string(),
                    must_equal: None,
                }
            }
        })
        .collect()
}

pub(super) fn current() -> TheoryContext {
    CONTEXT
        .with(|cell| cell.borrow().clone())
        .expect("the theory check is called only while it is active")
}

pub(super) fn error(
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
    if in_skeleton() {
        return Ok(());
    }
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
    sorts: BTreeMap<String, String>,
    written: Vec<crate::rust::interpreter::f1r3lang_ground::WrittenScalar>,
}

/// The body as template pieces: the text between holes, and each hole by
/// the index of its name among the distinct names.
fn pieces(
    term: &ForeignTerm<'_>,
    span: SourceSpan,
) -> Result<(Vec<RuntimeTemplatePiece>, Vec<String>, Vec<Option<String>>), InterpreterError> {
    let mut pieces = Vec::new();
    let mut names: Vec<String> = Vec::new();
    let mut written_sorts: Vec<Option<String>> = Vec::new();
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
        let (name, sort) = hole_parts(hole.name);
        let id = match names.iter().position(|known| known == name) {
            Some(id) => id,
            None => {
                names.push(name.to_string());
                written_sorts.push(None);
                names.len() - 1
            }
        };
        if let Some(sort) = sort {
            match &written_sorts[id] {
                Some(earlier) if earlier != sort => {
                    return Err(error(
                        term.selector.name,
                        term.ty.path,
                        format!("hole `{name}` is written at the sorts {earlier} and {sort}"),
                        span,
                    ))
                }
                _ => written_sorts[id] = Some(sort.to_string()),
            }
        }
        pieces.push(RuntimeTemplatePiece::Hole(id as u32));
        rest = &rest[at + written.len()..];
    }
    if !rest.is_empty() {
        pieces.push(RuntimeTemplatePiece::Text(rest.to_string()));
    }
    Ok((pieces, names, written_sorts))
}

fn parsed(term: &ForeignTerm<'_>, span: SourceSpan) -> Result<Parsed, InterpreterError> {
    let context = current();
    (context.charge)(term.body)?;
    if let Some(read) = read_ahead(term, span) {
        return read;
    }
    let name = term.selector.name;
    read_term(
        term,
        span,
        context.lookup.theory(name),
        || context.lookup.sort_order(name),
        context.allowance_per_byte,
    )
}

type Looked<T> = Result<Option<Arc<T>>, String>;

fn read_term(
    term: &ForeignTerm<'_>,
    span: SourceSpan,
    theory: Looked<InstalledTheory>,
    order: impl FnOnce() -> Looked<SortOrder>,
    per_byte: ReflectionAllowance,
) -> Result<Parsed, InterpreterError> {
    let name = term.selector.name;
    let ty = term.ty.path;
    let theory = theory
        .map_err(|why| {
            error(
                name,
                ty,
                format!("the installed theory {name} cannot be read: {why}"),
                span,
            )
        })?
        .ok_or_else(|| {
            error(
                name,
                ty,
                format!("no theory named {name} is installed"),
                span,
            )
        })?;
    let of_type = category(&theory, ty).ok_or_else(|| {
        error(
            name,
            ty,
            format!("theory {name} has no type named {ty}"),
            span,
        )
    })?;
    let (pieces, holes, written_sorts) = pieces(term, span)?;
    let mut template_holes = Vec::new();
    for (id, sort) in written_sorts.iter().enumerate() {
        let category = match sort {
            Some(sort) => Some(category(&theory, sort).ok_or_else(|| {
                error(
                    name,
                    ty,
                    format!(
                        "hole `{}` is written at the sort {sort}, and theory {name} has no type \
                         named {sort}",
                        holes[id]
                    ),
                    span,
                )
            })?),
            None => None,
        };
        template_holes.push(RuntimeTemplateHole {
            id: id as u32,
            category,
        });
    }
    let order = order()
        .map_err(|why| {
            error(
                name,
                ty,
                format!("the installed theory {name} cannot be read: {why}"),
                span,
            )
        })?
        .ok_or_else(|| {
            error(
                name,
                ty,
                format!("no theory named {name} is installed"),
                span,
            )
        })?;
    let hole_names: BTreeMap<u32, String> = holes
        .iter()
        .enumerate()
        .map(|(id, hole)| (id as u32, hole.clone()))
        .collect();
    let counted = term.body.len() + 1;
    let base = conversion_base(theory.rule_table());
    let allowance = ReflectionAllowance {
        work: base
            .work
            .saturating_add(per_byte.work.saturating_mul(counted as _)),
        bytes: base
            .bytes
            .saturating_add(per_byte.bytes.saturating_mul(counted as _)),
    };
    let reading = read_template(
        &theory,
        &order,
        hole_choice(),
        (of_type, ty),
        &pieces,
        &template_holes,
        &hole_names,
        term.body.len(),
        allowance,
    )
    .map_err(|why| {
        let problem = if let Some(limit) = why.strip_prefix(PARSE_LIMIT) {
            limit.to_string()
        } else if why.contains("limit exhausted") {
            format!(
                "the term has no stored form: {why} (the conversion allowance is {} work and {} \
                 bytes)",
                allowance.work, allowance.bytes
            )
        } else {
            format!("the term does not parse as a {name}:{ty}: {why}")
        };
        error(name, ty, problem, span)
    })?;
    let mut sorts = reading.sorts;
    for (id, sort) in written_sorts.into_iter().enumerate() {
        if let Some(sort) = sort {
            sorts.insert(holes[id].clone(), sort);
        }
    }
    Ok(Parsed {
        theory,
        term: reading.term,
        holes,
        sorts,
        written: reading.written,
    })
}

type Reading = (SourceSpan, Result<Parsed, InterpreterError>);

#[derive(Default)]
struct ReadAhead {
    at: BTreeMap<usize, usize>,
    readings: Vec<Mutex<Option<Reading>>>,
}

thread_local! {
    static READ_AHEAD: RefCell<Option<Arc<ReadAhead>>> = const { RefCell::new(None) };
    static TAKEN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn place(term: &ForeignTerm<'_>) -> usize { term as *const ForeignTerm<'_> as usize }

fn read_ahead(
    term: &ForeignTerm<'_>,
    span: SourceSpan,
) -> Option<Result<Parsed, InterpreterError>> {
    let read = READ_AHEAD.with(|cell| cell.borrow().clone())?;
    let mut reading = read.readings[*read.at.get(&place(term))?]
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    match reading.as_ref() {
        Some((at, _)) if *at == span => {
            TAKEN.with(|taken| taken.set(taken.get() + 1));
            reading.take().map(|(_, parsed)| parsed)
        }
        _ => None,
    }
}

pub fn terms_taken_from_readers() -> usize { TAKEN.with(|taken| taken.get()) }

type Written<'a> = (Vec<(&'a ForeignTerm<'a>, SourceSpan)>, Vec<&'a AnnProc<'a>>);

fn written_in<'a>(root: &'a AnnProc<'a>) -> Written<'a> {
    use rholang_parser::ast::{Name, Proc};
    use rholang_parser::DfsEventExt;
    let mut terms = Vec::new();
    let mut guards: Vec<&'a AnnProc<'a>> = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let mut roots = vec![root];
    while let Some(next) = roots.pop() {
        for event in next.iter_dfs_event_with_names() {
            match event {
                DfsEventExt::Enter(entered) => match &*entered.proc {
                    Proc::ForeignTerm(term) => {
                        if seen.insert(place(term)) {
                            terms.push((term, entered.span));
                        }
                    }
                    Proc::ForComprehension { receipts, .. } => {
                        guards.extend(receipts.iter().filter_map(|receipt| receipt.guard.as_ref()));
                    }
                    _ => {}
                },
                DfsEventExt::Name(Name::Quote(quoted)) => roots.push(quoted),
                _ => {}
            }
        }
    }
    let within = |span: SourceSpan, guard: &AnnProc<'_>| {
        let at = |position: rholang_parser::SourcePos| (position.line, position.col);
        at(guard.span.start) <= at(span.start) && at(span.end) <= at(guard.span.end)
    };
    terms.retain(|(_, span)| !guards.iter().any(|guard| within(*span, guard)));
    (terms, guards)
}

pub use super::threads::{count as readers, with as with_readers};

pub fn reading_ahead<'a, R>(
    parser: &'a rholang_parser::RholangParser<'a>,
    root: &'a AnnProc<'a>,
    f: impl FnOnce() -> R,
) -> R {
    use crate::rust::interpreter::f1r3lang_oslf::{
        template_readings, templates_to_read, theories_of, WhereTheory,
    };
    struct Restore(Option<Option<Arc<ReadAhead>>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            if let Some(previous) = self.0.take() {
                READ_AHEAD.with(|cell| cell.replace(previous));
            }
        }
    }
    let active = CONTEXT.with(|cell| cell.borrow().is_some()) && !in_skeleton();
    if !active {
        return f();
    }
    let (terms, guards) = written_in(root);
    let conditions = match source() {
        Some(source) if !guards.is_empty() => {
            super::where_check::conditions_written(parser, &guards, &source)
        }
        _ => Vec::new(),
    };
    let workers = readers().min((terms.len() + conditions.len()) / super::threads::each());
    if workers < 2 {
        return f();
    }
    let context = current();
    let mut looked: BTreeMap<&str, (Looked<InstalledTheory>, Looked<SortOrder>)> = BTreeMap::new();
    for (term, _) in &terms {
        let name = term.selector.name;
        if !looked.contains_key(name) {
            let theory = context.lookup.theory(name);
            let order = match &theory {
                Ok(Some(_)) => context.lookup.sort_order(name),
                _ => Ok(None),
            };
            looked.insert(name, (theory, order));
        }
    }
    let mut parts: BTreeMap<&str, Option<WhereParts>> = BTreeMap::new();
    let mut templates = Vec::new();
    let mut asked = std::collections::BTreeSet::new();
    for condition in &conditions {
        for name in theories_of(condition) {
            let found = parts
                .entry(name)
                .or_insert_with(|| context.lookup.where_parts(name).ok().flatten());
            let Some(found) = found else {
                continue;
            };
            let theory = WhereTheory {
                name,
                hash: found.hash,
                parser: &found.parser,
                logic: &found.logic,
            };
            for template in templates_to_read(&theory, condition) {
                if asked.insert(template.key(&theory)) {
                    templates.push((name, template));
                }
            }
        }
    }
    let readings = template_readings();
    let per_byte = context.allowance_per_byte;
    let read = ReadAhead {
        at: terms
            .iter()
            .enumerate()
            .map(|(index, (term, _))| (place(term), index))
            .collect(),
        readings: terms.iter().map(|_| Mutex::new(None)).collect(),
    };
    let next = std::sync::atomic::AtomicUsize::new(0);
    let one = |index: usize| {
        if let Some((term, span)) = terms.get(index) {
            let (theory, order) = &looked[term.selector.name];
            let reading = read_term(term, *span, theory.clone(), || order.clone(), per_byte);
            *read.readings[index]
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some((*span, reading));
        } else if let (Some((name, template)), Some(readings)) =
            (templates.get(index - terms.len()), readings.as_ref())
        {
            if let Some(Some(found)) = parts.get(name) {
                readings.read(
                    &WhereTheory {
                        name,
                        hash: found.hash,
                        parser: &found.parser,
                        logic: &found.logic,
                    },
                    template,
                );
            }
        }
    };
    let work = || loop {
        let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if index >= terms.len() + templates.len() {
            return;
        }
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| one(index)));
    };
    super::threads::share(workers - 1, work, &work);
    let _restore = Restore(Some(
        READ_AHEAD.with(|cell| cell.replace(Some(Arc::new(read)))),
    ));
    f()
}

// ---- what a thread that normalizes part of a par is given, and gives back ----

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Asked {
    Theory,
    SortOrder,
    WhereParts,
}

struct Kept {
    theories: BTreeMap<String, Looked<InstalledTheory>>,
    orders: BTreeMap<String, Looked<SortOrder>>,
    parts: BTreeMap<String, Result<Option<WhereParts>, String>>,
}

pub(super) struct Carried {
    context: Option<(Arc<Kept>, ReflectionAllowance)>,
    source: Option<Arc<str>>,
    skeleton: bool,
    read_ahead: Option<Arc<ReadAhead>>,
    templates: Option<Arc<crate::rust::interpreter::f1r3lang_oslf::TemplateReadings>>,
    enclosing: Vec<Earlier>,
}

#[derive(Default)]
pub(super) struct Effects {
    charged: Vec<String>,
    taken: usize,
    not_kept: Vec<(Asked, String)>,
}

struct FromKept {
    kept: Arc<Kept>,
    not_kept: std::rc::Rc<RefCell<Vec<(Asked, String)>>>,
}

impl FromKept {
    fn find<T: Clone>(
        &self,
        asked: Asked,
        kept: &BTreeMap<String, Result<Option<T>, String>>,
        name: &str,
    ) -> Result<Option<T>, String> {
        match kept.get(name) {
            Some(found) => found.clone(),
            None => {
                self.not_kept.borrow_mut().push((asked, name.to_string()));
                Err("not read before the par was divided".to_string())
            }
        }
    }
}

impl TheoryLookup for FromKept {
    fn theory(&self, name: &str) -> Result<Option<Arc<InstalledTheory>>, String> {
        self.find(Asked::Theory, &self.kept.theories, name)
    }

    fn sort_order(&self, name: &str) -> Result<Option<Arc<SortOrder>>, String> {
        self.find(Asked::SortOrder, &self.kept.orders, name)
    }

    fn where_parts(&self, name: &str) -> Result<Option<WhereParts>, String> {
        self.find(Asked::WhereParts, &self.kept.parts, name)
    }
}

pub(super) fn carry() -> Option<Carried> {
    let collecting = TERM_VARIABLES.with(|cell| cell.borrow().is_some())
        || MUST_BE_EQUAL.with(|cell| cell.borrow().is_some());
    if collecting {
        return None;
    }
    let context = match CONTEXT.with(|cell| cell.borrow().clone()) {
        Some(context) => {
            let memo = MEMO.with(|cell| cell.borrow().clone())?;
            let kept = Kept {
                theories: memo.theories.borrow().clone(),
                orders: memo.orders.borrow().clone(),
                parts: memo.parts.borrow().clone(),
            };
            Some((Arc::new(kept), context.allowance_per_byte))
        }
        None => None,
    };
    Some(Carried {
        context,
        source: source(),
        skeleton: in_skeleton(),
        read_ahead: READ_AHEAD.with(|cell| cell.borrow().clone()),
        templates: crate::rust::interpreter::f1r3lang_oslf::template_readings(),
        enclosing: ENCLOSING.with(|cell| cell.borrow().clone()),
    })
}

pub(super) fn carried<R>(carried: &Carried, f: impl FnOnce() -> R) -> (R, Effects) {
    struct Restore {
        context: Option<TheoryContext>,
        memo: Option<Arc<OncePerDeploy>>,
        source: Option<Arc<str>>,
        skeleton: bool,
        read_ahead: Option<Arc<ReadAhead>>,
        variables: Option<Vec<TermVariable>>,
        equal: Option<Vec<(String, String)>>,
        enclosing: Vec<Earlier>,
        taken: usize,
    }
    impl Drop for Restore {
        fn drop(&mut self) {
            CONTEXT.with(|cell| cell.replace(self.context.take()));
            MEMO.with(|cell| cell.replace(self.memo.take()));
            SOURCE.with(|cell| cell.replace(self.source.take()));
            SKELETON.with(|cell| cell.set(self.skeleton));
            READ_AHEAD.with(|cell| cell.replace(self.read_ahead.take()));
            TERM_VARIABLES.with(|cell| cell.replace(self.variables.take()));
            MUST_BE_EQUAL.with(|cell| cell.replace(self.equal.take()));
            ENCLOSING.with(|cell| cell.replace(std::mem::take(&mut self.enclosing)));
            TAKEN.with(|cell| cell.set(self.taken));
        }
    }
    let charged = std::rc::Rc::new(RefCell::new(Vec::new()));
    let not_kept = std::rc::Rc::new(RefCell::new(Vec::new()));
    let context = carried.context.as_ref().map(|(kept, allowance_per_byte)| {
        let bodies = charged.clone();
        #[allow(clippy::arc_with_non_send_sync)]
        let lookup: Arc<dyn TheoryLookup> = Arc::new(FromKept {
            kept: kept.clone(),
            not_kept: not_kept.clone(),
        });
        TheoryContext {
            lookup,
            charge: Arc::new(move |body: &str| {
                bodies.borrow_mut().push(body.to_string());
                Ok(())
            }),
            allowance_per_byte: *allowance_per_byte,
        }
    });
    let restore = Restore {
        context: CONTEXT.with(|cell| cell.replace(context)),
        memo: MEMO.with(|cell| cell.replace(None)),
        source: SOURCE.with(|cell| cell.replace(carried.source.clone())),
        skeleton: SKELETON.with(|cell| cell.replace(carried.skeleton)),
        read_ahead: READ_AHEAD.with(|cell| cell.replace(carried.read_ahead.clone())),
        variables: TERM_VARIABLES.with(|cell| cell.replace(None)),
        equal: MUST_BE_EQUAL.with(|cell| cell.replace(None)),
        enclosing: ENCLOSING.with(|cell| cell.replace(carried.enclosing.clone())),
        taken: TAKEN.with(|cell| cell.replace(0)),
    };
    let result = crate::rust::interpreter::f1r3lang_oslf::with_template_readings(
        carried.templates.clone(),
        f,
    );
    let taken = terms_taken_from_readers();
    drop(restore);
    let effects = Effects {
        charged: charged.take(),
        taken,
        not_kept: not_kept.take(),
    };
    (result, effects)
}

impl Effects {
    pub(super) fn asked_for_what_was_not_kept(&self) -> bool { !self.not_kept.is_empty() }

    pub(super) fn keep_what_was_asked_for(&self) {
        let Some(context) = CONTEXT.with(|cell| cell.borrow().clone()) else {
            return;
        };
        for (asked, name) in &self.not_kept {
            match asked {
                Asked::Theory => drop(context.lookup.theory(name)),
                Asked::SortOrder => drop(context.lookup.sort_order(name)),
                Asked::WhereParts => drop(context.lookup.where_parts(name)),
            }
        }
    }

    pub(super) fn apply(self) -> Result<(), InterpreterError> {
        TAKEN.with(|taken| taken.set(taken.get() + self.taken));
        if self.charged.is_empty() {
            return Ok(());
        }
        let context = current();
        self.charged
            .iter()
            .try_for_each(|body| (context.charge)(body))
    }
}

/// The stored form of a term in use.
///
/// Without holes it is a value. With holes it is the same list with each
/// hole replaced by the variable it names (`variable` gives the variable's
/// index), and with the marker of every node above a hole written as an
/// expression that is worked out when the term is used: the node is ground
/// exactly when every value its holes take is.
pub fn stored_value(
    term: &ForeignTerm<'_>,
    span: SourceSpan,
    depth: i32,
    variable: impl Fn(&str) -> Option<i32>,
) -> Result<Par, InterpreterError> {
    if in_skeleton() {
        return Ok(placeholder());
    }
    let parsed = parsed(term, span)?;
    if parsed.holes.is_empty() && parsed.written.is_empty() {
        return Ok(reflect_stored_value(&parsed.theory, &parsed.term));
    }
    if parsed.holes.is_empty() {
        return Ok(
            crate::rust::interpreter::f1r3lang_ground::collections_final(
                parsed.theory.label(),
                reflected_pattern(term, span, &parsed)?.pattern,
            ),
        );
    }
    top_is_a_constructor(term, &parsed, 2, span)?;
    let term_bound = holes_name_what_their_sorts_allow(term, &parsed)?;
    let reflected = reflected_pattern(term, span, &parsed)?;
    let mut indices = Vec::new();
    let mut scalars = Vec::new();
    let mut tests = Vec::new();
    for (name, _) in &reflected.hole_bindings {
        let sort = parsed.sorts.get(name);
        let test = sort
            .and_then(|sort| hole_test(&parsed.theory, sort))
            .filter(|test| !matches!(test, HoleTest::Scalar(_)) || !term_bound.contains(name));
        scalars.push(
            matches!(test, Some(HoleTest::Element | HoleTest::Collection(_)))
                || sort.is_some_and(|sort| {
                    crate::rust::interpreter::f1r3lang_ddl::is_ground_sort(&parsed.theory, sort)
                }),
        );
        tests.push(test);
        indices.push(variable(name).ok_or_else(|| {
            error(
                term.selector.name,
                term.ty.path,
                format!("hole `{name}` names no variable bound to a term"),
                span,
            )
        })?);
    }
    let rewrite = Rewrite {
        fill: Fill::Variables {
            indices: &indices,
            scalars: &scalars,
            tests: &tests,
            depth,
        },
        ground: ground_marker(&parsed.theory, true),
        not_ground: ground_marker(&parsed.theory, false),
    };
    Ok(
        crate::rust::interpreter::f1r3lang_ground::collections_final(
            parsed.theory.label(),
            rewrite.node(&reflected.pattern).0,
        ),
    )
}

enum Standing {
    Scalar(&'static str),
    Process,
    Element,
    Collection(&'static str),
    OtherGround,
    OfTheTheory,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoleTest {
    Scalar(&'static str),
    Element,
    Collection(&'static str),
}

fn hole_test(theory: &InstalledTheory, sort: &str) -> Option<HoleTest> {
    match standing(theory, sort) {
        Standing::Scalar(name) => Some(HoleTest::Scalar(name)),
        Standing::Element => Some(HoleTest::Element),
        Standing::Collection(kind) => Some(HoleTest::Collection(kind)),
        _ => None,
    }
}

pub(super) fn scalar_kind_of(theory: &str, sort: &str) -> Option<&'static str> {
    if in_skeleton() {
        return None;
    }
    let context = CONTEXT.with(|cell| cell.borrow().clone())?;
    let installed = context.lookup.theory(theory).ok().flatten()?;
    match standing(&installed, sort) {
        Standing::Scalar(kind) => Some(kind),
        _ => None,
    }
}

fn top_is_a_constructor(
    term: &ForeignTerm<'_>,
    parsed: &Parsed,
    rule: u8,
    span: SourceSpan,
) -> Result<(), InterpreterError> {
    let theory = term.selector.name;
    let sort = term.ty.path;
    match standing(&parsed.theory, sort) {
        Standing::OfTheTheory => Ok(()),
        _ => Err(super::sort_check::violation(
            rule,
            super::sort_check::NO_CHANNEL,
            theory,
            format!(
                "{theory}:{sort} names the ground sort {sort}; the top of a term on a typed \
                 channel must be a constructor of {theory}"
            ),
            span,
        )),
    }
}

fn standing(theory: &InstalledTheory, sort: &str) -> Standing {
    use mettail_grammar_core::{Carrier, CollectionKind};

    use crate::rust::interpreter::f1r3lang_ground::{ELEMENT_SORT, PROCESS_SORT, SCALAR_SORTS};
    if let Some(name) = SCALAR_SORTS.iter().find(|name| **name == sort) {
        return Standing::Scalar(name);
    }
    if sort == PROCESS_SORT {
        return Standing::Process;
    }
    if sort == ELEMENT_SORT {
        return Standing::Element;
    }
    if let Some(kind) = crate::rust::interpreter::collection_kind::COLLECTION_KINDS
        .iter()
        .find(|kind| **kind == sort)
    {
        return Standing::Collection(kind);
    }
    let category = theory
        .grammar()
        .categories
        .iter()
        .find(|category| category.name == sort);
    match category {
        Some(category) => match (category.scalar, &category.carrier) {
            (Some(kind), _) => Standing::Scalar(kind.sort_name()),
            (None, Carrier::Collection(collection)) => match collection.kind {
                CollectionKind::List => Standing::Collection("List"),
                CollectionKind::Set => Standing::Collection("Set"),
                CollectionKind::Map => Standing::Collection("Map"),
                CollectionKind::PathMap => Standing::Collection("PathMap"),
                CollectionKind::Bag => Standing::OtherGround,
            },
            (None, Carrier::Builtin(_)) => Standing::OtherGround,
            _ => Standing::OfTheTheory,
        },
        None => Standing::OfTheTheory,
    }
}

pub const RHO_VALUE_IN_A_HOLE_NOT_BUILT: &str =
    "filling a hole at this ground sort from a rho value is not built yet";

pub fn tested_fill(variable: Par, test: HoleTest, depth: i32) -> Par {
    use models::rhoapi::expr::ExprInstance;
    use models::rhoapi::Expr;

    use crate::rust::interpreter::f1r3lang_ground::element_checked;
    use crate::rust::interpreter::util::prepend_expr;
    use crate::rust::interpreter::{collection_kind, scalar_kind};

    let method = |call| {
        prepend_expr(
            Par::default(),
            Expr {
                expr_instance: Some(ExprInstance::EMethodBody(call)),
            },
            depth,
        )
    };
    match test {
        HoleTest::Scalar(kind) => method(scalar_kind::call(variable, kind)),
        HoleTest::Element => element_checked(variable),
        HoleTest::Collection(kind) => {
            element_checked(method(collection_kind::call(variable, kind)))
        }
    }
}

fn holes_name_what_their_sorts_allow(
    term: &ForeignTerm<'_>,
    parsed: &Parsed,
) -> Result<std::collections::BTreeSet<String>, InterpreterError> {
    let theory = term.selector.name;
    let mut term_bound = std::collections::BTreeSet::new();
    for hole in &term.holes {
        let (name, _) = hole_parts(hole.name);
        if super::sort_check::names_a_term_variable(hole.span, name) {
            term_bound.insert(name.to_string());
            continue;
        }
        let sort = parsed.sorts.get(name).map(String::as_str);
        let standing = sort.map(|sort| standing(&parsed.theory, sort));
        match (sort, standing) {
            (Some(_), Some(Standing::Scalar(_) | Standing::Element | Standing::Collection(_))) => {}
            (Some(sort), Some(Standing::OtherGround | Standing::Process)) => {
                return Err(error(
                    theory,
                    term.ty.path,
                    format!(
                        "hole `{name}` names a rho variable at the ground sort {sort}; \
                         {RHO_VALUE_IN_A_HOLE_NOT_BUILT}"
                    ),
                    hole.span,
                ))
            }
            (sort, _) => {
                return Err(super::sort_check::violation(
                    4,
                    super::sort_check::NO_CHANNEL,
                    theory,
                    format!(
                        "hole `{name}` of a {theory}:{} term stands at the sort {}, which is \
                         not a ground sort, and names a variable that is not bound to a term \
                         of theory {theory}",
                        term.ty.path,
                        sort.unwrap_or("it was read at")
                    ),
                    hole.span,
                ))
            }
        }
    }
    Ok(term_bound)
}

/// One variable a term pattern binds, in the order of the pattern's
/// free-variable levels.
pub struct PatternVariable {
    /// The name to bind. For the first appearance of a hole it is the hole's
    /// name; for a later appearance of the same hole it is a name no program
    /// can write.
    pub name: String,
    /// For a later appearance: the hole's name, whose value this one must
    /// equal for the pattern to match.
    pub must_equal: Option<String>,
}

/// The stored form of a term pattern: the pattern, with its free variables
/// numbered from `first_level`, and the variables it binds in level order.
pub fn receive_pattern(
    term: &ForeignTerm<'_>,
    span: SourceSpan,
    first_level: i32,
) -> Result<(Par, Vec<PatternVariable>), InterpreterError> {
    if in_skeleton() {
        // A list of the pattern's variables: it binds what the real pattern
        // binds and matches nothing in particular.
        let variables = skeleton_variables(term);
        let elements = (0..variables.len() as i32)
            .map(|index| models::rust::utils::new_freevar_par(first_level + index, Vec::new()))
            .collect();
        let pattern =
            models::rust::utils::new_elist_par(elements, Vec::new(), true, None, Vec::new(), true);
        return Ok((pattern, variables));
    }
    let parsed = parsed(term, span)?;
    top_is_a_constructor(term, &parsed, 4, span)?;
    for hole in &term.holes {
        let (name, _) = hole_parts(hole.name);
        let standing = parsed
            .sorts
            .get(name)
            .map(|sort| standing(&parsed.theory, sort));
        super::sort_check::settle_rho_uses(hole.span, |used| match (&standing, &used.channel) {
            (Some(Standing::Scalar(_) | Standing::Process), _) => Ok(()),
            (Some(Standing::OtherGround | Standing::Element | Standing::Collection(_)), None) => {
                Ok(())
            }
            (
                Some(Standing::OtherGround | Standing::Element | Standing::Collection(_)),
                Some(channel),
            ) => Err(used.refused_under_rule_5(channel)),
            _ => Err(used.refused_under_rule_4()),
        })?;
    }
    let reflected = reflected_pattern(term, span, &parsed)?;
    for name in &parsed.holes {
        term_variable(TermVariable {
            name: name.clone(),
            theory: term.selector.name.to_string(),
            sort: parsed.sorts.get(name).cloned(),
        });
    }
    let mut first_seen: Vec<&str> = Vec::new();
    let variables = reflected
        .hole_bindings
        .iter()
        .map(|(name, level)| {
            if first_seen.contains(&name.as_str()) {
                PatternVariable {
                    name: format!("{name}#{level}"),
                    must_equal: Some(name.clone()),
                }
            } else {
                first_seen.push(name);
                PatternVariable {
                    name: name.clone(),
                    must_equal: None,
                }
            }
        })
        .collect();
    let pattern = if first_level == 0 || reflected.free_count == 0 {
        reflected.pattern
    } else {
        let rewrite = Rewrite {
            fill: Fill::Shift(first_level),
            ground: ground_marker(&parsed.theory, true),
            not_ground: ground_marker(&parsed.theory, false),
        };
        rewrite.node(&reflected.pattern).0
    };
    let pattern = crate::rust::interpreter::f1r3lang_ground::collections_final(
        parsed.theory.label(),
        pattern,
    );
    Ok((pattern, variables))
}

/// The pattern reflection of a parsed term, checked: its free variables are
/// numbered from zero in the order of `hole_bindings`, one for each
/// appearance of a hole.
fn reflected_pattern(
    term: &ForeignTerm<'_>,
    span: SourceSpan,
    parsed: &Parsed,
) -> Result<FltPatternReflection, InterpreterError> {
    let holes: Vec<FltHole> = parsed.holes.iter().map(FltHole::new).collect();
    let reflected =
        reflect_receive_pattern_with(&parsed.theory, &parsed.term, &holes, &parsed.written)
            .map_err(|why| {
                error(
                    term.selector.name,
                    term.ty.path,
                    format!("the term has no stored form with its holes: {why}"),
                    span,
                )
            })?;
    let in_order = reflected
        .hole_bindings
        .iter()
        .enumerate()
        .all(|(index, (_, level))| *level == index as i32);
    if !in_order || reflected.hole_bindings.len() as i32 != reflected.free_count {
        return Err(error(
            term.selector.name,
            term.ty.path,
            "the term's holes are not numbered from zero, one for each appearance",
            span,
        ));
    }
    Ok(reflected)
}

// ---- rewriting a reflected pattern ----

/// What takes the place of a pattern's free variables.
enum Fill<'f> {
    /// The same free variables, each level raised by this much: a second
    /// term pattern in one receive.
    Shift(i32),
    /// Bound variables, by level: a term in use. `depth` is the depth of the
    /// scope the term stands in.
    Variables {
        indices: &'f [i32],
        scalars: &'f [bool],
        tests: &'f [Option<HoleTest>],
        depth: i32,
    },
}

/// Whether a node carries the ground marker, as its parent needs to know it.
enum Ground {
    Known(bool),
    /// Ground exactly when each of these variables is bound to a value that
    /// carries the ground marker.
    When(Vec<i32>),
}

struct Rewrite<'f> {
    fill: Fill<'f>,
    ground: Par,
    not_ground: Par,
}

const STACK_RED_ZONE: usize = 128 * 1024;
const STACK_GROW_SIZE: usize = 1024 * 1024;

impl Rewrite<'_> {
    fn node(&self, par: &Par) -> (Par, Ground) {
        stacker::maybe_grow(STACK_RED_ZONE, STACK_GROW_SIZE, || self.node_at(par))
    }

    fn node_at(&self, par: &Par) -> (Par, Ground) {
        use models::rhoapi::expr::ExprInstance;
        use models::rhoapi::var::VarInstance;
        use models::rust::utils::{new_boundvar_par, new_freevar_par, union};

        let instance = match par.exprs.as_slice() {
            [expr] => expr.expr_instance.as_ref(),
            _ => None,
        };
        match instance {
            Some(ExprInstance::EVarBody(var)) => {
                let level = match var.v.as_ref().and_then(|v| v.var_instance.as_ref()) {
                    Some(VarInstance::FreeVar(level)) => *level,
                    _ => return (par.clone(), Ground::Known(false)),
                };
                match &self.fill {
                    Fill::Shift(by) => (
                        new_freevar_par(level + by, Vec::new()),
                        Ground::Known(false),
                    ),
                    Fill::Variables {
                        indices,
                        scalars,
                        tests,
                        depth,
                    } => {
                        let index = indices[level as usize];
                        let variable = new_boundvar_par(
                            index,
                            models::create_bit_vector(&[index as usize]),
                            false,
                        );
                        (
                            match &tests[level as usize] {
                                Some(test) => tested_fill(variable, *test, *depth),
                                None => variable,
                            },
                            if scalars[level as usize] {
                                Ground::Known(true)
                            } else {
                                Ground::When(vec![index])
                            },
                        )
                    }
                }
            }
            Some(ExprInstance::EListBody(list)) => {
                // A marked subtree without holes is already in its stored
                // form and carries its own marker: it is not walked.
                match list.ps.get(1) {
                    Some(marker) if marker == &self.ground => {
                        return (par.clone(), Ground::Known(true))
                    }
                    Some(marker) if marker == &self.not_ground => {
                        return (par.clone(), Ground::Known(false))
                    }
                    _ => {}
                }
                // Above a hole the reflection left a wildcard where a marked
                // node's marker goes. Anything else here is an unmarked node.
                let marked = list.ps.get(1).is_some_and(is_wildcard);
                let first_child = if marked { 2 } else { 1 };
                let mut elements: Vec<Par> = list.ps[..first_child.min(list.ps.len())].to_vec();
                let mut all_ground = Ground::Known(true);
                for child in list.ps.iter().skip(first_child) {
                    let (child, ground) = self.node(child);
                    all_ground = match (all_ground, ground) {
                        (Ground::Known(false), _) | (_, Ground::Known(false)) => {
                            Ground::Known(false)
                        }
                        (Ground::Known(true), other) | (other, Ground::Known(true)) => other,
                        (Ground::When(mut left), Ground::When(right)) => {
                            left.extend(right);
                            Ground::When(left)
                        }
                    };
                    elements.push(child);
                }
                match &self.fill {
                    Fill::Shift(_) => {
                        let mut shifted = par.clone();
                        if let Some(ExprInstance::EListBody(list)) =
                            shifted.exprs[0].expr_instance.as_mut()
                        {
                            list.ps = elements;
                        }
                        (shifted, Ground::Known(false))
                    }
                    Fill::Variables { depth, .. } => {
                        // A node is ground when all its children are,
                        // marked or not: an unmarked node has no marker to
                        // show it, but the node above it still counts it.
                        let ground = all_ground;
                        if marked {
                            elements[1] = match &ground {
                                Ground::Known(true) => self.ground.clone(),
                                Ground::Known(false) => self.not_ground.clone(),
                                Ground::When(variables) => self.marker_when(variables, *depth),
                            };
                        }
                        let locally_free = elements.iter().fold(Vec::new(), |free, element| {
                            union(free, element.locally_free.clone())
                        });
                        let mut built = par.clone();
                        built.locally_free = locally_free.clone();
                        built.connective_used = false;
                        if let Some(ExprInstance::EListBody(list)) =
                            built.exprs[0].expr_instance.as_mut()
                        {
                            list.ps = elements;
                            list.locally_free = locally_free;
                            list.connective_used = false;
                        }
                        (built, ground)
                    }
                }
            }
            Some(
                ExprInstance::ESetBody(_)
                | ExprInstance::ETupleBody(_)
                | ExprInstance::EMapBody(_)
                | ExprInstance::EPathmapBody(_),
            ) => self.collection(par),
            _ => (
                par.clone(),
                Ground::Known(crate::rust::interpreter::f1r3lang_ground::is_scalar(par)),
            ),
        }
    }

    fn collection(&self, par: &Par) -> (Par, Ground) {
        use models::rhoapi::expr::ExprInstance;
        use models::rust::utils::union;

        let mut built = par.clone();
        let mut all_ground = Ground::Known(true);
        let mut free = Vec::new();
        let mut rewrite = |child: &mut Par| {
            let (rewritten, ground) = self.node(child);
            all_ground = match (
                std::mem::replace(&mut all_ground, Ground::Known(true)),
                ground,
            ) {
                (Ground::Known(false), _) | (_, Ground::Known(false)) => Ground::Known(false),
                (Ground::Known(true), other) | (other, Ground::Known(true)) => other,
                (Ground::When(mut left), Ground::When(right)) => {
                    left.extend(right);
                    Ground::When(left)
                }
            };
            free = union(std::mem::take(&mut free), rewritten.locally_free.clone());
            *child = rewritten;
        };
        let in_use = matches!(self.fill, Fill::Variables { .. });
        match built.exprs[0].expr_instance.as_mut() {
            Some(ExprInstance::ESetBody(set)) => {
                set.ps.iter_mut().for_each(&mut rewrite);
                if in_use {
                    set.locally_free = free.clone();
                    set.connective_used = false;
                }
            }
            Some(ExprInstance::ETupleBody(tuple)) => {
                tuple.ps.iter_mut().for_each(&mut rewrite);
                if in_use {
                    tuple.locally_free = free.clone();
                    tuple.connective_used = false;
                }
            }
            Some(ExprInstance::EPathmapBody(map)) => {
                map.ps.iter_mut().for_each(&mut rewrite);
                if in_use {
                    map.locally_free = free.clone();
                    map.connective_used = false;
                }
            }
            Some(ExprInstance::EMapBody(map)) => {
                for pair in &mut map.kvs {
                    pair.key.iter_mut().for_each(&mut rewrite);
                    pair.value.iter_mut().for_each(&mut rewrite);
                }
                if in_use {
                    map.locally_free = free.clone();
                    map.connective_used = false;
                }
            }
            _ => {}
        }
        if in_use {
            built.locally_free = free;
            built.connective_used = false;
            (built, all_ground)
        } else {
            (built, Ground::Known(false))
        }
    }

    /// The marker of a node that is ground exactly when every one of
    /// `variables` is bound to a ground value:
    ///
    /// ```text
    /// {true: ^gnd, false: ^nog}.get(v1.slice(1, 2) == [^gnd] and v2.slice(1, 2) == [^gnd] ..)
    /// ```
    ///
    /// `slice` and not `nth`: a value too short to have a marker gives the
    /// empty list, which is not `[^gnd]`, and so counts as not ground.
    fn marker_when(&self, variables: &[i32], depth: i32) -> Par {
        use models::rhoapi::expr::ExprInstance;
        use models::rhoapi::{EAnd, EEq, EMethod, Expr};
        use models::rust::utils::{
            new_boundvar_par, new_elist_par, new_emap_par, new_gbool_par, new_gint_par,
            new_key_value_pair,
        };

        use crate::rust::interpreter::util::prepend_expr;

        let expression = |instance: ExprInstance| {
            prepend_expr(
                Par::default(),
                Expr {
                    expr_instance: Some(instance),
                },
                depth,
            )
        };
        let just_ground = new_elist_par(
            vec![self.ground.clone()],
            Vec::new(),
            false,
            None,
            Vec::new(),
            false,
        );
        let mut distinct: Vec<i32> = variables.to_vec();
        distinct.sort_unstable();
        distinct.dedup();
        let mut all: Option<Par> = None;
        for index in distinct {
            let variable =
                new_boundvar_par(index, models::create_bit_vector(&[index as usize]), false);
            let locally_free = variable.locally_free.clone();
            let marker_of = expression(ExprInstance::EMethodBody(EMethod {
                method_name: "slice".to_string(),
                target: Some(variable),
                arguments: vec![
                    new_gint_par(1, Vec::new(), false),
                    new_gint_par(2, Vec::new(), false),
                ],
                locally_free,
                connective_used: false,
            }));
            let is_ground = expression(ExprInstance::EEqBody(EEq {
                p1: Some(marker_of),
                p2: Some(just_ground.clone()),
            }));
            all = Some(match all {
                None => is_ground,
                Some(so_far) => expression(ExprInstance::EAndBody(EAnd {
                    p1: Some(so_far),
                    p2: Some(is_ground),
                })),
            });
        }
        let condition = all.expect("a node above a hole has a variable");
        let locally_free = condition.locally_free.clone();
        let markers = new_emap_par(
            vec![
                new_key_value_pair(new_gbool_par(true, Vec::new(), false), self.ground.clone()),
                new_key_value_pair(
                    new_gbool_par(false, Vec::new(), false),
                    self.not_ground.clone(),
                ),
            ],
            Vec::new(),
            false,
            None,
            Vec::new(),
            false,
        );
        expression(ExprInstance::EMethodBody(EMethod {
            method_name: "get".to_string(),
            target: Some(markers),
            arguments: vec![condition],
            locally_free,
            connective_used: false,
        }))
    }
}

fn is_wildcard(par: &Par) -> bool {
    use models::rhoapi::expr::ExprInstance;
    use models::rhoapi::var::VarInstance;
    matches!(
        par.exprs.as_slice(),
        [expr] if matches!(
            &expr.expr_instance,
            Some(ExprInstance::EVarBody(var)) if matches!(
                var.v.as_ref().and_then(|v| v.var_instance.as_ref()),
                Some(VarInstance::Wildcard(_))
            )
        )
    )
}

// ---- repeated holes ----

thread_local! {
    /// While the patterns of one receive are being normalized: the pairs of
    /// variables that must be equal for it to fire, one pair for each later
    /// appearance of a hole. `None` outside that.
    static MUST_BE_EQUAL: RefCell<Option<Vec<(String, String)>>> = const { RefCell::new(None) };
}

/// Normalize the patterns of one receive with `f`, and return with its
/// result the pairs of variables that must be equal for the receive to fire.
pub fn collecting_equalities<R>(f: impl FnOnce() -> R) -> (R, Vec<(String, String)>) {
    struct Restore(Option<Option<Vec<(String, String)>>>);
    impl Restore {
        fn back(&mut self) -> Option<Vec<(String, String)>> {
            self.0
                .take()
                .and_then(|outer| MUST_BE_EQUAL.with(|cell| cell.replace(outer)))
        }
    }
    impl Drop for Restore {
        fn drop(&mut self) { self.back(); }
    }
    let mut restore = Restore(Some(
        MUST_BE_EQUAL.with(|cell| cell.replace(Some(Vec::new()))),
    ));
    let result = f();
    let pairs = restore.back().unwrap_or_default();
    (result, pairs)
}

/// Record that `first` and `later` must be equal. `false`: no receive is
/// collecting, so the pattern stands somewhere a condition cannot be put.
pub fn must_be_equal(first: &str, later: &str) -> bool {
    MUST_BE_EQUAL.with(|cell| match cell.borrow_mut().as_mut() {
        Some(pairs) => {
            pairs.push((first.to_string(), later.to_string()));
            true
        }
        None => false,
    })
}

#[cfg(test)]
mod unwind_tests {
    use super::*;

    fn variable(name: &str) -> TermVariable {
        TermVariable {
            name: name.to_string(),
            theory: "T".to_string(),
            sort: None,
        }
    }

    #[test]
    fn a_caught_panic_inside_with_source_puts_the_previous_source_back() {
        let caught = std::panic::catch_unwind(|| with_source("inner", || panic!("inside")));
        assert!(caught.is_err());
        assert_eq!(source(), None);

        with_source("outer", || {
            let caught = std::panic::catch_unwind(|| with_source("inner", || panic!("inside")));
            assert!(caught.is_err());
            assert_eq!(source().as_deref(), Some("outer"));
        });
        assert_eq!(source(), None);
    }

    #[test]
    fn a_caught_panic_inside_collecting_term_variables_puts_the_outer_collection_back() {
        let caught = std::panic::catch_unwind(|| {
            collecting_term_variables(|| {
                term_variable(variable("lost"));
                panic!("inside")
            })
        });
        assert!(caught.is_err());
        term_variable(variable("nowhere"));

        let ((), collected) = collecting_term_variables(|| {
            term_variable(variable("before"));
            let caught = std::panic::catch_unwind(|| {
                collecting_term_variables(|| {
                    term_variable(variable("lost"));
                    panic!("inside")
                })
            });
            assert!(caught.is_err());
            term_variable(variable("after"));
        });
        assert_eq!(collected, vec![variable("before"), variable("after")]);

        let ((), none) = collecting_term_variables(|| ());
        assert!(none.is_empty());
    }

    #[test]
    fn a_caught_panic_inside_collecting_equalities_puts_the_outer_collection_back() {
        let caught = std::panic::catch_unwind(|| {
            collecting_equalities(|| {
                must_be_equal("lost", "lost");
                panic!("inside")
            })
        });
        assert!(caught.is_err());
        assert!(!must_be_equal("no", "receive"));

        let ((), pairs) = collecting_equalities(|| {
            assert!(must_be_equal("a", "b"));
            let caught = std::panic::catch_unwind(|| {
                collecting_equalities(|| {
                    must_be_equal("lost", "lost");
                    panic!("inside")
                })
            });
            assert!(caught.is_err());
            assert!(must_be_equal("c", "d"));
        });
        assert_eq!(pairs, vec![
            ("a".to_string(), "b".to_string()),
            ("c".to_string(), "d".to_string())
        ]);
        assert!(!must_be_equal("no", "receive"));
    }
}
