// See rholang/src/main/scala/coop/rchain/rholang/interpreter/storage/ChargingRSpace.scala

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use async_trait::async_trait;
use models::rhoapi::tagged_continuation::TaggedCont;
use models::rhoapi::{BindPattern, ListParWithRandom, Par, TaggedContinuation};
use rspace_plus_plus::rspace::checkpoint::{Checkpoint, SoftCheckpoint};
use rspace_plus_plus::rspace::errors::RSpaceError;
use rspace_plus_plus::rspace::guard_walk::GuardDebit;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::hot_store::HotStore;
use rspace_plus_plus::rspace::internal::{Datum, Row, WaitingContinuation};
use rspace_plus_plus::rspace::rspace_interface::{
    ContResult, ISpace, MaybeConsumeResult, MaybeProduceResult, RSpaceResult,
};
use rspace_plus_plus::rspace::search_charge::{self, SearchCharger, SearchWork};
use rspace_plus_plus::rspace::trace::event::Produce;
use rspace_plus_plus::rspace::trace::Log;
use rspace_plus_plus::rspace::util::unpack_option;

use crate::rust::interpreter::accounting::comm_ledger::comm_cells;
use crate::rust::interpreter::accounting::costs::{
    comm_body_copy_bytes, comm_copy_cost, comm_data_copy_bytes, comm_event_storage_cost,
    event_storage_cost, search_cost, storage_cost_consume, storage_cost_produce, Cost,
};
use crate::rust::interpreter::accounting::rev_stack::seal;
use crate::rust::interpreter::accounting::{_cost, membrane};
use crate::rust::interpreter::errors::InterpreterError;
use crate::rust::interpreter::guard;
use crate::rust::interpreter::nesting::check_nesting;

pub struct ChargingRSpace;

#[derive(Clone)]
pub enum TriggeredBy {
    Consume {
        id: Vec<u8>,
        persistent: bool,
        channels_count: i64,
    },
    Produce {
        id: Vec<u8>,
        persistent: bool,
        channels_count: i64,
    },
}

//TODO: Make ScalaBodyRef-s have their own random state and merge it during its COMMs - OLD
fn consume_id_bytes(continuation: &TaggedContinuation) -> Result<Vec<u8>, InterpreterError> {
    match continuation.tagged_cont.as_ref().unwrap() {
        TaggedCont::ParBody(par_with_random) => Ok(par_with_random.random_state.clone()),
        TaggedCont::ScalaBodyRef(value) => Ok(value.to_be_bytes().to_vec()),
    }
}

tokio::task_local! {
    static REISSUE: ();
}

/// Runs `operation`, a persistent send or receive issued again after its COMM
/// fired. Its first issue paid for its storage, so it pays none.
pub async fn reissued<F: std::future::Future>(operation: F) -> F::Output {
    REISSUE.scope((), operation).await
}

