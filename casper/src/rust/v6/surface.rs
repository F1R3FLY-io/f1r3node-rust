// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3): the seal funding types
// wait for step 5, so `BTreeMap` and `Arc` are unused. The lines were
// `use std::collections::{BTreeMap, HashMap};` and `use std::sync::{Arc, Mutex};`.
use std::collections::HashMap;
// Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G5): the commented import of
// `NonZeroU64`, which served only the phlo cover of Greg's surface funding, which is not adopted.
// Restore:
// sed -n '5,7p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__src__rust__v6__surface.rs
use std::sync::Mutex;

// Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G5): the commented imports of
// Greg's comm-ledger surface (`Bytes`, `comm_ledger::Surface`), which is not adopted. Restore:
// sed -n '10,13p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__src__rust__v6__surface.rs
use rholang::rust::interpreter::accounting::rev_stack::channel::wallet_channel_id;
// Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G6): the commented imports of
// Greg's seal module (`rev_stack::seal`) and of `purse_of`, which served only the purses of a
// surface; neither is adopted. Restore:
// sed -n '15,20p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__src__rust__v6__surface.rs
use rholang::rust::interpreter::accounting::rev_stack::{RevAmount, WalletOwner};

use super::gate::{CommitmentTable, WalletReader};
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 15; step 5, round 2 finding 6).
use crate::rust::errors::CasperError;

// Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G5): the commented definitions
// of Greg's surfaces (`Surfaces`, `surface_purse`, `is_own`, `own_cells`, `foreign` and the proto
// forms) and `phlo_covered`, which are not adopted; the owner-draw rows of settlement take their
// place. Restore:
// sed -n '27,136p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__src__rust__v6__surface.rs

pub struct BlockPurses {
    reader: Box<dyn WalletReader + Send + Sync>,
    held: CommitmentTable,
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 15; step 5, round 2 finding 6):
    // a read error is returned and not cached. It was:
    // balances: Mutex<HashMap<Vec<u8>, Option<RevAmount>>>,
    balances: Mutex<HashMap<Vec<u8>, RevAmount>>,
}

impl BlockPurses {
    pub fn new(reader: Box<dyn WalletReader + Send + Sync>, held: CommitmentTable) -> Self {
        BlockPurses {
            reader,
            held,
            balances: Mutex::new(HashMap::new()),
        }
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 15; step 5, round 2 finding 6): a
    // read error is returned and is not cached, a poisoned lock is a lock error, and a balance
    // below the block's commitments is free 0, as the callers' `unwrap_or(0)` read it. It was:
    // pub fn free(&self, purse: &WalletOwner) -> Option<RevAmount> {
    //     let wallet = wallet_channel_id(purse);
    //     let balance = {
    //         let mut balances = self.balances.lock().ok()?;
    //         *balances
    //             .entry(wallet.clone())
    //             .or_insert_with(|| self.reader.balance(purse).ok())
    //     }?;
    //     balance.checked_sub(self.held.committed(&wallet))
    // }
    pub fn free(&self, purse: &WalletOwner) -> Result<RevAmount, CasperError> {
        let wallet = wallet_channel_id(purse);
        let balance = self.balance(purse)?;
        Ok(balance
            .checked_sub(self.held.committed(&wallet))
            .unwrap_or(RevAmount::ZERO))
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5): the balance at the
    // block's pre-state, through the cache of `free`, which the funded marks of the owner table
    // read (S3, F:297).
    pub fn balance(&self, purse: &WalletOwner) -> Result<RevAmount, CasperError> {
        let wallet = wallet_channel_id(purse);
        let cached = self.balances.lock()?.get(&wallet).copied();
        match cached {
            Some(balance) => Ok(balance),
            None => {
                let balance = self.reader.balance(purse)?;
                self.balances.lock()?.insert(wallet, balance);
                Ok(balance)
            }
        }
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 items 1, 11 and 17; step 5): the block's
    // commitments, which the Decision 49 room and the close budgets read (section 4, S7b).
    pub fn held(&self) -> &CommitmentTable { &self.held }

    // Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G5): the commented
    // `BlockPurses::available`, the phlo that the purse of a surface covers, which goes with Greg's
    // surfaces (not adopted); owner budgets read `free`. Restore:
    // sed -n '197,212p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__src__rust__v6__surface.rs

    // Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G6): the commented
    // `BlockPurses::funds_cell`, the funding test of a seal record, which is not adopted. Restore:
    // sed -n '214,222p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__src__rust__v6__surface.rs
}

// Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G5): the commented
// `EnvelopeFunding` and `CloseFunding`, Greg's run and close funding of seal records, which are not
// adopted; the owner and close budgets of the branch meter take their place. Restore:
// sed -n '225,291p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__src__rust__v6__surface.rs
#[cfg(test)]
mod tests {
    use super::*;

    // Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G5): the commented tests
    // of Greg's surfaces, which retire with them. Restore:
    // sed -n '296,326p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__src__rust__v6__surface.rs

    // Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G5): the commented tests
    // of Greg's seal funding hooks and of `phlo_covered`, which retire with them. Restore:
    // sed -n '328,441p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__src__rust__v6__surface.rs

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 15; step 5, round 2 finding 6): a
    // balance read error reaches the caller, is not cached as 0, and a later read succeeds.
    struct FailingOnce {
        failed: std::sync::atomic::AtomicBool,
        balance: RevAmount,
    }

    impl WalletReader for FailingOnce {
        fn balance(&self, _owner: &WalletOwner) -> Result<RevAmount, CasperError> {
            match self.failed.swap(true, std::sync::atomic::Ordering::AcqRel) {
                false => Err(CasperError::RuntimeError(
                    "the store is unavailable".to_string(),
                )),
                true => Ok(self.balance),
            }
        }
    }

    #[test]
    fn a_balance_read_error_is_returned_and_not_cached() {
        let alice = WalletOwner::Unforgeable(vec![1; 32]);
        let held = CommitmentTable::from_committed(std::collections::BTreeMap::from([(
            wallet_channel_id(&alice),
            RevAmount::from_u64(4),
        )]));
        let purses = BlockPurses::new(
            Box::new(FailingOnce {
                failed: std::sync::atomic::AtomicBool::new(false),
                balance: RevAmount::from_u64(10),
            }),
            held,
        );
        assert!(purses.free(&alice).is_err());
        assert_eq!(
            purses.free(&alice).expect("the second read succeeds"),
            RevAmount::from_u64(6)
        );
        let poor = BlockPurses::new(
            Box::new(FailingOnce {
                failed: std::sync::atomic::AtomicBool::new(true),
                balance: RevAmount::from_u64(3),
            }),
            CommitmentTable::from_committed(std::collections::BTreeMap::from([(
                wallet_channel_id(&alice),
                RevAmount::from_u64(4),
            )])),
        );
        assert_eq!(
            poor.free(&alice)
                .expect("a balance below its commitments reads"),
            RevAmount::ZERO
        );
    }
}
