use std::collections::BTreeSet;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use models::rhoapi::Par;
use rspace_plus_plus::rspace::operation_context::{self, OperationOrder};
use rspace_plus_plus::rspace::rspace_interface::{
    RSpaceOperationCompletion, RSpaceOperationSource,
};
use rspace_plus_plus::rspace::trace::event::COMM;
use serde::Serialize;

use super::index::NativeIndex;
use super::operation_sources::{channel_bytes, NativeCommSource, NativeOperationSource};
use super::path_trie::{NativePathTrie, PathId};
use super::recording::{recording_error, RecordedOccurrence};
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a).
use super::{comm_source_bound, comm_source_use, evidence, RefusedEvent};
use super::{InterpreterError, NativeRuntimeConfig, RuntimeBudget};
// Added by G3 (DR-135, S4): an operation keeps the owner budgets S_r at its
// start.
// Changed by G3 (DR-135, S5): the owner checks of an operation resolve
// residue seals.
// use crate::rust::interpreter::accounting::authority::ResourceMultiset;
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the owner budgets are a token
// multiset (D1).
// use crate::rust::interpreter::accounting::authority::{ResidueContext, ResourceMultiset};
use crate::rust::interpreter::accounting::authority::{ResidueContext, TokenMultiset};
use crate::rust::interpreter::accounting::native_phlo_rules::NativeAttemptStage;
// Added by G3 (DR-135, S5): the owner checks of an operation.
use crate::rust::interpreter::accounting::owner_funding::OwnerOperationHandle;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeOperationOccurrence {
    pub session: [u8; 32],
    // Changed by C7b (DR-86): a journal row names the node of its path in the
    // recording's path trie instead of holding a copy of the path.
    // pub path: Arc<[(u64, u64)]>,
    pub path: PathId,
}

/// The occurrence of an operation that the producer is recording: the
/// session and a copy of the causal path (C7b, DR-86).
struct PendingOccurrence {
    session: [u8; 32],
    path: Arc<[(u64, u64)]>,
}

