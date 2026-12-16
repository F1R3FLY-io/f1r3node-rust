// See rholang/src/main/scala/coop/rchain/rholang/interpreter/errors.scala
use std::fmt;

use rspace_plus_plus::rspace::errors::RSpaceError;

// PartialEq here is needed for testing purposes
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum InterpreterError {
    RSpaceError(RSpaceError),
    BugFoundError(String),
    UndefinedRequiredProtobufFieldError(String),
    NormalizerError(String),
    SyntaxError(String),
    LexerError(String),
    ParserError(String),
    MixedJoinBindKinds {
        source_span: rholang_parser::SourceSpan,
    },
    EncodeError(String),
    DecodeError(String),
    UnexpectedBundleContent(String),
    UnrecognizedNormalizerError(String),
    OutOfPhlogistonsError,
    NestingLimitExceeded {
        limit: usize,
    },
    HostWorkRejected,
    FiringExhausted,
    UserAbortError,
    TopLevelWildcardsNotAllowedError(String),
    TopLevelFreeVariablesNotAllowedError(String),
    TopLevelLogicalConnectivesNotAllowedError(String),
    SubstituteError(String),
    PatternReceiveError(String),
    SetupError(String),
    UnrecognizedInterpreterError(String),
    SortMatchError(String),
    ReduceError(String),
    BitmaskBitsCleared {
        cleared: Vec<(String, u64)>,
    },
    MethodNotDefined {
        method: String,
        other_type: String,
    },
    MethodArgumentNumberMismatch {
        method: String,
        expected: usize,
        actual: usize,
    },
    OperatorNotDefined {
        op: String,
        other_type: String,
    },
    OperatorExpectedError {
        op: String,
        expected: String,
        other_type: String,
    },
    IfConditionTypeError {
        actual_type: String,
    },
    UnknownUrnError {
        urn: String,
    },
    AggregateError {
        interpreter_errors: Vec<InterpreterError>,
    },

    UnexpectedProcContext {
        var_name: String,
        name_var_source_span: rholang_parser::SourceSpan,
        process_source_span: rholang_parser::SourceSpan,
    },

    UnexpectedReuseOfProcContextFree {
        var_name: String,
        first_use: rholang_parser::SourceSpan,
        second_use: rholang_parser::SourceSpan,
    },

    UnboundVariableRefSpan {
        var_name: String,
        source_span: rholang_parser::SourceSpan,
    },

    UnboundVariableRefPos {
        var_name: String,
        source_pos: rholang_parser::SourcePos,
    },

    ReceiveOnSameChannelsError {
        source_span: rholang_parser::SourceSpan,
    },

    /// `new s : Theory in ...`: the declaration parses, but nothing checks a
    /// channel against a theory yet, so the program is refused rather than
    /// run as if the annotation were not there.
    TypedChannelNotYetChecked {
        channel: String,
        theory: String,
        source_span: rholang_parser::SourceSpan,
    },

    /// `lambda:Term`...``: a foreign-language term parses, but nothing checks
    /// or evaluates its guest text yet, so the program is refused.
    ForeignTermNotYetChecked {
        selector: String,
        ty: String,
        source_span: rholang_parser::SourceSpan,
    },

    /// `<|K|> phi` or `<|K; r|> phi`: a modal condition parses, but nothing
    /// checks it yet, so the program is refused. `kernel` is `K` as written.
    ModalConditionNotYetChecked {
        kernel: String,
        source_span: rholang_parser::SourceSpan,
    },

    /// The sort check: a typed channel carries terms of its theory only and
    /// every other channel carries rho terms only. `rule` is the number of
    /// the rule violated (1 to 5, then 6: a typed channel bound to a URI,
    /// and 7: a hole that is not a single identifier); `channel` is `(none)` when no channel is
    /// involved.
    SortError {
        rule: u8,
        channel: String,
        theory: String,
        problem: String,
        source_span: rholang_parser::SourceSpan,
    },

    /// The theory check: a typed channel or a foreign-language term that
    /// the installed theories do not accept. `ty` is empty when the program
    /// wrote none.
    TheoryError {
        theory: String,
        ty: String,
        problem: String,
        source_span: rholang_parser::SourceSpan,
    },

    UnexpectedNameContext {
        var_name: String,
        proc_var_source_span: rholang_parser::SourceSpan,
        name_source_span: rholang_parser::SourceSpan,
    },

    UnexpectedReuseOfNameContextFree {
        var_name: String,
        first_use: rholang_parser::SourceSpan,
        second_use: rholang_parser::SourceSpan,
    },

    OpenAIError(String),
    OllamaError(String),
    ChromaDBError(String),
    IllegalArgumentError(String),
    IoError(String),
    /// Raised when a non-deterministic process (OpenAI, Ollama, gRPC) fails during execution.
    /// Contains the underlying cause and the empty output that would have been produced.
    NonDeterministicProcessFailure {
        cause: Box<InterpreterError>,
        output_not_produced: Vec<Vec<u8>>,
    },
    /// Raised when a deterministic produce fails after a successful non-deterministic API call.
    /// Contains the underlying cause and the output that was produced by the API but not stored.
    ProduceFailureWithOutput {
        cause: Box<InterpreterError>,
        output_not_produced: Vec<Vec<u8>>,
    },
    /// Raised during replay when we encounter a failed non-deterministic produce that we cannot replay.
    CanNotReplayFailedNonDeterministicProcess,
}

