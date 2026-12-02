#[cfg(test)]
use std::cmp::Ordering;
// Added by the ca-canary merge of 2026-12-01 (DR-139 item 15, amended): the mark of a live
// operation that the record leaves out.
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
// Changed by DR-132 (D2-B): the change helper takes the state guard, and the
// drop paths tolerate a poisoned lock.
// use std::sync::{Arc, Mutex};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

#[cfg(test)]
use rspace_plus_plus::rspace::operation_context::CausalPath;
use rspace_plus_plus::rspace::rspace_interface::{
    RSpaceOperationCompletion, RSpaceOperationSource,
};
use rspace_plus_plus::rspace::trace::event::COMM;
use serde::Serialize;
use thiserror::Error;

use super::{CheckedNativeOperationTrace, InterpreterError, NativeOperationRecord};
use crate::rust::interpreter::accounting::byte_receipts::ByteObservation;
// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1 (a) and
// (c)): the live firing scope of an attempt.
use crate::rust::interpreter::accounting::firing;
use crate::rust::interpreter::accounting::native_phlo_rules::{
    NativeBudgetReplayDecision, NativeBudgetTraceError,
};
use crate::rust::interpreter::accounting::native_runtime::operation_sources::NativeOperationSource;
use crate::rust::interpreter::accounting::native_runtime::operations::{locked_footprint, sort};
use crate::rust::interpreter::accounting::native_runtime::replay_authority::{
    ReplayAuthorityBinding, ReplayAuthorityObservation, ReplayAuthorityPublication,
};
use crate::rust::interpreter::accounting::native_runtime::NativeObservationLink;
// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1 (c)): the
// fold's verdicts and the note of a rejected scope step.
use crate::rust::interpreter::accounting::native_runtime::{
    note_scope_rejection, ReplayFiringVerdicts,
};
// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S4): the mark of a deferred run.
use crate::rust::interpreter::accounting::native_runtime::{precharged_mark, take_precharged};
use crate::rust::interpreter::accounting::RuntimeBudget;

mod state;
/// Added by DR-132 (D2-B): the atomics of the progress word. The Loom crate
/// includes `progress.rs` with Loom atomics instead.
mod atomic {
    pub(super) use std::sync::atomic::{AtomicU64, Ordering};
}
mod progress;
#[cfg(test)]
mod progress_tests;
mod session;
mod observations;
mod evidence;
// Added by G3 (DR-135, S6): the owner checks of native replay.
mod owners;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a): the
// checks of a recorded evidence limit.
mod limit;
pub use evidence::NativeReplayAccountingSnapshot;
use progress::{Registration, ReplayProgress, WaitDecision};
pub use rspace_plus_plus::rspace::replay_rspace::native_epoch::NativeReplayOutcome;
pub use session::{NativeRuntimeReplayCheckpoint, NativeRuntimeReplaySession};
use state::{LedgerError, ReplayState, SlotState};

