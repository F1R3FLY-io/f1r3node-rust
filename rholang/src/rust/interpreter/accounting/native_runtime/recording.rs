use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use models::rhoapi::CostSignature;
// Added by G3 (DR-135, S4): the owner part of an attempt.
use rspace_plus_plus::rspace::errors::RSpaceError;
use shared::rust::u256::U256;

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a).
use super::evidence;
use super::index::{NativeIndex, OccurrenceKey, PreparedInsert};
use super::*;
// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5): the firing field.
use crate::rust::interpreter::accounting::authority::canonical_cost_signature;
// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1 (a)): the
// charges inside a firing scope.
use crate::rust::interpreter::accounting::firing::{self, FiringScope, PendingDraw};
use crate::rust::interpreter::accounting::firing::{purse_set_key, FiringHolder, FiringPlan};
use crate::rust::interpreter::accounting::native_phlo_rules::NativeBudgetTraceError;
// Added by G3 (DR-135, S4).
// Changed by G3 (DR-135, G-4): the owner part keeps the draws of each part.
// use crate::rust::interpreter::accounting::authority::ResourceMultiset;
use crate::rust::interpreter::accounting::native_phlo_rules::{
    NativeAttemptStage, NativeBudgetAttempt, NativeBudgetOccurrence,
};
// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; Point 4): the derived firings.
use crate::rust::interpreter::accounting::owner_funding::OwnerPurseSet;
use crate::rust::interpreter::accounting::owner_funding::{hold_view_draws, OwnerFundingBinding};
// Added by G3 (DR-135, S4).
// Changed by G3 (DR-135, G-4): the owner part keeps the draws of each part.
// use crate::rust::interpreter::accounting::owner_funding::{
//     OwnerCharge, OwnerShortfall, OwnerTableEntry, UnlistedRule,
// };
use crate::rust::interpreter::accounting::owner_funding::{
    OwnerCharge, OwnerDraws, OwnerShortfall, OwnerTableEntry, UnlistedRule,
};

#[derive(Clone, Debug)]
pub struct NativeBudgetRetry {
    pub occurrence: NativeBudgetOccurrence,
    pub observation: Arc<ByteObservation>,
    pub accepted_attempt: usize,
    pub fresh_before: usize,
}

#[derive(Clone, Debug)]
pub struct NativeBudgetRecording {
    pub session: [u8; 32],
    pub attempts: Arc<[NativeBudgetAttempt]>,
    pub retries: Arc<[NativeBudgetRetry]>,
    pub used: u64,
    /// The causal paths of the attempts, the retries and the operation
    /// journal rows, interned once each (C7b, DR-86). Occurrences and journal
    /// rows name their nodes.
    pub paths: Arc<NativePathTrie>,
    // Changed by the ca-canary merge of 2026-11-28 (group C, option G; C1 owner-table switch;
    // recording-format revision 2, F10 G items 1 and 2): each listed purse is keyed by its custody
    // and carries its budget and its funded byte, copied from the binding's table. It was:
    // /// Added by G3 (DR-135, S4): the owner table T of the run: each listed
    // /// purse, by the signature that locates it, with its budget, in
    // /// ascending custody order (R3). Empty without owner funding.
    // pub owner_table: Arc<[OwnerTableEntry]>,
    /// The owner table T of the run: each listed purse by its custody, with its budget and its
    /// funded byte, in strictly ascending custody order (R3, S3). Empty without owner funding.
    pub owner_table: Arc<[([u8; 32], OwnerTableEntry)]>,
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the first event
    /// of the run that did not fit the evidence limits. The refusal is sticky: that event and every
    /// later event recorded nothing.
    pub limit: Option<RefusedEvent>,
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format
    /// F7, version pairing): whether the recording has the `limit` field, as budget version 5 and
    /// every recording of play do. Such a recording pairs only with a version 4 journal.
    pub budget_v5: bool,
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5): the firing field of a COMM
/// attempt, the plan of the firing that the COMM starts as the record carries it. `payer` is an
/// index into `holders`, and each holder is its canonical signature with its price, in ascending
/// custody order. The custodies and the purses are not recorded: the binding locates them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordedFiring {
    pub bound: u64,
    pub payer: usize,
    pub holders: Arc<[(CostSignature, U256)]>,
}

impl RecordedFiring {
    /// The field of `plan`, or `None` when the wire cannot carry it: the payer is no holder, or a
    /// signature is not canonical. Such a plan makes its COMM unpreparable (F5).
    pub(in crate::rust::interpreter::accounting) fn of_plan(plan: &FiringPlan) -> Option<Self> {
        let payer = plan
            .holders
            .iter()
            .position(|holder| holder.custody == plan.payer)?;
        let mut holders = Vec::with_capacity(plan.holders.len());
        for holder in plan.holders.iter() {
            canonical_cost_signature(&holder.signature).ok()?;
            holders.push((holder.signature.clone(), holder.price));
        }
        Some(Self {
            bound: plan.bound,
            payer,
            holders: holders.into(),
        })
    }

    /// The plan that the field records, rebuilt with `binding` as `firing_plan` builds it: the
    /// purses of a holder are `binding.locate(signature)`, keyed by `purse_set_key`. A holder that
    /// does not locate is a decision mismatch. The custodies must ascend strictly, and the payer
    /// must be a holder.
    pub(in crate::rust::interpreter::accounting) fn plan(
        &self,
        binding: &OwnerFundingBinding,
    ) -> Result<FiringPlan, NativeBudgetTraceError> {
        let mut holders: Vec<FiringHolder> = Vec::with_capacity(self.holders.len());
        for (signature, price) in self.holders.iter() {
            let purses = binding
                .locate(signature)
                .ok_or(NativeBudgetTraceError::Decision)?;
            let custody = purse_set_key(&purses);
            if let Some(last) = holders.last() {
                if last.custody >= custody {
                    return Err(NativeBudgetTraceError::Firing);
                }
            }
            holders.push(FiringHolder {
                custody,
                signature: signature.clone(),
                purses,
                price: *price,
            });
        }
        let payer = holders
            .get(self.payer)
            .map(|holder| holder.custody)
            .ok_or(NativeBudgetTraceError::Firing)?;
        Ok(FiringPlan {
            bound: self.bound,
            payer,
            holders: holders.into(),
        })
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; Point 4, rev1 :734-746): a firing
/// that the fold derives from a granted COMM attempt with a plan. `firing_id` is the event id of
/// the attempt's observation, `payer` the custody keys of the payer holder's purses (the purse of
/// a single purse set; the vault and then the atoms of a compound), `charged` the summed usage of
/// the firing's scope if it ends within its bound and the bound if it is exhausted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeFiringUsage {
    pub firing_id: [u8; 32],
    pub payer: Vec<[u8; 32]>,
    pub bound: u64,
    pub charged: u64,
    pub exhausted: bool,
}

