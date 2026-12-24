use rholang_parser::ast::{AnnProc, Proc};

use crate::rust::interpreter::errors::InterpreterError;

#[derive(Clone, Copy)]
pub enum Guarded {
    Receive,
    Case,
}

pub fn method_refusal(method: &str, guarded: Guarded) -> String {
    let instead = match guarded {
        Guarded::Receive => "test it in the body, or match the shape in the receive pattern",
        Guarded::Case => "test it in the case's body, or match the shape in the case's pattern",
    };
    format!("a guard cannot evaluate the method `{method}`; {instead}")
}

pub fn holds_no_method(guard: &AnnProc<'_>, guarded: Guarded) -> Result<(), InterpreterError> {
    match guard
        .iter_preorder_dfs()
        .find_map(|within| match within.proc {
            Proc::Method { name, .. } => Some(name.name),
            _ => None,
        }) {
        Some(method) => Err(InterpreterError::NormalizerError(method_refusal(
            method, guarded,
        ))),
        None => Ok(()),
    }
}
