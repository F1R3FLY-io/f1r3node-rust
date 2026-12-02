// Added by G3 (DR-135, S4): the owner ledger keeps its reservations by
// identity.
// Changed by G3 (DR-135, G-4): each identity keeps its reservations in order.
// use std::collections::{BTreeMap, BTreeSet};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use models::rhoapi::cost_signature::Value;
use models::rhoapi::CostSignature;
use shared::rust::u256::U256;
use thiserror::Error;

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): the preparation
// splits the COMM dimension. It was:
// use super::{
//     NativePhloMeasurementError, NativePhloRegionError, NativePhloRegionLimits, NativePhloRuleError,
//     NativePhloRules,
// };
use super::{
    NativePhloDimension, NativePhloMeasurementError, NativePhloRegionError, NativePhloRegionLimits,
    NativePhloRuleError, NativePhloRules,
};
// Changed by G3 (DR-135, S4): the owner ledger keeps its budgets in a
// resource multiset.
// use crate::rust::interpreter::accounting::authority::AuthorityError;
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the owner ledger keeps token
// multisets of U256 amounts (D1).
// use crate::rust::interpreter::accounting::authority::{AuthorityError, ResourceMultiset};
use crate::rust::interpreter::accounting::authority::{AuthorityError, TokenMultiset};
use crate::rust::interpreter::accounting::byte_receipts::{
    ByteObservation, ByteObservationSnapshot,
};
use crate::rust::interpreter::accounting::monetary_allocation::FundingSearchError;
// Added by G3 (DR-135, S4): the owner part of the meter.
// Changed by G3 (DR-135, G-4): the ledger keeps the draws of each part.
// use crate::rust::interpreter::accounting::owner_funding::{
//     allocate, OwnerCharge, OwnerNotes, OwnerPurse, OwnerShortfall, OwnerTable, UnlistedRule,
// };
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): the ledger keeps
// the COMM and byte sums of each purse. It was:
// use crate::rust::interpreter::accounting::owner_funding::{
//     allocate, allocate_parts, OwnerCharge, OwnerDraws, OwnerNotes, OwnerPurse, OwnerShortfall,
//     OwnerTable, UnlistedRule,
// };
// Changed by the ca-canary merge of 2026-11-28 (group C, option G; rev2 §3): the allocations take
// an `OwnerSink`, and the ledger keeps the smallest signature of each billed purse. It was:
// use crate::rust::interpreter::accounting::owner_funding::{
//     add_purse_totals, allocate, allocate_parts, OwnerCharge, OwnerDraws, OwnerNotes, OwnerPurse,
//     OwnerPurseTotals, OwnerShortfall, OwnerTable, UnlistedRule,
// };
use crate::rust::interpreter::accounting::owner_funding::{
    add_purse_totals, allocate, allocate_parts, keep_smallest_signature, OwnerCharge, OwnerDraws,
    OwnerPurse, OwnerPurseSet, OwnerPurseTotals, OwnerRegionShare, OwnerShortfall, OwnerSink,
    OwnerTable, UnlistedRule,
};
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 16; step 5): the owner shares that
// leave the client κ of `native_kappa`.
use crate::rust::interpreter::accounting::owner_funding::{
    prepared_owner_charge, OwnerFundingBinding,
};
use crate::rust::interpreter::accounting::phlo_controls::{
    CheckedPhloControls, PhloScheduleBinding,
};

mod budget_trace;
// Changed by G3 (DR-135, S4): the fold also returns the owner ledger.
// pub(in crate::rust::interpreter::accounting) use budget_trace::CheckedNativeBudgetEvidence;
// Changed by G3 (DR-135, S6): replay reads the owner fold.
// pub(in crate::rust::interpreter::accounting) use budget_trace::{
//     CheckedNativeBudgetEvidence, OwnerFoldInput,
// };
pub(in crate::rust::interpreter::accounting) use budget_trace::{
    CheckedNativeBudgetEvidence, OwnerFold, OwnerFoldInput,
};
pub use budget_trace::{
    CheckedNativeBudgetTrace, NativeAttemptStage, NativeBudgetAttempt, NativeBudgetOccurrence,
    NativeBudgetReplayDecision, NativeBudgetTraceError, NativeBudgetTraceLimits,
};

#[derive(Debug, Error)]
pub enum NativePhloExecutionError {
    #[error(transparent)]
    Measurement(#[from] NativePhloMeasurementError),
    #[error(transparent)]
    Region(#[from] NativePhloRegionError),
    #[error(transparent)]
    Rule(#[from] NativePhloRuleError),
    #[error(transparent)]
    Authority(#[from] AuthorityError),
    #[error(transparent)]
    Work(#[from] FundingSearchError),
    #[error("native execution controls differ from the selected schedule")]
    ControlsMismatch,
    #[error("native execution charge belongs to another execution contract")]
    ContractMismatch,
    #[error("native execution charge arithmetic overflow")]
    Overflow,
    #[error("native execution exceeds the approved resource bound")]
    BoundExceeded,
    /// Added by DR-113: a signed-limit bound differs from the signed limit.
    #[error("a signed-limit resource bound must equal the signed phlo limit")]
    BoundSourceMismatch,
}

/// Added by DR-113: the source of the scalar resource bound of a native
/// execution contract. Exhaustion of the signed limit is a classified user
/// failure. Exhaustion of a certified bound is a certificate failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeBoundSource {
    /// The bound is the signed phlo limit of the offer.
    SignedLimit,
    /// The bound is a certified bound on the demand of the offer.
    Certificate,
}

#[derive(Debug)]
pub struct NativePhloExecutionContract<'a> {
    controls: CheckedPhloControls<'a>,
    policy: Arc<NativePhloExecutionPolicy>,
}

#[derive(Debug)]
struct NativePhloExecutionPolicy {
    rules: NativePhloRules,
    weights: Vec<u64>,
    bound: u64,
    /// Added by DR-113.
    bound_source: NativeBoundSource,
}

#[derive(Clone, Debug)]
pub struct PreparedNativePhloCharge {
    policy: Arc<NativePhloExecutionPolicy>,
    observation: Arc<ByteObservation>,
    usage: u64,
    /// Added by G3 (DR-135): the usage of each region of the observation's
    /// authority, by position. The entries sum to `usage` (R4).
    region_usages: Arc<[u64]>,
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): the COMM part of
    /// each entry of `region_usages`, by position.
    region_comm_usages: Arc<[u64]>,
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the quantity of
    /// each native dimension of the observation, in the order of `NativePhloDimension::ALL`:
    /// its COMM count and its introduction, transfer and trace bytes (S7).
    quantities: [u64; 4],
    /// Added by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict B''): the usage with
    /// each region counted once, without its units. The run bound counts it (F:329, F:334,
    /// F:343).
    once_usage: u64,
}

#[derive(Debug)]
pub struct NativePhloReservation {
    policy: Arc<NativePhloExecutionPolicy>,
    used: u64,
    /// Added by G3 (DR-135, S11): the usage that the caller's bound counts:
    /// the total without the owner shares at a price of 1 or more (item 13).
    /// `used` stays the total of every granted charge.
    client_used: u64,
    /// Added by G3 (DR-135, S4): the owner ledger of a run with owner
    /// funding (R11). None keeps the meter of dev.
    owners: Option<OwnerReservation>,
}

/// Added by G3 (DR-135, G-4): a restoration that a granted peek COMM
/// reserved: its owner charge, which the COMM computed from the observation
/// of the restoration, and the draws that the COMM took for it from the
/// remaining budgets. The granted introduction of the restoration bills the
/// draws.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ReservedRestoration {
    charge: OwnerCharge,
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the draws are REV, a token
    // multiset (D1). It was a `ResourceMultiset`.
    draws: TokenMultiset<[u8; 32]>,
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): the COMM and byte
    /// sums of each purse in `draws`.
    totals: BTreeMap<[u8; 32], OwnerPurseTotals>,
}