/// The path trie of captured evidence and the node of each recorded path, in
/// the wire order of the evidence (C7b, DR-86).
pub(super) struct CapturedPaths {
    pub(super) trie: NativePathTrie,
    pub(super) attempts: Vec<PathId>,
    pub(super) retries: Vec<PathId>,
    pub(super) rows: Vec<PathId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeObservationLink {
    Attempt(usize),
    Retry(usize),
    /// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S4): the introduction of the
    /// run row of a deferred operation names its deferral row, whose granted introduction holds
    /// the charge (introduction tag 3). It is allowed only as an introduction.
    Precharged(usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeCommRecord {
    pub source: Arc<NativeCommSource>,
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format
    // F7): a COMM whose attempt a refused event truncated has its source only (COMM tag 2). It was:
    // pub observation: NativeObservationLink,
    pub observation: Option<NativeObservationLink>,
}

/// Added by G3 (DR-135, S4): a COMM that the operation formed and an owner
/// of the tuple could not pay (R7). `position` is the number of attempts
/// when the refusal took place, so replay checks the shortfall against the
/// owner budgets at that position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeRefusal {
    pub source: Arc<NativeCommSource>,
    pub position: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeOperationRecord {
    pub occurrence: NativeOperationOccurrence,
    pub source: NativeOperationSource,
    pub consume_peeks: Option<Arc<[i32]>>,
    pub footprint: Arc<[Arc<[u8]>]>,
    pub predecessors: Arc<[usize]>,
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format
    // F7): a row whose introduction a refused event truncated has none (introduction tag 2). It
    // was:
    // pub introduction: NativeObservationLink,
    pub introduction: Option<NativeObservationLink>,
    pub comm: Option<NativeCommRecord>,
    /// Added by G3 (DR-135, S4): the refused COMMs of the operation, in
    /// their order (R7).
    pub refusals: Arc<[NativeRefusal]>,
    pub completion: RSpaceOperationCompletion,
    pub budget_start: usize,
    pub budget_end: usize,
}

#[derive(Clone)]
struct OperationKey(OperationOrder);

impl PartialEq for OperationKey {
    fn eq(&self, other: &Self) -> bool {
        self.0.session == other.0.session
            && self.0.path.len() == other.0.path.len()
            && self.0.path.segments_rev().eq(other.0.path.segments_rev())
    }
}

impl Eq for OperationKey {}

impl PartialOrd for OperationKey {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> { Some(self.cmp(other)) }
}

impl Ord for OperationKey {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0
            .session
            .cmp(&other.0.session)
            .then_with(|| self.0.path.len().cmp(&other.0.path.len()))
            .then_with(|| self.0.path.segments_rev().cmp(other.0.path.segments_rev()))
    }
}

#[derive(Clone, Copy)]
struct PublishedObservation {
    link: NativeObservationLink,
    granted: bool,
}

struct PendingOperation {
    occurrence: PendingOccurrence,
    source: NativeOperationSource,
    consume_peeks: Option<Arc<[i32]>>,
    footprint: Arc<[Arc<[u8]>]>,
    predecessors: Arc<[usize]>,
    introduction: Option<PublishedObservation>,
    comm_source: Option<Arc<NativeCommSource>>,
    comm: Option<PublishedObservation>,
    completion: Option<RSpaceOperationCompletion>,
    budget_start: usize,
    budget_end: usize,
    /// Added by G3 (DR-135, S4): the owner budgets S_r at the start of the
    /// operation, captured with `budget_start` (§6.1). The owner checks of
    /// the operation read them in the item tests (S5).
    ///
    /// Changed by the dev merge of 2026-11-18 (DR-138 item 22): a token multiset of U256
    /// budgets (D1). It was a `ResourceMultiset`.
    owner_snapshot: Option<Arc<TokenMultiset<[u8; 32]>>>,
    /// Added by G3 (DR-135, S4): the refused COMMs (R7).
    refusals: Vec<NativeRefusal>,
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the binds k that
    /// bound the COMM sources of the row (N2).
    binds: usize,
    /// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S3): the row is the deferral
    /// row of an operation that a firing deferred.
    deferral: bool,
    /// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S4): a run row names this
    /// deferral row.
    ran: bool,
}

#[derive(Default)]
pub(super) struct NativeOperationRecorder {
    rows: Vec<PendingOperation>,
    index: NativeIndex<OperationKey, usize>,
    last_channel: NativeIndex<Arc<[u8]>, usize>,
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S3): the domain of the start of a
/// deferral row.
pub(crate) const DEFERRED_START_DOMAIN: &[u8] = b"f1r3node:deferred-start:v1";

/// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S3): the name of the start of a
/// deferral row, Blake2b256(`DEFERRED_START_DOMAIN` ‖ source digest).
pub(crate) fn deferred_start_digest(source: &[u8; 32]) -> [u8; 32] {
    let digest = crypto::rust::hash::blake2b256::Blake2b256::hash_parts([
        DEFERRED_START_DOMAIN,
        source.as_slice(),
    ]);
    let mut name = [0_u8; 32];
    name.copy_from_slice(&digest[..32]);
    name
}

pub(super) fn sort<T>(
    values: &mut [T],
    compare: impl Fn(&T, &T) -> Result<std::cmp::Ordering, InterpreterError>,
) -> Result<(), InterpreterError> {
    shared::rust::fallible_sort::sort(values, compare)
}

pub(super) fn locked_footprint<C: Serialize>(
    channels: &[C],
    joins: &[Vec<C>],
) -> Result<Vec<Arc<[u8]>>, InterpreterError> {
    let count = joins
        .iter()
        .try_fold(channels.len(), |n, group| n.checked_add(group.len()))
        .ok_or_else(|| recording_error("native operation footprint size overflows"))?;
    let mut footprint = Vec::with_capacity(count);
    for channel in channels.iter().chain(joins.iter().flatten()) {
        footprint.push(channel_bytes(channel)?);
    }
    sort(&mut footprint, |a, b| Ok(a.cmp(b)))?;
    footprint.dedup();
    Ok(footprint)
}

impl NativeRuntimeConfig {
    fn operation_key(&self) -> Result<OperationKey, InterpreterError> {
        let order = operation_context::current()
            .ok_or_else(|| recording_error("native operation has no context"))?;
        if order.session != self.session || order.path.len() > self.limits.path_segments {
            return Err(recording_error("native operation context is invalid"));
        }
        Ok(OperationKey(order))
    }

    // Changed by DR-132: the start returns the name of the recorded row.
    // ) -> Result<(), InterpreterError> {
    fn start_operation(
        &mut self,
        source: RSpaceOperationSource<'_>,
        channels: &[Par],
        joins: &[Vec<Par>],
    ) -> Result<OperationOrder, InterpreterError> {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the row limit
        // is a component of the start test below, so a start over it is a recorded refusal. It
        // was:
        // if self.recording.invalid.load(Ordering::Acquire)
        //     || self.operations.rows.len() >= self.limits.attempts
        // {
        if self.recording.invalid.load(Ordering::Acquire) {
            return Err(recording_error(
                "native operation recording is invalid or full",
            ));
        }
        // Changed by DR-132 (D1-A): the recorder names each row by its journal
        // index. Racing evaluation sets no outer name. The row index is the
        // start order of play, which the record keeps, and replay finds each
        // row by its source.
        // let key = self.operation_key()?;
        let row_index = u64::try_from(self.operations.rows.len())
            .map_err(|_| recording_error("native operation index overflows"))?;
        let key = OperationKey(OperationOrder {
            session: self.session,
            path: vec![(row_index, 0)].into(),
        });
        let name = key.0.clone();
        if self.operations.index.get(&key).is_some() {
            return Err(recording_error("native operation occurrence is duplicated"));
        }
        let source = NativeOperationSource::capture(source)?;
        let footprint = locked_footprint(channels, joins)?;
        let mut predecessors = Vec::with_capacity(footprint.len());
        for channel in &footprint {
            if let Some(index) = self.operations.last_channel.get(channel) {
                if self.operations.rows[*index].completion.is_none() {
                    return Err(recording_error(
                        "native conflicting operations overlap outside channel guards",
                    ));
                }
                predecessors.push(*index);
            }
        }
        sort(&mut predecessors, |a, b| Ok(a.cmp(b)))?;
        predecessors.dedup();
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the start test,
        // after the capture and the footprint and before the row is pushed. The binds k of the
        // row bound its COMM sources (N2): a consume's bind count, or the largest join group of a
        // produce's channel.
        let binds = match &source {
            NativeOperationSource::Consume(consume) => consume.channels.len(),
            NativeOperationSource::Produce(_) => joins.iter().map(Vec::len).max().unwrap_or(0),
        };
        // Changed by the ca-canary merge of 2026-11-28 (ruling 1 of 10:32 UTC; step 6; S4): the
        // start of the run of a deferred operation also counts the deferral-row index of its
        // introduction tag 3. It was:
        // let start = evidence::start_use(&source, &footprint, predecessors.len());
        let start = match super::precharged_mark() {
            Some(_) => evidence::start_use(&source, &footprint, predecessors.len())
                .checked_add(&evidence::precharged_link_use())
                .unwrap_or(super::EvidenceUse::UNBOUNDED),
            None => evidence::start_use(&source, &footprint, predecessors.len()),
        };
        let digest = match &source {
            NativeOperationSource::Produce(produce) => produce.hash,
            NativeOperationSource::Consume(consume) => consume.hash,
        };
        self.admit_evidence(&start, RefusedEvent::Start { source: digest })?;
        let mut path = Vec::with_capacity(key.0.path.len());
        path.extend(key.0.path.segments_rev());
        path.reverse();
        let index = self.operations.rows.len();
        let row = PendingOperation {
            occurrence: PendingOccurrence {
                session: key.0.session,
                path: path.into(),
            },
            source,
            consume_peeks: None,
            footprint: footprint.into(),
            predecessors: predecessors.into(),
            introduction: None,
            comm_source: None,
            comm: None,
            completion: None,
            budget_start: self.recording.attempts.len(),
            budget_end: self.recording.attempts.len(),
            // Added by G3 (DR-135, S4).
            owner_snapshot: self.reservation.owners().map(|owners| owners.snapshot()),
            // Added by G3 (DR-135, S4).
            refusals: Vec::new(),
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a).
            binds,
            // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S3, S4).
            deferral: false,
            ran: false,
        };
        let mut updates = Vec::with_capacity(row.footprint.len());
        updates.extend(
            row.footprint
                .iter()
                .map(|channel| (Arc::clone(channel), index)),
        );
        let channel_updates = self.operations.last_channel.prepare_batch(updates)?;
        let operation = self.operations.index.prepare_insert(key, index)?;
        self.operations.last_channel.commit_batch(channel_updates);
        self.operations.index.commit(operation);
        self.operations.rows.push(row);
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a).
        self.add_evidence(&start);
        Ok(name)
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S3, S4): starts the deferral
    /// row of `source`: no footprint, no predecessors and no channel lock. Its start is named by
    /// the digest of the source under the deferred-start domain, so a refused start names the
    /// deferral row and never the run row of the same source.
    fn start_deferral(
        &mut self,
        source: RSpaceOperationSource<'_>,
    ) -> Result<(OperationOrder, usize), InterpreterError> {
        if self.recording.invalid.load(Ordering::Acquire) {
            return Err(recording_error(
                "native operation recording is invalid or full",
            ));
        }
        let row_index = u64::try_from(self.operations.rows.len())
            .map_err(|_| recording_error("native operation index overflows"))?;
        let key = OperationKey(OperationOrder {
            session: self.session,
            path: vec![(row_index, 0)].into(),
        });
        let name = key.0.clone();
        if self.operations.index.get(&key).is_some() {
            return Err(recording_error("native operation occurrence is duplicated"));
        }
        let source = NativeOperationSource::capture(source)?;
        let binds = match &source {
            NativeOperationSource::Consume(consume) => consume.channels.len(),
            NativeOperationSource::Produce(_) => 0,
        };
        let start = evidence::start_use(&source, &[], 0);
        let digest = match &source {
            NativeOperationSource::Produce(produce) => produce.hash,
            NativeOperationSource::Consume(consume) => consume.hash,
        };
        self.admit_evidence(&start, RefusedEvent::Start {
            source: deferred_start_digest(&digest),
        })?;
        let index = self.operations.rows.len();
        let row = PendingOperation {
            occurrence: PendingOccurrence {
                session: key.0.session,
                path: Arc::from([(row_index, 0)]),
            },
            source,
            consume_peeks: None,
            footprint: Arc::from([]),
            predecessors: Arc::from([]),
            introduction: None,
            comm_source: None,
            comm: None,
            completion: None,
            budget_start: self.recording.attempts.len(),
            budget_end: self.recording.attempts.len(),
            owner_snapshot: self.reservation.owners().map(|owners| owners.snapshot()),
            refusals: Vec::new(),
            binds,
            deferral: true,
            ran: false,
        };
        let operation = self.operations.index.prepare_insert(key, index)?;
        self.operations.index.commit(operation);
        self.operations.rows.push(row);
        self.add_evidence(&start);
        Ok((name, index))
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S4): links the introduction of
    /// the running operation, the run of a deferred operation, to its deferral row `deferral`.
    /// The link adds no attempt and no retry: the deferral row's granted introduction holds the
    /// charge. The deferral row has the same source and completed `Deferred`, and no other run
    /// row names it.
    fn record_precharged(&mut self, deferral: usize) -> Result<(), InterpreterError> {
        let key = self.operation_key()?;
        let index = self
            .operations
            .index
            .get(&key)
            .copied()
            .ok_or_else(|| recording_error("native precharged run has no started operation"))?;
        let row = &self.operations.rows[index];
        let valid_run = !row.deferral
            && row.completion.is_none()
            && row.introduction.is_none()
            && match row.source {
                NativeOperationSource::Produce(_) => true,
                NativeOperationSource::Consume(_) => row.consume_peeks.is_some(),
            };
        let valid_deferral = deferral < index
            && self.operations.rows.get(deferral).is_some_and(|target| {
                target.deferral
                    && !target.ran
                    && matches!(
                        target.completion,
                        Some(RSpaceOperationCompletion::Deferred { .. })
                    )
                    && target.source == row.source
            });
        if !valid_run || !valid_deferral {
            return Err(recording_error(
                "native precharged run does not match its deferral row",
            ));
        }
        self.operations.rows[deferral].ran = true;
        self.operations.rows[index].introduction = Some(PublishedObservation {
            link: NativeObservationLink::Precharged(deferral),
            granted: true,
        });
        Ok(())
    }

