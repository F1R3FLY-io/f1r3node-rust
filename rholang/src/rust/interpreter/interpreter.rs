use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::Par;
use rspace_plus_plus::rspace::merger::merging_logic::MergeType;
use tokio::sync::RwLock;
use tracing::{event, Level};

use super::accounting::_cost;
use super::accounting::costs::{parsing_cost, Cost};
use super::compiler::compiler::Compiler;
use super::errors::InterpreterError;
use super::metrics_constants::{
    INJ_ATTEMPT_BUILD_NORMALIZED_TERM_TIME_METRIC, INJ_ATTEMPT_CHARGE_PARSING_COST_TIME_METRIC,
    INJ_ATTEMPT_REDUCE_TERM_TIME_METRIC, INJ_ATTEMPT_SET_INITIAL_COST_TIME_METRIC,
    INTERPRETER_METRICS_SOURCE,
};
use super::reduce::DebruijnInterpreter;

//See rholang/src/main/scala/coop/rchain/rholang/interpreter/Interpreter.scala

// NOTE: Manual marks are used instead of trace_i() for async operations.
// This is the correct pattern for async code and matches Scala's Span[F].traceI() semantics.
#[derive(Clone, Debug, Default)]
pub struct EvaluateResult {
    pub cost: Cost,
    pub errors: Vec<InterpreterError>,
    pub mergeable: HashMap<Par, MergeType>,
}

impl EvaluateResult {
    /// Whether this cost is the work the evaluation did, so its searches add
    /// to it. A failure reported at its parsing cost or its whole limit
    /// already reports what play did, and a replay that stopped there may not
    /// have reached every operation play's log records.
    pub fn pays_for_search(&self) -> bool {
        self.errors.iter().all(|error| {
            matches!(error, InterpreterError::UserAbortError) || charged_for_work_done(error)
        })
    }

    /// Adds what a replayed evaluation's searches cost, which play charged as
    /// it went and replay recomputes from the log. An evaluation the searches
    /// take past `phlo_limit` is out of phlo at the limit, as play reports it.
    /// `credits` are the refunds the evaluation held: the limit applies to the
    /// charges alone, as in play.
    pub fn charge_search(&mut self, search: Cost, phlo_limit: i64, credits: i64) {
        if !self.pays_for_search() {
            return;
        }
        let charged = self
            .cost
            .value
            .checked_add(credits)
            .and_then(|charged| charged.checked_add(search.value));
        match charged {
            Some(charged) if charged <= phlo_limit => {
                self.cost = Cost::create(charged - credits, self.cost.operation.clone());
            }
            _ => {
                self.cost = Cost::create(phlo_limit, self.cost.operation.clone());
                self.errors = vec![InterpreterError::OutOfPhlogistonsError];
                self.mergeable.clear();
            }
        }
    }
}

#[allow(async_fn_in_trait)]
pub trait Interpreter {
    async fn inj_attempt(
        &self,
        reducer: &DebruijnInterpreter,
        term: &str,
        initial_phlo: Cost,
        normalizer_env: HashMap<String, Par>,
        rand: Blake2b512Random,
    ) -> Result<EvaluateResult, InterpreterError>;
}

pub struct InterpreterImpl {
    c: _cost,
    merge_chs: Arc<RwLock<HashMap<Par, MergeType>>>,
    /// Where the theory check finds installed theories. `None`: the check
    /// does not run and typed channels and terms are refused as before.
    #[cfg(feature = "f1r3lang-ddl")]
    theories: Option<Arc<dyn super::compiler::theory_check::TheoryLookup>>,
}

