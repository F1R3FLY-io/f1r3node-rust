use std::sync::atomic::{AtomicU8, Ordering};

use rspace_plus_plus::rspace::errors::RSpaceError as SpaceError;
use thiserror::Error;

use super::phlo_execution::PhloFailure;
use crate::rust::interpreter::errors::InterpreterError;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EvaluationFailureSummary {
    bits: u8,
}

impl EvaluationFailureSummary {
    pub const fn single(failure: PhloFailure) -> Self {
        Self {
            bits: match failure {
                PhloFailure::User => 1,
                PhloFailure::Platform => 2,
                PhloFailure::Certificate => 4,
                PhloFailure::Unclassified => 8,
            },
        }
    }

    pub const fn union(self, other: Self) -> Self {
        Self {
            bits: self.bits | other.bits,
        }
    }

    pub const fn contains(self, failure: PhloFailure) -> bool {
        self.bits & Self::single(failure).bits != 0
    }

    pub const fn permits_retained_charge(self) -> bool { self.bits & !1 == 0 }
}

pub(crate) trait FailureAtomic {
    fn include(&self, bits: u8);
    fn read(&self) -> u8;
}

impl FailureAtomic for AtomicU8 {
    fn include(&self, bits: u8) { self.fetch_or(bits, Ordering::AcqRel); }
    fn read(&self) -> u8 { self.load(Ordering::Acquire) }
}

#[derive(Default)]
pub(crate) struct FailureRecorder<A = AtomicU8> {
    bits: A,
}

impl<A: FailureAtomic> FailureRecorder<A> {
    pub(crate) fn record(&self, summary: EvaluationFailureSummary) {
        self.bits.include(summary.bits);
    }
    pub(crate) fn snapshot(&self) -> EvaluationFailureSummary {
        EvaluationFailureSummary {
            bits: self.bits.read(),
        }
    }
}

#[derive(Debug, Error)]
pub enum FailureClassificationError {
    #[error("failure classification allocation failed")]
    AllocationFailed,
}

pub fn classify_errors(
    errors: &[InterpreterError],
) -> Result<EvaluationFailureSummary, FailureClassificationError> {
    let mut result = EvaluationFailureSummary::default();
    let mut pending: Vec<&[InterpreterError]> = Vec::new();
    let mut remaining = errors;
    loop {
        let Some((error, rest)) = remaining.split_first() else {
            match pending.pop() {
                Some(next) => {
                    remaining = next;
                    continue;
                }
                None => return Ok(result),
            }
        };
        remaining = rest;
        use InterpreterError::*;
        let (failure, children) = match error {
            UserAbortError
            | MethodNotDefined { .. }
            | MethodArgumentNumberMismatch { .. }
            | OperatorNotDefined { .. }
            | OperatorExpectedError { .. }
            | IfConditionTypeError { .. }
            // Added by DR-114 (§4.1 option A): a malformed system-process call
            // in native funded execution depends only on the user's term.
            | SystemProcessShapeError(_)
            // Added by DR-128 (bug 11414): a reducer error that depends only on
            // the user's term.
            | DivisionByZero(_)
            | ArithmeticOverflow(_)
            | ArgumentOutOfRange(_)
            | BundlePermissionError(_)
            | ValueTypeError(_)
            | BitmaskBitsCleared { .. }
            // Added by the ca-canary merge of 2026-11-25 (dev a194cd52b): the
            // nesting depth of a value depends only on the user's term.
            | NestingLimitExceeded { .. }
            | RSpaceError(SpaceError::NestingLimitExceeded { .. })
            | TermStructureError(_) => (Some(PhloFailure::User), None),
            OutOfPhlogistonsError | RSpaceError(SpaceError::OutOfPhlogistons) => {
                (Some(PhloFailure::Certificate), None)
            }
            // Added by DR-113: exhaustion of the signed limit is a classified
            // user failure (DR-64).
            SignedLimitExhausted | RSpaceError(SpaceError::SignedLimitExhausted) => {
                (Some(PhloFailure::User), None)
            }
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): a term
            // whose evidence crosses an existing evidence limit fails its run; the recording names
            // the refused event, and replay checks it (DR-128: an explicit class, no default).
            RecordingLimitExceeded | RSpaceError(SpaceError::RecordingLimitExceeded) => {
                (Some(PhloFailure::User), None)
            }
            // Added by the ca-canary merge of 2026-11-25 (FX-19, Decision 132):
            // a firing over the bound that its seal declares fails the run. The
            // bound is part of the user's term, as the signed limit is (DR-113).
            FiringExhausted => (Some(PhloFailure::User), None),
            RSpaceError(_)
            | BugFoundError(_)
            | UndefinedRequiredProtobufFieldError(_)
            | HostWorkRejected
            | DecodeError(_)
            | OpenAIError(_)
            | OllamaError(_)
            | ChromaDBError(_)
            | IoError(_)
            | CanNotReplayFailedNonDeterministicProcess => (Some(PhloFailure::Platform), None),
            AggregateError { interpreter_errors } => (
                interpreter_errors
                    .is_empty()
                    .then_some(PhloFailure::Unclassified),
                Some(interpreter_errors.as_slice()),
            ),
            NonDeterministicProcessFailure { cause, .. }
            | ProduceFailureWithOutput { cause, .. } => (
                Some(PhloFailure::Platform),
                Some(std::slice::from_ref(cause.as_ref())),
            ),
            NormalizerError(_)
            | SyntaxError(_)
            | LexerError(_)
            | ParserError(_)
            | EncodeError(_)
            | UnexpectedBundleContent(_)
            | UnrecognizedNormalizerError(_)
            | TopLevelWildcardsNotAllowedError(_)
            | TopLevelFreeVariablesNotAllowedError(_)
            | TopLevelLogicalConnectivesNotAllowedError(_)
            | SubstituteError(_)
            | PatternReceiveError(_)
            | SetupError(_)
            | UnrecognizedInterpreterError(_)
            | SortMatchError(_)
            | ReduceError(_)
            | UnexpectedProcContext { .. }
            | UnexpectedReuseOfProcContextFree { .. }
            | UnboundVariableRefSpan { .. }
            | UnboundVariableRefPos { .. }
            | ReceiveOnSameChannelsError { .. }
            | UnexpectedNameContext { .. }
            | UnexpectedReuseOfNameContextFree { .. }
            // Changed by the ca-canary merge of 2026-11-25 (DR-140 item 2; step 6): the variant
            // `DeclaredFiringLimitUnsupported` is disabled, so the arm ends here. It was:
            // | IllegalArgumentError(_)
            // // Added by the dev merge of 2026-11-18 (DR-138, P-LIMIT): a refusal
            // // of the normalizer, as `NormalizerError` is.
            // | DeclaredFiringLimitUnsupported { .. } => (Some(PhloFailure::Unclassified), None),
            | IllegalArgumentError(_) => (Some(PhloFailure::Unclassified), None),
        };
        if let Some(failure) = failure {
            result = result.union(EvaluationFailureSummary::single(failure));
        }
        if let Some(children) = children.filter(|children| !children.is_empty()) {
            if !remaining.is_empty() {
                pending
                    .try_reserve(1)
                    .map_err(|_| FailureClassificationError::AllocationFailed)?;
                pending.push(remaining);
            }
            remaining = children;
        }
    }
}

#[cfg(test)]
mod tests;
