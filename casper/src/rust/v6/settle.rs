use std::collections::BTreeMap;
use std::num::NonZeroU64;
use std::sync::Arc;

use models::rust::block::state_hash::StateHash;
use models::rust::deploy_id::DeployIdV6;
use prost::bytes::Bytes;
// Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G5): the commented import of
// `comm_ledger::Surface`, Greg's surface, which is not adopted. Restore:
// sed -n '8,10p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__src__rust__v6__settle.rs
use rholang::rust::interpreter::accounting::rev_stack::compute::compute_wallet_owner;
use rholang::rust::interpreter::accounting::rev_stack::genesis::{genesis_supply, legacy_bonds};
use rholang::rust::interpreter::accounting::rev_stack::journal::{JournalEntry, Source};
use rholang::rust::interpreter::accounting::rev_stack::{
    funders, wallet_channel_id, CellStore, HotStoreCells, RevAmount, RevStacks, TokenKind,
    WalletOwner,
};
use rholang::rust::interpreter::rho_runtime::RhoRuntime;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use serde::{Deserialize, Serialize};
use shared::rust::u256::U256;

// Added by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6; step 5): the outcome of a run
// selects its charge, and a failed run pays the share that the gate committed (S4).
use super::block_record::EnvelopeOutcome;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 4): amounts decode as 32-byte
// big-endian values, and keys as DeployIdV6.
// use super::gate::{GateEntry, GateInput, WalletId};
use super::gate::{
    amount_bytes, amount_from_bytes, deploy_id_from_bytes, GateEntry, GateInput, WalletId,
};
use super::gate::{Demand, LaneBoundDemand};
use super::hooks::{after_settlement, HookCall};
use super::run::EnvelopeRun;
// Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G5): the commented import of
// Greg's surface helpers (`is_own`, `surface_purse`, `Surfaces`), which are not adopted. Restore:
// sed -n '33,35p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__src__rust__v6__settle.rs
use crate::rust::errors::CasperError;
use crate::rust::util::rholang::runtime_manager::RuntimeManager;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Boxcar(pub Option<NonZeroU64>);

impl Boxcar {
    pub fn unbounded() -> Self { Boxcar(None) }

    pub fn of(phlo: u64) -> Self { Boxcar(NonZeroU64::new(phlo)) }

    #[cfg(test)]
    fn chunks(&self, phlo: u64) -> Vec<u64> {
        match self.0 {
            None => vec![phlo],
            Some(size) => {
                let size = size.get();
                let mut out = vec![size; (phlo / size) as usize];
                if !phlo.is_multiple_of(size) {
                    out.push(phlo % size);
                }
                out
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnvelopeCharge {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 4): a charge is keyed by
    // DeployIdV6, and the signed price is a token amount.
    // pub envelope_sig: Bytes,
    pub deploy_id: DeployIdV6,
    pub wallet: WalletId,
    // pub phlo_price: u64,
    pub phlo_price: U256,
    pub comm_phlo: u64,
    pub comm_rev: RevAmount,
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6; step 5): the run pays
    // COMM phlo and stored-byte phlo only (DR-131), and the compute wallet receives the byte REV
    // (S4). It was:
    // pub compute_phlo: u64,
    // pub compute_rev: RevAmount,
    pub byte_phlo: u64,
    pub byte_rev: RevAmount,
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5): an owner's draw for
// the work that a run did in the owner's regions (S4). Its REV was computed per region at the
// price that the region recorded (r28:647), so settlement multiplies nothing. The proposer
// receives the COMM REV and the compute wallet the byte REV.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnerDrawRow {
    pub deploy_id: DeployIdV6,
    pub wallet: WalletId,
    pub comm_phlo: u64,
    pub comm_rev: RevAmount,
    pub byte_phlo: u64,
    pub byte_rev: RevAmount,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeTransfer {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4).
    // pub envelope_sig: Bytes,
    pub deploy_id: DeployIdV6,
    pub kind: TokenKind,
    pub from: Source,
    pub to: WalletOwner,
    pub amount: RevAmount,
}

// Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G5): the commented
// `SurfaceCharge`, Greg's surface draw, which is not adopted; the owner-draw rows take its role.
// Restore:
// sed -n '109,122p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__src__rust__v6__settle.rs

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settlement {
    pub charges: Vec<EnvelopeCharge>,
    pub debits: BTreeMap<WalletId, RevAmount>,
    pub proposer: WalletId,
    pub proposer_credit: RevAmount,
    pub compute_credit: RevAmount,
    pub released: BTreeMap<WalletId, RevAmount>,
    pub transfers: Vec<NativeTransfer>,
    // Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G5): the commented field
    // `surface_charges`: the record does not itemize Greg's surface draws, which are not adopted,
    // and SettlementProto tag 7 stays reserved. Restore:
    // sed -n '133,136p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__src__rust__v6__settle.rs
    // Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5): the owner draws
    // of the block's runs, which the record itemizes (S4).
    pub owner_draws: Vec<OwnerDrawRow>,
}

impl Settlement {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the sums are checked 256-bit
    // sums, and a sum that leaves the token range is None. The replaced lines were
    // `pub fn debited(&self) -> RevAmount { self.debits.values().sum() }`,
    // `pub fn credited(&self) -> RevAmount { self.proposer_credit.saturating_add(self.compute_credit) }`
    // and `pub fn is_balanced(&self) -> bool { self.debited() == self.credited() }`.
    pub fn debited(&self) -> Option<RevAmount> {
        self.debits
            .values()
            .try_fold(U256::ZERO, |sum, debit| sum.checked_add(*debit))
    }

    pub fn credited(&self) -> Option<RevAmount> {
        self.proposer_credit.checked_add(self.compute_credit)
    }