/// Added by G3 (DR-135, S4): the owner part of the meter (R3, R4, R8, R9).
/// It keeps the remaining budget of each purse that the owner table T lists,
/// the draws so far, the owner phlo and REV that the run took over from its
/// client, the restorations that granted peek COMMs paid for, and the
/// introductions that their owners could not pay. Play changes it in the
/// critical section of each attempt. The fold of replay rebuilds it in the
/// recorded order of the attempts.
///
/// Changed by G3 (DR-135, G-4): the remaining budgets hold the
/// reservations. The debits, the owner phlo and the owner REV are the billed
/// sums. A granted COMM draws its shares and the shares of its restorations
/// from the remaining budgets, and bills only its own shares. The granted
/// introduction of a restoration bills its reservation and draws nothing
/// again. A reservation that no granted introduction bills stays unbilled.
#[derive(Clone, Debug)]
pub(crate) struct OwnerReservation {
    table: OwnerTable,
    /// The remaining budgets S_r. A grant replaces the multiset, so a
    /// snapshot that an operation holds never changes.
    ///
    /// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the remaining budgets,
    /// the debits and the owner REV are U256 amounts (D1). They were `ResourceMultiset`s of `u64`
    /// amounts and a `u128`. The owner phlo stays a `u64` (D2).
    remaining: Arc<TokenMultiset<[u8; 32]>>,
    debits: TokenMultiset<[u8; 32]>,
    usage: u64,
    rev: U256,
    /// Added by the ca-canary merge of 2026-12-01 (R-21; arbitration of 2026-11-30, section 3,
    /// R21-1): the billed usage of the shares at a price of 1 or more, each leaf counted
    /// (`OwnerCharge::priced_usage`), the owner term of the metered identity (`OwnerTotals`).
    priced_usage: u64,
    // Changed by G3 (DR-135, G-4): each reservation keeps its charge and its
    // draws, in the order of the grants.
    // /// The restorations that granted peek COMMs paid for, counted by their
    // /// introduction identity (R9). Two peeks of equal data restore two data
    // /// with one identity.
    // reserved: BTreeMap<[u8; 32], usize>,
    /// The restorations that granted peek COMMs reserved and that no granted
    /// introduction billed yet, by their introduction identity, in the order
    /// of the grants (R9). Two peeks of equal data restore two data with one
    /// identity.
    reserved: BTreeMap<[u8; 32], VecDeque<ReservedRestoration>>,
    refused: BTreeSet<[u8; 32]>,
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): the billed COMM and
    /// byte sums of each purse. The REV of a purse sums to its debit.
    per_purse: BTreeMap<[u8; 32], OwnerPurseTotals>,
    /// Added by the ca-canary merge of 2026-11-28 (group C, option G; rev2 F10 G item 6; review3
    /// R3-6 (c)): the smallest signature of each purse that a grant or a billed reservation drew
    /// from, the holds included (`OwnerTotals.signatures`).
    signatures: BTreeMap<[u8; 32], CostSignature>,
}

