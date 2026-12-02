pub mod bond;
pub mod cell;
pub mod channel;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 17; step 5): the close hold (S7b).
pub mod close_hold;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order)
pub mod close_order;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order)
pub(crate) mod close_steps;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the native escrow
// accounts of stake delegation.
pub mod delegation;
pub mod funders;
pub mod compute;
pub mod genesis;
pub mod grant;
pub mod hooks;
pub mod journal;
pub mod kind;
pub mod native;
pub mod ops;
pub mod owner;
pub mod process;
pub mod region;
pub mod reserve;
// Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 23; step 5; recording format F6):
// the stored bytes of the native moves (S1a).
pub mod store_meter;
// Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G6): the commented module line
// of `seal`, Greg's seal records, which are not adopted: the natives read the call's
// `CostAuthority`, and `purse_of` lives in owner.rs (the file is not in the tree). Restore:
// git show 3c5d4fe4c:rholang/src/rust/interpreter/accounting/rev_stack/seal.rs > rholang/src/rust/interpreter/accounting/rev_stack/seal.rs and
// sed -n '29,32p' ~/.claude/plans/ca-merge-d4-pre-apply/rholang__src__rust__interpreter__accounting__rev_stack__mod.rs

#[cfg(test)]
mod tests;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order)
#[cfg(test)]
mod close_tests;

pub use channel::{wallet_channel, wallet_channel_id, wallet_channel_id_of, wallet_channel_of};
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 17; step 5).
pub use close_hold::CloseHolds;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order)
pub use close_order::{
    CloseCall, CloseChannelOrder, CloseHandle, CloseOrder, CloseOrderError, CloseTurns,
};
pub use kind::TokenKind;
pub use ops::{CellStore, HotStoreCells, RevStacks};
pub use owner::WalletOwner;

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): REV
// amounts take dev's token range, 0 to 2^256 - 1 (DR-138 item 22). It was:
// pub type RevAmount = u64;
//
// pub const MAX_AMOUNT: RevAmount = i64::MAX as RevAmount;
pub type RevAmount = shared::rust::u256::U256;

pub const MAX_AMOUNT: RevAmount = RevAmount::MAX;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RevStackError {
    #[error("invalid wallet owner: {0}")]
    InvalidOwner(String),
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3).
    // It was:
    // #[error("invalid cell amount {0}: must be in 1..=i64::MAX")]
    #[error("invalid cell amount {0}: must be in 1..=2^256 - 1")]
    InvalidAmount(RevAmount),
    #[error("insufficient funds: balance {balance}, requested {requested}")]
    InsufficientFunds {
        balance: RevAmount,
        requested: RevAmount,
    },
    #[error("wallet balance overflow")]
    Overflow,
    #[error("corrupt wallet: {0}")]
    CorruptWallet(String),
    #[error("no term can mint REV")]
    RevMint,
    #[error("store error: {0}")]
    Store(String),
}
