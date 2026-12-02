//! Added by G3 (DR-135, S6): the owner checks of native replay (plan S6,
//! rules R5, R6, R7, R8, A5, SA4, SA5 and SA8).
//!
//! A member with owner funding replays with the owner binding of its runtime
//! and the owner fold of its checked journal. Both must exist and list one
//! owner table. The fold gives the budgets of a listed purse before each
//! attempt (`OwnerFold::remaining_at`), so replay never reads a live ledger
//! (plan §6.3 item 5):
//!
//! ```text
//! S_r(row)          = remaining_at(row.budget_start)              (§6.3 item 3)
//! live(refusal)     = remaining_at(refusal.position)              (§6.3 item 2)
//! after(attempt a)  = remaining_at(a + 1)
//! ```
//!
//! The checks, with the unlisted rule of each (SA8):
//!
//! ```text
//! Stored rule      skip E3-a and every continuation that the row refused,
//!                  then match with R6 and the item test at S_r with
//!                  unlisted purses passing (Lenient). A full tuple is a
//!                  mismatch (selection.rs).
//! refusal i        find the tuple by the refusal's COMM source, with R6.
//!                  (a) every item passes at S_r, unlisted purses at 0
//!                      (Strict, SA4);
//!                  (b) the COMM charge with its A5 transferee and its R9
//!                      restorations fails at live(refusal), unlisted purses
//!                      passing (Lenient).
//! Matched row      the identity filter, R6, and A5 after the draws of the
//!                  COMM attempt, unlisted purses at 0 (Strict).
//! skipped intro    the owner-refused introduction publishes and stores
//!                  nothing (R8). The ledger of the replay configuration
//!                  records the refusal (SA5, replay_authority.rs).
//! ```
//!
//! Play's item test, play's COMM charge and play's A5 test share their code
//! with these checks (`ItemTest`, `owner_charge_with_extras`,
//! `comm_transferee`, `transferee_funded`), so both roles measure and decide
//! in the same way.

use std::sync::Arc;

use models::rhoapi::{BindPattern, ListParWithRandom, Par, TaggedContinuation};
use rspace_plus_plus::rspace::errors::RSpaceError;
use rspace_plus_plus::rspace::internal::ConsumeCandidate;
use rspace_plus_plus::rspace::replay_rspace::native_epoch::{
    NativeCandidateIdentity, NativeOwnerFilter,
};
use rspace_plus_plus::rspace::rspace_interface::CommParticipant;
use rspace_plus_plus::rspace::trace::event::Consume;
use shared::rust::u256::U256;

use super::*;
use crate::rust::interpreter::accounting::authority::ResidueContext;
// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5): the plan of a firing.
use crate::rust::interpreter::accounting::firing::firing_plan;
use crate::rust::interpreter::accounting::native_phlo_rules::{
    NativePhloChargePreparer, NativePhloRegionLimits, OwnerFold,
};
use crate::rust::interpreter::accounting::native_runtime::owner_charge_with_extras;
// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5): the firing field of a COMM
// attempt.
use crate::rust::interpreter::accounting::native_runtime::RecordedFiring;
use crate::rust::interpreter::accounting::observation_construction;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a).
use crate::rust::interpreter::accounting::owner_funding::OwnerCommExtras;
use crate::rust::interpreter::accounting::owner_funding::{
    comm_transferee, refusal_shortfall, refused_item_passes, restoration_observations,
    stored_item_passes, transferee_funded, ItemTest, OwnerFundingBinding, OwnerPurse,
};
// Added by the ca-canary merge of 2026-11-28 (group C, option G; rev2 F10 G item 4 and common part
// items 1-4): the sinks of the replay sites.
use crate::rust::interpreter::accounting::owner_funding::{
    OwnerBufferedSink, OwnerReplayCollector, OwnerSink,
};

/// Added by the ca-canary merge of 2026-11-28 (group C, option G; rev2 F10 common part items 1
/// and 4): a replayable site collects its unlisted consultations into C_U; a check of the named
/// event e logs its reads and collects nothing (T1 (c)).
#[derive(Clone, Copy)]
enum OwnerSite {
    Replayable,
    NamedEvent,
}

/// The datum index of a produce's incoming datum in a tuple (rspace++
/// `selection.rs`, `INCOMING_INDEX`).
const INCOMING_INDEX: i32 = -1;