impl OwnerReservation {
    /// The ledger at the start of a run: each listed purse has its budget.
    pub(crate) fn new(table: OwnerTable) -> Self {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the budgets are U256 (D1).
        // The ledger was built with `entry.budget > 0`, `ResourceMultiset` and `rev: 0`.
        let mut remaining = BTreeMap::new();
        for (custody, entry) in table.entries() {
            if !entry.budget.is_zero() {
                remaining.insert(*custody, entry.budget);
            }
        }
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): the ledger
        // starts with no billed sum of any purse. It was:
        // Self {
        //     table,
        //     remaining: Arc::new(TokenMultiset(remaining)),
        //     debits: TokenMultiset::default(),
        //     usage: 0,
        //     rev: U256::ZERO,
        //     reserved: BTreeMap::new(),
        //     refused: BTreeSet::new(),
        // }
        Self {
            table,
            remaining: Arc::new(TokenMultiset(remaining)),
            debits: TokenMultiset::default(),
            usage: 0,
            rev: U256::ZERO,
            // Added by the ca-canary merge of 2026-12-01 (R-21; arbitration of 2026-11-30,
            // section 3, R21-1).
            priced_usage: 0,
            reserved: BTreeMap::new(),
            refused: BTreeSet::new(),
            per_purse: BTreeMap::new(),
            // Added by the ca-canary merge of 2026-11-28 (group C, option G; rev2 F10 G item 6).
            signatures: BTreeMap::new(),
        }
    }

    pub(crate) fn table(&self) -> &OwnerTable { &self.table }

    /// The remaining budgets S_r of the listed purses. Later grants do not
    /// change the snapshot.
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a token multiset (D1).
    pub(crate) fn snapshot(&self) -> Arc<TokenMultiset<[u8; 32]>> { Arc::clone(&self.remaining) }

    /// The remaining budget of a listed purse, or None for an unlisted purse.
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a U256 budget (D1). It was
    // an `Option<u64>`.
    pub(crate) fn remaining(&self, custody: &[u8; 32]) -> Option<U256> {
        self.table.get(custody).map(|_| self.remaining.get(custody))
    }

    /// Allocates `charge` against the remaining budgets, with `rule` for an
    /// unlisted purse (SA8).
    // Changed by the ca-canary merge of 2026-11-28 (group C, option G; rev2 §3): the allocation
    // passes its consultations to `sink`. It was:
    // pub(crate) fn allocate(
    //     &self,
    //     charge: &OwnerCharge,
    //     rule: UnlistedRule,
    //     notes: Option<&OwnerNotes>,
    // ) -> Result<TokenMultiset<[u8; 32]>, OwnerShortfall> {
    //     let view = |purse: &OwnerPurse| self.remaining(&purse.custody);
    //     allocate(charge, &view, rule, self.table.has_room(), notes)
    // }
    pub(crate) fn allocate(
        &self,
        charge: &OwnerCharge,
        rule: UnlistedRule,
        sink: Option<&dyn OwnerSink>,
    ) -> Result<TokenMultiset<[u8; 32]>, OwnerShortfall> {
        let view = |purse: &OwnerPurse| self.remaining(&purse.custody);
        allocate(charge, &view, rule, self.table.has_room(), sink)
    }

    /// Added by G3 (DR-135, G-4): `allocate` with the draws of each part of
    /// the charge (`OwnerDraws`).
    // Changed by the ca-canary merge of 2026-11-28 (group C, option G; rev2 §3): the allocation
    // passes its consultations to `sink`. It was:
    // pub(crate) fn allocate_parts(
    //     &self,
    //     charge: &OwnerCharge,
    //     rule: UnlistedRule,
    //     notes: Option<&OwnerNotes>,
    // ) -> Result<OwnerDraws, OwnerShortfall> {
    //     let view = |purse: &OwnerPurse| self.remaining(&purse.custody);
    //     allocate_parts(charge, &view, rule, self.table.has_room(), notes)
    // }
    pub(crate) fn allocate_parts(
        &self,
        charge: &OwnerCharge,
        rule: UnlistedRule,
        sink: Option<&dyn OwnerSink>,
    ) -> Result<OwnerDraws, OwnerShortfall> {
        let view = |purse: &OwnerPurse| self.remaining(&purse.custody);
        allocate_parts(charge, &view, rule, self.table.has_room(), sink)
    }

    // Changed by G3 (DR-135, G-4): `grant` deducts the total, bills the main
    // part and reserves the restorations with their draws.
    // /// Deducts the draws of a granted charge and adds the owner phlo and REV
    // /// of the charge. On an error nothing changes.
    // pub(crate) fn apply(
    //     &mut self,
    //     draws: &ResourceMultiset<[u8; 32]>,
    //     charge: &OwnerCharge,
    // ) -> Result<(), AuthorityError> {
    //     let (usage, rev) = charge.totals()?;
    //     let usage = self
    //         .usage
    //         .checked_add(usage)
    //         .ok_or(AuthorityError::ArithmeticOverflow)?;
    //     let rev = self
    //         .rev
    //         .checked_add(rev)
    //         .ok_or(AuthorityError::ArithmeticOverflow)?;
    //     let debits = self.debits.checked_add(draws)?;
    //     let remaining = self.remaining.checked_sub(draws)?;
    //     self.remaining = Arc::new(remaining);
    //     self.debits = debits;
    //     self.usage = usage;
    //     self.rev = rev;
    //     Ok(())
    // }
    //
    // /// Reserves the restorations of a granted COMM charge (R9).
    // pub(crate) fn reserve_restorations(&mut self, charge: &OwnerCharge) {
    //     for (identity, _) in &charge.restorations {
    //         let count = self.reserved.entry(*identity).or_insert(0);
    //         *count = count.saturating_add(1);
    //     }
    // }
    //
    // /// Takes one reservation of the restoration with `identity`, when a
    // /// granted peek COMM paid for it (R9).
    // pub(crate) fn take_reservation(&mut self, identity: &[u8; 32]) -> bool {
    //     match self.reserved.get_mut(identity) {
    //         None => false,
    //         Some(count) if *count > 1 => {
    //             *count -= 1;
    //             true
    //         }
    //         Some(_) => {
    //             self.reserved.remove(identity);
    //             true
    //         }
    //     }
    // }
    //
    // /// Added by G3 (DR-135, S4 review): whether a granted peek COMM paid for
    // /// a restoration with `identity` that no introduction has taken yet (R9).
    // pub(crate) fn is_reserved(&self, identity: &[u8; 32]) -> bool {
    //     self.reserved.contains_key(identity)
    // }

    /// Added by G3 (DR-135, G-4): a granted charge with the draws `draws`
    /// that `allocate_parts` gave for it. The remaining budgets lose the
    /// total draw. The debits gain the main draws, and the owner phlo and
    /// REV gain the share totals of the main charge. Each restoration of the
    /// charge gets one reservation with its charge and its draws (R9). On an
    /// error nothing changes.
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 25; step 5): the owner
    // REV gains the billed draws, which equal the share totals except under Rule 3, where a
    // funded vault draws `amount / units` once (S3). Each purse's COMM and byte sums gain its
    // part, and each reservation keeps the sums of its draws. It was:
    // pub(crate) fn grant(
    //     &mut self,
    //     draws: &OwnerDraws,
    //     charge: &OwnerCharge,
    // ) -> Result<(), AuthorityError> {
    //     if draws.restorations.len() != charge.restorations.len() {
    //         return Err(AuthorityError::AllocationMismatch);
    //     }
    //     let (usage, rev) = charge.share_totals()?;
    //     let usage = self
    //         .usage
    //         .checked_add(usage)
    //         .ok_or(AuthorityError::ArithmeticOverflow)?;
    //     let rev = self
    //         .rev
    //         .checked_add(rev)
    //         .ok_or(AuthorityError::ArithmeticOverflow)?;
    //     let debits = self.debits.checked_add(&draws.main)?;
    //     let remaining = self.remaining.checked_sub(&draws.total)?;
    //     self.remaining = Arc::new(remaining);
    //     self.debits = debits;
    //     self.usage = usage;
    //     self.rev = rev;
    //     for ((identity, restoration), part) in charge.restorations.iter().zip(&draws.restorations) {
    //         self.reserved
    //             .entry(*identity)
    //             .or_default()
    //             .push_back(ReservedRestoration {
    //                 charge: restoration.clone(),
    //                 draws: part.clone(),
    //             });
    //     }
    //     Ok(())
    // }
    pub(crate) fn grant(
        &mut self,
        draws: &OwnerDraws,
        charge: &OwnerCharge,
    ) -> Result<(), AuthorityError> {
        if draws.restorations.len() != charge.restorations.len()
            || draws.restoration_totals.len() != charge.restorations.len()
        {
            return Err(AuthorityError::AllocationMismatch);
        }
        let (usage, _) = charge.share_totals()?;
        let usage = self
            .usage
            .checked_add(usage)
            .ok_or(AuthorityError::ArithmeticOverflow)?;
        // Added by the ca-canary merge of 2026-12-01 (R-21; arbitration of 2026-11-30, section 3,
        // R21-1).
        let priced_usage = self
            .priced_usage
            .checked_add(charge.priced_usage()?)
            .ok_or(AuthorityError::ArithmeticOverflow)?;
        let rev = self
            .rev
            .checked_add(draw_sum(&draws.main)?)
            .ok_or(AuthorityError::ArithmeticOverflow)?;
        let debits = self.debits.checked_add(&draws.main)?;
        let remaining = self.remaining.checked_sub(&draws.total)?;
        add_purse_totals(&mut self.per_purse, &draws.main_totals)
            .ok_or(AuthorityError::ArithmeticOverflow)?;
        self.remaining = Arc::new(remaining);
        self.debits = debits;
        self.usage = usage;
        // Added by the ca-canary merge of 2026-12-01 (R-21; arbitration of 2026-11-30, section 3,
        // R21-1).
        self.priced_usage = priced_usage;
        self.rev = rev;
        // Added by the ca-canary merge of 2026-11-28 (group C, option G; rev2 F10 G item 6): the
        // signatures of the purses that the main part and the holds drew from.
        note_signatures(
            &mut self.signatures,
            charge.shares.iter().chain(charge.holds.iter()),
            &draws.total,
        );
        for (((identity, restoration), part), totals) in charge
            .restorations
            .iter()
            .zip(&draws.restorations)
            .zip(&draws.restoration_totals)
        {
            self.reserved
                .entry(*identity)
                .or_default()
                .push_back(ReservedRestoration {
                    charge: restoration.clone(),
                    draws: part.clone(),
                    totals: totals.clone(),
                });
        }
        Ok(())
    }

    /// Added by G3 (DR-135, G-4): the position of the first reservation of
    /// the restoration with `identity` whose charge is `charge`, the owner
    /// charge that the introduction computes from its own observation (SA7).
    fn reservation_position(&self, identity: &[u8; 32], charge: &OwnerCharge) -> Option<usize> {
        self.reserved
            .get(identity)?
            .iter()
            .position(|reserved| reserved.charge == *charge)
    }

    /// Added by G3 (DR-135, G-4): whether an introduction with `identity` and
    /// the owner charge `charge` restores a datum that a granted peek COMM
    /// reserved (R9). Such an introduction draws nothing and is never
    /// refused by its owner.
    pub(crate) fn is_reserved_for(&self, identity: &[u8; 32], charge: &OwnerCharge) -> bool {
        self.reservation_position(identity, charge).is_some()
    }

    /// Added by G3 (DR-135, G-4): bills the granted introduction of a
    /// reserved restoration. It takes the first reservation of `identity`
    /// with the charge `charge`. The debits gain the reserved draws, and the
    /// owner phlo and REV gain the share totals of `charge`. The remaining
    /// budgets do not change. It returns false, with nothing changed, when no
    /// such reservation exists. On an error nothing changes.
    pub(crate) fn bill_reservation(
        &mut self,
        identity: &[u8; 32],
        charge: &OwnerCharge,
    ) -> Result<bool, AuthorityError> {
        let Some(position) = self.reservation_position(identity, charge) else {
            return Ok(false);
        };
        let Some(reserved) = self
            .reserved
            .get(identity)
            .and_then(|queue| queue.get(position))
        else {
            return Ok(false);
        };
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5): the
        // owner REV gains the reserved draws, and each purse's COMM and byte sums gain the
        // sums of the reservation (S3). It was:
        // let (usage, rev) = charge.share_totals()?;
        // let usage = self
        //     .usage
        //     .checked_add(usage)
        //     .ok_or(AuthorityError::ArithmeticOverflow)?;
        // let rev = self
        //     .rev
        //     .checked_add(rev)
        //     .ok_or(AuthorityError::ArithmeticOverflow)?;
        // let debits = self.debits.checked_add(&reserved.draws)?;
        let (usage, _) = charge.share_totals()?;
        let usage = self
            .usage
            .checked_add(usage)
            .ok_or(AuthorityError::ArithmeticOverflow)?;
        // Added by the ca-canary merge of 2026-12-01 (R-21; arbitration of 2026-11-30, section 3,
        // R21-1).
        let priced_usage = self
            .priced_usage
            .checked_add(charge.priced_usage()?)
            .ok_or(AuthorityError::ArithmeticOverflow)?;
        let rev = self
            .rev
            .checked_add(draw_sum(&reserved.draws)?)
            .ok_or(AuthorityError::ArithmeticOverflow)?;
        let debits = self.debits.checked_add(&reserved.draws)?;
        // Added by the ca-canary merge of 2026-11-28 (group C, option G; rev2 F10 G item 6).
        let billed = reserved.draws.clone();
        add_purse_totals(&mut self.per_purse, &reserved.totals)
            .ok_or(AuthorityError::ArithmeticOverflow)?;
        let emptied = match self.reserved.get_mut(identity) {
            Some(queue) => {
                queue.remove(position);
                queue.is_empty()
            }
            None => false,
        };
        if emptied {
            self.reserved.remove(identity);
        }
        self.debits = debits;
        self.usage = usage;
        // Added by the ca-canary merge of 2026-12-01 (R-21; arbitration of 2026-11-30, section 3,
        // R21-1).
        self.priced_usage = priced_usage;
        self.rev = rev;
        // Added by the ca-canary merge of 2026-11-28 (group C, option G; rev2 F10 G item 6): the
        // signatures of the purses that the billed reservation drew from.
        note_signatures(&mut self.signatures, charge.shares.iter(), &billed);
        Ok(true)
    }

    /// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1 (b);
    /// revision 1, Point 4): bills, at the finish of a firing, `draws`, the draws of `charge` over
    /// the holds of the firing. The debits gain the main draws, the owner phlo the share usage of
    /// the charge, the owner REV the main draws, and each purse its COMM and byte sums. The
    /// remaining budgets do not change, because the grant of the COMM that opened the firing drew
    /// the holds. On an error nothing changes.
    pub(crate) fn bill_firing(
        &mut self,
        draws: &OwnerDraws,
        charge: &OwnerCharge,
    ) -> Result<(), AuthorityError> {
        let (usage, _) = charge.share_totals()?;
        let usage = self
            .usage
            .checked_add(usage)
            .ok_or(AuthorityError::ArithmeticOverflow)?;
        // Added by the ca-canary merge of 2026-12-01 (R-21; arbitration of 2026-11-30, section 3,
        // R21-1).
        let priced_usage = self
            .priced_usage
            .checked_add(charge.priced_usage()?)
            .ok_or(AuthorityError::ArithmeticOverflow)?;
        let rev = self
            .rev
            .checked_add(draw_sum(&draws.main)?)
            .ok_or(AuthorityError::ArithmeticOverflow)?;
        let debits = self.debits.checked_add(&draws.main)?;
        add_purse_totals(&mut self.per_purse, &draws.main_totals)
            .ok_or(AuthorityError::ArithmeticOverflow)?;
        self.debits = debits;
        self.usage = usage;
        // Added by the ca-canary merge of 2026-12-01 (R-21; arbitration of 2026-11-30, section 3,
        // R21-1).
        self.priced_usage = priced_usage;
        self.rev = rev;
        note_signatures(&mut self.signatures, charge.shares.iter(), &draws.main);
        Ok(())
    }

    /// Records that the owner of the introduction with `identity` could not
    /// pay (R8).
    pub(crate) fn refuse(&mut self, identity: [u8; 32]) { self.refused.insert(identity); }

    /// Whether the owner of the introduction with `identity` could not pay
    /// (SA5).
    // Changed by the ca-canary merge of 2026-11-25 (ruling 2): the branch's
    // stack evaluator, the one production reader, is commented out in
    // `reduce.rs`. To restore, uncomment it and remove this `cfg`.
    #[cfg(test)]
    pub(crate) fn is_refused(&self, identity: &[u8; 32]) -> bool { self.refused.contains(identity) }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a token multiset (D1).
    pub(crate) fn debits(&self) -> &TokenMultiset<[u8; 32]> { &self.debits }

    pub(crate) fn usage(&self) -> u64 { self.usage }

    /// Added by the ca-canary merge of 2026-12-01 (R-21; arbitration of 2026-11-30, section 3,
    /// R21-1): the billed usage of the shares at a price of 1 or more, each leaf counted.
    pub(crate) fn priced_usage(&self) -> u64 { self.priced_usage }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a U256 (D1). It was a `u128`.
    pub(crate) fn rev(&self) -> U256 { self.rev }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): the billed COMM
    /// and byte sums of each purse.
    pub(crate) fn per_purse(&self) -> &BTreeMap<[u8; 32], OwnerPurseTotals> { &self.per_purse }

    /// Added by the ca-canary merge of 2026-11-28 (group C, option G; rev2 F10 G item 6): the
    /// smallest signature of each purse that the ledger drew from.
    pub(crate) fn signatures(&self) -> &BTreeMap<[u8; 32], CostSignature> { &self.signatures }
}

