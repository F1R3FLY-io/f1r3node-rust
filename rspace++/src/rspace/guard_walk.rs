use std::collections::{HashMap, HashSet};

use super::errors::RSpaceError;
use super::guard_pass::{pass, Outcome};
use super::hashing::blake2b256_hash::Blake2b256Hash;
use super::hashing::stable_hash_provider::hash;
use super::hot_store::HotStore;
use super::internal::Datum;
use super::r#match::Match;
use super::trace::event::{Consume, Event, GuardCharge, IOEvent, Produce, COMM};

type Group = Vec<Blake2b256Hash>;

#[derive(Clone)]
pub struct ReceiveContent<C, P, K> {
    pub channels: Vec<C>,
    pub patterns: Vec<P>,
    pub continuation: K,
}

pub struct GuardTerm<C, P, A, K> {
    pub channels: HashMap<Blake2b256Hash, C>,
    pub receives: HashMap<Blake2b256Hash, ReceiveContent<C, P, K>>,
    pub data: HashMap<Blake2b256Hash, A>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GuardDebit<K> {
    pub continuation: K,
    pub phlo: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GuardMark<C> {
    pub channels: Vec<C>,
    pub receive: Blake2b256Hash,
    pub starved: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GuardReplay<C, K> {
    pub debits: Vec<GuardDebit<K>>,
    pub marks: Vec<GuardMark<C>>,
}

struct Waiting<P, K> {
    receive: Blake2b256Hash,
    patterns: Vec<P>,
    continuation: K,
    stored_starved: bool,
}

struct Walk<'a, C, P, A: Clone, K> {
    store: &'a dyn HotStore<C, P, A, K>,
    matcher: &'a dyn Match<P, A, K>,
    term: &'a GuardTerm<C, P, A, K>,
    channels: HashMap<Blake2b256Hash, C>,
    groups: HashMap<Blake2b256Hash, Group>,
    data: HashMap<Blake2b256Hash, Vec<Datum<A>>>,
    receives: HashMap<Group, Vec<Waiting<P, K>>>,
    joins: HashMap<Blake2b256Hash, HashSet<Group>>,
    latest: HashMap<Blake2b256Hash, usize>,
    reissues: HashMap<Blake2b256Hash, usize>,
    debits: Vec<GuardDebit<K>>,
}

pub fn walk<C, P, A, K>(
    store: &dyn HotStore<C, P, A, K>,
    matcher: &dyn Match<P, A, K>,
    term: &GuardTerm<C, P, A, K>,
    log: &[Event],
) -> Result<GuardReplay<C, K>, RSpaceError>
where
    C: Clone + serde::Serialize + std::hash::Hash + Eq,
    P: Clone,
    A: Clone,
    K: Clone,
{
    let mut walk = Walk {
        store,
        matcher,
        term,
        channels: term.channels.clone(),
        groups: term
            .receives
            .iter()
            .map(|(receive, content)| (receive.clone(), content.channels.iter().map(hash).collect()))
            .collect(),
        data: HashMap::new(),
        receives: HashMap::new(),
        joins: HashMap::new(),
        latest: HashMap::new(),
        reissues: HashMap::new(),
        debits: Vec::new(),
    };
    for (position, event) in log.iter().enumerate() {
        match event {
            Event::IoEvent(IOEvent::Produce(produce)) => {
                walk.produce(produce)?;
                walk.latest.insert(produce.hash.clone(), position);
            }
            Event::IoEvent(IOEvent::Consume(consume)) => {
                walk.consume(consume)?;
                walk.latest.insert(consume.hash.clone(), position);
            }
            Event::Comm(comm) => walk.comm(comm)?,
        }
    }
    let mut marks = Vec::new();
    for (group, waiting) in &walk.receives {
        for receive in waiting {
            let starved = walk.matcher.is_starved(&receive.continuation);
            if starved != receive.stored_starved {
                marks.push(GuardMark {
                    channels: group
                        .iter()
                        .map(|h| walk.channel(h).cloned())
                        .collect::<Result<Vec<C>, _>>()?,
                    receive: receive.receive.clone(),
                    starved,
                });
            }
        }
    }
    Ok(GuardReplay {
        debits: walk.debits,
        marks,
    })
}

fn mismatch(detail: String) -> RSpaceError { RSpaceError::SearchMismatch(detail) }

impl<C, P, A, K> Walk<'_, C, P, A, K>
where
    C: Clone + serde::Serialize + std::hash::Hash + Eq,
    P: Clone,
    A: Clone,
    K: Clone,
{
    fn channel(&self, channel_hash: &Blake2b256Hash) -> Result<&C, RSpaceError> {
        self.channels.get(channel_hash).ok_or_else(|| {
            mismatch(format!("the log names channel {channel_hash} that replay never used"))
        })
    }

    fn load_data(&mut self, channel_hash: &Blake2b256Hash) -> Result<(), RSpaceError> {
        if !self.data.contains_key(channel_hash) {
            let stored = self
                .store
                .get_data_arc(self.channel(channel_hash)?)
                .into_iter()
                .map(|datum| datum.as_ref().clone())
                .collect();
            self.data.insert(channel_hash.clone(), stored);
        }
        Ok(())
    }

    fn load_receives(&mut self, group: &Group) -> Result<(), RSpaceError> {
        if !self.receives.contains_key(group) {
            let channels = group
                .iter()
                .map(|h| self.channel(h).cloned())
                .collect::<Result<Vec<C>, _>>()?;
            let mut waiting = Vec::new();
            for receive in self.store.get_continuations_arc(&channels) {
                self.groups
                    .entry(receive.source.hash.clone())
                    .or_insert_with(|| group.clone());
                waiting.push(Waiting {
                    receive: receive.source.hash.clone(),
                    patterns: receive.patterns.clone(),
                    stored_starved: self.matcher.is_starved(&receive.continuation),
                    continuation: receive.continuation.clone(),
                });
            }
            self.receives.insert(group.clone(), waiting);
        }
        Ok(())
    }

    fn load_joins(&mut self, channel_hash: &Blake2b256Hash) -> Result<(), RSpaceError> {
        if !self.joins.contains_key(channel_hash) {
            let mut groups = HashSet::new();
            for channels in self.store.get_joins(self.channel(channel_hash)?) {
                let group: Group = channels.iter().map(hash).collect();
                for (joined_hash, joined) in group.iter().zip(channels) {
                    self.channels.entry(joined_hash.clone()).or_insert(joined);
                }
                self.load_receives(&group)?;
                groups.insert(group);
            }
            self.joins.insert(channel_hash.clone(), groups);
        }
        Ok(())
    }

    fn is_reissue(&mut self, event: &Blake2b256Hash, record: &[GuardCharge]) -> bool {
        match self.reissues.get_mut(event) {
            Some(due) if *due > 0 && record.is_empty() => {
                *due -= 1;
                true
            }
            _ => false,
        }
    }

    fn checked(
        &self,
        group: &Group,
        patterns: &[P],
        continuation: &K,
        per_bind: &[Vec<&Datum<A>>],
        arrived: Option<(&C, &Blake2b256Hash)>,
        receive: &Blake2b256Hash,
        record: &mut Vec<GuardCharge>,
    ) -> Result<Option<GuardCharge>, RSpaceError> {
        let channels = group
            .iter()
            .map(|h| self.channel(h).cloned())
            .collect::<Result<Vec<C>, _>>()?;
        let run = |budget: Option<i64>| -> Option<Outcome> {
            pass(
                self.matcher,
                &channels,
                patterns,
                continuation,
                per_bind,
                arrived,
                budget,
            )
        };
        let full = match run(None) {
            Some(full) if full.candidates > 0 => full,
            _ => return Ok(None),
        };
        let was_starved = self.matcher.is_starved(continuation);
        let Some(at) = record.iter().position(|charge| &charge.receive == receive) else {
            if was_starved {
                return Ok(None);
            }
            return Err(mismatch(format!(
                "receive {receive} had new candidates at an arrival that records no guard charge \
                 for it"
            )));
        };
        let charge = record.remove(at);
        if was_starved && charge.starved && charge.phlo == 0 {
            return Err(mismatch(format!(
                "receive {receive} is recorded with no guard work and no change of its mark"
            )));
        }
        if charge.starved {
            let stopped = run(Some(charge.phlo));
            let valid = charge.phlo >= 0
                && charge.phlo < full.phlo
                && stopped.is_some_and(|stopped| stopped.starved && stopped.phlo == charge.phlo);
            if !valid {
                return Err(mismatch(format!(
                    "receive {receive} is recorded as starved after {} phlo, which is not the \
                     cost of a run stopped before its full cost of {}",
                    charge.phlo, full.phlo
                )));
            }
        } else if charge.phlo != full.phlo {
            return Err(mismatch(format!(
                "receive {receive} is recorded with a guard charge of {} phlo, and its new \
                 candidates cost {}",
                charge.phlo, full.phlo
            )));
        }
        Ok(Some(charge))
    }

    fn settle(&mut self, continuation: &K, charge: &GuardCharge) -> Option<K> {
        if charge.phlo > 0 {
            self.debits.push(GuardDebit {
                continuation: continuation.clone(),
                phlo: charge.phlo,
            });
        }
        if charge.starved != self.matcher.is_starved(continuation) {
            self.matcher.marked_starved(continuation, charge.starved)
        } else {
            None
        }
    }

    fn produce(&mut self, produce: &Produce) -> Result<(), RSpaceError> {
        let Some(sent) = self.term.data.get(&produce.hash) else {
            return Err(mismatch(format!(
                "the log names datum {}, which replay never sent",
                produce.hash
            )));
        };
        let datum = Datum {
            a: sent.clone(),
            persist: produce.persistent,
            source: produce.clone(),
            size: 0,
        };
        let mut record = produce.guard_charges.clone();
        self.load_joins(&produce.channel_hash)?;
        if !self.is_reissue(&produce.hash, &record) {
            let channel = self.channel(&produce.channel_hash)?.clone();
            let groups: Vec<Group> = self.joins[&produce.channel_hash].iter().cloned().collect();
            for group in groups {
                for channel_hash in &group {
                    self.load_data(channel_hash)?;
                }
                let count = self.receives.get(&group).map_or(0, Vec::len);
                for index in 0..count {
                    let waiting = &self.receives[&group][index];
                    if !self.matcher.charges_guard(&waiting.continuation) {
                        continue;
                    }
                    let per_bind: Vec<Vec<&Datum<A>>> = group
                        .iter()
                        .map(|channel_hash| {
                            let arriving =
                                (*channel_hash == produce.channel_hash).then_some(&datum);
                            arriving
                                .into_iter()
                                .chain(self.data[channel_hash].iter())
                                .collect()
                        })
                        .collect();
                    let arrived = (!self.matcher.is_starved(&waiting.continuation))
                        .then_some((&channel, &produce.hash));
                    let receive = waiting.receive.clone();
                    let continuation = waiting.continuation.clone();
                    let charge = self.checked(
                        &group,
                        &waiting.patterns,
                        &continuation,
                        &per_bind,
                        arrived,
                        &receive,
                        &mut record,
                    )?;
                    if let Some(charge) = charge {
                        if let Some(marked) = self.settle(&continuation, &charge) {
                            self.receives.get_mut(&group).expect("loaded")[index].continuation =
                                marked;
                        }
                    }
                }
            }
        }
        if let Some(extra) = record.first() {
            return Err(mismatch(format!(
                "the send {} records a guard charge for receive {}, which had no new candidate",
                produce.hash, extra.receive
            )));
        }
        self.load_data(&produce.channel_hash)?;
        self.data
            .get_mut(&produce.channel_hash)
            .expect("loaded above")
            .push(datum);
        Ok(())
    }

    fn consume(&mut self, consume: &Consume) -> Result<(), RSpaceError> {
        let Some(content) = self.term.receives.get(&consume.hash) else {
            return Err(mismatch(format!(
                "the log names receive {}, which replay never made",
                consume.hash
            )));
        };
        let group: Group = content.channels.iter().map(hash).collect();
        let mut record = consume.guard_charges.clone();
        let mut continuation = content.continuation.clone();
        if !self.is_reissue(&consume.hash, &record) && self.matcher.charges_guard(&continuation) {
            for channel_hash in &group {
                self.load_data(channel_hash)?;
            }
            let per_bind: Vec<Vec<&Datum<A>>> = group
                .iter()
                .map(|channel_hash| self.data[channel_hash].iter().collect())
                .collect();
            let charge = self.checked(
                &group,
                &content.patterns,
                &continuation,
                &per_bind,
                None,
                &consume.hash,
                &mut record,
            )?;
            if let Some(charge) = charge {
                if let Some(marked) = self.settle(&continuation, &charge) {
                    continuation = marked;
                }
            }
        }
        if !record.is_empty() {
            return Err(mismatch(format!(
                "the receive {} records a guard charge that it did not make",
                consume.hash
            )));
        }
        self.load_receives(&group)?;
        self.receives
            .get_mut(&group)
            .expect("loaded above")
            .push(Waiting {
                receive: consume.hash.clone(),
                patterns: content.patterns.clone(),
                continuation,
                stored_starved: false,
            });
        for channel_hash in &group {
            self.load_joins(channel_hash)?;
            self.joins
                .get_mut(channel_hash)
                .expect("loaded above")
                .insert(group.clone());
        }
        Ok(())
    }

    fn comm(&mut self, comm: &COMM) -> Result<(), RSpaceError> {
        let consume_position = self.latest.get(&comm.consume.hash).copied();
        let produce_positions: Vec<Option<usize>> = comm
            .produces
            .iter()
            .map(|produce| self.latest.get(&produce.hash).copied())
            .collect();
        let trigger = produce_positions
            .iter()
            .copied()
            .chain(std::iter::once(consume_position))
            .flatten()
            .max();
        let triggered = |position: Option<usize>| trigger.is_some() && position == trigger;

        let group = self.groups.get(&comm.consume.hash).cloned().ok_or_else(|| {
            mismatch(format!(
                "a COMM names receive {}, which replay never made and no send found waiting",
                comm.consume.hash
            ))
        })?;
        self.load_receives(&group)?;
        let waiting = self.receives.get_mut(&group).expect("loaded above");
        let at = waiting
            .iter()
            .position(|w| {
                w.receive == comm.consume.hash && !self.matcher.is_starved(&w.continuation)
            })
            .ok_or_else(|| {
                mismatch(format!(
                    "a COMM takes receive {}, which is starved or not waiting at that point in \
                     the log",
                    comm.consume.hash
                ))
            })?;
        if !comm.consume.persistent || triggered(consume_position) {
            waiting.remove(at);
        }
        if comm.consume.persistent && triggered(consume_position) {
            *self.reissues.entry(comm.consume.hash.clone()).or_default() += 1;
        }
        for (produce, position) in comm.produces.iter().zip(produce_positions) {
            if !produce.persistent || triggered(position) {
                self.load_data(&produce.channel_hash)?;
                let data = self
                    .data
                    .get_mut(&produce.channel_hash)
                    .expect("loaded above");
                let at = data
                    .iter()
                    .position(|datum| datum.source.hash == produce.hash)
                    .ok_or_else(|| {
                        mismatch(format!(
                            "a COMM takes datum {}, which is not waiting at that point in the log",
                            produce.hash
                        ))
                    })?;
                data.remove(at);
            }
            if produce.persistent && triggered(position) {
                *self.reissues.entry(produce.hash.clone()).or_default() += 1;
            }
        }
        Ok(())
    }
}
