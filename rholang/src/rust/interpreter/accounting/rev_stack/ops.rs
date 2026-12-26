use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

use models::rhoapi::{BindPattern, ListParWithRandom, Par, TaggedContinuation};
use rspace_plus_plus::rspace::hot_store::HotStore;
use rspace_plus_plus::rspace::internal::Datum;

use super::cell::{cell_amount, make_cell};
use super::channel::{wallet_channel_id_of, wallet_channel_of};
use super::kind::TokenKind;
use super::owner::WalletOwner;
use super::rules::CreditRules;
use super::{RevAmount, RevStackError};

pub trait CellStore: Send + Sync {
    fn get_data(&self, channel: &Par) -> Vec<Datum<ListParWithRandom>>;
    fn get_data_checked(
        &self,
        channel: &Par,
    ) -> Result<Vec<Datum<ListParWithRandom>>, RevStackError> {
        Ok(self.get_data(channel))
    }
    fn put_datum(&self, channel: &Par, datum: Datum<ListParWithRandom>);
    fn remove_datum(&self, channel: &Par, index: i32) -> Result<(), RevStackError>;
}

pub struct HotStoreCells(
    pub Arc<Box<dyn HotStore<Par, BindPattern, ListParWithRandom, TaggedContinuation>>>,
);

impl CellStore for HotStoreCells {
    fn get_data(&self, channel: &Par) -> Vec<Datum<ListParWithRandom>> { self.0.get_data(channel) }

