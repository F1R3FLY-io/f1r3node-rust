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
    EncodeError(String),
    DecodeError(String),
    UnexpectedBundleContent(String),
    UnrecognizedNormalizerError(String),
    OutOfPhlogistonsError,
    /// Added by DR-113: a native charge exceeds the signed phlo limit. It is a
    /// classified user failure.
    SignedLimitExhausted,
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): an event of
    /// the run does not fit the evidence limits. The recording names the event, and the run
    /// fails as a classified user failure.
    RecordingLimitExceeded,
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
    /// Added by DR-114 (§4.1 option A): native funded execution received a
    /// malformed system-process call: a wrong argument, or a persistent send
    /// to a recorded process. It depends only on the user's term, so it is a
    /// classified user failure.
    SystemProcessShapeError(String),
    /// Added by DR-128 (bug 11414): a `/` or `%` divisor is zero. The result
    /// depends only on the user's operands, so it is a classified user
    /// failure.
    DivisionByZero(String),
    /// Added by DR-128 (bug 11414): an integer result does not fit its
    /// operand type. It is a classified user failure.
    ArithmeticOverflow(String),
    /// Added by DR-128 (bug 11414): an integer method argument lies outside
    /// the method's domain, such as an `nth` index past the end or a negative
    /// `dropHead` count. It is a classified user failure.
    ArgumentOutOfRange(String),
    /// Added by DR-128 (bug 11414): a send or a receive uses a bundle without
    /// that permission. It is a classified user failure.
    BundlePermissionError(String),
    /// Added by DR-128 (bug 11414): an operand, receiver or argument has a
    /// type or shape that the operation rejects. It is a classified user
    /// failure.
    ValueTypeError(String),
    /// Added by DR-128 (bug 11414): a process breaks a structural rule at
    /// evaluation: it has more than 32767 terms. It is a classified user
    /// failure.
    TermStructureError(String),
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
    // Changed by the ca-canary merge of 2026-11-25 (DR-140 item 2; step 6): the declared limit is
    // kept, so the normalizer no longer refuses it. It was:
    // /// Added by the dev merge of 2026-11-18 (DR-138, P-LIMIT): a signed term
    // /// declares a per-firing phlo limit (`; n`, Decision 127). This node does
    // /// not enforce firing limits yet, so the normalizer refuses the term
    // /// instead of ignoring its declared bound.
    // DeclaredFiringLimitUnsupported {
    //     limit: u64,
    // },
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

            InterpreterError::SignedLimitExhausted => {
                write!(f, "Computation exhausted its signed phlo limit.")
            }

            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a).
            InterpreterError::RecordingLimitExceeded => {
                write!(f, "An event of the run exceeds its evidence limits.")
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

            // Added by DR-128 (bug 11414): each user variant keeps the text of
            // the reduce error that it replaces.
            InterpreterError::DivisionByZero(msg)
            | InterpreterError::ArithmeticOverflow(msg)
            | InterpreterError::ArgumentOutOfRange(msg)
            | InterpreterError::BundlePermissionError(msg)
            | InterpreterError::ValueTypeError(msg)
            | InterpreterError::TermStructureError(msg) => write!(f, "Reduce error: {}", msg),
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

            InterpreterError::SystemProcessShapeError(msg) => {
                write!(f, "Illegal system process call: {}", msg)
            }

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
            } // Changed by the ca-canary merge of 2026-11-25 (DR-140 item 2; step 6): the declared
              // limit is kept, so the variant is disabled. It was:
              // // Added by the dev merge of 2026-11-18 (DR-138, P-LIMIT).
              // InterpreterError::DeclaredFiringLimitUnsupported { limit } => write!(
              //     f,
              //     "Normalizer error: a signed term declares the per-firing phlo limit {}, which \
              //      this node does not enforce",
              //     limit
              // ),
        }
    }
}

