use std::borrow::Cow;
use std::sync::{Arc, OnceLock, Weak};

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::tagged_continuation::TaggedCont;
use models::rhoapi::{BindPattern, ListParWithRandom, Par, TaggedContinuation};
use prost::Message;
use rspace_plus_plus::rspace::rspace_interface::FiredContinuation;

use super::accounting::membrane;
use super::accounting::rev_stack::seal;
use super::env::Env;
use super::errors::InterpreterError;
use super::reduce::DebruijnInterpreter;
use super::system_processes::{non_deterministic_ops, RhoDispatchMap};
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
    pub reducer: Arc<OnceLock<Weak<DebruijnInterpreter>>>,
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
    pub(super) fn reducer(&self) -> Result<Arc<DebruijnInterpreter>, InterpreterError> {
        self.reducer
            .get()
            .and_then(|weak| weak.upgrade())
            .ok_or_else(|| InterpreterError::BugFoundError("Reducer not initialized".to_string()))
    }

    pub async fn dispatch(
        &self,
        continuation: impl Into<FiredContinuation<BindPattern, TaggedContinuation>>,
        data_list: Vec<ListParWithRandom>,
        is_replay: bool,
        previous_output: Vec<Par>,
    ) -> Result<DispatchType, InterpreterError> {
        let span = membrane::AttributionSpan::start();
        let mut continuation = continuation.into();
        let record = seal::of_continuation(&continuation)
            .map_err(|e| InterpreterError::ReduceError(e.to_string()))?;
        // A body of its own is taken apart; one that the space shares is read in place.
        let own_body = match &mut continuation {
            FiredContinuation::Taken(TaggedContinuation {
                tagged_cont: Some(TaggedCont::ParBody(par_with_rand)),
                ..
            }) => par_with_rand.body.take(),
            _ => None,
        };
        match &continuation.tagged_cont {
            Some(cont) => match cont {
                TaggedCont::ParBody(par_with_rand) => {
                    let body = match own_body {
                        Some(body) => Cow::Owned(body),
                        None => Cow::Borrowed(unwrap_option_safe(par_with_rand.body.as_ref())?),
                    };
                    let mut randoms =
                        vec![Blake2b512Random::from_bytes(&par_with_rand.random_state)];
                    randoms.extend(
                        data_list
                            .iter()
                            .map(|p| Blake2b512Random::from_bytes(&p.random_state)),
                    );
                    let reducer = self.reducer()?;
                    let history = reducer
                        .reified
                        .fired_body_history(&par_with_rand.random_state, &data_list);
                    let env = build_env(data_list);

                    let firing = match (seal::meter(), record.as_ref()) {
                        (Some(meter), Some(r)) if meter.gates(r) => {
                            let (named, own) =
                                seal::body_facts(&par_with_rand.random_state, Some(&*body), r);
                            Some(membrane::Firing::bounded_by(r.clone(), &named, own))
                        }
                        _ => None,
                    };
                    drop(span);
                    let merged_rand = Blake2b512Random::merge(randoms);
                    let evaluation =
                        seal::within(record, reducer.eval_shared(body, &env, merged_rand));
                    let evaluation = async move {
                        match history {
                            Some(history) => {
                                crate::rust::interpreter::reified::seq::with_history(
                                    history, evaluation,
                                )
                                .await
                            }
                            None => evaluation.await,
                        }
                    };
                    match firing {
                        Some(firing) => {
                            let evaluated =
                                membrane::firing_scope(firing.clone(), evaluation).await;
                            match firing.finish(reducer.cost.comm_ledger()) {
                                membrane::Finished::Exhausted => {
                                    return Err(InterpreterError::FiringExhausted)
                                }
                                membrane::Finished::Within(ops) => {
                                    for op in ops {
                                        op.await?;
                                    }
                                    evaluated?;
                                }
                            }
                        }
                        None => evaluation.await?,
                    }

                    Ok(DispatchType::DeterministicCall)
                }
                TaggedCont::ScalaBodyRef(_ref) => {
                    drop(span);
                    let is_non_deterministic = non_deterministic_ops().contains(_ref);
                    let dispatch_table = self._dispatch_table.read().await;
                    match dispatch_table.get(_ref) {
                        Some(f) => {
                            match f((data_list, is_replay, previous_output)).await {
                                Ok(output) => RholangAndScalaDispatcher::dispatch_type(
                                    is_non_deterministic,
                                    output,
                                ),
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
