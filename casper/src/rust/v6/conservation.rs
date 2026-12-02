use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{GPrivate, GUnforgeable, Par};
use models::rust::block::state_hash::StateHash;
use models::rust::casper::protocol::casper_message::BlockMessage;
use rholang::rust::interpreter::accounting::rev_stack::bond::bond_owner;
use rholang::rust::interpreter::accounting::rev_stack::cell::cell_amount;
use rholang::rust::interpreter::accounting::rev_stack::compute::compute_wallet_owner;
use rholang::rust::interpreter::accounting::rev_stack::genesis::{genesis_supply, legacy_bonds};
use rholang::rust::interpreter::accounting::rev_stack::journal::Source;
use rholang::rust::interpreter::accounting::rev_stack::{
    wallet_channel_id_of, CellStore, RevAmount, TokenKind, WalletOwner,
};
use shared::rust::store::key_value_store::KeyValueStore;

use super::gate::WalletId;
use super::genesis_wallets::cells_at;
use super::settle::Settlement;
use crate::rust::errors::CasperError;
use crate::rust::util::rholang::runtime_manager::RuntimeManager;

pub const CONSERVATION_AUDIT_INTERVAL_DEFAULT: u64 = 64;

const AUDIT_FAILURES_METRIC: &str = "v6.conservation.audit.failures";
const AUDIT_RUNS_METRIC: &str = "v6.conservation.audit.runs";

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the amounts are 256-bit REV
// amounts, and the sums are checked. A sum above 2^256-1 is `None`, and an audit with such a sum
// is not conserved. The replaced lines were `pub held: u128,`, `pub minted: u128,`,
// `pub fn conserved(&self) -> bool { self.held == self.minted }`,
// `mints: BTreeMap<TokenKind, BTreeMap<Vec<u8>, u128>>,` and `Mint(TokenKind, Vec<u8>, u128),`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KindAudit {
    pub kind: TokenKind,
    pub wallets: usize,
    pub held: Option<RevAmount>,
    pub minted: Option<RevAmount>,
}