#[derive(Debug, Error)]
pub enum NativeReplayError {
    #[error(transparent)]
    Budget(#[from] NativeBudgetTraceError),
    #[error(transparent)]
    Interpreter(#[from] InterpreterError),
    #[error("native replay operation context is absent or does not occur in this trace")]
    Context,
    #[error("native replay introduction source differs from its occurrence")]
    Source,
    #[error("native replay locked footprint differs from its checked occurrence")]
    Footprint,
    #[error("native replay COMM source differs from its checked occurrence")]
    CommSource,
    #[error("native replay occurrence is reserved or completed")]
    Unavailable,
    #[error("native replay channel predecessors have not completed")]
    Dependency,
    #[error("native replay boundary requires quiescence and exclusive ownership")]
    Busy,
    #[error("native replay checkpoint is foreign or no longer an ancestor")]
    Checkpoint,
    #[error("native replay epoch is closed")]
    Closed,
    #[error("native replay publication serial is exhausted")]
    Serial,
    #[error("native replay outcome differs from the exact recorded outcome")]
    Outcome,
    #[error("native replay has incomplete operations")]
    Incomplete,
    /// Added by the ca-canary merge of 2026-12-01 (DR-139 item 15, amended): a live operation had
    /// no row, and the record names no limit, so the record leaves the operation out. The
    /// completion checks fail with this error.
    #[error("native replay met an operation that the record leaves out, with no recorded limit")]
    Unrecorded,
    #[error("native replay budget observation is absent, repeated, or out of order")]
    Stage,
    #[error("native replay observation construction failed: {0}")]
    Construction(String),
    /// Added by DR-132 (D2-B).
    #[error("native replay stalled: every live task waits on a recorded operation")]
    Stalled,
    /// Added by DR-132 (D2-B).
    #[error("native replay operation runs outside the counted tasks of its evaluation")]
    Uncounted,
    /// Added by G3 (DR-135, S6): the owner binding of the runtime and the
    /// owner fold of the checked journal do not both exist with one table.
    #[error("native replay owner funding differs from the checked journal")]
    OwnerFunding,
    /// Added by G3 (DR-135, S6): a refused COMM of the row is absent, out of
    /// order, or not justified (R7, SA4, SA8).
    #[error("native replay refusal is absent, out of order, or unjustified")]
    Refusal,
    /// Added by G3 (DR-135, S6): the transferee of a granted COMM has no
    /// budget after the COMM (A5).
    #[error("native replay COMM leaves its transferee without budget")]
    Transferee,
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
    /// the recorded evidence limit differs from the replayed run: the recomputed evidence exceeds
    /// the limits, or the named event fits, never occurs, or has no justification.
    #[error("native replay evidence limit differs from the replayed run")]
    Limit,
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
    /// the stage has no recorded counterpart, because the recorded limit refused it. The ticket
    /// reports it as `NativeReplayDecision::LimitRefused`.
    #[error("native replay stage was refused by the recorded evidence limit")]
    LimitRefused,
    /// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S3, S4): no deferral row matches
    /// the live deferral, or a run row and the live run of a deferred operation disagree on its
    /// deferral row.
    #[error("native replay deferral or run row differs from the live deferral")]
    Deferral,
    /// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5): the firing field of a
    /// consumed COMM attempt differs from the plan of the live tuple (rev1 :662-666).
    #[error("native replay firing plan differs from the recorded firing field")]
    FiringPlan,
    /// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1 (c)):
    /// the live firing scope of an attempt differs from its recorded scope flag.
    #[error("native replay firing scope differs from the recorded scope flag")]
    Scope,
    /// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1 (c)):
    /// a live firing finished with another verdict than the fold of its record.
    #[error("native replay firing verdict differs from the fold of its record")]
    FiringVerdict,
}

impl From<LedgerError> for NativeReplayError {
    fn from(error: LedgerError) -> Self {
        match error {
            LedgerError::Closed => Self::Closed,
            LedgerError::Busy => Self::Busy,
            LedgerError::Unavailable => Self::Unavailable,
            LedgerError::Serial => Self::Serial,
            LedgerError::Checkpoint => Self::Checkpoint,
            LedgerError::Incomplete => Self::Incomplete,
            LedgerError::Stalled => Self::Stalled,
        }
    }
}

struct ReplayInner {
    authority: Option<ReplayAuthorityBinding>,
    trace: CheckedNativeOperationTrace,
    identity: Arc<()>,
    // Changed by DR-132 (D1-A): replay finds each row by its recorded source,
    // so the path limit and the path index have no reader.
    // max_path: usize,
    state: Mutex<ReplayState>,
    journal_slots: Vec<usize>,
    // /// The digest key of each slot's path with the slot, sorted by key
    // /// (C7b, DR-86).
    // slot_index: Vec<(PathKey, u32)>,
    /// Added by DR-132 (D1-A): each slot with its recorded source and its
    /// journal position, sorted by source and then by journal position.
    source_index: Vec<(NativeOperationSource, u32, u32)>,
    /// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S3): each deferral row with its
    /// source, its firing, its journal position and its slot, sorted in that order.
    deferral_index: Vec<(NativeOperationSource, usize, u32, u32)>,
    /// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S4): for each journal row, the
    /// slot of the run row that names it.
    run_slots: Vec<Option<u32>>,
    retry_predecessors: Vec<[Option<usize>; 2]>,
    changed: tokio::sync::Notify,
    /// Added by DR-132 (D2-B): the live tasks and the parked waiters of the
    /// current evaluation.
    progress: ReplayProgress,
    /// Added by G3 (DR-135, S6): the owner checks of a member with owner
    /// funding, which the runtime binding sets (`bind_runtime`).
    owners: Option<owners::ReplayOwnerChecks>,
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
    /// the evidence terms of the runtime binding, with the evidence that replay recomputed from the
    /// record (`bind_runtime`).
    evidence: Option<limit::ReplayEvidenceTerms>,
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
    /// the source of a refused start that met a named `Start`.
    // Changed by the ca-canary merge of 2026-11-28 (ruling 1 of 10:32 UTC; step 6; S4): with
    // whether the refused start was the run of a deferred operation, whose start counts the index
    // of its introduction tag 3. It was:
    // refused_start: Mutex<Option<NativeOperationSource>>,
    refused_start: Mutex<Option<(NativeOperationSource, bool)>>,
    /// Added by the ca-canary merge of 2026-12-01 (DR-139 item 15, amended): whether a live
    /// operation met the `None` arm of `unrecorded` or `unrecorded_deferral`: it had no row, and
    /// the record names no limit. The completion checks then fail with `Unrecorded`. The mark
    /// stays set across a restore, as `refused_start` does.
    unrecorded: AtomicBool,
    /// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1 (c)):
    /// the fold's firing verdicts, which the runtime binding sets and binds to the runtime
    /// (`bind_runtime`), so that each live firing checks its verdict when it finishes.
    firing_verdicts: Option<Arc<ReplayFiringVerdicts>>,
}

#[derive(Clone)]
pub struct NativeOperationReplay {
    inner: Arc<ReplayInner>,
}

#[derive(Clone)]
pub struct NativeReplayCheckpoint {
    identity: Arc<()>,
    cursor: usize,
    serial: u64,
}

pub struct NativeReplayReservation {
    authority_observations: [Option<ReplayAuthorityObservation>; 2],
    replay: NativeOperationReplay,
    slot: usize,
    serial: u64,
    active: bool,
    stage: ObservationStage,
    usage: u64,
    /// Added by G3 (DR-135, S6): the refusals of the row that the operation
    /// verified, in their order (R7).
    verified_refusals: usize,
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
    /// the binds k of the row, from its start (`authenticate_footprint`): a consume's bind count,
    /// or the largest join group of a produce's channel.
    binds: usize,
    /// Added by the ca-canary merge of 2026-11-28 (group C, option G; rev2 F10 common part item 3,
    /// rule RC): the consultations of the channel that the Stored check of this operation walks
    /// now (`settle_channel`).
    owner_buffer: crate::rust::interpreter::accounting::owner_funding::OwnerChannelBuffer,
    /// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 2 (b)):
    /// whether the reserved row is a deferral row (`reserve_deferral`).
    deferral: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ObservationStage {
    Footprint,
    Introduction,
    Comm,
    Complete,
}

pub struct NativeReplayPublication {
    authority: Option<ReplayAuthorityPublication>,
    reservation: NativeReplayReservation,
}

pub struct NativeReplayBoundary {
    replay: NativeOperationReplay,
}

pub struct NativeReplayRestore {
    boundary: NativeReplayBoundary,
    cursor: usize,
}

/// Added by DR-132 (D2-B): the registration of one `wait_ready` call. A wait
/// that is dropped while it holds a registration, in a cancelled or
/// panicking task, leaves it, so the parked count stays exact. The drop
/// tolerates a poisoned lock and never panics.
struct Wait<'a> {
    replay: &'a NativeOperationReplay,
    registration: Registration,
}

impl Drop for Wait<'_> {
    fn drop(&mut self) {
        if self.registration.held() {
            let state = self
                .replay
                .inner
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            self.registration
                .leave(&self.replay.inner.progress, state.version());
        }
    }
}

// Changed by C7b (DR-86): current_slot looks the live path up by its digest
// key. The path comparison stays as the test oracle of that lookup.
#[cfg(test)]
fn compare_path(actual: &CausalPath, expected: &[(u64, u64)]) -> Ordering {
    let common = actual.len().min(expected.len());
    let mut order = actual.len().cmp(&expected.len());
    for (a, b) in actual
        .segments_rev()
        .skip(actual.len() - common)
        .zip(expected[..common].iter().rev())
    {
        let comparison = a.cmp(b);
        if comparison != Ordering::Equal {
            order = comparison;
        }
    }
    order
}

/// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 2 (b)): the
/// firing key of a recorded deferral row whose precharge was not granted. Such a row completed
/// `Rejected` with an empty footprint and no predecessors, which only a deferral row has, and
/// either its introduction is a denied attempt with the scope flag f, whose key is f, or the
/// recorded limit refused its introduction, whose firing the row does not record
/// (`ANY_FIRING`). Every other row has none.
fn ungranted_deferral(
    row: &NativeOperationRecord,
    recording: &crate::rust::interpreter::accounting::NativeBudgetRecording,
) -> Option<usize> {
    if row.completion != RSpaceOperationCompletion::Rejected
        || !row.footprint.is_empty()
        || !row.predecessors.is_empty()
    {
        return None;
    }
    match row.introduction {
        Some(NativeObservationLink::Attempt(index)) => recording
            .attempts
            .get(index)
            .filter(|attempt| !attempt.granted)
            .and_then(|attempt| attempt.scope),
        None if recording.limit.is_some() => Some(ANY_FIRING),
        Some(NativeObservationLink::Retry(_) | NativeObservationLink::Precharged(_)) | None => None,
    }
}

/// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 2 (b)): the
/// firing key of a deferral row that the recorded limit truncated before its introduction. No
/// attempt index reaches it.
const ANY_FIRING: usize = usize::MAX;

fn accepted_owner(
    link: NativeObservationLink,
    trace: &CheckedNativeOperationTrace,
    attempt_owners: &[Option<usize>],
    journal_slots: &[usize],
) -> Result<Option<usize>, NativeReplayError> {
    // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S4): a run row waits for its
    // deferral row, whose introduction it resolves.
    if let NativeObservationLink::Precharged(deferral) = link {
        return Ok(Some(
            *journal_slots
                .get(deferral)
                .ok_or(NativeReplayError::Stage)?,
        ));
    }
    let NativeObservationLink::Retry(index) = link else {
        return Ok(None);
    };
    let retry = trace
        .journal
        .recording
        .retries
        .get(index)
        .ok_or(NativeReplayError::Stage)?;
    let journal = attempt_owners
        .get(retry.accepted_attempt)
        .copied()
        .flatten()
        .ok_or(NativeReplayError::Stage)?;
    Ok(Some(
        *journal_slots.get(journal).ok_or(NativeReplayError::Stage)?,
    ))
}

impl CheckedNativeOperationTrace {
    pub fn into_replay(self) -> Result<NativeOperationReplay, NativeReplayError> {
        let count = self.operation_count();
        let slots = vec![SlotState::Available; count];
        let undo = Vec::with_capacity(count);
        let mut journal_slots = vec![0; count];
        for slot in 0..count {
            journal_slots[self.journal_index(slot).expect("checked journal index")] = slot;
        }
        let attempts = self.journal.recording.attempts.len();
        let mut attempt_owners = vec![None; attempts];
        for (journal, row) in self.journal.operations.iter().enumerate() {
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format F7): a truncated row lacks a link. It was:
            // for link in [
            //     Some(row.introduction),
            //     row.comm.as_ref().map(|comm| comm.observation),
            // ]
            for link in [
                row.introduction,
                row.comm.as_ref().and_then(|comm| comm.observation),
            ]
            .into_iter()
            .flatten()
            {
                if let NativeObservationLink::Attempt(index) = link {
                    *attempt_owners
                        .get_mut(index)
                        .ok_or(NativeReplayError::Stage)? = Some(journal);
                }
            }
        }
        let mut retry_predecessors = Vec::with_capacity(count);
        for slot in 0..count {
            let row = self.operation(slot).ok_or(NativeReplayError::Stage)?;
            let position = self.journal_index(slot).ok_or(NativeReplayError::Stage)?;
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format F7): a truncated row lacks a link. It was:
            // let introduction =
            //     accepted_owner(row.introduction, &self, &attempt_owners, &journal_slots)?;
            // let comm = row
            //     .comm
            //     .as_ref()
            //     .map(|comm| {
            //         accepted_owner(comm.observation, &self, &attempt_owners, &journal_slots)
            //     })
            //     .transpose()?
            //     .flatten();
            let introduction = row
                .introduction
                .map(|link| accepted_owner(link, &self, &attempt_owners, &journal_slots))
                .transpose()?
                .flatten();
            let comm = row
                .comm
                .as_ref()
                .and_then(|comm| comm.observation)
                .map(|link| accepted_owner(link, &self, &attempt_owners, &journal_slots))
                .transpose()?
                .flatten();
            if [introduction, comm].into_iter().flatten().any(|owner| {
                self.journal_index(owner)
                    .is_none_or(|journal| journal >= position)
            }) {
                return Err(NativeReplayError::Stage);
            }
            retry_predecessors.push([introduction, comm]);
        }
        // Changed by DR-132 (D1-A): replay finds each row by its recorded
        // source, so the path index and the path limit are not built. The
        // checker keeps the paths unique (`check_operation_journal`).
        // let paths = &self.journal.recording.paths;
        // let mut slot_index = Vec::<(PathKey, u32)>::with_capacity(count);
        // for slot in 0..count {
        //     let row = self.operation(slot).ok_or(NativeReplayError::Stage)?;
        //     slot_index.push((
        //         paths.key(row.occurrence.path),
        //         u32::try_from(slot).map_err(|_| NativeReplayError::Stage)?,
        //     ));
        // }
        // sort(&mut slot_index, |left, right| Ok(left.0.cmp(&right.0)))?;
        // if slot_index.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        //     return Err(NativeReplayError::Context);
        // }
        // let max_path = self
        //     .journal
        //     .operations
        //     .iter()
        //     .map(|row| row.occurrence.path.depth())
        //     .max()
        //     .unwrap_or(0);
        // Changed by the ca-canary merge of 2026-11-25 (DR-140; step 6; S3, S4): a deferral row is
        // found by its source and firing, apart from the other rows, and a run row by its
        // deferral row. It was:
        // let mut source_index = Vec::with_capacity(count);
        // for slot in 0..count {
        //     let row = self.operation(slot).ok_or(NativeReplayError::Stage)?;
        //     let journal = self.journal_index(slot).ok_or(NativeReplayError::Stage)?;
        //     source_index.push((
        //         row.source.clone(),
        //         u32::try_from(journal).map_err(|_| NativeReplayError::Stage)?,
        //         u32::try_from(slot).map_err(|_| NativeReplayError::Stage)?,
        //     ));
        // }
        let mut source_index = Vec::with_capacity(count);
        let mut deferral_index = Vec::new();
        let mut run_slots = vec![None; count];
        for slot in 0..count {
            let row = self.operation(slot).ok_or(NativeReplayError::Stage)?;
            let journal = self.journal_index(slot).ok_or(NativeReplayError::Stage)?;
            let journal_key = u32::try_from(journal).map_err(|_| NativeReplayError::Stage)?;
            let slot_key = u32::try_from(slot).map_err(|_| NativeReplayError::Stage)?;
            if let Some(NativeObservationLink::Precharged(deferral)) = row.introduction {
                *run_slots
                    .get_mut(deferral)
                    .ok_or(NativeReplayError::Stage)? = Some(slot_key);
            }
            // Changed by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 2
            // (b)): a deferral row whose precharge was not granted is found as a deferral row too,
            // by its source and the firing of its denied precharge, or, when the recorded limit
            // refused the precharge, by its source alone. It was:
            // match row.completion {
            //     RSpaceOperationCompletion::Deferred { firing } => {
            //         deferral_index.push((row.source.clone(), firing, journal_key, slot_key));
            //     }
            //     _ => source_index.push((row.source.clone(), journal_key, slot_key)),
            // }
            match (
                row.completion,
                ungranted_deferral(row, &self.journal.recording),
            ) {
                (RSpaceOperationCompletion::Deferred { firing }, _) | (_, Some(firing)) => {
                    deferral_index.push((row.source.clone(), firing, journal_key, slot_key));
                }
                _ => source_index.push((row.source.clone(), journal_key, slot_key)),
            }
        }
        sort(&mut source_index, |left, right| {
            Ok(left.0.cmp(&right.0).then(left.1.cmp(&right.1)))
        })?;
        sort(&mut deferral_index, |left, right| {
            Ok(left
                .0
                .cmp(&right.0)
                .then(left.1.cmp(&right.1))
                .then(left.2.cmp(&right.2)))
        })?;
        let total = self.journal.total();
        Ok(NativeOperationReplay {
            inner: Arc::new(ReplayInner {
                authority: None,
                trace: self,
                identity: Arc::new(()),
                state: Mutex::new(ReplayState::new(slots, undo, total)),
                journal_slots,
                source_index,
                // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S3, S4).
                deferral_index,
                run_slots,
                retry_predecessors,
                changed: tokio::sync::Notify::new(),
                progress: ReplayProgress::new(),
                // Added by G3 (DR-135, S6): the runtime binding sets them.
                owners: None,
                // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay
                // step 5a): the runtime binding sets them.
                evidence: None,
                refused_start: Mutex::new(None),
                // Added by the ca-canary merge of 2026-12-01 (DR-139 item 15, amended).
                unrecorded: AtomicBool::new(false),
                // Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2,
                // Point 1 (c)): the runtime binding sets them.
                firing_verdicts: None,
            }),
        })
    }
}