pub fn illegal_argument_error(method_name: &str) -> InterpreterError {
    InterpreterError::IllegalArgumentError(format!("Incorrect arguments for {}", method_name))
}

impl fmt::Display for InterpreterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InterpreterError::BugFoundError(msg) => write!(f, "Bug found: {}", msg),

            InterpreterError::RSpaceError(msg) => write!(f, "RSpace Error: {}", msg),

            InterpreterError::UndefinedRequiredProtobufFieldError(field_name) => {
                write!(
                    f,
                    "A parsed Protobuf field was None, should be Some: {}",
                    field_name
                )
            }

            InterpreterError::NormalizerError(msg) => write!(f, "Normalizer error: {}", msg),

            InterpreterError::SyntaxError(msg) => write!(f, "Syntax error: {}", msg),

            InterpreterError::LexerError(msg) => write!(f, "Lexer error: {}", msg),

            InterpreterError::ParserError(msg) => write!(f, "Parser error: {}", msg),

            InterpreterError::MixedJoinBindKinds { .. } => {
                write!(f, "A join must use one bind operator")
            }

            InterpreterError::EncodeError(msg) => write!(f, "Encode error: {}", msg),

            InterpreterError::DecodeError(msg) => write!(f, "Decode error: {}", msg),

            InterpreterError::UnexpectedBundleContent(msg) => {
                write!(f, "Unexpected bundle content: {}", msg)
            }

            InterpreterError::UnrecognizedNormalizerError(msg) => {
                write!(f, "Unrecognized normalizer error: {}", msg)
            }

            InterpreterError::OutOfPhlogistonsError => {
                write!(f, "Computation ran out of phlogistons.")
            }

            InterpreterError::NestingLimitExceeded { limit } => {
                write!(f, "Nesting is deeper than the limit of {}.", limit)
            }

            InterpreterError::HostWorkRejected => {
                write!(f, "Host work budget rejected evaluation.")
            }

            InterpreterError::FiringExhausted => {
                write!(f, "A firing of stored code passed its declared bound.")
            }

            InterpreterError::UserAbortError => {
                write!(f, "Computation aborted by user request.")
            }

            InterpreterError::TopLevelWildcardsNotAllowedError(wildcards) => {
                write!(f, "Top level wildcards are not allowed: {}", wildcards)
            }

            InterpreterError::TopLevelFreeVariablesNotAllowedError(free_vars) => {
                write!(f, "Top level free variables are not allowed: {}", free_vars)
            }

            InterpreterError::TopLevelLogicalConnectivesNotAllowedError(connectives) => write!(
                f,
                "Top level logical connectives are not allowed: {}",
                connectives
            ),

            InterpreterError::SubstituteError(msg) => write!(f, "Substitute error: {}", msg),

            InterpreterError::PatternReceiveError(connectives) => write!(
                f,
                "Invalid pattern in the receive: {}. Only logical AND is allowed.",
                connectives
            ),

            InterpreterError::SetupError(msg) => write!(f, "Setup error: {}", msg),

            InterpreterError::UnrecognizedInterpreterError(_) => {
                write!(f, "Unrecognized interpreter error.")
            }

            InterpreterError::SortMatchError(msg) => write!(f, "Sort match error: {}", msg),

            InterpreterError::ReduceError(msg) => write!(f, "Reduce error: {}", msg),

            InterpreterError::BitmaskBitsCleared { cleared } => write!(
                f,
                "BitmaskOr channel bits can only be set, not cleared: {}",
                cleared
                    .iter()
                    .map(|(channel, bits)| format!("{} (bits {:#x} cleared)", channel, bits))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),

            InterpreterError::MethodNotDefined { method, other_type } => write!(
                f,
                "Error: Method `{}` is not defined on {}.",
                method, other_type
            ),

            InterpreterError::MethodArgumentNumberMismatch {
                method,
                expected,
                actual,
            } => {
                write!(
                    f,
                    "Error: Method `{}` expects {} Par argument(s), but got {} argument(s).",
                    method, expected, actual
                )
            }

            InterpreterError::OperatorNotDefined { op, other_type } => write!(
                f,
                "Error: Operator `{}` is not defined on {}.",
                op, other_type
            ),

            InterpreterError::IfConditionTypeError { actual_type } => write!(
                f,
                "Error: `if` condition must evaluate to a boolean, but got {}.",
                actual_type
            ),

            InterpreterError::UnknownUrnError { urn } => {
                write!(f, "Error: `new` binds the unknown URN {}.", urn)
            }

            InterpreterError::OperatorExpectedError {
                op,
                expected: _,
                other_type,
            } => write!(
                f,
                "Error: Operator `{}` is not defined on {}.",
                op, other_type
            ),

            InterpreterError::AggregateError { interpreter_errors } => {
                let error_messages = interpreter_errors
                    .iter()
                    .map(|e| format!("{:?}", e))
                    .collect::<Vec<_>>();

                write!(f, "Error: Aggregate Error\n{}", error_messages.join("\n"))
            }

            InterpreterError::OpenAIError(msg) => write!(f, "OpenAI error: {}", msg),

            InterpreterError::OllamaError(msg) => write!(f, "Ollama error: {}", msg),

            InterpreterError::ChromaDBError(msg) => write!(f, "ChromaDB error: {}", msg),

            InterpreterError::IllegalArgumentError(msg) => write!(f, "Illegal argument: {}", msg),

            InterpreterError::IoError(msg) => write!(f, "IO error: {}", msg),

            // Display implementations for SourceSpan-based error variants
            InterpreterError::UnexpectedProcContext {
                var_name,
                name_var_source_span,
                process_source_span,
            } => {
                write!(
                    f,
                    "Name variable: {} at {} used in process context at {}",
                    var_name, name_var_source_span, process_source_span
                )
            }

            InterpreterError::UnexpectedReuseOfProcContextFree {
                var_name,
                first_use,
                second_use,
            } => {
                write!(
                    f,
                    "Free variable {} is used twice as a binder (at {} and {}) in process context.",
                    var_name, first_use, second_use
                )
            }

            InterpreterError::UnboundVariableRefSpan {
                var_name,
                source_span,
            } => {
                write!(
                    f,
                    "Variable reference: ={} at {} is unbound.",
                    var_name, source_span
                )
            }

            InterpreterError::UnboundVariableRefPos {
                var_name,
                source_pos,
            } => {
                write!(
                    f,
                    "Variable reference: ={} at {} is unbound.",
                    var_name, source_pos
                )
            }

            InterpreterError::ReceiveOnSameChannelsError { source_span } => {
                write!(
                    f,
                    "Receiving on the same channels is currently not allowed (at {}).",
                    source_span
                )
            }

            InterpreterError::TypedChannelNotYetChecked {
                channel,
                theory,
                source_span,
            } => {
                write!(
                    f,
                    "Channel {} is declared at theory {} (at {}): typed channels are not yet checked.",
                    channel, theory, source_span
                )
            }

            InterpreterError::SortError {
                rule,
                channel,
                theory,
                problem,
                source_span,
            } => {
                write!(
                    f,
                    "Sort error (rule {}): {} (channel {}, theory {}, at {}).",
                    rule, problem, channel, theory, source_span
                )
            }

            InterpreterError::TheoryError {
                theory,
                ty,
                problem,
                source_span,
            } => {
                write!(
                    f,
                    "Theory error: {} (theory {}{}{}, at {}).",
                    problem,
                    theory,
                    if ty.is_empty() { "" } else { ", type " },
                    ty,
                    source_span
                )
            }

            InterpreterError::ForeignTermNotYetChecked {
                selector,
                ty,
                source_span,
            } => {
                write!(
                    f,
                    "Foreign-language term {}:{} (at {}): foreign-language terms are not yet checked.",
                    selector, ty, source_span
                )
            }

            InterpreterError::ModalConditionNotYetChecked {
                kernel,
                source_span,
            } => {
                write!(
                    f,
                    "Modal condition <|{}|> (at {}): modal conditions are not yet checked.",
                    kernel, source_span
                )
            }

            InterpreterError::UnexpectedNameContext {
                var_name,
                proc_var_source_span,
                name_source_span,
            } => {
                write!(
                    f,
                    "Proc variable: {} at {} used in Name context at {}",
                    var_name, proc_var_source_span, name_source_span
                )
            }

            InterpreterError::UnexpectedReuseOfNameContextFree {
                var_name,
                first_use,
                second_use,
            } => {
                write!(
                    f,
                    "Free variable {} is used twice as a binder (at {} and {}) in name context.",
                    var_name, first_use, second_use
                )
            }

            InterpreterError::NonDeterministicProcessFailure { cause, .. } => {
                write!(f, "Non-deterministic process failure: {}", cause)
            }

            InterpreterError::ProduceFailureWithOutput { cause, .. } => {
                write!(f, "Produce failure with output: {}", cause)
            }

            InterpreterError::CanNotReplayFailedNonDeterministicProcess => {
                write!(f, "Cannot replay failed non-deterministic process")
            }
        }
    }
}

