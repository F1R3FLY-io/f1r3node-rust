//! Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a): the
//! replay checks of a recorded evidence limit (revision 2 of the recording-format design, section
//! 4, rows 2, 3, 5 and 7; step5-design, step 5a).
//!
//! ```text
//! check 2    base + used <= limits, with used recomputed from the record (M5)
//! limit None an operation with no row fails with `Source` (`Unavailable`, `Deferral`) and marks
//!            the replay; the completion check then fails (`Unrecorded`)
//! limit e    an operation with no row, or a stage with no recorded counterpart, is refused at
//!            once with `RecordingLimitExceeded`, without a stall (rows 5 and 7)
//! check 3    e is met and does not fit:
//!              Start       after the drain, with the channels of the refused start, the joins
//!                          read after the drain and the last recorded row on each channel
//!              Attempt     the forced pick's observation is unpreparable, or A_t does not fit
//!              CommSource  some admissible candidate exists, and B(k) does not fit
//!              Refusal     (a) and (b) of the owner refusal hold, and O does not fit
//! ```
//!
//! A row-named event is met when its row completes, because a truncated row completes only
//! through its refused stage, which runs the check of the event. Every failed check is `Limit`
//! (Differs) and invalidates the replay.
//!
//! Changed by the ca-canary merge of 2026-12-01 (DR-139 item 15, amended): the row `limit None`
//! of the table. It was:
//! "limit None an operation with no row fails with `Source`, as before".

use std::sync::{Arc, PoisonError};

use models::rhoapi::{ListParWithRandom, Par, TaggedContinuation};
use rspace_plus_plus::rspace::internal::ConsumeCandidate;

use super::*;
use crate::rust::interpreter::accounting::authority::ResidueContext;
// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1 (d) and
// Point 2 (b)): the flag of the live firing scope and the completion of a deferral row.
use crate::rust::interpreter::accounting::firing;
use crate::rust::interpreter::accounting::firing::FiringPlan;
use crate::rust::interpreter::accounting::native_phlo_rules::{
    NativeAttemptStage, NativePhloChargePreparer, NativePhloRegionLimits,
};
// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S3).
use crate::rust::interpreter::accounting::native_runtime::deferred_start_digest;
// Added by the ca-canary merge of 2026-11-28 (ruling 1 of 10:32 UTC; step 6; S4).
use crate::rust::interpreter::accounting::native_runtime::evidence::precharged_link_use;
use crate::rust::interpreter::accounting::native_runtime::evidence::{
    attempt_use, deferred_completion_use, recorded_use, retry_use, start_use,
};
// Added by the ca-canary merge of 2026-11-28 (coordinator 12:45 UTC, item 1; step 5; S5a, round 3
// arbitration F1): the potential parts of an attempt.
use crate::rust::interpreter::accounting::native_runtime::evidence::{
    potential_use, RegionBindings,
};
use crate::rust::interpreter::accounting::native_runtime::{
    comm_source_bound, owner_charge_with_extras, prepare_or_unpreparable, EvidenceUse, PathId,
    Prepared, RecordedFiring, RefusedEvent, REFUSAL_OVERHEAD_BOUND,
};
use crate::rust::interpreter::accounting::observation_construction;
use crate::rust::interpreter::accounting::owner_funding::{OwnerFundingBinding, OwnerPurseSet};

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a): the
/// evidence terms of a replay bound to a runtime: the limits and the base of its configuration,
/// the evidence that replay recomputes from the record, and the meter that prepares the live
/// observation of a named event.
pub(super) struct ReplayEvidenceTerms {
    limits: EvidenceUse,
    base: EvidenceUse,
    used: EvidenceUse,
    preparer: NativePhloChargePreparer,
    regions: NativePhloRegionLimits,
    // Added by the ca-canary merge of 2026-11-28 (coordinator 12:45 UTC, item 1; step 5; S5a,
    // F1): the owner binding of the configuration, whose client regions bind purses, and the
    // regions that the record binds.
    owner: Option<Arc<OwnerFundingBinding>>,
    bindings: RegionBindings,
}

