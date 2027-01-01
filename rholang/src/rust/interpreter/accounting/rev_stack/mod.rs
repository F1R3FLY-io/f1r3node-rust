pub mod amount;
pub mod bond;
pub mod cell;
pub mod channel;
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
pub mod rules;
pub mod seal;

#[cfg(test)]
mod tests;

pub use amount::RevAmount;
pub use channel::{wallet_channel, wallet_channel_id, wallet_channel_id_of, wallet_channel_of};
pub use kind::TokenKind;
pub use ops::{CellStore, HotStoreCells, RevStacks};
pub use owner::WalletOwner;
pub use rules::{AmountRules, CreditRules};

pub const MAX_AMOUNT: RevAmount = RevAmount::MAX;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RevStackError {
    #[error("invalid wallet owner: {0}")]
    InvalidOwner(String),
    #[error("invalid cell amount {0}: must be in 1..=2^256-1")]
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
