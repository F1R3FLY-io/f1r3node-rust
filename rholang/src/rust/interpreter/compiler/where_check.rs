use std::cell::RefCell;

use models::rhoapi::Par;
use rholang_parser::ast::{AnnProc, BinaryExpOp, Proc, UnaryExpOp, Var};
use rholang_parser::cond::{where_condition, Cond, CondKind, Matches, PieceKind, Template};
use rholang_parser::{RholangParser, SourcePos, SourceSpan};

use super::theory_check::{self, TermVariable};
use crate::rust::interpreter::errors::InterpreterError;
use crate::rust::interpreter::f1r3lang_ground::FormulaKind;
use crate::rust::interpreter::f1r3lang_oslf::{
    lower_where, reaching_back, BoundVariable, Span, MIXED_GUARD, SurfaceCondition, SurfaceMatches,
    SurfacePiece,
    SurfaceTemplate, WhereTheory,
};

const NO_TYPE: &str = "";

thread_local! {
    static LOWERED: RefCell<Option<(usize, Par)>> = const { RefCell::new(None) };
}

fn address(proc: &AnnProc<'_>) -> usize {
    std::ptr::from_ref(proc.proc) as usize
}

pub fn with_lowered<R>(condition: &AnnProc<'_>, lowered: Par, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<Option<(usize, Par)>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            if let Some(previous) = self.0.take() {
                LOWERED.with(|cell| cell.replace(previous));
            }
        }
    }
    let _restore = Restore(Some(
        LOWERED.with(|cell| cell.replace(Some((address(condition), lowered)))),
    ));
    f()
}

pub(super) fn a_condition_is_lowered() -> bool {
    LOWERED.with(|cell| cell.borrow().is_some())
}

pub fn lowered_for(proc: &AnnProc<'_>) -> Option<Par> {
    LOWERED.with(|cell| match cell.borrow().as_ref() {
        Some((at, lowered)) if *at == address(proc) => Some(lowered.clone()),
        _ => None,
    })
}

pub fn under_a_membrane<'a, 'p>(
    guard: &'p AnnProc<'a>,
    received: &[TermVariable],
    earlier: &[(TermVariable, Par)],
) -> Option<&'p AnnProc<'a>> {
    let variables = in_scope(received, earlier);
    match guard.proc {
        Proc::SignedTerm { proc: inner, .. } if holds_a_condition(inner, &variables) => Some(inner),
        _ => None,
    }
}

fn subjects<'a>(proc: &AnnProc<'a>, found: &mut Vec<&'a str>) {
    match proc.proc {
        Proc::BinaryExp {
            op: BinaryExpOp::Matches,
            ..
        } => found.extend(subject_of(proc)),
        Proc::BinaryExp {
            op: BinaryExpOp::And | BinaryExpOp::Or | BinaryExpOp::Implies,
            left,
            right,
        } => {
            subjects(left, found);
            subjects(right, found);
        }
        Proc::UnaryExp {
            op: UnaryExpOp::Not,
            arg,
        } => subjects(arg, found),
        _ => {}
    }
}

fn kind_of(proc: &AnnProc<'_>, variables: &[TermVariable]) -> Option<FormulaKind> {
    let sort = match proc.proc {
        Proc::BoolLiteral(_) => "Bool",
        Proc::LongLiteral(_) => "Int",
        Proc::SignedIntLiteral { bits: 32, .. } => "Int32",
        Proc::UnsignedIntLiteral { bits: 8, .. } => "UInt8",
        Proc::UnsignedIntLiteral { bits: 16, .. } => "UInt16",
        Proc::UnsignedIntLiteral { bits: 32, .. } => "UInt32",
        Proc::UnsignedIntLiteral { bits: 64, .. } => "UInt64",
        Proc::BigIntLiteral(_) => "BigInt",
        Proc::BigRatLiteral(_) => "BigRat",
        Proc::FloatLiteral { bits: 64, .. } => "Float64",
        Proc::FloatLiteral { bits: 32, .. } => "Float32",
        Proc::FixedPointLiteral { scale, .. } => {
            return Some(FormulaKind {
                sort: "FixedPoint",
                scale: Some(*scale),
            })
        }
        Proc::StringLiteral(_) => "String",
        Proc::UriLiteral(_) => "Uri",
        Proc::UnaryExp {
            op: UnaryExpOp::Neg,
            arg,
        } => return kind_of(arg, variables),
        Proc::ProcVar(Var::Id(id)) => {
            let variable = variables.iter().find(|v| v.name == id.name)?;
            theory_check::scalar_kind_of(&variable.theory, variable.sort.as_deref()?)?
        }
        _ => return None,
    };
    Some(FormulaKind { sort, scale: None })
}