/// Added by the ca-canary merge of 2026-11-28 (group C, option G; rev2 F10 G item 6; review3 R3-6
/// (c)): keeps in `signatures` the smallest signature of each purse of `shares` that `drawn` names.
fn note_signatures<'a>(
    signatures: &mut BTreeMap<[u8; 32], CostSignature>,
    shares: impl Iterator<Item = &'a OwnerRegionShare>,
    drawn: &TokenMultiset<[u8; 32]>,
) {
    for share in shares {
        let (single, atoms) = match share.purses.as_ref() {
            Some(OwnerPurseSet::Single(purse)) => (Some(purse), &[][..]),
            Some(OwnerPurseSet::Compound { vault, atoms }) => (Some(vault), &atoms[..]),
            None => (None, &[][..]),
        };
        for purse in single.into_iter().chain(atoms.iter()) {
            if drawn.0.contains_key(&purse.custody) {
                keep_smallest_signature(signatures, purse);
            }
        }
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): the REV of `draws`.
fn draw_sum(draws: &TokenMultiset<[u8; 32]>) -> Result<U256, AuthorityError> {
    draws
        .0
        .values()
        .try_fold(U256::ZERO, |sum, amount| sum.checked_add(*amount))
        .ok_or(AuthorityError::ArithmeticOverflow)
}

#[derive(Clone, Debug)]
pub struct NativePhloChargePreparer {
    policy: Arc<NativePhloExecutionPolicy>,
}

impl<'a> NativePhloExecutionContract<'a> {
    // Changed by DR-113: the contract names the source of its bound.
    // pub fn new(
    //     controls: CheckedPhloControls<'a>,
    //     binding: &PhloScheduleBinding<'_>,
    // ) -> Result<Self, NativePhloExecutionError> {
    pub fn new(
        controls: CheckedPhloControls<'a>,
        binding: &PhloScheduleBinding<'_>,
        bound_source: NativeBoundSource,
    ) -> Result<Self, NativePhloExecutionError> {
        if controls.schedule() != binding.schedule() {
            return Err(NativePhloExecutionError::ControlsMismatch);
        }
        // Added by DR-113: a signed-limit bound is the signed limit itself.
        // A certified bound is at most the limit, as `check_controls`
        // already requires.
        if bound_source == NativeBoundSource::SignedLimit
            && controls.resource_bound() != controls.terms().limit
        {
            return Err(NativePhloExecutionError::BoundSourceMismatch);
        }
        let rules = NativePhloRules::resolve(binding.descriptor())?;
        let mut weights = Vec::new();
        weights
            .try_reserve_exact(controls.schedule().weights.len())
            .map_err(|_| FundingSearchError::AllocationFailed)?;
        weights.extend_from_slice(controls.schedule().weights);
        Ok(Self {
            controls,
            policy: Arc::new(NativePhloExecutionPolicy {
                rules,
                weights,
                bound: controls.resource_bound(),
                bound_source,
            }),
        })
    }

    pub fn controls(&self) -> CheckedPhloControls<'a> { self.controls }

    /// Added by DR-113.
    pub fn bound_source(&self) -> NativeBoundSource { self.policy.bound_source }

    pub fn reservation(self) -> NativePhloReservation {
        NativePhloReservation {
            policy: self.policy,
            used: 0,
            // Added by G3 (DR-135, S11).
            client_used: 0,
            // Added by G3 (DR-135, S4).
            owners: None,
        }
    }

    pub fn prepare(
        &self,
        observation: Arc<ByteObservation>,
        limits: NativePhloRegionLimits,
    ) -> Result<PreparedNativePhloCharge, NativePhloExecutionError> {
        self.policy.prepare(observation, limits)
    }
}

impl NativePhloExecutionPolicy {
    fn prepare(
        self: &Arc<Self>,
        observation: Arc<ByteObservation>,
        limits: NativePhloRegionLimits,
    ) -> Result<PreparedNativePhloCharge, NativePhloExecutionError> {
        let mut rows = Vec::new();
        rows.try_reserve_exact(1)
            .map_err(|_| FundingSearchError::AllocationFailed)?;
        rows.push(Arc::clone(&observation));
        let snapshot = ByteObservationSnapshot {
            rows,
            metered_context: true,
            history_lost: false,
        };
        let measured = self.rules.measure(&snapshot, 1)?;
        let regions = measured.region_demands(limits)?;
        let mut usage = 0_u64;
        // Added by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict B''): the usage
        // with each region counted once.
        let mut once_usage = 0_u64;
        // Added by G3 (DR-135): the usage of each region position (R4).
        let mut region_usages = Vec::new();
        region_usages
            .try_reserve_exact(observation.authority.regions.len())
            .map_err(|_| FundingSearchError::AllocationFailed)?;
        region_usages.resize(observation.authority.regions.len(), 0_u64);
        // Added by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6; step 5): the
        // COMM part of each region usage, and the quantity of each dimension.
        let mut region_comm_usages = Vec::new();
        region_comm_usages
            .try_reserve_exact(observation.authority.regions.len())
            .map_err(|_| FundingSearchError::AllocationFailed)?;
        region_comm_usages.resize(observation.authority.regions.len(), 0_u64);
        let quantities = NativePhloDimension::ALL.map(|dimension| measured.total(dimension));
        // Changed by G3 (DR-135): the loop also keeps the position of each
        // region.
        // for demand in regions.occurrences() {
        for (index, demand) in regions.indexed_occurrences() {
            let signature = demand
                .region()
                .signature
                .as_ref()
                .ok_or(AuthorityError::MissingSignature)?;
            let units = authority_units(signature)?;
            let measurement = demand.measurement();
            let weight = self.weights[measurement.class()];
            // Changed by DR-113: a zero factor gives an exact zero charge, so
            // an overflow below means that the exact charge exceeds u64::MAX
            // and therefore every bound.
            // usage = weight
            //     .checked_mul(units)
            //     .and_then(|amount| amount.checked_mul(measurement.quantity()))
            //     .and_then(|amount| usage.checked_add(amount))
            //     .ok_or(NativePhloExecutionError::Overflow)?;
            let amount = if weight == 0 || units == 0 || measurement.quantity() == 0 {
                0
            } else {
                weight
                    .checked_mul(units)
                    .and_then(|amount| amount.checked_mul(measurement.quantity()))
                    .ok_or(NativePhloExecutionError::Overflow)?
            };
            usage = usage
                .checked_add(amount)
                .ok_or(NativePhloExecutionError::Overflow)?;
            // Added by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict B''): the
            // amount of the region counted once, the weight times the quantity. A zero factor
            // gives an exact zero, as for `amount`.
            let once = match (weight, units, measurement.quantity()) {
                (0, _, _) | (_, 0, _) | (_, _, 0) => 0,
                (weight, _, quantity) => weight
                    .checked_mul(quantity)
                    .ok_or(NativePhloExecutionError::Overflow)?,
            };
            once_usage = once_usage
                .checked_add(once)
                .ok_or(NativePhloExecutionError::Overflow)?;
            // Added by G3 (DR-135): each region amount is at most `usage`,
            // which did not overflow, so the sum per region does not either.
            let slot = region_usages
                .get_mut(index)
                .ok_or(AuthorityError::MissingAuthority)?;
            *slot = slot
                .checked_add(amount)
                .ok_or(NativePhloExecutionError::Overflow)?;
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): the COMM
            // part of a region is at most its usage, which did not overflow.
            if measurement.dimension() == NativePhloDimension::Compute {
                let comm_slot = region_comm_usages
                    .get_mut(index)
                    .ok_or(AuthorityError::MissingAuthority)?;
                *comm_slot = comm_slot
                    .checked_add(amount)
                    .ok_or(NativePhloExecutionError::Overflow)?;
            }
        }
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6; step 5): the
        // charge also keeps the COMM usages and the dimension quantities. It was:
        // Ok(PreparedNativePhloCharge {
        //     policy: Arc::clone(self),
        //     observation,
        //     usage,
        //     region_usages: Arc::from(region_usages),
        // })
        Ok(PreparedNativePhloCharge {
            policy: Arc::clone(self),
            observation,
            usage,
            region_usages: Arc::from(region_usages),
            region_comm_usages: Arc::from(region_comm_usages),
            quantities,
            // Added by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict B'').
            once_usage,
        })
    }
}