    fn get_data_checked(
        &self,
        channel: &Par,
    ) -> Result<Vec<Datum<ListParWithRandom>>, RevStackError> {
        self.0
            .get_data_checked(channel)
            .map_err(|e| RevStackError::Store(format!("the state read failed: {e}")))
    }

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
        if amount.is_zero() {
            return Ok(());
        }
        let rules = CreditRules::at(self.store.as_ref())?;
        self.deposit_under(rules, owner, amount)
    }

    fn deposit_under(
        &self,
        rules: CreditRules,
        owner: &WalletOwner,
        amount: RevAmount,
    ) -> Result<(), RevStackError> {
        let (channel, id) = self.locate(owner);
        let _guard = self.lock(&id);
        self.deposit_locked(rules, &channel, amount)
    }

    fn deposit_locked(
        &self,
        rules: CreditRules,
        channel: &Par,
        amount: RevAmount,
    ) -> Result<(), RevStackError> {
        if rules == CreditRules::Combined {
            let (count, total) = self.read_cells(channel)?;
            let total = total.checked_add(amount).ok_or(RevStackError::Overflow)?;
            return self.rewrite(channel, count, total);
        }
        self.store.put_datum(channel, make_cell(channel, amount)?);
        Ok(())
    }

    pub fn balance(&self, owner: &WalletOwner) -> Result<RevAmount, RevStackError> {
        let (channel, id) = self.locate(owner);
        let _guard = self.lock(&id);
        self.read_cells(&channel).map(|(_, total)| total)
    }

    pub fn combine(&self, owner: &WalletOwner) -> Result<RevAmount, RevStackError> {
        let (channel, id) = self.locate(owner);
        let _guard = self.lock(&id);
        let (count, total) = self.read_cells(&channel)?;
        if count > 1 {
            self.rewrite(&channel, count, total)?;
        }
        Ok(total)
    }

    pub fn settle_net(
        &self,
        owner: &WalletOwner,
        credit: RevAmount,
        debit: RevAmount,
    ) -> Result<RevAmount, RevStackError> {
        let (channel, id) = self.locate(owner);
        let _guard = self.lock(&id);
        let (count, total) = self.read_cells(&channel)?;
        let remaining = match credit.checked_sub(debit) {
            Some(gain) => total.checked_add(gain).ok_or(RevStackError::Overflow)?,
            None => {
                let loss = debit.checked_sub(credit).ok_or(RevStackError::Overflow)?;
                total
                    .checked_sub(loss)
                    .ok_or(RevStackError::InsufficientFunds {
                        balance: total.checked_add(credit).unwrap_or(RevAmount::MAX),
                        requested: debit,
                    })?
            }
        };
        if count > 1 || !credit.is_zero() || remaining != total {
            self.rewrite(&channel, count, remaining)?;
        }
        Ok(remaining)
    }

    pub fn spend(
        &self,
        owner: &WalletOwner,
        amount: RevAmount,
    ) -> Result<RevAmount, RevStackError> {
        self.spend_keeping(owner, amount, RevAmount::ZERO)
    }

    pub fn spend_keeping(
        &self,
        owner: &WalletOwner,
        amount: RevAmount,
        keep: RevAmount,
    ) -> Result<RevAmount, RevStackError> {
        let (channel, id) = self.locate(owner);
        let _guard = self.lock(&id);
        self.spend_locked(&channel, amount, keep)
    }

    fn spend_locked(
        &self,
        channel: &Par,
        amount: RevAmount,
        keep: RevAmount,
    ) -> Result<RevAmount, RevStackError> {
        let (count, total) = self.read_cells(channel)?;
        let remaining = total.checked_sub(amount).filter(|r| *r >= keep).ok_or(
            RevStackError::InsufficientFunds {
                balance: total,
                requested: amount,
            },
        )?;
        if count > 1 || remaining != total {
            self.rewrite(channel, count, remaining)?;
        }
        Ok(remaining)
    }

    pub fn transfer(
        &self,
        from: &WalletOwner,
        to: &WalletOwner,
        amount: RevAmount,
    ) -> Result<RevAmount, RevStackError> {
        self.transfer_keeping(from, to, amount, RevAmount::ZERO)
    }

    pub fn transfer_keeping(
        &self,
        from: &WalletOwner,
        to: &WalletOwner,
        amount: RevAmount,
        keep: RevAmount,
    ) -> Result<RevAmount, RevStackError> {
        if amount.is_zero() {
            return Err(RevStackError::InvalidAmount(amount));
        }
        let rules = CreditRules::at(self.store.as_ref())?;
        let (from_channel, from_id) = self.locate(from);
        let (to_channel, to_id) = self.locate(to);
        let _guards = self.lock_both(&from_id, &to_id);
        if to_channel != from_channel {
            let (_, total) = self.read_cells(&to_channel)?;
            if rules == CreditRules::Combined {
                total.checked_add(amount).ok_or(RevStackError::Overflow)?;
            }
        }
        let remaining = self.spend_locked(&from_channel, amount, keep)?;
        self.deposit_locked(rules, &to_channel, amount)?;
        Ok(remaining)
    }

    fn locate(&self, owner: &WalletOwner) -> (Par, Vec<u8>) {
        (
            wallet_channel_of(owner, &self.kind),
            wallet_channel_id_of(owner, &self.kind),
        )
    }

    fn stripe(id: &[u8]) -> usize { id.first().copied().unwrap_or(0) as usize % LOCK_STRIPES }

    fn lock_stripe(stripe: usize) -> MutexGuard<'static, ()> {
        WALLET_LOCKS[stripe]
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn lock(&self, id: &[u8]) -> MutexGuard<'static, ()> { Self::lock_stripe(Self::stripe(id)) }

    fn lock_both(&self, first: &[u8], second: &[u8]) -> Vec<MutexGuard<'static, ()>> {
        let mut stripes = vec![Self::stripe(first), Self::stripe(second)];
        stripes.sort_unstable();
        stripes.dedup();
        stripes.into_iter().map(Self::lock_stripe).collect()
    }

    fn read_cells(&self, channel: &Par) -> Result<(usize, RevAmount), RevStackError> {
        let data = self.store.get_data_checked(channel)?;
        let mut total = RevAmount::ZERO;
        for datum in &data {
            let amount = cell_amount(datum).ok_or_else(|| {
                RevStackError::CorruptWallet(
                    "a datum on the wallet channel is not an amount cell".into(),
                )
            })?;
            total = total.checked_add(amount).ok_or(RevStackError::Overflow)?;
        }
        Ok((data.len(), total))
    }

    fn rewrite(&self, channel: &Par, count: usize, amount: RevAmount) -> Result<(), RevStackError> {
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
