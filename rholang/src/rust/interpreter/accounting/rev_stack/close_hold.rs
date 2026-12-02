//! Added by the ca-canary merge of 2026-11-25 (DR-139 item 17; step 5): the close hold
//! (S7b). While the close runs, each wallet is held at its whole close budget, so that stored
//! code that the close fires cannot move out REV that the close then draws (model
//! `WalletOutflowAdmission`, invariant `CloseNeverShort`). The hold is a source in the close's
//! runtime configuration, not a stored reservation, so it writes no cell.

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order)
use super::close_order::{turn_free, CloseHandle};
use super::ops::RevStacks;
use super::owner::WalletOwner;
use super::reserve::reservation;
use super::{RevAmount, RevStackError};

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 17; step 5): the close budget of
/// each wallet while the close runs. Casper's `CloseBudgets` implements it, with the
/// pre-state reader for a wallet outside its room map.
pub trait CloseHolds: Send + Sync {
    fn hold(&self, owner: &WalletOwner) -> Result<RevAmount, RevStackError>;

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the
    /// block's close order (play) or close turns (replay), which travel with the close holds
    /// through `close_config`. The handle marks the close (R3-7).
    fn close_order(&self) -> Option<CloseHandle> { None }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 17; step 5): the amount that a
/// move out of `owner` must keep: the larger of the held reservation and the close hold, or
/// the held reservation alone outside the close. Every native that user code can call to move
/// REV out of a wallet keeps it; the escrow natives of `rho:rev:bondAdmin` do not read it.
pub(crate) fn kept(
    stacks: &RevStacks,
    owner: &WalletOwner,
    close_holds: Option<&dyn CloseHolds>,
) -> Result<RevAmount, RevStackError> {
    let held = reservation(stacks.cells(), owner)?.held;
    match close_holds {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the
        // hold reads the close's pre-state, which may take a wallet stripe of the pre-state
        // store, so it takes no turn. It was:
        // Some(holds) => Ok(held.max(holds.hold(owner)?)),
        Some(holds) => Ok(held.max(turn_free(|| holds.hold(owner))?)),
        None => Ok(held),
    }
}