impl NativeOperationReplay {
    /// Added by DR-113: the bound source of the replayed journal.
    pub fn bound_source(
        &self,
    ) -> crate::rust::interpreter::accounting::native_phlo_rules::NativeBoundSource {
        self.inner.trace.journal().bound_source()
    }

    // Changed by G3 (DR-135, S6): the binding also sets the owner checks of
    // a member with owner funding.
    // fn bind_runtime(mut self, budget: RuntimeBudget) -> Result<Self, NativeReplayError> {
    //     let binding =
    //         ReplayAuthorityBinding::new(budget, self.inner.trace.journal.recording.session)?;
    //     Arc::get_mut(&mut self.inner)
    //         .ok_or(NativeReplayError::Busy)?
    //         .authority = Some(binding);
    //     Ok(self)
    // }
    fn bind_runtime(mut self, budget: RuntimeBudget) -> Result<Self, NativeReplayError> {
        let owners = owners::ReplayOwnerChecks::bind(&budget, &self.inner.trace)?;
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
        // the evidence terms of the configuration are read before the binding marks it bound.
        let evidence = limit::ReplayEvidenceTerms::read(&budget);
        // Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1 (c)):
        // the fold's firing verdicts, bound to the runtime before the binding marks it bound.
        let firing_verdicts = self
            .inner
            .trace
            .journal()
            .budget_evidence()
            .owner()
            .map(|fold| Arc::new(ReplayFiringVerdicts::new(fold.firing_verdicts())));
        if let Some(verdicts) = firing_verdicts.as_ref() {
            budget.bind_firing_verdicts(Arc::clone(verdicts))?;
        }
        let binding =
            ReplayAuthorityBinding::new(budget, self.inner.trace.journal.recording.session)?;
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
        // check 2, `used` recomputed from the record is within the limits.
        let evidence = evidence?.check(&self.inner.trace)?;
        let inner = Arc::get_mut(&mut self.inner).ok_or(NativeReplayError::Busy)?;
        inner.authority = Some(binding);
        inner.owners = owners;
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a).
        inner.evidence = Some(evidence);
        // Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1 (c)).
        inner.firing_verdicts = firing_verdicts;
        Ok(self)
    }

    /// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1 (c)):
    /// a live firing that finished with another verdict than the fold's fails the replay
    /// (`FiringVerdict`).
    fn check_firing_verdicts(&self) -> Result<(), NativeReplayError> {
        match self.inner.firing_verdicts.as_deref() {
            Some(verdicts) if verdicts.mismatch() => Err(NativeReplayError::FiringVerdict),
            _ => Ok(()),
        }
    }

    /// Added by the ca-canary merge of 2026-12-01 (DR-139 item 15, amended): a live operation
    /// that the record leaves out, with no recorded limit, fails the replay (`Unrecorded`). The
    /// `None` arms of `unrecorded` and `unrecorded_deferral` set the mark.
    fn check_unrecorded(&self) -> Result<(), NativeReplayError> {
        match self.inner.unrecorded.load(AtomicOrdering::Acquire) {
            true => Err(NativeReplayError::Unrecorded),
            false => Ok(()),
        }
    }
    #[cfg(test)]
    pub fn completed_usage(&self) -> u64 {
        self.inner
            .state
            .lock()
            .expect("native replay state")
            .completed_usage()
    }

    pub fn trace(&self) -> &CheckedNativeOperationTrace { &self.inner.trace }

    pub fn reserve_current(
        &self,
        source: RSpaceOperationSource<'_>,
    ) -> Result<NativeReplayReservation, NativeReplayError> {
        self.reserve_ready(source)?
            .ok_or(NativeReplayError::Dependency)
    }

    fn reservation(&self, slot: usize, serial: u64) -> NativeReplayReservation {
        NativeReplayReservation {
            authority_observations: [None, None],
            replay: self.clone(),
            slot,
            serial,
            active: true,
            stage: ObservationStage::Footprint,
            usage: 0,
            // Added by G3 (DR-135, S6).
            verified_refusals: 0,
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step
            // 5a).
            binds: 0,
            // Added by the ca-canary merge of 2026-11-28 (group C, option G; rule RC).
            owner_buffer: Default::default(),
            // Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 2
            // (b)): `reserve_deferral` sets it.
            deferral: false,
        }
    }

    fn ready(&self, state: &ReplayState, slot: usize) -> Result<bool, NativeReplayError> {
        state
            .ready(slot, self.predecessors(slot))
            .map_err(Into::into)
    }

    fn predecessors(&self, slot: usize) -> impl Iterator<Item = usize> + '_ {
        let predecessors = &self
            .inner
            .trace
            .operation(slot)
            .expect("checked replay slot")
            .predecessors;
        predecessors
            .iter()
            .map(|index| self.inner.journal_slots[*index])
            .chain(self.inner.retry_predecessors[slot].into_iter().flatten())
    }

    // Changed by DR-132 (D1-A): the slot is selected by the recorded source,
    // again at each check under the state lock. Two live operations with one
    // source then take consecutive rows and never meet `Unavailable`.
    // let slot = self.current_slot(source)?;
    // loop {
    //     ...
    //         let state = self.inner.state.lock().expect("native replay state");
    //         if self.ready(&state, slot)? {
    // Changed by DR-132 (D2-B): the wait counts its park for the stall rule
    // (`progress.rs`). When every live task of the evaluation waits on a
    // recorded operation, replay declares a stall and every waiter fails, so
    // forged evidence cannot hang replay.
    // async fn wait_ready(&self, source: RSpaceOperationSource<'_>) -> Result<(), NativeReplayError> {
    //     let live = Self::live_source(source)?;
    //     loop {
    //         let notification = self.inner.changed.notified();
    //         tokio::pin!(notification);
    //         notification.as_mut().enable();
    //         {
    //             let state = self.inner.state.lock().expect("native replay state");
    //             let slot = self.select_slot(&state, &live)?;
    //             if self.ready(&state, slot)? {
    //                 return Ok(());
    //             }
    //         }
    //         notification.await;
    //     }
    // }
    async fn wait_ready(&self, source: RSpaceOperationSource<'_>) -> Result<(), NativeReplayError> {
        let live = Self::live_source(source)?;
        let counted = self.counted()?;
        let mut wait = Wait {
            replay: self,
            registration: Registration::default(),
        };
        loop {
            let notification = self.inner.changed.notified();
            tokio::pin!(notification);
            notification.as_mut().enable();
            {
                let mut state = self.inner.state.lock().expect("native replay state");
                let ready = state
                    .open()
                    .map_err(NativeReplayError::from)
                    .and_then(|()| self.select_slot(&state, &live))
                    .and_then(|slot| self.ready(&state, slot));
                match progress::check_and_park(
                    &mut state,
                    &self.inner.progress,
                    &mut wait.registration,
                    ready,
                    counted,
                )? {
                    WaitDecision::Ready => return Ok(()),
                    WaitDecision::Park => {}
                    WaitDecision::Stall => {
                        drop(state);
                        self.inner.changed.notify_waiters();
                        return Err(NativeReplayError::Stalled);
                    }
                }
            }
            notification.await;
        }
    }

    /// Added by DR-132 (D2-B): whether the current task is counted by the
    /// evaluation of this replay. While that evaluation is armed, an
    /// operation from outside it is refused, so no task changes the state
    /// behind the stall rule.
    fn counted(&self) -> Result<bool, NativeReplayError> {
        let counted = crate::rust::interpreter::reduce::counted_task(self.identity());
        if !counted && self.inner.progress.armed() {
            return Err(NativeReplayError::Uncounted);
        }
        Ok(counted)
    }

    /// Added by DR-132 (D2-B): the identity of this replay.
    fn identity(&self) -> usize { Arc::as_ptr(&self.inner) as usize }

    /// Added by DR-132 (D2-B): ends a change that can make a waiter ready.
    /// The state already bumped its version. The parked count clears inside
    /// the critical section, and the waiters wake after the unlock.
    fn changed(&self, mut state: MutexGuard<'_, ReplayState>) {
        progress::after_change(&mut state, &self.inner.progress);
        drop(state);
        self.inner.changed.notify_waiters();
    }

    /// Added by DR-132 (D2-B): no task is live, no waiter is parked and no
    /// flag is set.
    #[cfg(test)]
    pub(crate) fn progress_idle(&self) -> bool { self.inner.progress.idle() }

    /// Added by DR-132 (D2-B): replay declared a stall.
    #[cfg(test)]
    pub(crate) fn progress_stalled(&self) -> bool { self.inner.progress.stalled() }

    /// Added by DR-132 (D2-B): the live tasks and the parked waiters.
    #[cfg(test)]
    pub(crate) fn progress_counts(&self) -> (u64, u64) { self.inner.progress.counts() }

    /// Added by the ca-canary merge of 2026-12-01 (DR-139 item 15, amended): whether the slot is
    /// completed. The ledger tests read it in place of a probe reservation, because a probe is a
    /// live operation without a row, which marks the replay.
    #[cfg(test)]
    pub(crate) fn slot_completed(&self, slot: usize) -> bool {
        matches!(
            self.inner
                .state
                .lock()
                .expect("native replay state")
                .slot(slot),
            Some(SlotState::Completed)
        )
    }

    /// Added by DR-132 (D2-B): poisons the state lock, as a task that panics
    /// while it holds the lock does.
    #[cfg(test)]
    pub(crate) fn poison_state(&self) {
        let inner = Arc::clone(&self.inner);
        let _ = std::thread::spawn(move || {
            let _state = inner.state.lock().expect("native replay state");
            panic!("a task panics while it holds the native replay state");
        })
        .join();
        assert!(self.inner.state.is_poisoned());
    }

    // Changed by DR-132 (D1-A): the slot is selected by the recorded source
    // under the same lock as the reservation.
    // let slot = self.current_slot(source)?;
    // let mut state = self.inner.state.lock().expect("native replay state");
    /// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S3): reserves the first
    /// available deferral row of the live `source` in the firing `firing`, in journal order. A
    /// deferral row has no predecessors, so it is ready at once. Without one, the live deferral is
    /// unrecorded: its start is named under the deferred-start domain.
    pub(crate) fn reserve_deferral(
        &self,
        source: RSpaceOperationSource<'_>,
        firing: usize,
    ) -> Result<Option<NativeReplayReservation>, NativeReplayError> {
        let live = Self::live_source(source)?;
        self.counted()?;
        let mut state = self.inner.state.lock().expect("native replay state");
        state.open().map_err(NativeReplayError::from)?;
        let index = &self.inner.deferral_index;
        // Changed by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 2
        // (b)): the first available row in journal order among the rows of the source in the
        // firing and the rows of the source whose precharge the recorded limit refused. It was:
        // let start = index.partition_point(|(recorded, recorded_firing, _, _)| {
        //     (recorded, *recorded_firing) < (&live, firing)
        // });
        // let slot = index[start..]
        //     .iter()
        //     .take_while(|(recorded, recorded_firing, _, _)| {
        //         recorded == &live && *recorded_firing == firing
        //     })
        //     .map(|(_, _, _, slot)| *slot as usize)
        //     .find(|slot| state.slot(*slot) == Some(SlotState::Available))
        //     .ok_or_else(|| self.unrecorded_deferral(&live))?;
        let first_available = |key: usize| {
            let start = index.partition_point(|(recorded, recorded_firing, _, _)| {
                (recorded, *recorded_firing) < (&live, key)
            });
            index[start..]
                .iter()
                .take_while(|(recorded, recorded_firing, _, _)| {
                    recorded == &live && *recorded_firing == key
                })
                .find(|(_, _, _, slot)| state.slot(*slot as usize) == Some(SlotState::Available))
                .map(|(_, _, journal, slot)| (*journal, *slot as usize))
        };
        let slot = [first_available(firing), first_available(ANY_FIRING)]
            .into_iter()
            .flatten()
            .min()
            .map(|(_, slot)| slot)
            .ok_or_else(|| self.unrecorded_deferral(&live))?;
        let Some(serial) = state.reserve_ready(slot, self.predecessors(slot))? else {
            return Ok(None);
        };
        drop(state);
        let mut reservation = self.reservation(slot, serial);
        reservation.authenticate_footprint::<()>(&[], &[])?;
        // Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 2
        // (b)): the introduction of a deferral row is tested with completion 4, as play tests it.
        reservation.deferral = true;
        Ok(Some(reservation))
    }

    fn reserve_ready(
        &self,
        source: RSpaceOperationSource<'_>,
    ) -> Result<Option<NativeReplayReservation>, NativeReplayError> {
        let live = Self::live_source(source)?;
        // Added by DR-132 (D2-B): an uncounted operation is refused while an
        // evaluation is armed.
        self.counted()?;
        let mut state = self.inner.state.lock().expect("native replay state");
        let slot = self.select_slot(&state, &live)?;
        Ok(state
            .reserve_ready(slot, self.predecessors(slot))?
            .map(|serial| self.reservation(slot, serial)))
    }

    /// Added by DR-132 (D1-A): the recorded form of a live source.
    fn live_source(
        source: RSpaceOperationSource<'_>,
    ) -> Result<NativeOperationSource, NativeReplayError> {
        NativeOperationSource::capture(source).map_err(|_| NativeReplayError::Source)
    }

    /// Added by DR-132 (D1-A): the slot of a live operation. It is the first
    /// Available row with the same recorded source, in journal order. The
    /// completed rows of one source form a prefix, because each such row lists
    /// the one before it as a channel predecessor, and replay completes a row
    /// only after its predecessors. A binary search finds the end of that
    /// prefix. At most the first open row can be reserved, so the scan after
    /// the prefix takes at most two steps. A source that no row records is
    /// `Source`. A recorded source whose rows are all taken is `Unavailable`,
    /// as a taken slot was under the name lookup.
    /// Added by the ca-canary merge of 2026-12-01 (DR-139 item 15, amended): with no recorded
    /// limit, an operation with no row fails with `Source` (`Unavailable`, `Deferral`) and marks
    /// the replay; the completion check then fails (`Unrecorded`).
    fn select_slot(
        &self,
        state: &ReplayState,
        live: &NativeOperationSource,
    ) -> Result<usize, NativeReplayError> {
        // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S4): the live run of a deferred
        // operation takes the run row that names its deferral row.
        if let Some(deferral) = precharged_mark() {
            let slot = self
                .inner
                .run_slots
                .get(deferral)
                .copied()
                .flatten()
                .map(|slot| slot as usize)
                .ok_or_else(|| self.unrecorded(live, NativeReplayError::Deferral))?;
            if self.inner.trace.operation(slot).map(|row| &row.source) != Some(live) {
                return Err(NativeReplayError::Deferral);
            }
            return match state.slot(slot) {
                Some(SlotState::Available) => Ok(slot),
                _ => Err(self.unrecorded(live, NativeReplayError::Unavailable)),
            };
        }
        let index = &self.inner.source_index;
        let start = index.partition_point(|(source, _, _)| source < live);
        let end = start + index[start..].partition_point(|(source, _, _)| source == live);
        let candidates = &index[start..end];
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step
        // 5a): under a recorded limit, an operation with no row is refused at once (`unrecorded`).
        // It was:
        // if candidates.is_empty() {
        //     return Err(NativeReplayError::Source);
        // }
        if candidates.is_empty() {
            return Err(self.unrecorded(live, NativeReplayError::Source));
        }
        let open = candidates.partition_point(|(_, _, slot)| {
            state.slot(*slot as usize) == Some(SlotState::Completed)
        });
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step
        // 5a): under a recorded limit, an operation whose rows are all taken is refused at once
        // (`unrecorded`). It was:
        // candidates[open..]
        //     .iter()
        //     .map(|(_, _, slot)| *slot as usize)
        //     .find(|slot| state.slot(*slot) == Some(SlotState::Available))
        //     .ok_or(NativeReplayError::Unavailable)
        // Changed by the ca-canary merge of 2026-11-25 (DR-140; step 6; S4): an unmarked operation
        // never takes a run row. It was:
        // candidates[open..]
        //     .iter()
        //     .map(|(_, _, slot)| *slot as usize)
        //     .find(|slot| state.slot(*slot) == Some(SlotState::Available))
        //     .ok_or_else(|| self.unrecorded(live, NativeReplayError::Unavailable))
        candidates[open..]
            .iter()
            .map(|(_, _, slot)| *slot as usize)
            .find(|slot| {
                state.slot(*slot) == Some(SlotState::Available)
                    && !matches!(
                        self.inner
                            .trace
                            .operation(*slot)
                            .and_then(|row| row.introduction),
                        Some(NativeObservationLink::Precharged(_))
                    )
            })
            .ok_or_else(|| self.unrecorded(live, NativeReplayError::Unavailable))
    }

    // Changed by DR-132 (D2-B): the invalidation ends as a change.
    // fn invalidate(&self) {
    //     self.inner
    //         .state
    //         .lock()
    //         .unwrap_or_else(|poisoned| poisoned.into_inner())
    //         .invalidate();
    //     self.inner.changed.notify_waiters();
    // }
    fn invalidate(&self) {
        let mut state = self
            .inner
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        state.invalidate();
        self.changed(state);
    }

    // Changed by DR-132 (D1-A): replay selects each slot by its recorded source
    // (`select_slot`). Racing evaluation sets no operation name, so the name
    // lookups below have no caller.
    // fn current_slot(&self, source: RSpaceOperationSource<'_>) -> Result<usize, NativeReplayError> {
    //     let current = operation_context::current().ok_or(NativeReplayError::Context)?;
    //     if current.session != self.inner.trace.journal.recording.session
    //         || current.path.len() > self.inner.max_path
    //     {
    //         return Err(NativeReplayError::Context);
    //     }
    //     // Changed by C7b (DR-86): the slot of the live path is found by its
    //     // digest key in the sorted index. A binary search over n keys makes at
    //     // most bit_length(n) comparisons of fixed-size keys. Equal keys mean
    //     // equal paths (`NativePathTrie.occurrence_key_correct`).
    //     // let mut low = 0;
    //     // let mut high = self.inner.trace.operation_count();
    //     // let slot = loop {
    //     //     if low == high {
    //     //         return Err(NativeReplayError::Context);
    //     //     }
    //     //     let mid = low + (high - low) / 2;
    //     //     let row = self
    //     //         .inner
    //     //         .trace
    //     //         .operation(mid)
    //     //         .expect("checked native replay slot");
    //     //     let segments = checked_add(current.path.len(), row.occurrence.path.len())?;
    //     //     work(
    //     //         &self.inner.host,
    //     //         HostWorkDimension::VerificationOperations,
    //     //         checked_add(segments, 1)?,
    //     //     )?;
    //     //     work(
    //     //         &self.inner.host,
    //     //         HostWorkDimension::VerificationBytes,
    //     //         checked_mul(segments, 16)?,
    //     //     )?;
    //     //     match compare_path(&current.path, &row.occurrence.path) {
    //     //         Ordering::Less => high = mid,
    //     //         Ordering::Greater => low = mid + 1,
    //     //         Ordering::Equal => break mid,
    //     //     }
    //     // };
    //     let slot = self.lookup_slot(&current.path)?;
    //     let expected = &self
    //         .inner
    //         .trace
    //         .operation(slot)
    //         .expect("checked native replay slot")
    //         .source;
    //     if !expected.matches(source) {
    //         return Err(NativeReplayError::Source);
    //     }
    //     Ok(slot)
    // }
    //
    // /// The slot whose path is `path`, by the sorted digest index.
    // pub(in crate::rust::interpreter::accounting::native_runtime) fn lookup_slot(
    //     &self,
    //     path: &CausalPath,
    // ) -> Result<usize, NativeReplayError> {
    //     let key = PathKey::of(path);
    //     let position = self
    //         .inner
    //         .slot_index
    //         .binary_search_by(|(candidate, _)| candidate.cmp(&key))
    //         .map_err(|_| NativeReplayError::Context)?;
    //     Ok(self.inner.slot_index[position].1 as usize)
    // }

    pub fn begin_boundary(&self) -> Result<NativeReplayBoundary, NativeReplayError> {
        let mut state = self.inner.state.lock().expect("native replay state");
        // Added by DR-132 (D2-B): no boundary opens while an evaluation is
        // armed, so a boundary cannot hide readiness from the stall rule.
        if self.inner.progress.armed() {
            return Err(NativeReplayError::Busy);
        }
        state.begin_boundary()?;
        Ok(NativeReplayBoundary {
            replay: self.clone(),
        })
    }

    pub fn checkpoint(&self) -> Result<NativeReplayCheckpoint, NativeReplayError> {
        Ok(self.begin_boundary()?.checkpoint())
    }

    pub fn restore(&self, token: &NativeReplayCheckpoint) -> Result<(), NativeReplayError> {
        self.begin_boundary()?.prepare_restore(token)?.publish();
        Ok(())
    }

    pub fn close(&self) -> Result<(), NativeReplayError> {
        self.begin_boundary()?.close();
        Ok(())
    }

    pub fn check_complete(&self) -> Result<(), NativeReplayError> {
        // Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1 (c)).
        self.check_firing_verdicts()?;
        // Added by the ca-canary merge of 2026-12-01 (DR-139 item 15, amended).
        self.check_unrecorded()?;
        let state = self.inner.state.lock().expect("native replay state");
        state.check_complete().map_err(Into::into)
    }
}