impl PreparedNativePhloCharge {
    pub fn usage(&self) -> u64 { self.usage }
    pub fn observation(&self) -> &Arc<ByteObservation> { &self.observation }

    /// Added by G3 (DR-135): the usage of each region of the observation's
    /// authority, by position (R4).
    pub fn region_usages(&self) -> &[u64] { &self.region_usages }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): the COMM part of
    /// each region usage, by position.
    pub fn region_comm_usages(&self) -> &[u64] { &self.region_comm_usages }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the quantity of
    /// each native dimension, in the order of `NativePhloDimension::ALL` (S7).
    pub fn quantities(&self) -> [u64; 4] { self.quantities }

    /// Added by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict B''): the usage with
    /// each region counted once, without its units, which the run bound counts.
    pub fn once_usage(&self) -> u64 { self.once_usage }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 16; step 5): the client κ that
/// record tags 16 and 20 carry (S5): the units-multiplied phlo of the Compute dimension
/// (`comm_phlo`, tag 16) and of the introduction, transfer and trace dimensions (`byte_phlo`,
/// tag 20).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NativeKappa {
    pub comm_phlo: u64,
    pub byte_phlo: u64,
}

impl NativeKappa {
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 16; step 5): `comm_phlo +
    /// byte_phlo`, or `None` when the sum overflows.
    pub fn total(&self) -> Option<u64> { self.comm_phlo.checked_add(self.byte_phlo) }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 16; step 5): the client κ of a run
