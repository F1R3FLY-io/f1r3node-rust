use std::sync::{Arc, OnceLock, Weak};

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::tagged_continuation::TaggedCont;
use models::rhoapi::{ListParWithRandom, Par, TaggedContinuation};
use prost::Message;

// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item 6).
// Changed by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10): the
// import also names `close_firing`. It was:
// use super::accounting::firing::{comm_scope, dispatched_comm, firing_plan, FiringScope};
use super::accounting::firing::{
    close_firing, comm_scope, dispatched_comm, firing_plan, FiringScope,
};
use super::env::Env;
use super::errors::InterpreterError;
use super::reduce::ReducerCore;
// Changed by DR-114: native funded execution has its own recorded set.
// use super::system_processes::{non_deterministic_ops, RhoDispatchMap};
use super::system_processes::{is_native_recorded_op, non_deterministic_ops, RhoDispatchMap};
use super::unwrap_option_safe;

pub fn build_env(data_list: Vec<ListParWithRandom>) -> Env<Par> {
    let pars: Vec<Par> = data_list.into_iter().flat_map(|list| list.pars).collect();
    let mut env = Env::new();

    for par in pars {
        env = env.put(par);
    }

    env
}

#[derive(Clone)]
pub struct RholangAndScalaDispatcher {
    pub _dispatch_table: RhoDispatchMap,
    pub reducer: Arc<OnceLock<Weak<ReducerCore>>>,
}

pub type RhoDispatch = Arc<RholangAndScalaDispatcher>;

pub enum DispatchType {
    NonDeterministicCall(Vec<Vec<u8>>),
    /// Indicates a non-deterministic process failed during execution.
    /// Contains the error wrapped for proper replay handling.
    FailedNonDeterministicCall(InterpreterError),
    DeterministicCall,
    Skip,
}

impl RholangAndScalaDispatcher {
    // Changed by the dev merge of 2026-11-18 (DR-138): the branch's cell holds
    // the shared `ReducerCore`, so dev's accessor returns that core.
    // pub(super) fn reducer(&self) -> Result<Arc<DebruijnInterpreter>, InterpreterError> {
    pub(super) fn reducer(&self) -> Result<Arc<ReducerCore>, InterpreterError> {
        self.reducer
            .get()
            .and_then(|weak| weak.upgrade())
            .ok_or_else(|| InterpreterError::BugFoundError("Reducer not initialized".to_string()))
    }