impl NativeFiringUsage {
    /// The firing that `plan` starts at the attempt with the event id `firing_id`, before any
    /// charge of its scope.
    pub(in crate::rust::interpreter::accounting) fn started(
        firing_id: [u8; 32],
        plan: &FiringPlan,
    ) -> Result<Self, NativeBudgetTraceError> {
        let payer = plan
            .holder(&plan.payer)
            .ok_or(NativeBudgetTraceError::Firing)?;
        let payer = match &payer.purses {
            OwnerPurseSet::Single(purse) => vec![purse.custody],
            OwnerPurseSet::Compound { vault, atoms } => {
                let mut custodies = Vec::with_capacity(1 + atoms.len());
                custodies.push(vault.custody);
                custodies.extend(atoms.iter().map(|atom| atom.custody));
                custodies
            }
        };
        Ok(Self {
            firing_id,
            payer,
            bound: plan.bound,
            charged: 0,
            exhausted: false,
        })
    }
}

/// An occurrence as the producer records it: the session, a copy of the
/// causal path and the stage. Captured evidence names the path by its trie
/// node instead (C7b, DR-86).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) struct RecordedOccurrence {
    pub(super) session: [u8; 32],
    pub(super) path: Vec<(u64, u64)>,
    pub(super) stage: NativeAttemptStage,
}

#[derive(Clone, Debug)]
pub(super) struct RecordedAttempt {
    pub(super) occurrence: RecordedOccurrence,
    pub(super) observation: Arc<ByteObservation>,
    pub(super) granted: bool,
    /// Added by G3 (DR-135, S4): the owner of the introduction could not pay
    /// (R8).
    pub(super) owner_refused: bool,
    /// Added by G3 (DR-135, S4 review): the restorations that a peek COMM
    /// paid for (R9).
    pub(super) restorations: Arc<[Arc<ByteObservation>]>,
    /// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S2 (b)): the index of the COMM
    /// attempt that opened the firing scope of the attempt, or `None` outside a scope.
    pub(super) scope: Option<usize>,
    /// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5): the firing field of a
    /// COMM attempt.
    pub(super) firing: Option<RecordedFiring>,
}

#[derive(Clone, Debug)]
pub(super) struct RecordedRetry {
    pub(super) occurrence: RecordedOccurrence,
    pub(super) observation: Arc<ByteObservation>,
    pub(super) accepted_attempt: usize,
    pub(super) fresh_before: usize,
}

#[derive(Default)]
pub(super) struct NativeBudgetRecorder {
    // Changed by C7b (DR-86): the recorder keeps copied paths; the captured
    // evidence names trie nodes.
    // pub(super) attempts: Vec<NativeBudgetAttempt>,
    // pub(super) retries: Vec<NativeBudgetRetry>,
    pub(super) attempts: Vec<RecordedAttempt>,
    pub(super) retries: Vec<RecordedRetry>,
    // Changed by C7a (DR-85): the index is keyed by the chained path digest,
    // so a comparison no longer scans the path.
    // occurrences: NativeIndex<NativeBudgetOccurrence, ()>,
    occurrences: NativeIndex<OccurrenceKey, ()>,
    accepted: NativeIndex<(NativeAttemptStage, [u8; 32]), usize>,
    pub(super) invalid: Arc<AtomicBool>,
    pending: Arc<AtomicUsize>,
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the evidence
    /// that the admitted events recorded.
    pub(super) used: EvidenceUse,
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the sticky
    /// refusal.
    pub(super) limit: Option<RefusedEvent>,
    /// Added by the ca-canary merge of 2026-11-28 (coordinator 12:45 UTC, item 1; step 5; S5a,
    /// round 3 arbitration F1): the regions of the granted attempts, against which the potential
    /// parts of the next attempt are counted.
    pub(super) regions: evidence::RegionBindings,
}

pub(in crate::rust::interpreter::accounting) struct NativeObservationPreparation {
    pub(super) generation: Arc<()>,
    pub(super) occurrence: RecordedOccurrence,
    pub(super) occurrence_key: OccurrenceKey,
    pub(super) observation: Arc<ByteObservation>,
    pub(super) charge: Option<PreparedNativePhloCharge>,
    /// Added by G3 (DR-135, S4): the owner charge of the observation, when
    /// the run has owner funding and the meter charge did not overflow (R4).
    pub(super) owner: Option<OwnerCharge>,
    /// Added by G3 (DR-135, S4 review): the introductions of the data that a
    /// peek COMM restores (R9). The COMM attempt records them, so the fold
    /// charges them at the COMM, as play does.
    pub(super) restorations: Arc<[Arc<ByteObservation>]>,
    pub(super) ticket: NativePreparationTicket,
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format
    /// F5): a deterministic preparation failure: the event has no fitting cost, so the recorder
    /// refuses it, named `Attempt{row, stage}`, with its ticket published.
    pub(super) unpreparable: bool,
    /// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5): the firing field of a
    /// COMM whose continuation starts a firing (rev1 :624-663). The attempt carries it, granted or
    /// denied, and its bytes are part of the attempt's evidence.
    pub(super) firing: Option<RecordedFiring>,
}