impl From<RSpaceError> for InterpreterError {
    fn from(err: RSpaceError) -> InterpreterError {
        match err {
            RSpaceError::OutOfPhlogistons => InterpreterError::OutOfPhlogistonsError,
            RSpaceError::NestingLimitExceeded { limit } => {
                InterpreterError::NestingLimitExceeded { limit }
            }
            RSpaceError::InterpreterError(msg)
                if msg == InterpreterError::FiringExhausted.to_string() =>
            {
                InterpreterError::FiringExhausted
            }
            other => InterpreterError::RSpaceError(other),
        }
    }
}

impl From<InterpreterError> for RSpaceError {
    fn from(error: InterpreterError) -> Self {
        match error {
            InterpreterError::OutOfPhlogistonsError => RSpaceError::OutOfPhlogistons,
            InterpreterError::NestingLimitExceeded { limit } => {
                RSpaceError::NestingLimitExceeded { limit }
            }
            other => RSpaceError::InterpreterError(other.to_string()),
        }
    }
}

impl From<openai_api_rs::v1::error::APIError> for InterpreterError {
    fn from(error: openai_api_rs::v1::error::APIError) -> Self {
        InterpreterError::OpenAIError(error.to_string())
    }
}

impl From<std::io::Error> for InterpreterError {
    fn from(error: std::io::Error) -> Self { InterpreterError::IoError(error.to_string()) }
}