impl KindAudit {
    pub fn conserved(&self) -> bool {
        matches!((self.held, self.minted), (Some(held), Some(minted)) if held == minted)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WalletIndex {
    kinds: BTreeMap<TokenKind, BTreeSet<WalletId>>,
    mints: BTreeMap<TokenKind, BTreeMap<Vec<u8>, RevAmount>>,
    fresh: Vec<IndexEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IndexEntry {
    Wallet(TokenKind, WalletId),
    Mint(TokenKind, Vec<u8>, RevAmount),
}

impl WalletIndex {
    pub fn insert(&mut self, kind: TokenKind, wallet: WalletId) {
        if self
            .kinds
            .entry(kind.clone())
            .or_default()
            .insert(wallet.clone())
        {
            self.fresh.push(IndexEntry::Wallet(kind, wallet));
        }
    }

    pub fn insert_owner(&mut self, kind: TokenKind, owner: &WalletOwner) {
        self.insert(kind.clone(), wallet_channel_id_of(owner, &kind));
    }

    pub fn wallets(&self, kind: &TokenKind) -> impl Iterator<Item = &WalletId> {
        self.kinds.get(kind).into_iter().flatten()
    }

    pub fn kinds(&self) -> impl Iterator<Item = &TokenKind> { self.kinds.keys() }

    pub fn len(&self, kind: &TokenKind) -> usize { self.kinds.get(kind).map_or(0, BTreeSet::len) }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the total is a checked
    // 256-bit sum. The replaced lines were
    // `pub fn record_mint(&mut self, kind: TokenKind, amount: RevAmount) {`, `.or_default();` and
    // `*total = total.saturating_add(u128::from(amount));`.
    pub fn record_mint(&mut self, kind: TokenKind, amount: RevAmount) -> Result<(), CasperError> {
        let total = self
            .mints
            .entry(kind)
            .or_default()
            .entry(Vec::new())
            .or_insert(RevAmount::ZERO);
        *total = total.checked_add(amount).ok_or_else(|| {
            CasperError::RuntimeError("conservation: the recorded mints overflow".to_string())
        })?;
        Ok(())
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The line was
    // `pub fn set_block_mints(&mut self, kind: TokenKind, block: &[u8], amount: u128) {`.
    pub fn set_block_mints(&mut self, kind: TokenKind, block: &[u8], amount: RevAmount) {
        let previous = self
            .mints
            .entry(kind.clone())
            .or_default()
            .insert(block.to_vec(), amount);
        if previous != Some(amount) {
            self.fresh
                .push(IndexEntry::Mint(kind, block.to_vec(), amount));
        }
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): `None` when the sum exceeds
    // 2^256-1. The replaced lines were `pub fn mints(&self, kind: &TokenKind) -> u128 {`,
    // `self.mints.get(kind).map_or(0, |by_block| {` and
    // `by_block.values().fold(0u128, |t, m| t.saturating_add(*m))`.
    pub fn mints(&self, kind: &TokenKind) -> Option<RevAmount> {
        self.mints
            .get(kind)
            .map_or(Some(RevAmount::ZERO), |by_block| {
                by_block
                    .values()
                    .try_fold(RevAmount::ZERO, |total, minted| total.checked_add(*minted))
            })
    }

    pub fn take_fresh(&mut self) -> Vec<IndexEntry> { std::mem::take(&mut self.fresh) }

    pub fn apply(&mut self, entry: IndexEntry) {
        match entry {
            IndexEntry::Wallet(kind, wallet) => {
                self.kinds.entry(kind).or_default().insert(wallet);
            }
            IndexEntry::Mint(kind, block, amount) => {
                self.mints.entry(kind).or_default().insert(block, amount);
            }
        }
    }

    pub fn from_genesis(genesis: &BlockMessage) -> Self {
        let mut index = WalletIndex::default();
        index.insert_owner(TokenKind::rev(), &compute_wallet_owner());
        for deploy in &genesis.body.deploys {
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4; step 5, a build fix):
            // a body entry is a ProcessedUserDeploy, which gives its term. The line was
            // `let term = &deploy.deploy.data.term;`.
            let term = deploy.term();
            if term.contains("`rho:rev:genesis`") && term.contains("\"mint\"") {
                for address in quoted_addresses(term) {
                    if let Ok(owner) = WalletOwner::from_address(&address) {
                        index.insert_owner(TokenKind::rev(), &owner);
                    }
                }
            }
        }
        index.observe_bonds(genesis);
        index
    }

    pub fn observe_bonds(&mut self, block: &BlockMessage) {
        for bond in &block.body.state.bonds {
            self.insert_owner(TokenKind::rev(), &bond_owner(&bond.validator));
            if let Ok(owner) = WalletOwner::from_deployer_id(&bond.validator) {
                self.insert_owner(TokenKind::rev(), &owner);
            }
        }
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): a block's mints are a checked
    // 256-bit sum, and a sum above 2^256-1 is an error. The replaced lines were
    // `pub fn observe_settlement(&mut self, block: &[u8], settlement: &Settlement) {`,
    // `let mut minted: BTreeMap<TokenKind, u128> = BTreeMap::new();`,
    // `*total = total.saturating_add(u128::from(transfer.amount));` and the end of the function
    // without a result.
    pub fn observe_settlement(
        &mut self,
        block: &[u8],
        settlement: &Settlement,
    ) -> Result<(), CasperError> {
        let mut minted: BTreeMap<TokenKind, RevAmount> = BTreeMap::new();
        for charge in &settlement.charges {
            self.insert(TokenKind::rev(), charge.wallet.clone());
        }
        // Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5): the purses
        // of the owner draws hold REV that the audit counts (S4).
        for draw in &settlement.owner_draws {
            self.insert(TokenKind::rev(), draw.wallet.clone());
        }
        self.insert(TokenKind::rev(), settlement.proposer.clone());
        for transfer in &settlement.transfers {
            match &transfer.from {
                Source::Wallet(from) | Source::Share { process: from, .. } => {
                    self.insert_owner(transfer.kind.clone(), from)
                }
                Source::Mint => {
                    let total = minted
                        .entry(transfer.kind.clone())
                        .or_insert(RevAmount::ZERO);
                    *total = total.checked_add(transfer.amount).ok_or_else(|| {
                        CasperError::RuntimeError(
                            "conservation: the block's mints overflow".to_string(),
                        )
                    })?;
                }
            }
            self.insert_owner(transfer.kind.clone(), &transfer.to);
        }
        for (kind, amount) in minted {
            self.set_block_mints(kind, block, amount);
        }
        Ok(())
    }
}

const WALLET_KEY: &[u8] = b"conservation/wallet/";
const MINT_KEY: &[u8] = b"conservation/mint/";

fn kind_prefixed(prefix: &[u8], kind: &TokenKind, rest: &[u8]) -> Vec<u8> {
    let name = kind.name();
    let mut key = Vec::with_capacity(prefix.len() + 4 + name.len() + rest.len());
    key.extend_from_slice(prefix);
    key.extend_from_slice(&(name.len() as u32).to_be_bytes());
    key.extend_from_slice(name);
    key.extend_from_slice(rest);
    key
}

fn split_kind(rest: &[u8]) -> Option<(TokenKind, Vec<u8>)> {
    let len = u32::from_be_bytes(rest.get(..4)?.try_into().ok()?) as usize;
    let kind = TokenKind::from_name(rest.get(4..4 + len)?.to_vec())?;
    Some((kind, rest.get(4 + len..)?.to_vec()))
}

fn entry_key(entry: &IndexEntry) -> (Vec<u8>, Vec<u8>) {
    match entry {
        IndexEntry::Wallet(kind, wallet) => (kind_prefixed(WALLET_KEY, kind, wallet), Vec::new()),
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): a mint is stored as 32
        // big-endian bytes. The line was `amount.to_be_bytes().to_vec(),` for a u128.
        IndexEntry::Mint(kind, block, amount) => (
            kind_prefixed(MINT_KEY, kind, block),
            amount.to_be_bytes().to_vec(),
        ),
    }
}

fn parse_entry(key: &[u8], value: &[u8]) -> Option<IndexEntry> {
    if let Some(rest) = key.strip_prefix(WALLET_KEY) {
        let (kind, wallet) = split_kind(rest)?;
        return Some(IndexEntry::Wallet(kind, wallet));
    }
    let rest = key.strip_prefix(MINT_KEY)?;
    let (kind, block) = split_kind(rest)?;
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The line was
    // `let amount = u128::from_be_bytes(value.try_into().ok()?);`.
    let amount = RevAmount::from_be_bytes(value.try_into().ok()?);
    Some(IndexEntry::Mint(kind, block, amount))
}

fn load_entries(store: &dyn KeyValueStore) -> Result<Vec<IndexEntry>, CasperError> {
    Ok(store
        .to_map()
        .map_err(|e| CasperError::RuntimeError(format!("conservation: {e}")))?
        .iter()
        .filter_map(|(key, value)| parse_entry(key, value))
        .collect())
}

fn write_entries(store: &dyn KeyValueStore, entries: &[IndexEntry]) -> Result<(), CasperError> {
    if entries.is_empty() {
        return Ok(());
    }
    store
        .put(entries.iter().map(entry_key).collect())
        .map_err(|e| CasperError::RuntimeError(format!("conservation: {e}")))
}

fn quoted_addresses(term: &str) -> Vec<String> {
    let list = term
        .split_once("\"mint\", [")
        .map_or("", |(_, rest)| rest.split(']').next().unwrap_or(""));
    list.split("(\"")
        .skip(1)
        .filter_map(|rest| rest.split('"').next())
        .map(str::to_string)
        .collect()
}

fn wallet_channel_of(id: &WalletId) -> Par {
    Par::default().with_unforgeables(vec![GUnforgeable {
        unf_instance: Some(UnfInstance::GPrivateBody(GPrivate { id: id.clone() })),
    }])
}

fn balance_of(store: &dyn CellStore, wallet: &WalletId) -> Result<RevAmount, CasperError> {
    store
        .get_data(&wallet_channel_of(wallet))
        .iter()
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The line was
        // `.try_fold(0 as RevAmount, |total, datum| {`.
        .try_fold(RevAmount::ZERO, |total, datum| {
            cell_amount(datum)
                .and_then(|amount| total.checked_add(amount))
                .ok_or_else(|| {
                    CasperError::RuntimeError(
                        "conservation: a wallet holds a datum that is not an amount cell".into(),
                    )
                })
        })
}

fn native(e: rholang::rust::interpreter::accounting::rev_stack::RevStackError) -> CasperError {
    CasperError::RuntimeError(format!("conservation: {e}"))
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the supply, the bonds and the
// holdings are 256-bit amounts, and the holdings are a checked sum. The replaced lines were
// `) -> Result<u128, CasperError> {`, `return genesis_supply(store).map(u128::from).map_err(native);`,
// `fn held_outside_stacks(store: &dyn CellStore, kind: &TokenKind) -> Result<u128, CasperError> {`,
// `return legacy_bonds(store).map(u128::from).map_err(native);`, `Ok(0)`,
// `let mut held = held_outside_stacks(store, kind)?;` and
// `held += u128::from(balance_of(store, wallet)?);`.
fn minted(
    store: &dyn CellStore,
    index: &WalletIndex,
    kind: &TokenKind,
) -> Result<Option<RevAmount>, CasperError> {
    if kind.is_rev() {
        return genesis_supply(store).map(Some).map_err(native);
    }
    Ok(index.mints(kind))
}

fn held_outside_stacks(store: &dyn CellStore, kind: &TokenKind) -> Result<RevAmount, CasperError> {
    if kind.is_rev() {
        return legacy_bonds(store).map_err(native);
    }
    Ok(RevAmount::ZERO)
}

pub fn audit_kind(
    store: &dyn CellStore,
    index: &WalletIndex,
    kind: &TokenKind,
) -> Result<KindAudit, CasperError> {
    let mut held = Some(held_outside_stacks(store, kind)?);
    for wallet in index.wallets(kind) {
        let balance = balance_of(store, wallet)?;
        held = held.and_then(|total| total.checked_add(balance));
    }
    Ok(KindAudit {
        kind: kind.clone(),
        wallets: index.len(kind),
        held,
        minted: minted(store, index, kind)?,
    })
}

pub fn audit_all(
    store: &dyn CellStore,
    index: &WalletIndex,
) -> Result<Vec<KindAudit>, CasperError> {
    let mut kinds: BTreeSet<TokenKind> = index.kinds().cloned().collect();
    kinds.insert(TokenKind::rev());
    kinds
        .iter()
        .map(|kind| audit_kind(store, index, kind))
        .collect()
}

pub async fn check_at(
    runtime_manager: &RuntimeManager,
    root: &StateHash,
    index: &WalletIndex,
) -> Result<Vec<KindAudit>, CasperError> {
    let cells = cells_at(runtime_manager, root).await?;
    audit_all(&cells, index)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AuditSchedule {
    pub interval: u64,
}

impl AuditSchedule {
    pub fn due(&self, block_number: i64) -> bool {
        self.interval > 0 && block_number > 0 && (block_number as u64).is_multiple_of(self.interval)
    }
}

pub struct Conservation {
    schedule: AuditSchedule,
    store: Option<Arc<dyn KeyValueStore>>,
    index: parking_lot::Mutex<WalletIndex>,
    last: parking_lot::Mutex<Option<(i64, Vec<KindAudit>)>>,
    failures: AtomicU64,
}

impl Conservation {
    pub fn new(schedule: AuditSchedule, index: WalletIndex) -> Arc<Self> {
        Arc::new(Conservation {
            schedule,
            store: None,
            index: parking_lot::Mutex::new(index),
            last: parking_lot::Mutex::new(None),
            failures: AtomicU64::new(0),
        })
    }

    pub fn open(
        schedule: AuditSchedule,
        genesis: &BlockMessage,
        store: Arc<dyn KeyValueStore>,
    ) -> Result<Arc<Self>, CasperError> {
        let mut index = WalletIndex::from_genesis(genesis);
        let stored = load_entries(store.as_ref())?;
        let fresh = index.take_fresh();
        for entry in stored {
            index.apply(entry);
        }
        write_entries(store.as_ref(), &fresh)?;
        Ok(Arc::new(Conservation {
            schedule,
            store: Some(store),
            index: parking_lot::Mutex::new(index),
            last: parking_lot::Mutex::new(None),
            failures: AtomicU64::new(0),
        }))
    }

    pub fn index(&self) -> WalletIndex { self.index.lock().clone() }

    pub fn last(&self) -> Option<(i64, Vec<KindAudit>)> { self.last.lock().clone() }

    pub fn failures(&self) -> u64 { self.failures.load(Ordering::Relaxed) }

    pub fn observe(&self, block: &BlockMessage, settlement: &Settlement) {
        let mut index = self.index.lock();
        index.observe_bonds(block);
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): a block whose mints
        // overflow is reported, and its mints are not recorded, so the next audit of the kind is
        // not conserved. The line was `index.observe_settlement(&block.block_hash, settlement);`.
        if let Err(error) = index.observe_settlement(&block.block_hash, settlement) {
            self.failures.fetch_add(1, Ordering::Relaxed);
            metrics::counter!(AUDIT_FAILURES_METRIC).increment(1);
            tracing::error!(
                target: "f1r3fly.v6",
                block = %hex::encode(&block.block_hash),
                %error,
                "v6 conservation could not record the block's mints"
            );
        }
        let fresh = index.take_fresh();
        drop(index);
        if let Some(store) = &self.store {
            if let Err(error) = write_entries(store.as_ref(), &fresh) {
                tracing::error!(
                    target: "f1r3fly.v6",
                    %error,
                    "v6 conservation could not persist its wallet index"
                );
            }
        }
    }

    pub async fn after_block(
        &self,
        runtime_manager: &RuntimeManager,
        block: &BlockMessage,
        settlement: &Settlement,
        post_root: &StateHash,
    ) -> Result<(), CasperError> {
        self.observe(block, settlement);
        let block_number = block.body.state.block_number;
        if !self.schedule.due(block_number) {
            return Ok(());
        }
        let index = self.index();
        let audits = check_at(runtime_manager, post_root, &index).await?;
        metrics::counter!(AUDIT_RUNS_METRIC).increment(1);
        for audit in audits.iter().filter(|a| !a.conserved()) {
            self.failures.fetch_add(1, Ordering::Relaxed);
            metrics::counter!(AUDIT_FAILURES_METRIC).increment(1);
            tracing::error!(
                target: "f1r3fly.v6",
                block = %hex::encode(&block.block_hash),
                block_number,
                kind = ?audit.kind,
                // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): `None` is a sum
                // above 2^256-1. The lines were `held = audit.held,` and `minted = audit.minted,`.
                held = ?audit.held,
                minted = ?audit.minted,
                wallets = audit.wallets,
                "v6 conservation audit failed: the kind's holdings differ from its recorded mints"
            );
        }
        *self.last.lock() = Some((block_number, audits));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_schedule_runs_every_interval_and_zero_turns_it_off() {
        let every4 = AuditSchedule { interval: 4 };
        assert!(!every4.due(0));
        assert!(!every4.due(3));
        assert!(every4.due(4));
        assert!(every4.due(8));
        assert!(!AuditSchedule { interval: 0 }.due(4));
    }

    #[test]
    fn genesis_mint_terms_give_their_addresses() {
        let term = r#"new revGenesis(`rho:rev:genesis`), ret in { revGenesis!("mint", [("1111a", 5), ("1111b", 7)], *ret) }"#;
        assert_eq!(quoted_addresses(term), vec![
            "1111a".to_string(),
            "1111b".to_string()
        ]);
    }

    #[test]
    fn a_kind_is_judged_against_its_observed_mints() {
        let kind = TokenKind::from_name(vec![1; 32]).unwrap();
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the amounts are 256-bit.
        // The replaced lines used the u128 amounts 5, 4, 9, 0 and 8.
        let mut index = WalletIndex::default();
        index
            .record_mint(kind.clone(), RevAmount::from_u64(5))
            .expect("a mint");
        index
            .record_mint(kind.clone(), RevAmount::from_u64(4))
            .expect("a mint");
        assert_eq!(index.mints(&kind), Some(RevAmount::from_u64(9)));
        assert_eq!(index.mints(&TokenKind::rev()), Some(RevAmount::ZERO));
        let audit = KindAudit {
            kind,
            wallets: 1,
            held: Some(RevAmount::from_u64(9)),
            minted: index.mints(&TokenKind::from_name(vec![1; 32]).unwrap()),
        };
        assert!(audit.conserved());
        assert!(!KindAudit {
            held: Some(RevAmount::from_u64(8)),
            ..audit.clone()
        }
        .conserved());
        assert!(!KindAudit {
            held: None,
            ..audit
        }
        .conserved());
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, model M5 NoWrap): amounts
    // above i64::MAX are kept exactly, a sum above 2^256-1 never wraps, and an audit with such
    // a sum is not conserved.
    #[test]
    fn mints_above_i64_are_exact_and_an_overflow_is_not_conserved() {
        let kind = TokenKind::from_name(vec![2; 32]).expect("a token kind");
        let above_i64 = RevAmount::from_u128(u128::from(u64::MAX) + 1);
        let mut index = WalletIndex::default();
        index.record_mint(kind.clone(), above_i64).expect("a mint");
        index.record_mint(kind.clone(), above_i64).expect("a mint");
        let doubled = above_i64.checked_add(above_i64).expect("no overflow");
        assert_eq!(index.mints(&kind), Some(doubled));
        let mut full = WalletIndex::default();
        full.record_mint(kind.clone(), RevAmount::MAX)
            .expect("a mint");
        assert!(full.record_mint(kind.clone(), RevAmount::ONE).is_err());
        assert_eq!(full.mints(&kind), Some(RevAmount::MAX));
        full.set_block_mints(kind.clone(), b"block", RevAmount::ONE);
        assert_eq!(full.mints(&kind), None);
        let audit = KindAudit {
            kind,
            wallets: 0,
            held: Some(RevAmount::MAX),
            minted: full.mints(&TokenKind::from_name(vec![2; 32]).expect("a token kind")),
        };
        assert!(!audit.conserved());
        let entry = IndexEntry::Mint(TokenKind::rev(), b"block".to_vec(), above_i64);
        let (key, value) = entry_key(&entry);
        assert_eq!(value.len(), 32);
        assert_eq!(parse_entry(&key, &value), Some(entry));
    }

    #[test]
    fn the_index_keeps_kinds_apart_and_ignores_repeats() {
        let mut index = WalletIndex::default();
        index.insert(TokenKind::rev(), vec![1]);
        index.insert(TokenKind::rev(), vec![1]);
        index.insert(TokenKind::from_name(vec![9]).unwrap(), vec![1]);
        assert_eq!(index.len(&TokenKind::rev()), 1);
        assert_eq!(index.len(&TokenKind::from_name(vec![9]).unwrap()), 1);
        assert_eq!(index.kinds().count(), 2);
    }
}
