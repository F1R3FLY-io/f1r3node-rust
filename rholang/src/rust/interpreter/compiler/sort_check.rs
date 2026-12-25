//! The sort check (tranche T-3a).
//!
//! Every channel is typed. `new s : T` carries terms of theory `T` only.
//! `new c`, and every other channel, carries rho terms only. This pass walks
//! the parsed program once, before normalization, and reports the first
//! violation in source order. It loads no theory and parses no term text: a
//! term's theory is its selector, its type is the path after the colon, and
//! its holes are the names the parser recorded.
//!
//! The five rules, as numbered in the tranche:
//!
//! 1. a foreign-language term in the payload of a send on an untyped channel,
//!    at any depth;
//! 2. an argument of a send on a typed channel that is not a term of the
//!    channel's theory or a variable bound to one;
//! 3. a receive on a typed channel whose pattern is not a term pattern of
//!    that theory, and a term pattern on an untyped channel;
//! 4. a theory-typed variable (or a term) used where a rho term is required,
//!    and a rho variable used where a term is required;
//! 5. the name of a typed channel sent, or used in a pattern, or used in any
//!    way other than sending on it and receiving from it.
//!
//! Two further refusals, numbered after the five:
//!
//! 6. a typed channel that is also bound to a URI, `new s : T(uri)`;
//! 7. a hole `${...}` whose text is not a single identifier;
//! 8. a term, a typed channel or a theory-typed variable anywhere inside a
//!    seal (G-1): which wallet a program charges never depends on a term.
//!
//! A program that passes and uses typed channels or terms is still refused
//! by the normalizer's "not yet checked" errors. The readings of the rules
//! this file follows are in `docs/f1r3lang-ca/decisions/T-3a.md`.

use rholang_parser::ast::{
    AnnProc, BinaryExpOp, Bind, Collection, ForeignTerm, Id, LetBinding, Name, Names, Proc,
    Signature, Source, SyncSendCont, Var,
};
use rholang_parser::SourceSpan;

use crate::rust::interpreter::errors::InterpreterError;
use crate::rust::interpreter::nesting::MAX_NESTING_DEPTH;

/// Where no channel is involved in a violation.
pub const NO_CHANNEL: &str = "(none)";

const IN_A_SEAL: &str = "inside a seal; a seal names a wallet";
const UNDER_A_HASH: &str =
    "inside a process sealed by a hash `# { .. }`; the hash names a wallet by the whole process";

fn has_hash(sig: &Signature<'_>) -> bool {
    match sig {
        Signature::Ground(_) => false,
        Signature::Hash(_) => true,
        Signature::Compound(left, right) | Signature::Transfer(left, right) => {
            has_hash(left) || has_hash(right)
        }
    }
}

/// What a variable in scope stands for.
#[derive(Clone, Debug)]
enum Sort {
    /// Anything that carries or is a rho term, including every channel not
    /// declared at a theory.
    Rho,
    Reaching,
    Element,
    /// A channel declared `new s : path`.
    Channel { path: String },
    /// A variable bound to a term of `theory`. `ty` is the term's type when
    /// it is known: a variable bound by a hole has none.
    Term {
        theory: String,
        ty: Option<String>,
        hole: Option<SourceSpan>,
    },
}

/// A send's payload on an untyped channel is checked more strictly than code.
#[derive(Clone, Copy)]
enum Mode<'m> {
    Code,
    /// Inside the payload of a send on the untyped channel named here.
    Payload(&'m str),
}

/// The channel named by the source of a send or a receive.
enum Subject {
    Typed { name: String, path: String },
    Untyped { name: String },
}

type Checked = Result<(), InterpreterError>;

pub(super) fn violation(
    rule: u8,
    channel: &str,
    theory: &str,
    problem: impl Into<String>,
    source_span: SourceSpan,
) -> InterpreterError {
    InterpreterError::SortError {
        rule,
        channel: channel.to_string(),
        theory: theory.to_string(),
        problem: problem.into(),
        source_span,
    }
}

fn at(id: &Id<'_>) -> SourceSpan {
    SourceSpan {
        start: id.pos,
        end: id.pos,
    }
}

/// `SystemF.Term` on a channel is theory `SystemF` restricted to type `Term`.
fn split(path: &str) -> (&str, Option<&str>) {
    match path.split_once('.') {
        Some((theory, ty)) => (theory, Some(ty)),
        None => (path, None),
    }
}

fn written(term: &ForeignTerm<'_>) -> String {
    format!("{}:{}", term.selector.name, term.ty.path)
}

/// Check `proc`. `Ok` means no rule is violated.
///
/// A program that declares no typed channel and contains no term cannot
/// violate any rule, and is accepted after one flat scan without being
/// walked: the check cannot change what happens to such a program.
pub fn check<'a>(proc: &AnnProc<'a>) -> Checked {
    noting(proc, false).map(|_| ())
}

pub type TermHole = (SourceSpan, String);

#[derive(Clone, Debug)]
pub struct RhoUse {
    pub hole: SourceSpan,
    pub name: String,
    pub theory: String,
    pub at: SourceSpan,
    pub channel: Option<String>,
}

impl RhoUse {
    pub fn refused_under_rule_4(&self) -> InterpreterError {
        not_a_rho_term(
            self.channel.as_deref().unwrap_or(NO_CHANNEL),
            &self.theory,
            &self.name,
            self.at,
        )
    }

    pub fn refused_under_rule_5(&self, channel: &str) -> InterpreterError {
        violation(
            5,
            channel,
            NO_CHANNEL,
            format!(
                "variable `{}` is bound to an element taken out of a term and is used inside \
                 the payload of a send on the untyped channel `{channel}`",
                self.name
            ),
            self.at,
        )
    }
}

fn not_a_rho_term(channel: &str, theory: &str, name: &str, at: SourceSpan) -> InterpreterError {
    violation(
        4,
        channel,
        theory,
        format!(
            "variable `{name}` is bound to a term of theory {theory} and is used where a rho term is required"
        ),
        at,
    )
}

#[derive(Clone, Default)]
pub struct Notes {
    pub term_holes: Vec<TermHole>,
    pub rho_uses: Vec<RhoUse>,
}

pub fn check_noting<'a>(proc: &AnnProc<'a>) -> Result<Notes, InterpreterError> {
    #[cfg(feature = "f1r3lang-ddl")]
    let defer = super::theory_check::is_active();
    #[cfg(not(feature = "f1r3lang-ddl"))]
    let defer = false;
    noting(proc, defer)
}

fn noting<'a>(proc: &AnnProc<'a>, defer: bool) -> Result<Notes, InterpreterError> {
    if !mentions_a_theory(proc) {
        return Ok(Notes::default());
    }
    let mut checker = Checker {
        scope: Vec::new(),
        here: proc.span,
        depth: 0,
        inner: Vec::new(),
        term_holes: std::cell::RefCell::new(Vec::new()),
        rho_uses: std::cell::RefCell::new(Vec::new()),
        defer,
    };
    checker.proc(proc, Mode::Code)?;
    Ok(Notes {
        term_holes: checker.term_holes.into_inner(),
        rho_uses: checker.rho_uses.into_inner(),
    })
}

thread_local! {
    static NOTES: std::cell::RefCell<Notes> = std::cell::RefCell::new(Notes::default());
    static SETTLED: std::cell::RefCell<Option<Vec<SourceSpan>>> =
        const { std::cell::RefCell::new(None) };
}

pub(super) fn carry_notes() -> Notes {
    NOTES.with(|cell| cell.borrow().clone())
}

pub(super) fn with_carried_notes<R>(notes: Notes, f: impl FnOnce() -> R) -> (R, Vec<SourceSpan>) {
    struct Restore(Option<(Notes, Option<Vec<SourceSpan>>)>);
    impl Drop for Restore {
        fn drop(&mut self) {
            if let Some((notes, settled)) = self.0.take() {
                NOTES.with(|cell| cell.replace(notes));
                SETTLED.with(|cell| cell.replace(settled));
            }
        }
    }
    let _restore = Restore(Some((
        NOTES.with(|cell| cell.replace(notes)),
        SETTLED.with(|cell| cell.replace(Some(Vec::new()))),
    )));
    let result = f();
    let settled = SETTLED.with(|cell| cell.take()).unwrap_or_default();
    (result, settled)
}

pub(super) fn settle_carried(holes: &[SourceSpan]) {
    if holes.is_empty() {
        return;
    }
    NOTES.with(|cell| {
        cell.borrow_mut()
            .rho_uses
            .retain(|used| !holes.contains(&used.hole))
    })
}

pub fn with_notes<R>(
    notes: Notes,
    unsettled_refuse: bool,
    f: impl FnOnce() -> Result<R, InterpreterError>,
) -> Result<R, InterpreterError> {
    struct Restore(Option<Notes>);
    impl Drop for Restore {
        fn drop(&mut self) {
            if let Some(previous) = self.0.take() {
                NOTES.with(|cell| cell.replace(previous));
            }
        }
    }
    let _restore = Restore(Some(NOTES.with(|cell| cell.replace(notes))));
    let done = f()?;
    match NOTES.with(|cell| cell.borrow().rho_uses.first().cloned()) {
        Some(used) if unsettled_refuse => Err(used.refused_under_rule_4()),
        _ => Ok(done),
    }
}

