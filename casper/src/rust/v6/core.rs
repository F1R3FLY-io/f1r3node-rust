use std::collections::{HashMap, HashSet, VecDeque};

use models::rust::block_hash::BlockHash;
use prost::bytes::Bytes;

use super::body::{Attestation, StateHash};
use super::evidence::{Evidence, InvalidRecordReason, Offence};
use super::record::{ExecutionRecord, FixMarks, Prior, PriorEntry, PriorStatus, VoidReason};
use super::store::{MemoryRecordStore, RecordStore, Retention};
use crate::rust::finality::deploy_lifecycle::ExecutionFact;

#[derive(Clone, Debug)]
pub struct CoreParams {
    pub max_speculation: usize,
    pub fallback_distance: usize,
    pub retained_records: usize,
    pub deploy_lifespan: i64,
    pub max_unattested: i64,
}

pub const DEFAULT_MAX_UNATTESTED: i64 = 128;

pub const MAX_INCLUSION_CHECK_DEFERRALS: u32 = 64;

pub const DEFAULT_FALLBACK_DISTANCE: usize = 8;

pub const SPECULATION_PER_VALIDATOR: usize = 8;

pub const ESCALATION_HEIGHTS: usize = 4;

impl Default for CoreParams {
    fn default() -> Self {
        CoreParams {
            max_speculation: 32,
            fallback_distance: DEFAULT_FALLBACK_DISTANCE,
            retained_records: super::store::DEFAULT_RETAINED_RECORDS,
            deploy_lifespan: crate::rust::casper::DEPLOY_LIFESPAN_DEFAULT,
            max_unattested: DEFAULT_MAX_UNATTESTED,
        }
    }
}