    fn observe_consume_peeks(&mut self, peeks: &BTreeSet<i32>) -> Result<(), InterpreterError> {
        let key = self.operation_key()?;
        let index = self
            .operations
            .index
            .get(&key)
            .copied()
            .ok_or_else(|| recording_error("native consume has no started operation"))?;
        let row = &self.operations.rows[index];
        let NativeOperationSource::Consume(source) = &row.source else {
            return Err(recording_error("native peek metadata belongs to a consume"));
        };
        if row.completion.is_some() || row.introduction.is_some() || row.consume_peeks.is_some() {
            return Err(recording_error("native peek metadata is out of order"));
        }
        if peeks.iter().any(|index| {
            usize::try_from(*index).map_or(true, |index| index >= source.channels.len())
        }) {
            return Err(recording_error(
                "native peek index is outside the consume channels",
            ));
        }
        let mut captured = Vec::with_capacity(peeks.len());
        captured.extend(peeks.iter().copied());
        self.operations.rows[index].consume_peeks = Some(captured.into());
        Ok(())
    }

    fn observe_comm_source(&mut self, source: &COMM) -> Result<(), InterpreterError> {
        let key = self.operation_key()?;
        let index = self
            .operations
            .index
            .get(&key)
            .copied()
            .ok_or_else(|| recording_error("native COMM has no started operation"))?;
        let row = &self.operations.rows[index];
        // Changed by the ca-canary merge of 2026-11-25 (DR-140; step 6; S3): a deferral row has no
        // COMM. It was:
        // if row.completion.is_some()
        //     || row.comm_source.is_some()
        //     || !row.introduction.is_some_and(|intro| intro.granted)
        // {
        if row.completion.is_some()
            || row.comm_source.is_some()
            || row.deferral
            || !row.introduction.is_some_and(|intro| intro.granted)
        {
            return Err(recording_error("native COMM observation is out of order"));
        }
        let source = Arc::new(NativeCommSource::capture(source)?);
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording
        // format F3): the source is tested at the bound B(k) of every candidate of the row and
        // adds its actual evidence a(s), once.
        let bound = comm_source_bound(row.binds);
        self.admit_evidence(&bound, RefusedEvent::CommSource { row: index })?;
        self.add_evidence(&comm_source_use(&source));
        self.operations.rows[index].comm_source = Some(source);
        Ok(())
    }