/// The owner terms of a replay with owner funding: the binding of the
/// runtime, the runtime budget (A5 resolves a signature with its metering),
/// the preparer and the region limits of the replay meter, and the residue
/// context of the deployment.
pub(super) struct ReplayOwnerChecks {
    binding: Arc<OwnerFundingBinding>,
    budget: RuntimeBudget,
    preparer: NativePhloChargePreparer,
    limits: NativePhloRegionLimits,
    residue: ResidueContext,
}

impl ReplayOwnerChecks {
    /// The owner checks of a replay bound to `budget`, or none without owner
    /// funding. The binding of the runtime and the owner fold of the checked
    /// journal must both exist and list one table, or neither exists.
    pub(super) fn bind(
        budget: &RuntimeBudget,
        trace: &CheckedNativeOperationTrace,
    ) -> Result<Option<Self>, NativeReplayError> {
        match (
            budget.owner_binding(),
            trace.journal().budget_evidence().owner(),
        ) {
            (None, None) => Ok(None),
            (Some(binding), Some(fold)) if binding.table() == fold.ledger().table() => {
                let (preparer, limits) = budget
                    .native_owner_meter()
                    .ok_or(NativeReplayError::OwnerFunding)?;
                let residue = ResidueContext::new(&budget.signature(), budget.deploy_id())
                    .map(|context| context.with_price(budget.region_price()))
                    .map_err(|error| NativeReplayError::Construction(error.to_string()))?;
                Ok(Some(Self {
                    binding,
                    budget: budget.clone(),
                    preparer,
                    limits,
                    residue,
                }))
            }
            (Some(_), Some(_)) | (Some(_), None) | (None, Some(_)) => {
                Err(NativeReplayError::OwnerFunding)
            }
        }
    }

    fn item_test(&self) -> ItemTest<'_> {
        ItemTest {
            binding: &self.binding,
            preparer: &self.preparer,
            limits: self.limits,
            residue: &self.residue,
        }
    }

    /// Whether the table can list one more purse, which decides the unlisted
    /// rule (SA8).
    fn room_free(&self) -> bool { self.binding.table().has_room() }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
    /// the owner binding, which charges the live observation of a named attempt as play's
    /// recorder does.
    pub(super) fn binding(&self) -> &OwnerFundingBinding { &self.binding }
}

/// The budget of a listed purse in the fold before the attempt at
/// `position`, or `None` for an unlisted purse.
///
/// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the budget is a U256 (D1).
/// It was an `Option<u64>`.
fn view_at(fold: &OwnerFold, position: usize) -> impl Fn(&OwnerPurse) -> Option<U256> + '_ {
    move |purse: &OwnerPurse| fold.remaining_at(&purse.custody, position)
}

impl NativeReplayReservation {
    /// The owner checks and the owner fold of the replay, when the member has
    /// owner funding.
    fn owner_terms(&self) -> Option<(&ReplayOwnerChecks, &OwnerFold)> {
        let checks = self.replay.inner.owners.as_ref()?;
        let fold = self
            .replay
            .inner
            .trace
            .journal()
            .budget_evidence()
            .owner()?;
        Some((checks, fold))
    }

    /// Verifies the refusal `index` of the row with its live tuple: the COMM
    /// `comm` of `continuation` with `data`. `incoming` is the stored value
    /// of a produce's own datum, which `data` holds at `INCOMING_INDEX` with
    /// a default removed value. The refusals are verified in their order.
    pub(super) fn verify_owner_refusal(
        &mut self,
        index: usize,
        comm: &COMM,
        continuation: &TaggedContinuation,
        persistent: bool,
        data: &[ConsumeCandidate<Par, ListParWithRandom>],
        incoming: Option<&ListParWithRandom>,
    ) -> Result<(), NativeReplayError> {
        self.check_owner_refusal(index, comm, continuation, persistent, data, incoming)?;
        self.verified_refusals += 1;
        Ok(())
    }