/// (S5, record tags 16 and 20): the phlo that the client wallets pay, summed over the wallets.
/// The meter of `schedule` prepares each row of `observations` with the region limits
/// `limits`, as play does, so each region usage is `weight * units * quantity`, with the units
/// of `signature_leaf_units` under `NativeUnitsMeter`. With the owner binding `owners` of the
/// run, the owner shares at a price of 1 or more leave each charge, as they leave the bound in
/// `NativePhloReservation::reserve_with_owner_usage`; without a binding the whole charge
/// counts. The COMM part goes to `comm_phlo` and the rest to `byte_phlo`. The run's bound counts
/// each region once (`PreparedNativePhloCharge::once_usage`), and each wallet of a compound pays
/// the full charge (F:296), so κ can exceed the commitment Δ for a lane of several leaves while
/// each wallet stays within Δ (FirstComeGate `nc_per_leaf_count_refuses_a_run_within_every_wallet_commitment`).
/// For the log of a run whose client regions each have one leaf, the total is the meter's
/// `client_used`. A log with lost history is an error.
// Changed by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict B''): the bound counts
// each region once, so κ is no longer the meter's count against the bound. The first sentence of
// the doc comment ended: "(S5, record tags 16 and 20), as the native meter of play counts it
// against the run's bound." The second-last sentence was: "For the log of a run, which holds its
// granted rows, the total is the meter's `client_used`."
pub fn native_kappa(
    schedule: &PhloScheduleBinding<'_>,
    observations: &ByteObservationSnapshot,
    limits: NativePhloRegionLimits,
    owners: Option<&OwnerFundingBinding>,
) -> Result<NativeKappa, NativePhloExecutionError> {
    observations
        .checked_measurements(observations.rows.len())
        .map_err(NativePhloMeasurementError::from)?;
    let reservation = NativePhloReservation::owner_only(schedule)?;
    let mut kappa = NativeKappa::default();
    for row in &observations.rows {
        let prepared = reservation.prepare(Arc::clone(row), limits)?;
        let mut charge_comm_usage = 0_u64;
        for region_comm_usage in prepared.region_comm_usages() {
            charge_comm_usage = charge_comm_usage
                .checked_add(*region_comm_usage)
                .ok_or(NativePhloExecutionError::Overflow)?;
        }
        let (usage, comm_usage) = match owners {
            Some(owners) => {
                let owner = prepared_owner_charge(owners, row, Some(&prepared))?;
                (
                    prepared
                        .usage()
                        .checked_sub(owner.priced_usage()?)
                        .ok_or(NativePhloExecutionError::Overflow)?,
                    charge_comm_usage
                        .checked_sub(owner.priced_comm_usage()?)
                        .ok_or(NativePhloExecutionError::Overflow)?,
                )
            }
            None => (prepared.usage(), charge_comm_usage),
        };
        let byte_usage = usage
            .checked_sub(comm_usage)
            .ok_or(NativePhloExecutionError::Overflow)?;
        kappa = NativeKappa {
            comm_phlo: kappa
                .comm_phlo
                .checked_add(comm_usage)
                .ok_or(NativePhloExecutionError::Overflow)?,
            byte_phlo: kappa
                .byte_phlo
                .checked_add(byte_usage)
                .ok_or(NativePhloExecutionError::Overflow)?,
        };
    }
    Ok(kappa)
}

