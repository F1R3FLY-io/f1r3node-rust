use std::collections::BTreeMap;
use std::num::NonZeroU64;
use std::sync::Arc;

use models::rust::block::state_hash::StateHash;
use num_bigint::BigUint;
use prost::bytes::Bytes;
use rholang::rust::interpreter::accounting::comm_ledger::Surface;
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

use super::gate::{GateEntry, GateInput, WalletId};
use super::hooks::{after_settlement, HookCall};
use super::run::EnvelopeRun;
use super::surface::{is_own, surface_purse, Surfaces};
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
    pub envelope_sig: Bytes,
    pub wallet: WalletId,
    pub phlo_price: u64,
    pub comm_phlo: u64,
    pub comm_rev: u64,
    pub compute_phlo: u64,
    pub compute_rev: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeTransfer {
    pub envelope_sig: Bytes,
    pub kind: TokenKind,
    pub from: Source,
    pub to: WalletOwner,
    pub amount: RevAmount,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SurfaceCharge {
    pub envelope_sig: Bytes,
    pub purse: WalletOwner,
    pub phlo_price: u64,
    pub cells: u64,
    pub compute: u64,
    pub owed: RevAmount,
    pub drawn: RevAmount,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settlement {
    pub charges: Vec<EnvelopeCharge>,
    pub debits: BTreeMap<WalletId, RevAmount>,
    pub proposer: WalletId,
    pub proposer_credit: RevAmount,
    pub compute_credit: RevAmount,
    pub released: BTreeMap<WalletId, RevAmount>,
    pub transfers: Vec<NativeTransfer>,
    pub surface_charges: Vec<SurfaceCharge>,
}

impl Settlement {
    pub fn debited(&self) -> RevAmount {
        self.debits
            .values()
            .fold(RevAmount::ZERO, |total, debit| total.saturating_add(*debit))
    }

    pub fn credited(&self) -> RevAmount { self.proposer_credit.saturating_add(self.compute_credit) }

    pub fn is_balanced(&self) -> bool {
        let debited = RevAmount::checked_sum(self.debits.values().copied());
        debited.is_some() && debited == self.proposer_credit.checked_add(self.compute_credit)
    }
}

fn overflow() -> CasperError { CasperError::RuntimeError("a settlement amount overflows".into()) }

fn accrue(total: &mut RevAmount, amount: RevAmount) -> Result<(), CasperError> {
    *total = total.checked_add(amount).ok_or_else(overflow)?;
    Ok(())
}

fn surface_owed(cells: u64, compute: u64, phlo_price: u64) -> Option<RevAmount> {
    let phlo = cells.checked_add(compute)?;
    Some(RevAmount::from(phlo as u128 * phlo_price as u128))
}

pub fn charges(
    inputs: &[GateInput],
    entries: &[GateEntry],
    runs: &[EnvelopeRun],
    surfaces: &[Surfaces],
    work: &[Surfaces],
    proposer: &WalletOwner,
) -> Result<Settlement, CasperError> {
    if inputs.len() != entries.len()
        || inputs.len() != runs.len()
        || inputs.len() != surfaces.len()
        || inputs.len() != work.len()
    {
        return Err(CasperError::RuntimeError(
            "settlement needs one gate entry and one run per envelope".into(),
        ));
    }
    let mut charges = Vec::new();
    let mut debits: BTreeMap<WalletId, RevAmount> = BTreeMap::new();
    let mut credit = RevAmount::ZERO;
    let mut compute_credit = RevAmount::ZERO;
    for ((((input, entry), run), surfaces), work) in
        inputs.iter().zip(entries).zip(runs).zip(surfaces).zip(work)
    {
        if !entry.admitted() {
            continue;
        }
        let price = u64::try_from(&input.phlo_price).map_err(|_| overflow())?;
        let payers = input.paying_wallets();
        let mut budget = entry.delta;
        let mut owed: BTreeMap<Vec<u8>, (WalletOwner, u64, u64)> = BTreeMap::new();
        let metered = if run.failed {
            BTreeMap::from([(None, (0, run.compute_phlo))])
        } else {
            own_meter(surfaces, work, &entry.envelope_sig)
        };
        for (key, (cells, compute)) in metered {
            let Some(own) = own_payers(&key, input, &payers) else {
                continue;
            };
            let cells = cells.min(budget);
            budget -= cells;
            let compute = compute.min(budget);
            budget -= compute;
            for payer in own {
                let o = owed.entry(payer.canonical_bytes()).or_insert((payer, 0, 0));
                o.1 = o.1.checked_add(cells).ok_or_else(overflow)?;
                o.2 = o.2.checked_add(compute).ok_or_else(overflow)?;
            }
        }
        for (owner, comm_phlo, compute_phlo) in owed.into_values() {
            let wallet = wallet_channel_id(&owner);
            let comm_rev = comm_phlo.checked_mul(price).ok_or_else(overflow)?;
            let compute_rev = compute_phlo.checked_mul(price).ok_or_else(overflow)?;
            let total_rev = comm_rev.checked_add(compute_rev).ok_or_else(overflow)?;
            let committed = RevAmount::checked_sum(
                entry
                    .commitments
                    .iter()
                    .filter(|c| c.wallet == wallet)
                    .map(|c| RevAmount::from(c.amount)),
            )
            .ok_or_else(overflow)?;
            let total_rev = RevAmount::from(total_rev);
            if total_rev > committed {
                return Err(CasperError::RuntimeError(
                    "a charge exceeds the envelope's commitment".into(),
                ));
            }
            accrue(debits.entry(wallet.clone()).or_default(), total_rev)?;
            accrue(&mut credit, RevAmount::from(comm_rev))?;
            accrue(&mut compute_credit, RevAmount::from(compute_rev))?;
            charges.push(EnvelopeCharge {
                envelope_sig: entry.envelope_sig.clone(),
                wallet,
                phlo_price: price,
                comm_phlo,
                comm_rev,
                compute_phlo,
                compute_rev,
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
        surface_charges: Vec::new(),
    })
}

type Meter = BTreeMap<Option<Surface>, (u64, u64)>;

fn meter<'a>(
    surfaces: &'a Surfaces,
    work: &'a Surfaces,
    keep: impl Fn(&Option<Surface>) -> bool,
) -> Meter {
    let mut m: Meter = BTreeMap::new();
    for (key, cells) in surfaces.iter().filter(|(k, _)| keep(k)) {
        m.entry(key.clone()).or_insert((0, 0)).0 += cells;
    }
    for (key, phlo) in work.iter().filter(|(k, _)| keep(k)) {
        m.entry(key.clone()).or_insert((0, 0)).1 += phlo;
    }
    m
}

pub fn own_meter(surfaces: &Surfaces, work: &Surfaces, envelope: &[u8]) -> Meter {
    meter(surfaces, work, |k| is_own(k, envelope))
}

pub fn own_phlo(surfaces: &Surfaces, work: &Surfaces, envelope: &[u8]) -> u64 {
    own_meter(surfaces, work, envelope)
        .values()
        .map(|(c, w)| c.saturating_add(*w))
        .fold(0u64, u64::saturating_add)
}

fn client(input: &GateInput, payers: &[WalletOwner]) -> Vec<WalletOwner> {
    if payers.contains(&input.deployer) {
        vec![input.deployer.clone()]
    } else {
        payers.to_vec()
    }
}

fn own_payers(
    key: &Option<Surface>,
    input: &GateInput,
    payers: &[WalletOwner],
) -> Option<Vec<WalletOwner>> {
    let Some(owner) = key
        .as_ref()
        .and_then(|s| WalletOwner::from_canonical_bytes(&s.owner))
    else {
        return Some(client(input, payers));
    };
    if payers.contains(&owner) {
        return Some(vec![owner]);
    }
    match owner {
        WalletOwner::Compound(components) if components.iter().all(|c| payers.contains(c)) => {
            Some(components)
        }
        _ => None,
    }
}

pub fn gated_own(key: &Option<Surface>, input: &GateInput) -> bool {
    own_payers(key, input, &input.paying_wallets()).is_none()
}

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
        if charge.phlo_price == 0 {
            continue;
        }
        let phlo_total = charge.comm_phlo + charge.compute_phlo;
        let step = boxcar.0.map_or(phlo_total, NonZeroU64::get);
        let mut left = phlo_total;
        while left > 0 {
            let phlo = step.min(left);
            stacks
                .spend(owner, RevAmount::from(phlo * charge.phlo_price))
                .map_err(native)?;
            left -= phlo;
        }
    }
    for sc in settlement.surface_charges.iter().filter(|sc| sc.drawn > 0) {
        stacks.spend(&sc.purse, sc.drawn).map_err(native)?;
    }
    for (wallet, owner) in owners {
        if settlement
            .debits
            .get(wallet)
            .is_some_and(|debit| *debit > 0)
        {
            stacks.combine(owner).map_err(native)?;
        }
    }
    let mut payers: BTreeMap<(TokenKind, Vec<u8>), (WalletOwner, RevAmount, RevAmount)> =
        BTreeMap::new();
    for t in &settlement.transfers {
        if let Some(from) = t.from.payer() {
            let flow = payers
                .entry((t.kind.clone(), from.canonical_bytes()))
                .or_insert_with(|| (from.clone(), RevAmount::ZERO, RevAmount::ZERO));
            flow.2 = flow.2.checked_add(t.amount).ok_or_else(overflow)?;
        }
    }
    for t in &settlement.transfers {
        if t.from == Source::Mint && t.kind.is_rev() {
            return Err(CasperError::RuntimeError(
                "a settlement cannot mint REV".into(),
            ));
        }
        match payers.get_mut(&(t.kind.clone(), t.to.canonical_bytes())) {
            Some(flow) => flow.1 = flow.1.checked_add(t.amount).ok_or_else(overflow)?,
            None => stacks
                .of_kind(&t.kind)
                .deposit(&t.to, t.amount)
                .map_err(native)?,
        }
    }
    for ((kind, _), (owner, credit, debit)) in &payers {
        stacks
            .of_kind(kind)
            .settle_net(owner, *credit, *debit)
            .map_err(native)?;
    }
    settle_funders(store.as_ref(), settlement, owners).map_err(native)?;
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
    surfaces: &[Surfaces],
    work: &[Surfaces],
    journals: &[Vec<JournalEntry>],
    kept: &[bool],
    proposer: &WalletOwner,
    boxcar: Boxcar,
) -> Result<(Settlement, StateHash), CasperError> {
    let mut settlement = charges(inputs, entries, runs, surfaces, work, proposer)?;
    settlement.transfers = kept_transfers(entries, journals, kept)?;
    settlement.released = released(entries, &settlement)?;
    let mut owners: BTreeMap<WalletId, WalletOwner> = inputs
        .iter()
        .flat_map(GateInput::paying_wallets)
        .map(|o| (wallet_channel_id(&o), o))
        .collect();
    let mut runtime = runtime_manager.spawn_runtime(mid_root).await?;
    runtime
        .reset(&Blake2b256Hash::from_bytes_prost(mid_root))
        .await
        .map_err(CasperError::InterpreterError)?;
    let store = runtime.reducer.space.hot_store().ok_or_else(|| {
        CasperError::RuntimeError("the runtime's space has no native REV layer".into())
    })?;
    let cells: Arc<dyn CellStore> = Arc::new(HotStoreCells(store));
    settlement.surface_charges = surface_charges(
        &RevStacks::new(cells.clone()),
        inputs,
        entries,
        surfaces,
        work,
        &settlement,
    )?;
    for sc in &settlement.surface_charges {
        let wallet = wallet_channel_id(&sc.purse);
        if sc.drawn > 0 {
            accrue(
                settlement.debits.entry(wallet.clone()).or_default(),
                sc.drawn,
            )?;
            accrue(&mut settlement.proposer_credit, sc.drawn)?;
        }
        owners.insert(wallet, sc.purse.clone());
    }
    let mut touched: BTreeMap<TokenKind, Vec<WalletOwner>> = BTreeMap::new();
    let rev = touched.entry(TokenKind::rev()).or_default();
    rev.extend(owners.values().cloned());
    rev.push(proposer.clone());
    rev.push(compute_wallet_owner());
    let mut minted: BTreeMap<TokenKind, BigUint> = BTreeMap::new();
    for t in &settlement.transfers {
        let wallets = touched.entry(t.kind.clone()).or_default();
        wallets.push(t.to.clone());
        match t.from.payer() {
            Some(from) => wallets.push(from.clone()),
            None => *minted.entry(t.kind.clone()).or_default() += t.amount.to_biguint(),
        }
    }
    if minted.contains_key(&TokenKind::rev()) {
        return Err(CasperError::RuntimeError(
            "a settlement cannot mint REV".into(),
        ));
    }
    let before = held_by_kind(cells.clone(), &touched)?;
    let writes = settlement.debited() > 0 || !settlement.transfers.is_empty();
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
    for (kind, held) in &before {
        let expected = held + minted.get(kind).cloned().unwrap_or_default();
        let now = after.get(kind).cloned().unwrap_or_default();
        if now != expected {
            let what = if kind.is_rev() { "REV" } else { "a token kind" };
            return Err(CasperError::RuntimeError(format!(
                "settlement broke conservation of {what}: the settled wallets held {held}, minted {}, and now hold {now}",
                expected - held.clone()
            )));
        }
    }
    if !writes {
        return Ok((settlement, mid_root.clone()));
    }
    let settled_root = runtime.create_checkpoint().await.root.to_bytes_prost();
    Ok((settlement, settled_root))
}

fn surface_charges(
    stacks: &RevStacks,
    inputs: &[GateInput],
    entries: &[GateEntry],
    surfaces: &[Surfaces],
    work: &[Surfaces],
    settlement: &Settlement,
) -> Result<Vec<SurfaceCharge>, CasperError> {
    let mut planned = settlement.debits.clone();
    for t in settlement.transfers.iter().filter(|t| t.kind.is_rev()) {
        if let Some(from) = t.from.payer() {
            accrue(
                planned.entry(wallet_channel_id(from)).or_default(),
                t.amount,
            )?;
        }
    }
    let mut out = Vec::new();
    for (((input, entry), tally), done) in inputs.iter().zip(entries).zip(surfaces).zip(work) {
        if !entry.admitted() {
            continue;
        }
        let envelope = entry.envelope_sig.as_ref();
        for (key, (cells, compute)) in
            meter(tally, done, |k| !is_own(k, envelope) || gated_own(k, input))
        {
            let Some(surface) = key else { continue };
            let surface = &surface;
            let owed = surface_owed(cells, compute, surface.phlo_price).ok_or_else(overflow)?;
            let purses = surface_purse(surface).map_err(CasperError::RuntimeError)?;
            for purse in purses {
                let wallet = wallet_channel_id(&purse);
                let held = stacks
                    .balance(&purse)
                    .map_err(|e| CasperError::RuntimeError(format!("settlement: {e}")))?;
                let used = planned.entry(wallet).or_insert(RevAmount::ZERO);
                if owed > held.saturating_sub(*used) {
                    return Err(CasperError::RuntimeError(
                        "settlement: a surface draw exceeds what the block ledger admitted".into(),
                    ));
                }
                let drawn = owed;
                accrue(used, drawn)?;
                out.push(SurfaceCharge {
                    envelope_sig: entry.envelope_sig.clone(),
                    purse,
                    phlo_price: surface.phlo_price,
                    cells,
                    compute,
                    owed,
                    drawn,
                });
            }
        }
    }
    Ok(out)
}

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
                envelope_sig: e.envelope_sig.clone(),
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
            accrue(
                committed.entry(c.wallet.clone()).or_default(),
                RevAmount::from(c.amount),
            )?;
        }
    }
    committed
        .into_iter()
        .map(|(wallet, amount)| {
            let spent = settlement.debits.get(&wallet).copied().unwrap_or_default();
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
) -> Result<BTreeMap<TokenKind, BigUint>, CasperError> {
    touched
        .iter()
        .map(|(kind, owners)| Ok((kind.clone(), held_of(store.clone(), kind, owners)?)))
        .collect()
}

fn held_by(store: Arc<dyn CellStore>, owners: &[WalletOwner]) -> Result<BigUint, CasperError> {
    held_of(store, &TokenKind::rev(), owners)
}

fn held_of(
    store: Arc<dyn CellStore>,
    kind: &TokenKind,
    owners: &[WalletOwner],
) -> Result<BigUint, CasperError> {
    let stacks = RevStacks::new(store).of_kind(kind);
    let mut seen = std::collections::BTreeSet::new();
    let mut total = BigUint::ZERO;
    for owner in owners {
        if seen.insert(owner.canonical_bytes()) {
            let b = stacks
                .balance(owner)
                .map_err(|e| CasperError::RuntimeError(format!("settlement: {e}")))?;
            total += b.to_biguint();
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Audit {
    pub held: BigUint,
    pub legacy_bonds: RevAmount,
    pub supply: RevAmount,
}

impl Audit {
    pub fn conserved(&self) -> bool {
        &self.held + self.legacy_bonds.to_biguint() == self.supply.to_biguint()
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
pub struct ChargeProto {
    #[prost(bytes = "bytes", tag = "1")]
    pub envelope_id: Bytes,
    #[prost(bytes = "bytes", tag = "2")]
    pub wallet: Bytes,
    #[prost(uint64, tag = "3")]
    pub phlo_price: u64,
    #[prost(uint64, tag = "4")]
    pub comm_phlo: u64,
    #[prost(uint64, tag = "5")]
    pub comm_rev: u64,
    #[prost(uint64, tag = "6")]
    pub compute_phlo: u64,
    #[prost(uint64, tag = "7")]
    pub compute_rev: u64,
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct WalletAmountProto {
    #[prost(bytes = "bytes", tag = "1")]
    pub wallet: Bytes,
    #[prost(uint64, tag = "2")]
    pub amount: u64,
    #[prost(bytes = "bytes", tag = "3")]
    pub wide_amount: Bytes,
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SettlementProto {
    #[prost(message, repeated, tag = "1")]
    pub charges: Vec<ChargeProto>,
    #[prost(bytes = "bytes", tag = "2")]
    pub proposer: Bytes,
    #[prost(uint64, tag = "3")]
    pub proposer_credit: u64,
    #[prost(uint64, tag = "4")]
    pub compute_credit: u64,
    #[prost(message, repeated, tag = "5")]
    pub released: Vec<WalletAmountProto>,
    #[prost(message, repeated, tag = "6")]
    pub transfers: Vec<TransferProto>,
    #[prost(message, repeated, tag = "7")]
    pub surface_charges: Vec<SurfaceChargeProto>,
    #[prost(bytes = "bytes", tag = "8")]
    pub wide_proposer_credit: Bytes,
    #[prost(bytes = "bytes", tag = "9")]
    pub wide_compute_credit: Bytes,
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SurfaceChargeProto {
    #[prost(bytes = "bytes", tag = "1")]
    pub envelope_id: Bytes,
    #[prost(bytes = "bytes", tag = "2")]
    pub purse: Bytes,
    #[prost(uint64, tag = "3")]
    pub phlo_price: u64,
    #[prost(uint64, tag = "4")]
    pub cells: u64,
    #[prost(uint64, tag = "5")]
    pub owed: u64,
    #[prost(uint64, tag = "6")]
    pub drawn: u64,
    #[prost(uint64, tag = "7")]
    pub compute: u64,
    #[prost(bytes = "bytes", tag = "8")]
    pub wide_owed: Bytes,
    #[prost(bytes = "bytes", tag = "9")]
    pub wide_drawn: Bytes,
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct TransferProto {
    #[prost(bytes = "bytes", tag = "1")]
    pub envelope_id: Bytes,
    #[prost(bytes = "bytes", tag = "2")]
    pub from: Bytes,
    #[prost(bytes = "bytes", tag = "3")]
    pub to: Bytes,
    #[prost(uint64, tag = "4")]
    pub amount: u64,
    #[prost(bytes = "bytes", tag = "5")]
    pub kind: Bytes,
    #[prost(bool, tag = "6")]
    pub mint: bool,
    #[prost(bytes = "bytes", tag = "7")]
    pub share_funder: Bytes,
    #[prost(bytes = "bytes", tag = "8")]
    pub wide_amount: Bytes,
}

impl Settlement {
    pub fn to_proto(&self) -> SettlementProto {
        SettlementProto {
            charges: self
                .charges
                .iter()
                .map(|c| ChargeProto {
                    envelope_id: c.envelope_sig.clone(),
                    wallet: Bytes::copy_from_slice(&c.wallet),
                    phlo_price: c.phlo_price,
                    comm_phlo: c.comm_phlo,
                    comm_rev: c.comm_rev,
                    compute_phlo: c.compute_phlo,
                    compute_rev: c.compute_rev,
                })
                .collect(),
            proposer: Bytes::copy_from_slice(&self.proposer),
            proposer_credit: narrow_part(self.proposer_credit),
            wide_proposer_credit: wide_part(self.proposer_credit),
            compute_credit: narrow_part(self.compute_credit),
            wide_compute_credit: wide_part(self.compute_credit),
            released: self
                .released
                .iter()
                .map(|(w, a)| WalletAmountProto {
                    wallet: Bytes::copy_from_slice(w),
                    amount: narrow_part(*a),
                    wide_amount: wide_part(*a),
                })
                .collect(),
            transfers: self
                .transfers
                .iter()
                .map(|t| TransferProto {
                    envelope_id: t.envelope_sig.clone(),
                    from: t
                        .from
                        .payer()
                        .map_or_else(Bytes::new, |p| Bytes::from(p.canonical_bytes())),
                    to: Bytes::from(t.to.canonical_bytes()),
                    amount: narrow_part(t.amount),
                    wide_amount: wide_part(t.amount),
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
            surface_charges: self
                .surface_charges
                .iter()
                .map(|sc| SurfaceChargeProto {
                    envelope_id: sc.envelope_sig.clone(),
                    purse: Bytes::from(sc.purse.canonical_bytes()),
                    phlo_price: sc.phlo_price,
                    cells: sc.cells,
                    owed: narrow_part(sc.owed),
                    wide_owed: wide_part(sc.owed),
                    drawn: narrow_part(sc.drawn),
                    wide_drawn: wide_part(sc.drawn),
                    compute: sc.compute,
                })
                .collect(),
        }
    }

    pub fn from_proto(proto: SettlementProto) -> Result<Self, String> {
        let charges: Vec<EnvelopeCharge> = proto
            .charges
            .into_iter()
            .map(|c| {
                let comm = c.comm_phlo.checked_mul(c.phlo_price);
                let compute = c.compute_phlo.checked_mul(c.phlo_price);
                if comm != Some(c.comm_rev) || compute != Some(c.compute_rev) {
                    return Err("a recorded charge is not its phlo times its price".to_string());
                }
                if c.comm_rev.checked_add(c.compute_rev).is_none() {
                    return Err("a recorded charge overflows".to_string());
                }
                Ok(EnvelopeCharge {
                    envelope_sig: c.envelope_id,
                    wallet: c.wallet.to_vec(),
                    phlo_price: c.phlo_price,
                    comm_phlo: c.comm_phlo,
                    comm_rev: c.comm_rev,
                    compute_phlo: c.compute_phlo,
                    compute_rev: c.compute_rev,
                })
            })
            .collect::<Result<_, _>>()?;
        let mut debits: BTreeMap<WalletId, RevAmount> = BTreeMap::new();
        let (mut comm, mut compute) = (RevAmount::ZERO, RevAmount::ZERO);
        let accrue = |total: &mut RevAmount, amount: RevAmount| {
            *total = total
                .checked_add(amount)
                .ok_or("a recorded amount overflows")?;
            Ok::<(), String>(())
        };
        for c in &charges {
            let debit = debits.entry(c.wallet.clone()).or_default();
            accrue(debit, RevAmount::from(c.comm_rev))?;
            accrue(debit, RevAmount::from(c.compute_rev))?;
            accrue(&mut comm, RevAmount::from(c.comm_rev))?;
            accrue(&mut compute, RevAmount::from(c.compute_rev))?;
        }
        let surface_charges = proto
            .surface_charges
            .iter()
            .map(|sc| {
                let purse = WalletOwner::from_canonical_bytes(&sc.purse)
                    .ok_or("a recorded surface charge names no purse")?;
                if sc.envelope_id.is_empty() || (sc.cells == 0 && sc.compute == 0) {
                    return Err("a recorded surface charge names no envelope and no phlo".into());
                }
                let owed = recorded_amount(sc.owed, &sc.wide_owed)?;
                let drawn = recorded_amount(sc.drawn, &sc.wide_drawn)?;
                if surface_owed(sc.cells, sc.compute, sc.phlo_price) != Some(owed) || drawn > owed {
                    return Err("a recorded surface charge does not add up".into());
                }
                Ok(SurfaceCharge {
                    envelope_sig: sc.envelope_id.clone(),
                    purse,
                    phlo_price: sc.phlo_price,
                    cells: sc.cells,
                    compute: sc.compute,
                    owed,
                    drawn,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        for sc in surface_charges.iter().filter(|sc| sc.drawn > 0) {
            accrue(
                debits.entry(wallet_channel_id(&sc.purse)).or_default(),
                sc.drawn,
            )?;
            accrue(&mut comm, sc.drawn)?;
        }
        let proposer_credit = recorded_amount(proto.proposer_credit, &proto.wide_proposer_credit)?;
        let compute_credit = recorded_amount(proto.compute_credit, &proto.wide_compute_credit)?;
        if comm != proposer_credit || compute != compute_credit {
            return Err("the recorded credits do not add up to the recorded charges".to_string());
        }
        let released = proto
            .released
            .into_iter()
            .map(|r| {
                Ok((
                    r.wallet.to_vec(),
                    recorded_amount(r.amount, &r.wide_amount)?,
                ))
            })
            .collect::<Result<_, String>>()?;
        let transfers = proto
            .transfers
            .into_iter()
            .map(|t| {
                let owner = |b: &Bytes| {
                    WalletOwner::from_canonical_bytes(b)
                        .ok_or_else(|| "a recorded transfer names no wallet".to_string())
                };
                let amount = recorded_amount(t.amount, &t.wide_amount)?;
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
                Ok(NativeTransfer {
                    envelope_sig: t.envelope_id.clone(),
                    kind,
                    from,
                    to: owner(&t.to)?,
                    amount,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(Settlement {
            charges,
            debits,
            proposer: proto.proposer.to_vec(),
            proposer_credit,
            compute_credit,
            released,
            transfers,
            surface_charges,
        })
    }

    pub fn charged_phlo(&self, envelope: &[u8]) -> Option<u64> {
        self.charges
            .iter()
            .find(|c| c.envelope_sig.as_ref() == envelope)
            .map(|c| c.comm_phlo + c.compute_phlo)
    }
}

fn narrow_part(amount: RevAmount) -> u64 { amount.to_u64().unwrap_or(0) }

fn wide_part(amount: RevAmount) -> Bytes {
    match amount.to_u64() {
        Some(_) => Bytes::new(),
        None => Bytes::copy_from_slice(&amount.to_be_bytes()),
    }
}

fn recorded_amount(narrow: u64, wide: &[u8]) -> Result<RevAmount, String> {
    if wide.is_empty() {
        return Ok(RevAmount::from(narrow));
    }
    let bytes: [u8; 32] = wide
        .try_into()
        .map_err(|_| "a recorded wide amount is not 32 bytes".to_string())?;
    let amount = RevAmount::from_be_bytes(bytes);
    if narrow != 0 || amount.to_u64().is_some() {
        return Err("a recorded amount is not canonical".to_string());
    }
    Ok(amount)
}

#[cfg(test)]
mod proto_tests {
    use super::*;

    fn settlement() -> Settlement {
        let charge = |id: &'static [u8], wallet: u8, comm: u64, compute: u64| EnvelopeCharge {
            envelope_sig: Bytes::from_static(id),
            wallet: vec![wallet; 32],
            phlo_price: 3,
            comm_phlo: comm,
            comm_rev: comm * 3,
            compute_phlo: compute,
            compute_rev: compute * 3,
        };
        let charges = vec![
            charge(b"a", 1, 2, 10),
            charge(b"b", 1, 1, 0),
            charge(b"c", 2, 0, 4),
        ];
        Settlement {
            debits: BTreeMap::from([(vec![1; 32], 39u64.into()), (vec![2; 32], 12u64.into())]),
            charges,
            proposer: vec![9; 32],
            proposer_credit: 9u64.into(),
            compute_credit: 42u64.into(),
            released: BTreeMap::from([(vec![1; 32], 61u64.into())]),
            surface_charges: Vec::new(),
            transfers: vec![
                NativeTransfer {
                    envelope_sig: Bytes::from_static(b"a"),
                    kind: TokenKind::rev(),
                    from: Source::Wallet(WalletOwner::Unforgeable(vec![5; 32])),
                    to: WalletOwner::Unforgeable(vec![6; 32]),
                    amount: RevAmount::from(7u64),
                },
                NativeTransfer {
                    envelope_sig: Bytes::from_static(b"b"),
                    kind: TokenKind::from_name(vec![4; 32]).unwrap(),
                    from: Source::Mint,
                    to: WalletOwner::Unforgeable(vec![6; 32]),
                    amount: RevAmount::from(3u64),
                },
            ],
        }
    }

    #[test]
    fn a_settlement_round_trips_and_its_arithmetic_is_checked() {
        let s = settlement();
        assert_eq!(Settlement::from_proto(s.to_proto()), Ok(s.clone()));
        assert_eq!(s.charged_phlo(b"a"), Some(12));
        let mut bad = s.to_proto();
        bad.charges[0].comm_rev += 1;
        assert!(Settlement::from_proto(bad).is_err());
        let mut bad = s.to_proto();
        bad.compute_credit += 1;
        assert!(Settlement::from_proto(bad).is_err());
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

    #[test]
    fn a_recorded_charge_whose_parts_pass_u64_together_is_refused() {
        let mut s = settlement();
        let half = 1u64 << 63;
        s.charges = vec![EnvelopeCharge {
            envelope_sig: Bytes::from_static(b"a"),
            wallet: vec![1; 32],
            phlo_price: 4,
            comm_phlo: 1 << 61,
            comm_rev: half,
            compute_phlo: 1 << 61,
            compute_rev: half,
        }];
        s.debits = BTreeMap::from([(vec![1; 32], RevAmount::from(2 * half as u128))]);
        s.proposer_credit = RevAmount::from(half);
        s.compute_credit = RevAmount::from(half);
        assert!(s.is_balanced());
        assert_eq!(
            Settlement::from_proto(s.to_proto()),
            Err("a recorded charge overflows".to_string())
        );
        s.charges[0].compute_phlo -= 1;
        s.charges[0].compute_rev -= 4;
        s.compute_credit = RevAmount::from(half - 4);
        s.debits = BTreeMap::from([(vec![1; 32], RevAmount::from(2 * half as u128 - 4))]);
        assert_eq!(Settlement::from_proto(s.to_proto()), Ok(s));
    }

    fn wide_settlement() -> Settlement {
        let mut s = settlement();
        let purse = WalletOwner::Unforgeable(vec![7; 32]);
        let drawn = RevAmount::from(5u128 << 62);
        let compute = 1u64 << 63;
        for charge in &mut s.charges {
            (charge.phlo_price, charge.comm_phlo, charge.comm_rev) = (1, 0, 0);
            (charge.compute_phlo, charge.compute_rev) = (compute, compute);
        }
        s.debits = BTreeMap::from([
            (vec![1; 32], RevAmount::from(2 * compute as u128)),
            (vec![2; 32], RevAmount::from(compute)),
            (wallet_channel_id(&purse), drawn),
        ]);
        s.surface_charges = vec![SurfaceCharge {
            envelope_sig: Bytes::from_static(b"a"),
            purse,
            phlo_price: 1 << 62,
            cells: 2,
            compute: 3,
            owed: drawn,
            drawn,
        }];
        s.proposer_credit = drawn;
        s.compute_credit = RevAmount::from(3 * compute as u128);
        s.released = BTreeMap::from([(vec![1; 32], RevAmount::from(1u128 << 64))]);
        s
    }

    #[test]
    fn aggregates_above_u64_round_trip_through_one_canonical_wide_amount() {
        let s = wide_settlement();
        assert!(s.is_balanced());
        let proto = s.to_proto();
        assert_eq!(Settlement::from_proto(proto.clone()), Ok(s));
        let fields: [fn(&mut SettlementProto) -> (&mut u64, &mut Bytes); 5] = [
            |p| (&mut p.proposer_credit, &mut p.wide_proposer_credit),
            |p| (&mut p.compute_credit, &mut p.wide_compute_credit),
            |p| {
                let r = &mut p.released[0];
                (&mut r.amount, &mut r.wide_amount)
            },
            |p| {
                let sc = &mut p.surface_charges[0];
                (&mut sc.owed, &mut sc.wide_owed)
            },
            |p| {
                let sc = &mut p.surface_charges[0];
                (&mut sc.drawn, &mut sc.wide_drawn)
            },
        ];
        for field in fields {
            let mut recorded = proto.clone();
            let (narrow, wide) = field(&mut recorded);
            assert_eq!((*narrow, wide.len()), (0, 32));
            *narrow = 1;
            assert!(Settlement::from_proto(recorded).is_err());
            let mut truncated = proto.clone();
            let (_, wide) = field(&mut truncated);
            *wide = wide.slice(1..);
            assert!(Settlement::from_proto(truncated).is_err());
            let mut small = proto.clone();
            let (_, wide) = field(&mut small);
            *wide = Bytes::copy_from_slice(&RevAmount::from(7u64).to_be_bytes());
            assert!(Settlement::from_proto(small).is_err());
        }
    }

    #[test]
    fn aggregates_up_to_u64_leave_the_wide_fields_empty() {
        let proto = settlement().to_proto();
        assert!(proto.wide_proposer_credit.is_empty());
        assert!(proto.wide_compute_credit.is_empty());
        assert!(proto.released.iter().all(|r| r.wide_amount.is_empty()));
    }

    #[test]
    fn a_transfer_above_u64_round_trips_through_one_canonical_wide_amount() {
        let mut s = settlement();
        for amount in [RevAmount::from(u64::MAX as u128 + 1), RevAmount::MAX] {
            s.transfers[0].amount = amount;
            let proto = s.to_proto();
            assert_eq!(proto.transfers[0].amount, 0);
            assert_eq!(proto.transfers[0].wide_amount.len(), 32);
            assert_eq!(Settlement::from_proto(proto), Ok(s.clone()));
        }
        s.transfers[0].amount = RevAmount::from(u64::MAX);
        let proto = s.to_proto();
        assert_eq!(proto.transfers[0].amount, u64::MAX);
        assert!(proto.transfers[0].wide_amount.is_empty());
        assert_eq!(Settlement::from_proto(proto), Ok(s.clone()));

        let mut bad = s.to_proto();
        bad.transfers[0].wide_amount = Bytes::copy_from_slice(&RevAmount::from(7u64).to_be_bytes());
        bad.transfers[0].amount = 0;
        assert!(Settlement::from_proto(bad).is_err());
        let mut bad = s.to_proto();
        bad.transfers[0].wide_amount = Bytes::copy_from_slice(&RevAmount::MAX.to_be_bytes());
        assert!(Settlement::from_proto(bad).is_err());
        let mut bad = s.to_proto();
        bad.transfers[0].amount = 0;
        bad.transfers[0].wide_amount = Bytes::from(vec![1; 31]);
        assert!(Settlement::from_proto(bad).is_err());
        let mut bad = s.to_proto();
        bad.transfers[0].amount = 0;
        bad.transfers[0].wide_amount = Bytes::new();
        assert!(Settlement::from_proto(bad).is_err());
    }
}

fn settle_funders(
    store: &dyn CellStore,
    settlement: &Settlement,
    owners: &BTreeMap<WalletId, WalletOwner>,
) -> Result<(), rholang::rust::interpreter::accounting::rev_stack::RevStackError> {
    for t in &settlement.transfers {
        if let Source::Share { process, funder } = &t.from {
            funders::refuse(store, process, funder, t.amount)?;
        }
    }
    for t in settlement.transfers.iter().filter(|t| t.kind.is_rev()) {
        if let Source::Wallet(funder) = &t.from {
            if t.to.has_funders() {
                funders::credit(store, &t.to, funder, t.amount)?;
            }
        }
    }
    for sc in settlement.surface_charges.iter().filter(|sc| sc.drawn > 0) {
        if sc.purse.has_funders() {
            funders::draw(store, &sc.purse, sc.drawn)?;
        }
    }
    for charge in &settlement.charges {
        if let Some(funded) = owners.get(&charge.wallet).filter(|o| o.has_funders()) {
            funders::draw(
                store,
                funded,
                RevAmount::from(charge.comm_rev + charge.compute_rev),
            )?;
        }
    }
    for t in settlement.transfers.iter().filter(|t| t.kind.is_rev()) {
        if let Source::Wallet(from) = &t.from {
            if from.has_funders() {
                funders::draw(store, from, t.amount)?;
            }
        }
    }
    Ok(())
}
