use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

use models::rhoapi::{BindPattern, ListParWithRandom, Par, TaggedContinuation};
use rspace_plus_plus::rspace::hot_store::HotStore;
use rspace_plus_plus::rspace::internal::Datum;

use super::cell::{cell_amount, make_cell};
use super::channel::{wallet_channel_id_of, wallet_channel_of};
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order)
use super::close_order::stripe_turn;
use super::kind::TokenKind;
use super::owner::WalletOwner;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It
// was:
// use super::{RevAmount, RevStackError, MAX_AMOUNT};
use super::{RevAmount, RevStackError};

pub trait CellStore: Send + Sync {
    fn get_data(&self, channel: &Par) -> Vec<Datum<ListParWithRandom>>;
    fn put_datum(&self, channel: &Par, datum: Datum<ListParWithRandom>);
    fn remove_datum(&self, channel: &Par, index: i32) -> Result<(), RevStackError>;
}

pub struct HotStoreCells(
    pub Arc<Box<dyn HotStore<Par, BindPattern, ListParWithRandom, TaggedContinuation>>>,
);

impl CellStore for HotStoreCells {
    fn get_data(&self, channel: &Par) -> Vec<Datum<ListParWithRandom>> { self.0.get_data(channel) }

    fn put_datum(&self, channel: &Par, datum: Datum<ListParWithRandom>) {
        self.0.put_datum(channel, datum)
    }

    fn remove_datum(&self, channel: &Par, index: i32) -> Result<(), RevStackError> {
        self.0
            .remove_datum(channel, index)
            .map_err(|e| RevStackError::Store(e.to_string()))
    }
}

const LOCK_STRIPES: usize = 256;

static WALLET_LOCKS: LazyLock<Vec<Mutex<()>>> =
    LazyLock::new(|| (0..LOCK_STRIPES).map(|_| Mutex::new(())).collect());

pub struct RevStacks {
    store: Arc<dyn CellStore>,
    kind: TokenKind,
}

impl RevStacks {
    pub fn new(store: Arc<dyn CellStore>) -> Self {
        RevStacks {
            store,
            kind: TokenKind::rev(),
        }
    }

    pub fn of_kind(&self, kind: &TokenKind) -> Self {
        RevStacks {
            store: self.store.clone(),
            kind: kind.clone(),
        }
    }

    pub fn kind(&self) -> &TokenKind { &self.kind }

    pub fn over_hot_store(
        store: Arc<Box<dyn HotStore<Par, BindPattern, ListParWithRandom, TaggedContinuation>>>,
    ) -> Self {
        Self::new(Arc::new(HotStoreCells(store)))
    }

    pub fn cells(&self) -> &dyn CellStore { self.store.as_ref() }