fn comparisons_are_of_one_kind(
    guard: &AnnProc<'_>,
    proc: &AnnProc<'_>,
    variables: &[TermVariable],
) -> Result<(), InterpreterError> {
    match proc.proc {
        Proc::BinaryExp { op, left, right } => {
            let written = match op {
                BinaryExpOp::Eq => Some(("==", false)),
                BinaryExpOp::Neq => Some(("!=", false)),
                BinaryExpOp::Lt => Some(("<", true)),
                BinaryExpOp::Lte => Some(("<=", true)),
                BinaryExpOp::Gt => Some((">", true)),
                BinaryExpOp::Gte => Some((">=", true)),
                _ => None,
            };
            if let Some((comparator, orders)) = written {
                let refused = |problem: String| {
                    Err(theory_check::error(
                        &theory_in_question(guard, variables),
                        NO_TYPE,
                        problem,
                        proc.span,
                    ))
                };
                let kinds = (kind_of(left, variables), kind_of(right, variables));
                if let (Some(one), Some(other)) = kinds {
                    let scales_differ = matches!(
                        (one.scale, other.scale),
                        (Some(a), Some(b)) if a != b
                    );
                    if one.sort != other.sort || scales_differ {
                        return refused(format!(
                            "a comparison has the kind {one} on one side and the kind {other} on \
                             the other; both sides of a comparison are of the same kind"
                        ));
                    }
                }
                let unordered = [kinds.0, kinds.1]
                    .into_iter()
                    .flatten()
                    .find(|kind| matches!(kind.sort, "Uri" | "ByteArray"));
                if let (true, Some(kind)) = (orders, unordered) {
                    return refused(format!(
                        "`{comparator}` does not order values of the kind {}; only == and != \
                         compare them",
                        kind.sort
                    ));
                }
            }
            comparisons_are_of_one_kind(guard, left, variables)?;
            comparisons_are_of_one_kind(guard, right, variables)
        }
        Proc::UnaryExp { arg, .. } => comparisons_are_of_one_kind(guard, arg, variables),
        _ => Ok(()),
    }
}

fn theory_in_question(guard: &AnnProc<'_>, variables: &[TermVariable]) -> String {
    let mut named = Vec::new();
    subjects(guard, &mut named);
    named
        .iter()
        .find_map(|name| variables.iter().find(|v| v.name == *name))
        .or(variables.first())
        .map(|variable| variable.theory.clone())
        .unwrap_or_default()
}

fn subject_of<'a>(guard: &AnnProc<'a>) -> Option<&'a str> {
    match guard.proc {
        Proc::BinaryExp {
            op: BinaryExpOp::Matches,
            left,
            ..
        } => match left.proc {
            Proc::ProcVar(Var::Id(id)) => Some(id.name),
            _ => None,
        },
        _ => None,
    }
}

fn of_the_where_surface(pattern: &AnnProc<'_>) -> bool {
    matches!(
        pattern.proc,
        Proc::ForeignTerm(_)
            | Proc::Modality(_)
            | Proc::BoolLiteral(true)
            | Proc::UnaryExp {
                op: UnaryExpOp::Not,
                ..
            }
            | Proc::BinaryExp {
                op: BinaryExpOp::And | BinaryExpOp::Or | BinaryExpOp::Implies,
                ..
            }
    )
}

