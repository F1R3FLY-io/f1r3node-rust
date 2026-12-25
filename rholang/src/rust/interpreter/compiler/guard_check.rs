use rholang_parser::ast::{AnnProc, Collection, Proc};

use crate::rust::interpreter::errors::InterpreterError;
use crate::rust::interpreter::language::NAME_AND_VERSION;

#[derive(Clone, Copy)]
pub enum Guarded {
    Receive,
    Case,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotYet {
    Lambda,
    Application,
    PiType,
}

pub fn method_refusal(method: &str, guarded: Guarded) -> String {
    let instead = match guarded {
        Guarded::Receive => "test it in the body, or match the shape in the receive pattern",
        Guarded::Case => "test it in the case's body, or match the shape in the case's pattern",
    };
    format!("a guard cannot evaluate the method `{method}`; {instead}")
}

pub fn not_yet_refusal(form: NotYet) -> String {
    let form = match form {
        NotYet::Lambda => "a lambda",
        NotYet::Application => "an application",
        NotYet::PiType => "a Pi type",
    };
    format!("In {NAME_AND_VERSION}, a guard cannot evaluate {form}; test it in the body")
}

pub fn path_map_refusal() -> String {
    "a guard cannot hold a path map; test it in the body".to_string()
}

pub fn holds_what_a_guard_evaluates(
    guard: &AnnProc<'_>,
    guarded: Guarded,
) -> Result<(), InterpreterError> {
    let refusal = guard
        .iter_preorder_dfs()
        .find_map(|within| match within.proc {
            Proc::Method { name, .. } => Some(method_refusal(name.name, guarded)),
            Proc::Lambda { .. } => Some(not_yet_refusal(NotYet::Lambda)),
            Proc::App { .. } => Some(not_yet_refusal(NotYet::Application)),
            Proc::Pi { .. } => Some(not_yet_refusal(NotYet::PiType)),
            Proc::Collection(Collection::PathMap { .. }) => Some(path_map_refusal()),
            _ => None,
        });
    match refusal {
        Some(refusal) => Err(InterpreterError::NormalizerError(refusal)),
        None => Ok(()),
    }
}