#[cfg(test)]
mod tests {
    use rholang_parser::{SourcePos, SourceSpan};

    use super::*;

    fn span() -> SourceSpan {
        SourceSpan {
            start: SourcePos { line: 1, col: 2 },
            end: SourcePos { line: 1, col: 5 },
        }
    }

    #[test]
    fn display_renders_message_variants() {
        let cases = vec![
            (
                InterpreterError::BugFoundError("b".to_string()),
                "Bug found: b".to_string(),
            ),
            (
                InterpreterError::UndefinedRequiredProtobufFieldError("f".to_string()),
                "A parsed Protobuf field was None, should be Some: f".to_string(),
            ),
            (
                InterpreterError::NormalizerError("n".to_string()),
                "Normalizer error: n".to_string(),
            ),
            (
                InterpreterError::SyntaxError("s".to_string()),
                "Syntax error: s".to_string(),
            ),
            (
                InterpreterError::LexerError("l".to_string()),
                "Lexer error: l".to_string(),
            ),
            (
                InterpreterError::ParserError("p".to_string()),
                "Parser error: p".to_string(),
            ),
            (
                InterpreterError::EncodeError("e".to_string()),
                "Encode error: e".to_string(),
            ),
            (
                InterpreterError::DecodeError("d".to_string()),
                "Decode error: d".to_string(),
            ),
            (
                InterpreterError::UnexpectedBundleContent("u".to_string()),
                "Unexpected bundle content: u".to_string(),
            ),
            (
                InterpreterError::UnrecognizedNormalizerError("u".to_string()),
                "Unrecognized normalizer error: u".to_string(),
            ),
            (
                InterpreterError::OutOfPhlogistonsError,
                "Computation ran out of phlogistons.".to_string(),
            ),
            (
                InterpreterError::FiringExhausted,
                "A firing of stored code passed its declared bound.".to_string(),
            ),
            (
                InterpreterError::UserAbortError,
                "Computation aborted by user request.".to_string(),
            ),
            (
                InterpreterError::TopLevelWildcardsNotAllowedError("w".to_string()),
                "Top level wildcards are not allowed: w".to_string(),
            ),
            (
                InterpreterError::TopLevelFreeVariablesNotAllowedError("v".to_string()),
                "Top level free variables are not allowed: v".to_string(),
            ),
            (
                InterpreterError::TopLevelLogicalConnectivesNotAllowedError("c".to_string()),
                "Top level logical connectives are not allowed: c".to_string(),
            ),
            (
                InterpreterError::SubstituteError("s".to_string()),
                "Substitute error: s".to_string(),
            ),
            (
                InterpreterError::PatternReceiveError("c".to_string()),
                "Invalid pattern in the receive: c. Only logical AND is allowed.".to_string(),
            ),
            (
                InterpreterError::SetupError("s".to_string()),
                "Setup error: s".to_string(),
            ),
            (
                InterpreterError::UnrecognizedInterpreterError("x".to_string()),
                "Unrecognized interpreter error.".to_string(),
            ),
            (
                InterpreterError::SortMatchError("s".to_string()),
                "Sort match error: s".to_string(),
            ),
            (
                InterpreterError::ReduceError("r".to_string()),
                "Reduce error: r".to_string(),
            ),
            (
                InterpreterError::MethodNotDefined {
                    method: "m".to_string(),
                    other_type: "Int".to_string(),
                },
                "Error: Method `m` is not defined on Int.".to_string(),
            ),
            (
                InterpreterError::MethodArgumentNumberMismatch {
                    method: "m".to_string(),
                    expected: 2,
                    actual: 1,
                },
                "Error: Method `m` expects 2 Par argument(s), but got 1 argument(s).".to_string(),
            ),
            (
                InterpreterError::OperatorNotDefined {
                    op: "+".to_string(),
                    other_type: "Bool".to_string(),
                },
                "Error: Operator `+` is not defined on Bool.".to_string(),
            ),
            (
                InterpreterError::OperatorExpectedError {
                    op: "+".to_string(),
                    expected: "Int".to_string(),
                    other_type: "Bool".to_string(),
                },
                "Error: Operator `+` is not defined on Bool.".to_string(),
            ),
            (
                InterpreterError::IfConditionTypeError {
                    actual_type: "Int".to_string(),
                },
                "Error: `if` condition must evaluate to a boolean, but got Int.".to_string(),
            ),
            (
                InterpreterError::UnknownUrnError {
                    urn: "rho:does:not:exist".to_string(),
                },
                "Error: `new` binds the unknown URN rho:does:not:exist.".to_string(),
            ),
            (
                InterpreterError::OpenAIError("o".to_string()),
                "OpenAI error: o".to_string(),
            ),
            (
                InterpreterError::OllamaError("o".to_string()),
                "Ollama error: o".to_string(),
            ),
            (
                InterpreterError::ChromaDBError("c".to_string()),
                "ChromaDB error: c".to_string(),
            ),
            (
                InterpreterError::IllegalArgumentError("i".to_string()),
                "Illegal argument: i".to_string(),
            ),
            (
                InterpreterError::IoError("i".to_string()),
                "IO error: i".to_string(),
            ),
            (
                InterpreterError::CanNotReplayFailedNonDeterministicProcess,
                "Cannot replay failed non-deterministic process".to_string(),
            ),
        ];

        for (error, expected) in cases {
            assert_eq!(error.to_string(), expected);
        }
    }