impl ReplayEvidenceTerms {
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
    /// the terms of the configuration of `budget`, before check 2.
    pub(super) fn read(budget: &RuntimeBudget) -> Result<Self, NativeReplayError> {
        let (limits, base) = budget
            .native_evidence_terms()
            .ok_or(NativeReplayError::Limit)?;
        let (preparer, regions) = budget
            .native_owner_meter()
            .ok_or(NativeReplayError::Limit)?;
        Ok(Self {
            limits,
            base,
            used: EvidenceUse::default(),
            preparer,
            regions,
            // Added by the ca-canary merge of 2026-11-28 (coordinator 12:45 UTC, item 1; step 5;
            // S5a, F1).
            owner: budget.owner_binding(),
            bindings: RegionBindings::default(),
        })
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
    /// check 2: `used`, recomputed from the record at the actual cost of each event (M5), with the
    /// base is within the limits.
    pub(super) fn check(
        mut self,
        trace: &CheckedNativeOperationTrace,
    ) -> Result<Self, NativeReplayError> {
        let journal = &trace.journal;
        // Changed by the ca-canary merge of 2026-11-28 (coordinator 12:45 UTC, item 1; step 5; S5a,
        // F1): the sum counts the potential parts of the granted attempts, and keeps the regions
        // that the record binds. It was:
        // self.used = recorded_use(&journal.recording, &journal.operations)
        //     .ok_or(NativeReplayError::Limit)?;
        let (used, bindings) = recorded_use(
            &journal.recording,
            &journal.operations,
            self.owner.as_deref(),
        )
        .ok_or(NativeReplayError::Limit)?;
        self.used = used;
        self.bindings = bindings;
        match self.base.checked_add(&self.used) {
            Some(total) if total.fits(&self.limits) => Ok(self),
            Some(_) | None => Err(NativeReplayError::Limit),
        }
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
    /// whether an event of cost `cost` fits after the recorded events, as play's admission tests
    /// it. Nothing is recorded after the refused event, so the recorded `used` is play's `used`
    /// when it tested the event.
    fn fits(&self, cost: &EvidenceUse) -> bool {
        self.base
            .checked_add(&self.used)
            .is_some_and(|used| used.admits(cost, &self.limits))
    }
}

fn source_digest(source: &NativeOperationSource) -> [u8; 32] {
    match source {
        NativeOperationSource::Produce(produce) => produce.hash,
        NativeOperationSource::Consume(consume) => consume.hash,
    }
}

fn introduction_stage(source: &NativeOperationSource) -> NativeAttemptStage {
    match source {
        NativeOperationSource::Produce(_) => NativeAttemptStage::ProduceIntroduction,
        NativeOperationSource::Consume(_) => NativeAttemptStage::ConsumeIntroduction,
    }
}

fn persistent(source: &NativeOperationSource) -> bool {
    match source {
        NativeOperationSource::Produce(produce) => produce.persistent,
        NativeOperationSource::Consume(consume) => consume.persistent,
    }
}

fn construction_error(error: impl std::fmt::Display) -> NativeReplayError {
    NativeReplayError::Construction(error.to_string())
}

impl NativeOperationReplay {
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
    /// the error of a live operation that has no available row. Under a recorded limit, replay
    /// refuses it at once with `RecordingLimitExceeded`, as play refused it, and no stall applies.
    /// A refused start with the source of a named `Start` meets that event.
    pub(super) fn unrecorded(
        &self,
        live: &NativeOperationSource,
        error: NativeReplayError,
    ) -> NativeReplayError {
        match self.inner.trace.journal.recording.limit {
            // Changed by the ca-canary merge of 2026-12-01 (DR-139 item 15, amended): without a
            // recorded limit, the live operation without a row marks the replay, so that the
            // completion checks fail (`Unrecorded`). It was:
            // None => error,
            None => {
                self.inner.unrecorded.store(true, AtomicOrdering::Release);
                error
            }
            Some(RefusedEvent::Start { source }) => {
                if source_digest(live) == source {
                    // Changed by the ca-canary merge of 2026-11-28 (ruling 1 of 10:32 UTC; step 6;
                    // S4): the refused start keeps whether it ran a deferred operation. It was:
                    // .get_or_insert_with(|| live.clone());
                    self.inner
                        .refused_start
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .get_or_insert_with(|| (live.clone(), precharged_mark().is_some()));
                }
                NativeReplayError::Interpreter(InterpreterError::RecordingLimitExceeded)
            }
            Some(
                RefusedEvent::Attempt { .. }
                | RefusedEvent::Refusal { .. }
                | RefusedEvent::CommSource { .. },
            ) => NativeReplayError::Interpreter(InterpreterError::RecordingLimitExceeded),
        }
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S3): `unrecorded` for a live
    /// deferral, whose start is named under the deferred-start domain. Without a limit no deferral
    /// row matching it is `Deferral`.
    /// Added by the ca-canary merge of 2026-12-01 (DR-139 item 15, amended): that `Deferral` also
    /// marks the replay; the completion check then fails (`Unrecorded`).
    pub(super) fn unrecorded_deferral(&self, live: &NativeOperationSource) -> NativeReplayError {
        match self.inner.trace.journal.recording.limit {
            // Changed by the ca-canary merge of 2026-12-01 (DR-139 item 15, amended): without a
            // recorded limit, the live deferral without a row marks the replay, so that the
            // completion checks fail (`Unrecorded`). It was:
            // None => NativeReplayError::Deferral,
            None => {
                self.inner.unrecorded.store(true, AtomicOrdering::Release);
                NativeReplayError::Deferral
            }
            Some(RefusedEvent::Start { source }) => {
                if deferred_start_digest(&source_digest(live)) == source {
                    // Changed by the ca-canary merge of 2026-11-28 (ruling 1 of 10:32 UTC; step 6;
                    // S4): a deferral row is no run of a deferred operation. It was:
                    // .get_or_insert_with(|| live.clone());
                    self.inner
                        .refused_start
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .get_or_insert_with(|| (live.clone(), false));
                }
                NativeReplayError::Interpreter(InterpreterError::RecordingLimitExceeded)
            }
            Some(
                RefusedEvent::Attempt { .. }
                | RefusedEvent::Refusal { .. }
                | RefusedEvent::CommSource { .. },
            ) => NativeReplayError::Interpreter(InterpreterError::RecordingLimitExceeded),
        }
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S3): whether a live deferral met
    /// the named start.
    pub(crate) fn refused_deferral(&self) -> bool {
        self.inner
            .refused_start
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            // Changed by the ca-canary merge of 2026-11-28 (ruling 1 of 10:32 UTC; step 6; S4). It
            // was:
            // .is_some_and(|live| self.names_deferred_start(live))
            .is_some_and(|(live, _)| self.names_deferred_start(live))
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S3): whether the refused event
    /// is the start of a deferral of the live `source`.
    pub(crate) fn names_deferred_start(&self, source: &NativeOperationSource) -> bool {
        self.named_start() == Some(deferred_start_digest(&source_digest(source)))
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
    /// the source digest of the refused event, when it is a `Start`.
    pub(super) fn named_start(&self) -> Option<[u8; 32]> {
        match self.inner.trace.journal.recording.limit {
            Some(RefusedEvent::Start { source }) => Some(source),
            Some(
                RefusedEvent::Attempt { .. }
                | RefusedEvent::Refusal { .. }
                | RefusedEvent::CommSource { .. },
            )
            | None => None,
        }
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
    /// check 3 for a named `Start`, after the evaluation drains: a refused start met it, and the
    /// start does not fit with the footprint `footprint` (the channels of the refused start and
    /// the joins that the session holds after the drain, sorted and unique) and one predecessor
    /// edge to each distinct last recorded row on a footprint channel. Nothing is recorded after
    /// the refused event, and the joins of a channel change only under its lock, so these are the
    /// footprint and the edges of play's start (design :109-118). A failed check invalidates the
    /// replay.
    pub(super) fn check_refused_start(
        &self,
        footprint: &[Arc<[u8]>],
    ) -> Result<(), NativeReplayError> {
        match self.refused_start_fits(footprint) {
            Ok(false) => Ok(()),
            Ok(true) | Err(_) => {
                self.invalidate();
                Err(NativeReplayError::Limit)
            }
        }
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
    /// whether the refused start that met the named `Start` fits.
    fn refused_start_fits(&self, footprint: &[Arc<[u8]>]) -> Result<bool, NativeReplayError> {
        let terms = self
            .inner
            .evidence
            .as_ref()
            .ok_or(NativeReplayError::Limit)?;
        // Changed by the ca-canary merge of 2026-11-28 (ruling 1 of 10:32 UTC; step 6; S4): with
        // whether the refused start ran a deferred operation. It was:
        // let source = self
        let (source, precharged) = self
            .inner
            .refused_start
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .ok_or(NativeReplayError::Limit)?;
        let mut last = vec![None; footprint.len()];
        for (index, row) in self.inner.trace.journal.operations.iter().enumerate() {
            for channel in row.footprint.iter() {
                if let Ok(position) = footprint.binary_search(channel) {
                    last[position] = Some(index);
                }
            }
        }
        let mut predecessors = Vec::with_capacity(footprint.len());
        predecessors.extend(last.into_iter().flatten());
        predecessors.sort_unstable();
        predecessors.dedup();
        // Changed by the ca-canary merge of 2026-11-28 (ruling 1 of 10:32 UTC; step 6; S4): the
        // start of the run of a deferred operation also counts the index of its introduction tag
        // 3, as play's start does. It was:
        // Ok(terms.fits(&start_use(&source, footprint, predecessors.len())))
        let start = match precharged {
            true => start_use(&source, footprint, predecessors.len())
                .checked_add(&precharged_link_use())
                .unwrap_or(EvidenceUse::UNBOUNDED),
            false => start_use(&source, footprint, predecessors.len()),
        };
        Ok(terms.fits(&start))
    }
}

impl NativeReplayReservation {
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
    /// whether the recorded limit truncated the row (recording format F7), so that replay refuses
    /// its missing stage (row 5).
    pub(super) fn limit_truncated(&self) -> bool {
        let recording = &self.replay.inner.trace.journal.recording;
        let row = self.operation();
        recording.limit.is_some()
            && matches!(row.completion, RSpaceOperationCompletion::Rejected)
            && super::super::super::is_truncated(row, recording)
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
    /// whether the recorded limit refused the COMM source of the row after its granted
    /// introduction.
    pub(super) fn refuses_comm_source(&self) -> bool {
        self.operation().comm.is_none() && self.limit_truncated()
    }

    fn journal_row(&self) -> usize {
        self.replay
            .inner
            .trace
            .journal_index(self.slot)
            .expect("reserved native replay slot")
    }

    fn names(&self, event: RefusedEvent) -> bool {
        self.replay.inner.trace.journal.recording.limit == Some(event)
    }

    fn terms(&self) -> Result<&ReplayEvidenceTerms, NativeReplayError> {
        self.replay
            .inner
            .evidence
            .as_ref()
            .ok_or(NativeReplayError::Limit)
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
    /// ends the check of a named event: an event that fits, or a check that cannot be made, is
    /// `Limit`, and the replay is invalidated.
    fn named_check(&self, fits: Result<bool, NativeReplayError>) -> Result<(), NativeReplayError> {
        match fits {
            Ok(false) => Ok(()),
            Ok(true) | Err(_) => {
                self.replay.invalidate();
                Err(NativeReplayError::Limit)
            }
        }
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
    /// the introduction of a row that the recorded limit truncated before it. When the limit
    /// names it, its live observation is unpreparable or does not fit. Play recorded no attempt
    /// for it, so the authority adds no event. The stage ends, and the ticket reports the refusal.
    pub(super) fn refuse_introduction(
        &mut self,
        observation: &ByteObservation,
    ) -> Result<NativeBudgetReplayDecision, NativeReplayError> {
        let stage = introduction_stage(&self.operation().source);
        if self.names(RefusedEvent::Attempt {
            row: self.journal_row(),
            stage,
        }) {
            let observation = Arc::new(observation.clone());
            let retryable = persistent(&self.operation().source);
            let fits = self.attempt_fits(stage, &observation, retryable, &[], None, None);
            self.named_check(fits)?;
        }
        self.stage = ObservationStage::Complete;
        Err(NativeReplayError::LimitRefused)
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
    /// the COMM stage of a row that the recorded limit truncated there. A source-only COMM
    /// authenticates its recorded source, which forced the live pick (row 7). A row without its
    /// COMM reached the stage through an admissible candidate, which the Stored-check walk found.
    /// When the limit names the stage, check 3 runs: `CommSource` at B(k), `Attempt` with the
    /// forced tuple, and `Refusal` with (a) and (b) and then O. The stage ends, and the ticket
    /// reports the refusal.
    pub(super) fn refuse_comm(
        &mut self,
        source: &COMM,
        continuation: &TaggedContinuation,
        persistent: bool,
        data: &[ConsumeCandidate<Par, ListParWithRandom>],
    ) -> Result<NativeBudgetReplayDecision, NativeReplayError> {
        let row = self.journal_row();
        match self.operation().comm.is_some() {
            false => {
                if self.stage != ObservationStage::Comm {
                    return Err(NativeReplayError::Stage);
                }
                if self.names(RefusedEvent::CommSource { row }) {
                    let bound = comm_source_bound(self.binds);
                    let fits = self.terms().map(|terms| terms.fits(&bound));
                    self.named_check(fits)?;
                }
            }
            true => {
                self.authenticate_comm_source(source)?;
                if self.names(RefusedEvent::Attempt {
                    row,
                    stage: NativeAttemptStage::Comm,
                }) {
                    let fits = self.comm_attempt_fits(source, continuation, persistent, data);
                    self.named_check(fits)?;
                } else if self.names(RefusedEvent::Refusal { row }) {
                    let fits = self.refusal_fits(source, continuation, persistent, data);
                    self.named_check(fits)?;
                }
            }
        }
        self.stage = ObservationStage::Complete;
        Err(NativeReplayError::LimitRefused)
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
    /// whether the refused COMM attempt of the forced tuple fits. With owner funding, a failed
    /// construction step makes it unpreparable (H1). Without it, play's construction errors are
    /// errors, so they never justify a refusal.
    fn comm_attempt_fits(
        &self,
        source: &COMM,
        continuation: &TaggedContinuation,
        persistent: bool,
        data: &[ConsumeCandidate<Par, ListParWithRandom>],
    ) -> Result<bool, NativeReplayError> {
        if self.replay.inner.owners.is_some() {
            let Some((observation, extras)) =
                self.owned_comm_preparation(source, continuation, persistent, data)?
            else {
                return Ok(false);
            };
            return self.attempt_fits(
                NativeAttemptStage::Comm,
                &observation,
                true,
                &extras.restorations,
                extras.transferee,
                extras.firing.as_ref(),
            );
        }
        let residue = match self.replay.inner.authority.as_ref() {
            Some(binding) => binding
                .residue_context()
                .map_err(NativeReplayError::Interpreter)?,
            None => ResidueContext::system(),
        };
        let mut matched = Vec::with_capacity(data.len());
        matched.extend(
            data.iter()
                .map(|candidate| (&candidate.datum.a, candidate.datum.persist)),
        );
        let observed =
            observation_construction::comm(source, continuation, persistent, &matched, &residue)
                .map_err(construction_error)?;
        crate::rust::interpreter::accounting::native_authority_demand_from_canonical(
            &observed.authority,
        )?;
        let observation = Arc::new(observed.into_native().map_err(construction_error)?);
        self.attempt_fits(
            NativeAttemptStage::Comm,
            &observation,
            true,
            &[],
            None,
            None,
        )
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
    /// whether the named refusal fits: (a) and (b) of the owner refusal hold for the forced tuple,
    /// and then O is tested.
    fn refusal_fits(
        &self,
        source: &COMM,
        continuation: &TaggedContinuation,
        persistent: bool,
        data: &[ConsumeCandidate<Par, ListParWithRandom>],
    ) -> Result<bool, NativeReplayError> {
        self.named_refusal_justified(source, continuation, persistent, data)?;
        Ok(self.terms()?.fits(&REFUSAL_OVERHEAD_BOUND))
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
    /// whether the refused attempt of this row at `stage`, with the live observation
    /// `observation`, fits as play's recorder tests it. An unpreparable event never fits (F5).
    /// Play retries an event that a granted attempt of the same stage already holds (a COMM, or a
    /// persistent introduction, when `retryable`), at the cost of a retry; otherwise the cost is
    /// A_t with the restorations `restorations`.
    fn attempt_fits(
        &self,
        stage: NativeAttemptStage,
        observation: &Arc<ByteObservation>,
        retryable: bool,
        restorations: &[Arc<ByteObservation>],
        transferee: Option<Option<OwnerPurseSet>>,
        firing: Option<&FiringPlan>,
    ) -> Result<bool, NativeReplayError> {
        let terms = self.terms()?;
        let prepared =
            match prepare_or_unpreparable(&terms.preparer, Arc::clone(observation), terms.regions)?
            {
                Prepared::Charge(charge) => Some(charge),
                Prepared::Overflow => None,
                Prepared::Unpreparable => return Ok(false),
            };
        if let (Some(checks), Some(prepared)) =
            (self.replay.inner.owners.as_ref(), prepared.as_ref())
        {
            let owner = owner_charge_with_extras(
                checks.binding(),
                &terms.preparer,
                terms.regions,
                observation,
                prepared,
                transferee,
                restorations,
                firing,
            )?;
            if owner.is_none() {
                return Ok(false);
            }
        }
        let recording = &self.replay.inner.trace.journal.recording;
        let retry = retryable
            && recording.attempts.iter().any(|attempt| {
                attempt.granted
                    && attempt.occurrence.stage == stage
                    && attempt.observation.event_id == observation.event_id
            });
        let field = match firing {
            Some(plan) => match RecordedFiring::of_plan(plan) {
                Some(field) => Some(field),
                None => return Ok(false),
            },
            None => None,
        };
        let path = self.operation().occurrence.path;
        let cost = match retry {
            true => {
                let previous = recording.retries.last().map(|retry| retry.occurrence.path);
                // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution;
                // decision 6): the retry takes the version flag of the replayed recording. It was:
                // retry_use(self.new_segments(path, previous)?, stage, observation)
                retry_use(
                    self.new_segments(path, previous)?,
                    stage,
                    observation,
                    recording.budget_v5,
                )
            }
            false => {
                let previous = recording
                    .attempts
                    .last()
                    .map(|attempt| attempt.occurrence.path);
                // Changed by the ca-canary merge of 2026-11-28 (coordinator 12:45 UTC, item 1;
                // step 5; S5a, F1): the attempt is tested with its potential parts, as play's
                // recorder tests it. It was:
                // attempt_use(
                //     self.new_segments(path, previous)?,
                //     stage,
                //     observation,
                //     restorations,
                //     None,
                //     field.as_ref(),
                // )
                let attempt = attempt_use(
                    self.new_segments(path, previous)?,
                    stage,
                    observation,
                    restorations,
                    // Changed by the ca-canary merge of 2026-11-28 (B2; recording-format revision
                    // 2, Point 1 (d)): the flag of the live firing scope, as play's recorder tests
                    // the attempt. It was:
                    // None,
                    firing::current().and_then(|scope| scope.id()),
                    field.as_ref(),
                    // Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution;
                    // decision 6): the version flag of the replayed recording.
                    recording.budget_v5,
                );
                potential_use(observation, terms.owner.as_deref(), &terms.bindings)
                    .and_then(|potential| attempt.checked_add(&potential.cost))
                    .unwrap_or(EvidenceUse::UNBOUNDED)
            }
        };
        // Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 2
        // (b)): the introduction of a deferral row is tested with the firing index of completion
        // 4, as play's recorder tests it (`deferral_introduction`).
        let cost = match (self.deferral, stage) {
            (
                true,
                NativeAttemptStage::ProduceIntroduction | NativeAttemptStage::ConsumeIntroduction,
            ) => cost
                .checked_add(&deferred_completion_use())
                .unwrap_or(EvidenceUse::UNBOUNDED),
            (true, NativeAttemptStage::Comm) | (false, _) => cost,
        };
        Ok(terms.fits(&cost))
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
    /// the path segments that an occurrence at `path` writes after the occurrence at `previous`,
    /// as play counts them (`evidence::new_segments`).
    fn new_segments(
        &self,
        path: PathId,
        previous: Option<PathId>,
    ) -> Result<u64, NativeReplayError> {
        let shared = match previous {
            Some(previous) => self
                .replay
                .inner
                .trace
                .journal
                .recording
                .paths
                .lcp_depth(path, previous)?,
            None => 0,
        };
        path.depth()
            .checked_sub(shared)
            .map(|segments| u64::try_from(segments).unwrap_or(u64::MAX))
            .ok_or(NativeReplayError::Limit)
    }
}