impl NativeReplayReservation {
    pub fn authenticate_footprint<C: Serialize>(
        &mut self,
        channels: &[C],
        joins: &[Vec<C>],
    ) -> Result<(), NativeReplayError> {
        if self.stage != ObservationStage::Footprint {
            return Err(NativeReplayError::Stage);
        }
        let actual = locked_footprint(channels, joins)?;
        let expected = &self.operation().footprint;
        if actual.as_slice() != expected.as_ref() {
            return Err(NativeReplayError::Footprint);
        }
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
        // the binds k of the row, as play's start computes them (N2).
        self.binds = match &self.operation().source {
            NativeOperationSource::Consume(consume) => consume.channels.len(),
            NativeOperationSource::Produce(_) => joins.iter().map(Vec::len).max().unwrap_or(0),
        };
        self.stage = ObservationStage::Introduction;
        Ok(())
    }

    pub fn observe_introduction(
        &mut self,
        observation: &ByteObservation,
    ) -> Result<NativeBudgetReplayDecision, NativeReplayError> {
        if self.stage != ObservationStage::Introduction {
            return Err(NativeReplayError::Stage);
        }
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format F7): a row without its introduction has no recorded counterpart for it. It was:
        // let link = self.operation().introduction;
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step
        // 5a): the recorded limit refused the introduction of a truncated row
        // (`refuse_introduction`). It was:
        // let link = self
        //     .operation()
        //     .introduction
        //     .ok_or(NativeReplayError::Stage)?;
        // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S4): the live run of a deferred
        // operation carries the mark of its deferral row exactly when its row names that row.
        match (self.operation().introduction, take_precharged()) {
            (Some(NativeObservationLink::Precharged(deferral)), Some(marked))
                if deferral == marked => {}
            (Some(NativeObservationLink::Precharged(_)), _) | (_, Some(_)) => {
                return Err(NativeReplayError::Deferral);
            }
            (_, None) => {}
        }
        let link = match self.operation().introduction {
            Some(link) => link,
            None if self.limit_truncated() => return self.refuse_introduction(observation),
            None => return Err(NativeReplayError::Stage),
        };
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step
        // 5a): a truncated row whose COMM source the limit refused also reaches its COMM stage.
        // It was:
        // let next = if self.operation().comm.is_some() {
        let next = if self.operation().comm.is_some() || self.refuses_comm_source() {
            ObservationStage::Comm
        } else {
            ObservationStage::Complete
        };
        self.observe(link, observation, next)
    }

    pub fn observe_comm(
        &mut self,
        source: &COMM,
        observation: &ByteObservation,
    ) -> Result<NativeBudgetReplayDecision, NativeReplayError> {
        self.authenticate_comm_source(source)?;
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format F7): a source-only COMM has no recorded counterpart for its attempt. It was:
        // let link = self
        //     .operation()
        //     .comm
        //     .as_ref()
        //     .ok_or(NativeReplayError::Stage)?
        //     .observation;
        let link = self
            .operation()
            .comm
            .as_ref()
            .and_then(|comm| comm.observation)
            .ok_or(NativeReplayError::Stage)?;
        self.observe(link, observation, ObservationStage::Complete)
    }

    fn authenticate_comm_source(&self, source: &COMM) -> Result<(), NativeReplayError> {
        if self.stage != ObservationStage::Comm {
            return Err(NativeReplayError::Stage);
        }
        let expected = self
            .operation()
            .comm
            .as_ref()
            .ok_or(NativeReplayError::Stage)?;
        if !expected.source.matches(source) {
            return Err(NativeReplayError::CommSource);
        }
        Ok(())
    }

    fn observe(
        &mut self,
        link: NativeObservationLink,
        observation: &ByteObservation,
        next: ObservationStage,
    ) -> Result<NativeBudgetReplayDecision, NativeReplayError> {
        let journal = &self.replay.inner.trace.journal;
        // Changed by the ca-canary merge of 2026-11-25 (DR-140; step 6; S4): a run row resolves the
        // introduction of its deferral row and costs nothing, as a retry. It was:
        // let (index, retry) = match link {
        //     NativeObservationLink::Attempt(index) => (index, false),
        //     NativeObservationLink::Retry(index) => {
        //         (journal.recording.retries[index].accepted_attempt, true)
        //     }
        // };
        let (index, retry) = match link {
            NativeObservationLink::Attempt(index) => (index, false),
            NativeObservationLink::Retry(index) => {
                (journal.recording.retries[index].accepted_attempt, true)
            }
            NativeObservationLink::Precharged(deferral) => {
                match journal
                    .operations
                    .get(deferral)
                    .and_then(|row| row.introduction)
                {
                    Some(NativeObservationLink::Attempt(index)) => (index, true),
                    Some(NativeObservationLink::Retry(index)) => {
                        (journal.recording.retries[index].accepted_attempt, true)
                    }
                    Some(NativeObservationLink::Precharged(_)) | None => {
                        return Err(NativeReplayError::Deferral);
                    }
                }
            }
        };
        let decision = journal.budget.authenticate(index, observation)?;
        // Changed by G3 (DR-135, S4): a retry links a granted attempt, so it
        // is never owner-refused either.
        // (NativeBudgetReplayDecision::Denied, true) => {
        let decision = match (decision, retry) {
            (NativeBudgetReplayDecision::Accepted { .. }, true) => {
                NativeBudgetReplayDecision::Accepted { usage: 0 }
            }
            (
                NativeBudgetReplayDecision::Denied | NativeBudgetReplayDecision::OwnerRefused,
                true,
            ) => return Err(NativeBudgetTraceError::Decision.into()),
            (decision, false) => decision,
        };
        if self.replay.inner.authority.is_some() {
            let stage = match self.stage {
                ObservationStage::Introduction => 0,
                ObservationStage::Comm => 1,
                _ => return Err(NativeReplayError::Stage),
            };
            self.authority_observations[stage] = Some(ReplayAuthorityObservation {
                observation: Arc::clone(&journal.recording.attempts[index].observation),
                granted: matches!(decision, NativeBudgetReplayDecision::Accepted { .. }),
                retry,
                // Added by G3 (DR-135, S6, SA5).
                owner_refused: matches!(decision, NativeBudgetReplayDecision::OwnerRefused),
            });
        }
        // Changed by G3 (DR-135, S4): an owner refusal uses no budget (R8).
        // NativeBudgetReplayDecision::Denied => 0,
        let usage = match decision {
            NativeBudgetReplayDecision::Accepted { usage } => usage,
            NativeBudgetReplayDecision::Denied | NativeBudgetReplayDecision::OwnerRefused => 0,
        };
        self.usage = self
            .usage
            .checked_add(usage)
            .filter(|usage| *usage <= journal.total())
            .ok_or(NativeBudgetTraceError::Usage)?;
        // Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1 (a)
        // and (c)): an attempt runs in the firing scope that its recorded flag names, and a granted
        // charge that owner purses pay steps the live scope as the fold stepped it. A retry and the
        // run of a deferred operation charge nothing.
        if !retry {
            self.step_scope(index)?;
        }
        // Added by the ca-canary merge of 2026-11-28 (DR-140 item 8; step 6; R3-8; request R6 of
        // S6): the recorded link of a granted COMM names the firing scope that its continuation
        // opens, as in play.
        if let (ObservationStage::Comm, NativeBudgetReplayDecision::Accepted { .. }) =
            (&self.stage, &decision)
        {
            crate::rust::interpreter::accounting::firing::note_fired_comm(link);
        }
        self.stage = next;
        Ok(decision)
    }

    /// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1 (a)
    /// and (c)): the live firing scope of the attempt `index` has the id that its recorded scope
    /// flag gives, or the attempt is `Scope`. When the fold stepped the firing with the attempt,
    /// the live scope takes the same step (`FiringScope::charge`, or `exhaust` when the holds
    /// cannot cover the charge), and the operation receives the fold's verdict: a rejected step
    /// fails it with `FiringExhausted` (`scope_verdict`). The live step's own result is not used:
    /// at the finish of the firing, the live verdict must equal the fold's (`FiringVerdict`).
    fn step_scope(&self, index: usize) -> Result<(), NativeReplayError> {
        let trace = &self.replay.inner.trace;
        let flag = trace
            .journal
            .recording
            .attempts
            .get(index)
            .ok_or(NativeReplayError::Stage)?
            .scope;
        let live = firing::current();
        if live.as_ref().and_then(|scope| scope.id()) != flag {
            return Err(NativeReplayError::Scope);
        }
        let step = trace
            .journal()
            .budget_evidence()
            .owner()
            .and_then(|fold| fold.scope_step(index));
        let (Some(scope), Some(step)) = (live.as_deref(), step) else {
            return Ok(());
        };
        match step.pending() {
            Some((purses, pending)) => match scope.owner_charge(&purses, step.usage, 0, pending) {
                Ok(()) | Err(InterpreterError::FiringExhausted) => {}
                Err(error) => return Err(error.into()),
            },
            None => scope.exhaust(),
        }
        if !step.accepted {
            note_scope_rejection();
        }
        Ok(())
    }

    pub fn slot(&self) -> usize { self.slot }

    pub fn operation(&self) -> &NativeOperationRecord {
        self.replay
            .inner
            .trace
            .operation(self.slot)
            .expect("reserved native replay slot")
    }

    pub fn expected_outcome(&self) -> NativeReplayOutcome {
        let row = self.operation();
        match row.completion {
            RSpaceOperationCompletion::Stored => NativeReplayOutcome::Stored,
            RSpaceOperationCompletion::Matched => NativeReplayOutcome::Matched,
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step
            // 5a): a row that the recorded limit truncated is refused at its missing stage (F7).
            RSpaceOperationCompletion::Rejected if self.limit_truncated() => {
                NativeReplayOutcome::LimitRefused
            }
            RSpaceOperationCompletion::Rejected if row.comm.is_some() => {
                NativeReplayOutcome::DeniedComm
            }
            // Added by G3 (DR-135, S6): a row whose introduction its owner
            // could not pay stores nothing and is skipped (R8).
            RSpaceOperationCompletion::Rejected if self.introduction_owner_refused() => {
                NativeReplayOutcome::SkippedIntroduction
            }
            RSpaceOperationCompletion::Rejected => NativeReplayOutcome::DeniedIntroduction,
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5;
            // recording format F6): a native-store row stores nothing.
            RSpaceOperationCompletion::NativeStored => NativeReplayOutcome::NativeStored,
            // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S3).
            RSpaceOperationCompletion::Deferred { .. } => NativeReplayOutcome::Deferred,
        }
    }

    /// Added by G3 (DR-135, S6): whether the owner of the row's introduction
    /// could not pay (R8). A retry links a granted attempt, so it never is.
    fn introduction_owner_refused(&self) -> bool {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format F7): an absent introduction was not refused by its owner. It was:
        // match self.operation().introduction {
        //     NativeObservationLink::Attempt(index) => self
        match self.operation().introduction {
            Some(NativeObservationLink::Attempt(index)) => self
                .replay
                .inner
                .trace
                .journal
                .recording
                .attempts
                .get(index)
                .is_some_and(|attempt| attempt.owner_refused),
            // NativeObservationLink::Retry(_) => false,
            // Changed by the ca-canary merge of 2026-11-25 (DR-140; step 6; S4): a run row's link names
            // a granted introduction too. It was:
            // Some(NativeObservationLink::Retry(_)) | None => false,
            Some(NativeObservationLink::Retry(_) | NativeObservationLink::Precharged(_)) | None => {
                false
            }
        }
    }

    pub fn prepare_completion(
        mut self,
        outcome: NativeReplayOutcome,
    ) -> Result<NativeReplayPublication, NativeReplayError> {
        if outcome != self.expected_outcome() {
            return Err(NativeReplayError::Outcome);
        }
        if self.stage != ObservationStage::Complete {
            return Err(NativeReplayError::Stage);
        }
        // Added by G3 (DR-135, S6): every refused COMM of the row was found
        // and verified (R7).
        if self.verified_refusals != self.operation().refusals.len() {
            return Err(NativeReplayError::Refusal);
        }
        let authority = self
            .replay
            .inner
            .authority
            .as_ref()
            .map(|binding| binding.prepare(std::mem::take(&mut self.authority_observations)))
            .transpose()?;
        Ok(NativeReplayPublication {
            reservation: self,
            authority,
        })
    }
}