    pub fn is_balanced(&self) -> bool {
        matches!((self.debited(), self.credited()), (Some(debited), Some(credited)) if debited == credited)
    }
}

fn overflow() -> CasperError { CasperError::RuntimeError("a settlement amount overflows".into()) }

// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6; step 5): the outcome of
// each run selects its charge, and Greg's surface meter leaves with G5 (S4). The replaced code
// was:
// pub fn charges(
//     inputs: &[GateInput],
//     entries: &[GateEntry],
//     runs: &[EnvelopeRun],
//     surfaces: &[Surfaces],
//     work: &[Surfaces],
//     proposer: &WalletOwner,
// ) -> Result<Settlement, CasperError> {
//     if inputs.len() != entries.len()
//         || inputs.len() != runs.len()
//         || inputs.len() != surfaces.len()
//         || inputs.len() != work.len()
//     {
//         return Err(CasperError::RuntimeError(
//             "settlement needs one gate entry and one run per envelope".into(),
//         ));
//     }
//     let mut charges = Vec::with_capacity(inputs.len());
//     let mut debits: BTreeMap<WalletId, RevAmount> = BTreeMap::new();
//     // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced lines were
//     // `let mut charges = Vec::new();`, `let mut credit: RevAmount = 0;` and
//     // `let mut compute_credit: RevAmount = 0;`.
//     let mut credit: RevAmount = U256::ZERO;
//     let mut compute_credit: RevAmount = U256::ZERO;
//     for ((((input, entry), run), surfaces), work) in
//         inputs.iter().zip(entries).zip(runs).zip(surfaces).zip(work)
//     {
//         if !entry.admitted() {
//             continue;
//         }
//         // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3, 4 and 6): the signed
//         // price is a token amount, the run's slot holds its stored-byte phlo, and the meter is
//         // keyed by DeployIdV6. The replaced lines were
//         // `let price = u64::try_from(&input.phlo_price).map_err(|_| overflow())?;`,
//         // `BTreeMap::from([(None, (0, run.compute_phlo))])` and
//         // `own_meter(surfaces, work, &entry.envelope_sig)`.
//         let price: U256 = input.phlo_price;
//         let payers = input.paying_wallets();
//         let mut budget = entry.delta;
//         let mut owed: BTreeMap<Vec<u8>, (WalletOwner, u64, u64)> = BTreeMap::new();
//         let metered = if run.failed {
//             BTreeMap::from([(None, (0, run.byte_phlo))])
//         } else {
//             own_meter(surfaces, work, entry.deploy_id.as_ref())
//         };
//         for (key, (cells, compute)) in metered {
//             let Some(own) = own_payers(&key, input, &payers) else {
//                 continue;
//             };
//             let cells = cells.min(budget);
//             budget -= cells;
//             let compute = compute.min(budget);
//             budget -= compute;
//             for payer in own {
//                 let o = owed.entry(payer.canonical_bytes()).or_insert((payer, 0, 0));
//                 o.1 = o.1.checked_add(cells).ok_or_else(overflow)?;
//                 o.2 = o.2.checked_add(compute).ok_or_else(overflow)?;
//             }
//         }
//         for (owner, comm_phlo, compute_phlo) in owed.into_values() {
//             let wallet = wallet_channel_id(&owner);
//             // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): checked 256-bit
//             // products and sums. The replaced lines were
//             // `let comm_rev = comm_phlo.checked_mul(price).ok_or_else(overflow)?;`,
//             // `let compute_rev = compute_phlo.checked_mul(price).ok_or_else(overflow)?;`,
//             // `.map(|c| c.amount).sum();` and `let debit = debits.entry(wallet.clone()).or_insert(0);`.
//             let comm_rev = price.mul_u64(comm_phlo).ok_or_else(overflow)?;
//             let compute_rev = price.mul_u64(compute_phlo).ok_or_else(overflow)?;
//             let total_rev = comm_rev.checked_add(compute_rev).ok_or_else(overflow)?;
//             let committed: RevAmount = entry
//                 .commitments
//                 .iter()
//                 .filter(|c| c.wallet == wallet)
//                 .try_fold(U256::ZERO, |sum, c| sum.checked_add(c.amount))
//                 .ok_or_else(overflow)?;
//             if total_rev > committed {
//                 return Err(CasperError::RuntimeError(
//                     "a charge exceeds the envelope's commitment".into(),
//                 ));
//             }
//             let debit = debits.entry(wallet.clone()).or_insert(U256::ZERO);
//             *debit = debit.checked_add(total_rev).ok_or_else(overflow)?;
//             credit = credit.checked_add(comm_rev).ok_or_else(overflow)?;
//             compute_credit = compute_credit
//                 .checked_add(compute_rev)
//                 .ok_or_else(overflow)?;
//             charges.push(EnvelopeCharge {
//                 // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4).
//                 // envelope_sig: entry.envelope_sig.clone(),
//                 deploy_id: entry.deploy_id,
//                 wallet,
//                 phlo_price: price,
//                 comm_phlo,
//                 comm_rev,
//                 compute_phlo,
//                 compute_rev,
//             });
//         }
//     }
//     Ok(Settlement {
//         charges,
//         debits,
//         proposer: wallet_channel_id(proposer),
//         proposer_credit: credit,
//         compute_credit,
//         released: BTreeMap::new(),
//         transfers: Vec::new(),
//         // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3).
//         // surface_charges: Vec::new(),
//     })
// }
//
// type Meter = BTreeMap<Option<Surface>, (u64, u64)>;
//
// fn meter<'a>(
//     surfaces: &'a Surfaces,
//     work: &'a Surfaces,
//     keep: impl Fn(&Option<Surface>) -> bool,
// ) -> Meter {
//     let mut m: Meter = BTreeMap::new();
//     for (key, cells) in surfaces.iter().filter(|(k, _)| keep(k)) {
//         m.entry(key.clone()).or_insert((0, 0)).0 += cells;
//     }
//     for (key, phlo) in work.iter().filter(|(k, _)| keep(k)) {
//         m.entry(key.clone()).or_insert((0, 0)).1 += phlo;
//     }
//     m
// }
//
// pub fn own_meter(surfaces: &Surfaces, work: &Surfaces, envelope: &[u8]) -> Meter {
//     meter(surfaces, work, |k| is_own(k, envelope))
// }
//
// pub fn own_phlo(surfaces: &Surfaces, work: &Surfaces, envelope: &[u8]) -> u64 {
//     own_meter(surfaces, work, envelope)
//         .values()
//         .map(|(c, w)| c.saturating_add(*w))
//         .fold(0u64, u64::saturating_add)
// }
//
// fn client(input: &GateInput, payers: &[WalletOwner]) -> Vec<WalletOwner> {
//     if payers.contains(&input.deployer) {
//         vec![input.deployer.clone()]
//     } else {
//         payers.to_vec()
//     }
// }
//
// fn own_payers(
//     key: &Option<Surface>,
//     input: &GateInput,
//     payers: &[WalletOwner],
// ) -> Option<Vec<WalletOwner>> {
//     let Some(owner) = key
//         .as_ref()
//         .and_then(|s| WalletOwner::from_canonical_bytes(&s.owner))
//     else {
//         return Some(client(input, payers));
//     };
//     if payers.contains(&owner) {
//         return Some(vec![owner]);
//     }
//     match owner {
//         WalletOwner::Compound(components) if components.iter().all(|c| payers.contains(c)) => {
//             Some(components)
//         }
//         _ => None,
//     }
// }
//
// pub fn gated_own(key: &Option<Surface>, input: &GateInput) -> bool {
//     own_payers(key, input, &input.paying_wallets()).is_none()
// }

// Added by the ca-canary merge of 2026-11-25 (DR-139 items 3, 6 and 11; step 5): the outcome of
// each admitted envelope selects its charge (S4). A completed or conflicted run pays its client
// usage per layer. A failed or overdrawn run pays its commitment on each wallet, recorded as its
// COMM usage within its share and the rest of its share (Decision 136; note 30673). A
// certificate overrun and an envelope that did not run pay nothing (DR-113). Owner draws are
// paid for every outcome that charges, and the proposer and the compute wallet receive their
// COMM REV and byte REV (r28:647, r28:651).
pub fn charges(
    inputs: &[GateInput],
    entries: &[GateEntry],
    runs: &[EnvelopeRun],
    outcomes: &[EnvelopeOutcome],
    proposer: &WalletOwner,
) -> Result<Settlement, CasperError> {
    if inputs.len() != entries.len() || inputs.len() != runs.len() || inputs.len() != outcomes.len()
    {
        return Err(CasperError::RuntimeError(
            "settlement needs one gate entry, one run and one outcome per envelope".into(),
        ));
    }
    let mut charges = Vec::with_capacity(inputs.len());
    let mut owner_draws = Vec::new();
    let mut debits: BTreeMap<WalletId, RevAmount> = BTreeMap::new();
    let mut credit: RevAmount = U256::ZERO;
    let mut compute_credit: RevAmount = U256::ZERO;
    for (((input, entry), run), outcome) in inputs.iter().zip(entries).zip(runs).zip(outcomes) {
        if !entry.admitted() {
            continue;
        }
        let rows = match outcome {
            EnvelopeOutcome::Completed | EnvelopeOutcome::Conflicted => {
                used_rows(input, entry, run)?
            }
            EnvelopeOutcome::UserFailure
            | EnvelopeOutcome::Exhausted
            | EnvelopeOutcome::Overdrawn
            | EnvelopeOutcome::FiringExhausted => committed_rows(input, entry, run)?,
            EnvelopeOutcome::CertificateOverrun
            | EnvelopeOutcome::NotRun
            | EnvelopeOutcome::Voided => continue,
        };
        for charge in rows {
            let total = charge
                .comm_rev
                .checked_add(charge.byte_rev)
                .ok_or_else(overflow)?;
            let committed: RevAmount = entry
                .commitments
                .iter()
                .filter(|c| c.wallet == charge.wallet)
                .try_fold(U256::ZERO, |sum, c| sum.checked_add(c.amount))
                .ok_or_else(overflow)?;
            if total > committed {
                return Err(CasperError::RuntimeError(
                    "a charge exceeds the envelope's commitment".into(),
                ));
            }
            debit(&mut debits, &charge.wallet, total)?;
            credit = credit.checked_add(charge.comm_rev).ok_or_else(overflow)?;
            compute_credit = compute_credit
                .checked_add(charge.byte_rev)
                .ok_or_else(overflow)?;
            charges.push(charge);
        }
        for (wallet, draw) in &run.metered.owner_draws {
            let total = draw.rev().ok_or_else(overflow)?;
            debit(&mut debits, wallet, total)?;
            credit = credit.checked_add(draw.comm_rev).ok_or_else(overflow)?;
            compute_credit = compute_credit
                .checked_add(draw.byte_rev)
                .ok_or_else(overflow)?;
            owner_draws.push(OwnerDrawRow {
                deploy_id: entry.deploy_id,
                wallet: wallet.clone(),
                comm_phlo: draw.comm_phlo,
                comm_rev: draw.comm_rev,
                byte_phlo: draw.byte_phlo,
                byte_rev: draw.byte_rev,
            });
        }
    }
    Ok(Settlement {
        charges,
        debits,
        proposer: wallet_channel_id(proposer),
        proposer_credit: credit,
        compute_credit,
        released: BTreeMap::new(),
        transfers: Vec::new(),
        owner_draws,
    })
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6; step 5): the rows of a
// charged run, one per paying wallet of its client usage (S4).
fn used_rows(
    input: &GateInput,
    entry: &GateEntry,
    run: &EnvelopeRun,
) -> Result<Vec<EnvelopeCharge>, CasperError> {
    let price: U256 = input.phlo_price;
    let mut rows = Vec::with_capacity(run.metered.by_wallet.len());
    for (wallet, usage) in &run.metered.by_wallet {
        rows.push(EnvelopeCharge {
            deploy_id: entry.deploy_id,
            wallet: wallet.clone(),
            phlo_price: price,
            comm_phlo: usage.comm_phlo,
            comm_rev: price.mul_u64(usage.comm_phlo).ok_or_else(overflow)?,
            byte_phlo: usage.byte_phlo,
            byte_rev: price.mul_u64(usage.byte_phlo).ok_or_else(overflow)?,
        });
    }
    Ok(rows)
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6; step 5): the rows of a
// failed run, one per paying wallet with a commitment. The row records the wallet's COMM usage
// within its share and the rest of the share, so its REV is the wallet's need (S4, round 1
// finding 4; F:352).
fn committed_rows(
    input: &GateInput,
    entry: &GateEntry,
    run: &EnvelopeRun,
) -> Result<Vec<EnvelopeCharge>, CasperError> {
    let price: U256 = input.phlo_price;
    let payers = input.paying_wallets();
    let mut rows = Vec::with_capacity(payers.len());
    for payer in &payers {
        let share = LaneBoundDemand.share(input, payer, entry.delta);
        if price.mul_u64(share).ok_or_else(overflow)?.is_zero() {
            continue;
        }
        let wallet = wallet_channel_id(payer);
        let used = run
            .metered
            .by_wallet
            .get(&wallet)
            .map_or(0, |usage| usage.comm_phlo);
        let comm_phlo = used.min(share);
        let byte_phlo = share - comm_phlo;
        rows.push(EnvelopeCharge {
            deploy_id: entry.deploy_id,
            wallet,
            phlo_price: price,
            comm_phlo,
            comm_rev: price.mul_u64(comm_phlo).ok_or_else(overflow)?,
            byte_phlo,
            byte_rev: price.mul_u64(byte_phlo).ok_or_else(overflow)?,
        });
    }
    Ok(rows)
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6; step 5).
fn debit(
    debits: &mut BTreeMap<WalletId, RevAmount>,
    wallet: &WalletId,
    amount: RevAmount,
) -> Result<(), CasperError> {
    let debited = debits.entry(wallet.clone()).or_insert(U256::ZERO);
    *debited = debited.checked_add(amount).ok_or_else(overflow)?;
    Ok(())
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): Greg's surface draws arrive
// beside the recorded settlement, and every amount is a checked 256-bit value.
// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5): the owner-draw
// rows of the settlement replace Greg's surface draws (S4). The line was
// `surface_draws: &[SurfaceCharge],`.
pub fn apply(
    store: Arc<dyn CellStore>,
    settlement: &Settlement,
    owners: &BTreeMap<WalletId, WalletOwner>,
    proposer: &WalletOwner,
    boxcar: Boxcar,
) -> Result<(), CasperError> {
    if !settlement.is_balanced() {
        return Err(CasperError::RuntimeError(
            "a settlement must move as much REV as it takes".into(),
        ));
    }
    let stacks = RevStacks::new(store.clone());
    let native = |e: rholang::rust::interpreter::accounting::rev_stack::RevStackError| {
        CasperError::RuntimeError(format!("settlement: {e}"))
    };
    for charge in &settlement.charges {
        let owner = owners.get(&charge.wallet).ok_or_else(|| {
            CasperError::RuntimeError("settlement names a wallet with no owner".into())
        })?;
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced lines were
        // `if charge.phlo_price == 0 {`, `let phlo_total = charge.comm_phlo + charge.compute_phlo;`
        // and `.spend(owner, phlo * charge.phlo_price)`.
        if charge.phlo_price.is_zero() {
            continue;
        }
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6; step 5): the
        // chunks cover the COMM phlo and the stored-byte phlo, so the debit is the row's
        // `comm_rev + byte_rev` (S4, round 1 finding 4). The line was
        // `.checked_add(charge.compute_phlo)`.
        let phlo_total = charge
            .comm_phlo
            .checked_add(charge.byte_phlo)
            .ok_or_else(overflow)?;
        let step = boxcar.0.map_or(phlo_total, NonZeroU64::get);
        let mut left = phlo_total;
        while left > 0 {
            let phlo = step.min(left);
            let amount = charge.phlo_price.mul_u64(phlo).ok_or_else(overflow)?;
            stacks.spend(owner, amount).map_err(native)?;
            left -= phlo;
        }
    }
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced lines were
    // `for sc in settlement.surface_charges.iter().filter(|sc| sc.drawn > 0) {` and
    // `if settlement.debits.get(wallet).copied().unwrap_or(0) > 0 {`.
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5): each owner
    // draw debits its purse its `comm_rev + byte_rev` (S4). The replaced lines were
    // `for sc in surface_draws.iter().filter(|sc| !sc.drawn.is_zero()) {`,
    // `stacks.spend(&sc.purse, sc.drawn).map_err(native)?;`, `}`,
    // `let drawn = surface_draws`, `.iter()`,
    // `.any(|sc| !sc.drawn.is_zero() && wallet_channel_id(&sc.purse) == *wallet);` and
    // `if debited || drawn {`.
    for draw in &settlement.owner_draws {
        let total = draw
            .comm_rev
            .checked_add(draw.byte_rev)
            .ok_or_else(overflow)?;
        if total.is_zero() {
            continue;
        }
        let owner = owners.get(&draw.wallet).ok_or_else(|| {
            CasperError::RuntimeError("settlement names an owner purse with no owner".into())
        })?;
        stacks.spend(owner, total).map_err(native)?;
    }
    for (wallet, owner) in owners {
        let debited = settlement
            .debits
            .get(wallet)
            .is_some_and(|debit| !debit.is_zero());
        if debited {
            stacks.combine(owner).map_err(native)?;
        }
    }
    for t in &settlement.transfers {
        if t.from == Source::Mint && t.kind.is_rev() {
            return Err(CasperError::RuntimeError(
                "a settlement cannot mint REV".into(),
            ));
        }
        stacks
            .of_kind(&t.kind)
            .deposit(&t.to, t.amount)
            .map_err(native)?;
    }
    for t in &settlement.transfers {
        if let Some(from) = t.from.payer() {
            stacks
                .of_kind(&t.kind)
                .spend(from, t.amount)
                .map_err(native)?;
        }
    }
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the proposer receives the
    // recorded credit and Greg's surface draws, as before. The replaced lines were
    // `settle_funders(store.as_ref(), settlement, owners).map_err(native)?;` and
    // `.deposit(proposer, settlement.proposer_credit)`.
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5): the recorded
    // credits already hold the owner draws, the COMM REV for the proposer and the byte REV for
    // the compute wallet (S4). The replaced lines were
    // `settle_funders(store.as_ref(), settlement, surface_draws, owners)?;`,
    // `let drawn = surface_draws`, `.iter()`,
    // `.try_fold(U256::ZERO, |sum, sc| sum.checked_add(sc.drawn))`, `.ok_or_else(overflow)?;`,
    // `let proposer_credit = settlement`, `.proposer_credit`, `.checked_add(drawn)`,
    // `.ok_or_else(overflow)?;` and
    // `stacks.deposit(proposer, proposer_credit).map_err(native)?;`.
    settle_funders(store.as_ref(), settlement, owners)?;
    stacks
        .deposit(proposer, settlement.proposer_credit)
        .map_err(native)?;
    stacks
        .deposit(&compute_wallet_owner(), settlement.compute_credit)
        .map_err(native)
}