impl Interpreter for InterpreterImpl {
    async fn inj_attempt(
        &self,
        reducer: &DebruijnInterpreter,
        term: &str,
        initial_phlo: Cost,
        normalizer_env: HashMap<String, Par>,
        rand: Blake2b512Random,
    ) -> Result<EvaluateResult, InterpreterError> {
        let parsing_cost = parsing_cost(term);
        let elaboration = if reducer.take_elaboration() {
            reducer.elaboration_origin().await
        } else {
            None
        };

        let evaluation_result: Result<EvaluateResult, InterpreterError> = {
            // Phase: set-initial-cost
            {
                let phase_start = Instant::now();
                event!(
                    Level::DEBUG,
                    mark = "started-set-initial-cost",
                    "inj_attempt"
                );
                self.c.set(initial_phlo.clone());
                event!(
                    Level::DEBUG,
                    mark = "finished-set-initial-cost",
                    "inj_attempt"
                );
                metrics::histogram!(
                    INJ_ATTEMPT_SET_INITIAL_COST_TIME_METRIC,
                    "source" => INTERPRETER_METRICS_SOURCE
                )
                .record(phase_start.elapsed().as_secs_f64());
            }

            // Phase: charge-parsing-cost. Charge can fail (OutOfPhlogistons);
            // convert that into an EvaluateResult with errors to mirror the
            // monadic error handling in the Scala reference.
            {
                let phase_start = Instant::now();
                event!(
                    Level::DEBUG,
                    mark = "started-charge-parsing-cost",
                    "inj_attempt"
                );
                if let Err(e) = self.c.charge(parsing_cost.clone()) {
                    event!(
                        Level::DEBUG,
                        mark = "failed-charge-parsing-cost",
                        "inj_attempt"
                    );
                    metrics::histogram!(
                        INJ_ATTEMPT_CHARGE_PARSING_COST_TIME_METRIC,
                        "source" => INTERPRETER_METRICS_SOURCE
                    )
                    .record(phase_start.elapsed().as_secs_f64());
                    return self.handle_error(initial_phlo.clone(), parsing_cost.clone(), e);
                }
                event!(
                    Level::DEBUG,
                    mark = "finished-charge-parsing-cost",
                    "inj_attempt"
                );
                metrics::histogram!(
                    INJ_ATTEMPT_CHARGE_PARSING_COST_TIME_METRIC,
                    "source" => INTERPRETER_METRICS_SOURCE
                )
                .record(phase_start.elapsed().as_secs_f64());
            }

            // Phase: build-normalized-term — parse the source string into an
            // AST.
            let parsed = {
                let phase_start = Instant::now();
                event!(
                    Level::DEBUG,
                    mark = "started-build-normalized-term",
                    "inj_attempt"
                );
                let compile = || match elaboration.clone() {
                    Some(origin) => {
                        Compiler::source_to_adt_elaborated(term, normalizer_env, origin)
                    }
                    None => Compiler::source_to_adt_with_normalizer_env(term, normalizer_env),
                };
                // The theory check (T-3d) runs inside the compile step, the
                // same step in play and in replay. Each term body is charged
                // at the parsing rate before it is parsed.
                #[cfg(feature = "f1r3lang-ddl")]
                let compiled = {
                    use super::compiler::theory_check::{self, TheoryContext};
                    let context = self.theories.clone().map(|lookup| {
                        let cost = self.c.clone();
                        TheoryContext {
                            lookup,
                            charge: Arc::new(move |body: &str| {
                                cost.charge(super::accounting::costs::parsing_cost(body))
                            }),
                            allowance: theory_check::CONVERSION_ALLOWANCE,
                        }
                    });
                    theory_check::within(context, compile)
                };
                #[cfg(not(feature = "f1r3lang-ddl"))]
                let compiled = compile();
                let result = match compiled {
                    Ok(p) => {
                        event!(
                            Level::DEBUG,
                            mark = "finished-build-normalized-term",
                            "inj_attempt"
                        );
                        Ok(p)
                    }
                    Err(e) => {
                        event!(
                            Level::DEBUG,
                            mark = "failed-build-normalized-term",
                            "inj_attempt"
                        );
                        Err(self.handle_error(
                            initial_phlo.clone(),
                            parsing_cost.clone(),
                            match e {
                                // From the theory check: the deploy ran out
                                // of phlo paying for a term body, or a term
                                // or typed channel was not accepted. Kept as
                                // they are so each is billed by its own rule.
                                e @ (InterpreterError::OutOfPhlogistonsError
                                | InterpreterError::TheoryError { .. }) => e,
                                e => InterpreterError::ParserError(e.to_string()),
                            },
                        ))
                    }
                };
                metrics::histogram!(
                    INJ_ATTEMPT_BUILD_NORMALIZED_TERM_TIME_METRIC,
                    "source" => INTERPRETER_METRICS_SOURCE
                )
                .record(phase_start.elapsed().as_secs_f64());
                match result {
                    Ok(p) => p,
                    Err(err) => return err,
                }
            };
            // Reset mergeable-channel tracking before reducing the new term.
            {
                let mut merge_chs_lock = self.merge_chs.write().await;
                merge_chs_lock.clear();
            }
            // Phase: reduce-term — execute the parsed AST through RSpace.
            let phase_start = Instant::now();
            event!(Level::DEBUG, mark = "started-reduce-term", "inj_attempt");
            let reduce_result = match &elaboration {
                Some(origin)
                    if !crate::rust::interpreter::reduce::is_elaborated_deployment(
                        &parsed, origin,
                    ) =>
                {
                    Err(InterpreterError::ReduceError(
                        "a user deployment reaches the reducer only in its elaborated form"
                            .to_string(),
                    ))
                }
                _ => reducer.inj(parsed, rand).await,
            };
            metrics::histogram!(
                INJ_ATTEMPT_REDUCE_TERM_TIME_METRIC,
                "source" => INTERPRETER_METRICS_SOURCE
            )
            .record(phase_start.elapsed().as_secs_f64());
            match reduce_result {
                Ok(()) => {
                    event!(Level::DEBUG, mark = "finished-reduce-term", "inj_attempt");
                    let mergeable_channels = { self.merge_chs.read().await.clone() };

                    Ok(EvaluateResult {
                        cost: self.net_cost(&initial_phlo),
                        errors: Vec::new(),
                        mergeable: mergeable_channels,
                    })
                }
                Err(e) => {
                    event!(Level::DEBUG, mark = "failed-reduce-term", "inj_attempt");
                    self.handle_error(initial_phlo.clone(), parsing_cost.clone(), e)
                }
            }
        };
        evaluation_result
    }
}