impl Drop for NativeReplayReservation {
    fn drop(&mut self) {
        if self.active {
            let mut state = self
                .replay
                .inner
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state.cancel(self.slot, self.serial);
            // Changed by DR-132 (D2-B): the cancel ends as a change.
            // drop(state);
            // self.replay.inner.changed.notify_waiters();
            self.replay.changed(state);
        }
    }
}

impl NativeReplayPublication {
    pub fn publish(mut self) { self.publish_in_place(); }

    fn publish_in_place(&mut self) {
        let ticket = &mut self.reservation;
        assert!(ticket.active, "native replay publication already completed");
        if let Some(authority) = &mut self.authority {
            authority.publish();
        }
        let mut state = ticket
            .replay
            .inner
            .state
            .lock()
            .expect("native replay state");
        state.publish(ticket.slot, ticket.serial, ticket.usage);
        ticket.active = false;
        // Changed by DR-132 (D2-B): the publish ends as a change.
        // drop(state);
        // ticket.replay.inner.changed.notify_waiters();
        ticket.replay.changed(state);
    }
}

impl NativeReplayBoundary {
    pub fn completed_usage(&self) -> Result<u64, NativeReplayError> {
        self.replay
            .inner
            .state
            .lock()
            .expect("native replay state")
            .completed_usage_at_boundary()
            .map_err(Into::into)
    }