pub fn is_a_condition(proc: &AnnProc<'_>, bound_to_a_term: &dyn Fn(&str) -> bool) -> bool {
    match proc.proc {
        Proc::Modality(_) => true,
        Proc::BinaryExp {
            op: BinaryExpOp::Matches,
            right,
            ..
        } => of_the_where_surface(right) && subject_of(proc).is_some_and(bound_to_a_term),
        Proc::BinaryExp {
            op: BinaryExpOp::And | BinaryExpOp::Or | BinaryExpOp::Implies,
            left,
            right,
        } => is_a_condition(left, bound_to_a_term) || is_a_condition(right, bound_to_a_term),
        Proc::UnaryExp {
            op: UnaryExpOp::Not,
            arg,
        } => is_a_condition(arg, bound_to_a_term),
        _ => false,
    }
}

fn holds_a_condition(proc: &AnnProc<'_>, variables: &[TermVariable]) -> bool {
    is_a_condition(proc, &|name| variables.iter().any(|v| v.name == name))
}

pub fn is_where_condition(guard: &AnnProc<'_>, variables: &[TermVariable]) -> bool {
    holds_a_condition(guard, variables)
}

fn offset(source: &str, position: SourcePos) -> usize {
    let mut line = 1;
    let mut start = 0;
    for (at, byte) in source.bytes().enumerate() {
        if line == position.line {
            break;
        }
        if byte == b'\n' {
            line += 1;
            start = at + 1;
        }
    }
    (start + position.col.saturating_sub(1)).min(source.len())
}

fn position(source: &str, offset: usize) -> SourcePos {
    let before = &source.as_bytes()[..offset.min(source.len())];
    let line = 1 + before.iter().filter(|byte| **byte == b'\n').count();
    let start = before
        .iter()
        .rposition(|byte| *byte == b'\n')
        .map_or(0, |at| at + 1);
    SourcePos {
        line,
        col: before.len() - start + 1,
    }
}

struct Spans<'s> {
    source: &'s str,
}

impl Spans<'_> {
    fn bytes(&self, span: SourceSpan) -> Span {
        Span {
            start: offset(self.source, span.start),
            end: offset(self.source, span.end),
        }
    }

    fn written(&self, span: Span) -> SourceSpan {
        SourceSpan {
            start: position(self.source, span.start),
            end: position(self.source, span.end),
        }
    }

    fn template(&self, template: &Template) -> SurfaceTemplate {
        SurfaceTemplate {
            theory: template.theory.clone(),
            sort: template.sort.clone(),
            pieces: template
                .pieces
                .iter()
                .map(|piece| match &piece.kind {
                    PieceKind::Text(text) => SurfacePiece::Text(text.clone()),
                    PieceKind::Local { name, sort } => SurfacePiece::Local {
                        name: name.clone(),
                        sort: sort.clone(),
                    },
                    PieceKind::Value { name } => SurfacePiece::Value { name: name.clone() },
                    PieceKind::Wildcard { condition } => SurfacePiece::Wildcard {
                        condition: condition
                            .as_ref()
                            .map(|condition| Box::new(self.condition(condition))),
                    },
                    PieceKind::ContextHole => SurfacePiece::ContextHole,
                })
                .collect(),
            span: self.bytes(template.span),
        }
    }

    fn condition(&self, condition: &Cond) -> SurfaceCondition {
        let span = self.bytes(condition.span);
        let boxed = |condition: &Cond| Box::new(self.condition(condition));
        match &condition.kind {
            CondKind::True => SurfaceCondition::True(span),
            CondKind::Not(inner) => SurfaceCondition::Not(boxed(inner), span),
            CondKind::And(left, right) => SurfaceCondition::And(boxed(left), boxed(right), span),
            CondKind::Or(left, right) => SurfaceCondition::Or(boxed(left), boxed(right), span),
            CondKind::Implies(left, right) => {
                SurfaceCondition::Implies(boxed(left), boxed(right), span)
            }
            CondKind::Template(template) => SurfaceCondition::Template(self.template(template)),
            CondKind::Modality {
                context,
                threshold,
                body,
            } => SurfaceCondition::Modality {
                context: context.as_ref().map(|context| self.template(context)),
                threshold: threshold.as_ref().map(|threshold| threshold.text.clone()),
                body: boxed(body),
                span,
            },
        }
    }

    fn matches(&self, matches: &Matches) -> SurfaceMatches {
        SurfaceMatches {
            subject: matches.subject.clone(),
            condition: self.condition(&matches.condition),
            span: self.bytes(matches.span),
        }
    }
}