    /// Added by the ca-canary merge of 2026-11-28 (ruling 1 of 10:32 UTC; step 6; S3): whether an
    /// event at `stage` of the row `slot` is the introduction of a deferral row.
    pub(super) fn deferral_introduction(
        &self,
        slot: Option<usize>,
        stage: NativeAttemptStage,
    ) -> bool {
        match (slot.and_then(|slot| self.operations.rows.get(slot)), stage) {
            (
                Some(row),
                NativeAttemptStage::ProduceIntroduction | NativeAttemptStage::ConsumeIntroduction,
            ) => row.deferral,
            (Some(_), NativeAttemptStage::Comm) | (None, _) => false,
        }
    }

    pub(super) fn operation_stage_slot(
        &self,
        occurrence: &RecordedOccurrence,
    ) -> Result<Option<usize>, InterpreterError> {
        if self.operations.rows.is_empty() {
            return Ok(None);
        }
        let key = self.operation_key()?;
        let index = self
            .operations
            .index
            .get(&key)
            .copied()
            .ok_or_else(|| recording_error("native charge has no started operation"))?;
        let row = &self.operations.rows[index];
        if row.completion.is_some()
            || row.occurrence.session != occurrence.session
            || row.occurrence.path.as_ref() != occurrence.path.as_slice()
        {
            return Err(recording_error(
                "native charge differs from its active operation",
            ));
        }
        let valid = match occurrence.stage {
            NativeAttemptStage::ProduceIntroduction => {
                matches!(row.source, NativeOperationSource::Produce(_))
                    && row.introduction.is_none()
            }
            NativeAttemptStage::ConsumeIntroduction => {
                matches!(row.source, NativeOperationSource::Consume(_))
                    && row.introduction.is_none()
                    && row.consume_peeks.is_some()
            }
            NativeAttemptStage::Comm => {
                row.comm_source.is_some()
                    && row.comm.is_none()
                    && row.introduction.is_some_and(|intro| intro.granted)
            }
        };
        if !valid {
            return Err(recording_error("native charge stage is out of order"));
        }
        Ok(Some(index))
    }