    pub fn deposit(&self, owner: &WalletOwner, amount: RevAmount) -> Result<(), RevStackError> {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3).
        // It was:
        // if amount == 0 {
        if amount.is_zero() {
            return Ok(());
        }
        let (channel, id) = self.locate(owner);
        let cell = make_cell(&channel, amount)?;
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the
        // stripe takes the step's close turn (C3). It was:
        // let _guard = self.lock(&id);
        let _guard = self.lock(&id)?;
        self.store.put_datum(&channel, cell);
        Ok(())
    }

    pub fn balance(&self, owner: &WalletOwner) -> Result<RevAmount, RevStackError> {
        let (channel, id) = self.locate(owner);
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the
        // stripe takes the step's close turn (C3). It was:
        // let _guard = self.lock(&id);
        let _guard = self.lock(&id)?;
        self.read_cells(&channel).map(|(_, total)| total)
    }

    pub fn combine(&self, owner: &WalletOwner) -> Result<RevAmount, RevStackError> {
        let (channel, id) = self.locate(owner);
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the
        // stripe takes the step's close turn (C3). It was:
        // let _guard = self.lock(&id);
        let _guard = self.lock(&id)?;
        let (count, total) = self.read_cells(&channel)?;
        if count > 1 {
            self.rewrite(&channel, count, total)?;
        }
        Ok(total)
    }

    pub fn spend(
        &self,
        owner: &WalletOwner,
        amount: RevAmount,
    ) -> Result<RevAmount, RevStackError> {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3).
        // It was:
        // self.spend_keeping(owner, amount, 0)
        self.spend_keeping(owner, amount, RevAmount::ZERO)
    }

    pub fn spend_keeping(
        &self,
        owner: &WalletOwner,
        amount: RevAmount,
        keep: RevAmount,
    ) -> Result<RevAmount, RevStackError> {
        let (channel, id) = self.locate(owner);
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the
        // stripe takes the step's close turn (C3). It was:
        // let _guard = self.lock(&id);
        let _guard = self.lock(&id)?;
        let (count, total) = self.read_cells(&channel)?;
        let remaining = total.checked_sub(amount).filter(|r| *r >= keep).ok_or(
            RevStackError::InsufficientFunds {
                balance: total,
                requested: amount,
            },
        )?;
        if count > 1 || remaining != total {
            self.rewrite(&channel, count, remaining)?;
        }
        Ok(remaining)
    }

    pub fn transfer(
        &self,
        from: &WalletOwner,
        to: &WalletOwner,
        amount: RevAmount,
    ) -> Result<RevAmount, RevStackError> {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3).
        // It was:
        // self.transfer_keeping(from, to, amount, 0)
        self.transfer_keeping(from, to, amount, RevAmount::ZERO)
    }

    pub fn transfer_keeping(
        &self,
        from: &WalletOwner,
        to: &WalletOwner,
        amount: RevAmount,
        keep: RevAmount,
    ) -> Result<RevAmount, RevStackError> {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3).
        // It was:
        // if amount == 0 || amount > MAX_AMOUNT {
        if amount.is_zero() {
            return Err(RevStackError::InvalidAmount(amount));
        }
        let remaining = self.spend_keeping(from, amount, keep)?;
        self.deposit(to, amount)?;
        Ok(remaining)
    }

    fn locate(&self, owner: &WalletOwner) -> (Par, Vec<u8>) {
        (
            wallet_channel_of(owner, &self.kind),
            wallet_channel_id_of(owner, &self.kind),
        )
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): inside
    // the stripe, a step of the close takes its turn, and a stripe taken with a close handle and
    // no step is the invariant violation of R3-7 (b). It was:
    // fn lock(&self, id: &[u8]) -> MutexGuard<'_, ()> {
    //     let stripe = id.first().copied().unwrap_or(0) as usize % LOCK_STRIPES;
    //     WALLET_LOCKS[stripe]
    //         .lock()
    //         .unwrap_or_else(|poisoned| poisoned.into_inner())
    // }
    fn lock(&self, id: &[u8]) -> Result<MutexGuard<'_, ()>, RevStackError> {
        let guard = self.stripe(id);
        stripe_turn(id)?;
        Ok(guard)
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the
    /// wallet stripe of `id`, with no turn.
    fn stripe(&self, id: &[u8]) -> MutexGuard<'_, ()> {
        let stripe = id.first().copied().unwrap_or(0) as usize % LOCK_STRIPES;
        WALLET_LOCKS[stripe]
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the
    /// remainder that `spend_keeping` would leave, with no write and no turn. A charged spend of
    /// the close checks it inside its step before its charge (T8).
    pub(crate) fn spend_probe(
        &self,
        owner: &WalletOwner,
        amount: RevAmount,
        keep: RevAmount,
    ) -> Result<RevAmount, RevStackError> {
        let (channel, id) = self.locate(owner);
        let _guard = self.stripe(&id);
        let (_, total) = self.read_cells(&channel)?;
        total
            .checked_sub(amount)
            .filter(|r| *r >= keep)
            .ok_or(RevStackError::InsufficientFunds {
                balance: total,
                requested: amount,
            })
    }

    fn read_cells(&self, channel: &Par) -> Result<(usize, RevAmount), RevStackError> {
        let data = self.store.get_data(channel);
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3).
        // It was:
        // let mut total: RevAmount = 0;
        let mut total = RevAmount::ZERO;
        for datum in &data {
            let amount = cell_amount(datum).ok_or_else(|| {
                RevStackError::CorruptWallet(
                    "a datum on the wallet channel is not an amount cell".into(),
                )
            })?;
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3).
            // It was:
            // total = total
            //     .checked_add(amount)
            //     .filter(|t| *t <= MAX_AMOUNT)
            //     .ok_or(RevStackError::Overflow)?;
            total = total.checked_add(amount).ok_or(RevStackError::Overflow)?;
        }
        Ok((data.len(), total))
    }

    fn rewrite(&self, channel: &Par, count: usize, amount: RevAmount) -> Result<(), RevStackError> {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3).
        // It was:
        // let cell = if amount > 0 {
        let cell = if !amount.is_zero() {
            Some(make_cell(channel, amount)?)
        } else {
            None
        };
        for index in (0..count).rev() {
            self.store.remove_datum(channel, index as i32)?;
        }
        if let Some(cell) = cell {
            self.store.put_datum(channel, cell);
        }
        Ok(())
    }
}