pub async fn settle_block(
    runtime_manager: &RuntimeManager,
    mid_root: &StateHash,
    inputs: &[GateInput],
    entries: &[GateEntry],
    runs: &[EnvelopeRun],
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6; step 5): the outcome of
    // each run selects its charge, and Greg's surfaces leave with G5 (S4). The lines were
    // `surfaces: &[Surfaces],` and `work: &[Surfaces],`.
    outcomes: &[EnvelopeOutcome],
    journals: &[Vec<JournalEntry>],
    kept: &[bool],
    proposer: &WalletOwner,
    boxcar: Boxcar,
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the surface draws return beside
    // the settlement. The replaced line was `) -> Result<(Settlement, StateHash), CasperError> {`.
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5): the owner draws
    // are rows of the settlement (S4). The line was
    // `) -> Result<(Settlement, Vec<SurfaceCharge>, StateHash), CasperError> {`.
) -> Result<(Settlement, StateHash), CasperError> {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6; step 5). The line was
    // `let mut settlement = charges(inputs, entries, runs, surfaces, work, proposer)?;`.
    let mut settlement = charges(inputs, entries, runs, outcomes, proposer)?;
    settlement.transfers = kept_transfers(entries, journals, kept)?;
    settlement.released = released(entries, &settlement)?;
    let mut owners: BTreeMap<WalletId, WalletOwner> = inputs
        .iter()
        .flat_map(GateInput::paying_wallets)
        .map(|o| (wallet_channel_id(&o), o))
        .collect();
    // Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5): the owners of
    // the purses that the runs drew from (S4).
    for run in runs {
        for (wallet, draw) in &run.metered.owner_draws {
            owners.insert(wallet.clone(), draw.owner.clone());
        }
    }
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, P2-03): the settlement runs in
    // a protocol-6 runtime. The line was `let mut runtime = runtime_manager.spawn_runtime().await?;`.
    let mut runtime = runtime_manager.spawn_v6_runtime().await?;
    runtime
        .reset(&Blake2b256Hash::from_bytes_prost(mid_root))
        .await
        .map_err(CasperError::InterpreterError)?;
    let store = runtime.reducer.space.hot_store().ok_or_else(|| {
        CasperError::RuntimeError("the runtime's space has no native REV layer".into())
    })?;
    let cells: Arc<dyn CellStore> = Arc::new(HotStoreCells(store));
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the surface draws stay out
    // of the recorded settlement; `apply` debits each drawn purse and credits the proposer with
    // the draws. The replaced lines were `settlement.surface_charges = surface_charges(`,
    // `for sc in &settlement.surface_charges {`, `if sc.drawn > 0 {`,
    // `let d = settlement.debits.entry(wallet.clone()).or_insert(0);`,
    // `*d = d.checked_add(sc.drawn).ok_or_else(overflow)?;` and
    // `settlement.proposer_credit = settlement.proposer_credit.checked_add(sc.drawn).ok_or_else(overflow)?;`.
    // Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G5): the commented call of
    // Greg's `surface_charges` and its collection of owners, which are not adopted. Restore:
    // sed -n '673,685p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__src__rust__v6__settle.rs
    let mut touched: BTreeMap<TokenKind, Vec<WalletOwner>> = BTreeMap::new();
    let rev = touched.entry(TokenKind::rev()).or_default();
    rev.extend(owners.values().cloned());
    rev.push(proposer.clone());
    rev.push(compute_wallet_owner());
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): mints sum as checked 256-bit
    // amounts. The replaced lines were `let mut minted: BTreeMap<TokenKind, u128> = BTreeMap::new();`
    // and `None => *minted.entry(t.kind.clone()).or_default() += t.amount as u128,`.
    let mut minted: BTreeMap<TokenKind, RevAmount> = BTreeMap::new();
    for t in &settlement.transfers {
        let wallets = touched.entry(t.kind.clone()).or_default();
        wallets.push(t.to.clone());
        match t.from.payer() {
            Some(from) => wallets.push(from.clone()),
            None => {
                let sum = minted.entry(t.kind.clone()).or_insert(U256::ZERO);
                *sum = sum.checked_add(t.amount).ok_or_else(overflow)?;
            }
        }
    }
    if minted.contains_key(&TokenKind::rev()) {
        return Err(CasperError::RuntimeError(
            "a settlement cannot mint REV".into(),
        ));
    }
    let before = held_by_kind(cells.clone(), &touched)?;
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced lines were
    // `let writes = settlement.debited() > 0 || !settlement.transfers.is_empty();` and
    // `apply(cells.clone(), &settlement, &owners, proposer, boxcar)?;`.
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5): the debits
    // hold the owner draws (S4). The replaced lines were
    // `|| surface_draws.iter().any(|sc| !sc.drawn.is_zero());` and
    // `apply(cells.clone(), &settlement, &surface_draws, &owners, proposer, boxcar)?;`.
    let writes = settlement
        .debited()
        .is_none_or(|debited| !debited.is_zero())
        || !settlement.transfers.is_empty();
    if writes {
        apply(cells.clone(), &settlement, &owners, proposer, boxcar)?;
    }
    match after_settlement(cells.as_ref())? {
        HookCall::Noop => {}
        HookCall::Contract(_) => {
            return Err(CasperError::RuntimeError(
                "a contract REV hook cannot run yet: only the no-op hook is supported".into(),
            ))
        }
    }
    let after = held_by_kind(cells, &touched)?;
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the conservation check adds
    // in checked 256-bit amounts. The replaced lines were
    // `let expected = held + minted.get(kind).copied().unwrap_or(0);`,
    // `let now = after.get(kind).copied().unwrap_or(0);`, `expected - held`,
    // `return Ok((settlement, mid_root.clone()));` and `Ok((settlement, settled_root))`.
    for (kind, held) in &before {
        let mint = minted.get(kind).copied().unwrap_or(U256::ZERO);
        let expected = held.checked_add(mint).ok_or_else(overflow)?;
        let now = after.get(kind).copied().unwrap_or(U256::ZERO);
        if now != expected {
            let what = if kind.is_rev() { "REV" } else { "a token kind" };
            return Err(CasperError::RuntimeError(format!(
                "settlement broke conservation of {what}: the settled wallets held {held}, minted {mint}, and now hold {now}"
            )));
        }
    }
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5). The replaced
    // lines were `return Ok((settlement, surface_draws, mid_root.clone()));` and
    // `Ok((settlement, surface_draws, settled_root))`.
    if !writes {
        return Ok((settlement, mid_root.clone()));
    }
    let settled_root = runtime.create_checkpoint().await.root.to_bytes_prost();
    Ok((settlement, settled_root))
}

// Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G5): the commented
// `surface_charges`, Greg's computation of the surface draws, which is not adopted. Restore:
// sed -n '759,829p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__src__rust__v6__settle.rs

fn kept_transfers(
    entries: &[GateEntry],
    journals: &[Vec<JournalEntry>],
    kept: &[bool],
) -> Result<Vec<NativeTransfer>, CasperError> {
    if journals.len() != entries.len() || kept.len() != entries.len() {
        return Err(CasperError::RuntimeError(
            "settlement needs one journal and one merge verdict per envelope".into(),
        ));
    }
    Ok(entries
        .iter()
        .zip(journals)
        .zip(kept)
        .filter(|((e, _), k)| e.admitted() && **k)
        .flat_map(|((e, journal), _)| {
            journal.iter().map(|j| NativeTransfer {
                // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4).
                // envelope_sig: e.envelope_sig.clone(),
                deploy_id: e.deploy_id,
                kind: j.kind.clone(),
                from: j.from.clone(),
                to: j.to.clone(),
                amount: j.amount,
            })
        })
        .collect())
}

fn released(
    entries: &[GateEntry],
    settlement: &Settlement,
) -> Result<BTreeMap<WalletId, RevAmount>, CasperError> {
    let mut committed: BTreeMap<WalletId, RevAmount> = BTreeMap::new();
    for entry in entries.iter().filter(|e| e.admitted()) {
        for c in &entry.commitments {
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced lines
            // were `let total = committed.entry(c.wallet.clone()).or_insert(0);` and
            // `let spent = settlement.debits.get(&wallet).copied().unwrap_or(0);`.
            let total = committed.entry(c.wallet.clone()).or_insert(U256::ZERO);
            *total = total.checked_add(c.amount).ok_or_else(overflow)?;
        }
    }
    // Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5): an owner draw is
    // paid from the owner's budget, not from a commitment, so only the client charges count
    // against the commitments (S3, S4).
    let mut charged: BTreeMap<WalletId, RevAmount> = BTreeMap::new();
    for charge in &settlement.charges {
        let total = charge
            .comm_rev
            .checked_add(charge.byte_rev)
            .ok_or_else(overflow)?;
        debit(&mut charged, &charge.wallet, total)?;
    }
    committed
        .into_iter()
        .map(|(wallet, amount)| {
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5). The
            // line was
            // `let spent = settlement.debits.get(&wallet).copied().unwrap_or(U256::ZERO);`.
            let spent = charged.get(&wallet).copied().unwrap_or(U256::ZERO);
            amount
                .checked_sub(spent)
                .map(|left| (wallet, left))
                .ok_or_else(|| {
                    CasperError::RuntimeError("a wallet paid more than it committed".into())
                })
        })
        .collect()
}

