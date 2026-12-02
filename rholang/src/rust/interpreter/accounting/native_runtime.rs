use std::sync::Arc;

use rspace_plus_plus::rspace::operation_context;
use shared::rust::u256::U256;

use super::byte_accounting::{ByteCharge, BYTE_COST_SCHEDULE_V1};
use super::byte_receipts::ByteObservation;
// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5): the plan of a firing.
use super::firing::FiringPlan;
// Changed by G3 (DR-135, S4): the meter keeps the owner ledger.
// use super::native_phlo_rules::{
//     NativeBoundSource, NativeBudgetTraceLimits, NativePhloExecutionContract,
//     NativePhloExecutionError, NativePhloReservation, PreparedNativePhloCharge,
// };
// Changed by G3 (DR-135, S6): the owner checks of replay prepare charges.
// use super::native_phlo_rules::{
//     NativeBoundSource, NativeBudgetTraceLimits, NativePhloExecutionContract,
//     NativePhloExecutionError, NativePhloReservation, OwnerReservation, PreparedNativePhloCharge,
// };
use super::native_phlo_rules::{
    NativeBoundSource, NativeBudgetTraceLimits, NativePhloChargePreparer,
    NativePhloExecutionContract, NativePhloExecutionError, NativePhloRegionLimits,
    NativePhloReservation, OwnerReservation, PreparedNativePhloCharge,
};
// Added by G3 (DR-135, S4): the owner charge of an observation.
// Changed by G3 (DR-135, S6): the charge of a COMM with its extras is shared.
// use super::owner_funding::{prepared_owner_charge, OwnerCommExtras};
use super::owner_funding::{
    prepared_owner_charge, OwnerCharge, OwnerCommExtras, OwnerFundingBinding, OwnerPurseSet,
};
// Added by the ca-canary merge of 2026-11-25 (DR-139 items 1, 6 and 17; step 5): the close's
// owner-only mode measures with the genesis schedule and carries the close hold (S7, S7b).
use super::phlo_controls::PhloScheduleBinding;
use super::rev_stack::CloseHolds;
use super::{AuthorityRuntimeState, BillableKind, RuntimeBudget, Token};
use crate::rust::interpreter::errors::InterpreterError;

mod recording;
mod operation_sources;
mod operations;
pub(super) mod index;
mod path_trie;
mod checked_operations;
mod replay_authority;
mod wire;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the evidence limits as
// recorded outcomes.
mod evidence;
pub use checked_operations::{
    CheckedNativeOperationJournal, CheckedNativeOperationTrace, NativeOperationJournalError,
    NativeOperationJournalLimits, NativeOperationReplay, NativeOperationTraceError,
    NativeOperationTraceLimits, NativeReplayAccountingSnapshot, NativeReplayBoundary,
    NativeReplayCheckpoint, NativeReplayError, NativeReplayOutcome, NativeReplayPublication,
    NativeReplayReservation, NativeReplayRestore, NativeRuntimeReplayCheckpoint,
    NativeRuntimeReplaySession,
};
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the evidence limits as
// recorded outcomes.
pub use evidence::{
    comm_source_bound, comm_source_use, EvidenceUse, RefusedEvent, REFUSAL_OVERHEAD_BOUND,
};
pub use operation_sources::{
    NativeCommSource, NativeConsumeSource, NativeOperationSource, NativeProduceSource,
};
// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S3, S4): the start of a deferral row.
pub(crate) use operations::deferred_start_digest;
// Changed by G3 (DR-135, S4): a journal row records its refused COMMs.
// pub use operations::{
//     NativeCommRecord, NativeObservationLink, NativeOperationOccurrence, NativeOperationRecord,
// };
pub use operations::{
    NativeCommRecord, NativeObservationLink, NativeOperationOccurrence, NativeOperationRecord,
    NativeRefusal,
};
pub use path_trie::{NativePathTrie, PathId};
// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; Point 4): the firings that the fold
// derives.
pub use recording::NativeFiringUsage;
// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5): the firing field of a COMM
// attempt.
pub use recording::RecordedFiring;
use recording::{recording_error, NativeBudgetRecorder, NativeObservationPreparation};
pub use recording::{NativeBudgetRecording, NativeBudgetRetry};
pub(crate) use replay_authority::NativeAuthorityCheckpoint;
pub use wire::{
    decode_native_budget_recording, decode_native_operation_journal,
    encode_native_budget_recording, encode_native_operation_journal, NativeRecordingWireLimits,
};

tokio::task_local! {
    static PRECHARGED_RUN: std::cell::Cell<Option<usize>>;
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S4): runs `future`, the run of a
/// deferred operation, under the mark of its deferral row `deferral`. The first introduction of
/// the run takes the mark: it names the deferral row (introduction tag 3) and charges nothing,
/// because the deferral row's granted introduction holds the charge. Play and replay mark the
/// run with the journal index of the same deferral row.
pub fn precharged<F: std::future::Future>(
    deferral: usize,
    future: F,
) -> impl std::future::Future<Output = F::Output> {
    PRECHARGED_RUN.scope(std::cell::Cell::new(Some(deferral)), future)
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S4): takes the mark of the running
/// run of a deferred operation, once.
pub(crate) fn take_precharged() -> Option<usize> {
    PRECHARGED_RUN
        .try_with(std::cell::Cell::take)
        .ok()
        .flatten()
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S4): the mark of the running run
/// of a deferred operation, without taking it.
pub(crate) fn precharged_mark() -> Option<usize> {
    PRECHARGED_RUN.try_with(std::cell::Cell::get).ok().flatten()
}

// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1 (a) and
// (c); revision 1, Point 3).
tokio::task_local! {
    static SCOPE_REJECTED: std::cell::Cell<bool>;
}

/// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1 (a) and
/// (c); revision 1, Point 3): runs `future`, an operation that charges inside a firing scope, and
/// gives its output with whether the scope rejected one of its granted charges. Play's recorder
/// and replay's observation note the rejection after the charge's ticket is published, so the
/// charge's row completes as granted, and the caller fails the operation with `FiringExhausted`.
pub(crate) async fn scope_verdict<F: std::future::Future>(future: F) -> (F::Output, bool) {
    SCOPE_REJECTED
        .scope(std::cell::Cell::new(false), async move {
            let output = future.await;
            (output, SCOPE_REJECTED.with(std::cell::Cell::get))
        })
        .await
}

/// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1 (a) and
/// (c)): notes that the firing scope rejected a granted charge of the running operation. Outside
/// `scope_verdict` it does nothing.
pub(crate) fn note_scope_rejection() {
    let _outside = SCOPE_REJECTED.try_with(|slot| slot.set(true));
}

/// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1 (c)): the
/// verdicts that the fold gives the firings of a replayed run, by the index of the COMM attempt
/// that opened each firing (`true` when it is exhausted), and whether a live firing finished with
/// another verdict.
#[derive(Debug, Default)]
pub(crate) struct ReplayFiringVerdicts {
    exhausted: std::collections::BTreeMap<usize, bool>,
    mismatch: std::sync::atomic::AtomicBool,
}