impl NativePhloReservation {
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 1; step 5): the meter of the
    /// close's owner-only mode (S7b). It has no client contract and no run limit, so its bound
    /// is `u64::MAX`; it measures with the weights of `schedule`.
    pub(crate) fn owner_only(
        schedule: &PhloScheduleBinding<'_>,
    ) -> Result<Self, NativePhloExecutionError> {
        let rules = NativePhloRules::resolve(schedule.descriptor())?;
        let mut weights = Vec::new();
        weights
            .try_reserve_exact(schedule.schedule().weights.len())
            .map_err(|_| FundingSearchError::AllocationFailed)?;
        weights.extend_from_slice(schedule.schedule().weights);
        Ok(Self {
            policy: Arc::new(NativePhloExecutionPolicy {
                rules,
                weights,
                bound: u64::MAX,
                bound_source: NativeBoundSource::SignedLimit,
            }),
            used: 0,
            client_used: 0,
            owners: None,
        })
    }

    pub fn used(&self) -> u64 { self.used }

    /// Added by G3 (DR-135, S11): the usage that the caller's bound counts
    /// (item 13).
    pub fn client_used(&self) -> u64 { self.client_used }

    /// Added by G3 (DR-135, S4): installs the owner ledger of a run with
    /// owner funding (R11).
    pub(crate) fn set_owners(&mut self, owners: OwnerReservation) { self.owners = Some(owners); }

    /// Added by G3 (DR-135, S4): the owner ledger, when the run has owner
    /// funding.
    pub(crate) fn owners(&self) -> Option<&OwnerReservation> { self.owners.as_ref() }

    /// Added by G3 (DR-135, S4).
    pub(crate) fn owners_mut(&mut self) -> Option<&mut OwnerReservation> { self.owners.as_mut() }

    /// Added by DR-113.
    pub fn bound_source(&self) -> NativeBoundSource { self.policy.bound_source }

    pub fn preparer(&self) -> NativePhloChargePreparer {
        NativePhloChargePreparer {
            policy: Arc::clone(&self.policy),
        }
    }

    pub fn prepare(
        &self,
        observation: Arc<ByteObservation>,
        limits: NativePhloRegionLimits,
    ) -> Result<PreparedNativePhloCharge, NativePhloExecutionError> {
        self.policy.prepare(observation, limits)
    }

    // Changed by G3 (DR-135, S11): a charge with no owner usage, so the
    // bound counts the whole charge, as before (item 13). The replaced body
    // follows.
    // pub fn reserve(
    //     &mut self,
    //     charge: &PreparedNativePhloCharge,
    // ) -> Result<(), NativePhloExecutionError> {
    //     if !Arc::ptr_eq(&self.policy, &charge.policy) {
    //         return Err(NativePhloExecutionError::ContractMismatch);
    //     }
    //     reserve_native_usage(&mut self.used, self.policy.bound, charge.usage)
    // }
    pub fn reserve(
        &mut self,
        charge: &PreparedNativePhloCharge,
    ) -> Result<(), NativePhloExecutionError> {
        self.reserve_with_owner_usage(charge, 0)
    }

    /// Added by G3 (DR-135, S11): reserves `charge`, of which the owners pay
    /// `owner_usage`: the usage of its owner shares at a price of 1 or more
    /// (item 13). The caller's bound counts only the client part,
    /// `charge.usage - owner_usage`, and `used` counts the whole charge. An
    /// error changes nothing.
    ///
    /// Changed by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict B''): the bound
    /// counts each region once. `owner_usage` is the usage of the priced owner shares, each
    /// divided by its units (`OwnerCharge::priced_once_usage`), and the client part is
    /// `charge.once_usage - owner_usage`. `used` still counts the whole charge.
    pub fn reserve_with_owner_usage(
        &mut self,
        charge: &PreparedNativePhloCharge,
        owner_usage: u64,
    ) -> Result<(), NativePhloExecutionError> {
        if !Arc::ptr_eq(&self.policy, &charge.policy) {
            return Err(NativePhloExecutionError::ContractMismatch);
        }
        let used = self
            .used
            .checked_add(charge.usage)
            .ok_or(NativePhloExecutionError::Overflow)?;
        // Changed by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict B''): the client
        // part counts each region once. It was:
        // let client = charge
        //     .usage
        //     .checked_sub(owner_usage)
        //     .ok_or(NativePhloExecutionError::Overflow)?;
        let client = charge
            .once_usage
            .checked_sub(owner_usage)
            .ok_or(NativePhloExecutionError::Overflow)?;
        let mut client_used = self.client_used;
        reserve_native_usage(&mut client_used, self.policy.bound, client)?;
        self.used = used;
        self.client_used = client_used;
        Ok(())
    }
}