pub fn settle_rho_uses(
    hole: SourceSpan,
    mut verdict: impl FnMut(&RhoUse) -> Result<(), InterpreterError>,
) -> Result<(), InterpreterError> {
    SETTLED.with(|cell| {
        if let Some(settled) = cell.borrow_mut().as_mut() {
            settled.push(hole);
        }
    });
    let settled: Vec<RhoUse> = NOTES.with(|cell| {
        let mut notes = cell.borrow_mut();
        let (settled, kept) = std::mem::take(&mut notes.rho_uses)
            .into_iter()
            .partition(|used| used.hole == hole);
        notes.rho_uses = kept;
        settled
    });
    settled.iter().try_for_each(&mut verdict)
}

pub fn names_a_term_variable(span: SourceSpan, name: &str) -> bool {
    NOTES.with(|cell| {
        cell.borrow()
            .term_holes
            .iter()
            .any(|(at, hole)| *at == span && hole == name)
    })
}

/// Whether the program declares a typed channel or contains a term anywhere.
/// A loop over a work list, so its stack use does not grow with the program.
fn mentions_a_theory<'a>(proc: &AnnProc<'a>) -> bool {
    let mut pending = vec![*proc];
    while let Some(next) = pending.pop() {
        match next.proc {
            Proc::ForeignTerm(_) => return true,
            Proc::New { decls, .. } if decls.iter().any(|decl| decl.theory.is_some()) => {
                return true
            }
            other => {
                let mut parts = Parts::default();
                parts_of(other, &mut parts);
                for part in parts.in_order {
                    match part {
                        Part::Proc(proc) => pending.push(proc),
                        Part::Name(Name::Quote(quoted)) => pending.push(*quoted),
                        Part::Name(Name::NameVar(_)) | Part::Var(_) => {}
                    }
                }
            }
        }
    }
    false
}

/// The checker recurses once per level of the program. Past this many levels
/// it stops with the normalizer's own nesting error; the bound is the
/// normalizer's bound on its open calls.
const MAX_DEPTH: usize = 16 * MAX_NESTING_DEPTH;
const STACK_RED_ZONE: usize = 128 * 1024;
const STACK_GROW_SIZE: usize = 1024 * 1024;

struct Checker<'a> {
    /// Innermost binding last; lookup runs from the back, so an inner
    /// declaration hides an outer one of the same name.
    scope: Vec<(&'a str, Sort)>,
    /// The receive, contract or `let` being checked: the position reported
    /// for a pattern that has none of its own (a wildcard).
    here: SourceSpan,
    /// Open calls of `proc` and `pattern`.
    depth: usize,
    inner: Vec<&'a str>,
    term_holes: std::cell::RefCell<Vec<TermHole>>,
    rho_uses: std::cell::RefCell<Vec<RhoUse>>,
    defer: bool,
}

impl<'a> Checker<'a> {
    #[cfg(feature = "f1r3lang-ddl")]
    fn holds_a_condition(&self, guard: &AnnProc<'a>) -> bool {
        super::where_check::is_a_condition(guard, &|name| {
            matches!(self.sort_of(name), Sort::Term { .. })
        })
    }

    #[cfg(not(feature = "f1r3lang-ddl"))]
    fn holds_a_condition(&self, guard: &AnnProc<'a>) -> bool {
        match guard.proc {
            Proc::Modality(_) => true,
            Proc::BinaryExp {
                op: BinaryExpOp::Matches,
                left,
                ..
            } => match left.proc {
                Proc::ProcVar(Var::Id(id)) => matches!(self.sort_of(id.name), Sort::Term { .. }),
                _ => false,
            },
            Proc::BinaryExp {
                op: BinaryExpOp::And | BinaryExpOp::Or | BinaryExpOp::Implies,
                left,
                right,
            } => self.holds_a_condition(left) || self.holds_a_condition(right),
            Proc::UnaryExp {
                op: rholang_parser::ast::UnaryExpOp::Not,
                arg,
            } => self.holds_a_condition(arg),
            _ => false,
        }
    }

