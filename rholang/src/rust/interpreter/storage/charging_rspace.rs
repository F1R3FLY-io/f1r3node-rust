// See rholang/src/main/scala/coop/rchain/rholang/interpreter/storage/ChargingRSpace.scala

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use async_trait::async_trait;
use models::rhoapi::{BindPattern, ListParWithRandom, Par, TaggedContinuation};
use rspace_plus_plus::rspace::checkpoint::{Checkpoint, SoftCheckpoint};
use rspace_plus_plus::rspace::errors::RSpaceError;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::internal::{Datum, Row, WaitingContinuation};
use rspace_plus_plus::rspace::rspace_interface::{
    ContResult, ISpace, MaybeConsumeResult, MaybeProduceResult, RSpaceResult,
};
use rspace_plus_plus::rspace::search_charge::{self, SearchCharger, SearchWork};
use rspace_plus_plus::rspace::trace::event::Produce;
use rspace_plus_plus::rspace::trace::Log;
use rspace_plus_plus::rspace::util::unpack_option;

use crate::rust::interpreter::accounting::_cost;
use crate::rust::interpreter::accounting::costs::{
    comm_copy_cost, comm_event_storage_cost, event_storage_cost, search_cost, storage_cost_consume,
    storage_cost_produce, Cost,
};
use crate::rust::interpreter::errors::InterpreterError;
use crate::rust::interpreter::nesting::check_nesting;

pub struct ChargingRSpace;

tokio::task_local! {
    static REISSUE: ();
}

/// Runs `operation`, a persistent send or receive issued again after its COMM
/// fired. Its first issue paid for its storage, so it pays none.
pub async fn reissued<F: std::future::Future>(operation: F) -> F::Output {
    REISSUE.scope((), operation).await
}

fn is_reissue() -> bool { REISSUE.try_with(|_| ()).is_ok() }

impl ChargingRSpace {
    pub fn charging_rspace<T>(
        space: T,
        cost: _cost,
    ) -> impl ISpace<Par, BindPattern, ListParWithRandom, TaggedContinuation> + Clone
    where
        T: ISpace<Par, BindPattern, ListParWithRandom, TaggedContinuation> + Clone,
    {
        #[derive(Clone)]
        struct ChargingRSpace<T> {
            space: T,
            cost: _cost,
            search_charger: SearchCharger,
        }

        #[async_trait]
        impl<T: ISpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>
            ISpace<Par, BindPattern, ListParWithRandom, TaggedContinuation> for ChargingRSpace<T>
        {
            async fn consume(
                &self,
                channels: Vec<Par>,
                patterns: Vec<BindPattern>,
                continuation: TaggedContinuation,
                persist: bool,
                peeks: BTreeSet<i32>,
            ) -> Result<
                MaybeConsumeResult<Par, BindPattern, ListParWithRandom, TaggedContinuation>,
                RSpaceError,
            > {
                check_nesting(&channels)?;
                check_nesting(&patterns)?;
                check_nesting(&continuation)?;
                if !is_reissue() {
                    self.cost
                        .charge(storage_cost_consume(&channels, &patterns, &continuation))?;
                }

                let channels_count = channels.len() as i64;
                let consume_res = search_charge::charged(
                    self.search_charger.clone(),
                    self.space
                        .consume(channels, patterns, continuation, persist, peeks),
                )
                .await?;

                handle_result(
                    consume_res
                        .as_ref()
                        .map(|(cont, data_list)| (cont, data_list.as_slice())),
                    persist,
                    channels_count,
                    self.cost.clone(),
                )?;
                Ok(consume_res)
            }

            async fn produce(
                &self,
                channel: Par,
                data: ListParWithRandom,
                persist: bool,
            ) -> Result<
                MaybeProduceResult<Par, BindPattern, ListParWithRandom, TaggedContinuation>,
                RSpaceError,
            > {
                check_nesting(&channel)?;
                check_nesting(&data)?;
                if !is_reissue() {
                    self.cost.charge(storage_cost_produce(&channel, &data))?;
                }

                let produce_res = search_charge::charged(
                    self.search_charger.clone(),
                    self.space.produce(channel, data, persist),
                )
                .await?;
                handle_result(
                    produce_res
                        .as_ref()
                        .map(|(cont, data_list, _)| (cont, data_list.as_slice())),
                    persist,
                    1,
                    self.cost.clone(),
                )?;
                Ok(produce_res)
            }

            async fn install(
                &self,
                channels: Vec<Par>,
                patterns: Vec<BindPattern>,
                continuation: TaggedContinuation,
            ) -> Result<Option<(TaggedContinuation, Vec<ListParWithRandom>)>, RSpaceError>
            {
                self.space.install(channels, patterns, continuation).await
            }

            async fn create_checkpoint(&self) -> Result<Checkpoint, RSpaceError> {
                self.space.create_checkpoint().await
            }

            async fn get_data(&self, channel: &Par) -> Vec<Datum<ListParWithRandom>> {
                self.space.get_data(channel).await
            }

            async fn get_data_at(
                &self,
                checkpoint: &SoftCheckpoint<
                    Par,
                    BindPattern,
                    ListParWithRandom,
                    TaggedContinuation,
                >,
                channel: &Par,
            ) -> Vec<Datum<ListParWithRandom>> {
                self.space.get_data_at(checkpoint, channel).await
            }

            async fn get_waiting_continuations(
                &self,
                channels: Vec<Par>,
            ) -> Vec<WaitingContinuation<BindPattern, TaggedContinuation>> {
                self.space.get_waiting_continuations(channels).await
            }

            async fn get_joins(&self, channel: Par) -> Vec<Vec<Par>> {
                self.space.get_joins(channel).await
            }

            async fn clear(&self) -> Result<(), RSpaceError> { self.space.clear().await }

            async fn sweep_channels(&self, trapped_channels: Vec<Par>) -> Result<(), RSpaceError> {
                self.space.sweep_channels(trapped_channels).await
            }

            fn gc_roots(
                &self,
            ) -> std::sync::Arc<rspace_plus_plus::rspace::gc_roots::GcRootRegistry> {
                self.space.gc_roots()
            }

            async fn get_root(&self) -> Blake2b256Hash { self.space.get_root().await }

            async fn reset(&self, root: &Blake2b256Hash) -> Result<(), RSpaceError> {
                self.space.reset(root).await
            }

            async fn consume_result(
                &self,
                channel: Vec<Par>,
                pattern: Vec<BindPattern>,
            ) -> Result<Option<(TaggedContinuation, Vec<ListParWithRandom>)>, RSpaceError>
            {
                let consume_res = search_charge::uncharged(self.space.consume(
                    channel,
                    pattern,
                    TaggedContinuation::default(),
                    false,
                    BTreeSet::new(),
                ))
                .await?;
                Ok(unpack_option(&consume_res))
            }

            async fn to_map(
                &self,
            ) -> HashMap<Vec<Par>, Row<BindPattern, ListParWithRandom, TaggedContinuation>>
            {
                self.space.to_map().await
            }

            async fn create_soft_checkpoint(
                &self,
            ) -> SoftCheckpoint<Par, BindPattern, ListParWithRandom, TaggedContinuation>
            {
                self.space.create_soft_checkpoint().await
            }

            async fn take_event_log(&self) -> Log { self.space.take_event_log().await }

            fn record_replay_events_until_drain(&self) {
                self.space.record_replay_events_until_drain()
            }

            async fn revert_to_soft_checkpoint(
                &self,
                checkpoint: SoftCheckpoint<Par, BindPattern, ListParWithRandom, TaggedContinuation>,
            ) -> Result<(), RSpaceError> {
                self.space.revert_to_soft_checkpoint(checkpoint).await
            }

            async fn rig_and_reset(
                &self,
                start_root: Blake2b256Hash,
                log: Log,
            ) -> Result<(), RSpaceError> {
                self.space.rig_and_reset(start_root, log).await
            }

            async fn rig(&self, log: Log) -> Result<(), RSpaceError> { self.space.rig(log).await }

            async fn check_replay_data(&self) -> Result<(), RSpaceError> {
                self.space.check_replay_data().await
            }

            fn require_search_charging(&self) { self.space.require_search_charging() }

            async fn search_work(
                &self,
                pre_state: &SoftCheckpoint<Par, BindPattern, ListParWithRandom, TaggedContinuation>,
                term_log: std::ops::Range<usize>,
            ) -> Result<Vec<SearchWork>, RSpaceError> {
                self.space.search_work(pre_state, term_log).await
            }

            async fn is_replay(&self) -> bool { self.space.is_replay().await }

            async fn update_produce(&self, produce: Produce) -> () {
                self.space.update_produce(produce).await
            }

            async fn set_report_phase(
                &self,
                phase: rspace_plus_plus::rspace::reporting_rspace::ReportPhase,
            ) {
                self.space.set_report_phase(phase).await
            }
        }

        space.require_search_charging();
        let search_charger: SearchCharger = {
            let cost = cost.clone();
            Arc::new(move |work| cost.charge(search_cost(work)).is_ok())
        };
        ChargingRSpace {
            space,
            cost,
            search_charger,
        }
    }
}

