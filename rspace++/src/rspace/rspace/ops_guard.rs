use std::collections::HashMap;
use std::fmt::Debug;
use std::hash::Hash;
use std::sync::Arc;

use serde::Serialize;

use super::RSpace;
use crate::rspace::guard_pass::{GuardBudget, Outcome, pass};
use crate::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use crate::rspace::internal::{Datum, WaitingContinuation};
use crate::rspace::trace::event::GuardCharge;

impl<C, P, A, K> RSpace<C, P, A, K>
where
    C: Clone + Debug + Default + Serialize + Hash + Ord + Eq + 'static + Sync + Send,
    P: Clone + Debug + Default + Serialize + 'static + Sync + Send,
    A: Clone + Debug + Default + Serialize + 'static + Sync + Send,
    K: Clone + Debug + Default + Serialize + 'static + Sync + Send,
{
    pub(super) fn guard_receive_arrival(
        &self,
        channels: &[C],
        patterns: &[P],
        continuation: &K,
        data: &HashMap<C, Vec<(Arc<Datum<A>>, i32)>>,
        receive: &Blake2b256Hash,
    ) -> Option<GuardCharge> {
        let budget = self.guard_budget(continuation)?;
        let per_bind: Vec<Vec<&Datum<A>>> = channels
            .iter()
            .map(|channel| {
                data.get(channel)
                    .map(|on_channel| on_channel.iter().map(|(datum, _)| datum.as_ref()).collect())
                    .unwrap_or_default()
            })
            .collect();
        let outcome = pass(
            self.matcher.as_ref().as_ref(),
            channels,
            patterns,
            continuation,
            &per_bind,
            None,
            budget,
        )?;
        self.guard_settle(continuation, receive, outcome)
    }

    pub(super) fn guard_send_arrival(
        &self,
        groups: &[Vec<C>],
        channel: &C,
        datum: &Arc<Datum<A>>,
    ) -> Vec<GuardCharge> {
        let store = self.get_store();
        let mut charges = Vec::new();
        for group in groups {
            let waiting = store.get_continuations_arc(group);
            if !waiting
                .iter()
                .any(|wc| self.matcher.charges_guard(&wc.continuation))
            {
                continue;
            }
            let stored: Vec<Vec<Arc<Datum<A>>>> =
                group.iter().map(|c| store.get_data_arc(c)).collect();
            let per_bind: Vec<Vec<&Datum<A>>> = group
                .iter()
                .zip(&stored)
                .map(|(c, on_channel)| {
                    let arriving = (c == channel).then_some(datum.as_ref());
                    arriving
                        .into_iter()
                        .chain(on_channel.iter().map(Arc::as_ref))
                        .collect()
                })
                .collect();
            let mut marks: Vec<(usize, WaitingContinuation<P, K>)> = Vec::new();
            for (index, wc) in waiting.iter().enumerate() {
                let Some(budget) = self.guard_budget(&wc.continuation) else {
                    continue;
                };
                let was_starved = self.matcher.is_starved(&wc.continuation);
                let arrived = (!was_starved).then_some((channel, &datum.source.hash));
                let Some(outcome) = pass(
                    self.matcher.as_ref().as_ref(),
                    group,
                    &wc.patterns,
                    &wc.continuation,
                    &per_bind,
                    arrived,
                    budget,
                ) else {
                    continue;
                };
                let Some(charge) = self.guard_settle(&wc.continuation, &wc.source.hash, outcome)
                else {
                    continue;
                };
                if charge.starved != was_starved {
                    if let Some(marked) = self
                        .matcher
                        .marked_starved(&wc.continuation, charge.starved)
                    {
                        marks.push((index, WaitingContinuation {
                            continuation: marked,
                            ..wc.as_ref().clone()
                        }));
                    }
                }
                charges.push(charge);
            }
            for (index, _) in marks.iter().rev() {
                let _ = store.remove_continuation(group, *index as i32);
            }
            for (_, marked) in marks {
                let _ = store.put_continuation(group, marked);
            }
        }
        charges
    }

    fn guard_budget(&self, continuation: &K) -> Option<Option<i64>> {
        if !self.matcher.charges_guard(continuation) {
            return None;
        }
        match self.matcher.guard_budget(continuation) {
            GuardBudget::NotAnArrival => None,
            GuardBudget::Unbounded => Some(None),
            GuardBudget::Phlo(phlo) => Some(Some(phlo)),
        }
    }

    fn guard_settle(
        &self,
        continuation: &K,
        receive: &Blake2b256Hash,
        outcome: Outcome,
    ) -> Option<GuardCharge> {
        if outcome.candidates == 0 {
            return None;
        }
        let covered = outcome.phlo == 0 || self.matcher.guard_charge(continuation, outcome.phlo);
        let charge = GuardCharge {
            receive: receive.clone(),
            phlo: if covered { outcome.phlo } else { 0 },
            starved: outcome.starved || !covered,
        };
        let no_work_no_change =
            charge.phlo == 0 && charge.starved && self.matcher.is_starved(continuation);
        (!no_work_no_change).then_some(charge)
    }
}