fn held_by_kind(
    store: Arc<dyn CellStore>,
    touched: &BTreeMap<TokenKind, Vec<WalletOwner>>,
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): holdings are checked 256-bit
    // sums. The replaced line was `) -> Result<BTreeMap<TokenKind, u128>, CasperError> {`.
) -> Result<BTreeMap<TokenKind, RevAmount>, CasperError> {
    touched
        .iter()
        .map(|(kind, owners)| Ok((kind.clone(), held_of(store.clone(), kind, owners)?)))
        .collect()
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced line was
// `fn held_by(store: Arc<dyn CellStore>, owners: &[WalletOwner]) -> Result<u128, CasperError> {`.
fn held_by(store: Arc<dyn CellStore>, owners: &[WalletOwner]) -> Result<RevAmount, CasperError> {
    held_of(store, &TokenKind::rev(), owners)
}

fn held_of(
    store: Arc<dyn CellStore>,
    kind: &TokenKind,
    owners: &[WalletOwner],
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced lines were
    // `) -> Result<u128, CasperError> {`, `let mut total: u128 = 0;` and `total += b as u128;`.
) -> Result<RevAmount, CasperError> {
    let stacks = RevStacks::new(store).of_kind(kind);
    let mut seen = std::collections::BTreeSet::new();
    let mut total: RevAmount = U256::ZERO;
    for owner in owners {
        if seen.insert(owner.canonical_bytes()) {
            let b = stacks
                .balance(owner)
                .map_err(|e| CasperError::RuntimeError(format!("settlement: {e}")))?;
            total = total.checked_add(b).ok_or_else(overflow)?;
        }
    }
    Ok(total)
}

pub fn audit(store: Arc<dyn CellStore>, wallets: &[WalletOwner]) -> Result<Audit, CasperError> {
    let mut all = wallets.to_vec();
    all.push(compute_wallet_owner());
    let held = held_by(store.clone(), &all)?;
    let native = |e: rholang::rust::interpreter::accounting::rev_stack::RevStackError| {
        CasperError::RuntimeError(format!("audit: {e}"))
    };
    Ok(Audit {
        held,
        legacy_bonds: legacy_bonds(store.as_ref()).map_err(native)?,
        supply: genesis_supply(store.as_ref()).map_err(native)?,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Audit {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the holdings are a token
    // amount, and an overflow counts as not conserved. The replaced lines were
    // `pub held: u128,` and
    // `pub fn conserved(&self) -> bool { self.held + self.legacy_bonds as u128 == self.supply as u128 }`.
    pub held: RevAmount,
    pub legacy_bonds: RevAmount,
    pub supply: RevAmount,
}

impl Audit {
    pub fn conserved(&self) -> bool {
        self.held
            .checked_add(self.legacy_bonds)
            .is_some_and(|total| total == self.supply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boxcar_chunks_cover_the_phlo_exactly() {
        assert_eq!(Boxcar::unbounded().chunks(10), vec![10]);
        assert_eq!(Boxcar::of(3).chunks(10), vec![3, 3, 3, 1]);
        assert_eq!(Boxcar::of(5).chunks(10), vec![5, 5]);
        assert_eq!(Boxcar::of(0), Boxcar::unbounded());
        assert_eq!(Boxcar::of(4).chunks(0), Vec::<u64>::new());
    }
}

#[derive(Clone, PartialEq, ::prost::Message)]
// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 4): tag 1 holds the 32-byte
// DeployIdV6, and each amount is a 32-byte big-endian token amount under a new tag. Tags 3, 5
// and 7 are reserved. The phlo fields stay 64-bit.
pub struct ChargeProto {
    #[prost(bytes = "bytes", tag = "1")]
    pub envelope_id: Bytes,
    #[prost(bytes = "bytes", tag = "2")]
    pub wallet: Bytes,
    // #[prost(uint64, tag = "3")]
    // pub phlo_price: u64,
    #[prost(uint64, tag = "4")]
    pub comm_phlo: u64,
    // #[prost(uint64, tag = "5")]
    // pub comm_rev: u64,
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6; step 5): the compute
    // fields are reserved, tags 6 and 10, and the stored-byte phlo and its REV take tags 11 and
    // 12 (S4, Q18). The lines were `#[prost(uint64, tag = "6")]`, `pub compute_phlo: u64,`,
    // `#[prost(bytes = "bytes", tag = "10")]` and `pub compute_rev: Bytes,`.
    // #[prost(uint64, tag = "7")]
    // pub compute_rev: u64,
    #[prost(bytes = "bytes", tag = "8")]
    pub phlo_price: Bytes,
    #[prost(bytes = "bytes", tag = "9")]
    pub comm_rev: Bytes,
    #[prost(uint64, tag = "11")]
    pub byte_phlo: u64,
    #[prost(bytes = "bytes", tag = "12")]
    pub byte_rev: Bytes,
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5): the record form of
// an owner draw (S4, section 2). Amounts are 32-byte big-endian.
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct OwnerDrawProto {
    #[prost(bytes = "bytes", tag = "1")]
    pub deploy_id: Bytes,
    #[prost(bytes = "bytes", tag = "2")]
    pub wallet: Bytes,
    #[prost(uint64, tag = "3")]
    pub comm_phlo: u64,
    #[prost(bytes = "bytes", tag = "4")]
    pub comm_rev: Bytes,
    #[prost(uint64, tag = "5")]
    pub byte_phlo: u64,
    #[prost(bytes = "bytes", tag = "6")]
    pub byte_rev: Bytes,
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the amount is a 32-byte
// big-endian token amount under tag 3; tag 2 is reserved.
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct WalletAmountProto {
    #[prost(bytes = "bytes", tag = "1")]
    pub wallet: Bytes,
    // #[prost(uint64, tag = "2")]
    // pub amount: u64,
    #[prost(bytes = "bytes", tag = "3")]
    pub amount: Bytes,
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SettlementProto {
    #[prost(message, repeated, tag = "1")]
    pub charges: Vec<ChargeProto>,
    #[prost(bytes = "bytes", tag = "2")]
    pub proposer: Bytes,
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the credits are 32-byte
    // big-endian token amounts under tags 8 and 9; tags 3 and 4 are reserved. Greg's surface
    // charges retire from the record, and tag 7 is reserved.
    // #[prost(uint64, tag = "3")]
    // pub proposer_credit: u64,
    // #[prost(uint64, tag = "4")]
    // pub compute_credit: u64,
    #[prost(message, repeated, tag = "5")]
    pub released: Vec<WalletAmountProto>,
    #[prost(message, repeated, tag = "6")]
    pub transfers: Vec<TransferProto>,
    // Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G5): the commented proto
    // field `surface_charges` of Greg's surface draws, which is not adopted; tag 7 stays reserved.
    // Restore:
    // sed -n '1063,1064p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__src__rust__v6__settle.rs
    #[prost(bytes = "bytes", tag = "8")]
    pub proposer_credit: Bytes,
    #[prost(bytes = "bytes", tag = "9")]
    pub compute_credit: Bytes,
    // Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5): the owner draws
    // of the block's runs, under a fresh tag (S4; plan A.3).
    #[prost(message, repeated, tag = "10")]
    pub owner_draws: Vec<OwnerDrawProto>,
}

// Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G5): the commented
// `SurfaceChargeProto`, the proto form of Greg's surface draw, which is not adopted. Restore:
// sed -n '1075,1093p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__src__rust__v6__settle.rs

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct TransferProto {
    #[prost(bytes = "bytes", tag = "1")]
    pub envelope_id: Bytes,
    #[prost(bytes = "bytes", tag = "2")]
    pub from: Bytes,
    #[prost(bytes = "bytes", tag = "3")]
    pub to: Bytes,
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the amount is a 32-byte
    // big-endian token amount under tag 8; tag 4 is reserved.
    // #[prost(uint64, tag = "4")]
    // pub amount: u64,
    #[prost(bytes = "bytes", tag = "5")]
    pub kind: Bytes,
    #[prost(bool, tag = "6")]
    pub mint: bool,
    #[prost(bytes = "bytes", tag = "7")]
    pub share_funder: Bytes,
    #[prost(bytes = "bytes", tag = "8")]
    pub amount: Bytes,
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 4): the record form of a
// settlement below replaces this one. The replaced code follows.
// impl Settlement {
//     pub fn to_proto(&self) -> SettlementProto {
//         SettlementProto {
//             charges: self
//                 .charges
//                 .iter()
//                 .map(|c| ChargeProto {
//                     envelope_id: c.envelope_sig.clone(),
//                     wallet: Bytes::copy_from_slice(&c.wallet),
//                     phlo_price: c.phlo_price,
//                     comm_phlo: c.comm_phlo,
//                     comm_rev: c.comm_rev,
//                     compute_phlo: c.compute_phlo,
//                     compute_rev: c.compute_rev,
//                 })
//                 .collect(),
//             proposer: Bytes::copy_from_slice(&self.proposer),
//             proposer_credit: self.proposer_credit,
//             compute_credit: self.compute_credit,
//             released: self
//                 .released
//                 .iter()
//                 .map(|(w, a)| WalletAmountProto {
//                     wallet: Bytes::copy_from_slice(w),
//                     amount: *a,
//                 })
//                 .collect(),
//             transfers: self
//                 .transfers
//                 .iter()
//                 .map(|t| TransferProto {
//                     envelope_id: t.envelope_sig.clone(),
//                     from: t
//                         .from
//                         .payer()
//                         .map_or_else(Bytes::new, |p| Bytes::from(p.canonical_bytes())),
//                     to: Bytes::from(t.to.canonical_bytes()),
//                     amount: t.amount,
//                     kind: if t.kind.is_rev() {
//                         Bytes::new()
//                     } else {
//                         Bytes::copy_from_slice(t.kind.name())
//                     },
//                     mint: t.from == Source::Mint,
//                     share_funder: match &t.from {
//                         Source::Share { funder, .. } => Bytes::from(funder.canonical_bytes()),
//                         _ => Bytes::new(),
//                     },
//                 })
//                 .collect(),
//             surface_charges: self
//                 .surface_charges
//                 .iter()
//                 .map(|sc| SurfaceChargeProto {
//                     envelope_id: sc.envelope_sig.clone(),
//                     purse: Bytes::from(sc.purse.canonical_bytes()),
//                     phlo_price: sc.phlo_price,
//                     cells: sc.cells,
//                     owed: sc.owed,
//                     drawn: sc.drawn,
//                     compute: sc.compute,
//                 })
//                 .collect(),
//         }
//     }
//
//     pub fn from_proto(proto: SettlementProto) -> Result<Self, String> {
//         let charges: Vec<EnvelopeCharge> = proto
//             .charges
//             .into_iter()
//             .map(|c| {
//                 let comm = c.comm_phlo.checked_mul(c.phlo_price);
//                 let compute = c.compute_phlo.checked_mul(c.phlo_price);
//                 if comm != Some(c.comm_rev) || compute != Some(c.compute_rev) {
//                     return Err("a recorded charge is not its phlo times its price".to_string());
//                 }
//                 Ok(EnvelopeCharge {
//                     envelope_sig: c.envelope_id,
//                     wallet: c.wallet.to_vec(),
//                     phlo_price: c.phlo_price,
//                     comm_phlo: c.comm_phlo,
//                     comm_rev: c.comm_rev,
//                     compute_phlo: c.compute_phlo,
//                     compute_rev: c.compute_rev,
//                 })
//             })
//             .collect::<Result<_, _>>()?;
//         let mut debits: BTreeMap<WalletId, RevAmount> = BTreeMap::new();
//         let (mut comm, mut compute) = (0u64, 0u64);
//         let sum = |a: u64, b: u64| a.checked_add(b).ok_or("a recorded amount overflows");
//         for c in &charges {
//             let d = debits.entry(c.wallet.clone()).or_insert(0);
//             *d = sum(*d, sum(c.comm_rev, c.compute_rev)?)?;
//             comm = sum(comm, c.comm_rev)?;
//             compute = sum(compute, c.compute_rev)?;
//         }
//         let surface_charges = proto
//             .surface_charges
//             .iter()
//             .map(|sc| {
//                 let purse = WalletOwner::from_canonical_bytes(&sc.purse)
//                     .ok_or("a recorded surface charge names no purse")?;
//                 if sc.envelope_id.is_empty() || (sc.cells == 0 && sc.compute == 0) {
//                     return Err("a recorded surface charge names no envelope and no phlo");
//                 }
//                 let phlo = sc.cells.checked_add(sc.compute);
//                 if phlo.and_then(|p| p.checked_mul(sc.phlo_price)) != Some(sc.owed)
//                     || sc.drawn > sc.owed
//                 {
//                     return Err("a recorded surface charge does not add up");
//                 }
//                 Ok(SurfaceCharge {
//                     envelope_sig: sc.envelope_id.clone(),
//                     purse,
//                     phlo_price: sc.phlo_price,
//                     cells: sc.cells,
//                     compute: sc.compute,
//                     owed: sc.owed,
//                     drawn: sc.drawn,
//                 })
//             })
//             .collect::<Result<Vec<_>, &str>>()?;
//         for sc in surface_charges.iter().filter(|sc| sc.drawn > 0) {
//             let d = debits.entry(wallet_channel_id(&sc.purse)).or_insert(0);
//             *d = sum(*d, sc.drawn)?;
//             comm = sum(comm, sc.drawn)?;
//         }
//         if comm != proto.proposer_credit || compute != proto.compute_credit {
//             return Err("the recorded credits do not add up to the recorded charges".to_string());
//         }
//         let released = proto
//             .released
//             .into_iter()
//             .map(|r| (r.wallet.to_vec(), r.amount))
//             .collect();
//         let transfers = proto
//             .transfers
//             .into_iter()
//             .map(|t| {
//                 let owner = |b: &Bytes| {
//                     WalletOwner::from_canonical_bytes(b)
//                         .ok_or_else(|| "a recorded transfer names no wallet".to_string())
//                 };
//                 if t.amount == 0 {
//                     return Err("a recorded transfer moves nothing".to_string());
//                 }
//                 let kind = if t.kind.is_empty() {
//                     TokenKind::rev()
//                 } else {
//                     TokenKind::from_name(t.kind.to_vec())
//                         .ok_or_else(|| "a recorded transfer names no kind".to_string())?
//                 };
//                 let from = match (t.mint, kind.is_rev()) {
//                     (true, true) => return Err("a recorded transfer mints REV".to_string()),
//                     (true, false) if t.from.is_empty() => Source::Mint,
//                     (true, false) => return Err("a recorded mint names a payer".to_string()),
//                     (false, _) if t.share_funder.is_empty() => Source::Wallet(owner(&t.from)?),
//                     (false, true) => Source::Share {
//                         process: owner(&t.from)?,
//                         funder: owner(&t.share_funder)?,
//                     },
//                     (false, false) => return Err("a recorded refusal is not REV".to_string()),
//                 };
//                 if t.mint && !t.share_funder.is_empty() {
//                     return Err("a recorded mint names a share".to_string());
//                 }
//                 Ok(NativeTransfer {
//                     envelope_sig: t.envelope_id.clone(),
//                     kind,
//                     from,
//                     to: owner(&t.to)?,
//                     amount: t.amount,
//                 })
//             })
//             .collect::<Result<Vec<_>, String>>()?;
//         Ok(Settlement {
//             charges,
//             debits,
//             proposer: proto.proposer.to_vec(),
//             proposer_credit: proto.proposer_credit,
//             compute_credit: proto.compute_credit,
//             released,
//             transfers,
//             surface_charges,
//         })
//     }
//
//     pub fn charged_phlo(&self, envelope: &[u8]) -> Option<u64> {
//         self.charges
//             .iter()
//             .find(|c| c.envelope_sig.as_ref() == envelope)
//             .map(|c| c.comm_phlo + c.compute_phlo)
//     }
// }

// Added by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 4): the record form of a
// settlement with DeployIdV6 keys and 32-byte big-endian token amounts. Greg's surface draws
// are not recorded. Decoding refuses an amount or a key of the wrong length, and a credit or a
// charge that does not add up.
impl Settlement {
    pub fn to_proto(&self) -> SettlementProto {
        SettlementProto {
            charges: self
                .charges
                .iter()
                .map(|c| ChargeProto {
                    envelope_id: Bytes::copy_from_slice(c.deploy_id.as_ref()),
                    wallet: Bytes::copy_from_slice(&c.wallet),
                    phlo_price: amount_bytes(c.phlo_price),
                    comm_phlo: c.comm_phlo,
                    comm_rev: amount_bytes(c.comm_rev),
                    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6; step
                    // 5). The lines were `compute_phlo: c.compute_phlo,` and
                    // `compute_rev: amount_bytes(c.compute_rev),`.
                    byte_phlo: c.byte_phlo,
                    byte_rev: amount_bytes(c.byte_rev),
                })
                .collect(),
            // Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5).
            owner_draws: self
                .owner_draws
                .iter()
                .map(|d| OwnerDrawProto {
                    deploy_id: Bytes::copy_from_slice(d.deploy_id.as_ref()),
                    wallet: Bytes::copy_from_slice(&d.wallet),
                    comm_phlo: d.comm_phlo,
                    comm_rev: amount_bytes(d.comm_rev),
                    byte_phlo: d.byte_phlo,
                    byte_rev: amount_bytes(d.byte_rev),
                })
                .collect(),
            proposer: Bytes::copy_from_slice(&self.proposer),
            proposer_credit: amount_bytes(self.proposer_credit),
            compute_credit: amount_bytes(self.compute_credit),
            released: self
                .released
                .iter()
                .map(|(w, a)| WalletAmountProto {
                    wallet: Bytes::copy_from_slice(w),
                    amount: amount_bytes(*a),
                })
                .collect(),
            transfers: self
                .transfers
                .iter()
                .map(|t| TransferProto {
                    envelope_id: Bytes::copy_from_slice(t.deploy_id.as_ref()),
                    from: t
                        .from
                        .payer()
                        .map_or_else(Bytes::new, |p| Bytes::from(p.canonical_bytes())),
                    to: Bytes::from(t.to.canonical_bytes()),
                    amount: amount_bytes(t.amount),
                    kind: if t.kind.is_rev() {
                        Bytes::new()
                    } else {
                        Bytes::copy_from_slice(t.kind.name())
                    },
                    mint: t.from == Source::Mint,
                    share_funder: match &t.from {
                        Source::Share { funder, .. } => Bytes::from(funder.canonical_bytes()),
                        _ => Bytes::new(),
                    },
                })
                .collect(),
        }
    }

    pub fn from_proto(proto: SettlementProto) -> Result<Self, String> {
        let mut charges: Vec<EnvelopeCharge> = Vec::with_capacity(proto.charges.len());
        for c in proto.charges {
            let phlo_price = amount_from_bytes(&c.phlo_price, "a charge's price")?;
            let comm_rev = amount_from_bytes(&c.comm_rev, "a charge's COMM amount")?;
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6; step 5). The
            // replaced lines were
            // `let compute_rev = amount_from_bytes(&c.compute_rev, "a charge's compute amount")?;`,
            // `|| phlo_price.mul_u64(c.compute_phlo) != Some(compute_rev)`,
            // `compute_phlo: c.compute_phlo,` and `compute_rev,`.
            let byte_rev = amount_from_bytes(&c.byte_rev, "a charge's stored-byte amount")?;
            if phlo_price.mul_u64(c.comm_phlo) != Some(comm_rev)
                || phlo_price.mul_u64(c.byte_phlo) != Some(byte_rev)
            {
                return Err("a recorded charge is not its phlo times its price".to_string());
            }
            charges.push(EnvelopeCharge {
                deploy_id: deploy_id_from_bytes(&c.envelope_id)?,
                wallet: c.wallet.to_vec(),
                phlo_price,
                comm_phlo: c.comm_phlo,
                comm_rev,
                byte_phlo: c.byte_phlo,
                byte_rev,
            });
        }
        // Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5): an owner
        // draw names its envelope and a 32-byte purse, and its amounts decode canonically (S4).
        let mut owner_draws: Vec<OwnerDrawRow> = Vec::with_capacity(proto.owner_draws.len());
        for d in proto.owner_draws {
            if d.wallet.len() != 32 {
                return Err("a recorded owner draw names no 32-byte purse".to_string());
            }
            owner_draws.push(OwnerDrawRow {
                deploy_id: deploy_id_from_bytes(&d.deploy_id)?,
                wallet: d.wallet.to_vec(),
                comm_phlo: d.comm_phlo,
                comm_rev: amount_from_bytes(&d.comm_rev, "an owner draw's COMM amount")?,
                byte_phlo: d.byte_phlo,
                byte_rev: amount_from_bytes(&d.byte_rev, "an owner draw's stored-byte amount")?,
            });
        }
        let mut debits: BTreeMap<WalletId, RevAmount> = BTreeMap::new();
        let (mut comm, mut compute) = (U256::ZERO, U256::ZERO);
        let sum = |a: U256, b: U256| {
            a.checked_add(b)
                .ok_or_else(|| "a recorded amount overflows".to_string())
        };
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1, 3 and 6; step 5): the
        // debits and the credits hold the owner draws (S4). The replaced lines were
        // `*d = sum(*d, sum(c.comm_rev, c.compute_rev)?)?;` and
        // `compute = sum(compute, c.compute_rev)?;`.
        for c in &charges {
            let d = debits.entry(c.wallet.clone()).or_insert(U256::ZERO);
            *d = sum(*d, sum(c.comm_rev, c.byte_rev)?)?;
            comm = sum(comm, c.comm_rev)?;
            compute = sum(compute, c.byte_rev)?;
        }
        for o in &owner_draws {
            let d = debits.entry(o.wallet.clone()).or_insert(U256::ZERO);
            *d = sum(*d, sum(o.comm_rev, o.byte_rev)?)?;
            comm = sum(comm, o.comm_rev)?;
            compute = sum(compute, o.byte_rev)?;
        }
        let proposer_credit = amount_from_bytes(&proto.proposer_credit, "the proposer credit")?;
        let compute_credit = amount_from_bytes(&proto.compute_credit, "the compute credit")?;
        if comm != proposer_credit || compute != compute_credit {
            return Err("the recorded credits do not add up to the recorded charges".to_string());
        }
        let mut released = BTreeMap::new();
        for r in proto.released {
            released.insert(
                r.wallet.to_vec(),
                amount_from_bytes(&r.amount, "a release")?,
            );
        }
        let mut transfers = Vec::with_capacity(proto.transfers.len());
        for t in proto.transfers {
            let owner = |b: &Bytes| {
                WalletOwner::from_canonical_bytes(b)
                    .ok_or_else(|| "a recorded transfer names no wallet".to_string())
            };
            let amount = amount_from_bytes(&t.amount, "a transfer")?;
            if amount.is_zero() {
                return Err("a recorded transfer moves nothing".to_string());
            }
            let kind = if t.kind.is_empty() {
                TokenKind::rev()
            } else {
                TokenKind::from_name(t.kind.to_vec())
                    .ok_or_else(|| "a recorded transfer names no kind".to_string())?
            };
            let from = match (t.mint, kind.is_rev()) {
                (true, true) => return Err("a recorded transfer mints REV".to_string()),
                (true, false) if t.from.is_empty() => Source::Mint,
                (true, false) => return Err("a recorded mint names a payer".to_string()),
                (false, _) if t.share_funder.is_empty() => Source::Wallet(owner(&t.from)?),
                (false, true) => Source::Share {
                    process: owner(&t.from)?,
                    funder: owner(&t.share_funder)?,
                },
                (false, false) => return Err("a recorded refusal is not REV".to_string()),
            };
            if t.mint && !t.share_funder.is_empty() {
                return Err("a recorded mint names a share".to_string());
            }
            transfers.push(NativeTransfer {
                deploy_id: deploy_id_from_bytes(&t.envelope_id)?,
                kind,
                from,
                to: owner(&t.to)?,
                amount,
            });
        }
        Ok(Settlement {
            charges,
            debits,
            proposer: proto.proposer.to_vec(),
            proposer_credit,
            compute_credit,
            released,
            transfers,
            // Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5).
            owner_draws,
        })
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6; step 5). The line was
    // `.and_then(|c| c.comm_phlo.checked_add(c.compute_phlo))`.
    pub fn charged_phlo(&self, envelope: &[u8]) -> Option<u64> {
        self.charges
            .iter()
            .find(|c| c.deploy_id.as_ref() == envelope)
            .and_then(|c| c.comm_phlo.checked_add(c.byte_phlo))
    }
}

#[cfg(test)]
mod proto_tests {
    use super::*;

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 4): the fixture keys its
    // charges and transfers by DeployIdV6, holds 256-bit amounts and no surface charges. The
    // replaced fixture used `envelope_sig: Bytes::from_static(id)`, u64 amounts and
    // `surface_charges: Vec::new()`.
    fn id(n: u8) -> DeployIdV6 {
        DeployIdV6::try_from([n; 32].as_slice()).expect("a 32-byte deploy id")
    }

    fn amount(n: u64) -> U256 { U256::from_u64(n) }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1, 3 and 6; step 5): the rows
    // carry stored-byte phlo, and one owner draw adds 3 COMM REV and 6 byte REV to the debits
    // and the credits (S4). The replaced lines were `compute_phlo: compute,`,
    // `compute_rev: amount(compute * 3),`,
    // `debits: BTreeMap::from([(vec![1; 32], amount(39)), (vec![2; 32], amount(12))]),`,
    // `proposer_credit: amount(9),` and `compute_credit: amount(42),`.
    fn settlement() -> Settlement {
        let charge = |n: u8, wallet: u8, comm: u64, bytes: u64| EnvelopeCharge {
            deploy_id: id(n),
            wallet: vec![wallet; 32],
            phlo_price: amount(3),
            comm_phlo: comm,
            comm_rev: amount(comm * 3),
            byte_phlo: bytes,
            byte_rev: amount(bytes * 3),
        };
        let charges = vec![charge(1, 1, 2, 10), charge(2, 1, 1, 0), charge(3, 2, 0, 4)];
        Settlement {
            debits: BTreeMap::from([
                (vec![1; 32], amount(39)),
                (vec![2; 32], amount(12)),
                (vec![7; 32], amount(9)),
            ]),
            charges,
            proposer: vec![9; 32],
            proposer_credit: amount(12),
            compute_credit: amount(48),
            owner_draws: vec![OwnerDrawRow {
                deploy_id: id(1),
                wallet: vec![7; 32],
                comm_phlo: 1,
                comm_rev: amount(3),
                byte_phlo: 2,
                byte_rev: amount(6),
            }],
            released: BTreeMap::from([(vec![1; 32], amount(61))]),
            transfers: vec![
                NativeTransfer {
                    deploy_id: id(1),
                    kind: TokenKind::rev(),
                    from: Source::Wallet(WalletOwner::Unforgeable(vec![5; 32])),
                    to: WalletOwner::Unforgeable(vec![6; 32]),
                    amount: amount(7),
                },
                NativeTransfer {
                    deploy_id: id(2),
                    kind: TokenKind::from_name(vec![4; 32]).expect("a token kind"),
                    from: Source::Mint,
                    to: WalletOwner::Unforgeable(vec![6; 32]),
                    amount: amount(3),
                },
            ],
        }
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 4). The replaced lines
    // were `assert_eq!(s.charged_phlo(b"a"), Some(12));`, `bad.charges[0].comm_rev += 1;` and
    // `bad.compute_credit += 1;`.
    #[test]
    fn a_settlement_round_trips_and_its_arithmetic_is_checked() {
        let s = settlement();
        assert_eq!(Settlement::from_proto(s.to_proto()), Ok(s.clone()));
        assert_eq!(s.charged_phlo(id(1).as_ref()), Some(12));
        let mut bad = s.to_proto();
        bad.charges[0].comm_rev = amount_bytes(amount(7));
        assert!(Settlement::from_proto(bad).is_err());
        let mut bad = s.to_proto();
        bad.compute_credit = amount_bytes(amount(43));
        assert!(Settlement::from_proto(bad).is_err());
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, M5 AcceptsDevRange and NoWrap):
    // a settlement above the signed 64-bit range round trips, an amount that is not 32 bytes is
    // refused, and a charge whose product leaves the token range never decodes.
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1, 3 and 6; step 5): the row
    // carries stored-byte phlo and the settlement holds no owner draw. The replaced lines were
    // `compute_phlo: 0,` and `compute_rev: U256::ZERO,`.
    #[test]
    fn a_settlement_above_i64_round_trips_and_never_wraps() {
        let above_i64 = U256::from_u128(u128::from(u64::MAX) * 4);
        let mut s = settlement();
        s.charges = vec![EnvelopeCharge {
            deploy_id: id(4),
            wallet: vec![1; 32],
            phlo_price: above_i64,
            comm_phlo: 1,
            comm_rev: above_i64,
            byte_phlo: 0,
            byte_rev: U256::ZERO,
        }];
        s.owner_draws = Vec::new();
        s.debits = BTreeMap::from([(vec![1; 32], above_i64)]);
        s.proposer_credit = above_i64;
        s.compute_credit = U256::ZERO;
        assert_eq!(Settlement::from_proto(s.to_proto()), Ok(s.clone()));
        assert!(s.is_balanced());
        let mut short = s.to_proto();
        short.proposer_credit = Bytes::copy_from_slice(&[1u8; 8]);
        assert!(Settlement::from_proto(short).is_err());
        let half = U256::from_be_bytes({
            let mut b = [0u8; 32];
            b[0] = 0x80;
            b
        });
        let mut wrapped = s.to_proto();
        wrapped.charges[0].phlo_price = amount_bytes(half);
        wrapped.charges[0].comm_phlo = 2;
        wrapped.charges[0].comm_rev = amount_bytes(U256::ZERO);
        wrapped.proposer_credit = amount_bytes(U256::ZERO);
        assert!(Settlement::from_proto(wrapped).is_err());
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, M5 Conservation): the audit
    // adds in the token range, and an overflow is not conserved.
    #[test]
    fn an_audit_that_overflows_is_not_conserved() {
        let supply = U256::from_u128(u128::MAX);
        let conserved = Audit {
            held: supply.checked_sub(amount(5)).expect("a smaller holding"),
            legacy_bonds: amount(5),
            supply,
        };
        assert!(conserved.conserved());
        let overflowing = Audit {
            held: U256::MAX,
            legacy_bonds: amount(1),
            supply: U256::MAX,
        };
        assert!(!overflowing.conserved());
    }

    #[test]
    fn a_recorded_settlement_cannot_mint_rev() {
        let mut bad = settlement().to_proto();
        bad.transfers[1].kind = Bytes::new();
        assert_eq!(
            Settlement::from_proto(bad),
            Err("a recorded transfer mints REV".to_string())
        );
        let mut bad = settlement().to_proto();
        bad.transfers[1].kind = Bytes::from(TokenKind::rev().name().to_vec());
        assert!(Settlement::from_proto(bad).is_err());
        let mut bad = settlement().to_proto();
        bad.transfers[1].from =
            Bytes::from(WalletOwner::Unforgeable(vec![5; 32]).canonical_bytes());
        assert!(Settlement::from_proto(bad).is_err());
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5): an owner draw
    // round trips, it is debited from its purse, its REV is part of the credits, and a draw
    // whose purse is not 32 bytes or whose REV the credits do not hold never decodes (S4).
    #[test]
    fn an_owner_draw_round_trips_and_is_part_of_the_credits() {
        let s = settlement();
        let decoded = Settlement::from_proto(s.to_proto()).expect("a recorded settlement");
        assert_eq!(decoded.owner_draws, s.owner_draws);
        assert_eq!(decoded.debits.get(&vec![7; 32]), Some(&amount(9)));
        assert!(decoded.is_balanced());
        let mut dropped = s.to_proto();
        dropped.owner_draws.clear();
        assert!(Settlement::from_proto(dropped).is_err());
        let mut short = s.to_proto();
        short.owner_draws[0].wallet = Bytes::copy_from_slice(&[7u8; 8]);
        assert!(Settlement::from_proto(short).is_err());
        let mut widened = s.to_proto();
        widened.owner_draws[0].byte_rev = amount_bytes(amount(7));
        assert!(Settlement::from_proto(widened).is_err());
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 4): the keys of a recorded
    // settlement are DeployIdV6 values.
    #[test]
    fn a_recorded_settlement_key_must_be_a_deploy_id() {
        let mut bad = settlement().to_proto();
        bad.charges[0].envelope_id = Bytes::from_static(b"a");
        assert!(Settlement::from_proto(bad).is_err());
        let mut bad = settlement().to_proto();
        bad.transfers[0].envelope_id = Bytes::from_static(b"a");
        assert!(Settlement::from_proto(bad).is_err());
    }
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): Greg's surface draws arrive
// beside the settlement, a charge total is a checked 256-bit sum, and the error is a
// CasperError. The replaced lines were
// `) -> Result<(), rholang::rust::interpreter::accounting::rev_stack::RevStackError> {`,
// `for sc in settlement.surface_charges.iter().filter(|sc| sc.drawn > 0) {` and
// `funders::draw(store, funded, charge.comm_rev + charge.compute_rev)?;`; each funder call
// returned its error with `?`.
// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5): the owner-draw
// rows of the settlement replace Greg's surface draws, and a draw on a funded process purse
// settles through its funders (S4). The replaced lines were `surface_draws: &[SurfaceCharge],`,
// `for sc in surface_draws.iter().filter(|sc| !sc.drawn.is_zero()) {`,
// `if sc.purse.has_funders() {` and
// `funders::draw(store, &sc.purse, sc.drawn).map_err(native)?;`, and
// `.checked_add(charge.compute_rev)` in the charge loop.
fn settle_funders(
    store: &dyn CellStore,
    settlement: &Settlement,
    owners: &BTreeMap<WalletId, WalletOwner>,
) -> Result<(), CasperError> {
    let native = |e: rholang::rust::interpreter::accounting::rev_stack::RevStackError| {
        CasperError::RuntimeError(format!("settlement: {e}"))
    };
    for t in &settlement.transfers {
        if let Source::Share { process, funder } = &t.from {
            funders::refuse(store, process, funder, t.amount).map_err(native)?;
        }
    }
    for t in settlement.transfers.iter().filter(|t| t.kind.is_rev()) {
        if let Source::Wallet(funder) = &t.from {
            if t.to.has_funders() {
                funders::credit(store, &t.to, funder, t.amount).map_err(native)?;
            }
        }
    }
    for draw in &settlement.owner_draws {
        if let Some(funded) = owners.get(&draw.wallet).filter(|o| o.has_funders()) {
            let total = draw
                .comm_rev
                .checked_add(draw.byte_rev)
                .ok_or_else(overflow)?;
            if !total.is_zero() {
                funders::draw(store, funded, total).map_err(native)?;
            }
        }
    }
    for charge in &settlement.charges {
        if let Some(funded) = owners.get(&charge.wallet).filter(|o| o.has_funders()) {
            let total = charge
                .comm_rev
                .checked_add(charge.byte_rev)
                .ok_or_else(overflow)?;
            funders::draw(store, funded, total).map_err(native)?;
        }
    }
    for t in settlement.transfers.iter().filter(|t| t.kind.is_rev()) {
        if let Source::Wallet(from) = &t.from {
            if from.has_funders() {
                funders::draw(store, from, t.amount).map_err(native)?;
            }
        }
    }
    Ok(())
}