pub(super) fn conditions_written<'a>(
    parser: &'a RholangParser<'a>,
    guards: &[&AnnProc<'a>],
    source: &str,
) -> Vec<crate::rust::interpreter::f1r3lang_oslf::SurfaceMatches> {
    let spans = Spans { source };
    guards
        .iter()
        .filter_map(|guard| where_condition(parser, guard).ok())
        .map(|matches| spans.matches(&matches))
        .collect()
}

pub fn where_guard<'a>(
    parser: &'a RholangParser<'a>,
    guard: &AnnProc<'a>,
    received: &[TermVariable],
    level: impl Fn(&str) -> Option<usize>,
    repeated_hole: bool,
    arity: usize,
    earlier: &[(TermVariable, Par)],
) -> Result<Option<Par>, InterpreterError> {
    let in_scope = in_scope(received, earlier);
    let variables = in_scope.as_slice();
    if !holds_a_condition(guard, variables) {
        if !received.is_empty() {
            comparisons_are_of_one_kind(guard, guard, received)?;
        }
        return Ok(None);
    }
    if theory_check::in_skeleton() {
        return Ok(Some(theory_check::placeholder()));
    }
    let refused = |theory: &str, ty: &str, problem: String, span: SourceSpan| {
        Err(theory_check::error(theory, ty, problem, span))
    };
    let in_question = theory_in_question(guard, variables);
    let at_the_top = matches!(guard.proc, Proc::Modality(_))
        || subject_of(guard).is_some_and(|name| variables.iter().any(|v| v.name == name));
    if !at_the_top {
        return refused(
            &in_question,
            NO_TYPE,
            MIXED_GUARD.to_string(),
            guard.span,
        );
    }
    let matches = where_condition(parser, guard).map_err(|error| {
        theory_check::error(
            &in_question,
            NO_TYPE,
            format!("where-condition: {}", error.problem),
            error.span,
        )
    })?;
    let Some(subject) = variables.iter().find(|v| v.name == matches.subject) else {
        return refused(
            &in_question,
            NO_TYPE,
            format!(
                "where-condition: `{}` is not bound to a term by this receive",
                matches.subject
            ),
            matches.subject_span,
        );
    };
    let theory = subject.theory.as_str();
    if repeated_hole {
        return refused(
            theory,
            NO_TYPE,
            "repeated hole with a where-condition: a receive whose term pattern repeats a hole \
             cannot also carry a where-condition"
                .to_string(),
            guard.span,
        );
    }
    let Some(sort) = subject.sort.as_deref() else {
        return refused(
            theory,
            NO_TYPE,
            format!(
                "where-condition: the sort of `{0}` is not known; the subject is bound by a \
                 pattern that is the hole alone, `@{theory}:Sort`${{{0}}}``",
                matches.subject
            ),
            matches.subject_span,
        );
    };
    if !theory_check::is_active() {
        return refused(
            theory,
            sort,
            "where-condition: checked only where the installed theories can be read".to_string(),
            guard.span,
        );
    }
    let context = theory_check::current();
    let parts = context
        .lookup
        .where_parts(theory)
        .map_err(|why| {
            theory_check::error(
                theory,
                sort,
                format!("the installed theory {theory} cannot be read: {why}"),
                guard.span,
            )
        })?
        .ok_or_else(|| {
            theory_check::error(
                theory,
                sort,
                format!("no theory named {theory} is installed"),
                guard.span,
            )
        })?;
    let mut bound = Vec::new();
    for variable in received {
        if variable.theory != theory {
            continue;
        }
        let (Some(sort), Some(index)) = (variable.sort.clone(), level(&variable.name)) else {
            continue;
        };
        bound.push(BoundVariable {
            name: variable.name.clone(),
            sort,
            index,
        });
    }
    let mut values = Vec::new();
    for (variable, value) in earlier {
        if variable.theory != theory || bound.iter().any(|known| known.name == variable.name) {
            continue;
        }
        let Some(sort) = variable.sort.clone() else {
            continue;
        };
        bound.push(BoundVariable {
            name: variable.name.clone(),
            sort,
            index: arity + values.len(),
        });
        values.push(value.clone());
    }
    let Some(source) = theory_check::source() else {
        return Err(InterpreterError::BugFoundError(
            "a where-condition is lowered with no source text to place its spans in".to_string(),
        ));
    };
    let spans = Spans { source: &source };
    let lowered = lower_where(
        &WhereTheory {
            name: theory,
            hash: parts.hash,
            parser: &parts.parser,
            logic: &parts.logic,
        },
        &bound,
        &spans.matches(&matches),
    )
    .map_err(|error| {
        theory_check::error(
            theory,
            sort,
            format!("where-condition: {}", error.message),
            spans.written(error.span),
        )
    })?;
    let charged = vec![0u8; lowered.written.len()];
    (context.charge)(std::str::from_utf8(&charged).unwrap_or_default())?;
    let Some(guard) = reaching_back(&lowered.guard, arity, &values) else {
        return Err(InterpreterError::BugFoundError(
            "a lowered where-condition is not read back as a where-guard".to_string(),
        ));
    };
    Ok(Some(guard))
}