    #[test]
    fn display_renders_aggregate_and_wrapped_variants() {
        let inner = InterpreterError::ReduceError("inner".to_string());

        let aggregate = InterpreterError::AggregateError {
            interpreter_errors: vec![inner.clone()],
        };
        assert_eq!(
            aggregate.to_string(),
            format!("Error: Aggregate Error\n{:?}", inner)
        );

        let non_det = InterpreterError::NonDeterministicProcessFailure {
            cause: Box::new(inner.clone()),
            output_not_produced: vec![],
        };
        assert_eq!(
            non_det.to_string(),
            "Non-deterministic process failure: Reduce error: inner"
        );

        let produce_failure = InterpreterError::ProduceFailureWithOutput {
            cause: Box::new(inner),
            output_not_produced: vec![vec![1]],
        };
        assert_eq!(
            produce_failure.to_string(),
            "Produce failure with output: Reduce error: inner"
        );
    }

    #[test]
    fn display_renders_source_span_variants() {
        let s = span();
        let pos = SourcePos { line: 3, col: 4 };

        let cases = vec![
            (
                InterpreterError::UnexpectedProcContext {
                    var_name: "x".to_string(),
                    name_var_source_span: s,
                    process_source_span: s,
                },
                format!("Name variable: x at {} used in process context at {}", s, s),
            ),
            (
                InterpreterError::UnexpectedReuseOfProcContextFree {
                    var_name: "x".to_string(),
                    first_use: s,
                    second_use: s,
                },
                format!(
                    "Free variable x is used twice as a binder (at {} and {}) in process context.",
                    s, s
                ),
            ),
            (
                InterpreterError::UnboundVariableRefSpan {
                    var_name: "x".to_string(),
                    source_span: s,
                },
                format!("Variable reference: =x at {} is unbound.", s),
            ),
            (
                InterpreterError::UnboundVariableRefPos {
                    var_name: "x".to_string(),
                    source_pos: pos,
                },
                format!("Variable reference: =x at {} is unbound.", pos),
            ),
            (
                InterpreterError::ReceiveOnSameChannelsError { source_span: s },
                format!(
                    "Receiving on the same channels is currently not allowed (at {}).",
                    s
                ),
            ),
            (
                InterpreterError::TypedChannelNotYetChecked {
                    channel: "s".to_string(),
                    theory: "SystemF.Term".to_string(),
                    source_span: s,
                },
                format!(
                    "Channel s is declared at theory SystemF.Term (at {}): typed channels are not yet checked.",
                    s
                ),
            ),
            (
                InterpreterError::ForeignTermNotYetChecked {
                    selector: "lambda".to_string(),
                    ty: "SystemF.Term".to_string(),
                    source_span: s,
                },
                format!(
                    "Foreign-language term lambda:SystemF.Term (at {}): foreign-language terms are not yet checked.",
                    s
                ),
            ),
            (
                InterpreterError::ModalConditionNotYetChecked {
                    kernel: "a | b".to_string(),
                    source_span: s,
                },
                format!(
                    "Modal condition <|a | b|> (at {}): modal conditions are not yet checked.",
                    s
                ),
            ),
            (
                InterpreterError::UnexpectedNameContext {
                    var_name: "x".to_string(),
                    proc_var_source_span: s,
                    name_source_span: s,
                },
                format!("Proc variable: x at {} used in Name context at {}", s, s),
            ),
            (
                InterpreterError::UnexpectedReuseOfNameContextFree {
                    var_name: "x".to_string(),
                    first_use: s,
                    second_use: s,
                },
                format!(
                    "Free variable x is used twice as a binder (at {} and {}) in name context.",
                    s, s
                ),
            ),
        ];

        for (error, expected) in cases {
            assert_eq!(error.to_string(), expected);
        }
    }