fn handle_result(
    result: Option<(
        &ContResult<Par, BindPattern, TaggedContinuation>,
        &[RSpaceResult<Par, ListParWithRandom>],
    )>,
    triggered_by_persistent: bool,
    triggered_by_channels_count: i64,
    cost: _cost,
) -> Result<(), InterpreterError> {
    match result {
        Some((cont, data_list)) => {
            // Only what the COMM removes is refunded. A persistent receive or
            // send stays, so it keeps the storage its first issue paid for,
            // whichever side triggered the COMM.
            let refund_for_consume = if !cont.persistent {
                storage_cost_consume(&cont.channels, &cont.patterns, &cont.continuation)
            } else {
                Cost::create(0, "refund_for_consume")
            };

            let refund_for_produces = refund_for_removing_produces(data_list, &cont.channels);

            cost.charge(Cost::create(
                -refund_for_consume.value,
                "consume storage refund",
            ))?;
            cost.charge(Cost::create(
                -refund_for_produces.value,
                "produces storage refund",
            ))?;
            cost.charge(comm_copy_cost(
                &cont.continuation,
                data_list.iter().map(|data| &data.matched_datum),
            ))?;

            let last_iteration = !triggered_by_persistent;

            if last_iteration {
                cost.charge(event_storage_cost(triggered_by_channels_count))?;
            }

            cost.charge(comm_event_storage_cost(cont.channels.len() as i64))
        }
        None => cost.charge(event_storage_cost(triggered_by_channels_count)),
    }
}

fn refund_for_removing_produces(
    data_list: &[RSpaceResult<Par, ListParWithRandom>],
    channels: &[Par],
) -> Cost {
    data_list
        .iter()
        .zip(channels.iter())
        .filter(|(data, _)| !data.persistent)
        .map(|(data, channel)| storage_cost_produce(channel, &data.removed_datum))
        .fold(
            Cost::create(0, "refund_for_removing_produces init"),
            |acc, cost| {
                Cost::create(
                    acc.value + cost.value,
                    "refund_for_removing_produces operation",
                )
            },
        )
}