    /// Added by G3 (DR-135, S4): records a refused COMM of the operation in
    /// `slot` at `position` (R7). The COMM source moves into the refusal, so
    /// the operation may observe another COMM.
    pub(super) fn record_comm_refusal(&mut self, slot: Option<usize>, position: usize) {
        if let Some(index) = slot {
            let row = &mut self.operations.rows[index];
            if let Some(source) = row.comm_source.take() {
                row.refusals.push(NativeRefusal { source, position });
            }
        }
    }

    /// Added by G3 (DR-135, S4): the owner budgets that each operation
    /// captured at its start, in row order.
    #[cfg(test)]
    pub(super) fn operation_snapshots(&self) -> Vec<Option<Arc<TokenMultiset<[u8; 32]>>>> {
        self.operations
            .rows
            .iter()
            .map(|row| row.owner_snapshot.clone())
            .collect()
    }

    pub(super) fn publish_operation_link(
        &mut self,
        slot: Option<usize>,
        stage: NativeAttemptStage,
        link: NativeObservationLink,
        granted: bool,
    ) {
        if let Some(index) = slot {
            let row = &mut self.operations.rows[index];
            let target = if stage == NativeAttemptStage::Comm {
                &mut row.comm
            } else {
                &mut row.introduction
            };
            *target = Some(PublishedObservation { link, granted });
        }
        // Added by the ca-canary merge of 2026-11-28 (DR-140 item 8; step 6; R3-8; request R6 of
        // S6): the link of a granted COMM names the firing scope that its continuation opens.
        if stage == NativeAttemptStage::Comm && granted {
            crate::rust::interpreter::accounting::firing::note_fired_comm(link);
        }
    }

    fn finish_operation(
        &mut self,
        source: RSpaceOperationSource<'_>,
        completion: RSpaceOperationCompletion,
    ) -> bool {
        let Some(order) = operation_context::current() else {
            return false;
        };
        if order.session != self.session || order.path.len() > self.limits.path_segments {
            return false;
        }
        let Some(index) = self.operations.index.get(&OperationKey(order)).copied() else {
            return false;
        };
        let row = &mut self.operations.rows[index];
        if row.completion.is_some() || !row.source.matches(source) {
            return false;
        }
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording
        // format F7): under a refused event, a rejected row may lack its introduction, or its COMM
        // after a granted introduction, with refusals only on a Produce row (L1).
        let truncated = self.recording.limit.is_some()
            && matches!(completion, RSpaceOperationCompletion::Rejected)
            && row.comm.is_none()
            && match row.introduction {
                None => row.comm_source.is_none() && row.refusals.is_empty(),
                // Changed by the ca-canary merge of 2026-11-28 (ruling 1 of 10:32 UTC; step 6; S3):
                // a deferral row with a granted introduction completes `Deferred` only, so the
                // firing index that its introduction counted is written. It was:
                // Some(intro) => {
                //     intro.granted
                //         && (row.refusals.is_empty()
                //             || matches!(row.source, NativeOperationSource::Produce(_)))
                // }
                Some(intro) => {
                    !row.deferral
                        && intro.granted
                        && (row.refusals.is_empty()
                            || matches!(row.source, NativeOperationSource::Produce(_)))
                }
            };
        if truncated {
            row.completion = Some(completion);
            row.budget_end = self.recording.attempts.len();
            return true;
        }
        let Some(intro) = row.introduction else {
            return false;
        };
        // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S3): a deferral row completes
        // `Deferred` after its granted introduction, with no COMM, no refusals and a firing below
        // the attempt count, or `Rejected` after its denied introduction. No other row completes
        // `Deferred`.
        if row.deferral {
            let valid = match completion {
                RSpaceOperationCompletion::Deferred { firing } => {
                    intro.granted
                        && matches!(
                            intro.link,
                            NativeObservationLink::Attempt(_) | NativeObservationLink::Retry(_)
                        )
                        && firing < self.recording.attempts.len()
                }
                RSpaceOperationCompletion::Rejected => !intro.granted,
                RSpaceOperationCompletion::Stored
                | RSpaceOperationCompletion::Matched
                | RSpaceOperationCompletion::NativeStored => false,
            };
            if !valid || row.comm_source.is_some() || row.comm.is_some() || !row.refusals.is_empty()
            {
                return false;
            }
            row.completion = Some(completion);
            row.budget_end = self.recording.attempts.len();
            return true;
        }
        let valid = match completion {
            RSpaceOperationCompletion::Stored => intro.granted && row.comm_source.is_none(),
            RSpaceOperationCompletion::Matched => {
                intro.granted && row.comm.is_some_and(|comm| comm.granted)
            }
            RSpaceOperationCompletion::Rejected => {
                !intro.granted || row.comm.is_some_and(|comm| !comm.granted)
            }
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5; recording format
            // F6): a native-store row has a granted introduction, no COMM, no refusals and a
            // Produce source.
            RSpaceOperationCompletion::NativeStored => {
                intro.granted
                    && row.comm_source.is_none()
                    && row.refusals.is_empty()
                    && row.consume_peeks.is_none()
                    && matches!(row.source, NativeOperationSource::Produce(_))
            }
            // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S3): only a deferral row
            // completes `Deferred`.
            RSpaceOperationCompletion::Deferred { .. } => false,
        };
        if !valid || row.comm_source.is_some() != row.comm.is_some() {
            return false;
        }
        row.completion = Some(completion);
        row.budget_end = self.recording.attempts.len();
        true
    }

