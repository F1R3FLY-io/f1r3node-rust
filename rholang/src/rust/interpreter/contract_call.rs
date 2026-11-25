use std::pin::Pin;

// Changed by the dev merge of 2026-11-18 (DR-138): the reducer computes the
// reply's introduction authority.
// use models::rhoapi::{CostAuthority, ListParWithRandom, Par};
use models::rhoapi::{ListParWithRandom, Par};
use prost::Message;

use super::dispatch::{DispatchType, RhoDispatch};
use super::errors::InterpreterError;
// Changed by the dev merge of 2026-11-18 (DR-138): the reply goes through the
// reducer's produce (dev PR #856), and the reducer owns the execution space.
// use super::execution_space::ExecutionSpace;

/**
 * This is a tool for unapplying the messages sent to the system contracts.
 *
 * The unapply returns (Producer, Seq[Par]).
 *
 * The Producer is the function with the signature (Seq[Par], Par) => F[Unit] which can be used to send a message
 * through a channel. The first argument with type Seq[Par] is the content of the message and the second argument is
 * the channel.
 *
 * Note that the random generator and the sequence number extracted from the incoming message are required for sending
 * messages back to the caller so they are given as the first argument list to the produce function.
 *
 * The Seq[Par] returned by unapply contains the message content and can be further unapplied as needed to match the
 * required signature.
 *
 * The reply is sent through the reducer's produce, so a COMM it fires is handled exactly like one fired by a
 * Rholang send.
 *
 * @param dispatcher the dispatcher
 *
 * See rholang/src/main/scala/coop/rchain/rholang/interpreter/ContractCall.scala
 */
pub struct ContractCall {
    // Changed by the dev merge of 2026-11-18 (DR-138): the reply goes through
    // the reducer's produce (dev PR #856), and the reducer owns the space.
    // pub space: ExecutionSpace,
    pub dispatcher: RhoDispatch,
}

pub type Producer = Box<
    dyn FnOnce(
            &[Par],
            &Par,
        )
            -> Pin<Box<dyn futures::Future<Output = Result<Vec<Par>, InterpreterError>> + Send>>
        + Send,
>;

impl ContractCall {
    pub fn unapply(
        &self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Option<(Producer, bool, Vec<Par>, Vec<Par>)> {
        if contract_args.0.len() == 1 {
            let (args, rand, authority, is_replay, previous) = (
                contract_args.0[0].pars.clone(),
                contract_args.0[0].random_state.clone(),
                contract_args.0[0].cost_authority.clone(),
                contract_args.1,
                contract_args.2,
            );

            let dispatcher = self.dispatcher.clone();
            let produce = Box::new(move |values: &[Par], ch: &Par| {
                // Changed by the dev merge of 2026-11-18 (DR-138): the producer
                // runs once, so it moves its inputs instead of cloning them.
                // let space = space.clone();
                // let rand = rand.clone();
                // let authority = authority.clone();
                // // clone inputs locally to satisfy ownership of underlying APIs
                let values_vec: Vec<Par> = values.to_vec();
                let ch_cloned: Par = ch.clone();
                Box::pin(async move {
                    let reducer = dispatcher.reducer()?;
                    // Added by the dev merge of 2026-11-18 (DR-138): the branch's
                    // produce also takes the introduction authority and the
                    // measurement. The reply stores the seal of the call, so it
                    // registers that seal as the deployment resolves it, as a
                    // send registers the authority that its seal resolves to. A
                    // peek that the reply fires restores the reply with the same
                    // authority (`produce_peeks`). A call without a seal registers
                    // the fallback region, which every reply got before the merge,
                    // when replies did not go through the reducer.
                    let introduction_authority =
                        reducer.seal_introduction_authority(authority.as_ref(), &rand)?;
                    let dispatch_type = reducer
                        .produce(
                            ch_cloned,
                            ListParWithRandom {
                                pars: values_vec,
                                random_state: rand,
                                cost_authority: authority,
                                cost_stack: None,
                            },
                            false,
                            // CostAuthority::default(),
                            introduction_authority,
                            None,
                        )
                        .await?;

                    match dispatch_type {
                        DispatchType::NonDeterministicCall(items) => items
                            .iter()
                            .map(|p| {
                                Par::decode(&p[..])
                                    .map_err(|e| InterpreterError::DecodeError(e.to_string()))
                            })
                            .collect::<Result<Vec<_>, _>>(),
                        DispatchType::FailedNonDeterministicCall(e) => Err(e),
                        DispatchType::DeterministicCall => Ok(Vec::new()),
                        DispatchType::Skip => Ok(Vec::new()),
                    }
                })
                    as Pin<
                        Box<
                            dyn futures::Future<Output = Result<Vec<Par>, InterpreterError>> + Send,
                        >,
                    >
            });

            Some((produce, is_replay, previous, args))
        } else {
            None
        }
    }
}