impl ReplayFiringVerdicts {
    pub(crate) fn new(exhausted: std::collections::BTreeMap<usize, bool>) -> Self {
        Self {
            exhausted,
            mismatch: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// Whether a live firing finished with a verdict that differs from the fold's.
    pub(crate) fn mismatch(&self) -> bool {
        self.mismatch.load(std::sync::atomic::Ordering::Acquire)
    }

    /// Compares the live verdict of the firing that the COMM attempt `firing` opened with the
    /// fold's. A firing that the fold does not list, or another verdict, is a mismatch.
    fn check(&self, firing: usize, exhausted: bool) -> Result<(), InterpreterError> {
        match self.exhausted.get(&firing) {
            Some(expected) if *expected == exhausted => Ok(()),
            _ => {
                self.mismatch
                    .store(true, std::sync::atomic::Ordering::Release);
                Err(recording_error(
                    "native replay firing verdict differs from the fold of its record",
                ))
            }
        }
    }
}

pub struct NativeRuntimeConfig {
    replay_bound: bool,
    reservation: NativePhloReservation,
    limits: NativeBudgetTraceLimits,
    session: [u8; 32],
    generation: Arc<()>,
    recording: NativeBudgetRecorder,
    operations: operations::NativeOperationRecorder,
    /// Added by DR-114: the bytes of external-service replies that play may
    /// record. The default is 0, so a configuration without a room records
    /// no successful reply (fail closed).
    record_room: u64,
    /// Added by DR-114: the reply bytes recorded so far.
    record_used: u64,
    /// Added by G3 (DR-135): the checked actual price of the contract. The
    /// signed consent of the deployment already checked it against every
    /// required owner ceiling (R4). Each region that the run creates carries
    /// it.
    ///
    /// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the price is the U256
    /// actual price of schedule v2 (D1). It was a `u64`.
    price: U256,
    /// Added by G3 (DR-135): the owner funding of the run (R11). None keeps
    /// the behavior of dev.
    owner: Option<Arc<super::owner_funding::OwnerFundingBinding>>,
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 17; step 5): the close hold,
    /// present only in the close's owner-only mode (S7b). Every user REV-out native keeps it.
    close_holds: Option<Arc<dyn CloseHolds>>,
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the start, in the
    /// byte observation log, of the open close observation window (S7).
    close_window: Option<usize>,
    /// Added by the ca-canary merge of 2026-11-25 (DR-140 items 3 and 4; step 6): the signed
    /// phloLimit of the deployment, the limit of its implicit top-level seal (F:365, Decision
    /// 51). The owner-only mode of the close has none.
    signed_firing_limit: Option<u64>,
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the existing
    /// evidence limits of the entry, which play admits each recording event against. The default
    /// takes the attempt and region limits of `limits` when the admission runs; casper sets every
    /// limit with `with_evidence_limits`.
    evidence_limits: Option<EvidenceUse>,
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the evidence of
    /// the recording and the journal outside their events: the headers, the largest refused event
    /// and the owner table.
    evidence_base: EvidenceUse,
    /// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1 (c)):
    /// the fold's firing verdicts of a replayed run, which native replay binds. Play has none.
    firing_verdicts: Option<Arc<ReplayFiringVerdicts>>,
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the quantities of the
/// rows of a close observation window that no owner paid for (S7): their COMM count and their
/// introduction, transfer and trace bytes. Casper weighs them with the genesis schedule.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CloseObservation {
    pub comms: u64,
    pub introduction_bytes: u64,
    pub transfer_bytes: u64,
    pub trace_bytes: u64,
}

impl NativeRuntimeConfig {
    pub fn new(contract: NativePhloExecutionContract<'_>, limits: NativeBudgetTraceLimits) -> Self {
        // Added by G3 (DR-135): the price is read before `reservation`
        // consumes the contract.
        let price = contract.controls().schedule().actual_price;
        // Added by the ca-canary merge of 2026-11-25 (DR-140 items 3 and 4; step 6).
        let signed_firing_limit = contract.controls().terms().limit;
        Self {
            replay_bound: false,
            reservation: contract.reservation(),
            limits,
            session: [0; 32],
            generation: Arc::new(()),
            recording: NativeBudgetRecorder::default(),
            operations: operations::NativeOperationRecorder::default(),
            record_room: 0,
            record_used: 0,
            // Added by G3 (DR-135).
            price,
            // Added by G3 (DR-135).
            owner: None,
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 17; step 5).
            close_holds: None,
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5).
            close_window: None,
            // Added by the ca-canary merge of 2026-11-25 (DR-140 items 3 and 4; step 6).
            signed_firing_limit: Some(signed_firing_limit),
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a).
            evidence_limits: None,
            evidence_base: evidence_base(&[]),
            // Added by the ca-canary merge of 2026-11-28 (B2; revision 2, Point 1 (c)).
            firing_verdicts: None,
        }
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 17; step 5): the
    /// configuration of the close (S7b). It has no client contract and no run limit: the meter
    /// measures with the weights of `schedule` under the bound `u64::MAX`, and the regions of
    /// the close's own term carry price 0. A charge in an owner region is allocated to its
    /// owners from the budgets of `binding`'s table, as in a run; every other charge is
    /// observed and not charged (Decision 119). Every user REV-out native keeps
    /// `close_holds` while the close runs. The close observation window opens with the run
    /// (S7): `reset_for_native_execution` empties the byte observation log, so the window
    /// starts at its first row.
    pub fn owner_only(
        schedule: &PhloScheduleBinding<'_>,
        limits: NativeBudgetTraceLimits,
        binding: Arc<OwnerFundingBinding>,
        close_holds: Arc<dyn CloseHolds>,
    ) -> Result<Self, NativePhloExecutionError> {
        let config = Self {
            replay_bound: false,
            reservation: NativePhloReservation::owner_only(schedule)?,
            limits,
            session: [0; 32],
            generation: Arc::new(()),
            recording: NativeBudgetRecorder::default(),
            operations: operations::NativeOperationRecorder::default(),
            record_room: 0,
            record_used: 0,
            price: U256::ZERO,
            owner: None,
            close_holds: Some(close_holds),
            close_window: Some(0),
            // Added by the ca-canary merge of 2026-11-25 (DR-140 items 3 and 4; step 6).
            signed_firing_limit: None,
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a).
            evidence_limits: None,
            evidence_base: evidence_base(&[]),
            // Added by the ca-canary merge of 2026-11-28 (B2; revision 2, Point 1 (c)).
            firing_verdicts: None,
        };
        Ok(config.with_owner_funding(binding))
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the existing
    /// evidence limits of the entry (`EvidenceUse::limits`). An event that does not fit them
    /// fails the run with the event named in the recording.
    pub fn with_evidence_limits(mut self, limits: EvidenceUse) -> Self {
        self.evidence_limits = Some(limits);
        self
    }

    /// Added by DR-114: the room for recorded external-service replies.
    pub fn with_record_room(mut self, room: u64) -> Self {
        self.record_room = room;
        self
    }

    /// Added by G3 (DR-135): the owner funding of the run (R11). A fired
    /// owner body then runs for its owner, and a system body for its caller.
    /// Without it the run keeps the behavior of dev.
    pub fn with_owner_funding(
        mut self,
        binding: Arc<super::owner_funding::OwnerFundingBinding>,
    ) -> Self {
        // Added by G3 (DR-135, S4): the meter keeps the owner ledger of the
        // binding's table (R3).
        self.reservation
            .set_owners(OwnerReservation::new(binding.table().clone()));
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the recording
        // carries the owner table.
        self.evidence_base = evidence_base(binding.table().entries());
        self.owner = Some(binding);
        self
    }

    /// Added by G3 (DR-135, S4, SA5): whether the owner of the introduction
    /// with `identity` could not pay in this run.
    // Changed by the ca-canary merge of 2026-11-25 (ruling 2): test-only until
    // the branch's stack evaluator in `reduce.rs` is restored.
    #[cfg(test)]
    fn introduction_refused(&self, identity: &[u8; 32]) -> bool {
        self.reservation
            .owners()
            .is_some_and(|owners| owners.is_refused(identity))
    }
}

impl RuntimeBudget {
    pub fn native_execution_active(&self) -> bool {
        self.authority_state
            .lock()
            .expect("authority state")
            .native
            .is_some()
    }

    /// Added by DR-114: takes `bytes` of the record room for one recorded
    /// reply in play. Replay and an exhausted room take nothing.
    pub(crate) fn take_native_record_room(&self, bytes: u64) -> bool {
        let mut state = self.authority_state.lock().expect("authority state");
        let Some(native) = state.native.as_mut().filter(|native| !native.replay_bound) else {
            return false;
        };
        match native.record_used.checked_add(bytes) {
            Some(used) if used <= native.record_room => {
                native.record_used = used;
                true
            }
            _ => false,
        }
    }