impl InterpreterImpl {
    pub fn new(cost: _cost, merge_chs: Arc<RwLock<HashMap<Par, MergeType>>>) -> InterpreterImpl {
        InterpreterImpl {
            c: cost,
            merge_chs,
            #[cfg(feature = "f1r3lang-ddl")]
            theories: None,
        }
    }

    #[cfg(feature = "f1r3lang-ddl")]
    pub fn with_theories(
        mut self,
        theories: Option<Arc<dyn super::compiler::theory_check::TheoryLookup>>,
    ) -> InterpreterImpl {
        self.theories = theories;
        self
    }

    /// What the evaluation charged, less the refunds it held.
    fn net_cost(&self, initial_phlo: &Cost) -> Cost {
        let charged = initial_phlo.clone() - self.c.get();
        Cost::create(
            charged.value.saturating_sub(self.c.credits()),
            charged.operation,
        )
    }

    fn handle_error(
        &self,
        initial_cost: Cost,
        parsing_cost: Cost,
        error: InterpreterError,
    ) -> Result<EvaluateResult, InterpreterError> {
        match error {
            // Parsing error consumes only parsing cost
            InterpreterError::ParserError(_) | InterpreterError::MixedJoinBindKinds { .. } => {
                Ok(EvaluateResult {
                    cost: parsing_cost,
                    errors: vec![error],
                    mergeable: HashMap::new(),
                })
            }

            // A theory error is found after the source and some term bodies
            // have been charged for parsing: the deploy pays what was charged.
            InterpreterError::TheoryError { .. } => Ok(EvaluateResult {
                cost: self.net_cost(&initial_cost),
                errors: vec![error],
                mergeable: HashMap::new(),
            }),

            // For Out Of Phlogistons error initial cost is used because evaluated cost can be higher
            // all phlos are consumed
            InterpreterError::OutOfPhlogistonsError => Ok(EvaluateResult {
                cost: initial_cost,
                errors: vec![error],
                mergeable: HashMap::new(),
            }),

            // User triggered abort - execution failed, return cost consumed so far
            InterpreterError::UserAbortError => Ok(EvaluateResult {
                cost: self.net_cost(&initial_cost),
                errors: vec![error],
                mergeable: HashMap::new(),
            }),

            // The deploy's own errors, alone or together: it pays for the work done
            error if charged_for_work_done(&error) => Ok(EvaluateResult {
                cost: self.net_cost(&initial_cost),
                errors: match error {
                    InterpreterError::AggregateError { interpreter_errors } => interpreter_errors,
                    error => vec![error],
                },
                mergeable: HashMap::new(),
            }),

            // InterpreterError(s) - multiple errors are result of parallel execution
            InterpreterError::AggregateError { interpreter_errors } => Ok(EvaluateResult {
                cost: initial_cost,
                errors: interpreter_errors,
                mergeable: HashMap::new(),
            }),

            // TODO: Review why 'Compiler::source_to_adt_with_normalizer_env' doesn't pick this up
            // See 'compute_state_should_capture_rholang_parsing_errors_and_charge_for_parsing'
            InterpreterError::OperatorNotDefined {
                op: _,
                other_type: _,
            } => Ok(EvaluateResult {
                cost: parsing_cost,
                errors: vec![error],
                mergeable: HashMap::new(),
            }),

            // TODO: Review why 'Compiler::source_to_adt_with_normalizer_env' doesn't pick this up
            // See 'compute_state_should_capture_rholang_parsing_errors_and_charge_for_parsing'
            InterpreterError::OperatorExpectedError {
                op: _,
                expected: _,
                other_type: _,
            } => Ok(EvaluateResult {
                cost: parsing_cost,
                errors: vec![error],
                mergeable: HashMap::new(),
            }),

            // InterpreterError is returned as a result
            _ => Ok(EvaluateResult {
                cost: initial_cost,
                errors: vec![error],
                mergeable: HashMap::new(),
            }),
        }
    }
}

/// Whether `error` is charged for the work done rather than the full limit:
/// a non-bool `if` condition or a URN the node does not provide, or parallel
/// errors that are all of these.
fn charged_for_work_done(error: &InterpreterError) -> bool {
    match error {
        InterpreterError::IfConditionTypeError { .. }
        | InterpreterError::UnknownUrnError { .. } => true,
        InterpreterError::AggregateError { interpreter_errors } => {
            !interpreter_errors.is_empty() && interpreter_errors.iter().all(charged_for_work_done)
        }
        _ => false,
    }
}