    fn reaches_a_theory(&self, proc: &AnnProc<'a>) -> bool {
        let named = |var: &Var<'a>| match var {
            Var::Id(id) => !matches!(self.sort_of(id.name), Sort::Rho),
            Var::Wildcard => false,
        };
        let mut pending = vec![*proc];
        while let Some(next) = pending.pop() {
            match next.proc {
                Proc::ForeignTerm(_) => return true,
                Proc::New { decls, .. } if decls.iter().any(|decl| decl.theory.is_some()) => {
                    return true
                }
                other => {
                    let mut parts = Parts::default();
                    parts_of(other, &mut parts);
                    for part in parts.in_order {
                        match part {
                            Part::Proc(proc) => pending.push(proc),
                            Part::Name(Name::Quote(quoted)) => pending.push(*quoted),
                            Part::Name(Name::NameVar(var)) => {
                                if named(var) {
                                    return true;
                                }
                            }
                            Part::Var(var) => {
                                if named(&var) {
                                    return true;
                                }
                            }
                        }
                    }
                }
            }
        }
        false
    }

    fn bound_from(&self, source: &AnnProc<'a>, bound: &mut [(&'a str, Sort)]) {
        if self.reaches_a_theory(source) {
            for (_, sort) in bound.iter_mut() {
                if matches!(sort, Sort::Rho) {
                    *sort = Sort::Reaching;
                }
            }
        }
    }

    fn sort_of(&self, name: &str) -> Sort {
        self.scope
            .iter()
            .rev()
            .find(|(bound, _)| *bound == name)
            .map(|(_, sort)| sort.clone())
            // Free variables and channels the program does not declare are
            // untyped.
            .unwrap_or(Sort::Rho)
    }

    /// A term, or a variable bound to one: its theory and, if known, type.
    fn as_term(&self, proc: &AnnProc<'a>) -> Option<(String, Option<String>)> {
        match proc.proc {
            Proc::ForeignTerm(term) => Some((
                term.selector.name.to_string(),
                Some(term.ty.path.to_string()),
            )),
            Proc::ProcVar(Var::Id(id)) => match self.sort_of(id.name) {
                Sort::Term { theory, ty, .. } => Some((theory, ty)),
                _ => None,
            },
            _ => None,
        }
    }

    /// A term in a position where terms are allowed: every hole must name a
    /// variable bound to a term of the same theory.
    fn holes_of_a_term_in_use(&self, term: &ForeignTerm<'a>) -> Checked {
        let theory = term.selector.name;
        top_is_a_constructor(term, 2)?;
        for hole in &term.holes {
            let name = hole_variable(term, hole)?;
            match self.sort_of(name) {
                Sort::Term { theory: bound, .. } if bound == theory => self
                    .term_holes
                    .borrow_mut()
                    .push((hole.span, name.to_string())),
                Sort::Term { theory: bound, .. } => {
                    return Err(violation(
                        4,
                        NO_CHANNEL,
                        theory,
                        format!(
                            "hole `{name}` of a {} term names a variable bound to a term of theory {bound}",
                            written(term)
                        ),
                        hole.span,
                    ))
                }
                Sort::Channel { path } => {
                    return Err(violation(
                        5,
                        name,
                        &path,
                        format!("typed channel `{name}` is used in a hole of a {} term", written(term)),
                        hole.span,
                    ))
                }
                Sort::Rho | Sort::Element => {}
                Sort::Reaching => {
                    return Err(violation(
                        5,
                        NO_CHANNEL,
                        theory,
                        format!(
                            "hole `{name}` of a {} term names a variable bound to a process that mentions a typed channel or a term",
                            written(term)
                        ),
                        hole.span,
                    ))
                }
            }
        }
        Ok(())
    }

    // ---- processes ----

    /// Check a process. A parallel composition of any width is taken apart
    /// in a loop, left to right, and adds no depth.
    fn proc(&mut self, proc: &AnnProc<'a>, mode: Mode<'_>) -> Checked {
        if let Proc::Par { .. } = proc.proc {
            let mut pending = vec![*proc];
            while let Some(next) = pending.pop() {
                match next.proc {
                    Proc::Par { left, right } => {
                        pending.push(*right);
                        pending.push(*left);
                    }
                    _ => self.proc(&next, mode)?,
                }
            }
            return Ok(());
        }
        self.descend(|checker| checker.proc_at(proc, mode))
    }

    /// One more level, on a stack that grows if it has to.
    fn descend(&mut self, step: impl FnOnce(&mut Self) -> Checked) -> Checked {
        if self.depth >= MAX_DEPTH {
            return Err(InterpreterError::NestingLimitExceeded {
                limit: MAX_NESTING_DEPTH,
            });
        }
        self.depth += 1;
        let outcome = stacker::maybe_grow(STACK_RED_ZONE, STACK_GROW_SIZE, || step(self));
        self.depth -= 1;
        outcome
    }

    fn proc_at(&mut self, proc: &AnnProc<'a>, mode: Mode<'_>) -> Checked {
        match proc.proc {
            Proc::ForeignTerm(term) => Err(match mode {
                Mode::Payload(channel) => violation(
                    1,
                    channel,
                    term.selector.name,
                    format!(
                        "a {} term is sent on the untyped channel `{channel}`",
                        written(term)
                    ),
                    proc.span,
                ),
                Mode::Code => violation(
                    4,
                    NO_CHANNEL,
                    term.selector.name,
                    format!(
                        "a {} term is used where a rho term is required",
                        written(term)
                    ),
                    proc.span,
                ),
            }),

            Proc::ProcVar(Var::Id(id)) => self.rho_use(id, proc.span, mode),
            Proc::VarRef { var, .. } => self.rho_use(var, proc.span, mode),

            Proc::Send {
                channel, inputs, ..
            } => self.send(channel, inputs, proc.span, mode),
            Proc::SendSync {
                channel,
                inputs,
                cont,
            } => {
                self.send(channel, inputs, proc.span, mode)?;
                match cont {
                    SyncSendCont::Empty => Ok(()),
                    SyncSendCont::NonEmpty(cont) => self.proc(cont, mode),
                }
            }

            Proc::ForComprehension { receipts, proc } => {
                let mark = self.scope.len();
                let outcome = (|| {
                    for receipt in receipts {
                        let mut bound = Vec::new();
                        for bind in &receipt.binds {
                            self.here = proc.span;
                            self.bind(bind, mode, &mut bound)?;
                        }
                        self.scope.extend(bound);
                        if let Some(guard) = &receipt.guard {
                            match guard.proc {
                                Proc::SignedTerm {
                                    proc: sealed, sig, ..
                                } if self.holds_a_condition(sealed) => {
                                    self.signature(sig, guard.span, mode)?;
                                    if has_hash(sig) {
                                        self.theory_free(vec![*sealed], None, UNDER_A_HASH)?;
                                    }
                                }
                                _ if self.holds_a_condition(guard) => {}
                                _ => self.proc(guard, mode)?,
                            }
                        }
                    }
                    self.proc(proc, mode)
                })();
                self.scope.truncate(mark);
                outcome
            }

            Proc::Select { branches } => {
                for branch in branches {
                    let mark = self.scope.len();
                    let outcome = (|| {
                        let mut bound = Vec::new();
                        for pattern in &branch.patterns {
                            self.here = proc.span;
                            self.receive(&pattern.lhs, &pattern.rhs, mode, &mut bound)?;
                        }
                        self.scope.extend(bound);
                        if let Some(guard) = &branch.guard {
                            self.proc(guard, mode)?;
                        }
                        self.proc(&branch.proc, mode)
                    })();
                    self.scope.truncate(mark);
                    outcome?;
                }
                Ok(())
            }

            Proc::Contract {
                name,
                formals,
                body,
            } => {
                let mark = self.scope.len();
                let outcome = (|| {
                    let mut bound = Vec::new();
                    self.here = proc.span;
                    self.receive_on(formals, name, mode, &mut bound)?;
                    self.scope.extend(bound);
                    self.proc(body, mode)
                })();
                self.scope.truncate(mark);
                outcome
            }

            Proc::Match { expression, cases } => {
                let target = match mode {
                    Mode::Code => self.as_term(expression),
                    // In a payload a term is refused wherever it stands.
                    Mode::Payload(_) => None,
                };
                match &target {
                    Some(_) => {
                        if let Proc::ForeignTerm(term) = expression.proc {
                            self.holes_of_a_term_in_use(term)?;
                        }
                    }
                    None => self.proc(expression, mode)?,
                }
                for case in cases {
                    let mark = self.scope.len();
                    let outcome = (|| {
                        let mut bound = Vec::new();
                        match &target {
                            Some((theory, _)) => match case.pattern.proc {
                                Proc::ForeignTerm(pattern) if pattern.selector.name == theory => {
                                    bind_holes(pattern, &mut bound)?
                                }
                                Proc::ForeignTerm(pattern) => {
                                    return Err(violation(
                                        3,
                                        NO_CHANNEL,
                                        theory,
                                        format!(
                                            "a term of theory {theory} is matched against a {} pattern",
                                            written(pattern)
                                        ),
                                        case.pattern.span,
                                    ))
                                }
                                _ => {
                                    return Err(violation(
                                        3,
                                        NO_CHANNEL,
                                        theory,
                                        format!(
                                            "a term of theory {theory} is matched against a pattern that is not a term pattern"
                                        ),
                                        case.pattern.span,
                                    ))
                                }
                            },
                            None => {
                                self.pattern(&case.pattern, NO_CHANNEL, mode, &mut bound)?;
                                self.bound_from(expression, &mut bound);
                            }
                        }
                        self.scope.extend(bound);
                        if let Some(guard) = &case.guard {
                            self.proc(guard, mode)?;
                        }
                        self.proc(&case.proc, mode)
                    })();
                    self.scope.truncate(mark);
                    outcome?;
                }
                Ok(())
            }

            Proc::Let {
                bindings,
                body,
                concurrent,
            } => {
                let mark = self.scope.len();
                let outcome = (|| {
                    let mut held = Vec::new();
                    for binding in bindings {
                        let mut bound = Vec::new();
                        self.here = proc.span;
                        self.let_binding(binding, mode, &mut bound)?;
                        if *concurrent {
                            held.extend(bound);
                        } else {
                            // `let x = a; y = b`: `b` sees `x`.
                            self.scope.extend(bound);
                        }
                    }
                    self.scope.extend(held);
                    self.proc(body, mode)
                })();
                self.scope.truncate(mark);
                outcome
            }

            Proc::New { decls, proc } => {
                let mark = self.scope.len();
                let outcome = (|| {
                    for decl in decls {
                        if let (Some(theory), Some(_)) = (&decl.theory, &decl.uri) {
                            return Err(violation(
                                6,
                                decl.id.name,
                                theory.path,
                                format!(
                                    "typed channel `{}` is also bound to a URI; a channel declared at a theory may not be",
                                    decl.id.name
                                ),
                                theory.span,
                            ));
                        }
                        match (&decl.theory, mode) {
                            (Some(theory), Mode::Payload(channel)) => {
                                return Err(violation(
                                    5,
                                    decl.id.name,
                                    theory.path,
                                    format!(
                                        "typed channel `{}` is declared inside the payload of a send on the untyped channel `{channel}`",
                                        decl.id.name
                                    ),
                                    theory.span,
                                ))
                            }
                            (Some(theory), Mode::Code) => self.scope.push((
                                decl.id.name,
                                Sort::Channel {
                                    path: theory.path.to_string(),
                                },
                            )),
                            (None, _) => self.scope.push((decl.id.name, Sort::Rho)),
                        }
                    }
                    self.proc(proc, mode)
                })();
                self.scope.truncate(mark);
                outcome
            }

            Proc::BinaryExp {
                op: BinaryExpOp::Eq | BinaryExpOp::Neq,
                left,
                right,
            } if matches!(mode, Mode::Code)
                && (self.as_term(left).is_some() || self.as_term(right).is_some())
                && !self.compares_a_hole_bound_variable_with_a_rho_value(left, right) =>
            {
                // `==` and `!=` take two terms, or variables bound to terms,
                // of one theory.
                for side in [left, right] {
                    if let Proc::ForeignTerm(term) = side.proc {
                        self.holes_of_a_term_in_use(term)?;
                    }
                }
                match (self.as_term(left), self.as_term(right)) {
                    (Some((l, _)), Some((r, _))) if l == r => Ok(()),
                    (Some((l, _)), Some((r, _))) => Err(violation(
                        4,
                        NO_CHANNEL,
                        &l,
                        format!("a term of theory {l} is compared with a term of theory {r}"),
                        right.span,
                    )),
                    (Some((theory, _)), None) => Err(violation(
                        4,
                        NO_CHANNEL,
                        &theory,
                        format!("a term of theory {theory} is compared with a rho term"),
                        right.span,
                    )),
                    (None, Some((theory, _))) => Err(violation(
                        4,
                        NO_CHANNEL,
                        &theory,
                        format!("a rho term is compared with a term of theory {theory}"),
                        left.span,
                    )),
                    (None, None) => unreachable!("guarded above"),
                }
            }

            Proc::Lambda { params, body } => {
                let mark = self.scope.len();
                let outcome = (|| {
                    for (_, ty) in params {
                        if let Some(ty) = ty {
                            self.proc(ty, mode)?;
                        }
                    }
                    self.scope
                        .extend(params.iter().map(|(id, _)| (id.name, Sort::Rho)));
                    self.proc(body, mode)
                })();
                self.scope.truncate(mark);
                outcome
            }
            Proc::Pi { params, codomain } => {
                let mark = self.scope.len();
                let outcome = (|| {
                    for (id, ty) in params {
                        self.proc(ty, mode)?;
                        self.scope.push((id.name, Sort::Rho));
                    }
                    self.proc(codomain, mode)
                })();
                self.scope.truncate(mark);
                outcome
            }
            Proc::Foreach {
                binds,
                where_cond,
                yield_name,
                proc: body,
            } => {
                let mark = self.scope.len();
                let outcome = (|| {
                    for (id, source) in binds {
                        self.proc(source, mode)?;
                        self.scope.push((id.name, Sort::Rho));
                    }
                    if let Some(cond) = where_cond {
                        self.proc(cond, mode)?;
                    }
                    self.rho_use(yield_name, proc.span, mode)?;
                    self.proc(body, mode)
                })();
                self.scope.truncate(mark);
                outcome
            }

            // A sealed process, which is also the form of a sealed guard, and
            // a stack: the seal is held to rule 8.
            Proc::SignedTerm {
                proc: sealed, sig, ..
            } => {
                self.proc(sealed, mode)?;
                self.signature(sig, proc.span, mode)?;
                // `{% P %}[# { Q }]` runs only when Q is P, and then names
                // its wallet by the whole of P: P is held to the seal's rule.
                if has_hash(sig) {
                    self.theory_free(vec![*sealed], None, UNDER_A_HASH)?;
                }
                Ok(())
            }
            Proc::TokenStack { stack } => stack
                .layers
                .iter()
                .try_for_each(|sig| self.signature(sig, proc.span, mode)),

            // Everything else binds nothing and gives a term no place to
            // stand: check each part as code (or payload) in turn.
            other => {
                let mut parts = Parts::default();
                parts_of(other, &mut parts);
                for part in parts.in_order {
                    match part {
                        Part::Proc(proc) => self.proc(&proc, mode)?,
                        Part::Name(name) => self.name_as_rho(name, proc.span, mode)?,
                        Part::Var(_) => {}
                    }
                }
                Ok(())
            }
        }
    }

    fn compares_a_hole_bound_variable_with_a_rho_value(
        &self,
        left: &AnnProc<'a>,
        right: &AnnProc<'a>,
    ) -> bool {
        let hole_bound = |side: &AnnProc<'a>| match side.proc {
            Proc::ProcVar(Var::Id(id)) => {
                matches!(self.sort_of(id.name), Sort::Term { hole: Some(_), .. })
            }
            _ => false,
        };
        let term = |side: &AnnProc<'a>| self.as_term(side).is_some();
        self.defer && ((hole_bound(left) && !term(right)) || (hole_bound(right) && !term(left)))
    }

    /// A variable used where a rho term or an untyped name is required.
    fn rho_use(&self, id: &Id<'a>, span: SourceSpan, mode: Mode<'_>) -> Checked {
        match self.sort_of(id.name) {
            Sort::Rho => Ok(()),
            Sort::Element => match mode {
                Mode::Code => Ok(()),
                Mode::Payload(channel) => Err(violation(
                    5,
                    channel,
                    NO_CHANNEL,
                    format!(
                        "variable `{}` is bound to an element taken out of a term and is used \
                         inside the payload of a send on the untyped channel `{channel}`",
                        id.name
                    ),
                    span,
                )),
            },
            Sort::Reaching => match mode {
                Mode::Code => Ok(()),
                Mode::Payload(channel) => Err(violation(
                    5,
                    channel,
                    NO_CHANNEL,
                    format!(
                        "variable `{}` is bound to a process that mentions a typed channel or a term and is used inside the payload of a send on the untyped channel `{channel}`",
                        id.name
                    ),
                    span,
                )),
            },
            Sort::Term {
                theory,
                hole: Some(hole),
                ..
            } if self.defer => {
                self.rho_uses.borrow_mut().push(RhoUse {
                    hole,
                    name: id.name.to_string(),
                    theory,
                    at: span,
                    channel: match mode {
                        Mode::Payload(channel) => Some(channel.to_string()),
                        Mode::Code => None,
                    },
                });
                Ok(())
            }
            Sort::Term { theory, .. } => Err(not_a_rho_term(
                match mode {
                    Mode::Payload(channel) => channel,
                    Mode::Code => NO_CHANNEL,
                },
                &theory,
                id.name,
                span,
            )),
            Sort::Channel { path } => Err(violation(
                5,
                id.name,
                &path,
                format!(
                    "typed channel `{}` is used as a value; it may only be sent on and received from",
                    id.name
                ),
                span,
            )),
        }
    }

    /// A name anywhere other than as the channel of a send or a receive:
    /// `*x`, a seal, a method argument.
    fn name_as_rho(&mut self, name: &Name<'a>, span: SourceSpan, mode: Mode<'_>) -> Checked {
        match name {
            Name::NameVar(Var::Wildcard) => Ok(()),
            Name::NameVar(Var::Id(id)) => self.rho_use(id, span, mode),
            Name::Quote(quoted) => self.proc(quoted, mode),
        }
    }

    /// A seal: `[..]` after a signed term, a bind or a guard, and a layer of
    /// a stack. It is checked as code, and then held to rule 8: nothing of a
    /// theory stands anywhere inside it, however correctly used. The wallet
    /// a seal names must not depend on a term (G-1), and a hashed seal
    /// `# { P }` names its wallet by the whole of `P`.
    fn signature(&mut self, sig: &Signature<'a>, span: SourceSpan, mode: Mode<'_>) -> Checked {
        self.signature_as(sig, span, mode)?;
        self.nothing_of_a_theory_in(sig, span)
    }

    /// Rule 8, by reading rather than by scope: a term, a typed declaration,
    /// or any identifier that outside the seal names a typed channel or a
    /// theory-typed variable. A seal that binds such a name again for itself
    /// is refused with the rest; that is the safe side. A loop over a work
    /// list, so its stack use does not grow with the seal.
    fn nothing_of_a_theory_in(&self, sig: &Signature<'a>, span: SourceSpan) -> Checked {
        let mut pending: Vec<AnnProc<'a>> = Vec::new();
        let mut layers = vec![sig];
        while let Some(layer) = layers.pop() {
            match layer {
                Signature::Ground(Name::NameVar(Var::Id(id))) => {
                    self.theory_free(Vec::new(), Some((id, span)), IN_A_SEAL)?
                }
                Signature::Ground(Name::NameVar(Var::Wildcard)) => {}
                Signature::Ground(Name::Quote(quoted)) => pending.push(*quoted),
                Signature::Hash(proc) => pending.push(*proc),
                Signature::Compound(left, right) | Signature::Transfer(left, right) => {
                    layers.push(left);
                    layers.push(right);
                }
            }
        }
        self.theory_free(pending, None, IN_A_SEAL)
    }

    /// The reading behind rule 8, over the processes in `pending` and one
    /// name beside them.
    fn theory_free(
        &self,
        mut pending: Vec<AnnProc<'a>>,
        name: Option<(&Id<'a>, SourceSpan)>,
        place: &str,
    ) -> Checked {
        let refused = |theory: &str, what: String, at: SourceSpan| {
            Err(violation(
                8,
                NO_CHANNEL,
                theory,
                format!("{what} stands {place}, and the wallet may not depend on a term"),
                at,
            ))
        };
        let named = |id: &Id<'a>, at: SourceSpan| match self.sort_of(id.name) {
            Sort::Rho | Sort::Reaching | Sort::Element => Ok(()),
            Sort::Term { theory, .. } => refused(
                &theory,
                format!("`{}`, a variable bound to a term of `{theory}`,", id.name),
                at,
            ),
            Sort::Channel { path } => refused(
                &path,
                format!("`{}`, a channel typed `{path}`,", id.name),
                at,
            ),
        };
        if let Some((id, at)) = name {
            named(id, at)?;
        }
        while let Some(next) = pending.pop() {
            match next.proc {
                Proc::ForeignTerm(term) => {
                    return refused(
                        term.selector.name,
                        format!("the term {}", written(term)),
                        next.span,
                    )
                }
                other => {
                    if let Proc::New { decls, .. } = other {
                        if let Some((decl, theory)) = decls
                            .iter()
                            .find_map(|decl| decl.theory.as_ref().map(|theory| (decl, theory)))
                        {
                            return refused(
                                theory.path,
                                format!("`{}`, a channel typed `{}`,", decl.id.name, theory.path),
                                theory.span,
                            );
                        }
                    }
                    let mut parts = Parts::default();
                    parts_of(other, &mut parts);
                    for part in parts.in_order {
                        match part {
                            Part::Proc(proc) => pending.push(proc),
                            Part::Name(Name::Quote(quoted)) => pending.push(*quoted),
                            Part::Name(Name::NameVar(Var::Id(id))) => named(id, at(id))?,
                            Part::Var(Var::Id(id)) => named(&id, at(&id))?,
                            Part::Name(Name::NameVar(Var::Wildcard)) | Part::Var(Var::Wildcard) => {
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn signature_as(&mut self, sig: &Signature<'a>, span: SourceSpan, mode: Mode<'_>) -> Checked {
        match sig {
            Signature::Ground(name) => self.name_as_rho(name, span, mode),
            Signature::Hash(proc) => self.proc(proc, mode),
            Signature::Compound(left, right) | Signature::Transfer(left, right) => {
                self.signature_as(left, span, mode)?;
                self.signature_as(right, span, mode)
            }
        }
    }

    // ---- sends ----

    fn subject(
        &mut self,
        name: &Name<'a>,
        span: SourceSpan,
        mode: Mode<'_>,
    ) -> Result<Subject, InterpreterError> {
        match name {
            Name::NameVar(Var::Wildcard) => Ok(Subject::Untyped {
                name: "_".to_string(),
            }),
            Name::NameVar(Var::Id(id)) => match self.sort_of(id.name) {
                Sort::Rho | Sort::Reaching | Sort::Element => Ok(Subject::Untyped {
                    name: id.name.to_string(),
                }),
                Sort::Channel { path } => match mode {
                    Mode::Code => Ok(Subject::Typed {
                        name: id.name.to_string(),
                        path,
                    }),
                    Mode::Payload(channel) => Err(violation(
                        5,
                        id.name,
                        &path,
                        format!(
                            "typed channel `{}` is mentioned inside the payload of a send on the untyped channel `{channel}`",
                            id.name
                        ),
                        span,
                    )),
                },
                Sort::Term { theory, .. } => Err(violation(
                    4,
                    NO_CHANNEL,
                    &theory,
                    format!(
                        "variable `{}` is bound to a term of theory {theory} and is used as a channel",
                        id.name
                    ),
                    span,
                )),
            },
            Name::Quote(quoted) => {
                self.proc(quoted, mode)?;
                Ok(Subject::Untyped {
                    name: match quoted.proc {
                        Proc::StringLiteral(text) => format!("@\"{text}\""),
                        _ => "@{...}".to_string(),
                    },
                })
            }
        }
    }

    fn send(
        &mut self,
        channel: &Name<'a>,
        inputs: &[AnnProc<'a>],
        span: SourceSpan,
        mode: Mode<'_>,
    ) -> Checked {
        match self.subject(channel, span, mode)? {
            Subject::Untyped { name } => {
                for input in inputs {
                    self.proc(input, Mode::Payload(&name))?;
                }
                Ok(())
            }
            Subject::Typed { name, path } => {
                for input in inputs {
                    self.argument_on_typed_channel(input, &name, &path)?;
                }
                Ok(())
            }
        }
    }

    fn argument_on_typed_channel(&self, input: &AnnProc<'a>, channel: &str, path: &str) -> Checked {
        let (theory, restriction) = split(path);
        match input.proc {
            Proc::ForeignTerm(term) => {
                if term.selector.name != theory {
                    return Err(violation(
                        2,
                        channel,
                        path,
                        format!(
                            "a {} term is sent on `{channel}`, which carries terms of theory {theory}",
                            written(term)
                        ),
                        input.span,
                    ));
                }
                if restriction.is_some_and(|ty| ty != term.ty.path) {
                    return Err(violation(
                        2,
                        channel,
                        path,
                        format!(
                            "a {} term is sent on `{channel}`, which carries terms of type {path} only",
                            written(term)
                        ),
                        input.span,
                    ));
                }
                self.holes_of_a_term_in_use(term)
            }
            Proc::ProcVar(Var::Id(id)) => match self.sort_of(id.name) {
                Sort::Term {
                    theory: bound, ty, ..
                } => {
                    if bound != theory {
                        Err(violation(
                            2,
                            channel,
                            path,
                            format!(
                                "variable `{}` is bound to a term of theory {bound} and is sent on `{channel}`, which carries terms of theory {theory}",
                                id.name
                            ),
                            input.span,
                        ))
                    } else if let (Some(wanted), Some(have)) = (restriction, ty.as_deref()) {
                        // A hole variable has no known type and is let
                        // through; a let-bound one carries its term's type.
                        if wanted == have {
                            Ok(())
                        } else {
                            Err(violation(
                                2,
                                channel,
                                path,
                                format!(
                                    "variable `{}` is bound to a {theory}:{have} term and is sent on `{channel}`, which carries terms of type {path} only",
                                    id.name
                                ),
                                input.span,
                            ))
                        }
                    } else {
                        Ok(())
                    }
                }
                Sort::Channel { path: sent } => Err(violation(
                    5,
                    id.name,
                    &sent,
                    format!("typed channel `{}` is sent on `{channel}`", id.name),
                    input.span,
                )),
                Sort::Rho | Sort::Reaching | Sort::Element => Err(violation(
                    4,
                    channel,
                    path,
                    format!(
                        "variable `{}` is not bound to a term of theory {theory} and is sent on `{channel}`, which carries terms of theory {theory}",
                        id.name
                    ),
                    input.span,
                )),
            },
            Proc::Eval {
                name: Name::NameVar(Var::Id(id)),
            } if matches!(self.sort_of(id.name), Sort::Channel { .. }) => {
                self.rho_use(id, input.span, Mode::Code)
            }
            _ => Err(violation(
                2,
                channel,
                path,
                format!(
                    "a rho term is sent on `{channel}`, which carries terms of theory {theory}"
                ),
                input.span,
            )),
        }
    }

    // ---- receives ----

    fn bind(
        &mut self,
        bind: &Bind<'a>,
        mode: Mode<'_>,
        bound: &mut Vec<(&'a str, Sort)>,
    ) -> Checked {
        match bind {
            Bind::Linear { lhs, rhs } => self.receive(lhs, rhs, mode, bound),
            Bind::Repeated { lhs, rhs } | Bind::Peek { lhs, rhs } => {
                self.receive_on(lhs, rhs, mode, bound)
            }
            Bind::Signed { lhs, rhs, sig } => {
                self.receive(lhs, rhs, mode, bound)?;
                self.signature(sig, names_span(lhs, self.here), mode)
            }
        }
    }

    fn receive(
        &mut self,
        lhs: &Names<'a>,
        source: &Source<'a>,
        mode: Mode<'_>,
        bound: &mut Vec<(&'a str, Sort)>,
    ) -> Checked {
        match source {
            Source::Simple { name } | Source::ReceiveSend { name } => {
                self.receive_on(lhs, name, mode, bound)
            }
            Source::SendReceive { name, inputs } => {
                // `x <- c!?(args)`: a send on `c` and a receive of the reply.
                self.send(name, inputs, names_span(lhs, self.here), mode)?;
                self.receive_on(lhs, name, mode, bound)
            }
        }
    }

    /// The patterns `lhs` of a receive on `channel`, each judged by that
    /// channel. Variables the patterns bind are added to `bound`.
    fn receive_on(
        &mut self,
        lhs: &Names<'a>,
        channel: &Name<'a>,
        mode: Mode<'_>,
        bound: &mut Vec<(&'a str, Sort)>,
    ) -> Checked {
        let span = names_span(lhs, self.here);
        match self.subject(channel, span, mode)? {
            Subject::Typed { name, path } => {
                let (theory, restriction) = split(&path);
                for pattern in &lhs.names {
                    let quoted = match pattern {
                        Name::Quote(quoted) => quoted,
                        Name::NameVar(var) => {
                            return Err(violation(
                                3,
                                &name,
                                &path,
                                format!(
                                    "a receive on `{name}` binds {}; on a typed channel every pattern must be a term pattern of theory {theory}",
                                    match var {
                                        Var::Wildcard => "a wildcard".to_string(),
                                        Var::Id(id) => format!("the bare variable `{}`", id.name),
                                    }
                                ),
                                match var {
                                    Var::Wildcard => span,
                                    Var::Id(id) => at(id),
                                },
                            ))
                        }
                    };
                    match quoted.proc {
                        Proc::ForeignTerm(term)
                            if term.selector.name == theory
                                && restriction.is_none_or(|ty| ty == term.ty.path) =>
                        {
                            bind_holes(term, bound)?
                        }
                        Proc::ForeignTerm(term) => {
                            return Err(violation(
                                3,
                                &name,
                                &path,
                                format!(
                                    "a receive on `{name}` has a {} pattern; the channel carries terms of {} {path}",
                                    written(term),
                                    if restriction.is_some() { "type" } else { "theory" },
                                ),
                                quoted.span,
                            ))
                        }
                        _ => {
                            return Err(violation(
                                3,
                                &name,
                                &path,
                                format!(
                                    "a receive on `{name}` has a pattern that is not a term pattern; the channel carries terms of theory {theory}"
                                ),
                                quoted.span,
                            ))
                        }
                    }
                }
                if lhs.remainder.is_some() {
                    return Err(violation(
                        3,
                        &name,
                        &path,
                        format!(
                            "a receive on `{name}` binds a remainder, which is not a term pattern"
                        ),
                        span,
                    ));
                }
                Ok(())
            }
            Subject::Untyped { name } => self.rho_names(lhs, &name, mode, bound),
        }
    }

    /// Patterns over rho terms: they bind rho variables and contain no term
    /// pattern.
    fn rho_names(
        &mut self,
        lhs: &Names<'a>,
        channel: &str,
        mode: Mode<'_>,
        bound: &mut Vec<(&'a str, Sort)>,
    ) -> Checked {
        for name in &lhs.names {
            match name {
                Name::NameVar(Var::Wildcard) => {}
                Name::NameVar(Var::Id(id)) => bound.push((id.name, Sort::Rho)),
                Name::Quote(quoted) => self.pattern(quoted, channel, mode, bound)?,
            }
        }
        if let Some(Var::Id(id)) = lhs.remainder {
            bound.push((id.name, Sort::Rho));
        }
        Ok(())
    }

    fn pattern(
        &mut self,
        pattern: &AnnProc<'a>,
        channel: &str,
        mode: Mode<'_>,
        bound: &mut Vec<(&'a str, Sort)>,
    ) -> Checked {
        if let Proc::Par { .. } = pattern.proc {
            let mut pending = vec![*pattern];
            while let Some(next) = pending.pop() {
                match next.proc {
                    Proc::Par { left, right } => {
                        pending.push(*right);
                        pending.push(*left);
                    }
                    _ => self.pattern(&next, channel, mode, bound)?,
                }
            }
            return Ok(());
        }
        self.descend(|checker| checker.pattern_at(pattern, channel, mode, bound))
    }

    fn pattern_at(
        &mut self,
        pattern: &AnnProc<'a>,
        channel: &str,
        mode: Mode<'_>,
        bound: &mut Vec<(&'a str, Sort)>,
    ) -> Checked {
        match pattern.proc {
            Proc::ForeignTerm(term) => Err(match mode {
                Mode::Payload(outer) => violation(
                    1,
                    outer,
                    term.selector.name,
                    format!(
                        "a {} term pattern stands inside the payload of a send on the untyped channel `{outer}`",
                        written(term)
                    ),
                    pattern.span,
                ),
                Mode::Code => violation(
                    3,
                    channel,
                    term.selector.name,
                    if channel == NO_CHANNEL {
                        format!("a {} term pattern is matched against a rho term", written(term))
                    } else {
                        format!(
                            "a {} term pattern is used in a receive on the untyped channel `{channel}`",
                            written(term)
                        )
                    },
                    pattern.span,
                ),
            }),
            Proc::ProcVar(Var::Id(id)) => {
                self.pattern_variable(id.name, bound);
                Ok(())
            }
            // `=x` and `=*x` refer to a variable in scope.
            Proc::VarRef { var, .. } => self.rho_use(var, pattern.span, mode),
            Proc::Eval {
                name: Name::NameVar(Var::Id(id)),
            } if self.inner.contains(&id.name) => Ok(()),
            Proc::New { decls, proc } => {
                let mark = self.inner.len();
                self.inner.extend(decls.iter().map(|decl| decl.id.name));
                let outcome = self.pattern(proc, channel, mode, bound);
                self.inner.truncate(mark);
                outcome
            }
            Proc::ForComprehension { receipts, proc } => {
                let mark = self.inner.len();
                let outcome = (|| {
                    for receipt in receipts {
                        let mut locals = Vec::new();
                        for bind in &receipt.binds {
                            match bind {
                                Bind::Linear { lhs, rhs } => {
                                    self.pattern_source(rhs, channel, mode, bound)?;
                                    self.inner_names(lhs, channel, mode, &mut locals)?;
                                }
                                Bind::Repeated { lhs, rhs } | Bind::Peek { lhs, rhs } => {
                                    self.pattern_name(rhs, channel, mode, bound)?;
                                    self.inner_names(lhs, channel, mode, &mut locals)?;
                                }
                                Bind::Signed { lhs, rhs, sig } => {
                                    self.pattern_source(rhs, channel, mode, bound)?;
                                    self.pattern_signature(sig, channel, mode, bound)?;
                                    self.inner_names(lhs, channel, mode, &mut locals)?;
                                }
                            }
                        }
                        self.inner.extend(locals);
                        if let Some(guard) = &receipt.guard {
                            self.pattern(guard, channel, mode, bound)?;
                        }
                    }
                    self.pattern(proc, channel, mode, bound)
                })();
                self.inner.truncate(mark);
                outcome
            }
            Proc::Select { branches } => {
                for branch in branches {
                    let mark = self.inner.len();
                    let outcome = (|| {
                        let mut locals = Vec::new();
                        for receive in &branch.patterns {
                            self.pattern_source(&receive.rhs, channel, mode, bound)?;
                            self.inner_names(&receive.lhs, channel, mode, &mut locals)?;
                        }
                        self.inner.extend(locals);
                        if let Some(guard) = &branch.guard {
                            self.pattern(guard, channel, mode, bound)?;
                        }
                        self.pattern(&branch.proc, channel, mode, bound)
                    })();
                    self.inner.truncate(mark);
                    outcome?;
                }
                Ok(())
            }
            Proc::Contract {
                name,
                formals,
                body,
            } => {
                self.pattern_name(name, channel, mode, bound)?;
                let mut locals = Vec::new();
                self.inner_names(formals, channel, mode, &mut locals)?;
                let mark = self.inner.len();
                self.inner.extend(locals);
                let outcome = self.pattern(body, channel, mode, bound);
                self.inner.truncate(mark);
                outcome
            }
            Proc::Match { expression, cases } => {
                self.pattern(expression, channel, mode, bound)?;
                for case in cases {
                    let locals = self.inner_pattern(&case.pattern, channel, mode)?;
                    let mark = self.inner.len();
                    self.inner.extend(locals);
                    let outcome = (|| {
                        if let Some(guard) = &case.guard {
                            self.pattern(guard, channel, mode, bound)?;
                        }
                        self.pattern(&case.proc, channel, mode, bound)
                    })();
                    self.inner.truncate(mark);
                    outcome?;
                }
                Ok(())
            }
            Proc::Let {
                bindings,
                body,
                concurrent,
            } => {
                let mark = self.inner.len();
                let outcome = (|| {
                    let mut held = Vec::new();
                    for binding in bindings {
                        for value in &binding.rhs {
                            self.pattern(value, channel, mode, bound)?;
                        }
                        let mut locals = Vec::new();
                        self.inner_names(&binding.lhs, channel, mode, &mut locals)?;
                        if *concurrent {
                            held.extend(locals);
                        } else {
                            self.inner.extend(locals);
                        }
                    }
                    self.inner.extend(held);
                    self.pattern(body, channel, mode, bound)
                })();
                self.inner.truncate(mark);
                outcome
            }
            Proc::Lambda { params, body } => {
                for (_, ty) in params {
                    if let Some(ty) = ty {
                        self.pattern(ty, channel, mode, bound)?;
                    }
                }
                let mark = self.inner.len();
                self.inner.extend(params.iter().map(|(id, _)| id.name));
                let outcome = self.pattern(body, channel, mode, bound);
                self.inner.truncate(mark);
                outcome
            }
            Proc::Pi { params, codomain } => {
                let mark = self.inner.len();
                let outcome = (|| {
                    for (id, ty) in params {
                        self.pattern(ty, channel, mode, bound)?;
                        self.inner.push(id.name);
                    }
                    self.pattern(codomain, channel, mode, bound)
                })();
                self.inner.truncate(mark);
                outcome
            }
            Proc::Foreach {
                binds,
                where_cond,
                yield_name,
                proc: body,
            } => {
                let mark = self.inner.len();
                let outcome = (|| {
                    for (id, source) in binds {
                        self.pattern(source, channel, mode, bound)?;
                        self.inner.push(id.name);
                    }
                    if let Some(cond) = where_cond {
                        self.pattern(cond, channel, mode, bound)?;
                    }
                    self.pattern_variable(yield_name.name, bound);
                    self.pattern(body, channel, mode, bound)
                })();
                self.inner.truncate(mark);
                outcome
            }
            Proc::Eval {
                name: Name::NameVar(Var::Id(id)),
            } => match self.sort_of(id.name) {
                // `@{*s}` with `s` a typed channel in scope.
                Sort::Channel { .. } => self.rho_use(id, pattern.span, mode),
                _ => {
                    bound.push((id.name, Sort::Rho));
                    Ok(())
                }
            },
            other => {
                let mut parts = Parts::default();
                parts_of(other, &mut parts);
                for part in parts.in_order {
                    match part {
                        Part::Proc(proc) => self.pattern(&proc, channel, mode, bound)?,
                        Part::Name(Name::Quote(quoted)) => {
                            self.pattern(quoted, channel, mode, bound)?
                        }
                        Part::Name(Name::NameVar(Var::Id(id))) => {
                            self.pattern_variable(id.name, bound)
                        }
                        Part::Var(Var::Id(id)) => self.pattern_variable(id.name, bound),
                        Part::Name(Name::NameVar(Var::Wildcard)) | Part::Var(Var::Wildcard) => {}
                    }
                }
                Ok(())
            }
        }
    }

    fn pattern_variable(&self, name: &'a str, bound: &mut Vec<(&'a str, Sort)>) {
        if !self.inner.contains(&name) {
            bound.push((name, Sort::Rho));
        }
    }

    fn pattern_name(
        &mut self,
        name: &Name<'a>,
        channel: &str,
        mode: Mode<'_>,
        bound: &mut Vec<(&'a str, Sort)>,
    ) -> Checked {
        match name {
            Name::NameVar(Var::Wildcard) => Ok(()),
            Name::NameVar(Var::Id(id)) => {
                self.pattern_variable(id.name, bound);
                Ok(())
            }
            Name::Quote(quoted) => self.pattern(quoted, channel, mode, bound),
        }
    }

    fn pattern_source(
        &mut self,
        source: &Source<'a>,
        channel: &str,
        mode: Mode<'_>,
        bound: &mut Vec<(&'a str, Sort)>,
    ) -> Checked {
        match source {
            Source::Simple { name } | Source::ReceiveSend { name } => {
                self.pattern_name(name, channel, mode, bound)
            }
            Source::SendReceive { name, inputs } => {
                self.pattern_name(name, channel, mode, bound)?;
                inputs
                    .iter()
                    .try_for_each(|input| self.pattern(input, channel, mode, bound))
            }
        }
    }

    fn pattern_signature(
        &mut self,
        sig: &Signature<'a>,
        channel: &str,
        mode: Mode<'_>,
        bound: &mut Vec<(&'a str, Sort)>,
    ) -> Checked {
        match sig {
            Signature::Ground(name) => self.pattern_name(name, channel, mode, bound),
            Signature::Hash(proc) => self.pattern(proc, channel, mode, bound),
            Signature::Compound(left, right) | Signature::Transfer(left, right) => {
                self.pattern_signature(left, channel, mode, bound)?;
                self.pattern_signature(right, channel, mode, bound)
            }
        }
    }

    fn inner_pattern(
        &mut self,
        pattern: &AnnProc<'a>,
        channel: &str,
        mode: Mode<'_>,
    ) -> Result<Vec<&'a str>, InterpreterError> {
        let outer = std::mem::take(&mut self.inner);
        let mut bound = Vec::new();
        let outcome = self.pattern(pattern, channel, mode, &mut bound);
        self.inner = outer;
        outcome.map(|()| bound.into_iter().map(|(name, _)| name).collect())
    }

    fn inner_names(
        &mut self,
        lhs: &Names<'a>,
        channel: &str,
        mode: Mode<'_>,
        locals: &mut Vec<&'a str>,
    ) -> Checked {
        for name in &lhs.names {
            match name {
                Name::NameVar(Var::Wildcard) => {}
                Name::NameVar(Var::Id(id)) => locals.push(id.name),
                Name::Quote(quoted) => locals.extend(self.inner_pattern(quoted, channel, mode)?),
            }
        }
        if let Some(Var::Id(id)) = lhs.remainder {
            locals.push(id.name);
        }
        Ok(())
    }

    // ---- let ----

    fn let_binding(
        &mut self,
        binding: &LetBinding<'a>,
        mode: Mode<'_>,
        bound: &mut Vec<(&'a str, Sort)>,
    ) -> Checked {
        let paired =
            binding.lhs.names.len() == binding.rhs.len() && binding.lhs.remainder.is_none();
        if !paired {
            for value in &binding.rhs {
                self.proc(value, mode)?;
            }
            let first = bound.len();
            self.rho_names(&binding.lhs, NO_CHANNEL, mode, bound)?;
            for value in &binding.rhs {
                self.bound_from(value, &mut bound[first..]);
            }
            return Ok(());
        }
        for (name, value) in binding.lhs.names.iter().zip(&binding.rhs) {
            let term = match mode {
                Mode::Code => self.as_term(value),
                Mode::Payload(_) => None,
            };
            let Some((theory, ty)) = term else {
                self.proc(value, mode)?;
                let first = bound.len();
                match name {
                    Name::NameVar(Var::Wildcard) => {}
                    Name::NameVar(Var::Id(id)) => bound.push((id.name, Sort::Rho)),
                    Name::Quote(quoted) => self.pattern(quoted, NO_CHANNEL, mode, bound)?,
                }
                self.bound_from(value, &mut bound[first..]);
                continue;
            };
            if let Proc::ForeignTerm(term) = value.proc {
                self.holes_of_a_term_in_use(term)?;
            }
            // `let t = term`: `t` is theory-typed, with the term's type.
            let variable = match name {
                Name::NameVar(var) => Some(*var),
                Name::Quote(quoted) => match quoted.proc {
                    Proc::ProcVar(var) => Some(*var),
                    _ => None,
                },
            };
            match (variable, name) {
                (Some(Var::Wildcard), _) => {}
                (Some(Var::Id(id)), _) => bound.push((
                    id.name,
                    Sort::Term {
                        theory: theory.clone(),
                        ty: ty.clone(),
                        hole: None,
                    },
                )),
                (None, Name::Quote(quoted)) => match quoted.proc {
                    Proc::ForeignTerm(pattern) if pattern.selector.name == theory => {
                        bind_holes(pattern, bound)?
                    }
                    _ => {
                        return Err(violation(
                            3,
                            NO_CHANNEL,
                            &theory,
                            format!(
                                "a term of theory {theory} is bound by `let` to a pattern that is not a term pattern of that theory"
                            ),
                            quoted.span,
                        ))
                    }
                },
                (None, Name::NameVar(_)) => unreachable!("a name variable is a variable"),
            }
        }
        Ok(())
    }
}

/// The variables a term pattern binds: one per hole, of the term's theory
/// and of no known type within it.
pub fn hole_parts(written: &str) -> (&str, Option<&str>) {
    match written.split_once(':') {
        Some((name, sort)) => (name.trim(), Some(sort.trim())),
        None => (written.trim(), None),
    }
}

pub const GROUND_SORTS: [&str; 23] = [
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
    "List",
    "Tuple",
    "Set",
    "Map",
    "PathMap",
    "Zipper",
    "F1r3langProc",
    "F1r3langTerm",
];

fn top_is_a_constructor(term: &ForeignTerm<'_>, rule: u8) -> Checked {
    let theory = term.selector.name;
    let sort = term.ty.path;
    if GROUND_SORTS.contains(&sort) {
        return Err(violation(
            rule,
            NO_CHANNEL,
            theory,
            format!(
                "{theory}:{sort} names the ground sort {sort}; the top of a term on a typed \
                 channel must be a constructor of {theory}"
            ),
            term.body_span,
        ));
    }
    Ok(())
}

fn bind_holes<'a>(term: &ForeignTerm<'a>, bound: &mut Vec<(&'a str, Sort)>) -> Checked {
    top_is_a_constructor(term, 4)?;
    for hole in &term.holes {
        let sort = match hole_parts(hole.name).1 {
            Some(ELEMENT_SORT | "List" | "Tuple" | "Set" | "Map" | "PathMap" | "Zipper") => {
                Sort::Element
            }
            Some(written) if GROUND_SORTS.contains(&written) => Sort::Rho,
            _ => Sort::Term {
                theory: term.selector.name.to_string(),
                ty: None,
                hole: Some(hole.span),
            },
        };
        bound.push((hole_variable(term, hole)?, sort));
    }
    Ok(())
}

const ELEMENT_SORT: &str = "F1r3langTerm";

/// The variable a hole names. A hole holds one Rholang identifier and
/// nothing else; spaces around it are allowed.
fn hole_variable<'a>(
    term: &ForeignTerm<'a>,
    hole: &rholang_parser::ast::ForeignTermHole<'a>,
) -> Result<&'a str, InterpreterError> {
    let (name, sort) = hole_parts(hole.name);
    let rest_ok = |chars: std::str::Chars<'_>| {
        chars
            .clone()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '\'')
    };
    let sort_ok = sort.is_none_or(|sort| {
        let mut chars = sort.chars();
        chars
            .next()
            .is_some_and(|first| first.is_ascii_alphabetic())
            && rest_ok(chars)
    });
    let mut chars = name.chars();
    // The parser's `var`: a letter then identifier characters, or an
    // underscore followed by at least one.
    let is_identifier = match chars.next() {
        Some(first) if first.is_ascii_alphabetic() => rest_ok(chars),
        Some('_') => chars.clone().next().is_some() && rest_ok(chars),
        _ => false,
    };
    if is_identifier && sort_ok {
        Ok(name)
    } else {
        Err(violation(
            7,
            NO_CHANNEL,
            term.selector.name,
            format!(
                "hole `${{{}}}` of a {} term is not a single identifier, or one with its sort, \
                 `${{x:Sort}}`",
                hole.name,
                written(term)
            ),
            hole.span,
        ))
    }
}

fn names_span(names: &Names<'_>, otherwise: SourceSpan) -> SourceSpan {
    let of = |name: &Name<'_>| match name {
        Name::NameVar(Var::Id(id)) => Some(at(id)),
        Name::Quote(quoted) => Some(quoted.span),
        Name::NameVar(Var::Wildcard) => None,
    };
    names.names.iter().find_map(of).unwrap_or(otherwise)
}

// ---- the direct parts of a process, in source order ----

enum Part<'a> {
    Proc(AnnProc<'a>),
    Name(&'a Name<'a>),
    Var(Var<'a>),
}

#[derive(Default)]
struct Parts<'a> {
    in_order: Vec<Part<'a>>,
}

impl<'a> Parts<'a> {
    fn proc(&mut self, proc: &AnnProc<'a>) {
        self.in_order.push(Part::Proc(*proc));
    }
    fn procs(&mut self, procs: &[AnnProc<'a>]) {
        procs.iter().for_each(|proc| self.proc(proc));
    }
    fn name(&mut self, name: &'a Name<'a>) {
        self.in_order.push(Part::Name(name));
    }
    fn names(&mut self, names: &'a Names<'a>) {
        names.names.iter().for_each(|name| self.name(name));
        self.var(names.remainder);
    }
    fn var(&mut self, var: Option<Var<'a>>) {
        if let Some(var) = var {
            self.in_order.push(Part::Var(var));
        }
    }
    fn id(&mut self, id: &Id<'a>) {
        self.in_order.push(Part::Var(Var::Id(*id)));
    }
    fn signature(&mut self, sig: &'a Signature<'a>) {
        match sig {
            Signature::Ground(name) => self.name(name),
            Signature::Hash(proc) => self.proc(proc),
            Signature::Compound(left, right) | Signature::Transfer(left, right) => {
                self.signature(left);
                self.signature(right);
            }
        }
    }
    fn source(&mut self, source: &'a Source<'a>) {
        match source {
            Source::Simple { name } | Source::ReceiveSend { name } => self.name(name),
            Source::SendReceive { name, inputs } => {
                self.name(name);
                self.procs(inputs);
            }
        }
    }
}

/// Every direct part of `proc`. Exhaustive, so a new kind of process cannot
/// be added to the parser without this pass being told how to walk it.
fn parts_of<'a>(proc: &'a Proc<'a>, parts: &mut Parts<'a>) {
    match proc {
        Proc::Nil
        | Proc::Unit
        | Proc::BoolLiteral(_)
        | Proc::LongLiteral(_)
        | Proc::SignedIntLiteral { .. }
        | Proc::UnsignedIntLiteral { .. }
        | Proc::BigIntLiteral(_)
        | Proc::BigRatLiteral(_)
        | Proc::FloatLiteral { .. }
        | Proc::FixedPointLiteral { .. }
        | Proc::StringLiteral(_)
        | Proc::UriLiteral(_)
        | Proc::SimpleType(_)
        | Proc::ForeignTerm(_)
        | Proc::Bad => {}
        Proc::ProcVar(var) => parts.var(Some(*var)),
        Proc::VarRef { var, .. } => parts.id(var),
        Proc::Collection(collection) => match collection {
            Collection::Tuple(elements) => parts.procs(elements),
            Collection::List {
                elements,
                remainder,
            }
            | Collection::Set {
                elements,
                remainder,
            }
            | Collection::PathMap {
                elements,
                remainder,
            } => {
                parts.procs(elements);
                parts.var(*remainder);
            }
            Collection::Map {
                elements,
                remainder,
            } => {
                for (key, value) in elements {
                    parts.proc(key);
                    parts.proc(value);
                }
                parts.var(*remainder);
            }
        },
        Proc::Par { left, right } => {
            parts.proc(left);
            parts.proc(right);
        }
        Proc::IfThenElse {
            condition,
            if_true,
            if_false,
        } => {
            parts.proc(condition);
            parts.proc(if_true);
            if let Some(if_false) = if_false {
                parts.proc(if_false);
            }
        }
        Proc::Send {
            channel, inputs, ..
        } => {
            parts.name(channel);
            parts.procs(inputs);
        }
        Proc::SendSync {
            channel,
            inputs,
            cont,
        } => {
            parts.name(channel);
            parts.procs(inputs);
            if let SyncSendCont::NonEmpty(cont) = cont {
                parts.proc(cont);
            }
        }
        Proc::ForComprehension { receipts, proc } => {
            for receipt in receipts {
                for bind in &receipt.binds {
                    match bind {
                        Bind::Linear { lhs, rhs } => {
                            parts.names(lhs);
                            parts.source(rhs);
                        }
                        Bind::Repeated { lhs, rhs } | Bind::Peek { lhs, rhs } => {
                            parts.names(lhs);
                            parts.name(rhs);
                        }
                        Bind::Signed { lhs, rhs, sig } => {
                            parts.names(lhs);
                            parts.source(rhs);
                            parts.signature(sig);
                        }
                    }
                }
                if let Some(guard) = &receipt.guard {
                    parts.proc(guard);
                }
            }
            parts.proc(proc);
        }
        Proc::Match { expression, cases } => {
            parts.proc(expression);
            for case in cases {
                parts.proc(&case.pattern);
                if let Some(guard) = &case.guard {
                    parts.proc(guard);
                }
                parts.proc(&case.proc);
            }
        }
        Proc::Select { branches } => {
            for branch in branches {
                for pattern in &branch.patterns {
                    parts.names(&pattern.lhs);
                    parts.source(&pattern.rhs);
                }
                if let Some(guard) = &branch.guard {
                    parts.proc(guard);
                }
                parts.proc(&branch.proc);
            }
        }
        Proc::Bundle { proc, .. } => parts.proc(proc),
        Proc::Let { bindings, body, .. } => {
            for binding in bindings {
                parts.names(&binding.lhs);
                parts.procs(&binding.rhs);
            }
            parts.proc(body);
        }
        Proc::New { decls, proc } => {
            decls.iter().for_each(|decl| parts.id(&decl.id));
            parts.proc(proc);
        }
        Proc::Contract {
            name,
            formals,
            body,
        } => {
            parts.name(name);
            parts.names(formals);
            parts.proc(body);
        }
        Proc::Eval { name } => parts.name(name),
        Proc::Method { receiver, args, .. } => {
            parts.proc(receiver);
            parts.procs(args);
        }
        Proc::UnaryExp { arg, .. } => parts.proc(arg),
        Proc::Modality(modality) => parts.proc(&modality.body),
        Proc::BinaryExp { left, right, .. } => {
            parts.proc(left);
            parts.proc(right);
        }
        Proc::SignedTerm { proc, sig, .. } => {
            parts.proc(proc);
            parts.signature(sig);
        }
        Proc::TokenStack { stack } => stack.layers.iter().for_each(|sig| parts.signature(sig)),
        Proc::FixedPointPattern { scale } => {
            if let Some(scale) = scale {
                parts.proc(scale);
            }
        }
        Proc::Lambda { params, body } => {
            for (id, ty) in params {
                parts.id(id);
                if let Some(ty) = ty {
                    parts.proc(ty);
                }
            }
            parts.proc(body);
        }
        Proc::App { fun, args } => {
            parts.proc(fun);
            parts.procs(args);
        }
        Proc::Pi { params, codomain } => {
            for (id, ty) in params {
                parts.id(id);
                parts.proc(ty);
            }
            parts.proc(codomain);
        }
        Proc::Foreach {
            binds,
            where_cond,
            yield_name,
            proc,
        } => {
            for (id, source) in binds {
                parts.id(id);
                parts.proc(source);
            }
            if let Some(cond) = where_cond {
                parts.proc(cond);
            }
            parts.id(yield_name);
            parts.proc(proc);
        }
    }
}

#[cfg(test)]
mod tests {
    use rholang_parser::ast::{Branch, SelectPattern};
    use rholang_parser::RholangParser;

    use super::*;

    /// The parser does not build `select` yet (it stops with "not
    /// implemented"), so no source text reaches the check's `Select` arm.
    /// These tests build the `select` by hand: `source` is
    /// `new ... in { for(A) { P } | for(B) { Q } }`, and each `for` becomes
    /// one branch `A => P` of a single `select` under the same `new`.
    fn rule_for_select(source: &str) -> Option<(u8, String, String)> {
        let parser = RholangParser::new();
        let procs = match parser.parse(source) {
            validated::Validated::Good(procs) => procs,
            validated::Validated::Fail(_) => panic!("`{source}` does not parse"),
        };
        let top = procs[0];
        let Proc::New { decls, proc: body } = top.proc else {
            panic!("`{source}` is not a `new`");
        };
        let mut receives = Vec::new();
        let mut pending = vec![*body];
        while let Some(next) = pending.pop() {
            match next.proc {
                Proc::Par { left, right } => {
                    pending.push(*right);
                    pending.push(*left);
                }
                Proc::ForComprehension { receipts, proc } => receives.push((receipts, *proc)),
                other => panic!("not a receive: {other:?}"),
            }
        }
        let branches = receives
            .into_iter()
            .map(|(receipts, proc)| Branch {
                patterns: receipts[0]
                    .binds
                    .iter()
                    .map(|bind| match bind {
                        Bind::Linear { lhs, rhs } => SelectPattern {
                            lhs: lhs.clone(),
                            rhs: rhs.clone(),
                        },
                        other => panic!("a select branch takes linear binds: {other:?}"),
                    })
                    .collect(),
                guard: receipts[0].guard,
                proc,
            })
            .collect();
        let select = Proc::Select { branches };
        let program = Proc::New {
            decls: decls.clone(),
            proc: AnnProc {
                proc: &select,
                span: body.span,
            },
        };
        let program = AnnProc {
            proc: &program,
            span: top.span,
        };
        match check(&program) {
            Ok(()) => None,
            Err(InterpreterError::SortError {
                rule,
                channel,
                theory,
                ..
            }) => Some((rule, channel, theory)),
            Err(other) => panic!("unexpected error: {other:?}"),
        }
    }

    fn rejected(source: &str) -> (u8, String, String) {
        rule_for_select(source).unwrap_or_else(|| panic!("`{source}` should be rejected"))
    }

    #[test]
    fn a_select_branch_is_judged_by_its_channel() {
        assert_eq!(
            rule_for_select(
                "new s : T, c in { for(@T:X`${h}` <- s) { s!(h) } | for(@x <- c) { c!(x) } }"
            ),
            None
        );
        assert_eq!(
            rule_for_select("new s : T in { for(@T:X`${h}` <- s where h == T:X`a`) { s!(h) } }"),
            None
        );
        // a pattern of the wrong kind on either sort of channel
        assert_eq!(
            rejected("new s : T, c in { for(@x <- c) { Nil } | for(x <- s) { Nil } }"),
            (3, "s".to_string(), "T".to_string())
        );
        assert_eq!(
            rejected("new s : T, c in { for(@T:X`${h}` <- c) { Nil } }"),
            (3, "c".to_string(), "T".to_string())
        );
    }

    #[test]
    fn a_select_branch_body_is_checked_with_the_branchs_bindings_in_scope() {
        assert_eq!(
            rejected("new s : T, c in { for(@T:X`${h}` <- s) { c!(h) } }").0,
            4
        );
        assert_eq!(rejected("new s : T, c in { for(@x <- c) { s!(x) } }").0, 4);
        assert_eq!(rejected("new s : T, c in { for(@x <- c) { c!(*s) } }").0, 5);
        assert_eq!(
            rejected("new s : T, c in { for(@{for(s <- @Nil) { Nil }} <- c) { s!(42) } }"),
            (2, "s".to_string(), "T".to_string())
        );
        // a binding of one branch does not reach the next
        assert_eq!(
            rejected("new s : T, c in { for(@T:X`${h}` <- s) { Nil } | for(@h <- c) { s!(h) } }").0,
            4
        );
    }
}