pub(crate) fn is_reissue() -> bool { REISSUE.try_with(|_| ()).is_ok() }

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

        impl<T> ChargingRSpace<T> {
            async fn metered<F: std::future::Future>(&self, operation: F) -> F::Output {
                guard::accounted(
                    self.cost.clone(),
                    search_charge::charged(self.search_charger.clone(), operation),
                )
                .await
            }
        }

        #[cfg(feature = "f1r3lang-ddl")]
        impl<T: ISpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>> ChargingRSpace<T> {
            async fn with_theories<F: std::future::Future>(&self, operation: F) -> F::Output {
                crate::rust::interpreter::f1r3lang_oslf::with_cells(
                    self.space.hot_store(),
                    operation,
                )
                .await
            }
        }

        #[cfg(not(feature = "f1r3lang-ddl"))]
        impl<T: ISpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>> ChargingRSpace<T> {
            async fn with_theories<F: std::future::Future>(&self, operation: F) -> F::Output {
                operation.await
            }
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
                let precharged = membrane::take_precharged();
                let (consume_storage, reserve) =
                    consume_issue(&channels, &patterns, &continuation, persist);
                let channels_count = channels.len() as i64;
                let reissue = is_reissue() && !self.cost.charges_storage_left_in_space();
                if !precharged && !reissue {
                    self.cost
                        .charge_reserving(consume_storage.clone(), reserve)?;
                }

                let id = consume_id_bytes(&continuation)?;
                if self.cost.charges_storage_left_in_space() {
                    let consume_res = self
                        .metered(self.with_theories(self.space.consume(
                            channels,
                            patterns,
                            continuation,
                            persist,
                            peeks,
                        )))
                        .await?;
                    match consume_res.as_ref() {
                        Some((cont, data_list)) => {
                            left_in_space_match(cont, data_list, &Trigger::Consume, &self.cost)?
                        }
                        None => match with_rule(&self.cost, &id, |rule| {
                            rule.left_continuation(&id, seal::current())
                        }) {
                            true => membrane::settling(|| {
                                self.cost.charge(event_storage_cost(channels_count))
                            })?,
                            false => {
                                refund(&self.cost, consume_storage.value, "consume storage refund")?
                            }
                        },
                    }
                    return Ok(consume_res);
                }
                let consume_res = self
                    .metered(self.with_theories(self.space.consume(
                        channels,
                        patterns,
                        continuation,
                        persist,
                        peeks,
                    )))
                    .await?;

                handle_result(
                    consume_res
                        .as_ref()
                        .map(|(cont, data_list)| (cont, data_list.as_slice())),
                    TriggeredBy::Consume {
                        id,
                        persistent: persist,
                        channels_count,
                    },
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
                let precharged = membrane::take_precharged();
                if self.cost.charges_storage_left_in_space() {
                    let id = data.random_state.clone();
                    let restored = with_rule(&self.cost, &id, |rule| rule.restores(&id));
                    let (produce_storage, reserve) = produce_issue(&channel, &data, persist);
                    if !restored && !precharged {
                        self.cost
                            .charge_reserving(produce_storage.clone(), reserve)?;
                    }
                    with_rule(&self.cost, &id, |rule| {
                        rule.announce_datum(&id, seal::current())
                    });
                    let produce_res = self
                        .metered(self.with_theories(self.space.produce(channel, data, persist)))
                        .await?;
                    match produce_res.as_ref() {
                        Some((cont, data_list, _)) => left_in_space_match(
                            cont,
                            data_list,
                            &Trigger::Produce {
                                id: id.clone(),
                                restored,
                            },
                            &self.cost,
                        )?,
                        None if !restored => match with_rule(&self.cost, &id, |rule| {
                            rule.left_datum(&id, seal::current())
                        }) {
                            true => membrane::settling(|| self.cost.charge(event_storage_cost(1)))?,
                            false => refund(
                                &self.cost,
                                produce_storage.value,
                                "produces storage refund",
                            )?,
                        },
                        None => {}
                    }
                    with_rule(&self.cost, &id, |rule| rule.withdraw_announcement(&id));
                    return Ok(produce_res);
                }

                let (produce_storage, reserve) = produce_issue(&channel, &data, persist);
                if !precharged && !is_reissue() {
                    self.cost
                        .charge_reserving(produce_storage.clone(), reserve)?;
                }

                let id = data.random_state.clone();
                let produce_res = self
                    .metered(self.with_theories(self.space.produce(channel, data, persist)))
                    .await?;
                handle_result(
                    produce_res
                        .as_ref()
                        .map(|(cont, data_list, _)| (cont, data_list.as_slice())),
                    TriggeredBy::Produce {
                        id,
                        persistent: persist,
                        channels_count: 1,
                    },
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

            fn hot_store(
                &self,
            ) -> Option<
                Arc<Box<dyn HotStore<Par, BindPattern, ListParWithRandom, TaggedContinuation>>>,
            > {
                self.space.hot_store()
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

            fn set_guard_recording(&self, enabled: bool) {
                self.space.set_guard_recording(enabled);
            }

            async fn guard_replay(
                &self,
                pre_state: &SoftCheckpoint<Par, BindPattern, ListParWithRandom, TaggedContinuation>,
                term_log: std::ops::Range<usize>,
            ) -> Result<Vec<GuardDebit<TaggedContinuation>>, RSpaceError> {
                self.with_theories(self.space.guard_replay(pre_state, term_log))
                    .await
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
            Arc::new(move |work| cost.searches_are_free() || cost.charge(search_cost(work)).is_ok())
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
    triggered_by: TriggeredBy,
    cost: _cost,
) -> Result<(), InterpreterError> {
    let _span = membrane::AttributionSpan::start();
    let trigger_produce = match &triggered_by {
        TriggeredBy::Produce { id, .. } => Some(id.clone()),
        TriggeredBy::Consume { .. } => None,
    };
    let (triggered_by_id_bytes, triggered_by_channels_count, triggered_by_persistent) =
        match triggered_by {
            TriggeredBy::Consume {
                id,
                persistent,
                channels_count,
            } => (id, channels_count, persistent),
            TriggeredBy::Produce { id, persistent, .. } => (id, 1, persistent),
        };

    // The stored seals of this COMM, decoded once and shared by every charge
    // below.
    let receive =
        result.and_then(|(cont, _)| seal::of_continuation(&cont.continuation).ok().flatten());
    let stored: Vec<Option<seal::SealRecord>> = result
        .map(|(_, data_list)| {
            data_list
                .iter()
                .map(|data| {
                    data.removed_datum
                        .seal
                        .as_ref()
                        .and_then(|p| seal::SealRecord::from_proto(p).ok())
                })
                .collect()
        })
        .unwrap_or_default();
    if let Some((_, data_list)) = result {
        let sends: Vec<Option<seal::SealRecord>> = data_list
            .iter()
            .zip(stored.iter())
            .map(|(data, stored)| {
                if trigger_produce.as_ref() == Some(&data.removed_datum.random_state) {
                    seal::current()
                } else {
                    stored.clone()
                }
            })
            .collect();
        cost.comm_ledger().on_comm_between(comm_cells(
            receive.as_ref(),
            sends.iter().map(Option::as_ref),
        ));
    }
    match result {
        Some((cont, data_list)) => membrane::settling(|| {
            hold_replayed_comm(cont, data_list)?;
            let consume_id_bytes = consume_id_bytes(&cont.continuation)?;

            // Only what the COMM removes is refunded. A persistent receive or
            // send stays, so it keeps the storage its first issue paid for,
            // whichever side triggered the COMM.
            let triggered_by_consume = consume_id_bytes == triggered_by_id_bytes;
            if !cont.persistent {
                let refund =
                    storage_cost_consume(&cont.channels, &cont.patterns, &cont.continuation);
                let payer = if triggered_by_consume {
                    seal::current()
                } else {
                    receive.clone()
                };
                seal::within_now(payer, || {
                    cost.charge(Cost::create(-refund.value, "consume storage refund"))
                })?;
            } else {
                cost.charge(Cost::create(0, "consume storage refund"))?;
            }

            let mut refunded = false;
            for ((data, channel), stored) in data_list
                .iter()
                .zip(cont.channels.iter())
                .zip(stored.iter())
            {
                let triggered_by_datum = data.removed_datum.random_state == triggered_by_id_bytes;
                if data.persistent {
                    continue;
                }
                let refund = storage_cost_produce(channel, &data.removed_datum);
                let payer = if triggered_by_datum {
                    seal::current()
                } else {
                    stored.clone()
                };
                seal::within_now(payer, || {
                    cost.charge(Cost::create(-refund.value, "produces storage refund"))
                })?;
                refunded = true;
            }
            if !refunded {
                cost.charge(Cost::create(0, "produces storage refund"))?;
            }
            let body_payer = if triggered_by_consume {
                seal::current()
            } else {
                receive.clone()
            };
            let mut copies: Vec<(Option<seal::SealRecord>, usize)> =
                vec![(body_payer, comm_body_copy_bytes(&cont.continuation))];
            for (data, stored) in data_list.iter().zip(stored.iter()) {
                let payer = if data.removed_datum.random_state == triggered_by_id_bytes {
                    seal::current()
                } else {
                    stored.clone()
                };
                let bytes = comm_data_copy_bytes(&data.matched_datum);
                match copies.iter_mut().find(|(owner, _)| *owner == payer) {
                    Some((_, total)) => *total += bytes,
                    None => copies.push((payer, bytes)),
                }
            }
            for (payer, bytes) in copies {
                seal::within_now(payer, || cost.charge(comm_copy_cost(bytes)))?;
            }

            let last_iteration = !triggered_by_persistent;

            if last_iteration {
                cost.charge(event_storage_cost(triggered_by_channels_count))?;
            }

            seal::within_now(receive.clone(), || {
                cost.charge(comm_event_storage_cost(cont.channels.len() as i64))
            })
        }),
        None => membrane::settling(|| cost.charge(event_storage_cost(triggered_by_channels_count))),
    }
}

pub fn produce_issue(channel: &Par, data: &ListParWithRandom, persist: bool) -> (Cost, i64) {
    let storage = storage_cost_produce(channel, data);
    let left = event_storage_cost(1).value;
    let reserve = left + if persist { storage.value + left } else { 0 };
    (storage, reserve)
}

pub fn consume_issue(
    channels: &[Par],
    patterns: &[BindPattern],
    continuation: &TaggedContinuation,
    persist: bool,
) -> (Cost, i64) {
    let storage = storage_cost_consume(channels, patterns, continuation);
    let count = channels.len() as i64;
    let left = event_storage_cost(count).value;
    let reserve = left
        + comm_event_storage_cost(count).value
        + if persist { storage.value + left } else { 0 };
    (storage, reserve)
}

fn hold_replayed_comm(
    cont: &ContResult<Par, BindPattern, TaggedContinuation>,
    data_list: &[RSpaceResult<Par, ListParWithRandom>],
) -> Result<(), InterpreterError> {
    let Some(meter) = seal::meter() else {
        return Ok(());
    };
    if !meter.is_replay() {
        return Ok(());
    }
    let covered = seal::holds_comm(
        &meter,
        &cont.continuation,
        data_list.iter().map(|d| d.removed_datum.seal.clone()),
        cont.channels.len(),
    );
    if covered {
        Ok(())
    } else {
        Err(InterpreterError::ReduceError(
            "a replayed COMM is not covered by the share of its wallets".to_string(),
        ))
    }
}

enum Trigger {
    Consume,
    Produce { id: Vec<u8>, restored: bool },
}

fn with_rule<T: Default>(
    cost: &_cost,
    id: &[u8],
    f: impl FnOnce(&mut crate::rust::interpreter::accounting::storage_rule::LeftInSpace) -> T,
) -> T {
    cost.with_storage_left_in_space(id, f)
}

fn refund(cost: &_cost, amount: i64, operation: &'static str) -> Result<(), InterpreterError> {
    if amount == 0 {
        return Ok(());
    }
    cost.charge(Cost::create(-amount, operation))
}

fn left_in_space_match(
    cont: &ContResult<Par, BindPattern, TaggedContinuation>,
    data_list: &[RSpaceResult<Par, ListParWithRandom>],
    trigger: &Trigger,
    cost: &_cost,
) -> Result<(), InterpreterError> {
    hold_replayed_comm(cont, data_list)?;
    let receive = seal::of_continuation(&cont.continuation).ok().flatten();
    let sends: Vec<Option<seal::SealRecord>> = data_list
        .iter()
        .map(|data| {
            let id = &data.removed_datum.random_state;
            match trigger {
                Trigger::Produce { id: trigger_id, .. } if id == trigger_id => seal::current(),
                _ => match data
                    .removed_datum
                    .seal
                    .as_ref()
                    .map(seal::SealRecord::from_proto)
                {
                    Some(Ok(record)) => Some(record),
                    _ => with_rule(cost, id, |rule| rule.datum_payer(id)).flatten(),
                },
            }
        })
        .collect();
    let surfaces = comm_cells(receive.as_ref(), sends.iter().map(Option::as_ref));
    let consume_storage = storage_cost_consume(&cont.channels, &cont.patterns, &cont.continuation);
    match trigger {
        Trigger::Consume => refund(cost, consume_storage.value, "consume storage refund")?,
        Trigger::Produce { .. } if cont.persistent => {}
        Trigger::Produce { .. } => {
            let id = consume_id_bytes(&cont.continuation)?;
            if let Some(payer) = with_rule(cost, &id, |rule| rule.removed_continuation(&id)) {
                let amount =
                    consume_storage.value + event_storage_cost(cont.channels.len() as i64).value;
                seal::within_now(payer, || refund(cost, amount, "consume storage refund"))?;
            }
        }
    }

    let mut produce_refund = 0;
    for (data, channel) in data_list.iter().zip(cont.channels.iter()) {
        let id = &data.removed_datum.random_state;
        match trigger {
            Trigger::Produce {
                id: trigger_id,
                restored,
            } if id == trigger_id => {
                if !restored {
                    produce_refund += storage_cost_produce(channel, &data.removed_datum).value;
                }
            }
            _ if data.persistent => {}
            _ => {
                if let Some(payer) = with_rule(cost, id, |rule| rule.removed_datum(id)) {
                    let amount = storage_cost_produce(channel, &data.removed_datum).value
                        + event_storage_cost(1).value;
                    seal::within_now(payer, || refund(cost, amount, "produces storage refund"))?;
                }
            }
        }
    }
    refund(cost, produce_refund, "produces storage refund")?;

    cost.comm_ledger().on_comm_between(surfaces);
    Ok(())
}