    pub fn reset_for_native_execution(
        &self,
        mut config: NativeRuntimeConfig,
    ) -> Result<(), InterpreterError> {
        if self.has_comm_accounting_scope() || self.is_unmetered() {
            return Err(InterpreterError::ReduceError(
                "native execution requires an idle metered budget".to_owned(),
            ));
        }
        self.reset_from_token(&Token::coalesced(self.signature(), 0));
        // Added by the ca-canary merge of 2026-11-25 (DR-140 items 3 and 4; step 6): the run
        // fills its undeclared seals and opens its implicit seals with the signed phloLimit. The
        // reset above cleared the limit of an earlier run.
        self.set_signed_firing_limit(config.signed_firing_limit);
        config.session = self.deploy_id();
        // Added by G3 (DR-135): the regions of the run carry the price of its
        // contract (R4). The reset above cleared the price of an earlier run.
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the U256 cell (L3).
        // self.region_price
        //     .store(config.price, std::sync::atomic::Ordering::Release);
        self.region_price.store(Arc::new(config.price));
        // Added by G3 (DR-135): the fired bodies of the run load the binding
        // (R11). The reset above cleared the binding of an earlier run.
        self.owner_binding.store(config.owner.clone());
        self.authority_state.lock().expect("authority state").native = Some(config);
        Ok(())
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 17; step 5): the close hold of
    /// the running native execution, present only in the close's owner-only mode (S7b).
    pub(crate) fn close_holds(&self) -> Option<Arc<dyn CloseHolds>> {
        self.authority_state
            .lock()
            .expect("authority state")
            .native
            .as_ref()
            .and_then(|native| native.close_holds.clone())
    }

    /// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1 (c)):
    /// binds the fold's firing verdicts of the replayed run to the native configuration.
    pub(crate) fn bind_firing_verdicts(
        &self,
        verdicts: Arc<ReplayFiringVerdicts>,
    ) -> Result<(), InterpreterError> {
        let mut state = self.authority_state.lock().expect("authority state");
        let native = state
            .native
            .as_mut()
            .ok_or_else(|| recording_error("native replay has no native configuration"))?;
        native.firing_verdicts = Some(verdicts);
        Ok(())
    }

    /// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1 (c)):
    /// at the finish of the firing that the COMM attempt `firing` opened, native replay requires
    /// the live verdict `exhausted` to equal the fold's (`FiringVerdict`). Play, and a firing
    /// without an attempt, check nothing.
    pub(crate) fn check_firing_verdict(
        &self,
        firing: Option<usize>,
        exhausted: bool,
    ) -> Result<(), InterpreterError> {
        let verdicts = self
            .authority_state
            .lock()
            .expect("authority state")
            .native
            .as_ref()
            .and_then(|native| native.firing_verdicts.clone());
        match (verdicts, firing) {
            (Some(verdicts), Some(firing)) => verdicts.check(firing, exhausted),
            _ => Ok(()),
        }
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): opens the close
    /// observation window of the running native execution at the current end of the byte
    /// observation log, which play and replay fill alike with every granted row (S7). An
    /// owner-only run opens the window at its start, so a caller that evaluates the close in
    /// one call does not call this; a later call moves the start of an open window.
    pub fn begin_close_observation(&self) -> Result<(), InterpreterError> {
        let mut state = self.authority_state.lock().expect("authority state");
        let start = state.byte_observations.row_count();
        let native = state
            .native
            .as_mut()
            .ok_or_else(|| recording_error("a close observation needs a native execution"))?;
        native.close_window = Some(start);
        Ok(())
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): closes the close
    /// observation window and gives the quantities of its rows that no owner paid for (S7,
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 16; step 5; ruling on open item
    // 6): the owner regions of a row decide, not the amounts of its shares. It was:
    // /// S7b): each row whose owner charge, under the run's binding, has no share with a nonzero
    // /// amount. A row in the log was granted, so an owner whose share is priced paid for it.
    /// S7b): each row that has no owner region under the run's binding, so that each of its
    /// regions is a Unit region or a client region. A row with an owner region does not count,
    /// whatever the price of the region, as Greg's `cells[None] + work[None]` counts only the
    /// work of no surface.
    pub fn end_close_observation(&self) -> Result<CloseObservation, InterpreterError> {
        let (rows, preparer, limits, binding) = {
            let mut state = self.authority_state.lock().expect("authority state");
            let AuthorityRuntimeState {
                native,
                byte_observations,
                ..
            } = &mut *state;
            let native = native
                .as_mut()
                .ok_or_else(|| recording_error("a close observation needs a native execution"))?;
            let start = native
                .close_window
                .take()
                .ok_or_else(|| recording_error("no close observation window is open"))?;
            if !byte_observations.has_complete_history() {
                return Err(recording_error(
                    "the close observation lost measurement history",
                ));
            }
            let rows = byte_observations
                .rows_from(start)
                .ok_or_else(|| recording_error("the close observation lost its rows"))?
                .to_vec();
            (
                rows,
                native.reservation.preparer(),
                native.limits.regions,
                native.owner.clone(),
            )
        };
        let mut observed = CloseObservation::default();
        for row in rows {
            let prepared = preparer
                .prepare(row, limits)
                .map_err(|error| recording_error(&error.to_string()))?;
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 16; step 5; ruling on open
            // item 6): an owner region decides by its owner, whatever its price. It was:
            // let owner_paid = match binding.as_deref() {
            //     Some(binding) => {
            //         prepared_owner_charge(binding, prepared.observation(), Some(&prepared))
            //             .map_err(|error| recording_error(&error.to_string()))?
            //             .shares
            //             .iter()
            //             .any(|share| share.amount != Some(U256::ZERO))
            //     }
            //     None => false,
            // };
            let owner_paid = match binding.as_deref() {
                Some(binding) => {
                    let mut owned = false;
                    for region in &prepared.observation().authority.regions {
                        match binding.is_owner_region(region) {
                            Ok(true) => {
                                owned = true;
                                break;
                            }
                            Ok(false) => {}
                            Err(error) => return Err(recording_error(&error.to_string())),
                        }
                    }
                    owned
                }
                None => false,
            };
            if owner_paid {
                continue;
            }
            let [comms, introduction_bytes, transfer_bytes, trace_bytes] = prepared.quantities();
            let overflow = || recording_error("the close observation overflows");
            observed = CloseObservation {
                comms: observed.comms.checked_add(comms).ok_or_else(overflow)?,
                introduction_bytes: observed
                    .introduction_bytes
                    .checked_add(introduction_bytes)
                    .ok_or_else(overflow)?,
                transfer_bytes: observed
                    .transfer_bytes
                    .checked_add(transfer_bytes)
                    .ok_or_else(overflow)?,
                trace_bytes: observed
                    .trace_bytes
                    .checked_add(trace_bytes)
                    .ok_or_else(overflow)?,
            };
        }
        Ok(observed)
    }