impl NativePhloChargePreparer {
    /// Added by DR-113.
    pub fn bound_source(&self) -> NativeBoundSource { self.policy.bound_source }

    pub fn prepare(
        &self,
        observation: Arc<ByteObservation>,
        limits: NativePhloRegionLimits,
    ) -> Result<PreparedNativePhloCharge, NativePhloExecutionError> {
        self.policy.prepare(observation, limits)
    }
}

fn reserve_native_usage(
    used: &mut u64,
    limit: u64,
    charge: u64,
) -> Result<(), NativePhloExecutionError> {
    let next = used
        .checked_add(charge)
        .ok_or(NativePhloExecutionError::Overflow)?;
    if next > limit {
        return Err(NativePhloExecutionError::BoundExceeded);
    }
    *used = next;
    Ok(())
}

fn authority_units(signature: &CostSignature) -> Result<u64, NativePhloExecutionError> {
    // Moved by dedup (task 11415) to `signature_leaf_units` in this file. The
    // native meter keeps its charges in `NativeUnitsMeter` below.
    // let mut pending = Vec::new();
    // reserve_work(
    //     budget,
    //     HostWorkDimension::SearchStateBytes,
    //     size_of::<&CostSignature>(),
    // )?;
    // pending
    //     .try_reserve_exact(1)
    //     .map_err(|_| FundingSearchError::AllocationFailed)?;
    // pending.push(signature);
    // let mut units = 0_u64;
    // while let Some(current) = pending.pop() {
    //     reserve_work(budget, HostWorkDimension::VerificationOperations, 1)?;
    //     match current.value.as_ref() {
    //         Some(Value::Unit(true)) => {}
    //         Some(Value::Ground(_) | Value::Name(_) | Value::Quote(_)) => {
    //             // DR-113: this overflow needs more than 2^64 signature
    //             // leaves, and each leaf reserves one verification operation
    //             // first, so the host-work budget rejects long before it.
    //             units = units
    //                 .checked_add(1)
    //                 .ok_or(NativePhloExecutionError::Overflow)?;
    //         }
    //         Some(Value::Compound(compound)) => {
    //             reserve_work(
    //                 budget,
    //                 HostWorkDimension::SearchStateBytes,
    //                 // Changed by DR-113: a sizing overflow is host work, never
    //                 // a charge.
    //                 // compound
    //                 //     .elements
    //                 //     .len()
    //                 //     .checked_mul(size_of::<&CostSignature>())
    //                 //     .ok_or(NativePhloExecutionError::Overflow)?,
    //                 compound
    //                     .elements
    //                     .len()
    //                     .checked_mul(size_of::<&CostSignature>())
    //                     .ok_or(FundingSearchError::AllocationFailed)?,
    //             )?;
    //             pending
    //                 .try_reserve(compound.elements.len())
    //                 .map_err(|_| FundingSearchError::AllocationFailed)?;
    //             pending.extend(&compound.elements);
    //         }
    //         _ => return Err(AuthorityError::UnsupportedFundingSignature.into()),
    //     }
    // }
    // Ok(units)
    signature_leaf_units(signature, &NativeUnitsMeter)
}

/// Added by dedup (task 11415, D8): the policy of a walk over the leaves of a
/// cost signature. Changed by DR-131: no policy charges host work. The native
/// policy rejects an unsupported node and checks the unit count for overflow.
/// The estimate accepts the node and saturates the count.
pub(crate) trait SignatureUnitsMeter {
    type Error;
    /// A node that is not a leaf, not a compound and not the true unit.
    fn other(&self) -> Result<(), Self::Error>;
    /// The units after one more leaf.
    fn add(&self, units: u64) -> Result<u64, Self::Error>;
    /// The error of a failed allocation of the stack.
    fn allocation(&self) -> Self::Error;
}

/// Added by dedup (task 11415, D8): the units of a lane, the number of Ground,
/// Name and Quote leaves of its signature. The walk uses a heap stack
/// (DR-67), so its stack depth does not grow with the nesting of the
/// signature. The native meter (`authority_units`) and the unit function of
/// the estimate (`signature_units` in `delta_sigma/estimate.rs`) share it.
pub(crate) fn signature_leaf_units<M: SignatureUnitsMeter>(
    signature: &CostSignature,
    meter: &M,
) -> Result<u64, M::Error> {
    let mut pending = Vec::new();
    pending
        .try_reserve_exact(1)
        .map_err(|_| meter.allocation())?;
    pending.push(signature);
    let mut units = 0_u64;
    while let Some(current) = pending.pop() {
        match current.value.as_ref() {
            Some(Value::Unit(true)) => {}
            Some(Value::Ground(_) | Value::Name(_) | Value::Quote(_)) => {
                units = meter.add(units)?;
            }
            Some(Value::Compound(compound)) => {
                pending
                    .try_reserve(compound.elements.len())
                    .map_err(|_| meter.allocation())?;
                pending.extend(&compound.elements);
            }
            _ => meter.other()?,
        }
    }
    Ok(units)
}

/// Added by dedup (task 11415, D8): the errors of `authority_units`, as the
/// native meter reported them before the walk moved.
struct NativeUnitsMeter;

impl SignatureUnitsMeter for NativeUnitsMeter {
    type Error = NativePhloExecutionError;

    fn other(&self) -> Result<(), Self::Error> {
        Err(AuthorityError::UnsupportedFundingSignature.into())
    }

    fn add(&self, units: u64) -> Result<u64, Self::Error> {
        // DR-113: this overflow needs more than 2^64 signature leaves, more
        // than any signature in memory holds.
        units
            .checked_add(1)
            .ok_or(NativePhloExecutionError::Overflow)
    }

    fn allocation(&self) -> Self::Error { FundingSearchError::AllocationFailed.into() }
}

#[cfg(test)]
mod tests;