    /// Builds the path trie of the captured evidence in its wire order: the
    /// attempts, then the retries from the last attempt, then the journal
    /// rows from the empty path. The decoder interns the same paths in the
    /// same order, so it builds the same nodes with the same ids.
    pub(super) fn capture_paths(&self) -> Result<CapturedPaths, InterpreterError> {
        let mut trie = NativePathTrie::new(self.limits.path_segments);
        let mut previous: (&[(u64, u64)], PathId) = (&[], PathId::ROOT);
        let mut attempts = Vec::with_capacity(self.recording.attempts.len());
        for row in &self.recording.attempts {
            let id = trie.intern_delta(&row.occurrence.path, previous.0, previous.1)?;
            attempts.push(id);
            previous = (&row.occurrence.path, id);
        }
        let mut retries = Vec::with_capacity(self.recording.retries.len());
        for row in &self.recording.retries {
            let id = trie.intern_delta(&row.occurrence.path, previous.0, previous.1)?;
            retries.push(id);
            previous = (&row.occurrence.path, id);
        }
        previous = (&[], PathId::ROOT);
        let mut rows = Vec::with_capacity(self.operations.rows.len());
        for row in &self.operations.rows {
            let id = trie.intern_delta(&row.occurrence.path, previous.0, previous.1)?;
            rows.push(id);
            previous = (&row.occurrence.path, id);
        }
        Ok(CapturedPaths {
            trie,
            attempts,
            retries,
            rows,
        })
    }

    fn capture_operations(&self) -> Result<Arc<[NativeOperationRecord]>, InterpreterError> {
        self.ensure_recording_complete()?;
        let paths = self.capture_paths()?;
        let mut result = Vec::with_capacity(self.operations.rows.len());
        let mut linked = 0usize;
        for (row, path) in self.operations.rows.iter().zip(&paths.rows) {
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording
            // format F7): `finish_operation` completed a row without its introduction, or with a
            // source-only COMM, only under a refused event, so the record keeps the missing links
            // as absent. It was:
            // let introduction = row
            //     .introduction
            //     .ok_or_else(|| recording_error("native operation lacks introduction evidence"))?;
            // let completion = row
            //     .completion
            //     .ok_or_else(|| recording_error("native operation did not complete"))?;
            // linked = linked
            //     .checked_add(1 + usize::from(row.comm.is_some()))
            //     .ok_or_else(|| recording_error("native operation evidence count overflows"))?;
            // let comm = match (&row.comm_source, row.comm) {
            //     (Some(source), Some(observation)) => Some(NativeCommRecord {
            //         source: Arc::clone(source),
            //         observation: observation.link,
            //     }),
            //     (None, None) => None,
            //     _ => return Err(recording_error("native COMM source and observation differ")),
            // };
            let introduction = row.introduction.map(|introduction| introduction.link);
            let completion = row
                .completion
                .ok_or_else(|| recording_error("native operation did not complete"))?;
            // Changed by the ca-canary merge of 2026-11-25 (DR-140; step 6; S4): a run row's tag-3
            // link owns no publication. It was:
            // linked = linked
            //     .checked_add(
            //         usize::from(row.introduction.is_some()) + usize::from(row.comm.is_some()),
            //     )
            //     .ok_or_else(|| recording_error("native operation evidence count overflows"))?;
            let owns = matches!(
                introduction,
                Some(NativeObservationLink::Attempt(_) | NativeObservationLink::Retry(_))
            );
            linked = linked
                .checked_add(usize::from(owns) + usize::from(row.comm.is_some()))
                .ok_or_else(|| recording_error("native operation evidence count overflows"))?;
            let comm = match (&row.comm_source, row.comm) {
                (Some(source), observation) => Some(NativeCommRecord {
                    source: Arc::clone(source),
                    observation: observation.map(|observation| observation.link),
                }),
                (None, None) => None,
                (None, Some(_)) => {
                    return Err(recording_error("native COMM source and observation differ"))
                }
            };
            result.push(NativeOperationRecord {
                occurrence: NativeOperationOccurrence {
                    session: row.occurrence.session,
                    path: *path,
                },
                source: row.source.clone(),
                consume_peeks: row.consume_peeks.clone(),
                footprint: Arc::clone(&row.footprint),
                predecessors: Arc::clone(&row.predecessors),
                // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a). It was:
                // introduction: introduction.link,
                introduction,
                comm,
                // Added by G3 (DR-135, S4).
                refusals: Arc::from(row.refusals.as_slice()),
                completion,
                budget_start: row.budget_start,
                budget_end: row.budget_end,
            });
        }
        let publications = self
            .recording
            .attempts
            .len()
            .checked_add(self.recording.retries.len())
            .ok_or_else(|| recording_error("native operation evidence count overflows"))?;
        if linked != publications {
            return Err(recording_error(
                "native operation evidence does not cover all budget publications",
            ));
        }
        Ok(result.into())
    }
}