    #[test]
    fn conversions_round_trip_between_error_domains() {
        let rspace = RSpaceError::BugFoundError("rspace bug".to_string());
        let interpreter: InterpreterError = rspace.clone().into();
        assert_eq!(interpreter, InterpreterError::RSpaceError(rspace));
        assert!(interpreter.to_string().starts_with("RSpace Error: "));

        let back: RSpaceError = InterpreterError::ReduceError("r".to_string()).into();
        assert_eq!(
            back,
            RSpaceError::InterpreterError("Reduce error: r".to_string())
        );

        for typed in [
            InterpreterError::OutOfPhlogistonsError,
            InterpreterError::NestingLimitExceeded { limit: 128 },
        ] {
            let crossed: RSpaceError = typed.clone().into();
            let back: InterpreterError = crossed.into();
            assert_eq!(back, typed);
        }

        let io = std::io::Error::other("disk gone");
        let from_io: InterpreterError = io.into();
        assert_eq!(from_io, InterpreterError::IoError("disk gone".to_string()));
    }

    #[test]
    fn illegal_argument_error_names_the_method() {
        assert_eq!(
            illegal_argument_error("nth"),
            InterpreterError::IllegalArgumentError("Incorrect arguments for nth".to_string())
        );
    }

    #[test]
    fn a_membrane_stop_keeps_its_kind_through_the_space() {
        let through: InterpreterError = RSpaceError::from(InterpreterError::FiringExhausted).into();
        assert_eq!(through, InterpreterError::FiringExhausted);
        let other: InterpreterError =
            RSpaceError::from(InterpreterError::ReduceError("r".to_string())).into();
        assert!(matches!(other, InterpreterError::RSpaceError(_)));
    }
}