    pub async fn dispatch(
        &self,
        continuation: TaggedContinuation,
        data_list: Vec<ListParWithRandom>,
        is_replay: bool,
        previous_output: Vec<Par>,
    ) -> Result<DispatchType, InterpreterError> {
        // DR-101: a continuation sealed by system authority alone runs a system body.
        let system_body = continuation
            .cost_authority
            .as_ref()
            .is_some_and(crate::rust::interpreter::accounting::authority::is_system_seal);
        // Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item 6; design
        // item 8): the firing that the continuation starts, planned before the match moves it.
        let firing = self.firing_scope(&continuation, &data_list)?;
        match continuation.tagged_cont {
            Some(cont) => match cont {
                TaggedCont::ParBody(par_with_rand) => {
                    let mut randoms =
                        vec![Blake2b512Random::from_bytes(&par_with_rand.random_state)];
                    randoms.extend(
                        data_list
                            .iter()
                            .map(|p| Blake2b512Random::from_bytes(&p.random_state)),
                    );

                    let reducer = self.reducer()?;
                    let body = unwrap_option_safe(par_with_rand.body)?;
                    let merged_rand = Blake2b512Random::merge(randoms);
                    // Added by G3 (DR-135): the body runs for the owner of its
                    // seal, and a system body for its caller (R1, A1). Without an
                    // owner binding the context is the DR-101 flag alone.
                    // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308):
                    // a system body has no caller and runs in residue mode with no owner, and the
                    // context reads no data. It was:
                    // let context =
                    //     crate::rust::interpreter::accounting::owner_funding::fired_body_context(
                    //         &reducer.metering.budget(),
                    //         continuation.cost_authority.as_ref(),
                    //         &data_list,
                    //         system_body,
                    //     )?;
                    let context =
                        crate::rust::interpreter::accounting::owner_funding::fired_body_context(
                            &reducer.metering.budget(),
                            continuation.cost_authority.as_ref(),
                            system_body,
                        )?;
                    // Changed by G3 (DR-135): the body takes its context.
                    // reducer
                    //     .eval_continuation(body, env, merged_rand, system_body)
                    //     .await?;
                    let env = build_env(data_list);
                    // Changed by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2
                    // items 3 and 6; design item 8): a body with a firing plan runs in its firing
                    // scope, which finishes after the body's tasks. It was:
                    // reducer
                    //     .eval_continuation(body, env, merged_rand, context)
                    //     .await?;
                    match firing {
                        Some(scope) => {
                            reducer
                                .run_in_firing(
                                    scope,
                                    reducer.eval_continuation(body, env, merged_rand, context),
                                )
                                .await?
                        }
                        None => {
                            reducer
                                .eval_continuation(body, env, merged_rand, context)
                                .await?
                        }
                    }

                    Ok(DispatchType::DeterministicCall)
                }
                TaggedCont::ScalaBodyRef(_ref) => {
                    // Changed by DR-114: native funded execution records and
                    // replays its own set of external-service processes.
                    // let is_non_deterministic = non_deterministic_ops().contains(&_ref);
                    let native = self.native_execution_active();
                    let is_non_deterministic = if native {
                        is_native_recorded_op(_ref)
                    } else {
                        non_deterministic_ops().contains(&_ref)
                    };
                    let dispatch_table = self._dispatch_table.read().await;
                    match dispatch_table.get(&_ref) {
                        Some(f) => {
                            match f((data_list, is_replay, previous_output)).await {
                                Ok(output) => RholangAndScalaDispatcher::dispatch_type(
                                    is_non_deterministic,
                                    output,
                                ),
                                // Added by DR-114: in native funded execution a
                                // recorded reply that cannot be produced keeps its
                                // record, and a malformed system-process call is a
                                // classified user failure (§4.1 option A).
                                Err(e) if native => match e {
                                    e @ InterpreterError::ProduceFailureWithOutput { .. }
                                        if is_non_deterministic =>
                                    {
                                        Ok(DispatchType::FailedNonDeterministicCall(e))
                                    }
                                    InterpreterError::IllegalArgumentError(message) => {
                                        Err(InterpreterError::SystemProcessShapeError(message))
                                    }
                                    e => Err(e),
                                },
                                Err(e) if is_non_deterministic => {
                                    // Non-deterministic process failed - return FailedNonDeterministicCall
                                    // so the produce event can be marked as failed for replay safety
                                    Ok(DispatchType::FailedNonDeterministicCall(e))
                                }
                                Err(e) => Err(e),
                            }
                        }
                        None => Err(InterpreterError::BugFoundError(format!(
                            "dispatch: no function for {}",
                            _ref,
                        ))),
                    }
                }
            },
            None => Ok(DispatchType::Skip),
        }
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item 6; design
    /// items 6 and 8; R3-8): the scope of the firing that `continuation` starts with `data_list`,
    /// when the run has owner funding and the continuation has a firing plan. Its id is the COMM
    /// attempt of the dispatched COMM.
    fn firing_scope(
        &self,
        continuation: &TaggedContinuation,
        data_list: &[ListParWithRandom],
    ) -> Result<Option<Arc<FiringScope>>, InterpreterError> {
        // Changed by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request
        // R-10): the random state of the body names a firing of the close. It was:
        // let Some(TaggedCont::ParBody(_)) = continuation.tagged_cont.as_ref() else {
        let Some(TaggedCont::ParBody(body)) = continuation.tagged_cont.as_ref() else {
            return Ok(None);
        };
        let reducer = self.reducer()?;
        let budget = reducer.metering.budget();
        let Some(binding) = budget.owner_binding() else {
            return Ok(None);
        };
        let mut data = Vec::with_capacity(data_list.len());
        data.extend(data_list.iter());
        match firing_plan(&binding, &budget, continuation, &data)? {
            // Changed by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request
            // R-10; rev1 Point 6): a firing of the close is collected when it finishes. It was:
            // Some(plan) => Ok(Some(Arc::new(comm_scope(plan, dispatched_comm())?))),
            Some(plan) => {
                let close = close_firing(&budget, &plan, body, data_list)?;
                Ok(Some(Arc::new(
                    comm_scope(plan, dispatched_comm())?.collected_by(close),
                )))
            }
            None => Ok(None),
        }
    }

    /// Added by DR-114: whether the reducer runs native funded execution.
    pub(crate) fn native_execution_active(&self) -> bool {
        self.reducer
            .get()
            .and_then(|weak| weak.upgrade())
            .is_some_and(|reducer| reducer.metering.budget().native_execution_active())
    }

    fn dispatch_type(
        is_non_deterministic: bool,
        output: Vec<Par>,
    ) -> Result<DispatchType, InterpreterError> {
        if is_non_deterministic {
            Ok(DispatchType::NonDeterministicCall(
                output.iter().map(|p| p.encode_to_vec()).collect(),
            ))
        } else {
            Ok(DispatchType::DeterministicCall)
        }
    }
}