impl From<RSpaceError> for InterpreterError {
    fn from(err: RSpaceError) -> InterpreterError {
        match err {
            RSpaceError::OutOfPhlogistons => InterpreterError::OutOfPhlogistonsError,
            RSpaceError::SignedLimitExhausted => InterpreterError::SignedLimitExhausted,
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a).
            RSpaceError::RecordingLimitExceeded => InterpreterError::RecordingLimitExceeded,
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
            InterpreterError::OutOfPhlogistonsError => Self::OutOfPhlogistons,
            InterpreterError::SignedLimitExhausted => Self::SignedLimitExhausted,
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a).
            InterpreterError::RecordingLimitExceeded => Self::RecordingLimitExceeded,
            InterpreterError::NestingLimitExceeded { limit } => {
                Self::NestingLimitExceeded { limit }
            }
            InterpreterError::RSpaceError(error) => error,
            other => Self::InterpreterError(other.to_string()),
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
                InterpreterError::SystemProcessShapeError("s".to_string()),
                "Illegal system process call: s".to_string(),
            ),
            (
                InterpreterError::IoError("i".to_string()),
                "IO error: i".to_string(),
            ),
            (
                InterpreterError::CanNotReplayFailedNonDeterministicProcess,
                "Cannot replay failed non-deterministic process".to_string(),
            ),
            // Changed by the ca-canary merge of 2026-11-25 (DR-140 item 2; step 6): the declared
            // limit is kept, so the variant is disabled. It was:
            // // Added by the dev merge of 2026-11-18 (DR-138, P-LIMIT).
            // (
            //     InterpreterError::DeclaredFiringLimitUnsupported { limit: 7 },
            //     "Normalizer error: a signed term declares the per-firing phlo limit 7, which \
            //      this node does not enforce"
            //         .to_string(),
            // ),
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
    fn resource_errors_keep_their_class_across_rspace() {
        let expected = InterpreterError::OutOfPhlogistonsError;
        let transported = RSpaceError::from(expected.clone());
        assert_eq!(InterpreterError::from(transported), expected);
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): both error
    // forms of a refused evidence event convert to each other, so the class survives every hop
    // between the interpreter and rspace.
    #[test]
    fn recording_limit_keeps_its_class_across_rspace() {
        let mut transported = InterpreterError::RecordingLimitExceeded;
        for _ in 0..8 {
            let crossed = RSpaceError::from(transported);
            assert_eq!(crossed, RSpaceError::RecordingLimitExceeded);
            transported = InterpreterError::from(crossed);
        }
        assert_eq!(transported, InterpreterError::RecordingLimitExceeded);
        assert_eq!(
            InterpreterError::from(RSpaceError::RecordingLimitExceeded),
            InterpreterError::RecordingLimitExceeded
        );
    }

    proptest::proptest! {
        #[test]
        fn error_transport_preserves_class_at_every_hop(
            signed_limit in proptest::bool::ANY,
            hops in 0usize..256,
            wrapped in proptest::bool::ANY,
        ) {
            let expected = if signed_limit {
                RSpaceError::SignedLimitExhausted
            } else {
                RSpaceError::OutOfPhlogistons
            };
            let mut transported = expected.clone();
            for _ in 0..hops {
                let interpreter = if wrapped {
                    InterpreterError::RSpaceError(transported)
                } else {
                    InterpreterError::from(transported)
                };
                transported = RSpaceError::from(interpreter);
                proptest::prop_assert_eq!(&transported, &expected);
            }
        }

        #[test]
        fn opaque_errors_never_gain_resource_authority(
            suffix in ".{0,80}",
            hops in 0usize..64,
        ) {
            for prefix in ["Out of phlogistons", "Host work budget rejected evaluation."] {
                let expected = RSpaceError::InterpreterError(format!("{prefix}{suffix}"));
                let mut transported = expected.clone();
                for _ in 0..hops {
                    transported = RSpaceError::from(InterpreterError::from(transported));
                    proptest::prop_assert_eq!(&transported, &expected);
                }
            }
        }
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