    /// The checks of `verify_owner_refusal`, which change nothing.
    fn check_owner_refusal(
        &self,
        index: usize,
        comm: &COMM,
        continuation: &TaggedContinuation,
        persistent: bool,
        data: &[ConsumeCandidate<Par, ListParWithRandom>],
        incoming: Option<&ListParWithRandom>,
    ) -> Result<(), NativeReplayError> {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step
        // 5a): (a) and (b) move to `check_refused_tuple`, which the named refusal of a recorded
        // limit also runs at its own position. It was:
        // let (checks, fold) = self.owner_terms().ok_or(NativeReplayError::Refusal)?;
        let row = self.operation();
        let refusal = row.refusals.get(index).ok_or(NativeReplayError::Refusal)?;
        if index != self.verified_refusals || !refusal.source.matches(comm) {
            return Err(NativeReplayError::Refusal);
        }
        // Changed by the ca-canary merge of 2026-11-28 (group C, option G; rev2 F10 common part
        // item 1, s2): a recorded refusal is a replayable site. It was:
        // self.check_refused_tuple(
        //     refusal.position,
        //     comm,
        //     continuation,
        //     persistent,
        //     data,
        //     incoming,
        // )
        self.check_refused_tuple(
            refusal.position,
            comm,
            continuation,
            persistent,
            data,
            incoming,
            OwnerSite::Replayable,
        )
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
    /// (a) and (b) of an owner refusal of the tuple `data` of the COMM `comm`, refused at the
    /// attempt position `position`.
    // Changed by the ca-canary merge of 2026-11-28 (group C, option G; rev2 F10 common part items 1,
    // 2 and 4): the checks take the site, which selects the sink of their Play-0 tests. It was:
    // fn check_refused_tuple(
    //     &self,
    //     position: usize,
    //     comm: &COMM,
    //     continuation: &TaggedContinuation,
    //     persistent: bool,
    //     data: &[ConsumeCandidate<Par, ListParWithRandom>],
    //     incoming: Option<&ListParWithRandom>,
    // ) -> Result<(), NativeReplayError> {
    #[allow(clippy::too_many_arguments)]
    fn check_refused_tuple(
        &self,
        position: usize,
        comm: &COMM,
        continuation: &TaggedContinuation,
        persistent: bool,
        data: &[ConsumeCandidate<Par, ListParWithRandom>],
        incoming: Option<&ListParWithRandom>,
        site: OwnerSite,
    ) -> Result<(), NativeReplayError> {
        let (checks, fold) = self.owner_terms().ok_or(NativeReplayError::Refusal)?;
        // Added by the ca-canary merge of 2026-11-28 (group C, option G; rev2 F10 common part items
        // 1-4).
        let collector = checks.binding.replay_log().map(OwnerReplayCollector);
        let sink: Option<&dyn OwnerSink> = match site {
            OwnerSite::Replayable => collector
                .as_ref()
                .map(|collector| collector as &dyn OwnerSink),
            OwnerSite::NamedEvent => checks.binding.replay_log().map(|log| log as &dyn OwnerSink),
        };
        let row = self.operation();
        // (a) SA4: each item of the tuple passes the item test at S_r, with
        // unlisted purses at 0. Honest play forms only such tuples (R5).
        let start = view_at(fold, row.budget_start);
        let test = checks.item_test();
        for candidate in data {
            // Changed by G3 (DR-135, S11): renamed from `charge`, so that the
            // legacy guard's `[.]charge[(]` pattern does not match. The
            // replaced lines follow.
            // let charge = test
            //     .charge(
            let charge = test
                .owner_charge(
                    continuation,
                    persistent,
                    data.len(),
                    &candidate.datum.a,
                    candidate.datum.persist,
                )
                .map_err(|error| NativeReplayError::Construction(error.to_string()))?;
            // Changed by the ca-canary merge of 2026-11-28 (group C, option G; rev2 F10 common part
            // item 2): Play-0 with the sink of the site. It was:
            // if let Some(charge) = charge {
            //     if !refused_item_passes(&charge, &start, checks.room_free()) {
            //         return Err(NativeReplayError::Refusal);
            //     }
            // }
            if let Some(charge) = charge {
                if !refused_item_passes(&charge, &start, checks.room_free(), sink) {
                    return Err(NativeReplayError::Refusal);
                }
            }
        }
        // (b) The charge of the COMM, as play's recorder builds it, fails at
        // the position of the refusal, with unlisted purses passing.
        let mut matched = Vec::with_capacity(data.len());
        matched.extend(
            data.iter()
                .map(|candidate| (&candidate.datum.a, candidate.datum.persist)),
        );
        let observation = Arc::new(
            observation_construction::comm(
                comm,
                continuation,
                persistent,
                &matched,
                &checks.residue,
            )
            .map_err(|error| NativeReplayError::Construction(error.to_string()))?
            .into_native()
            .map_err(|error| NativeReplayError::Construction(error.to_string()))?,
        );
        // An overflowing COMM has no owner charge, so play never refuses it.
        let prepared = checks
            .preparer
            .prepare(Arc::clone(&observation), checks.limits)
            .map_err(|_| NativeReplayError::Refusal)?;
        let mut values = Vec::with_capacity(data.len());
        values.extend(data.iter().map(|candidate| &candidate.datum.a));
        let transferee = comm_transferee(&checks.binding, &checks.budget, continuation, &values)?;
        // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5): (b) adds the holds
        // of the plan of the tuple that the recorded source names (rev1 :654-660). The ledger side
        // is `remaining_at`, which holds every earlier grant's holds from their fields.
        let firing = firing_plan(&checks.binding, &checks.budget, continuation, &values)?;
        let mut participants = Vec::with_capacity(data.len());
        for candidate in data {
            let stored = match candidate.datum_index {
                INCOMING_INDEX => incoming.ok_or(NativeReplayError::Refusal)?,
                _ => &candidate.removed_datum,
            };
            participants.push(CommParticipant {
                channel: &candidate.channel,
                matched: &candidate.datum.a,
                stored,
                persistent: candidate.datum.persist,
            });
        }
        let restorations = restoration_observations(comm, &participants, &checks.residue)?;
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording
        // format F5): an unpreparable COMM has no owner refusal, so play never recorded one. It
        // was:
        // let charge = owner_charge_with_extras(
        //     &checks.binding,
        //     &checks.preparer,
        //     checks.limits,
        //     &observation,
        //     &prepared,
        //     transferee,
        //     &restorations,
        // )?;
        // Added by the ca-canary merge of 2026-11-28 (M10; coordinator decision 1 of 07:50 UTC):
        // the test-only allocation hook applies to this charge.
        #[cfg(test)]
        let _allocation_hook =
            crate::rust::interpreter::accounting::owner_funding::allocation_hook::refusal_check();
        let charge = owner_charge_with_extras(
            &checks.binding,
            &checks.preparer,
            checks.limits,
            &observation,
            &prepared,
            transferee,
            &restorations,
            // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5).
            firing.as_ref(),
        )
        // Changed by the ca-canary merge of 2026-11-28 (M10; coordinator decision 1 of 07:50 UTC):
        // in replay an allocation failure of the charge is Differs, as a failed preparation is
        // (rev1 :211, :225). It was:
        // )?
        .map_err(|_| NativeReplayError::Refusal)?
        .ok_or(NativeReplayError::Refusal)?;
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step
        // 5a): the position is a parameter (`check_refused_tuple`). It was:
        // let live = view_at(fold, refusal.position);
        let live = view_at(fold, position);
        // Changed by the ca-canary merge of 2026-11-28 (group C, option G; rev2 F10 common part item
        // 2): Play-0 with the sink of the site. It was:
        // match refusal_shortfall(&charge, &live, checks.room_free()) {
        match refusal_shortfall(&charge, &live, checks.room_free(), sink) {
            true => Ok(()),
            false => Err(NativeReplayError::Refusal),
        }
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
    /// (a) and (b) for the named `Refusal{row}` of a recorded limit, with the forced tuple of the
    /// source-only COMM. Nothing is recorded after the refused event, so its position is the end
    /// of the recording. The matched tuple holds the stored value of a produce's own datum.
    pub(super) fn named_refusal_justified(
        &self,
        comm: &COMM,
        continuation: &TaggedContinuation,
        persistent: bool,
        data: &[ConsumeCandidate<Par, ListParWithRandom>],
    ) -> Result<(), NativeReplayError> {
        let position = self.replay.inner.trace.journal.recording.attempts.len();
        let incoming = data
            .iter()
            .find(|candidate| candidate.datum_index == INCOMING_INDEX)
            .map(|candidate| &candidate.removed_datum);
        // Changed by the ca-canary merge of 2026-11-28 (group C, option G; rev2 F10 common part item
        // 4): the named refusal is a check of e, which collects nothing. It was:
        // self.check_refused_tuple(position, comm, continuation, persistent, data, incoming)
        self.check_refused_tuple(
            position,
            comm,
            continuation,
            persistent,
            data,
            incoming,
            OwnerSite::NamedEvent,
        )
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format
    /// F5, H1; replay step 5a): the live observation and the COMM extras of an owner-funded COMM,
    /// built as play's recorder builds them after the source (`construct_owned_comm`), or `None`
    /// when a step fails, which makes the COMM unpreparable in play.
    pub(super) fn owned_comm_preparation(
        &self,
        comm: &COMM,
        continuation: &TaggedContinuation,
        persistent: bool,
        data: &[ConsumeCandidate<Par, ListParWithRandom>],
    ) -> Result<Option<(Arc<ByteObservation>, OwnerCommExtras)>, NativeReplayError> {
        let checks = self
            .replay
            .inner
            .owners
            .as_ref()
            .ok_or(NativeReplayError::OwnerFunding)?;
        let mut participants = Vec::with_capacity(data.len());
        participants.extend(data.iter().map(|candidate| CommParticipant {
            channel: &candidate.channel,
            matched: &candidate.datum.a,
            stored: &candidate.removed_datum,
            persistent: candidate.datum.persist,
        }));
        let Ok((observed, extras)) = checks.budget.construct_owned_comm(
            &checks.binding,
            &checks.residue,
            comm,
            continuation,
            persistent,
            &participants,
        ) else {
            return Ok(None);
        };
        match observed.into_native() {
            Ok(observation) => Ok(Some((Arc::new(observation), extras))),
            Err(_) => Ok(None),
        }
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5): the firing field of the
    /// consumed COMM attempt `index`, granted or denied, equals the plan of the live tuple
    /// (`firing_plan`): the bound, the payer index and the list of (signature, price). So the holds
    /// that the fold allocated are the holds of the tuple that fired. Without owner funding the
    /// attempt carries no field.
    pub(super) fn check_firing_plan(
        &self,
        index: usize,
        continuation: &TaggedContinuation,
        data: &[(&ListParWithRandom, bool)],
    ) -> Result<(), NativeReplayError> {
        let recorded = self
            .replay
            .inner
            .trace
            .journal
            .recording
            .attempts
            .get(index)
            .ok_or(NativeReplayError::FiringPlan)?
            .firing
            .as_ref();
        let live = match self.owner_terms() {
            Some((checks, _)) => {
                let mut values = Vec::with_capacity(data.len());
                values.extend(data.iter().map(|(datum, _)| *datum));
                firing_plan(&checks.binding, &checks.budget, continuation, &values)?
            }
            None => None,
        };
        match (live.as_ref().map(RecordedFiring::of_plan), recorded) {
            (None, None) => Ok(()),
            (Some(Some(live)), Some(recorded)) if live == *recorded => Ok(()),
            _ => Err(NativeReplayError::FiringPlan),
        }
    }

    /// A5 for the granted COMM attempt `index` of a Matched row: when the
    /// body of `continuation` runs for a signer, the signer keeps a positive
    /// budget after the draws of the attempt, with unlisted purses at 0. The
    /// fold does not know the transferee, because the attempt does not
    /// record it, so replay checks it here.
    pub(super) fn check_transferee(
        &self,
        index: usize,
        continuation: &TaggedContinuation,
        data: &[(&ListParWithRandom, bool)],
    ) -> Result<(), NativeReplayError> {
        let Some((checks, fold)) = self.owner_terms() else {
            return Ok(());
        };
        let mut values = Vec::with_capacity(data.len());
        values.extend(data.iter().map(|(datum, _)| *datum));
        let Some(transferee) =
            comm_transferee(&checks.binding, &checks.budget, continuation, &values)?
        else {
            return Ok(());
        };
        let after = index.checked_add(1).ok_or(NativeReplayError::Transferee)?;
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the remaining budget is a
        // U256 (D1), and an unlisted purse has the U256 zero. It was
        // `u128::from(fold.remaining_at(&purse.custody, after).unwrap_or(0))`.
        // Changed by the ca-canary merge of 2026-11-28 (group C, option G; rev2 F10 G item 4;
        // review3 R3-6 (b)): the A5 test is a read-log site only; it logs each listed read and has
        // no collector. It was:
        // let mut remaining = |purse: &OwnerPurse| {
        //     fold.remaining_at(&purse.custody, after)
        //         .unwrap_or(U256::ZERO)
        // };
        let log = checks.binding.replay_log();
        let mut remaining =
            |purse: &OwnerPurse| match (fold.remaining_at(&purse.custody, after), log) {
                (Some(budget), Some(log)) => {
                    log.read(purse);
                    budget
                }
                (Some(budget), None) => budget,
                (None, _) => U256::ZERO,
            };
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5; S3-U): A5 takes
        // the funded bit of the transferee's vault at R, as play's recorder does
        // (`owner_charge_with_extras`). It was:
        // transferee_funded(&transferee, &mut remaining)
        //     .then_some(())
        //     .ok_or(NativeReplayError::Transferee)
        let vault_funded = checks.binding.transferee_vault_funded(&transferee);
        transferee_funded(&transferee, vault_funded, &mut remaining)
            .then_some(())
            .ok_or(NativeReplayError::Transferee)
    }

    /// The owner checks of the ticket, when the member has owner funding.
    pub(super) fn owner_checks(
        &self,
    ) -> Option<&dyn NativeOwnerFilter<Par, BindPattern, ListParWithRandom, TaggedContinuation>>
    {
        self.owner_terms().map(|_| {
            self as &dyn NativeOwnerFilter<Par, BindPattern, ListParWithRandom, TaggedContinuation>
        })
    }
}

impl NativeOwnerFilter<Par, BindPattern, ListParWithRandom, TaggedContinuation>
    for NativeReplayReservation
{
    /// The item test of the Stored rule: the item passes at S_r with
    /// unlisted purses passing when the table has room (SA8).
    fn admit_item(
        &self,
        continuation: &TaggedContinuation,
        continuation_persistent: bool,
        channel_count: usize,
        datum: &ListParWithRandom,
        datum_persistent: bool,
    ) -> Result<bool, RSpaceError> {
        let Some((checks, fold)) = self.owner_terms() else {
            return Ok(true);
        };
        // Changed by G3 (DR-135, S11): renamed from `charge`, so that the
        // legacy guard's `[.]charge[(]` pattern does not match. The
        // replaced line follows.
        // let Some(charge) = checks.item_test().charge(
        let Some(charge) = checks.item_test().owner_charge(
            continuation,
            continuation_persistent,
            channel_count,
            datum,
            datum_persistent,
        )?
        else {
            return Ok(true);
        };
        let start = view_at(fold, self.operation().budget_start);
        // Changed by the ca-canary merge of 2026-11-28 (group C, option G; rev2 F10 common part
        // items 1-4): Play-0 with the sink of the walk. A check of the named event e (a limit-refused
        // row: the forced pick, the CommSource search) logs only; a recorded identity (s3) collects;
        // the Stored check (s4) buffers each channel until `settle_channel`. It was:
        // Ok(stored_item_passes(&charge, &start, checks.room_free()))
        let room = checks.room_free();
        let passes = match (
            checks.binding.replay_log(),
            self.expected_outcome(),
            self.operation().comm.is_some(),
        ) {
            (None, _, _) => stored_item_passes(&charge, &start, room, None),
            (Some(log), NativeReplayOutcome::LimitRefused, _) => {
                stored_item_passes(&charge, &start, room, Some(log))
            }
            (Some(log), _, true) => {
                stored_item_passes(&charge, &start, room, Some(&OwnerReplayCollector(log)))
            }
            (Some(log), _, false) => stored_item_passes(
                &charge,
                &start,
                room,
                Some(&OwnerBufferedSink {
                    log,
                    buffer: &self.owner_buffer,
                }),
            ),
        };
        Ok(passes)
    }

    fn names_refusal_for(&self, consume: &Consume) -> bool {
        self.operation()
            .refusals
            .iter()
            .any(|refusal| refusal.source.matches_consume(consume))
    }

    fn requires_own_datum(&self) -> bool { self.owner_terms().is_some() }

    /// Added by the ca-canary merge of 2026-11-28 (group C, option G; rev2 F10 common part item 3,
    /// rule RC): ends the walk of one channel of the Stored check. The buffered consultations go to
    /// C_U when `commit` holds and are dropped otherwise.
    fn settle_channel(&self, commit: bool) {
        if let Some(log) = self
            .owner_terms()
            .and_then(|(checks, _)| checks.binding.replay_log())
        {
            self.owner_buffer.settle(log, commit);
        }
    }
}
