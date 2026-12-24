// See rholang/src/main/scala/coop/rchain/rholang/interpreter/compiler/Compiler.scala

use std::collections::HashMap;
use std::sync::Arc;

use lazy_static::lazy_static;
use models::rhoapi::connective::ConnectiveInstance;
use models::rhoapi::Par;
use models::rust::rholang::sorter::par_sort_matcher::ParSortMatcher;
use models::rust::rholang::sorter::sortable::Sortable;
use regex::Regex;

use super::normalize::normalize_ann_proc;
use crate::rust::interpreter::compiler::exports::ProcVisitInputs;
use crate::rust::interpreter::errors::InterpreterError;

lazy_static! {
    static ref FLOAT_RE: Regex = Regex::new(
        r#"(?x)
        (?P<str>"(?:[^"\\]|\\.)*") |
        (?P<backtick>`[^`]*`) |
        (?P<comment>//.*|/\*[\s\S]*?\*/) |
        (?P<float>
            \b\d+\.\d*(?:[eE][+-]?\d+)? |
            \b\d+[eE][+-]?\d+ |
            \.\d+(?:[eE][+-]?\d+)?
        )
        (?P<suffix>[a-zA-Z0-9_]*)
    "#
    )
    .unwrap();
}

pub(crate) fn preprocess_floats(source: &str) -> String {
    FLOAT_RE
        .replace_all(source, |caps: &regex::Captures| {
            if let Some(float) = caps.name("float") {
                let suffix = caps.name("suffix").map(|m| m.as_str()).unwrap_or("");
                if suffix.is_empty() {
                    format!("{}f64", float.as_str())
                } else {
                    // If it has a suffix, keep it as is
                    format!("{}{}", float.as_str(), suffix)
                }
            } else {
                // It's a string, backtick, or comment, keep as is
                caps[0].to_string()
            }
        })
        .to_string()
}

pub struct Compiler;

impl Compiler {
    pub fn source_to_adt(source: &str) -> Result<Par, InterpreterError> {
        Self::source_to_adt_with_normalizer_env(source, HashMap::new())
    }

    pub fn source_to_adt_explicit(
        source: &str,
        normalizer_env: HashMap<String, Par>,
        origin: models::rhoapi::SealOrigin,
    ) -> Result<Par, InterpreterError> {
        let deployer = normalizer_env
            .get("rho:system:deployerId")
            .cloned()
            .unwrap_or_default();
        super::normalizer::cost_accounting::elaborate::within(
            Some(elaboration_of(origin, deployer, false)),
            || Self::source_to_adt_with_normalizer_env(source, normalizer_env),
        )
    }

    pub fn source_to_adt_elaborated(
        source: &str,
        normalizer_env: HashMap<String, Par>,
        origin: models::rhoapi::SealOrigin,
    ) -> Result<Par, InterpreterError> {
        let deployer = normalizer_env
            .get("rho:system:deployerId")
            .cloned()
            .ok_or_else(|| {
                InterpreterError::NormalizerError(
                    "elaboration needs the deployer's identity in the normalizer environment"
                        .to_string(),
                )
            })?;
        let elaboration = elaboration_of(origin, deployer, true);
        super::normalizer::cost_accounting::elaborate::within(Some(elaboration), || {
            Self::source_to_adt_with_normalizer_env(source, normalizer_env)
        })
    }

    /// The skeleton of a program that uses typed channels or terms (G-1):
    /// see `theory_check::as_skeleton`. For a program that uses neither it
    /// is the compiled program. For the gate's reading of a deploy; never
    /// to be run.
    #[cfg(feature = "f1r3lang-ddl")]
    pub fn source_to_skeleton_with_normalizer_env(
        source: &str,
        normalizer_env: HashMap<String, Par>,
    ) -> Result<Par, InterpreterError> {
        super::theory_check::as_skeleton(|| {
            Self::source_to_adt_with_normalizer_env(source, normalizer_env)
        })
    }

    pub fn source_to_adt_with_normalizer_env(
        source: &str,
        normalizer_env: HashMap<String, Par>,
    ) -> Result<Par, InterpreterError> {
        let preprocessed_source = preprocess_floats(source);
        let parser = rholang_parser::RholangParser::new();
        let result = parser.parse(&preprocessed_source);

        match result {
            validated::Validated::Good(procs) => {
                if procs.len() == 1 {
                    let proc = procs.into_iter().next().unwrap();
                    // Before elaboration and normalization, so that it runs
                    // ahead of the two "not yet checked" refusals.
                    let notes = super::sort_check::check_noting(&proc)?;
                    let proc = if super::normalizer::cost_accounting::elaborate::current()
                        .is_some_and(|e| e.pass)
                    {
                        super::normalizer::cost_accounting::elaborate::elaborate(proc, &parser)?
                    } else {
                        proc
                    };
                    #[cfg(feature = "f1r3lang-ddl")]
                    let unsettled_refuse = !super::theory_check::in_skeleton();
                    #[cfg(not(feature = "f1r3lang-ddl"))]
                    let unsettled_refuse = true;
                    super::sort_check::with_notes(notes, unsettled_refuse, || {
                        #[cfg(feature = "f1r3lang-ddl")]
                        let normalized =
                            super::theory_check::with_source(&preprocessed_source, || {
                                super::theory_check::reading_ahead(&parser, &proc, || {
                                    Self::normalize_term(proc, normalizer_env, &parser)
                                })
                            });
                        #[cfg(not(feature = "f1r3lang-ddl"))]
                        let normalized = Self::normalize_term(proc, normalizer_env, &parser);
                        normalized
                    })
                } else {
                    Err(InterpreterError::ParserError(format!(
                        "Expected single process, got {}",
                        procs.len()
                    )))
                }
            }
            validated::Validated::Fail(failures) => {
                // Convert parsing failures to InterpreterError
                let error_messages: Vec<String> = failures
                    .iter()
                    .flat_map(|failure| {
                        failure
                            .errors
                            .iter()
                            .map(|error| format!("{:?} at {:?}", error.error, error.span))
                    })
                    .collect();
                Err(InterpreterError::ParserError(format!(
                    "Parse failed: {}",
                    error_messages.join(", ")
                )))
            }
        }
    }

    fn normalize_term<'a>(
        ast: rholang_parser::ast::AnnProc<'a>,
        normalizer_env: HashMap<String, Par>,
        parser: &'a rholang_parser::RholangParser<'a>,
    ) -> Result<Par, InterpreterError> {
        let normalized_result =
            normalize_ann_proc(&ast, ProcVisitInputs::new(), &normalizer_env, parser)?;

        if normalized_result.free_map.count() > 0 {
            if !normalized_result.free_map.connectives.is_empty() {
                fn connective_instance_to_string(conn: ConnectiveInstance) -> String {
                    match conn {
                        ConnectiveInstance::ConnAndBody(_) => String::from("/\\ (conjunction)"),
                        ConnectiveInstance::ConnOrBody(_) => String::from("\\/ (disjunction)"),
                        ConnectiveInstance::ConnNotBody(_) => String::from("~ (negation)"),
                        _ => format!("{:?}", conn),
                    }
                }

                let connectives: Vec<String> =
                    Arc::unwrap_or_clone(normalized_result.free_map.connectives)
                        .into_iter()
                        .map(|(conn_type, source_position)| {
                            format!(
                                "{} at {}",
                                connective_instance_to_string(conn_type),
                                source_position
                            )
                        })
                        .collect();

                return Err(InterpreterError::TopLevelLogicalConnectivesNotAllowedError(
                    connectives.join(", "),
                ));
            } else if !normalized_result.free_map.wildcards.is_empty() {
                let top_level_wildcard_list: Vec<String> =
                    Arc::unwrap_or_clone(normalized_result.free_map.wildcards)
                        .into_iter()
                        .map(|source_position| format!("_ (wildcard) at {}", source_position))
                        .collect();

                return Err(InterpreterError::TopLevelWildcardsNotAllowedError(
                    top_level_wildcard_list.join(", "),
                ));
            } else {
                let free_variable_list: Vec<String> =
                    Arc::unwrap_or_clone(normalized_result.free_map.level_bindings)
                        .into_iter()
                        .map(|(var_name, var_sort)| {
                            format!("{} at {:?}", var_name, var_sort.source_span)
                        })
                        .collect();

                return Err(InterpreterError::TopLevelFreeVariablesNotAllowedError(
                    free_variable_list.join(", "),
                ));
            }
        }

        let sorted_par = ParSortMatcher::sort_match(&normalized_result.par);
        Ok(sorted_par.term)
    }
}

pub fn elaboration_of(
    origin: models::rhoapi::SealOrigin,
    deployer: Par,
    pass: bool,
) -> super::normalizer::cost_accounting::elaborate::Elaboration {
    super::normalizer::cost_accounting::elaborate::Elaboration {
        origin,
        deployer,
        pass,
    }
}