pub(super) struct NativePreparationTicket {
    invalid: Arc<AtomicBool>,
    pending: Arc<AtomicUsize>,
    published: Cell<bool>,
}

impl NativeBudgetRecorder {
    pub(super) fn prepare(
        &self,
        limit: usize,
    ) -> Result<NativePreparationTicket, InterpreterError> {
        if self
            .pending
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |count| {
                count.checked_add(1).filter(|next| *next <= limit)
            })
            .is_err()
        {
            self.invalid.store(true, Ordering::Release);
            return Err(recording_error("native budget preparation limit exceeded"));
        }
        Ok(NativePreparationTicket {
            invalid: Arc::clone(&self.invalid),
            pending: Arc::clone(&self.pending),
            published: Cell::new(false),
        })
    }
}

impl Drop for NativePreparationTicket {
    fn drop(&mut self) {
        if !self.published.get() {
            self.invalid.store(true, Ordering::Release);
        }
        self.pending.fetch_sub(1, Ordering::AcqRel);
    }
}

impl NativePreparationTicket {
    fn reject_unpublished_failure(
        &self,
        result: Result<(), InterpreterError>,
    ) -> Result<(), InterpreterError> {
        if result.is_err() && !self.published.get() {
            self.invalid.store(true, Ordering::Release);
        }
        result
    }
}

pub(super) fn recording_error(message: &str) -> InterpreterError {
    InterpreterError::ReduceError(message.to_owned())
}

/// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1 (a);
/// R3-4): counts a granted charge in the firing `scope`: the purses of `draws`, its draws over the
/// holds, pay it, `usage` is its priced usage, and its COMM usage is 0, because no COMM happens
/// inside a scope. The result is whether the scope rejected the charge.
fn scope_charge(
    scope: &FiringScope,
    draws: &OwnerDraws,
    usage: u64,
) -> Result<bool, InterpreterError> {
    let mut purses = Vec::with_capacity(draws.total.0.len());
    let mut pending = Vec::with_capacity(draws.total.0.len());
    for (custody, amount) in &draws.total.0 {
        purses.push(*custody);
        pending.push(PendingDraw {
            custody: *custody,
            amount: *amount,
        });
    }
    match scope.owner_charge(&purses, usage, 0, pending) {
        Ok(()) => Ok(false),
        Err(InterpreterError::FiringExhausted) => Ok(true),
        Err(error) => Err(error),
    }
}

/// Added by G3 (DR-135, G-4): the owner part of an attempt, which play
/// decides before the bound (R4, R9).
enum OwnerPart {
    /// No owner funding, or no owner charge.
    None,
    /// The draws of the charge, by part. A grant draws the total, bills the
    /// main part and reserves the restorations.
    Draws(OwnerDraws),
    /// The introduction of a reserved restoration: it draws nothing, and a
    /// grant bills the reservation.
    Reserved,
    /// Added by the ca-canary merge of 2026-11-28 (request R-11 of S5-C; C2-2 option α): the
    /// charge passed alone against the close budgets of the binding. A grant draws and bills
    /// nothing.
    Checked,
    /// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1 (a);
    /// R3-4): a charge inside a firing scope that owner purses pay, with its draws over the holds
    /// of the firing. A grant touches no run ledger: the scope counts the draws.
    InScope(OwnerDraws),
    /// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1 (a)):
    /// a charge inside a firing scope that the holds of the firing cannot cover. It is no owner
    /// refusal: a grant exhausts the firing.
    OverHolds,
}

impl NativeRuntimeConfig {
    fn reserve_record(
        &mut self,
        prepared: &NativeObservationPreparation,
    ) -> Result<(PreparedInsert<OccurrenceKey, ()>, RecordedOccurrence), InterpreterError> {
        if self.replay_bound
            || !Arc::ptr_eq(&self.generation, &prepared.generation)
            || self.session != prepared.occurrence.session
        {
            return Err(recording_error(
                "native charge belongs to another execution generation",
            ));
        }
        if self.recording.invalid.load(Ordering::Acquire) {
            return Err(recording_error("native budget recording is incomplete"));
        }
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the occurrence
        // limit is a component of the S5a admission test, which the callers run before any state
        // changes, so an attempt over it is a recorded refusal. It was:
        // if self.recording.occurrences.len() >= self.limits.attempts {
        //     return Err(recording_error(
        //         "native budget recording exceeds the attempt limit",
        //     ));
        // }
        // Changed by C7a (DR-85): the index key is a fixed-size copy, so only
        // the attempt's copy of the path remains.
        // work(
        //     &self.host_work,
        //     HostWorkDimension::VerificationOperations,
        //     prepared
        //         .occurrence
        //         .path
        //         .len()
        //         .checked_mul(2)
        //         .and_then(|count| count.checked_add(34))
        //         .ok_or(InterpreterError::HostWorkRejected)?,
        // )?;
        if self
            .recording
            .occurrences
            .get(&prepared.occurrence_key)
            .is_some()
        {
            return Err(recording_error(
                "native budget occurrence was already recorded",
            ));
        }
        // Changed by C7a (DR-85): the key no longer copies the path.
        // let bytes = prepared
        //     .occurrence
        //     .path
        //     .len()
        //     .checked_mul(size_of::<(u64, u64)>())
        //     .and_then(|bytes| bytes.checked_mul(2))
        //     .ok_or(InterpreterError::HostWorkRejected)?;
        // Changed by C7a (DR-85): the key is the fixed-size occurrence key.
        // let key = copy_occurrence(&prepared.occurrence)?;
        let key = prepared.occurrence_key;
        let insertion = self.recording.occurrences.prepare_insert(key, ())?;
        Ok((insertion, prepared.occurrence.clone()))
    }

    pub(super) fn record_charge(
        &mut self,
        prepared: &NativeObservationPreparation,
    ) -> Result<(), InterpreterError> {
        prepared
            .ticket
            .reject_unpublished_failure(self.try_record_charge(prepared))
    }