    pub fn check_complete(&self) -> Result<(), NativeReplayError> {
        // Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1 (c)).
        self.replay.check_firing_verdicts()?;
        // Added by the ca-canary merge of 2026-12-01 (DR-139 item 15, amended).
        self.replay.check_unrecorded()?;
        self.replay
            .inner
            .state
            .lock()
            .expect("native replay state")
            .check_complete_at_boundary()
            .map_err(Into::into)
    }

    pub fn checkpoint(&self) -> NativeReplayCheckpoint {
        let state = self.replay.inner.state.lock().expect("native replay state");
        let (cursor, serial) = state.checkpoint();
        NativeReplayCheckpoint {
            identity: Arc::clone(&self.replay.inner.identity),
            cursor,
            serial,
        }
    }

    pub fn prepare_restore(
        self,
        token: &NativeReplayCheckpoint,
    ) -> Result<NativeReplayRestore, NativeReplayError> {
        {
            let state = self.replay.inner.state.lock().expect("native replay state");
            if !Arc::ptr_eq(&token.identity, &self.replay.inner.identity) {
                return Err(NativeReplayError::Checkpoint);
            }
            state.validate_restore(token.cursor, token.serial)?;
        }
        Ok(NativeReplayRestore {
            boundary: self,
            cursor: token.cursor,
        })
    }

