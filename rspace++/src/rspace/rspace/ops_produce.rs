// Produce-side operation internals: the locked produce path, the matcher
// driver loop, and candidate retirement.

use std::collections::HashMap;
use std::fmt::Debug;
use std::hash::Hash;
use std::sync::Arc;
use std::time::Instant;

use rand::seq::SliceRandom;
use serde::Serialize;
use shared::rust::perf_counters as perf;

use super::RSpace;
use crate::rspace::space_matcher::ARRIVING_DATUM_INDEX;
use crate::rspace::errors::RSpaceError;
use crate::rspace::internal::*;
use crate::rspace::metrics_constants::{
    LOCKED_PRODUCE_SPAN, PRODUCE_COMM_LABEL, RSPACE_METRICS_SOURCE,
};
use crate::rspace::rspace_interface::{
    MaybeConsumeResult, MaybeProduceCandidate, MaybeProduceResult,
};
use crate::rspace::search_charge::{self, SearchWork};
use crate::rspace::space_matcher::SpaceMatcher;
use crate::rspace::trace::event::{COMM, Produce};

impl<C, P, A, K> RSpace<C, P, A, K>
where
    C: Clone + Debug + Default + Serialize + Hash + Ord + Eq + 'static + Sync + Send,
    P: Clone + Debug + Default + Serialize + 'static + Sync + Send,
    A: Clone + Debug + Default + Serialize + 'static + Sync + Send,
    K: Clone + Debug + Default + Serialize + 'static + Sync + Send,
{
    pub(super) fn locked_produce(
        &self,
        channel: C,
        data: A,
        persist: bool,
        produce_ref: &Produce,
    ) -> Result<MaybeProduceResult<C, P, A, K>, RSpaceError> {
        // Span[F].traceI("locked-produce") from Scala
        let _span = tracing::info_span!(target: "f1r3fly.rspace", LOCKED_PRODUCE_SPAN).entered();
        tracing::trace!(target: "f1r3fly.rspace.ops", mark = "started-locked-produce", "locked_produce");

        let t0 = Instant::now();
        let grouped_channels = self.get_store().get_joins(&channel);
        metrics::counter!("rspace.produce.get_joins_ns", "source" => RSPACE_METRICS_SOURCE)
            .increment(t0.elapsed().as_nanos() as u64);

        let t1 = Instant::now();
        let datum = Arc::new(Datum {
            size: self.matcher.data_size(&data),
            a: data,
            persist,
            source: produce_ref.clone(),
        });
        let guard_charges = self.guard_send_arrival(&grouped_channels, &channel, &datum);
        if guard_charges.is_empty() {
            self.log_produce(produce_ref, persist);
        } else {
            self.log_produce(
                &Produce {
                    guard_charges,
                    ..produce_ref.clone()
                },
                persist,
            );
        }
        let extracted = self.extract_produce_candidate(grouped_channels, &channel, &datum)?;
        metrics::counter!("rspace.produce.extract_candidate_ns", "source" => RSPACE_METRICS_SOURCE)
            .increment(t1.elapsed().as_nanos() as u64);

        match extracted {
            Some(produce_candidate) => {
                let t2 = Instant::now();
                let result =
                    Ok(self
                        .process_match_found(produce_candidate)
                        .map(|consume_result| {
                            (consume_result.0, consume_result.1, produce_ref.clone())
                        }));
                metrics::counter!("rspace.produce.process_match_ns", "source" => RSPACE_METRICS_SOURCE)
                    .increment(t2.elapsed().as_nanos() as u64);
                tracing::trace!(target: "f1r3fly.rspace.ops", mark = "finished-locked-produce", "locked_produce");
                result
            }
            None => {
                let t2 = Instant::now();
                let datum = Arc::try_unwrap(datum).unwrap_or_else(|shared| {
                    perf::count(perf::Counter::DatumClone);
                    perf::add(perf::Counter::DatumCloneBytes, shared.size as u64);
                    (*shared).clone()
                });
                let result = Ok(self.store_data(&channel, datum));
                metrics::counter!("rspace.produce.store_data_ns", "source" => RSPACE_METRICS_SOURCE)
                    .increment(t2.elapsed().as_nanos() as u64);
                tracing::trace!(target: "f1r3fly.rspace.ops", mark = "finished-locked-produce", "locked_produce");
                result
            }
        }
    }

    /*
     * Find produce candidate
     *
     * NOTE: On Rust side, we are NOT passing functions through. Instead just the
     * data. And then in 'run_matcher_for_channels' we call the functions
     * defined below
     */
    fn extract_produce_candidate(
        &self,
        grouped_channels: Vec<Vec<C>>,
        bat_channel: &C,
        data: &Arc<Datum<A>>,
    ) -> Result<MaybeProduceCandidate<C, P, A, K>, RSpaceError> {
        let fetch_matching_continuations =
            |channels: Vec<C>| -> Vec<(std::sync::Arc<WaitingContinuation<P, K>>, i32)> {
                // Arc-shared fetch: probing continuations no longer deep-clones
                // the continuation body on every produce.
                let continuations = self.get_store().get_continuations_arc(&channels);
                self.shuffle_with_index(continuations)
            };

        /*
         * Here, we create a cache of the data at each channel as
         * `channelToIndexedData` which is used for finding matches.  When a
         * speculative match is found, we can remove the matching datum from
         * the remaining data candidates in the cache.
         *
         * Put another way, this allows us to speculatively remove matching data
         * without affecting the actual store contents.
         *
         * In this version, we also add the produced data directly to this cache.
         */
        let fetch_matching_data = |channel| -> (C, IndexedData<A>) {
            let data_vec = self.get_store().get_data_arc(&channel);
            let mut shuffled_data = self.shuffle_with_index(data_vec);
            if &channel == bat_channel {
                shuffled_data.insert(0, (data.clone(), ARRIVING_DATUM_INDEX));
            }
            (channel, shuffled_data)
        };

        self.run_matcher_for_channels(
            grouped_channels,
            bat_channel,
            data,
            fetch_matching_continuations,
            fetch_matching_data,
        )
    }

    /// The work a send's search of one join group could do: each waiting
    /// receive tried against the data on every channel of the group, whose
    /// counts and summed sizes are `totals` in the group's order.
    fn join_work<'k>(
        receives: impl Iterator<Item = &'k WaitingContinuation<P, K>>,
        totals: &[(usize, usize)],
    ) -> SearchWork
    where
        P: 'k,
        K: 'k,
    {
        let mut work = SearchWork::default();
        for receive in receives {
            for (pattern_size, (count, size)) in receive.pattern_sizes.iter().zip(totals) {
                work += SearchWork::of(*count, *size, *pattern_size, 1);
            }
            if let Some(guard) = receive.guard_size {
                // A `where`-guarded receive's DFS evaluates the guard once
                // per combination of per-channel data in the worst case,
                // so price for the product, not the sum (plan §7.12 /
                // fix for #1049). Saturating u64 math guards against
                // overflow on pathological joins.
                let combinations = SearchWork::combinations_of(totals.iter().map(|(c, _)| c));
                let total_size = SearchWork::total_size_of(totals.iter().map(|(_, s)| s));
                work += SearchWork::of_guard(combinations, total_size, guard, 1);
            }
        }
        work
    }

    fn process_match_found(
        &self,
        pc: ProduceCandidate<C, P, A, K>,
    ) -> MaybeConsumeResult<C, P, A, K> {
        let ProduceCandidate {
            channels,
            continuation,
            continuation_index,
            data_candidates,
        } = pc;

        let WaitingContinuation {
            persist,
            peeks,
            source: consume_ref,
            ..
        } = &continuation;

        let produce_counters_closure = |produces: &[Produce]| self.produce_counters(produces);
        self.log_comm(
            COMM::new(
                &data_candidates,
                consume_ref.clone(),
                peeks.clone(),
                produce_counters_closure,
            ),
            PRODUCE_COMM_LABEL,
        );

        if !persist {
            self.get_store()
                .remove_continuation(&channels, continuation_index);
        }

        self.remove_matched_datum_and_join(&channels, &data_candidates);

        self.wrap_result(&channels, &continuation, &data_candidates)
    }

    fn store_data(&self, channel: &C, datum: Datum<A>) -> MaybeProduceResult<C, P, A, K> {
        self.get_store().put_datum(channel, datum);
        None
    }

    fn remove_matched_datum_and_join(
        &self,
        channels: &[C],
        data_candidates: &[ConsumeCandidate<C, A>],
    ) {
        let mut sorted_candidates: Vec<_> = data_candidates.iter().collect();
        sorted_candidates.sort_by_key(|candidate| candidate.datum_index);
        let store = self.get_store();
        for consume_candidate in sorted_candidates {
            let channel = &consume_candidate.channel;
            let datum_index = consume_candidate.datum_index;

            if datum_index >= 0 &&
                !consume_candidate.datum.persist &&
                store.remove_datum(channel, datum_index).is_err()
            {
                continue;
            }
            store.remove_join(channel, channels);
        }
    }

    /// Searches each join group on the sent datum's channel for a waiting
    /// receive. Every distinct group is charged, those after a match included,
    /// so what a send pays does not depend on which group it matched.
    fn run_matcher_for_channels(
        &self,
        grouped_channels: Vec<Vec<C>>,
        bat_channel: &C,
        sent: &Datum<A>,
        fetch_matching_continuations: impl Fn(
            Vec<C>,
        )
            -> Vec<(std::sync::Arc<WaitingContinuation<P, K>>, i32)>,
        fetch_matching_data: impl Fn(C) -> (C, IndexedData<A>),
    ) -> Result<MaybeProduceCandidate<C, P, A, K>, RSpaceError> {
        let mut charged: Vec<&Vec<C>> = Vec::with_capacity(grouped_channels.len());
        for (position, channels) in grouped_channels.iter().enumerate() {
            let t_cont = Instant::now();
            let match_candidates = fetch_matching_continuations(channels.to_vec());
            metrics::counter!("rspace.matcher.fetch_continuations_ns", "source" => RSPACE_METRICS_SOURCE)
                .increment(t_cont.elapsed().as_nanos() as u64);
            metrics::counter!("rspace.matcher.continuations_returned", "source" => RSPACE_METRICS_SOURCE)
                .increment(match_candidates.len() as u64);

            let t_data = Instant::now();
            let channel_to_indexed_data: HashMap<C, IndexedData<A>> = channels
                .iter()
                .map(|c| fetch_matching_data(c.clone()))
                .collect();
            metrics::counter!("rspace.matcher.fetch_data_ns", "source" => RSPACE_METRICS_SOURCE)
                .increment(t_data.elapsed().as_nanos() as u64);

            if !charged.contains(&channels) {
                charged.push(channels);
                let totals: Vec<(usize, usize)> = channels
                    .iter()
                    .map(|channel| {
                        let data = &channel_to_indexed_data[channel];
                        (data.len(), data.iter().map(|(datum, _)| datum.size).sum())
                    })
                    .collect();
                search_charge::charge(
                    Self::join_work(
                        match_candidates
                            .iter()
                            .map(|(continuation, _)| &**continuation),
                        &totals,
                    ),
                    self.search_charging_required(),
                )?;
            }

            let t_match = Instant::now();
            let first_match = self.extract_first_match(
                &self.matcher,
                channels.to_vec(),
                match_candidates,
                channel_to_indexed_data,
            );
            metrics::counter!("rspace.matcher.extract_first_match_ns", "source" => RSPACE_METRICS_SOURCE)
                .increment(t_match.elapsed().as_nanos() as u64);

            if let Some(produce_candidate) = first_match {
                let store = self.get_store();
                for rest in &grouped_channels[position + 1..] {
                    if charged.contains(&rest) {
                        continue;
                    }
                    charged.push(rest);
                    let totals: Vec<(usize, usize)> = rest
                        .iter()
                        .map(|channel| {
                            let data = store.get_data_arc(channel);
                            let size: usize = data.iter().map(|datum| datum.size).sum();
                            if channel == bat_channel {
                                (data.len() + 1, size + sent.size)
                            } else {
                                (data.len(), size)
                            }
                        })
                        .collect();
                    let waiting = store.get_continuations_arc(rest);
                    search_charge::charge(
                        Self::join_work(
                            waiting.iter().map(|continuation| &**continuation),
                            &totals,
                        ),
                        self.search_charging_required(),
                    )?;
                }
                return Ok(Some(produce_candidate));
            }
        }
        Ok(None)
    }

    pub(super) fn shuffle_with_index<D>(&self, t: Vec<D>) -> Vec<(D, i32)> {
        let mut indexed_vec = t
            .into_iter()
            .enumerate()
            .map(|(i, d)| (d, i as i32))
            .collect::<Vec<_>>();
        if indexed_vec.len() >= 2 {
            indexed_vec.shuffle(&mut rand::rng());
        }
        indexed_vec
    }
}