    /// Added by G3 (DR-135, S4, SA5): whether the owner of the introduction
    /// with `identity` could not pay, so that its operation stored nothing.
    // Changed by G3 (DR-135, S6): replay records each skipped introduction
    // in its ledger when it publishes the row.
    // /// Play reads its owner ledger. Replay reads its journal (S6).
    /// Play records a refusal in its owner ledger when it decides it. Replay
    /// records it in the ledger of its configuration when it publishes the
    /// skipped introduction (`replay_authority.rs`).
    // Changed by the ca-canary merge of 2026-11-25 (ruling 2): test-only until
    // the branch's stack evaluator in `reduce.rs` is restored.
    #[cfg(test)]
    pub(crate) fn introduction_refused(&self, identity: &[u8; 32]) -> bool {
        self.authority_state
            .lock()
            .expect("authority state")
            .native
            .as_ref()
            .is_some_and(|native| native.introduction_refused(identity))
    }

    /// Added by G3 (DR-135, S6): the preparer and the region limits of the
    /// native meter. The owner checks of replay measure the items and the
    /// refused COMMs of a row with them, as the meter of play does.
    pub(super) fn native_owner_meter(
        &self,
    ) -> Option<(NativePhloChargePreparer, NativePhloRegionLimits)> {
        self.authority_state
            .lock()
            .expect("authority state")
            .native
            .as_ref()
            .map(|native| (native.reservation.preparer(), native.limits.regions))
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
    /// the evidence limits and the evidence base of the native configuration, which replay checks
    /// a recorded limit against, as play admits each event against them.
    pub(super) fn native_evidence_terms(&self) -> Option<(EvidenceUse, EvidenceUse)> {
        self.authority_state
            .lock()
            .expect("authority state")
            .native
            .as_ref()
            .map(|native| {
                (
                    native
                        .evidence_limits
                        .unwrap_or_else(|| default_evidence_limits(native.limits)),
                    native.evidence_base,
                )
            })
    }

    /// Added by G3 (DR-135, S4): the owner ledger of the running native
    /// execution.
    #[cfg(test)]
    pub(crate) fn native_owner_ledger(&self) -> Option<OwnerReservation> {
        self.authority_state
            .lock()
            .expect("authority state")
            .native
            .as_ref()
            .and_then(|native| native.reservation.owners().cloned())
    }

    pub fn native_phlo_usage(&self) -> Option<u64> {
        self.authority_state
            .lock()
            .expect("authority state")
            .native
            .as_ref()
            .filter(|native| !native.replay_bound)
            .map(|native| native.reservation.used())
    }

    pub fn native_budget_recording(
        &self,
    ) -> Result<Option<NativeBudgetRecording>, InterpreterError> {
        let state = self.authority_state.lock().expect("authority state");
        if state.native.is_some() && !state.byte_observations.has_complete_history() {
            return Err(recording_error(
                "native execution lost accepted measurement history",
            ));
        }
        state
            .native
            .as_ref()
            .map(NativeRuntimeConfig::capture_recording)
            .transpose()
    }

    pub(super) fn measured_legacy_cost(
        &self,
        measurement: ByteCharge,
    ) -> Result<u64, InterpreterError> {
        if self
            .authority_state
            .lock()
            .expect("authority state")
            .native
            .is_some()
        {
            return Ok(0);
        }
        measurement
            .cost(BYTE_COST_SCHEDULE_V1)
            .map_err(|error| InterpreterError::ReduceError(error.to_string()))
    }

    pub(super) fn prepare_native_observation(
        &self,
        observation: &Arc<ByteObservation>,
    ) -> Result<Option<NativeObservationPreparation>, InterpreterError> {
        // Changed by G3 (DR-135, S4): the preparation also computes the
        // owner charge. An introduction has no COMM extras.
        self.prepare_native_observation_with(observation, None)
    }

    /// Added by G3 (DR-135, S4): `prepare_native_observation` with the
    /// owner terms of a COMM (A5, R9). The binding is captured with the
    /// preparer, and the owner charge is computed outside the mutex.
    pub(super) fn prepare_native_observation_with(
        &self,
        observation: &Arc<ByteObservation>,
        extras: Option<OwnerCommExtras>,
    ) -> Result<Option<NativeObservationPreparation>, InterpreterError> {
        let captured = {
            let state = self.authority_state.lock().expect("authority state");
            state
                .native
                .as_ref()
                .map(|native| {
                    Ok::<_, InterpreterError>((
                        native.reservation.preparer(),
                        native.limits,
                        Arc::clone(&native.generation),
                        native.session,
                        native.recording.prepare(native.limits.attempts)?,
                        // Added by G3 (DR-135, S4): the binding of the run.
                        native.owner.clone(),
                    ))
                })
                .transpose()?
        };
        // Changed by G3 (DR-135, S4): the capture also takes the binding.
        // let Some((preparer, limits, generation, session, ticket)) = captured else {
        let Some((preparer, limits, generation, session, ticket, binding)) = captured else {
            return Ok(None);
        };
        let prepare = || {
            let order = operation_context::current()
                .ok_or_else(|| recording_error("native charge has no operation context"))?;
            if order.session != session || order.path.len() > limits.path_segments {
                return Err(recording_error(
                    "native charge operation session or path is invalid",
                ));
            }
            // Changed by C7b (DR-86): the producer records a copied path; the
            // captured evidence names its trie node.
            // let occurrence = NativeBudgetOccurrence {
            let occurrence = recording::RecordedOccurrence {
                session,
                path: order.path.to_vec(),
                stage: observation.kind.into(),
            };
            let occurrence_key = index::OccurrenceKey {
                session,
                digest: order.path.digest(),
                depth: order.path.len(),
                last: order.path.last_segment(),
                stage: observation.kind.into(),
            };
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording
            // format F5): a deterministic preparation error of the event makes it unpreparable: it
            // never fits, and the recorder refuses it with its ticket published. A node fault
            // stays an error. It was:
            // let charge = match preparer.prepare(Arc::clone(observation), limits.regions) {
            //     Ok(charge) => Some(charge),
            //     Err(NativePhloExecutionError::Overflow) => None,
            //     Err(error) => return Err(native_error(error, preparer.bound_source())),
            // };
            let (charge, unpreparable) = match prepare_or_unpreparable(
                &preparer,
                Arc::clone(observation),
                limits.regions,
            )? {
                Prepared::Charge(charge) => (Some(charge), false),
                Prepared::Overflow => (None, false),
                Prepared::Unpreparable => (None, true),
            };
            // Added by G3 (DR-135, S4): the owner charge (R4). An overflowing
            // charge has none, because the bound denies it.
            // Changed by G3 (DR-135, S4 review): the restorations of a peek
            // COMM are kept for its attempt, also when its charge overflows,
            // so the fold charges them at the COMM, as play does (R9). Only a
            // run with owner funding has COMM extras.
            // let owner = match (binding.as_deref(), charge.as_ref()) {
            //     (Some(binding), Some(prepared)) => {
            //         let mut owner = prepared_owner_charge(binding, observation, Some(prepared))
            //             .map_err(|error| InterpreterError::ReduceError(error.to_string()))?;
            //         if let Some(extras) = extras {
            //             owner.transferee = extras.transferee;
            //             owner.restorations.reserve_exact(extras.restorations.len());
            //             for restoration in extras.restorations {
            //                 let prepared =
            //                     match preparer.prepare(Arc::clone(&restoration), limits.regions) {
            //                         Ok(prepared) => Some(prepared),
            //                         Err(NativePhloExecutionError::Overflow) => None,
            //                         Err(error) => {
            //                             return Err(native_error(error, preparer.bound_source()))
            //                         }
            //                     };
            //                 let charge =
            //                     prepared_owner_charge(binding, &restoration, prepared.as_ref())
            //                         .map_err(|error| {
            //                             InterpreterError::ReduceError(error.to_string())
            //                         })?;
            //                 owner.restorations.push((restoration.event_id, charge));
            //             }
            //         }
            //         Some(owner)
            //     }
            //     _ => None,
            // };
            // Changed by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5): the extras keep
            // the firing plan (rev1 :624-663; acc/native_runtime.rs dropped it). It was:
            // let (transferee, restorations): (_, Arc<[Arc<ByteObservation>]>) =
            //     match (binding.as_deref(), extras) {
            //         (Some(_), Some(extras)) => (extras.transferee, extras.restorations.into()),
            //         _ => (None, Arc::from([])),
            //     };
            let (transferee, restorations, firing): (_, Arc<[Arc<ByteObservation>]>, _) =
                match (binding.as_deref(), extras) {
                    (Some(_), Some(extras)) => {
                        (extras.transferee, extras.restorations.into(), extras.firing)
                    }
                    _ => (None, Arc::from([]), None),
                };
            // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5): the firing field
            // of the attempt. A plan that the wire cannot carry makes the COMM unpreparable (F5).
            let (recorded_firing, unpreparable) = match firing.as_ref() {
                Some(plan) => match recording::RecordedFiring::of_plan(plan) {
                    Some(field) => (Some(field), unpreparable),
                    None => (None, true),
                },
                None => (None, unpreparable),
            };
            // Changed by G3 (DR-135, S6): the refusal check of replay charges a
            // COMM in the same way (`owner_charge_with_extras`).
            // let owner = match (binding.as_deref(), charge.as_ref()) {
            //     (Some(binding), Some(prepared)) => {
            //         let mut owner = prepared_owner_charge(binding, observation, Some(prepared))
            //             .map_err(|error| InterpreterError::ReduceError(error.to_string()))?;
            //         owner.transferee = transferee;
            //         owner.restorations.reserve_exact(restorations.len());
            //         for restoration in restorations.iter() {
            //             let prepared = match preparer
            //                 .prepare(Arc::clone(restoration), limits.regions)
            //             {
            //                 Ok(prepared) => Some(prepared),
            //                 Err(NativePhloExecutionError::Overflow) => None,
            //                 Err(error) => return Err(native_error(error, preparer.bound_source())),
            //             };
            //             let charge = prepared_owner_charge(binding, restoration, prepared.as_ref())
            //                 .map_err(|error| InterpreterError::ReduceError(error.to_string()))?;
            //             owner.restorations.push((restoration.event_id, charge));
            //         }
            //         Some(owner)
            //     }
            //     _ => None,
            // };
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording
            // format F5): an owner-charge error (a restoration's preparation included) makes the
            // event unpreparable. It was:
            // let owner = match (binding.as_deref(), charge.as_ref()) {
            //     (Some(binding), Some(prepared)) => Some(owner_charge_with_extras(
            //         binding,
            //         &preparer,
            //         limits.regions,
            //         observation,
            //         prepared,
            //         transferee,
            //         &restorations,
            //     )?),
            //     _ => None,
            // };
            let (owner, unpreparable) = match (binding.as_deref(), charge.as_ref()) {
                (Some(binding), Some(prepared)) => match owner_charge_with_extras(
                    binding,
                    &preparer,
                    limits.regions,
                    observation,
                    prepared,
                    transferee,
                    &restorations,
                    // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5): the
                    // holds of the firing are a part of the COMM's owner charge.
                    firing.as_ref(),
                )? {
                    Some(owner) => (Some(owner), unpreparable),
                    None => (None, true),
                },
                _ => (None, unpreparable),
            };
            Ok(Some(NativeObservationPreparation {
                generation: Arc::clone(&generation),
                occurrence,
                occurrence_key,
                observation: Arc::clone(observation),
                charge,
                // Added by G3 (DR-135, S4).
                owner,
                // Added by G3 (DR-135, S4 review).
                restorations,
                ticket,
                // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a).
                unpreparable,
                // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5).
                firing: recorded_firing,
            }))
        };
        prepare()
    }

    pub(super) fn reserve_observation_usage(
        &self,
        state: &mut AuthorityRuntimeState,
        prepared: Option<&NativeObservationPreparation>,
        identity: [u8; 32],
        kind: BillableKind,
        legacy_weight: u64,
        description: &'static str,
    ) -> Result<(), InterpreterError> {
        match (state.native.as_mut(), prepared) {
            (Some(native), Some(prepared)) => native.record_charge(prepared),
            (None, None) => {
                self.reserve_consensus_identity(identity, kind, legacy_weight, description)
            }
            _ => Err(InterpreterError::ReduceError(
                "native measurement context changed before acceptance".to_owned(),
            )),
        }
    }

    pub(super) fn record_native_retry(
        &self,
        state: &mut AuthorityRuntimeState,
        prepared: Option<&NativeObservationPreparation>,
    ) -> Result<(), InterpreterError> {
        match (state.native.as_mut(), prepared) {
            (Some(native), Some(prepared)) => native.record_retry(prepared),
            (None, None) => Ok(()),
            _ => Err(recording_error(
                "native retry context changed before acceptance",
            )),
        }
    }
}

// Changed by DR-113: exhaustion takes the class of the bound source.
// fn native_error(error: NativePhloExecutionError) -> InterpreterError {
//     match error {
//         NativePhloExecutionError::BoundExceeded | NativePhloExecutionError::Overflow => {
//             InterpreterError::OutOfPhlogistonsError
//         }
//         other => InterpreterError::ReduceError(other.to_string()),
//     }
// }
fn native_error(error: NativePhloExecutionError, source: NativeBoundSource) -> InterpreterError {
    match error {
        NativePhloExecutionError::BoundExceeded | NativePhloExecutionError::Overflow => {
            exhaustion_error(source)
        }
        other => InterpreterError::ReduceError(other.to_string()),
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the evidence limits
/// that a configuration knows from its trace limits: the occurrence, row and restoration limits are
/// the attempt limit, and the region limits are the measured ones. Casper sets the others with
/// `with_evidence_limits`.
pub(super) fn default_evidence_limits(limits: NativeBudgetTraceLimits) -> EvidenceUse {
    let widen = |value: usize| u64::try_from(value).unwrap_or(u64::MAX);
    EvidenceUse {
        occurrences: widen(limits.attempts),
        rows: widen(limits.attempts),
        restorations: widen(limits.attempts),
        regions: widen(limits.regions.regions),
        authority_bytes: widen(limits.regions.encoded_authority_bytes),
        ..EvidenceUse::UNBOUNDED
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the evidence of the
/// recording and the journal outside their events, with the owner table `table`.
fn evidence_base(table: &[([u8; 32], super::owner_funding::OwnerTableEntry)]) -> EvidenceUse {
    let (recording_bytes, operation_bytes) =
        wire::evidence_header_bytes(table.iter().map(|(_, entry)| entry));
    EvidenceUse {
        recording_bytes,
        operation_bytes,
        ..EvidenceUse::default()
    }
}

/// Added by DR-113: the error of an exhausted bound. A signed limit gives a
/// classified user failure, and a certified bound gives a certificate failure.
pub(crate) fn exhaustion_error(source: NativeBoundSource) -> InterpreterError {
    match source {
        NativeBoundSource::SignedLimit => InterpreterError::SignedLimitExhausted,
        NativeBoundSource::Certificate => InterpreterError::OutOfPhlogistonsError,
    }
}

/// Added by G3 (DR-135, S6): the owner charge of the prepared observation
/// `prepared` of a COMM, with its A5 transferee and the charges of its R9
/// restorations, each prepared by `preparer` (an overflowing restoration has
/// no share). The recorder of play and the refusal check of replay share it,
/// so both roles charge a COMM in the same way.
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format
// F5): a deterministic error of the owner charge, or of a restoration's preparation, makes the
// event unpreparable (`None`). A node fault stays an error. It was:
// ) -> Result<OwnerCharge, InterpreterError> {
//     let mut owner = prepared_owner_charge(binding, observation, Some(prepared))
//         .map_err(|error| InterpreterError::ReduceError(error.to_string()))?;
// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5): the firing plan is the
// eighth argument.
#[allow(clippy::too_many_arguments)]
pub(super) fn owner_charge_with_extras(
    binding: &OwnerFundingBinding,
    preparer: &NativePhloChargePreparer,
    limits: NativePhloRegionLimits,
    observation: &ByteObservation,
    prepared: &PreparedNativePhloCharge,
    transferee: Option<Option<OwnerPurseSet>>,
    restorations: &[Arc<ByteObservation>],
    // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5): the plan of the firing
    // that the COMM starts.
    firing: Option<&FiringPlan>,
) -> Result<Option<OwnerCharge>, InterpreterError> {
    let Some(mut owner) = owner_charge_or_unpreparable(binding, observation, Some(prepared))?
    else {
        return Ok(None);
    };
    owner.transferee = transferee;
    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5; S3-U): the funded bit of
    // the transferee's vault at R (A5).
    owner.transferee_vault_funded = match owner.transferee.as_ref() {
        Some(transferee) => binding.transferee_vault_funded(transferee),
        None => false,
    };
    owner.restorations.reserve_exact(restorations.len());
    for restoration in restorations {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording
        // format F5): see the note above the function. It was:
        // let prepared = match preparer.prepare(Arc::clone(restoration), limits) {
        //     Ok(prepared) => Some(prepared),
        //     Err(NativePhloExecutionError::Overflow) => None,
        //     Err(error) => return Err(native_error(error, preparer.bound_source())),
        // };
        // let charge = prepared_owner_charge(binding, restoration, prepared.as_ref())
        //     .map_err(|error| InterpreterError::ReduceError(error.to_string()))?;
        let prepared = match prepare_or_unpreparable(preparer, Arc::clone(restoration), limits)? {
            Prepared::Charge(prepared) => Some(prepared),
            Prepared::Overflow => None,
            Prepared::Unpreparable => return Ok(None),
        };
        let Some(charge) = owner_charge_or_unpreparable(binding, restoration, prepared.as_ref())?
        else {
            return Ok(None);
        };
        owner.restorations.push((restoration.event_id, charge));
    }
    // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5): the holds of the
    // firing (`hold_shares`) are a part of the charge after its restorations, so the COMM's share,
    // its restorations and its holds allocate all or nothing (rev1 :624-663). A plan whose holds
    // give no share makes the COMM unpreparable, as its construction does.
    if let Some(plan) = firing {
        match binding.hold_shares(plan) {
            Ok(holds) => owner.holds = holds,
            Err(_) => return Ok(None),
        }
    }
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format
    // F5): see the note above the function. It was:
    // Ok(owner)
    Ok(Some(owner))
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format F5,
/// M7 row 7): the owner charge of a prepared observation, or `None` when it fails on the event
/// (unreachable after the preparation, by inference). An arithmetic overflow, which is also the
/// allocation failure of the unit walk, is a node fault and stays an error.
fn owner_charge_or_unpreparable(
    binding: &OwnerFundingBinding,
    observation: &ByteObservation,
    prepared: Option<&PreparedNativePhloCharge>,
) -> Result<Option<OwnerCharge>, InterpreterError> {
    match prepared_owner_charge(binding, observation, prepared) {
        Ok(owner) => Ok(Some(owner)),
        Err(super::authority::AuthorityError::ArithmeticOverflow) => {
            Err(InterpreterError::ReduceError(
                super::authority::AuthorityError::ArithmeticOverflow.to_string(),
            ))
        }
        Err(_) => Ok(None),
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format F5):
/// the preparation of one observation: its charge; an overflow (the exact charge exceeds every
/// bound, so the bound denies the event); or a deterministic failure of the event, which has no
/// fitting cost.
pub(super) enum Prepared {
    Charge(PreparedNativePhloCharge),
    Overflow,
    Unpreparable,
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format F5):
/// prepares `observation`. The region errors (the region and authority-byte limits and the shape
/// errors of the regions) and the authority errors (a signature that no funding rule supports) are
/// deterministic failures of the event (revision 2, F5), so it is unpreparable. A measurement or
/// rule error (a native observation without its measurement), an allocation failure and a
/// mismatch of the execution contract stay errors.
pub(super) fn prepare_or_unpreparable(
    preparer: &NativePhloChargePreparer,
    observation: Arc<ByteObservation>,
    limits: NativePhloRegionLimits,
) -> Result<Prepared, InterpreterError> {
    match preparer.prepare(observation, limits) {
        Ok(charge) => Ok(Prepared::Charge(charge)),
        Err(NativePhloExecutionError::Overflow) => Ok(Prepared::Overflow),
        Err(NativePhloExecutionError::Region(_) | NativePhloExecutionError::Authority(_)) => {
            Ok(Prepared::Unpreparable)
        }
        Err(error) => Err(native_error(error, preparer.bound_source())),
    }
}

#[cfg(test)]
mod tests;

// Added by the ca-canary merge of 2026-11-25 (DR-140 items 3 and 4; step 6): the signed
// phloLimit of a run (F:365).
#[cfg(test)]
#[path = "native_runtime/tests/firing_limit.rs"]
mod firing_limit_tests;