impl RuntimeBudget {
    // Changed by DR-132: the update returns a value, so that the start can
    // return the name of the recorded row. Without native accounting it
    // returns the default value.
    // update: impl FnOnce(&mut NativeRuntimeConfig) -> Result<(), InterpreterError>,
    // ) -> Result<(), InterpreterError> {
    //     ...
    //     return Ok(());
    fn update_native_operations<T: Default>(
        &self,
        update: impl FnOnce(&mut NativeRuntimeConfig) -> Result<T, InterpreterError>,
    ) -> Result<T, InterpreterError> {
        if !self.has_comm_accounting_scope() || self.is_unmetered() {
            return Ok(T::default());
        }
        let mut state = self.authority_state.lock().expect("authority state");
        let Some(native) = state.native.as_mut() else {
            return Ok(T::default());
        };
        let result = update(native);
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): a refused
        // evidence event is a recorded outcome, so it keeps the recording valid; every other error
        // still invalidates it. It was:
        // if result.is_err() {
        //     native.recording.invalid.store(true, Ordering::Release);
        // }
        match &result {
            Ok(_) | Err(InterpreterError::RecordingLimitExceeded) => {}
            Err(_) => native.recording.invalid.store(true, Ordering::Release),
        }
        result
    }

    // Changed by DR-132: the start returns the name of the recorded row, or
    // `None` without native accounting.
    // ) -> Result<(), InterpreterError> {
    //     self.update_native_operations(|native| native.start_operation(source, channels, joins))
    // Changed by G3 (DR-135, S6): play starts every operation through
    // start_native_owner_operation, and the tests do too. The replaced
    // function follows.
    // pub(crate) fn start_native_operation(
    //     &self,
    //     source: RSpaceOperationSource<'_>,
    //     channels: &[Par],
    //     joins: &[Vec<Par>],
    // ) -> Result<Option<OperationOrder>, InterpreterError> {
    //     self.update_native_operations(|native| {
    //         native.start_operation(source, channels, joins).map(Some)
    //     })
    // }

    // Changed by G3 (DR-135, S6): this is the only start of an operation.
    // /// Added by G3 (DR-135, S5): `start_native_operation` with the owner
    // /// checks of the operation. With owner funding, the handle holds the
    /// Added by G3 (DR-135, S5): starts a recorded operation and returns the
    /// name of its row, with the owner checks of the operation. Every
    /// operation starts here. With owner funding, the handle holds the
    /// budgets S_r that the start captured in the critical section that set
    /// `budget_start` (§6.1), with the preparer and the region limits of the
    /// meter and the residue context of the deployment (R5).
    pub(crate) fn start_native_owner_operation(
        &self,
        source: RSpaceOperationSource<'_>,
        channels: &[Par],
        joins: &[Vec<Par>],
    ) -> Result<(Option<OperationOrder>, Option<Arc<OwnerOperationHandle>>), InterpreterError> {
        let residue = match self.owner_binding() {
            Some(_) => Some(
                ResidueContext::new(&self.signature(), self.deploy_id())
                    .map_err(|error| InterpreterError::ReduceError(error.to_string()))?
                    .with_price(self.region_price()),
            ),
            None => None,
        };
        self.update_native_operations(|native| {
            let name = native.start_operation(source, channels, joins)?;
            let snapshot = native
                .operations
                .rows
                .last()
                .and_then(|row| row.owner_snapshot.clone());
            let handle = match (native.owner.as_ref(), snapshot, residue) {
                (Some(binding), Some(snapshot), Some(residue)) => {
                    Some(Arc::new(OwnerOperationHandle {
                        binding: Arc::clone(binding),
                        snapshot,
                        preparer: native.reservation.preparer(),
                        limits: native.limits.regions,
                        residue,
                    }))
                }
                _ => None,
            };
            Ok((Some(name), handle))
        })
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S3, S4): starts the deferral
    /// row of `source`, an operation that the running firing defers, and returns its name, its
    /// journal index and the owner checks of the row. The caller observes the introduction (the
    /// precharge) under the name, then finishes the row with `Deferred { firing }` when the
    /// introduction is granted, or `Rejected`. Without a native recording the result is `None`.
    /// S6 part 2 calls it from `RhoCommObserver::observe_deferred_start` (rho_runtime.rs).
    // Changed by the ca-canary merge of 2026-11-28 (part 3 G, step 3): `observe_deferred_start`
    // (rho_runtime.rs) calls it, so the dead-code allowance and its note are gone. They were:
    // /// S6 part 2 calls it from `RhoCommObserver::observe_deferred_start` (rho_runtime.rs); until
    // /// then only the tests call it.
    // #[allow(dead_code)]
    pub(crate) fn start_native_deferral(
        &self,
        source: RSpaceOperationSource<'_>,
    ) -> Result<
        (
            Option<(OperationOrder, usize)>,
            Option<Arc<OwnerOperationHandle>>,
        ),
        InterpreterError,
    > {
        let residue = match self.owner_binding() {
            Some(_) => Some(
                ResidueContext::new(&self.signature(), self.deploy_id())
                    .map_err(|error| InterpreterError::ReduceError(error.to_string()))?
                    .with_price(self.region_price()),
            ),
            None => None,
        };
        self.update_native_operations(|native| {
            let (name, index) = native.start_deferral(source)?;
            let snapshot = native.operations.rows[index].owner_snapshot.clone();
            let handle = match (native.owner.as_ref(), snapshot, residue) {
                (Some(binding), Some(snapshot), Some(residue)) => {
                    Some(Arc::new(OwnerOperationHandle {
                        binding: Arc::clone(binding),
                        snapshot,
                        preparer: native.reservation.preparer(),
                        limits: native.limits.regions,
                        residue,
                    }))
                }
                _ => None,
            };
            Ok((Some((name, index)), handle))
        })
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S4): records the introduction of
    /// the running operation as the run of the deferral row `deferral` (introduction tag 3). It
    /// charges nothing.
    pub(crate) fn record_native_precharged(&self, deferral: usize) -> Result<(), InterpreterError> {
        self.update_native_operations(|native| native.record_precharged(deferral))
    }

    pub(crate) fn observe_native_comm_source(&self, source: &COMM) -> Result<(), InterpreterError> {
        self.update_native_operations(|native| native.observe_comm_source(source))
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format
    /// F5, H1): a construction step of the COMM of the current row failed after its source was
    /// observed (rows 2-6 of M7). The event is unpreparable, so it is refused, named
    /// `Attempt{row, Comm}`, and the row keeps its source as a source-only COMM. The result is
    /// `RecordingLimitExceeded`, and the recording stays valid. Without a native recording the
    /// result is `None`, and the construction error stays.
    pub(crate) fn refuse_unpreparable_comm(&self) -> Option<InterpreterError> {
        let refused = self.update_native_operations(|native| {
            let key = native.operation_key()?;
            let row = native
                .operations
                .index
                .get(&key)
                .copied()
                .ok_or_else(|| recording_error("native COMM has no started operation"))?;
            Ok(Some(native.refuse_evidence(RefusedEvent::Attempt {
                row,
                stage: NativeAttemptStage::Comm,
            })))
        });
        match refused {
            Ok(refused) => refused,
            Err(error) => Some(error),
        }
    }

    pub(crate) fn observe_native_consume_peeks(
        &self,
        peeks: &BTreeSet<i32>,
    ) -> Result<(), InterpreterError> {
        self.update_native_operations(|native| native.observe_consume_peeks(peeks))
    }

    pub(crate) fn finish_native_operation(
        &self,
        source: RSpaceOperationSource<'_>,
        completion: RSpaceOperationCompletion,
    ) {
        if !self.has_comm_accounting_scope() || self.is_unmetered() {
            return;
        }
        let mut state = self.authority_state.lock().expect("authority state");
        if let Some(native) = state.native.as_mut() {
            if !native.finish_operation(source, completion) {
                native.recording.invalid.store(true, Ordering::Release);
            }
        }
    }

    pub fn native_operation_recording(
        &self,
    ) -> Result<Option<Arc<[NativeOperationRecord]>>, InterpreterError> {
        let state = self.authority_state.lock().expect("authority state");
        state
            .native
            .as_ref()
            .map(NativeRuntimeConfig::capture_operations)
            .transpose()
    }

    /// Added by G3 (DR-135, S4): the owner budgets that each recorded
    /// operation captured at its start.
    #[cfg(test)]
    pub(crate) fn native_operation_snapshots(&self) -> Vec<Option<Arc<TokenMultiset<[u8; 32]>>>> {
        let state = self.authority_state.lock().expect("authority state");
        state
            .native
            .as_ref()
            .map(NativeRuntimeConfig::operation_snapshots)
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod operation_index_tests {
    use super::*;

    fn operation_key(path: &[(u64, u64)]) -> OperationKey {
        OperationKey(OperationOrder {
            session: [7; 32],
            path: path.to_vec().into(),
        })
    }

    fn branching_paths() -> Vec<Vec<(u64, u64)>> {
        vec![
            vec![(0, 1), (0, 0)],
            vec![(0, 2)],
            vec![(0, 1)],
            vec![(0, 1), (1, 0)],
            vec![(1, 0)],
            vec![(0, 0), (5, 5)],
            vec![(1, 1)],
            vec![(1, 0), (0, 0)],
            vec![(0, 0), (1, 0)],
            vec![(0, 1), (0, 0), (2, 2)],
            Vec::new(),
        ]
    }

    #[test]
    fn operation_index_answers_lookups_for_branching_paths() {
        let paths = branching_paths();
        let mut index = NativeIndex::<OperationKey, usize>::default();
        for (position, path) in paths.iter().enumerate() {
            let prepared = index
                .prepare_insert(operation_key(path), position)
                .expect("insert fits");
            index.commit(prepared);
        }
        for (position, path) in paths.iter().enumerate() {
            assert_eq!(
                index.get(&operation_key(path)),
                Some(&position),
                "lookup misses {path:?}"
            );
        }
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(512))]

        /// An index built by inserts answers every lookup as the list of
        /// inserted keys does, for arbitrary key sets and probes.
        #[test]
        fn operation_index_answers_lookups_for_arbitrary_key_sets(
            inserted in proptest::collection::btree_set(
                proptest::collection::vec((0u64..2, 0u64..2), 0..20),
                0..24,
            ),
            probes in proptest::collection::vec(
                proptest::collection::vec((0u64..2, 0u64..2), 0..20),
                0..24,
            ),
        ) {
            let inserted: Vec<Vec<(u64, u64)>> = inserted.into_iter().collect();
            let mut index = NativeIndex::<OperationKey, usize>::default();
            for (position, path) in inserted.iter().enumerate() {
                let prepared = index
                    .prepare_insert(operation_key(path), position)
                    .expect("insert fits");
                index.commit(prepared);
            }
            for probe in inserted.iter().chain(probes.iter()) {
                let expected = inserted.iter().position(|path| path == probe);
                proptest::prop_assert_eq!(index.get(&operation_key(probe)).copied(), expected);
            }
        }
    }
}