    fn try_record_charge(
        &mut self,
        prepared: &NativeObservationPreparation,
    ) -> Result<(), InterpreterError> {
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the sticky
        // refusal.
        self.refuse_after_limit(prepared)?;
        let (key, occurrence) = self.reserve_record(prepared)?;
        let slot = self.operation_stage_slot(&prepared.occurrence)?;
        // Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1 (a)):
        // the firing scope of the attempt, and its flag: the index of the COMM attempt that opened
        // the scope.
        let scope = firing::current();
        let flag = scope.as_ref().and_then(|scope| scope.id());
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the attempt
        // test; an owner refusal adds nothing for a COMM (M1).
        // Changed by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1
        // (d)): the flag is part of A_t. It was:
        // let cost = self.attempt_evidence(prepared);
        let cost = self.attempt_evidence(prepared, flag);
        // Changed by the ca-canary merge of 2026-11-28 (ruling 1 of 10:32 UTC; step 6; S3): the
        // introduction of a deferral row is tested with the firing index of completion 4, which
        // its grant writes. It was:
        // self.admit_prepared(prepared, &cost, slot)?;
        let deferred = self.deferral_introduction(slot, prepared.occurrence.stage);
        // Changed by the ca-canary merge of 2026-11-28 (coordinator 12:45 UTC, item 1; step 5;
        // S5a, round 3 arbitration F1): the attempt is also tested with its potential parts, which
        // only its grant adds. It was:
        // let tested = match deferred {
        //     true => cost
        //         .checked_add(&evidence::deferred_completion_use())
        //         .unwrap_or(EvidenceUse::UNBOUNDED),
        //     false => cost,
        // };
        let potential = evidence::potential_use(
            &prepared.observation,
            self.owner.as_deref(),
            &self.recording.regions,
        );
        let completion = match deferred {
            true => evidence::deferred_completion_use(),
            false => EvidenceUse::default(),
        };
        let tested = potential
            .as_ref()
            .and_then(|potential| cost.checked_add(&completion)?.checked_add(&potential.cost))
            .unwrap_or(EvidenceUse::UNBOUNDED);
        self.admit_prepared(prepared, &tested, slot)?;
        let index = self.recording.attempts.len();
        let accepted = self.recording.accepted.prepare_insert(
            (prepared.occurrence.stage, prepared.observation.event_id),
            index,
        )?;
        // Added by G3 (DR-135, S4): the owner part is decided first, in the
        // same critical section as the bound (R4, §6.1). A shortfall refuses
        // the attempt before the bound decides.
        // Changed by G3 (DR-135, G-4): the owner part keeps the draws of each
        // part, or names a reserved restoration.
        // let owner_draws = match self.owner_draws(prepared) {
        //     Ok(draws) => draws,
        //     Err(OwnerShortfall) => {
        //         return self.record_owner_refusal(prepared, key, occurrence, slot, index);
        //     }
        // };
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the refusal
        // takes the evidence cost of its attempt. It was:
        // let owner_part = match self.owner_part(prepared) {
        //     Ok(part) => part,
        //     Err(OwnerShortfall) => {
        //         return self.record_owner_refusal(prepared, key, occurrence, slot, index);
        //     }
        // };
        // Changed by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1
        // (a)): the owner part reads the firing scope, and a refusal records the flag. It was:
        // let owner_part = match self.owner_part(prepared) {
        //     Ok(part) => part,
        //     Err(OwnerShortfall) => {
        //         return self.record_owner_refusal(prepared, key, occurrence, slot, index, &cost);
        //     }
        // };
        let owner_part = match self.owner_part(prepared, scope.as_deref()) {
            Ok(part) => part,
            Err(OwnerShortfall) => {
                return self
                    .record_owner_refusal(prepared, key, occurrence, slot, index, &cost, flag);
            }
        };
        // Changed by G3 (DR-135, S11): the bound counts only the client part
        // of the charge. The owner shares at a price of 1 or more of a granted
        // owner part leave it: the main shares of a charge with draws, or the
        // shares of a reserved restoration (item 13). The replaced lines
        // follow.
        // let decision = match &prepared.charge {
        //     Some(charge) => self.reservation.reserve(charge),
        //     None => Err(NativePhloExecutionError::Overflow),
        // };
        let owner_usage = match (&owner_part, prepared.owner.as_ref()) {
            // Changed by the ca-canary merge of 2026-11-28 (request R-11 of S5-C; C2-2 option α):
            // a charge checked against the close budgets leaves the owner usage as a charge with
            // draws does. It was:
            // (OwnerPart::Draws(_) | OwnerPart::Reserved, Some(owner)) => owner.priced_usage().ok(),
            // Changed by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point
            // 1 (a)): a charge inside a firing scope that owner purses pay leaves it too, also when
            // the holds cannot cover it. It was:
            // (OwnerPart::Draws(_) | OwnerPart::Reserved | OwnerPart::Checked, Some(owner)) => {
            //     owner.priced_usage().ok()
            // }
            (
                OwnerPart::Draws(_)
                | OwnerPart::Reserved
                | OwnerPart::Checked
                | OwnerPart::InScope(_)
                | OwnerPart::OverHolds,
                Some(owner),
            ) => owner.priced_usage().ok(),
            _ => Some(0),
        };
        // Added by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict B''): the
        // reservation takes the owners' usage with each region counted once, over the same owner
        // parts as `owner_usage`.
        let owner_once_usage = match (&owner_part, prepared.owner.as_ref()) {
            (
                OwnerPart::Draws(_)
                | OwnerPart::Reserved
                | OwnerPart::Checked
                | OwnerPart::InScope(_)
                | OwnerPart::OverHolds,
                Some(owner),
            ) => owner.priced_once_usage().ok(),
            _ => Some(0),
        };
        // Changed by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict B''): the bound
        // counts each region once. It was:
        // let decision = match (&prepared.charge, owner_usage) {
        //     (Some(charge), Some(owner_usage)) => self
        //         .reservation
        //         .reserve_with_owner_usage(charge, owner_usage),
        //     _ => Err(NativePhloExecutionError::Overflow),
        // };
        let decision = match (&prepared.charge, owner_usage, owner_once_usage) {
            (Some(charge), Some(_), Some(owner_once_usage)) => self
                .reservation
                .reserve_with_owner_usage(charge, owner_once_usage),
            _ => Err(NativePhloExecutionError::Overflow),
        };
        // Added by DR-113: the class of an exhaustion follows the bound source.
        let source = self.reservation.bound_source();
        if decision.as_ref().is_err_and(|error| {
            !matches!(
                error,
                NativePhloExecutionError::Overflow | NativePhloExecutionError::BoundExceeded
            )
        }) {
            // Changed by DR-113: exhaustion takes the class of the bound source.
            // return decision.map_err(native_error);
            return decision.map_err(|error| native_error(error, source));
        }
        // Added by G3 (DR-135, S4): a grant deducts the owner draws and
        // reserves the restorations of a peek COMM (R9). The deduction is
        // checked before any commit.
        // Changed by G3 (DR-135, G-4): a grant draws the total, bills the main
        // part and reserves the restorations with their draws. The grant of a
        // reserved restoration bills its reservation. A denial bills nothing
        // and leaves every reservation as it is.
        // if let (true, Some(draws), Some(charge), Some(owners)) = (
        //     decision.is_ok(),
        //     owner_draws.as_ref(),
        //     prepared.owner.as_ref(),
        //     self.reservation.owners_mut(),
        // ) {
        //     owners
        //         .apply(draws, charge)
        //         .map_err(|error| recording_error(&error.to_string()))?;
        //     owners.reserve_restorations(charge);
        // }
        if let (true, Some(charge), Some(owners)) = (
            decision.is_ok(),
            prepared.owner.as_ref(),
            self.reservation.owners_mut(),
        ) {
            match &owner_part {
                OwnerPart::None => {}
                // Added by the ca-canary merge of 2026-11-28 (request R-11 of S5-C; C2-2 option
                // α): nothing is drawn within the close.
                OwnerPart::Checked => {}
                // Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2,
                // Point 1 (a)): a charge inside a firing scope touches no run ledger.
                OwnerPart::InScope(_) | OwnerPart::OverHolds => {}
                OwnerPart::Draws(draws) => owners
                    .grant(draws, charge)
                    .map_err(|error| recording_error(&error.to_string()))?,
                OwnerPart::Reserved => {
                    let billed = owners
                        .bill_reservation(&prepared.observation.event_id, charge)
                        .map_err(|error| recording_error(&error.to_string()))?;
                    if !billed {
                        return Err(recording_error(
                            "a reserved restoration has no reservation to bill",
                        ));
                    }
                }
            }
        }
        self.recording.occurrences.commit(key);
        // Changed by G3 (DR-135, S4): the attempt records its owner decision.
        // self.recording.attempts.push(RecordedAttempt {
        //     occurrence,
        //     observation: Arc::clone(&prepared.observation),
        //     granted: decision.is_ok(),
        // });
        // Changed by G3 (DR-135, S4 review): a COMM attempt records the
        // restorations that its owner charge paid for.
        // self.recording.attempts.push(RecordedAttempt {
        //     occurrence,
        //     observation: Arc::clone(&prepared.observation),
        //     granted: decision.is_ok(),
        //     owner_refused: false,
        // });
        self.recording.attempts.push(RecordedAttempt {
            occurrence,
            observation: Arc::clone(&prepared.observation),
            granted: decision.is_ok(),
            owner_refused: false,
            restorations: Arc::clone(&prepared.restorations),
            // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S2 (b), point 5): the
            // scope flag and the firing field.
            // Changed by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point
            // 1 (a)): the flag of the attempt's firing scope. It was:
            // scope: None,
            scope: flag,
            firing: prepared.firing.clone(),
        });
        // Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1 (a);
        // R3-4): after the push, in the same section, a granted charge that owner purses pay
        // reaches its firing scope, so the scope's order is attempt order. A charge that the holds
        // cannot cover exhausts the firing. The attempt stays granted either way.
        // Changed by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict B'', change 3):
        // the firing counts its work once against its bound (F:365), as the run's bound does, and
        // each atom of a compound holder pays the full charge through its draws (F:296;
        // FiringLimit.a_firing_within_its_bound_completes). The usage of each leaf exhausted a
        // firing that every atom's hold covered
        // (FiringLimit.nc_leaf_count_exhausts_a_firing_within_every_atom_hold). It was:
        // let scope_step = match (decision.is_ok(), &owner_part, scope.as_deref(), owner_usage) {
        let scope_step = match (
            decision.is_ok(),
            &owner_part,
            scope.as_deref(),
            owner_once_usage,
        ) {
            (true, OwnerPart::InScope(draws), Some(scope), Some(usage)) => {
                scope_charge(scope, draws, usage)
            }
            (true, OwnerPart::OverHolds, Some(scope), _) => {
                scope.exhaust();
                Ok(true)
            }
            _ => Ok(false),
        };
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a).
        // Changed by the ca-canary merge of 2026-11-28 (ruling 1 of 10:32 UTC; step 6; S3): a
        // granted deferral introduction adds the firing index of completion 4. It was:
        // self.add_evidence(&cost);
        // Changed by the ca-canary merge of 2026-11-28 (coordinator 12:45 UTC, item 1; step 5;
        // S5a, F1): a grant adds the tested evidence and binds the regions of the attempt; a denial
        // adds the evidence of the attempt only. It was:
        // match (deferred, decision.is_ok()) {
        //     (true, true) => self.add_evidence(&tested),
        //     (true, false) | (false, _) => self.add_evidence(&cost),
        // }
        match (decision.is_ok(), potential) {
            (true, Some(potential)) => {
                self.add_evidence(&tested);
                self.recording.regions.grant(potential);
            }
            (true, None) => self.add_evidence(&tested),
            (false, _) => self.add_evidence(&cost),
        }
        if decision.is_ok() {
            self.recording.accepted.commit(accepted);
        }
        self.publish_operation_link(
            slot,
            prepared.occurrence.stage,
            NativeObservationLink::Attempt(index),
            decision.is_ok(),
        );
        prepared.ticket.published.set(true);
        // Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1 (a);
        // revision 1, Point 3): after the ticket is published, the scope's rejection reaches the
        // operation, which fails with `FiringExhausted` (`scope_verdict`).
        if scope_step? {
            super::note_scope_rejection();
        }
        // Changed by DR-113: exhaustion takes the class of the bound source.
        // decision.map_err(native_error)
        decision.map_err(|error| native_error(error, source))
    }

    // Changed by G3 (DR-135, G-4): `owner_part` keeps the draws of each part
    // and takes no reservation before the bound decides.
    // /// Added by G3 (DR-135, S4): the owner draws of an attempt, or none
    // /// without owner funding, for the introduction of a restoration that a
    // /// granted peek COMM paid for (R9), or without an owner charge. A
    // /// restoration takes its reservation also when its charge overflows, as
    // /// the fold skips every restoration attempt. Play gives an unlisted purse
    // /// 0 and notes it (SA8).
    // fn owner_draws(
    //     &mut self,
    //     prepared: &NativeObservationPreparation,
    // ) -> Result<Option<ResourceMultiset<[u8; 32]>>, OwnerShortfall> {
    //     let (Some(binding), Some(owners)) = (self.owner.as_ref(), self.reservation.owners_mut())
    //     else {
    //         return Ok(None);
    //     };
    //     if prepared.occurrence.stage == NativeAttemptStage::ProduceIntroduction
    //         && owners.take_reservation(&prepared.observation.event_id)
    //     {
    //         return Ok(None);
    //     }
    //     let Some(charge) = prepared.owner.as_ref() else {
    //         return Ok(None);
    //     };
    //     owners
    //         .allocate(charge, UnlistedRule::Play, Some(binding.notes()))
    //         .map(Some)
    // }

    /// Added by G3 (DR-135, G-4): the owner part of an attempt: none without
    /// owner funding or without an owner charge (an overflowing charge has
    /// none, and the bound denies it). The introduction of a restoration that
    /// a granted peek COMM reserved with an equal charge draws nothing (R9).
    /// Otherwise the draws of each part, under the Play rule: an unlisted
    /// purse gets 0 and is noted (SA8). No reservation is taken before the
    /// bound decides.
    // Changed by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1 (a);
    // R3-4): the owner part also reads the firing scope of the attempt. It was:
    // fn owner_part(
    //     &self,
    //     prepared: &NativeObservationPreparation,
    // ) -> Result<OwnerPart, OwnerShortfall> {
    fn owner_part(
        &self,
        prepared: &NativeObservationPreparation,
        scope: Option<&FiringScope>,
    ) -> Result<OwnerPart, OwnerShortfall> {
        let (Some(binding), Some(owners)) = (self.owner.as_ref(), self.reservation.owners()) else {
            return Ok(OwnerPart::None);
        };
        let Some(charge) = prepared.owner.as_ref() else {
            return Ok(OwnerPart::None);
        };
        if prepared.occurrence.stage == NativeAttemptStage::ProduceIntroduction
            && owners.is_reserved_for(&prepared.observation.event_id, charge)
        {
            return Ok(OwnerPart::Reserved);
        }
        // Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1
        // (a); R3-4): inside a firing scope, the charge is allocated over the static holds of the
        // firing (`purse_hold`), before the close budgets. A charge that draws nothing is no
        // charge of owner purses, so it takes the path of a charge outside a scope.
        if let Some(scope) = scope {
            match hold_view_draws(scope.plan(), charge) {
                Ok(draws) if draws.total.0.is_empty() => {}
                Ok(draws) => return Ok(OwnerPart::InScope(draws)),
                Err(OwnerShortfall) => return Ok(OwnerPart::OverHolds),
            }
        }
        // Changed by the ca-canary merge of 2026-11-28 (request R-11 of S5-C; C2-2 option α): a
        // binding with close budgets checks the charge alone against them and draws nothing. It
        // was:
        // owners
        //     .allocate_parts(charge, UnlistedRule::Play, Some(binding.notes()))
        //     .map(OwnerPart::Draws)
        match binding.close_check(charge) {
            Some(checked) => checked.map(|()| OwnerPart::Checked),
            None => owners
                .allocate_parts(charge, UnlistedRule::Play, Some(binding.notes()))
                .map(OwnerPart::Draws),
        }
    }

    /// Added by G3 (DR-135, S4): an owner that cannot pay refuses the
    /// attempt. A COMM refusal records its source at the position of the
    /// next attempt and leaves the COMM stage open, so the operation may try
    /// another tuple (R7). An introduction refusal is an attempt that is not
    /// granted, with nothing stored (R8).
    fn record_owner_refusal(
        &mut self,
        prepared: &NativeObservationPreparation,
        key: PreparedInsert<OccurrenceKey, ()>,
        occurrence: RecordedOccurrence,
        slot: Option<usize>,
        index: usize,
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the evidence
        // cost of the attempt, added when an introduction refusal pushes it.
        cost: &EvidenceUse,
        // Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1
        // (a)): the scope flag of the attempt.
        flag: Option<usize>,
    ) -> Result<(), InterpreterError> {
        if prepared.occurrence.stage == NativeAttemptStage::Comm {
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the
            // refusal test with O; a refused refusal keeps the source as a source-only COMM (F3).
            let refusal = RefusedEvent::Refusal {
                row: slot.unwrap_or(0),
            };
            if let Err(error) = self.admit_evidence(&REFUSAL_OVERHEAD_BOUND, refusal) {
                prepared.ticket.published.set(true);
                return Err(error);
            }
            self.add_evidence(&REFUSAL_OVERHEAD_BOUND);
            self.record_comm_refusal(slot, index);
            prepared.ticket.published.set(true);
            return Err(InterpreterError::RSpaceError(RSpaceError::CommRefused));
        }
        self.recording.occurrences.commit(key);
        self.recording.attempts.push(RecordedAttempt {
            occurrence,
            observation: Arc::clone(&prepared.observation),
            granted: false,
            owner_refused: true,
            // Added by G3 (DR-135, S4 review): an introduction restores
            // nothing.
            restorations: Arc::from([]),
            // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S2 (b), point 5): an
            // introduction starts no firing.
            // Changed by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point
            // 1 (a)): the flag of the attempt's firing scope. It was:
            // scope: None,
            scope: flag,
            firing: None,
        });
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a).
        self.add_evidence(cost);
        self.publish_operation_link(
            slot,
            prepared.occurrence.stage,
            NativeObservationLink::Attempt(index),
            false,
        );
        if let Some(owners) = self.reservation.owners_mut() {
            owners.refuse(prepared.observation.event_id);
        }
        prepared.ticket.published.set(true);
        Err(InterpreterError::RSpaceError(
            RSpaceError::IntroductionRefused,
        ))
    }

    pub(super) fn record_retry(
        &mut self,
        prepared: &NativeObservationPreparation,
    ) -> Result<(), InterpreterError> {
        prepared
            .ticket
            .reject_unpublished_failure(self.try_record_retry(prepared))
    }

    fn try_record_retry(
        &mut self,
        prepared: &NativeObservationPreparation,
    ) -> Result<(), InterpreterError> {
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the sticky
        // refusal.
        self.refuse_after_limit(prepared)?;
        let (key, occurrence) = self.reserve_record(prepared)?;
        let slot = self.operation_stage_slot(&prepared.occurrence)?;
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the retry
        // test.
        // Changed by the ca-canary merge of 2026-11-28 (ruling 1 of 10:32 UTC; step 6; S3): a retry
        // is granted, so the retry that introduces a deferral row also counts the firing index of
        // completion 4. It was:
        // let cost = self.retry_evidence(prepared);
        let cost = match self.deferral_introduction(slot, prepared.occurrence.stage) {
            true => self
                .retry_evidence(prepared)
                .checked_add(&evidence::deferred_completion_use())
                .unwrap_or(EvidenceUse::UNBOUNDED),
            false => self.retry_evidence(prepared),
        };
        self.admit_prepared(prepared, &cost, slot)?;
        let index = self
            .recording
            .accepted
            .get(&(prepared.occurrence.stage, prepared.observation.event_id))
            .copied()
            .ok_or_else(|| recording_error("native retry has no accepted charge"))?;
        let original = &self.recording.attempts[index];
        if !Arc::ptr_eq(&original.observation, &prepared.observation)
            && original.observation != prepared.observation
        {
            return Err(recording_error(
                "native retry differs from the accepted charge",
            ));
        }
        self.recording.occurrences.commit(key);
        self.recording.retries.push(RecordedRetry {
            occurrence,
            observation: Arc::clone(&prepared.observation),
            accepted_attempt: index,
            fresh_before: self.recording.attempts.len(),
        });
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a).
        self.add_evidence(&cost);
        self.publish_operation_link(
            slot,
            prepared.occurrence.stage,
            NativeObservationLink::Retry(self.recording.retries.len() - 1),
            true,
        );
        prepared.ticket.published.set(true);
        Ok(())
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the admission
    /// test of one recording event, before the event changes any state. After a refused event
    /// every event is refused (the sticky refusal). Otherwise the event is admitted exactly when
    /// the base, `used` and `cost` fit the evidence limits in every component, and the first event
    /// that does not fit is named in the recording.
    pub(super) fn admit_evidence(
        &mut self,
        cost: &EvidenceUse,
        event: RefusedEvent,
    ) -> Result<(), InterpreterError> {
        let limits = self
            .evidence_limits
            .unwrap_or_else(|| default_evidence_limits(self.limits));
        let fits = self
            .evidence_base
            .checked_add(&self.recording.used)
            .is_some_and(|used| used.admits(cost, &limits));
        match (self.recording.limit, fits) {
            (Some(_), _) => Err(InterpreterError::RecordingLimitExceeded),
            (None, true) => Ok(()),
            (None, false) => {
                self.recording.limit = Some(event);
                Err(InterpreterError::RecordingLimitExceeded)
            }
        }
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): adds the
    /// evidence of an admitted event to `used`.
    pub(super) fn add_evidence(&mut self, cost: &EvidenceUse) {
        self.recording.used = self
            .recording
            .used
            .checked_add(cost)
            .unwrap_or(EvidenceUse::UNBOUNDED);
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): refuses a
    /// prepared event after a refused event. The ticket is published, so the recording stays
    /// valid.
    fn refuse_after_limit(
        &self,
        prepared: &NativeObservationPreparation,
    ) -> Result<(), InterpreterError> {
        match self.recording.limit {
            Some(_) => {
                prepared.ticket.published.set(true);
                Err(InterpreterError::RecordingLimitExceeded)
            }
            None => Ok(()),
        }
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the attempt test
    /// of a prepared event of the row `slot`, named `Attempt{row, stage}`. An unpreparable event
    /// never fits, so it is refused without the test (recording format F5). A refused event
    /// publishes its ticket.
    fn admit_prepared(
        &mut self,
        prepared: &NativeObservationPreparation,
        cost: &EvidenceUse,
        slot: Option<usize>,
    ) -> Result<(), InterpreterError> {
        let event = RefusedEvent::Attempt {
            row: slot.unwrap_or(0),
            stage: prepared.occurrence.stage,
        };
        let admitted = match prepared.unpreparable {
            true => Err(self.refuse_evidence(event)),
            false => self.admit_evidence(cost, event),
        };
        admitted.inspect_err(|_| {
            prepared.ticket.published.set(true);
        })
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format
    /// F5): refuses an event that has no fitting cost. The first refused event stays the named one
    /// (the sticky refusal).
    pub(super) fn refuse_evidence(&mut self, event: RefusedEvent) -> InterpreterError {
        self.recording.limit.get_or_insert(event);
        InterpreterError::RecordingLimitExceeded
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the evidence of
    /// an attempt: its occurrence with the path delta from the previous attempt, its observation,
    /// its decision byte and its restorations in the recording, and its link in the journal.
    // Changed by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1 (d)):
    // the evidence takes the scope flag of the attempt. It was:
    // fn attempt_evidence(&self, prepared: &NativeObservationPreparation) -> EvidenceUse {
    fn attempt_evidence(
        &self,
        prepared: &NativeObservationPreparation,
        flag: Option<usize>,
    ) -> EvidenceUse {
        let previous = self
            .recording
            .attempts
            .last()
            .map(|attempt| attempt.occurrence.path.as_slice());
        let segments = evidence::new_segments(&prepared.occurrence.path, previous);
        evidence::attempt_use(
            segments,
            prepared.occurrence.stage,
            &prepared.observation,
            &prepared.restorations,
            // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S2 (b), point 5): the
            // scope flag and the firing field are part of A_t.
            // Changed by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point
            // 1 (d)): the flag of the attempt's firing scope. It was:
            // None,
            flag,
            prepared.firing.as_ref(),
            // Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution; decision 6):
            // every recording of play is budget V5, which writes the mask of a COMM row.
            true,
        )
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the evidence of
    /// a retry: its occurrence, its observation and its two indices in the recording, and its link
    /// in the journal. The retries follow the last attempt on the wire, so the first retry counts
    /// its whole path (the bound of its delta).
    fn retry_evidence(&self, prepared: &NativeObservationPreparation) -> EvidenceUse {
        let previous = self
            .recording
            .retries
            .last()
            .map(|retry| retry.occurrence.path.as_slice());
        let segments = evidence::new_segments(&prepared.occurrence.path, previous);
        // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution; decision 6):
        // every recording of play is budget V5. It was:
        // evidence::retry_use(segments, prepared.occurrence.stage, &prepared.observation)
        evidence::retry_use(
            segments,
            prepared.occurrence.stage,
            &prepared.observation,
            true,
        )
    }

    pub(super) fn ensure_recording_complete(&self) -> Result<(), InterpreterError> {
        if self.replay_bound
            || self.recording.pending.load(Ordering::Acquire) != 0
            || self.recording.invalid.load(Ordering::Acquire)
        {
            return Err(recording_error("native budget recording is incomplete"));
        }
        Ok(())
    }

    pub(super) fn capture_recording(&self) -> Result<NativeBudgetRecording, InterpreterError> {
        self.ensure_recording_complete()?;
        // Changed by C7b (DR-86): the captured occurrences name trie nodes, so
        // no path is copied. capture_paths charges the trie it builds.
        // let path_bytes = self
        //     .recording
        //     .occurrences
        //     .keys()
        //     .try_fold(0usize, |total, row| {
        //         total.checked_add(row.depth.checked_mul(size_of::<(u64, u64)>())?)
        //     })
        //     .ok_or(InterpreterError::HostWorkRejected)?;
        // let bytes = size_of::<NativeBudgetAttempt>()
        //     .checked_add(size_of::<NativeBudgetRetry>())
        //     .and_then(|record_bytes| count.checked_mul(record_bytes))
        //     .and_then(|bytes| bytes.checked_mul(2))
        //     .and_then(|bytes| bytes.checked_add(path_bytes))
        //     .ok_or(InterpreterError::HostWorkRejected)?;
        // work(&self.host_work, HostWorkDimension::SearchStateBytes, bytes)?;
        // work(
        //     &self.host_work,
        //     HostWorkDimension::VerificationBytes,
        //     path_bytes,
        // )?;
        let paths = self.capture_paths()?;
        let mut attempts = Vec::with_capacity(self.recording.attempts.len());
        for (row, path) in self.recording.attempts.iter().zip(&paths.attempts) {
            attempts.push(NativeBudgetAttempt {
                occurrence: NativeBudgetOccurrence {
                    session: row.occurrence.session,
                    path: *path,
                    stage: row.occurrence.stage,
                },
                observation: Arc::clone(&row.observation),
                granted: row.granted,
                // Added by G3 (DR-135, S4).
                owner_refused: row.owner_refused,
                // Added by G3 (DR-135, S4 review).
                restorations: Arc::clone(&row.restorations),
                // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S2 (b), point 5).
                scope: row.scope,
                firing: row.firing.clone(),
            });
        }
        let mut retries = Vec::with_capacity(self.recording.retries.len());
        for (row, path) in self.recording.retries.iter().zip(&paths.retries) {
            retries.push(NativeBudgetRetry {
                occurrence: NativeBudgetOccurrence {
                    session: row.occurrence.session,
                    path: *path,
                    stage: row.occurrence.stage,
                },
                observation: Arc::clone(&row.observation),
                accepted_attempt: row.accepted_attempt,
                fresh_before: row.fresh_before,
            });
        }
        // Added by G3 (DR-135, S4): the owner table of the run (R3).
        // Changed by the ca-canary merge of 2026-11-28 (group C, option G; C1 owner-table switch;
        // recording-format revision 2, F10 G item 2): the record copies the binding's entries with
        // their custody keys and funded bytes. It was:
        // let owner_table = match self.reservation.owners() {
        //     Some(owners) => {
        //         let entries = owners.table().entries();
        //         let mut table = Vec::with_capacity(entries.len());
        //         table.extend(entries.iter().map(|(_, entry)| entry.clone()));
        //         Arc::from(table)
        //     }
        //     None => Arc::from([]),
        // };
        let owner_table = match self.reservation.owners() {
            Some(owners) => Arc::from(owners.table().entries()),
            None => Arc::from([]),
        };
        Ok(NativeBudgetRecording {
            session: self.session,
            attempts: attempts.into(),
            retries: retries.into(),
            used: self.reservation.used(),
            paths: Arc::new(paths.trie),
            // Added by G3 (DR-135, S4).
            owner_table,
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a).
            limit: self.recording.limit,
            budget_v5: true,
        })
    }
}