    pub fn close(self) {
        self.replay
            .inner
            .state
            .lock()
            .expect("native replay state")
            .close();
    }
}

impl Drop for NativeReplayBoundary {
    // Changed by DR-132 (D2-B): the end of a boundary ends as a change.
    // fn drop(&mut self) {
    //     self.replay
    //         .inner
    //         .state
    //         .lock()
    //         .expect("native replay state")
    //         .end_boundary();
    //     self.replay.inner.changed.notify_waiters();
    // }
    fn drop(&mut self) {
        let mut state = self.replay.inner.state.lock().expect("native replay state");
        state.end_boundary();
        self.replay.changed(state);
    }
}

impl NativeReplayRestore {
    pub fn publish(self) {
        let mut state = self
            .boundary
            .replay
            .inner
            .state
            .lock()
            .expect("native replay state");
        state.restore(self.cursor);
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    proptest! {
        #[test]
        fn reverse_path_walk_preserves_forward_lexicographic_order(
            actual in prop::collection::vec((any::<u64>(), any::<u64>()), 0..128),
            expected in prop::collection::vec((any::<u64>(), any::<u64>()), 0..128),
        ) {
            prop_assert_eq!(compare_path(&CausalPath::from(actual.clone()), &expected), actual.cmp(&expected));
        }
    }
}