fn in_scope(received: &[TermVariable], earlier: &[(TermVariable, Par)]) -> Vec<TermVariable> {
    let mut variables = received.to_vec();
    for (variable, _) in earlier {
        if !variables.iter().any(|known| known.name == variable.name) {
            variables.push(variable.clone());
        }
    }
    variables
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_and_offsets_are_inverse() {
        let source = "ab\ncde\n\nf";
        for at in 0..=source.len() {
            assert_eq!(offset(source, position(source, at)), at);
        }
        assert_eq!(position(source, 0), SourcePos { line: 1, col: 1 });
        assert_eq!(position(source, 3), SourcePos { line: 2, col: 1 });
        assert_eq!(position(source, 5), SourcePos { line: 2, col: 3 });
        assert_eq!(position(source, 8), SourcePos { line: 4, col: 1 });
    }

    #[test]
    fn a_caught_panic_inside_with_lowered_puts_the_previous_substitution_back() {
        let span = SourcePos { line: 1, col: 1 }.span_of(1);
        let (outer_proc, inner_proc) = (Proc::Nil, Proc::Unit);
        let outer = AnnProc {
            proc: &outer_proc,
            span,
        };
        let inner = AnnProc {
            proc: &inner_proc,
            span,
        };
        let marked = Par {
            locally_free: vec![7],
            ..Par::default()
        };

        let caught = std::panic::catch_unwind(|| {
            with_lowered(&inner, Par::default(), || panic!("inside with_lowered"))
        });
        assert!(caught.is_err());
        assert_eq!(lowered_for(&inner), None);

        with_lowered(&outer, marked.clone(), || {
            let caught = std::panic::catch_unwind(|| {
                with_lowered(&inner, Par::default(), || panic!("inside with_lowered"))
            });
            assert!(caught.is_err());
            assert_eq!(lowered_for(&inner), None);
            assert_eq!(lowered_for(&outer), Some(marked.clone()));
        });
        assert_eq!(lowered_for(&outer), None);
    }
}