#[derive(Clone, Debug)]
struct Candidate<R> {
    citer: BlockHash,
    citer_index: usize,
    record: R,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action<R> {
    Idle,
    Replay {
        target: BlockHash,
        citer: BlockHash,
        record: R,
    },
    Execute {
        target: BlockHash,
        pre_root: StateHash,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InclusionCheck {
    pub block: BlockHash,
    pub sender: Bytes,
    pub attested: BlockHash,
    pub root: StateHash,
    pub deferrals: u32,
}

#[derive(Clone, Debug)]
struct PendingAttestation {
    citer: BlockHash,
    sender: Bytes,
    root: StateHash,
    carries_envelopes: bool,
}

pub struct EmittedBlock<R> {
    pub hash: BlockHash,
    pub sender: Bytes,
    pub block_number: i64,
    pub envelope_ids: Vec<Bytes>,
    pub unreadable: Vec<Bytes>,
    pub records: Vec<R>,
}

pub struct ExecutorCore<R: ExecutionRecord> {
    params: CoreParams,
    base: usize,
    window: VecDeque<BlockHash>,
    index: HashMap<BlockHash, usize>,
    senders: HashMap<BlockHash, Bytes>,
    proposers: HashMap<Bytes, usize>,
    citers: HashMap<Bytes, usize>,
    citing_blocks: HashSet<BlockHash>,
    numbers: HashMap<BlockHash, i64>,
    unreadable: HashMap<BlockHash, Vec<Bytes>>,
    envelopes: HashMap<BlockHash, Vec<Bytes>>,
    store: Box<dyn RecordStore<R>>,
    spec: VecDeque<R>,
    available: HashMap<BlockHash, usize>,
    citations: HashMap<BlockHash, Vec<Candidate<R>>>,
    dismissed: HashMap<BlockHash, HashSet<BlockHash>>,
    cited: HashMap<BlockHash, HashSet<StateHash>>,
    pending_attestations: HashMap<BlockHash, Vec<PendingAttestation>>,
    pending_by_citer: HashMap<BlockHash, BlockHash>,
    inclusion_due: VecDeque<InclusionCheck>,
    inclusion_deferred: Vec<InclusionCheck>,
    inclusion_seen: HashSet<BlockHash>,
    evidence: Vec<Evidence>,
    store_error: Option<String>,
    voided: VecDeque<(BlockHash, VoidReason)>,
    tally: HashMap<Bytes, (i32, Attestation)>,
}

impl<R: ExecutionRecord> ExecutorCore<R> {
    pub fn new(genesis: BlockHash, genesis_root: StateHash, params: CoreParams) -> Self {
        let store = MemoryRecordStore::new(
            genesis,
            genesis_root,
            Retention::LastBlocks(params.retained_records),
        );
        Self::with_store(params, Box::new(store))
    }

    pub fn with_store(params: CoreParams, store: Box<dyn RecordStore<R>>) -> Self {
        ExecutorCore {
            params,
            base: store.canonical_len(),
            window: VecDeque::new(),
            index: HashMap::new(),
            senders: HashMap::new(),
            proposers: HashMap::new(),
            citers: HashMap::new(),
            citing_blocks: HashSet::new(),
            numbers: HashMap::new(),
            unreadable: HashMap::new(),
            envelopes: HashMap::new(),
            store,
            spec: VecDeque::new(),
            available: HashMap::new(),
            citations: HashMap::new(),
            dismissed: HashMap::new(),
            cited: HashMap::new(),
            pending_attestations: HashMap::new(),
            pending_by_citer: HashMap::new(),
            inclusion_due: VecDeque::new(),
            inclusion_deferred: Vec::new(),
            inclusion_seen: HashSet::new(),
            evidence: Vec::new(),
            store_error: None,
            voided: VecDeque::new(),
            tally: HashMap::new(),
        }
    }

    pub fn reset(&mut self) -> Result<(), String> {
        self.store.reset().map_err(|error| error.to_string())?;
        self.base = self.store.canonical_len();
        self.window.clear();
        self.index.clear();
        self.senders.clear();
        self.proposers.clear();
        self.citers.clear();
        self.citing_blocks.clear();
        self.numbers.clear();
        self.unreadable.clear();
        self.envelopes.clear();
        self.spec.clear();
        self.available.clear();
        self.citations.clear();
        self.dismissed.clear();
        self.cited.clear();
        self.pending_attestations.clear();
        self.pending_by_citer.clear();
        self.inclusion_due.clear();
        self.inclusion_deferred.clear();
        self.inclusion_seen.clear();
        self.store_error = None;
        self.voided.clear();
        self.tally.clear();
        Ok(())
    }

    fn at(&self, position: usize) -> Option<&BlockHash> {
        position
            .checked_sub(self.base)
            .and_then(|offset| self.window.get(offset))
    }

    fn order_len(&self) -> usize { self.base + self.window.len() }

    pub fn is_emitted(&self, block: &BlockHash) -> bool {
        self.index.contains_key(block) || self.store.executed(block).is_some()
    }

    pub fn resident(&self) -> usize {
        self.window.len()
            + self.index.len()
            + self.senders.len()
            + self.proposers.len()
            + self.citers.len()
            + self.citing_blocks.len()
            + self.numbers.len()
            + self.unreadable.len()
            + self.envelopes.len()
            + self.spec.len()
            + self.available.len()
            + self.citations.len()
            + self.dismissed.len()
            + self.cited.len()
            + self.pending_attestations.len()
            + self.pending_by_citer.len()
            + self.inclusion_due.len()
            + self.inclusion_deferred.len()
            + self.inclusion_seen.len()
            + self.store.resident()
    }

    fn prune(&mut self) {
        while self.base < self.canon_pos() {
            let Some(block) = self.window.pop_front() else {
                self.base = self.canon_pos();
                break;
            };
            self.base += 1;
            self.index.remove(&block);
            if let Some(sender) = self.senders.remove(&block) {
                if self.citing_blocks.remove(&block) {
                    Self::decrement(&mut self.citers, &sender);
                }
                Self::decrement(&mut self.proposers, &sender);
            }
            self.numbers.remove(&block);
            self.unreadable.remove(&block);
            self.envelopes.remove(&block);
            self.citations.remove(&block);
            self.available.remove(&block);
            self.dismissed.remove(&block);
            self.cited.remove(&block);
            self.inclusion_seen.remove(&block);
            if let Some(attested) = self.pending_by_citer.remove(&block) {
                if !self.is_emitted(&attested) {
                    if let Some(pending) = self.pending_attestations.get_mut(&attested) {
                        pending.retain(|p| p.citer != block);
                        if pending.is_empty() {
                            self.pending_attestations.remove(&attested);
                        }
                    }
                    tracing::warn!(
                        target: "f1r3fly.v6",
                        block = %hex::encode(&block),
                        attested = %hex::encode(&attested),
                        "a canonical block attests a block that was never emitted; its attestation is dropped"
                    );
                }
            }
        }
    }

    pub fn take_store_error(&mut self) -> Option<String> { self.store_error.take() }

    fn statuses(&self, record: &R) -> Vec<(Bytes, PriorEntry)> {
        let Some(&block_number) = self.numbers.get(record.target()) else {
            return Vec::new();
        };
        let position = self
            .index
            .get(record.target())
            .map_or(u64::MAX, |index| *index as u64);
        let entry = |status| PriorEntry {
            block_number,
            position,
            status,
            completed: false,
        };
        match record.void_reason() {
            Some(VoidReason::CloseFailed) => record
                .envelope_ids()
                .iter()
                .map(|id| (id.clone(), entry(PriorStatus::Discarded)))
                .collect(),
            Some(VoidReason::UnreadableTerms) => self
                .unreadable
                .get(record.target())
                .into_iter()
                .flatten()
                .map(|id| (id.clone(), entry(PriorStatus::Discarded)))
                .collect(),
            Some(_) => Vec::new(),
            None => record
                .envelope_ids()
                .iter()
                .zip(record.ran().into_iter().zip(record.completed()))
                .filter(|(_, (ran, _))| *ran)
                .map(|(id, (_, completed))| {
                    (id.clone(), PriorEntry {
                        completed,
                        ..entry(PriorStatus::Included)
                    })
                })
                .collect(),
        }
    }

    pub fn prior_at(&self, envelope: &[u8], attested: &BlockHash) -> Option<PriorStatus> {
        let attested = self.store.position_of(attested)? as u64;
        self.store
            .prior(envelope)
            .ok()
            .flatten()
            .filter(|entry| entry.position <= attested)
            .map(|entry| entry.status)
    }

    pub fn execution_fact(&self, envelope: &[u8], basis: &BlockHash) -> ExecutionFact {
        let Some(basis) = self.store.position_of(basis) else {
            return ExecutionFact::Unsettled;
        };
        let entry = match self.store.prior(envelope) {
            Ok(entry) => entry,
            Err(error) => {
                tracing::warn!(
                    target: "f1r3fly.casper.lifecycle",
                    sig = %hex::encode(&envelope[..8.min(envelope.len())]),
                    %error,
                    "the executor outcome of a deploy could not be read; its verdict waits"
                );
                return ExecutionFact::Unsettled;
            }
        };
        match entry {
            Some(entry) if entry.status == PriorStatus::Included => {
                if entry.position > basis as u64 {
                    ExecutionFact::Unsettled
                } else if entry.completed {
                    ExecutionFact::Completed
                } else {
                    ExecutionFact::RanIncomplete
                }
            }
            _ => ExecutionFact::NotRun,
        }
    }

    pub fn prior(&self, target: &BlockHash) -> Prior {
        let (Some(&index), Some(&number)) = (self.index.get(target), self.numbers.get(target))
        else {
            return Prior::new();
        };
        let ids = self.envelopes.get(target).cloned().unwrap_or_default();
        let in_window = |entry: &PriorEntry| {
            entry.position < index as u64
                && entry
                    .block_number
                    .saturating_add(self.params.deploy_lifespan)
                    > number
        };
        let mut prior = Prior::new();
        for id in &ids {
            if let Some(entry) = self.store.prior(id).ok().flatten().filter(in_window) {
                prior.insert(id.clone(), entry.status);
            }
        }
        for record in &self.spec {
            if self.index.get(record.target()).is_none_or(|i| *i >= index) {
                break;
            }
            for (id, entry) in self.statuses(record) {
                if ids.contains(&id) && in_window(&entry) {
                    prior.entry(id).or_insert(entry.status);
                }
            }
        }
        prior
    }

    pub fn params(&self) -> &CoreParams { &self.params }

    pub fn position_of(&self, block: &BlockHash) -> Option<usize> { self.store.position_of(block) }

    pub fn count(&mut self, sender: &Bytes, seq_num: i32, attestation: &Attestation) {
        match self.tally.get(sender) {
            Some((seen, _)) if *seen >= seq_num => {}
            _ => {
                self.tally
                    .insert(sender.clone(), (seq_num, attestation.clone()));
            }
        }
    }

    pub fn attested_position<N: Clone + Into<num_bigint::BigInt>>(
        &self,
        bonds: &[(Bytes, N)],
    ) -> Option<usize> {
        let bonds: Vec<_> = bonds
            .iter()
            .map(|(key, stake)| (key, stake.clone().into().max(0.into())))
            .collect();
        let total: num_bigint::BigInt = bonds.iter().map(|(_, stake)| stake).sum();
        if total == 0.into() {
            return None;
        }
        let mut support: Vec<(usize, num_bigint::BigInt)> = bonds
            .iter()
            .filter(|(_, stake)| stake > &0.into())
            .filter_map(|(validator, stake)| {
                let (_, attestation) = self.tally.get(*validator)?;
                let position = self.store.position_of(&attestation.block_hash)?;
                (self.store.executed(&attestation.block_hash).as_ref() == Some(&attestation.root))
                    .then_some((position, stake.clone()))
            })
            .collect();
        support.sort_by(|a, b| b.0.cmp(&a.0));
        let mut behind = num_bigint::BigInt::from(0);
        for (position, stake) in support {
            behind += stake;
            if &behind * 3u8 > &total * 2u8 {
                return Some(position);
            }
        }
        None
    }

    pub fn register_unrun_after(&self, position: usize) -> usize {
        let mut registered = 0;
        for index in (position + 1)..self.store.canonical_len() {
            let Some(record) = self
                .store
                .canonical_at(index)
                .and_then(|block| self.store.record(&block))
            else {
                continue;
            };
            register_unrun(&record);
            registered += 1;
        }
        registered
    }

    pub fn take_voided(&mut self) -> Vec<(BlockHash, VoidReason)> {
        self.voided.drain(..).collect()
    }

    pub fn void_count(&self, proposer: &Bytes, reason: VoidReason) -> u64 {
        self.store.void_count(proposer, reason)
    }

    fn sender_of(&self, block: &BlockHash) -> Bytes {
        self.senders.get(block).cloned().unwrap_or_default()
    }

    fn canon_pos(&self) -> usize { self.store.canonical_len() }

    fn canon_root(&self) -> StateHash { self.store.canonical_root() }

    pub fn live_roots(&self, lfb: Option<&BlockHash>) -> Result<Vec<StateHash>, String> {
        let len = self.store.canonical_len();
        let start = lfb
            .and_then(|block| self.store.position_of(block))
            .unwrap_or(0);
        let mut roots = vec![self.store.canonical_root()];
        for index in start..len {
            let block = self
                .store
                .canonical_at_checked(index)
                .map_err(|e| format!("canonical position {index} is unreadable: {e}"))?
                .ok_or_else(|| format!("canonical position {index} is missing"))?;
            let root = self
                .store
                .executed_checked(&block)
                .map_err(|e| format!("the root of canonical position {index} is unreadable: {e}"))?
                .ok_or_else(|| format!("the root of canonical position {index} is missing"))?;
            roots.push(root);
        }
        for record in &self.spec {
            roots.push(record.pre_root().clone());
            roots.push(record.post_root().clone());
        }
        Ok(roots)
    }

    pub fn emit(&mut self, block: EmittedBlock<R>) {
        if self.is_emitted(&block.hash) {
            return;
        }
        let citer_index = self.order_len();
        self.index.insert(block.hash.clone(), citer_index);
        self.window.push_back(block.hash.clone());
        *self.proposers.entry(block.sender.clone()).or_default() += 1;
        if block
            .records
            .iter()
            .any(|r| self.senders.get(r.target()) != Some(&block.sender))
        {
            self.citing_blocks.insert(block.hash.clone());
            *self.citers.entry(block.sender.clone()).or_default() += 1;
        }
        self.senders.insert(block.hash.clone(), block.sender);
        self.numbers.insert(block.hash.clone(), block.block_number);
        if !block.unreadable.is_empty() {
            self.unreadable.insert(block.hash.clone(), block.unreadable);
        }
        self.envelopes
            .insert(block.hash.clone(), block.envelope_ids);
        for record in block.records {
            if !self.index.contains_key(record.target()) {
                continue;
            }
            self.citations
                .entry(record.target().clone())
                .or_default()
                .push(Candidate {
                    citer: block.hash.clone(),
                    citer_index,
                    record,
                });
        }
    }

    pub fn attestation(&self) -> Attestation {
        Attestation {
            block_hash: self
                .store
                .canonical_at(self.canon_pos() - 1)
                .expect("the store holds every canonical position"),
            root: self.canon_root(),
        }
    }

    pub fn executed(&self, block: &BlockHash) -> Option<StateHash> { self.store.executed(block) }

    pub fn record(&self, block: &BlockHash) -> Option<R> { self.store.record(block) }

    pub fn canonical_len(&self) -> usize { self.canon_pos() }

    pub fn emitted_len(&self) -> usize { self.order_len() }

    pub fn speculation_len(&self) -> usize { self.spec.len() }

    pub fn evidence(&self) -> &[Evidence] { &self.evidence }

    pub fn take_evidence(&mut self) -> Vec<Evidence> { std::mem::take(&mut self.evidence) }

    pub fn next_inclusion_check(&mut self) -> Option<InclusionCheck> {
        self.inclusion_due.pop_front()
    }

    pub fn defer_inclusion_check(&mut self, check: InclusionCheck) {
        self.inclusion_deferred.push(check);
    }

    pub fn retry_deferred_inclusion_checks(&mut self) -> Vec<InclusionCheck> {
        let mut dropped = Vec::new();
        for mut check in std::mem::take(&mut self.inclusion_deferred) {
            check.deferrals += 1;
            if check.deferrals > MAX_INCLUSION_CHECK_DEFERRALS {
                dropped.push(check);
            } else {
                self.inclusion_due.push_back(check);
            }
        }
        dropped
    }

    fn inclusion_due_for(&mut self, block: &BlockHash, sender: &Bytes, attestation: &Attestation) {
        if self.inclusion_seen.insert(block.clone()) {
            self.inclusion_due.push_back(InclusionCheck {
                block: block.clone(),
                sender: sender.clone(),
                attested: attestation.block_hash.clone(),
                root: attestation.root.clone(),
                deferrals: 0,
            });
        }
    }

    pub fn next_action(&mut self) -> Action<R> {
        loop {
            if self.store_error.is_some() {
                return Action::Idle;
            }
            let Some(target) = self.at(self.canon_pos()).cloned() else {
                break;
            };
            let target_index = self.canon_pos();
            let mut candidates: Vec<Candidate<R>> = self
                .citations
                .get(&target)
                .map(|c| {
                    c.iter()
                        .filter(|c| c.citer_index > target_index)
                        .filter(|c| {
                            !self
                                .dismissed
                                .get(&target)
                                .is_some_and(|citers| citers.contains(&c.citer))
                        })
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            candidates.sort_by_key(|c| c.citer_index);
            let Some(candidate) = candidates.into_iter().next() else {
                break;
            };
            if *candidate.record.pre_root() != self.canon_root() {
                self.dismiss(candidate.citer, target);
                continue;
            }
            let expected = self.envelopes.get(&target).cloned().unwrap_or_default();
            if candidate.record.envelope_ids() != expected.as_slice() {
                self.evidence.push(Evidence {
                    offender: self.sender_of(&candidate.citer),
                    citer: candidate.citer.clone(),
                    target: target.clone(),
                    offence: Offence::InvalidRecord {
                        reason: InvalidRecordReason::Envelopes,
                        record: candidate.record.encode(),
                    },
                });
                self.dismiss(candidate.citer, target);
                continue;
            }
            let matches_own = self
                .spec
                .front()
                .map(|own| own.target() == &target && own.digest() == candidate.record.digest())
                .unwrap_or(false);
            if matches_own {
                self.fix(target, candidate.citer, candidate.record);
                continue;
            }
            return Action::Replay {
                target,
                citer: candidate.citer,
                record: candidate.record,
            };
        }
        let next = self.canon_pos() + self.spec.len();
        if self.may_speculate() {
            if let Some(target) = self.at(next).cloned() {
                let pre_root = self
                    .spec
                    .back()
                    .map(|r| r.post_root().clone())
                    .unwrap_or_else(|| self.canon_root());
                return Action::Execute { target, pre_root };
            }
        }
        Action::Idle
    }

    fn may_speculate(&self) -> bool {
        let ahead = self.spec.len();
        ahead < self.params.max_speculation
            || ahead
                < self
                    .proposers
                    .len()
                    .saturating_mul(SPECULATION_PER_VALIDATOR)
    }

    fn decrement(counts: &mut HashMap<Bytes, usize>, sender: &Bytes) {
        if let Some(count) = counts.get_mut(sender) {
            *count -= 1;
            if *count == 0 {
                counts.remove(sender);
            }
        }
    }

    fn dismiss(&mut self, citer: BlockHash, target: BlockHash) {
        self.dismissed.entry(target).or_default().insert(citer);
    }

    pub fn apply_replay(
        &mut self,
        target: &BlockHash,
        citer: &BlockHash,
        record: &R,
        result: Result<StateHash, String>,
    ) {
        if self.at(self.canon_pos()) != Some(target) || *record.pre_root() != self.canon_root() {
            return;
        }
        match result {
            Ok(root) if root == *record.post_root() => {
                self.fix(target.clone(), citer.clone(), record.clone())
            }
            _ => {
                self.evidence.push(Evidence {
                    offender: self.sender_of(citer),
                    citer: citer.clone(),
                    target: target.clone(),
                    offence: Offence::InvalidRecord {
                        reason: InvalidRecordReason::Replay,
                        record: record.encode(),
                    },
                });
                self.dismiss(citer.clone(), target.clone());
            }
        }
    }

    pub fn apply_execute(&mut self, record: R) {
        let next = self.canon_pos() + self.spec.len();
        let expected_pre = self
            .spec
            .back()
            .map(|r| r.post_root().clone())
            .unwrap_or_else(|| self.canon_root());
        if self.at(next) == Some(record.target()) && *record.pre_root() == expected_pre {
            self.available
                .insert(record.target().clone(), self.order_len().saturating_sub(1));
            self.spec.push_back(record);
        }
    }

    pub fn records_to_cite(&self, self_key: &Bytes, max: usize) -> Vec<R> {
        let newest = self.order_len().saturating_sub(1);
        let backups: Vec<(&Bytes, u64)> = self.citers.keys().map(|k| (k, key_seed(k))).collect();
        self.spec
            .iter()
            .filter(|r| {
                !self
                    .cited
                    .get(r.target())
                    .is_some_and(|roots| roots.contains(r.pre_root()))
            })
            .filter(|r| !self.has_live_citation(r))
            .filter(|r| {
                let owner = self.senders.get(r.target());
                if owner == Some(self_key) {
                    return true;
                }
                let Some(position) = self.index.get(r.target()).copied() else {
                    return false;
                };
                let available = self
                    .available
                    .get(r.target())
                    .map_or(position, |at| (*at).max(position));
                newest.saturating_sub(position) >= self.params.fallback_distance
                    && Self::designated(
                        &backups,
                        self.proposers.len(),
                        owner,
                        self_key,
                        position,
                        newest.saturating_sub(available),
                        &self.params,
                    )
            })
            .take(max)
            .cloned()
            .collect()
    }

    fn has_live_citation(&self, record: &R) -> bool {
        let Some(target_index) = self.index.get(record.target()).copied() else {
            return false;
        };
        let dismissed = self.dismissed.get(record.target());
        let expected = self
            .envelopes
            .get(record.target())
            .map(Vec::as_slice)
            .unwrap_or_default();
        self.citations
            .get(record.target())
            .is_some_and(|candidates| {
                candidates.iter().any(|c| {
                    c.citer_index > target_index
                        && c.record.pre_root() == record.pre_root()
                        && c.record.envelope_ids() == expected
                        && !dismissed.is_some_and(|citers| citers.contains(&c.citer))
                })
            })
    }

    fn designated(
        citers: &[(&Bytes, u64)],
        proposers: usize,
        owner: Option<&Bytes>,
        self_key: &Bytes,
        position: usize,
        waited: usize,
        params: &CoreParams,
    ) -> bool {
        let step = ESCALATION_HEIGHTS.saturating_mul(proposers.max(1));
        let level = waited.saturating_sub(params.fallback_distance) / step;
        let wanted = u32::try_from(level)
            .ok()
            .and_then(|level| 1usize.checked_shl(level))
            .unwrap_or(usize::MAX);
        let rank = |seed: u64| mix(seed ^ position as u64);
        let backups = citers.iter().filter(|(k, _)| Some(*k) != owner);
        let Some(own) = backups
            .clone()
            .find(|(k, _)| *k == self_key)
            .map(|(k, seed)| (rank(*seed), *k))
        else {
            return wanted > backups.count();
        };
        backups.filter(|(k, seed)| (rank(*seed), *k) < own).count() < wanted
    }

    pub fn mark_cited(&mut self, records: &[R]) {
        for r in records {
            self.cited
                .entry(r.target().clone())
                .or_default()
                .insert(r.pre_root().clone());
        }
    }

    pub fn observe_attestation(
        &mut self,
        citer: &BlockHash,
        sender: &Bytes,
        attestation: &Attestation,
        carries_envelopes: bool,
    ) {
        match self.store.executed(&attestation.block_hash) {
            Some(executed) => {
                if executed == attestation.root {
                    if carries_envelopes {
                        self.inclusion_due_for(citer, sender, attestation);
                    }
                } else {
                    let canonical_record = self
                        .store
                        .record(&attestation.block_hash)
                        .map(|record| record.encode());
                    self.evidence.push(Evidence {
                        offender: sender.clone(),
                        citer: citer.clone(),
                        target: attestation.block_hash.clone(),
                        offence: Offence::Misattestation {
                            attested: attestation.root.clone(),
                            executed,
                            canonical_record,
                        },
                    });
                }
            }
            None => {
                self.pending_by_citer
                    .insert(citer.clone(), attestation.block_hash.clone());
                self.pending_attestations
                    .entry(attestation.block_hash.clone())
                    .or_default()
                    .push(PendingAttestation {
                        citer: citer.clone(),
                        sender: sender.clone(),
                        root: attestation.root.clone(),
                        carries_envelopes,
                    });
            }
        }
    }

    fn fix(&mut self, target: BlockHash, citer: BlockHash, record: R) {
        let root = record.post_root().clone();
        let misattested = self
            .pending_attestations
            .get(&target)
            .is_some_and(|pending| pending.iter().any(|p| p.root != root));
        let encoded = misattested.then(|| record.encode());
        let void = record.void_reason();
        let proposer = self.sender_of(&target);
        let marks = FixMarks {
            void: void.map(|reason| (proposer.clone(), reason)),
            statuses: self.statuses(&record),
        };
        let speculation_holds = self.spec.front().is_some_and(|own| {
            own.target() == &target
                && own.post_root() == &root
                && self.statuses(own) == marks.statuses
        });
        let fixed = self
            .store
            .fix_marked(target.clone(), citer.clone(), record, &marks);
        if let Err(error) = fixed {
            self.store_error = Some(error.to_string());
            return;
        }
        if let Some(record) = self.store.record(&target) {
            register_unrun(&record);
        }
        if let Some(reason) = void {
            metrics::counter!(
                crate::rust::metrics_constants::V7_VOID_BLOCKS_METRIC,
                "source" => crate::rust::metrics_constants::CASPER_METRICS_SOURCE,
                "reason" => reason.label()
            )
            .increment(1);
            self.evidence.push(Evidence {
                offender: proposer,
                citer,
                target: target.clone(),
                offence: Offence::VoidBlock { reason },
            });
            self.voided.push_back((target.clone(), reason));
        }
        if speculation_holds {
            self.spec.pop_front();
        } else {
            self.spec.clear();
        }
        self.citations.remove(&target);
        for pending in self
            .pending_attestations
            .remove(&target)
            .unwrap_or_default()
        {
            self.pending_by_citer.remove(&pending.citer);
            if pending.root == root {
                if pending.carries_envelopes {
                    let attestation = Attestation {
                        block_hash: target.clone(),
                        root: root.clone(),
                    };
                    self.inclusion_due_for(&pending.citer, &pending.sender, &attestation);
                }
                continue;
            }
            self.evidence.push(Evidence {
                offender: pending.sender,
                citer: pending.citer,
                target: target.clone(),
                offence: Offence::Misattestation {
                    attested: pending.root,
                    executed: root.clone(),
                    canonical_record: encoded.clone(),
                },
            });
        }
        self.prune();
    }
}

fn key_seed(key: &[u8]) -> u64 {
    key.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn mix(x: u64) -> u64 {
    let x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

fn register_unrun<R: ExecutionRecord>(record: &R) {
    let unrun: HashSet<Bytes> = record
        .envelope_ids()
        .iter()
        .zip(record.ran())
        .filter(|(_, ran)| !ran || record.void_reason().is_some())
        .map(|(id, _)| id.clone())
        .collect();
    crate::rust::finality::block_facts::set_unrun(record.target(), unrun);
}

#[cfg(test)]
mod tests {
    use shared::rust::store::key_value_store::KvStoreError;

    use super::*;
    use crate::rust::v6::block_record::BlockRecord;
    use crate::rust::v6::propose::pack_records;
    use crate::rust::v6::resource_policy::MIN_BLOCK_RECORDS;
    use crate::rust::v6::validity::Limits;

    fn h(s: &str) -> Bytes { Bytes::copy_from_slice(s.as_bytes()) }

    fn rec(target: &str, pre: &str, post: &str) -> BlockRecord {
        BlockRecord::empty(h(target), h(pre), h(post))
    }

    fn block(name: &str, sender: &str, records: Vec<BlockRecord>) -> EmittedBlock<BlockRecord> {
        EmittedBlock {
            hash: h(name),
            sender: h(sender),
            block_number: 1,
            envelope_ids: vec![],
            unreadable: vec![],
            records,
        }
    }

    fn core() -> ExecutorCore<BlockRecord> {
        ExecutorCore::with_store(
            CoreParams {
                max_speculation: 4,
                fallback_distance: 2,
                retained_records: 2,
                deploy_lifespan: 50,
                max_unattested: DEFAULT_MAX_UNATTESTED,
            },
            Box::new(MemoryRecordStore::new(
                h("g"),
                h("r0"),
                Retention::LastBlocks(2),
            )),
        )
    }

    #[test]
    fn fixed_records_are_retained_up_to_the_bound() {
        let mut c = core();
        c.emit(block("b1", "v1", vec![]));
        c.emit(block("b2", "v2", vec![rec("b1", "r0", "r1")]));
        c.emit(block("b3", "v3", vec![rec("b2", "r1", "r2")]));
        c.emit(block("b4", "v4", vec![rec("b3", "r2", "r3")]));
        for _ in 0..3 {
            let Action::Replay {
                target,
                citer,
                record,
            } = c.next_action()
            else {
                panic!("expected a replay")
            };
            let root = record.post_root().clone();
            c.apply_replay(&target, &citer, &record, Ok(root));
        }
        assert_eq!(c.record(&h("b1")), None);
        assert_eq!(c.record(&h("b2")), Some(rec("b2", "r1", "r2")));
        assert_eq!(c.record(&h("b3")), Some(rec("b3", "r2", "r3")));
    }

    fn store_with_b1_fixed() -> Box<dyn RecordStore<BlockRecord>> {
        let mut store = MemoryRecordStore::new(h("g"), h("r0"), Retention::default());
        store.fix(h("b1"), h("c1"), rec("b1", "r0", "r1")).unwrap();
        Box::new(store)
    }

    struct FailingStore(MemoryRecordStore<BlockRecord>);

    impl RecordStore<BlockRecord> for FailingStore {
        fn canonical_len(&self) -> usize { self.0.canonical_len() }

        fn canonical_root(&self) -> StateHash { self.0.canonical_root() }

        fn canonical_at(&self, index: usize) -> Option<BlockHash> { self.0.canonical_at(index) }

        fn executed(&self, block: &BlockHash) -> Option<StateHash> { self.0.executed(block) }

        fn record(&self, block: &BlockHash) -> Option<BlockRecord> { self.0.record(block) }

        fn fix(
            &mut self,
            _target: BlockHash,
            _citer: BlockHash,
            _record: BlockRecord,
        ) -> Result<(), shared::rust::store::key_value_store::KvStoreError> {
            Err(shared::rust::store::key_value_store::KvStoreError::IoError(
                "disk full".to_string(),
            ))
        }

        fn reset(&mut self) -> Result<(), shared::rust::store::key_value_store::KvStoreError> {
            self.0.reset()
        }

        fn resident(&self) -> usize { self.0.resident() }

        fn position_of(&self, block: &BlockHash) -> Option<usize> { self.0.position_of(block) }
    }

    #[test]
    fn a_resumed_prefix_is_not_replayed() {
        let mut c = ExecutorCore::with_store(CoreParams::default(), store_with_b1_fixed());
        c.emit(block("b1", "v1", vec![]));
        c.emit(block("b2", "v2", vec![rec("b1", "r0", "r1")]));
        assert_eq!(c.canonical_len(), 2);
        assert_eq!(c.attestation(), Attestation {
            block_hash: h("b1"),
            root: h("r1")
        });
        assert_eq!(c.next_action(), Action::Execute {
            target: h("b2"),
            pre_root: h("r1")
        });
    }

    #[test]
    fn a_block_in_the_stored_prefix_is_not_emitted_again_and_a_reset_starts_afresh() {
        let mut c = ExecutorCore::with_store(CoreParams::default(), store_with_b1_fixed());
        assert_eq!(c.emitted_len(), 2);
        assert!(c.is_emitted(&h("b1")));
        c.emit(block("b1", "v1", vec![]));
        assert_eq!(c.emitted_len(), 2);
        c.emit(block("x1", "v1", vec![]));
        assert_eq!(c.emitted_len(), 3);
        assert_eq!(c.next_action(), Action::Execute {
            target: h("x1"),
            pre_root: h("r1")
        });
        c.reset().unwrap();
        assert_eq!(c.canonical_len(), 1);
        assert_eq!(c.emitted_len(), 1);
        assert_eq!(c.executed(&h("b1")), None);
        c.emit(block("x1", "v1", vec![]));
        assert_eq!(c.next_action(), Action::Execute {
            target: h("x1"),
            pre_root: h("r0")
        });
    }

    fn name(prefix: &str, i: usize) -> String { format!("{prefix}{i}") }

    #[test]
    fn the_window_stays_bounded_while_the_prefix_grows() {
        let mut c = ExecutorCore::with_store(
            CoreParams::default(),
            Box::new(MemoryRecordStore::new(
                h("g"),
                h("r0"),
                Retention::LastBlocks(0),
            )),
        );
        let mut largest = 0;
        for i in 1..=300 {
            let records = if i > 1 {
                vec![rec(&name("b", i - 1), &name("r", i - 2), &name("r", i - 1))]
            } else {
                vec![]
            };
            c.emit(block(&name("b", i), &name("v", i % 3), records));
            c.observe_attestation(
                &h(&name("b", i)),
                &h(&name("v", i % 3)),
                &Attestation {
                    block_hash: h(&name("b", i.saturating_sub(2).max(1))),
                    root: h(&name("r", i.saturating_sub(2).max(1))),
                },
                true,
            );
            loop {
                match c.next_action() {
                    Action::Replay {
                        target,
                        citer,
                        record,
                    } => {
                        let root = record.post_root().clone();
                        c.apply_replay(&target, &citer, &record, Ok(root));
                    }
                    Action::Execute { target, pre_root } => {
                        let post = h(&format!("own-{}", String::from_utf8_lossy(&target)));
                        c.apply_execute(BlockRecord::empty(target, pre_root, post));
                    }
                    Action::Idle => break,
                }
            }
            while c.next_inclusion_check().is_some() {}
            largest = largest.max(c.resident() - c.store.resident());
        }
        assert_eq!(c.canonical_len(), 300);
        assert!(largest <= 64, "the window grew to {largest}");
        assert!(c.evidence().is_empty(), "{:?}", c.evidence());
    }

    #[test]
    fn an_attestation_of_a_block_never_emitted_is_dropped_when_its_attester_leaves_the_window() {
        let mut c = core();
        c.observe_attestation(
            &h("y"),
            &h("vy"),
            &Attestation {
                block_hash: h("ghost"),
                root: h("rg"),
            },
            true,
        );
        assert_eq!(c.pending_attestations.len(), 1);
        c.emit(block("y", "vy", vec![]));
        c.emit(block("z", "vz", vec![rec("y", "r0", "r1")]));
        let Action::Replay {
            target,
            citer,
            record,
        } = c.next_action()
        else {
            panic!("expected a replay")
        };
        c.apply_replay(&target, &citer, &record, Ok(h("r1")));
        assert_eq!(c.canonical_len(), 2);
        assert!(c.pending_attestations.is_empty());
        assert!(c.pending_by_citer.is_empty());
        assert!(!c.index.contains_key(&h("y")));
        assert_eq!(c.emitted_len(), 3);
    }

    #[test]
    fn a_failed_write_stops_the_core_and_is_reported_once() {
        let store = FailingStore(MemoryRecordStore::new(
            h("g"),
            h("r0"),
            Retention::default(),
        ));
        let mut c = ExecutorCore::with_store(CoreParams::default(), Box::new(store));
        c.emit(block("b1", "v1", vec![]));
        c.emit(block("b2", "v2", vec![rec("b1", "r0", "r1")]));
        let Action::Replay {
            target,
            citer,
            record,
        } = c.next_action()
        else {
            panic!("expected a replay")
        };
        c.apply_replay(&target, &citer, &record, Ok(h("r1")));
        assert_eq!(c.canonical_len(), 1);
        assert_eq!(c.next_action(), Action::Idle);
        assert!(c.take_store_error().is_some());
        assert!(c.take_store_error().is_none());
    }

    #[test]
    fn live_roots_hold_the_canonical_suffix_from_the_lfb_and_the_speculation() {
        let mut c = core();
        c.emit(block("b1", "v1", vec![]));
        c.emit(block("b2", "v2", vec![rec("b1", "r0", "r1")]));
        c.emit(block("b3", "v3", vec![rec("b2", "r1", "r2")]));
        for _ in 0..2 {
            let Action::Replay {
                target,
                citer,
                record,
            } = c.next_action()
            else {
                panic!("expected a replay")
            };
            let root = record.post_root().clone();
            c.apply_replay(&target, &citer, &record, Ok(root));
        }
        assert_eq!(c.canonical_len(), 3);
        assert_eq!(c.next_action(), Action::Execute {
            target: h("b3"),
            pre_root: h("r2")
        });
        c.apply_execute(rec("b3", "r2", "r3"));

        let roots = c.live_roots(Some(&h("b1"))).unwrap();
        for root in ["r1", "r2", "r3"] {
            assert!(roots.contains(&h(root)), "{root} is not held: {roots:?}");
        }
        assert!(!roots.contains(&h("r0")), "a root below the LFB is held");

        let roots = c.live_roots(Some(&h("b2"))).unwrap();
        assert!(roots.contains(&h("r2")), "the canonical root is not held");
        assert!(!roots.contains(&h("r1")), "a root below the LFB is held");
    }

    struct LosesRoot {
        inner: MemoryRecordStore<BlockRecord>,
        lost: BlockHash,
        unreadable: bool,
    }

    impl RecordStore<BlockRecord> for LosesRoot {
        fn canonical_len(&self) -> usize { self.inner.canonical_len() }

        fn canonical_root(&self) -> StateHash { self.inner.canonical_root() }

        fn canonical_at(&self, index: usize) -> Option<BlockHash> { self.inner.canonical_at(index) }

        fn executed(&self, block: &BlockHash) -> Option<StateHash> {
            self.executed_checked(block).ok().flatten()
        }

        fn executed_checked(&self, block: &BlockHash) -> Result<Option<StateHash>, KvStoreError> {
            if *block != self.lost {
                return Ok(self.inner.executed(block));
            }
            if self.unreadable {
                return Err(KvStoreError::IoError("read failed".into()));
            }
            Ok(None)
        }

        fn record(&self, block: &BlockHash) -> Option<BlockRecord> { self.inner.record(block) }

        fn fix(
            &mut self,
            target: BlockHash,
            citer: BlockHash,
            record: BlockRecord,
        ) -> Result<(), KvStoreError> {
            self.inner.fix(target, citer, record)
        }

        fn position_of(&self, block: &BlockHash) -> Option<usize> { self.inner.position_of(block) }

        fn reset(&mut self) -> Result<(), KvStoreError> { self.inner.reset() }

        fn resident(&self) -> usize { self.inner.resident() }
    }

    #[test]
    fn live_roots_fail_when_a_canonical_root_in_the_suffix_cannot_be_read() {
        for unreadable in [false, true] {
            let mut inner = MemoryRecordStore::new(h("g"), h("r0"), Retention::LastBlocks(2));
            for (target, post) in [("b1", "r1"), ("b2", "r2"), ("b3", "r3")] {
                inner
                    .fix(h(target), h("c"), rec(target, "r", post))
                    .unwrap();
            }
            let store = LosesRoot {
                inner,
                lost: h("b2"),
                unreadable,
            };
            let c = ExecutorCore::with_store(CoreParams::default(), Box::new(store));
            let error = c
                .live_roots(Some(&h("b1")))
                .expect_err("a lost root in the suffix must stop the enumeration");
            assert!(error.contains("canonical position 2"), "{error}");
            let roots = c.live_roots(Some(&h("b3"))).unwrap();
            assert!(roots.contains(&h("r3")));
        }
    }

    #[test]
    fn executes_speculatively_in_canonical_order() {
        let mut c = core();
        c.emit(block("b1", "v1", vec![]));
        c.emit(block("b2", "v2", vec![]));
        assert_eq!(c.next_action(), Action::Execute {
            target: h("b1"),
            pre_root: h("r0")
        });
        c.apply_execute(rec("b1", "r0", "r1"));
        assert_eq!(c.next_action(), Action::Execute {
            target: h("b2"),
            pre_root: h("r1")
        });
    }

    #[test]
    fn a_citation_matching_the_own_run_is_adopted_without_replay() {
        let mut c = core();
        c.emit(block("b1", "v1", vec![]));
        let action = c.next_action();
        assert!(matches!(action, Action::Execute { .. }), "{:?}", action);
        c.apply_execute(rec("b1", "r0", "r1"));
        c.emit(block("b2", "v2", vec![rec("b1", "r0", "r1")]));
        let _ = c.next_action();
        assert_eq!(c.executed(&h("b1")), Some(h("r1")));
        assert_eq!(c.canonical_len(), 2);
    }

    #[test]
    fn a_different_canonical_record_is_replayed_and_discards_speculation() {
        let mut c = core();
        c.emit(block("b1", "v1", vec![]));
        c.apply_execute(rec("b1", "r0", "mine"));
        c.emit(block("b2", "v2", vec![rec("b1", "r0", "theirs")]));
        let action = c.next_action();
        let Action::Replay {
            target,
            citer,
            record,
        } = action
        else {
            panic!("{:?}", action)
        };
        c.apply_replay(&target, &citer, &record, Ok(h("theirs")));
        assert_eq!(c.executed(&h("b1")), Some(h("theirs")));
        assert_eq!(c.speculation_len(), 0);
        assert_eq!(c.next_action(), Action::Execute {
            target: h("b2"),
            pre_root: h("theirs")
        });
    }

    const CLOSE_PHLO: u64 = 1;

    fn closed(target: BlockHash, pre: StateHash, post: StateHash, run_by: usize) -> BlockRecord {
        use models::rust::casper::protocol::casper_message::{
            ConsumeEvent, Event, ProcessedSystemDeploy, ProduceEvent, SystemDeployData,
        };
        let produce = Event::Produce(ProduceEvent {
            channels_hash: h("close"),
            hash: h("produce"),
            guard_charges: Vec::new(),
            persistent: false,
            times_repeated: 0,
            is_deterministic: true,
            output_value: Vec::new(),
            failed: false,
        });
        let consume = Event::Consume(ConsumeEvent {
            channels_hashes: vec![h("close")],
            hash: h("consume"),
            guard_charges: Vec::new(),
            persistent: false,
        });
        let event_list = if run_by.is_multiple_of(2) {
            vec![produce, consume]
        } else {
            vec![consume, produce]
        };
        BlockRecord::new(target, pre.clone(), pre, post, Vec::new(), vec![
            ProcessedSystemDeploy::Succeeded {
                event_list,
                system_deploy: SystemDeployData::CloseBlockSystemDeployData,
            },
        ])
        .expect("a record with no entries")
        .with_close_phlo(CLOSE_PHLO)
    }

    #[test]
    fn a_record_that_differs_only_in_its_close_keeps_the_blocks_run_ahead() {
        let mut c = core();
        let own = closed(h("b1"), h("r0"), h("r1"), 0);
        let cited = closed(h("b1"), h("r0"), h("r1"), 1);
        assert_ne!(own.digest(), cited.digest());
        assert_eq!(own.close_phlo(), cited.close_phlo());
        c.emit(block("b1", "v1", vec![]));
        c.apply_execute(own);
        c.emit(block("b2", "v2", vec![cited]));
        c.apply_execute(rec("b2", "r1", "r2"));
        let Action::Replay {
            target,
            citer,
            record,
        } = c.next_action()
        else {
            panic!("a record that differs from the own run must be replayed")
        };
        c.apply_replay(&target, &citer, &record, Ok(h("r1")));
        assert_eq!(c.executed(&h("b1")), Some(h("r1")));
        assert_eq!(c.speculation_len(), 1);
        assert_eq!(c.next_action(), Action::Idle);
    }

    const ORDERING_HEIGHTS: usize = 3;

    fn settle(c: &mut ExecutorCore<BlockRecord>, run_by: usize) -> usize {
        let mut runs = 0;
        loop {
            match c.next_action() {
                Action::Replay {
                    target,
                    citer,
                    record,
                } => {
                    let root = record.post_root().clone();
                    c.apply_replay(&target, &citer, &record, Ok(root));
                }
                Action::Execute { target, pre_root } => {
                    runs += 1;
                    let post = h(&format!("p-{}", String::from_utf8_lossy(&target)));
                    c.apply_execute(closed(target, pre_root, post, run_by));
                }
                Action::Idle => return runs,
            }
        }
    }

    struct Drive {
        backlog: Vec<usize>,
        runs: Vec<usize>,
        citations: Vec<usize>,
    }

    #[derive(Clone, Copy)]
    enum Quiet {
        None,
        Silent(usize),
        OwnOnly(usize),
        Mixed { silent: usize, own_only: usize },
    }

    fn drive(validators: usize, heights: usize, limits: &Limits) -> Drive {
        drive_with(validators, Quiet::None, heights, limits)
    }

    fn drive_with(validators: usize, quiet: Quiet, heights: usize, limits: &Limits) -> Drive {
        let mut cores: Vec<ExecutorCore<BlockRecord>> = (0..validators)
            .map(|_| {
                ExecutorCore::with_store(
                    CoreParams::default(),
                    Box::new(MemoryRecordStore::new(
                        h("g"),
                        h("r0"),
                        Retention::default(),
                    )),
                )
            })
            .collect();
        let mut created: Vec<Vec<(BlockHash, Bytes, Vec<BlockRecord>)>> = Vec::new();
        let mut drive = Drive {
            backlog: Vec::new(),
            runs: vec![0; validators],
            citations: Vec::new(),
        };
        for height in 0..heights {
            let row: Vec<(BlockHash, Bytes, Vec<BlockRecord>)> = cores
                .iter_mut()
                .enumerate()
                .map(|(v, c)| {
                    let sender = h(&format!("v{v:03}"));
                    let mut to_cite = c.records_to_cite(&sender, limits.max_records);
                    match quiet {
                        Quiet::Silent(n) if v < n => to_cite.clear(),
                        Quiet::OwnOnly(n) if v < n => {
                            to_cite.retain(|r| c.senders.get(r.target()) == Some(&sender))
                        }
                        Quiet::Mixed { silent, .. } if v < silent => to_cite.clear(),
                        Quiet::Mixed { silent, own_only } if v < silent + own_only => {
                            to_cite.retain(|r| c.senders.get(r.target()) == Some(&sender))
                        }
                        _ => {}
                    }
                    let records = pack_records(to_cite, limits);
                    c.mark_cited(&records);
                    (h(&format!("b{height:03}-{v:03}")), sender, records)
                })
                .collect();
            drive
                .citations
                .push(row.iter().map(|(_, _, records)| records.len()).sum());
            created.push(row);
            if height >= ORDERING_HEIGHTS {
                let ordered = std::mem::take(&mut created[height - ORDERING_HEIGHTS]);
                for (v, c) in cores.iter_mut().enumerate() {
                    for (hash, sender, records) in &ordered {
                        c.emit(EmittedBlock {
                            hash: hash.clone(),
                            sender: sender.clone(),
                            block_number: (height - ORDERING_HEIGHTS) as i64 + 1,
                            envelope_ids: vec![],
                            unreadable: vec![],
                            records: records.clone(),
                        });
                    }
                    drive.runs[v] += settle(c, v);
                }
            }
            drive.backlog.push(
                cores
                    .iter()
                    .map(|c| c.emitted_len() - c.canonical_len())
                    .max()
                    .unwrap_or(0),
            );
        }
        drive
    }

    fn records_a_block(block_records: usize) -> Limits {
        crate::rust::v6::resource_policy::ShardResourcePolicy {
            block_records,
            ..Default::default()
        }
        .limits()
    }

    #[test]
    fn the_backlog_does_not_grow_when_a_block_holds_a_record_for_each_validator() {
        for validators in [3, 14, 50] {
            let d = drive(validators, 40, &Limits::default());
            assert_eq!(
                d.backlog[39], d.backlog[19],
                "{validators} validators: {:?}",
                d.backlog
            );
            assert_eq!(d.backlog[39], (ORDERING_HEIGHTS + 1) * validators);
        }
    }

    fn heights_behind(d: &Drive, validators: usize, from: usize) -> usize {
        d.backlog[from..]
            .iter()
            .max()
            .copied()
            .unwrap_or(0)
            .div_ceil(validators)
    }

    #[test]
    fn the_backlog_stays_bounded_when_validators_outnumber_block_records() {
        for (block_records, validators) in [(8, 9), (8, 14), (MIN_BLOCK_RECORDS, 50)] {
            let d = drive(validators, 80, &records_a_block(block_records));
            assert!(
                heights_behind(&d, validators, 40) <= ORDERING_HEIGHTS + 2,
                "{block_records} records, {validators} validators: {:?}",
                d.backlog
            );
        }
    }

    #[test]
    fn an_online_owner_and_one_backup_cite_each_record() {
        let validators = 14;
        let d = drive(validators, 60, &Limits::default());
        let steady: usize = d.citations[30..].iter().sum();
        let records = 30 * validators;
        assert!(
            steady * 10 <= records * 22,
            "{steady} citations for {records} records: {:?}",
            d.citations
        );
    }

    #[test]
    fn the_records_of_validators_that_do_not_cite_are_cited_by_the_others() {
        for quiet in [Quiet::Silent(4), Quiet::OwnOnly(4)] {
            let d = drive_with(14, quiet, 60, &records_a_block(8));
            assert!(
                heights_behind(&d, 14, 30) <= ORDERING_HEIGHTS + 2,
                "{:?}",
                d.backlog
            );
        }
    }

    #[test]
    fn validators_that_cite_only_their_own_records_are_not_backups() {
        let validators = 50;
        let d = drive_with(
            validators,
            Quiet::Mixed {
                silent: 8,
                own_only: 8,
            },
            120,
            &Limits::default(),
        );
        assert!(
            heights_behind(&d, validators, 60) <= ORDERING_HEIGHTS + 2,
            "{:?}",
            d.backlog
        );
    }

    #[test]
    fn a_citation_with_other_envelopes_does_not_stop_the_owner_citing() {
        let mut c = core();
        c.emit(block("b1", "v1", vec![]));
        c.emit(EmittedBlock {
            hash: h("b2"),
            sender: h("owner"),
            block_number: 2,
            envelope_ids: vec![h("sig")],
            unreadable: vec![],
            records: vec![],
        });
        c.apply_execute(rec("b1", "r0", "r1"));
        c.apply_execute(ran("b2", "r1", "r2", &["sig"]));
        let cites_b2 = |c: &ExecutorCore<BlockRecord>| {
            c.records_to_cite(&h("owner"), 10)
                .iter()
                .any(|r| r.target() == &h("b2"))
        };
        assert!(cites_b2(&c));
        c.emit(block("b3", "x", vec![rec("b2", "r1", "r2")]));
        assert!(cites_b2(&c), "the citation of b3 names other envelopes");
        c.emit(block("b4", "y", vec![ran("b2", "r1", "r2", &["sig"])]));
        assert!(!cites_b2(&c), "b4 cites the record of b2");
    }

    #[test]
    fn one_citing_backup_cites_an_overdue_record_and_more_join_while_it_waits() {
        let mut c = core();
        c.emit(block("b1", "owner", vec![]));
        for (name, sender) in [("b2", "x"), ("b3", "y"), ("b4", "z")] {
            c.emit(block(name, sender, vec![rec("elsewhere", "r0", "r1")]));
        }
        c.emit(block("b5", "quiet", vec![]));
        c.apply_execute(rec("b1", "r0", "r1"));
        let citing = |c: &ExecutorCore<BlockRecord>| -> Vec<&str> {
            ["owner", "x", "y", "z", "quiet"]
                .into_iter()
                .filter(|v| !c.records_to_cite(&h(v), 10).is_empty())
                .collect()
        };
        let first = citing(&c);
        assert_eq!(first.len(), 2);
        assert_eq!(first[0], "owner");
        let mut emitted = 0;
        while citing(&c) == first && emitted < 1000 {
            c.emit(block(&name("o", emitted), "owner", vec![]));
            emitted += 1;
        }
        let step = ESCALATION_HEIGHTS * 5;
        assert_eq!(emitted, c.params().fallback_distance + step);
        let escalated = citing(&c);
        assert_eq!(escalated.len(), 3);
        assert!(escalated.contains(&first[1]));
        assert!(!escalated.contains(&"quiet"));
    }

    #[test]
    fn a_record_with_an_ordered_citation_is_not_cited_again() {
        let mut c = core();
        c.emit(block("b1", "owner", vec![]));
        c.emit(block("b2", "x", vec![]));
        c.emit(block("b3", "y", vec![]));
        c.apply_execute(rec("b1", "r0", "r1"));
        assert!(!c.records_to_cite(&h("x"), 10).is_empty());
        c.emit(block("b4", "owner", vec![rec("b1", "r0", "r1")]));
        assert!(c.records_to_cite(&h("x"), 10).is_empty());
        assert!(c.records_to_cite(&h("owner"), 10).is_empty());
        c.emit(block("b5", "z", vec![rec("b1", "other", "r1")]));
        c.dismiss(h("b4"), h("b1"));
        assert!(!c.records_to_cite(&h("owner"), 10).is_empty());
    }

    #[test]
    fn a_block_runs_once_when_records_differ_only_in_their_close() {
        let d = drive(14, 40, &Limits::default());
        assert_eq!(d.runs, vec![14 * (40 - ORDERING_HEIGHTS); 14]);
    }

    #[test]
    fn a_proposer_counts_until_its_last_block_leaves_the_window() {
        let distinct =
            |c: &ExecutorCore<BlockRecord>| c.senders.values().collect::<HashSet<_>>().len();
        let mut c = core();
        c.emit(block("b1", "v1", vec![]));
        c.emit(block("b2", "v1", vec![]));
        c.emit(block("b3", "v2", vec![]));
        assert_eq!(c.proposers.get(&h("v1")), Some(&2));
        assert_eq!(c.proposers.get(&h("v2")), Some(&1));
        c.apply_execute(rec("b1", "r0", "r1"));
        c.emit(block("b4", "v2", vec![rec("b1", "r0", "r1")]));
        assert_eq!(c.next_action(), Action::Execute {
            target: h("b2"),
            pre_root: h("r1")
        });
        assert_eq!(c.canonical_len(), 2);
        assert_eq!(c.proposers.get(&h("v1")), Some(&1));
        assert_eq!(c.proposers.len(), distinct(&c));
        c.apply_execute(rec("b2", "r1", "r2"));
        c.emit(block("b5", "v2", vec![rec("b2", "r1", "r2")]));
        assert_eq!(c.next_action(), Action::Execute {
            target: h("b3"),
            pre_root: h("r2")
        });
        assert_eq!(c.proposers.get(&h("v1")), None);
        assert_eq!(c.proposers.get(&h("v2")), Some(&3));
        assert_eq!(c.proposers.len(), distinct(&c));
        c.reset().unwrap();
        assert!(c.proposers.is_empty());
    }

    #[test]
    fn an_invalid_record_yields_evidence_and_the_next_citation_wins() {
        let mut c = core();
        c.emit(block("b1", "v1", vec![]));
        c.emit(block("b2", "v2", vec![rec("b1", "r0", "bad")]));
        c.emit(block("b3", "v3", vec![rec("b1", "r0", "good")]));
        let Action::Replay {
            target,
            citer,
            record,
        } = c.next_action()
        else {
            panic!()
        };
        c.apply_replay(&target, &citer, &record, Ok(h("other")));
        assert_eq!(c.evidence()[0].offender, h("v2"));
        assert!(matches!(
            &c.evidence()[0].offence,
            Offence::InvalidRecord { reason: InvalidRecordReason::Replay, record }
                if *record == rec("b1", "r0", "bad").encode()
        ));
        assert_eq!(c.take_evidence().len(), 1);
        assert!(c.evidence().is_empty());
        let Action::Replay {
            target,
            citer,
            record,
        } = c.next_action()
        else {
            panic!()
        };
        assert_eq!(citer, h("b3"));
        c.apply_replay(&target, &citer, &record, Ok(h("good")));
        assert_eq!(c.executed(&h("b1")), Some(h("good")));
    }

    #[test]
    fn stale_records_are_skipped_without_evidence() {
        let mut c = core();
        c.emit(block("b1", "v1", vec![]));
        c.emit(block("b2", "v2", vec![rec("b1", "elsewhere", "x")]));
        assert!(matches!(c.next_action(), Action::Execute { .. }));
        assert!(c.evidence().is_empty());
    }

    #[test]
    fn a_citation_must_come_after_its_target() {
        let mut c = core();
        c.emit(block("b1", "v1", vec![rec("b2", "r0", "x")]));
        c.emit(block("b2", "v2", vec![]));
        assert!(matches!(c.next_action(), Action::Execute { .. }));
    }

    #[test]
    fn mismatched_envelopes_yield_evidence() {
        let mut c = core();
        c.emit(EmittedBlock {
            hash: h("b1"),
            sender: h("v1"),
            block_number: 1,
            envelope_ids: vec![h("sig")],
            unreadable: vec![],
            records: vec![],
        });
        c.emit(block("b2", "v2", vec![rec("b1", "r0", "r1")]));
        let _ = c.next_action();
        assert!(matches!(c.evidence()[0].offence, Offence::InvalidRecord {
            reason: InvalidRecordReason::Envelopes,
            ..
        }));
        assert_eq!(c.evidence()[0].offender, h("v2"));
    }

    #[test]
    fn nodes_cite_their_own_blocks_and_overdue_blocks() {
        let mut c = core();
        c.emit(block("b1", "me", vec![]));
        c.emit(block("b2", "other", vec![]));
        c.apply_execute(rec("b1", "r0", "r1"));
        c.apply_execute(rec("b2", "r1", "r2"));
        let cited: Vec<_> = c
            .records_to_cite(&h("me"), 10)
            .into_iter()
            .map(|r| r.target().clone())
            .collect();
        assert_eq!(cited, vec![h("b1")]);
        c.emit(block("b3", "other", vec![]));
        c.emit(block("b4", "other", vec![]));
        let cited: Vec<_> = c
            .records_to_cite(&h("me"), 10)
            .into_iter()
            .map(|r| r.target().clone())
            .collect();
        assert_eq!(cited, vec![h("b1"), h("b2")]);
        let to_cite = c.records_to_cite(&h("me"), 10);
        c.mark_cited(&to_cite);
        assert!(c.records_to_cite(&h("me"), 10).is_empty());
    }

    #[test]
    fn attestations_are_checked_when_the_root_is_fixed() {
        let mut c = core();
        c.emit(block("b1", "v1", vec![]));
        c.observe_attestation(
            &h("x"),
            &h("vx"),
            &Attestation {
                block_hash: h("b1"),
                root: h("wrong"),
            },
            true,
        );
        c.observe_attestation(
            &h("y"),
            &h("vy"),
            &Attestation {
                block_hash: h("b1"),
                root: h("r1"),
            },
            true,
        );
        assert_eq!(c.next_inclusion_check(), None);
        c.emit(block("b2", "v2", vec![rec("b1", "r0", "r1")]));
        let Action::Replay {
            target,
            citer,
            record,
        } = c.next_action()
        else {
            panic!()
        };
        c.apply_replay(&target, &citer, &record, Ok(h("r1")));
        assert_eq!(c.evidence().len(), 1);
        assert_eq!(c.evidence()[0].citer, h("x"));
        assert_eq!(c.evidence()[0].offender, h("vx"));
        assert_eq!(c.evidence()[0].offence, Offence::Misattestation {
            attested: h("wrong"),
            executed: h("r1"),
            canonical_record: Some(rec("b1", "r0", "r1").encode()),
        });
        assert_eq!(
            c.next_inclusion_check(),
            Some(InclusionCheck {
                block: h("y"),
                sender: h("vy"),
                attested: h("b1"),
                root: h("r1"),
                deferrals: 0,
            })
        );
        assert_eq!(c.next_inclusion_check(), None);
    }

    fn fixed_b1() -> ExecutorCore<BlockRecord> {
        let mut c = ExecutorCore::with_store(CoreParams::default(), store_with_b1_fixed());
        c.emit(block("b1", "v1", vec![]));
        c
    }

    fn attests_b1(root: &str) -> Attestation {
        Attestation {
            block_hash: h("b1"),
            root: h(root),
        }
    }

    #[test]
    fn a_block_attesting_a_fixed_root_is_due_for_its_inclusion_check_at_once() {
        let mut c = fixed_b1();
        c.observe_attestation(&h("y"), &h("vy"), &attests_b1("r1"), true);
        assert_eq!(
            c.next_inclusion_check(),
            Some(InclusionCheck {
                block: h("y"),
                sender: h("vy"),
                attested: h("b1"),
                root: h("r1"),
                deferrals: 0,
            })
        );
        assert!(c.evidence().is_empty());
    }

    #[test]
    fn a_deferred_inclusion_check_is_due_again_at_each_retry_until_the_bound() {
        let mut c = fixed_b1();
        c.observe_attestation(&h("y"), &h("vy"), &attests_b1("r1"), true);
        let mut check = c.next_inclusion_check().expect("the check is due");
        for deferrals in 1..=MAX_INCLUSION_CHECK_DEFERRALS {
            c.defer_inclusion_check(check);
            assert_eq!(
                c.next_inclusion_check(),
                None,
                "a deferred check waits for the retry"
            );
            assert!(c.retry_deferred_inclusion_checks().is_empty());
            check = c
                .next_inclusion_check()
                .expect("the retry makes the check due again");
            assert_eq!(check.block, h("y"));
            assert_eq!(check.deferrals, deferrals);
        }
        c.defer_inclusion_check(check);
        let dropped = c.retry_deferred_inclusion_checks();
        assert_eq!(dropped.len(), 1);
        assert_eq!(dropped[0].block, h("y"));
        assert_eq!(c.next_inclusion_check(), None);
    }

    #[test]
    fn a_block_without_envelopes_or_with_a_wrong_root_gets_no_inclusion_check() {
        let mut c = fixed_b1();
        c.observe_attestation(&h("y"), &h("vy"), &attests_b1("r1"), false);
        c.observe_attestation(&h("z"), &h("vz"), &attests_b1("wrong"), true);
        assert_eq!(c.next_inclusion_check(), None);
        assert_eq!(c.evidence().len(), 1);
        assert!(matches!(
            c.evidence()[0].offence,
            Offence::Misattestation { .. }
        ));
    }

    #[test]
    fn each_block_is_checked_once_and_a_reset_forgets_the_checks() {
        let mut c = fixed_b1();
        c.observe_attestation(&h("y"), &h("vy"), &attests_b1("r1"), true);
        c.observe_attestation(&h("y"), &h("vy"), &attests_b1("r1"), true);
        assert!(c.next_inclusion_check().is_some());
        assert_eq!(c.next_inclusion_check(), None);
        c.observe_attestation(&h("w"), &h("vw"), &attests_b1("r1"), true);
        c.reset().unwrap();
        assert_eq!(c.next_inclusion_check(), None);
    }

    #[test]
    fn two_runners_with_different_races_converge_on_one_root() {
        let mut a = core();
        let mut b = core();
        for c in [&mut a, &mut b] {
            c.emit(block("b1", "va", vec![]));
        }
        a.apply_execute(rec("b1", "r0", "ra"));
        b.apply_execute(rec("b1", "r0", "rb"));
        let citing = || block("c1", "va", vec![rec("b1", "r0", "ra")]);
        a.emit(citing());
        b.emit(citing());
        let _ = a.next_action();
        let Action::Replay {
            target,
            citer,
            record,
        } = b.next_action()
        else {
            panic!()
        };
        b.apply_replay(&target, &citer, &record, Ok(h("ra")));
        assert_eq!(a.executed(&h("b1")), b.executed(&h("b1")));
    }

    #[test]
    fn an_own_run_with_the_same_root_but_another_record_is_not_adopted() {
        let mut c = core();
        c.emit(block("b1", "v1", vec![]));
        let own = BlockRecord::with_mid(h("b1"), h("r0"), h("own"), h("r1"));
        c.apply_execute(own.clone());
        let cited = BlockRecord::with_mid(h("b1"), h("r0"), h("cited"), h("r1"));
        c.emit(block("b2", "v2", vec![cited.clone()]));
        let Action::Replay {
            target,
            citer,
            record,
        } = c.next_action()
        else {
            panic!("a record that differs from the own run must be replayed")
        };
        assert_eq!(record, cited);
        c.apply_replay(&target, &citer, &record, Ok(h("r1")));
        assert_eq!(c.executed(&h("b1")), Some(h("r1")));
        assert_eq!(c.speculation_len(), 0);
        assert!(c.records_to_cite(&h("v1"), 10).is_empty());
    }

    #[test]
    fn a_fixed_void_record_is_evidence_and_counts_against_its_proposer() {
        let mut core = core();
        core.emit(block("b1", "V1", vec![]));
        let void = BlockRecord::voided(h("b1"), h("r0"), &[], VoidReason::UnreadableTerms);
        core.emit(block("b2", "V2", vec![void.clone()]));
        assert!(matches!(core.next_action(), Action::Replay { .. }));
        core.apply_replay(&h("b1"), &h("b2"), &void, Ok(h("r0")));
        assert_eq!(core.canonical_len(), 2);
        assert_eq!(core.void_count(&h("V1"), VoidReason::UnreadableTerms), 1);
        assert_eq!(core.take_voided(), vec![(
            h("b1"),
            VoidReason::UnreadableTerms
        )]);
        let evidence = core.take_evidence();
        assert_eq!(evidence.len(), 1);
        assert_eq!(evidence[0].offender, h("V1"));
        assert_eq!(evidence[0].offence, Offence::VoidBlock {
            reason: VoidReason::UnreadableTerms
        });
        assert!(evidence[0].offence.slashable());
    }

    fn carrying(
        name: &str,
        number: i64,
        ids: &[&str],
        records: Vec<BlockRecord>,
    ) -> EmittedBlock<BlockRecord> {
        EmittedBlock {
            hash: h(name),
            sender: h("v1"),
            block_number: number,
            envelope_ids: ids.iter().map(|id| h(id)).collect(),
            unreadable: vec![],
            records,
        }
    }

    fn ran(target: &str, pre: &str, post: &str, ids: &[&str]) -> BlockRecord {
        use crate::rust::v6::block_record::EnvelopeOutcome;
        let outcomes: Vec<_> = ids
            .iter()
            .map(|id| (*id, EnvelopeOutcome::Completed))
            .collect();
        ran_with(target, pre, post, &outcomes)
    }

    fn ran_with(
        target: &str,
        pre: &str,
        post: &str,
        outcomes: &[(&str, crate::rust::v6::block_record::EnvelopeOutcome)],
    ) -> BlockRecord {
        use crate::rust::v6::block_record::{ExecutedEnvelope, RecordEntry};
        let entries = outcomes
            .iter()
            .map(|(id, outcome)| RecordEntry {
                executed: ExecutedEnvelope {
                    envelope_id: h(id),
                    outcome: *outcome,
                    comm_phlo: 0,
                    compute_phlo: 0,
                    user_log: vec![],
                    footprint: Default::default(),
                    surfaces: vec![],
                    work: vec![],
                },
            })
            .collect();
        BlockRecord::new(h(target), h(pre), h(pre), h(post), entries, vec![]).unwrap()
    }

    #[test]
    fn an_envelope_run_in_an_earlier_record_is_prior_inside_the_lifespan_only() {
        let mut c = core();
        c.emit(carrying("b1", 10, &["d1", "d2"], vec![]));
        c.emit(carrying("b2", 20, &["d1"], vec![ran("b1", "r0", "r1", &[
            "d1", "d2",
        ])]));
        c.emit(carrying("b3", 70, &["d2"], vec![]));
        assert!(
            c.prior(&h("b2")).is_empty(),
            "b1 is not canonical or speculative yet"
        );
        assert!(matches!(c.next_action(), Action::Replay { .. }));
        c.apply_replay(
            &h("b1"),
            &h("b2"),
            &ran("b1", "r0", "r1", &["d1", "d2"]),
            Ok(h("r1")),
        );
        assert_eq!(
            c.prior(&h("b2")).get(&h("d1")),
            Some(&PriorStatus::Included)
        );
        assert!(c.prior(&h("b3")).is_empty(), "b1 is outside b3's lifespan");
    }

    #[test]
    fn a_speculative_record_ahead_of_the_target_counts_as_prior() {
        let mut c = core();
        c.emit(carrying("b1", 10, &["d1"], vec![]));
        c.emit(carrying("b2", 11, &["d1"], vec![]));
        assert!(matches!(c.next_action(), Action::Execute { .. }));
        c.apply_execute(ran("b1", "r0", "r1", &["d1"]));
        assert_eq!(
            c.prior(&h("b2")).get(&h("d1")),
            Some(&PriorStatus::Included)
        );
        assert!(c.prior(&h("b1")).is_empty());
    }

    #[test]
    fn a_record_that_changes_an_envelope_status_discards_the_blocks_run_ahead() {
        use crate::rust::v6::block_record::EnvelopeOutcome;
        let mut c = core();
        c.emit(carrying("b1", 10, &["d1"], vec![]));
        c.apply_execute(ran("b1", "r0", "r1", &["d1"]));
        let canonical = ran_with("b1", "r0", "r1", &[("d1", EnvelopeOutcome::NotRun)]);
        c.emit(carrying("b2", 11, &["d1"], vec![canonical.clone()]));
        c.apply_execute(ran_with("b2", "r1", "r2", &[(
            "d1",
            EnvelopeOutcome::NotRun,
        )]));
        assert_eq!(c.speculation_len(), 2);
        assert!(matches!(c.next_action(), Action::Replay { .. }));
        c.apply_replay(&h("b1"), &h("b2"), &canonical, Ok(h("r1")));
        assert_eq!(c.speculation_len(), 0);
        assert_eq!(c.next_action(), Action::Execute {
            target: h("b2"),
            pre_root: h("r1")
        });
    }

    #[test]
    fn a_failed_close_discards_every_envelope_and_unreadable_terms_only_their_own() {
        let mut c = core();
        let mut b1 = carrying("b1", 10, &["d1", "d2"], vec![]);
        b1.unreadable = vec![h("d2")];
        c.emit(b1);
        let void = BlockRecord::voided(
            h("b1"),
            h("r0"),
            &[h("d1"), h("d2")],
            VoidReason::UnreadableTerms,
        );
        c.emit(carrying("b2", 11, &["d1", "d2"], vec![void.clone()]));
        assert!(matches!(c.next_action(), Action::Replay { .. }));
        c.apply_replay(&h("b1"), &h("b2"), &void, Ok(h("r0")));
        let prior = c.prior(&h("b2"));
        assert_eq!(prior.get(&h("d1")), None);
        assert_eq!(prior.get(&h("d2")), Some(&PriorStatus::Discarded));
    }

    fn attests(target: &str, root: &str) -> Attestation {
        Attestation {
            block_hash: h(target),
            root: h(root),
        }
    }

    fn fixed_three() -> ExecutorCore<BlockRecord> {
        let mut c = core();
        c.emit(block("b1", "v1", vec![]));
        c.emit(block("b2", "v2", vec![rec("b1", "r0", "r1")]));
        c.emit(block("b3", "v3", vec![rec("b2", "r1", "r2")]));
        c.emit(block("b4", "v1", vec![rec("b3", "r2", "r3")]));
        for (target, citer, pre, post) in [
            ("b1", "b2", "r0", "r1"),
            ("b2", "b3", "r1", "r2"),
            ("b3", "b4", "r2", "r3"),
        ] {
            assert!(matches!(c.next_action(), Action::Replay { .. }));
            c.apply_replay(&h(target), &h(citer), &rec(target, pre, post), Ok(h(post)));
        }
        assert_eq!(c.canonical_len(), 4);
        c
    }

    #[test]
    fn p_star_is_the_highest_position_more_than_two_thirds_of_the_stake_attests() {
        let bonds = vec![(h("v1"), 10), (h("v2"), 10), (h("v3"), 10)];
        let mut c = fixed_three();
        assert_eq!(c.attested_position(&bonds), None);
        c.count(&h("v1"), 5, &attests("b3", "r3"));
        c.count(&h("v2"), 5, &attests("b2", "r2"));
        assert_eq!(
            c.attested_position(&bonds),
            None,
            "20 of 30 is not more than two thirds"
        );
        c.count(&h("v3"), 5, &attests("b1", "r1"));
        assert_eq!(c.attested_position(&bonds), Some(1));
        c.count(&h("v3"), 7, &attests("b3", "r3"));
        assert_eq!(c.attested_position(&bonds), Some(2));
        c.count(&h("v3"), 6, &attests("b1", "r1"));
        assert_eq!(
            c.attested_position(&bonds),
            Some(2),
            "an older block of v3 does not replace its newer attestation"
        );
        c.count(&h("v2"), 8, &attests("b3", "wrong"));
        assert_eq!(
            c.attested_position(&bonds),
            None,
            "a misattesting validator supports nothing"
        );
        assert_eq!(
            c.attested_position(&[(h("v1"), 10), (h("v3"), 10)]),
            Some(3)
        );
    }

    #[test]
    fn p_star_preserves_u256_stake_and_the_strict_threshold() {
        let weight =
            shared::rust::token_amount::TokenAmount::new(num_bigint::BigInt::from(1) << 255usize)
                .unwrap();
        let bonds = vec![
            (h("v1"), weight.clone()),
            (h("v2"), weight.clone()),
            (h("v3"), weight),
        ];
        let mut c = fixed_three();
        c.count(&h("v1"), 5, &attests("b3", "r3"));
        c.count(&h("v2"), 5, &attests("b2", "r2"));
        assert_eq!(c.attested_position(&bonds), None);
        c.count(&h("v3"), 5, &attests("b1", "r1"));
        assert_eq!(c.attested_position(&bonds), Some(1));
    }

    #[test]
    fn a_rebuilt_tally_gives_the_same_p_star() {
        let bonds = vec![(h("v1"), 10), (h("v2"), 10), (h("v3"), 10)];
        let blocks = [
            ("v1", 5, "b3", "r3"),
            ("v2", 5, "b3", "r3"),
            ("v3", 4, "b2", "r2"),
            ("v3", 3, "b1", "r1"),
        ];
        let mut first = fixed_three();
        for (sender, seq, target, root) in blocks {
            first.count(&h(sender), seq, &attests(target, root));
        }
        let mut rebuilt = fixed_three();
        for (sender, seq, target, root) in blocks.iter().rev() {
            rebuilt.count(&h(sender), *seq, &attests(target, root));
        }
        assert_eq!(first.attested_position(&bonds), Some(2));
        assert_eq!(
            rebuilt.attested_position(&bonds),
            first.attested_position(&bonds)
        );
    }

    #[test]
    fn the_execution_fact_reports_each_outcome_at_or_below_the_basis() {
        use crate::rust::v6::block_record::EnvelopeOutcome;
        let first = [
            ("d1", EnvelopeOutcome::Completed),
            ("d2", EnvelopeOutcome::UserFailure),
            ("d3", EnvelopeOutcome::Conflicted),
            ("d4", EnvelopeOutcome::Overdrawn),
            ("d5", EnvelopeOutcome::NotRun),
        ];
        let second = [("d6", EnvelopeOutcome::Completed)];
        let mut c = core();
        c.emit(carrying("b1", 10, &["d1", "d2", "d3", "d4", "d5"], vec![]));
        c.emit(carrying("b2", 11, &["d6"], vec![ran_with(
            "b1", "r0", "r1", &first,
        )]));
        c.emit(carrying("b3", 12, &[], vec![ran_with(
            "b2", "r1", "r2", &second,
        )]));
        for (target, citer, pre, post, outcomes) in [
            ("b1", "b2", "r0", "r1", &first[..]),
            ("b2", "b3", "r1", "r2", &second[..]),
        ] {
            assert!(matches!(c.next_action(), Action::Replay { .. }));
            c.apply_replay(
                &h(target),
                &h(citer),
                &ran_with(target, pre, post, outcomes),
                Ok(h(post)),
            );
        }
        assert_eq!(c.execution_fact(b"d1", &h("b1")), ExecutionFact::Completed);
        for incomplete in [b"d2", b"d3", b"d4"] {
            assert_eq!(
                c.execution_fact(incomplete, &h("b1")),
                ExecutionFact::RanIncomplete
            );
        }
        assert_eq!(c.execution_fact(b"d5", &h("b1")), ExecutionFact::NotRun);
        assert_eq!(c.execution_fact(b"d6", &h("b1")), ExecutionFact::Unsettled);
        assert_eq!(c.execution_fact(b"d6", &h("b2")), ExecutionFact::Completed);
        assert_eq!(
            c.execution_fact(b"d1", &h("nowhere")),
            ExecutionFact::Unsettled
        );
    }

    struct UnreadableOutcomes(MemoryRecordStore<BlockRecord>);

    impl RecordStore<BlockRecord> for UnreadableOutcomes {
        fn canonical_len(&self) -> usize { self.0.canonical_len() }

        fn canonical_root(&self) -> StateHash { self.0.canonical_root() }

        fn canonical_at(&self, index: usize) -> Option<BlockHash> { self.0.canonical_at(index) }

        fn executed(&self, block: &BlockHash) -> Option<StateHash> { self.0.executed(block) }

        fn record(&self, block: &BlockHash) -> Option<BlockRecord> { self.0.record(block) }

        fn fix(
            &mut self,
            target: BlockHash,
            citer: BlockHash,
            record: BlockRecord,
        ) -> Result<(), shared::rust::store::key_value_store::KvStoreError> {
            self.0.fix(target, citer, record)
        }

        fn prior(
            &self,
            _envelope: &[u8],
        ) -> Result<Option<PriorEntry>, shared::rust::store::key_value_store::KvStoreError>
        {
            Err(shared::rust::store::key_value_store::KvStoreError::IoError(
                "injected read failure".to_string(),
            ))
        }

        fn position_of(&self, block: &BlockHash) -> Option<usize> { self.0.position_of(block) }

        fn reset(&mut self) -> Result<(), shared::rust::store::key_value_store::KvStoreError> {
            self.0.reset()
        }

        fn resident(&self) -> usize { self.0.resident() }
    }

    #[test]
    fn an_unreadable_outcome_leaves_the_execution_fact_unsettled() {
        let c = ExecutorCore::with_store(
            CoreParams {
                max_speculation: 4,
                fallback_distance: 2,
                retained_records: 2,
                deploy_lifespan: 50,
                max_unattested: DEFAULT_MAX_UNATTESTED,
            },
            Box::new(UnreadableOutcomes(MemoryRecordStore::new(
                h("g"),
                h("r0"),
                Retention::LastBlocks(2),
            ))),
        );
        assert_eq!(c.execution_fact(b"d1", &h("g")), ExecutionFact::Unsettled);
        assert_eq!(core().execution_fact(b"d1", &h("g")), ExecutionFact::NotRun);
    }

    #[test]
    fn an_inclusion_counts_only_records_at_or_below_the_attested_position() {
        let mut c = core();
        c.emit(carrying("b1", 10, &["d1"], vec![]));
        c.emit(carrying("b2", 11, &["d2"], vec![ran("b1", "r0", "r1", &[
            "d1",
        ])]));
        c.emit(carrying("b3", 12, &[], vec![ran("b2", "r1", "r2", &[
            "d2",
        ])]));
        for (target, citer, pre, post, ids) in [
            ("b1", "b2", "r0", "r1", ["d1"]),
            ("b2", "b3", "r1", "r2", ["d2"]),
        ] {
            assert!(matches!(c.next_action(), Action::Replay { .. }));
            c.apply_replay(
                &h(target),
                &h(citer),
                &ran(target, pre, post, &ids),
                Ok(h(post)),
            );
        }
        assert_eq!(c.prior_at(b"d1", &h("b1")), Some(PriorStatus::Included));
        assert_eq!(
            c.prior_at(b"d2", &h("b1")),
            None,
            "b2 is above the attested position"
        );
        assert_eq!(c.prior_at(b"d2", &h("b2")), Some(PriorStatus::Included));
        assert_eq!(c.prior_at(b"d1", &h("nowhere")), None);
    }

    #[test]
    fn a_carrier_earlier_in_the_order_is_prior_whatever_its_block_number() {
        for later_number in [10, 9] {
            let mut c = core();
            c.emit(carrying("b1", 10, &["d1"], vec![]));
            c.emit(carrying("b2", later_number, &["d1"], vec![ran(
                "b1",
                "r0",
                "r1",
                &["d1"],
            )]));
            assert!(matches!(c.next_action(), Action::Replay { .. }));
            c.apply_replay(
                &h("b1"),
                &h("b2"),
                &ran("b1", "r0", "r1", &["d1"]),
                Ok(h("r1")),
            );
            assert_eq!(
                c.prior(&h("b2")).get(&h("d1")),
                Some(&PriorStatus::Included),
                "block number {later_number}"
            );
        }
        let mut c = core();
        c.emit(carrying("b1", 10, &["d1"], vec![]));
        c.emit(carrying("b2", 10, &["d1"], vec![]));
        assert!(matches!(c.next_action(), Action::Execute { .. }));
        c.apply_execute(ran("b1", "r0", "r1", &["d1"]));
        assert_eq!(
            c.prior(&h("b2")).get(&h("d1")),
            Some(&PriorStatus::Included),
            "speculative path"
        );
    }

    #[test]
    fn the_first_status_of_an_envelope_is_kept() {
        let mut c = core();
        let mut b2 = carrying("b2", 11, &["d1"], vec![ran("b1", "r0", "r1", &["d1"])]);
        b2.unreadable = vec![];
        c.emit(carrying("b1", 10, &["d1"], vec![]));
        c.emit(b2);
        let void = BlockRecord::voided(h("b2"), h("r1"), &[h("d1")], VoidReason::SlashRecords)
            .with_failed_close();
        c.emit(carrying("b3", 12, &["d1"], vec![void.clone()]));
        assert!(matches!(c.next_action(), Action::Replay { .. }));
        c.apply_replay(
            &h("b1"),
            &h("b2"),
            &ran("b1", "r0", "r1", &["d1"]),
            Ok(h("r1")),
        );
        assert!(matches!(c.next_action(), Action::Replay { .. }));
        c.apply_replay(&h("b2"), &h("b3"), &void, Ok(h("r1")));
        assert_eq!(c.prior_at(b"d1", &h("b2")), Some(PriorStatus::Included));
    }
}
