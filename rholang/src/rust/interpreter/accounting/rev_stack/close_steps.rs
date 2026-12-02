//! Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the step
//! driver of the close (R3-1, C2). Each step is one critical section on one channel, whose
//! channel is known before its wait. In play the step holds its channel's gate, and in replay it
//! waits for its recorded turn. The step takes its turn inside its stripe; a step whose operation
//! takes no stripe takes it under its gate or its turn. The call's first accepted write of any
//! kind applies the call's charge inside its step, before it writes, and only when it accepts
//! (T8, case-2 record C2-6).
// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): C2-6.
// The doc comment's last sentence was: "A charged spend applies its charge inside the step, before
// it writes, and only when it accepts (T8)."

use std::sync::{Arc, Mutex, PoisonError};

// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): the
// probe of a charged write runs on an overlay of the live cells (C2-6). It was:
// use models::rhoapi::Par;
use models::rhoapi::{ListParWithRandom, Par};
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order).
use rspace_plus_plus::rspace::internal::Datum;

// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): the
// probe of a charged write takes no turn (C2-6). It was:
// use super::close_order::{
//     channel_id, current_call, turn_free_async, ChannelId, CloseCall, CloseHandle, CloseOrderError,
// };
use super::close_order::{
    channel_id, current_call, turn_free, turn_free_async, ChannelId, CloseCall, CloseHandle,
    CloseOrderError,
};
use super::funders::{self, ledger_channel_id, Shares};
use super::hooks::{self, quorum_authorizes, rev_hook_channel_id, RevHook};
use super::journal::{journal_open, journaled_transfers, record, JournalEntry};
use super::kind::TokenKind;
use super::ops::{CellStore, RevStacks};
use super::owner::WalletOwner;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): the
// probe of a charged write runs on a `CellOverlay` (C2-6). It was:
// use super::store_meter::{refused_reply, MoveCharge, NativeStoreMeter, StoreCharge, WrittenDatum};
use super::store_meter::{
    refused_reply, CellOverlay, CellView, MoveCharge, NativeStoreMeter, StoreCharge, WrittenDatum,
};
use super::{wallet_channel_id_of, RevAmount, RevStackError};
use crate::rust::interpreter::errors::InterpreterError;
use crate::rust::interpreter::rho_type::{RhoBoolean, RhoString, RhoTuple2};

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): why a
/// driver stops. A refusal is the native's reply, a refused charge is R8's reply, and an abort
/// fails the call.
pub(crate) enum Stop {
    Refused(String),
    ChargeRefused,
    Abort(InterpreterError),
}

impl From<String> for Stop {
    fn from(message: String) -> Self { Stop::Refused(message) }
}

impl From<&str> for Stop {
    fn from(message: &str) -> Self { Stop::Refused(message.to_string()) }
}

impl From<CloseOrderError> for Stop {
    fn from(error: CloseOrderError) -> Self { Stop::Abort(error.into()) }
}

impl Stop {
    fn into_error(
        self,
        refused: &(dyn Fn(String) -> InterpreterError + Send + Sync),
    ) -> InterpreterError {
        match self {
            Stop::Refused(message) => refused(message),
            Stop::ChargeRefused => {
                refused("the owner cannot pay the stored bytes of this move".to_string())
            }
            Stop::Abort(error) => error,
        }
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): a step's
/// operation result, or the stop of the driver.
pub(crate) type Step<T> = Result<Result<T, RevStackError>, Stop>;

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the reply
/// of a driven native, as `handle` builds it.
pub(crate) fn answer(result: Result<Par, Stop>) -> Result<Option<Par>, InterpreterError> {
    match result {
        Ok(value) => Ok(Some(RhoTuple2::create_par((
            RhoBoolean::create_par(true),
            value,
        )))),
        Err(Stop::Refused(message)) => Ok(Some(RhoTuple2::create_par((
            RhoBoolean::create_par(false),
            RhoString::create_par(message),
        )))),
        Err(Stop::ChargeRefused) => Ok(Some(refused_reply())),
        Err(Stop::Abort(error)) => Err(error),
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the steps
/// of one call of the close, over the live cells.
pub(crate) struct CloseSteps<'a> {
    stacks: RevStacks,
    call: Arc<CloseCall>,
    meter: Option<&'a dyn NativeStoreMeter>,
    charge: Mutex<Option<Vec<WrittenDatum>>>,
}

impl<'a> CloseSteps<'a> {
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order):
    /// the steps of the task's close call. `charge` is the decision of `move_charge`, which the
    /// call's first accepted write applies (C2-6). A move that its dry run refuses takes no step
    /// (C2-1), so its driver never starts.
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order):
    // C2-1 and C2-6. The doc comment's last sentence was: "`charge` is the decision of
    // `move_charge`, which the call's first spend applies."
    pub(crate) fn new(
        stacks: RevStacks,
        meter: Option<&'a dyn NativeStoreMeter>,
        charge: MoveCharge,
    ) -> Result<Self, Stop> {
        let call = current_call().ok_or_else(|| {
            Stop::Abort(InterpreterError::BugFoundError(
                "a close step driver runs outside a close call".to_string(),
            ))
        })?;
        let charge = match charge {
            MoveCharge::Free => None,
            MoveCharge::Due(written) => Some(written),
            // Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close
            // order): the caller returns the reply of a refused dry run before the driver (C2-1).
            MoveCharge::Refused(_) => {
                return Err(Stop::Abort(InterpreterError::BugFoundError(
                    "a move that its dry run refuses reaches its step driver".to_string(),
                )))
            }
        };
        Ok(CloseSteps {
            stacks,
            call,
            meter,
            charge: Mutex::new(charge),
        })
    }

    pub(crate) fn stacks(&self) -> &RevStacks { &self.stacks }

    pub(crate) fn cells(&self) -> &dyn CellStore { self.stacks.cells() }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the
    /// steps of the same call on the wallets of `kind`, with no charge.
    pub(crate) fn of_kind(&self, kind: &TokenKind) -> CloseSteps<'a> {
        CloseSteps {
            stacks: self.stacks.of_kind(kind),
            call: Arc::clone(&self.call),
            meter: self.meter,
            charge: Mutex::new(None),
        }
    }

    fn wallet(&self, owner: &WalletOwner) -> Result<ChannelId, Stop> {
        Ok(channel_id(&wallet_channel_id_of(
            owner,
            self.stacks.kind(),
        ))?)
    }

    async fn take<T>(&self, channel: ChannelId, operation: impl FnOnce() -> T) -> Result<T, Stop> {
        let id = self.call.open(channel);
        match self.call.handle() {
            CloseHandle::Play(order) => {
                let _gate = order.gate(&channel).lock().await;
                let value = operation();
                self.call.settle()?;
                Ok(value)
            }
            CloseHandle::Replay(turns) => {
                turns.wait(&channel, &id).await?;
                let value = operation();
                self.call.settle()?;
                Ok(value)
            }
        }
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): a
    /// wallet step, `RevStacks::balance`.
    pub(crate) async fn balance(&self, owner: &WalletOwner) -> Step<RevAmount> {
        let channel = self.wallet(owner)?;
        self.take(channel, || self.stacks.balance(owner)).await
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): a
    /// wallet step, `RevStacks::deposit`. A deposit that is the call's first accepted write
    /// applies the call's charge (C2-6).
    pub(crate) async fn deposit(&self, owner: &WalletOwner, amount: RevAmount) -> Step<()> {
        let channel = self.wallet(owner)?;
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close
        // order): the deposit takes a pending charge (C2-6). It was:
        // self.take(channel, || self.stacks.deposit(owner, amount))
        //     .await
        self.write(channel, |stacks| stacks.deposit(owner, amount))
            .await
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): a
    /// wallet step, `RevStacks::spend_keeping` with its remainder rewrite. A spend that is the
    /// call's first accepted write applies the call's charge (T8, C2-6).
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order):
    // C2-6. The doc comment's last sentence was: "The call's first spend carries the call's charge
    // (T8)."
    pub(crate) async fn spend_keeping(
        &self,
        owner: &WalletOwner,
        amount: RevAmount,
        keep: RevAmount,
    ) -> Step<RevAmount> {
        let channel = self.wallet(owner)?;
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close
        // order): the charge is the call's pending charge, which every write takes (C2-6), and
        // `charged` replaces `charged_spend`. It was:
        // let charge = self
        //     .charge
        //     .lock()
        //     .unwrap_or_else(PoisonError::into_inner)
        //     .take();
        // match charge {
        //     None => {
        //         self.take(channel, || self.stacks.spend_keeping(owner, amount, keep))
        //             .await
        //     }
        //     Some(written) => {
        //         self.charged_spend(channel, owner, amount, keep, written)
        //             .await
        //     }
        // }
        match self.pending() {
            None => {
                self.take(channel, || self.stacks.spend_keeping(owner, amount, keep))
                    .await
            }
            Some(written) => {
                self.charged(
                    channel,
                    written,
                    || self.stacks.spend_probe(owner, amount, keep).is_ok(),
                    || self.stacks.spend_keeping(owner, amount, keep),
                )
                .await
            }
        }
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order):
    // the charged spend is the spend case of `charged`, which every charged write uses (C2-6). It
    // was:
    // async fn charged_spend(
    //     &self,
    //     channel: ChannelId,
    //     owner: &WalletOwner,
    //     amount: RevAmount,
    //     keep: RevAmount,
    //     written: Vec<WrittenDatum>,
    // ) -> Step<RevAmount> {
    //     let meter = self.meter.ok_or_else(|| {
    //         Stop::Abort(InterpreterError::BugFoundError(
    //             "a charged close spend has no meter".to_string(),
    //         ))
    //     })?;
    //     let id = self.call.open(channel);
    //     let _gate = match self.call.handle() {
    //         CloseHandle::Play(order) => Some(order.gate(&channel).lock().await),
    //         CloseHandle::Replay(turns) => {
    //             turns.wait(&channel, &id).await?;
    //             None
    //         }
    //     };
    //     let outcome = match self.stacks.spend_probe(owner, amount, keep) {
    //         Err(_) => Ok(self.stacks.spend_keeping(owner, amount, keep)),
    //         Ok(_) => match turn_free_async(meter.charge(&written)).await {
    //             Ok(StoreCharge::Paid) => Ok(self.stacks.spend_keeping(owner, amount, keep)),
    //             Ok(StoreCharge::Refused) => Err(Stop::ChargeRefused),
    //             Err(error) => Err(Stop::Abort(error)),
    //         },
    //     };
    //     self.call.settle()?;
    //     outcome
    // }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order):
    /// takes the call's pending charge, which the call's first accepted write applies (C2-6).
    fn pending(&self) -> Option<Vec<WrittenDatum>> {
        self.charge
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order):
    /// puts back the pending charge of a write that refuses, so a later accepted write applies it
    /// (C2-6).
    fn restore(&self, written: Vec<WrittenDatum>) {
        *self.charge.lock().unwrap_or_else(PoisonError::into_inner) = Some(written);
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): a
    /// write step of any kind on `channel`. With a pending charge, the write is charged (C2-6): its
    /// probe runs the same operation on an overlay of the live cells, with no turn.
    async fn write<T>(
        &self,
        channel: ChannelId,
        operation: impl Fn(&RevStacks) -> Result<T, RevStackError>,
    ) -> Step<T> {
        match self.pending() {
            None => self.take(channel, || operation(&self.stacks)).await,
            Some(written) => {
                self.charged(
                    channel,
                    written,
                    || self.accepts(&operation),
                    || operation(&self.stacks),
                )
                .await
            }
        }
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): whether
    /// `operation` accepts on an overlay of the live cells. The probe writes nothing and takes no
    /// turn. Inside the step, no other step of the close changes the step's channel, so the write
    /// accepts exactly when its probe does.
    fn accepts<T>(&self, operation: &impl Fn(&RevStacks) -> Result<T, RevStackError>) -> bool {
        let live: Arc<dyn CellView> = Arc::new(StepView(self.stacks.of_kind(self.stacks.kind())));
        let overlay: Arc<dyn CellStore> = Arc::new(CellOverlay::new(live));
        let stacks = RevStacks::new(overlay).of_kind(self.stacks.kind());
        turn_free(|| operation(&stacks).is_ok())
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): a
    /// charged write step, the spend case of which was `charged_spend`. Inside the step, the
    /// write pays `written` before it writes and only when `accepts` holds (T8, C2-6). A write
    /// that refuses pays nothing and puts the charge back. An owner who cannot pay (R8) stops the
    /// call, and nothing is written.
    async fn charged<T>(
        &self,
        channel: ChannelId,
        written: Vec<WrittenDatum>,
        accepts: impl FnOnce() -> bool,
        operation: impl FnOnce() -> Result<T, RevStackError>,
    ) -> Step<T> {
        let meter = self.meter.ok_or_else(|| {
            Stop::Abort(InterpreterError::BugFoundError(
                "a charged close write has no meter".to_string(),
            ))
        })?;
        let id = self.call.open(channel);
        let _gate = match self.call.handle() {
            CloseHandle::Play(order) => Some(order.gate(&channel).lock().await),
            CloseHandle::Replay(turns) => {
                turns.wait(&channel, &id).await?;
                None
            }
        };
        let outcome = match accepts() {
            false => {
                self.restore(written);
                Ok(operation())
            }
            true => match turn_free_async(meter.store_charge(&written)).await {
                Ok(StoreCharge::Paid) => Ok(operation()),
                Ok(StoreCharge::Refused) => Err(Stop::ChargeRefused),
                Err(error) => Err(Stop::Abort(error)),
            },
        };
        self.call.settle()?;
        outcome
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order):
    /// the end-of-call check of C2-6, the runtime form of MeteredWriteIsPaid (model 6.5). A metered
    /// call that its dry run accepts writes when it succeeds, so a call that succeeds with its
    /// charge still pending wrote what nobody paid for.
    pub(crate) fn paid(&self) -> Result<(), InterpreterError> {
        match self
            .charge
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
        {
            None => Ok(()),
            Some(_) => Err(InterpreterError::BugFoundError(
                "a close call accepted a write with its charge pending".to_string(),
            )),
        }
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order):
    /// `RevStacks::transfer_keeping` as two wallet steps, a spend and a deposit.
    pub(crate) async fn transfer_keeping(
        &self,
        from: &WalletOwner,
        to: &WalletOwner,
        amount: RevAmount,
        keep: RevAmount,
    ) -> Step<RevAmount> {
        if amount.is_zero() {
            return Ok(Err(RevStackError::InvalidAmount(amount)));
        }
        let remaining = match self.spend_keeping(from, amount, keep).await? {
            Ok(remaining) => remaining,
            Err(refusal) => return Ok(Err(refusal)),
        };
        Ok(self.deposit(to, amount).await?.map(|()| remaining))
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): a
    /// funders step, `funders::share`.
    pub(crate) async fn share(
        &self,
        process: &WalletOwner,
        funder: &WalletOwner,
    ) -> Step<RevAmount> {
        let channel = channel_id(&ledger_channel_id(process))?;
        self.take(channel, || funders::share(self.cells(), process, funder))
            .await
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): a
    /// funders step, `funders::credit`. A credit that is the call's first accepted write applies
    /// the call's charge (C2-6).
    pub(crate) async fn credit(
        &self,
        process: &WalletOwner,
        funder: &WalletOwner,
        amount: RevAmount,
    ) -> Step<()> {
        let channel = channel_id(&ledger_channel_id(process))?;
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close
        // order): the credit takes a pending charge (C2-6). It was:
        // self.take(channel, || {
        //     funders::credit(self.cells(), process, funder, amount)
        // })
        // .await
        self.write(channel, |stacks| {
            funders::credit(stacks.cells(), process, funder, amount)
        })
        .await
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): a
    /// funders step, `funders::draw`. A draw that is the call's first accepted write applies the
    /// call's charge (C2-6).
    pub(crate) async fn draw(&self, process: &WalletOwner, amount: RevAmount) -> Step<Shares> {
        let channel = channel_id(&ledger_channel_id(process))?;
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close
        // order): the draw takes a pending charge (C2-6). It was:
        // self.take(channel, || funders::draw(self.cells(), process, amount))
        //     .await
        self.write(channel, |stacks| {
            funders::draw(stacks.cells(), process, amount)
        })
        .await
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): a
    /// funders step, `funders::refuse`. A refuse that is the call's first accepted write applies
    /// the call's charge (C2-6).
    pub(crate) async fn refuse(
        &self,
        process: &WalletOwner,
        funder: &WalletOwner,
        amount: RevAmount,
    ) -> Step<()> {
        let channel = channel_id(&ledger_channel_id(process))?;
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close
        // order): the refuse takes a pending charge (C2-6). It was:
        // self.take(channel, || {
        //     funders::refuse(self.cells(), process, funder, amount)
        // })
        // .await
        self.write(channel, |stacks| {
            funders::refuse(stacks.cells(), process, funder, amount)
        })
        .await
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order):
    /// `hooks::seal_authorizes`. The quorum reads the authority channel and takes no turn; the
    /// read of the installed hook, which runs only when the quorum refuses, is one hook step.
    pub(crate) async fn seal_authorizes(&self, seal: &WalletOwner) -> Step<bool> {
        match quorum_authorizes(self.cells(), seal) {
            Ok(false) => {}
            other => return Ok(other),
        }
        let channel = channel_id(&rev_hook_channel_id())?;
        self.take(channel, || {
            hooks::installed_hook_authorizes(self.cells(), seal)
        })
        .await
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order):
    /// `hooks::replace_rev_hook`. The quorum check takes no turn; the write is one hook step,
    /// which applies the call's charge (C2-5, C2-6).
    pub(crate) async fn replace_rev_hook(&self, seal: &WalletOwner, hook: RevHook) -> Step<()> {
        if let Err(refusal) = hooks::check_replace_quorum(self.cells(), seal) {
            return Ok(Err(refusal));
        }
        let channel = channel_id(&rev_hook_channel_id())?;
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close
        // order): the hook write takes a pending charge (C2-5, C2-6). It was:
        // self.take(channel, || hooks::write_rev_hook(self.cells(), hook))
        //     .await
        self.write(channel, |stacks| {
            hooks::write_rev_hook(stacks.cells(), hook.clone())
        })
        .await
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): the
/// live cells of a step as the base of the overlay on which a charged write's probe runs (C2-6).
struct StepView(RevStacks);

impl CellView for StepView {
    fn data(&self, channel: &Par) -> Vec<Datum<ListParWithRandom>> {
        self.0.cells().get_data(channel)
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the reason
/// of a refusal reply `(false, reason)`.
fn refusal_reason(reply: &Par) -> String {
    RhoTuple2::unapply(reply)
        .and_then(|(_, reason)| RhoString::unapply(&reason))
        .unwrap_or_else(|| "the dry run on the close's pre-state refuses".to_string())
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the rest of
/// `pay_stacks_from` in the close (red:3084-3106), from the balance read on. The balance read is
/// one step, and each payee's transfer is a spend and a deposit (C3).
pub(crate) async fn pay_stacks_in_close(
    wallets: &RevStacks,
    writer: &WalletOwner,
    held: RevAmount,
    total: RevAmount,
    payees: Vec<(WalletOwner, RevAmount)>,
    refused: &(dyn Fn(String) -> InterpreterError + Send + Sync),
) -> Result<(), InterpreterError> {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 18, 19 and 26; step 5, close
    // order): the payment runs through `pay_stacks_in_close_charged`, with no charge until S6
    // part 2 passes the payment's charge (case-2 record C2-7; lanes/S6/requests.md, "From lane
    // CO"). It was:
    // let kind = wallets.kind().clone();
    // let steps = CloseSteps::new(wallets.of_kind(&kind), None, MoveCharge::Free)
    //     .map_err(|stop| stop.into_error(refused))?;
    // let balance = steps
    //     .balance(writer)
    //     .await
    //     .map_err(|stop| stop.into_error(refused))?
    //     .map_err(|e| refused(e.to_string()))?;
    // if journal_open(wallets.cells()) {
    //     return journaled_transfers(wallets.cells(), balance, held, &kind, writer, &payees)
    //         .map_err(|e| refused(e.to_string()));
    // }
    // let needed = total
    //     .checked_add(held)
    //     .ok_or_else(|| refused(RevStackError::Overflow.to_string()))?;
    // if balance < needed {
    //     return Err(refused(format!(
    //         "the writer's wallet holds {balance}, of which {held} is committed, and the stack needs {total}"
    //     )));
    // }
    // for (payee, units) in payees {
    //     steps
    //         .transfer_keeping(writer, &payee, units, held)
    //         .await
    //         .map_err(|stop| stop.into_error(refused))?
    //         .map_err(|e| refused(e.to_string()))?;
    // }
    // Ok(())
    pay_stacks_in_close_charged(
        wallets,
        writer,
        held,
        total,
        payees,
        refused,
        None,
        MoveCharge::Free,
    )
    .await
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 18, 19 and 26; step 5, close order):
/// the seam of C2-7 with S6 part 2. `pay_stacks_in_close` with the charge of the payment's stored
/// bytes, which the caller decides with `move_charge` on the close's pre-state (F8 in the close,
/// Rule A). The payment's first accepted write applies `charge` (C2-6). A dry run that refuses, or
/// an owner who cannot pay (R8), fails the close (C2-7), and a payment that succeeds with its
/// charge still pending is an invariant violation.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn pay_stacks_in_close_charged(
    wallets: &RevStacks,
    writer: &WalletOwner,
    held: RevAmount,
    total: RevAmount,
    payees: Vec<(WalletOwner, RevAmount)>,
    refused: &(dyn Fn(String) -> InterpreterError + Send + Sync),
    meter: Option<&dyn NativeStoreMeter>,
    charge: MoveCharge,
) -> Result<(), InterpreterError> {
    let charge = match charge {
        MoveCharge::Refused(reply) => return Err(refused(refusal_reason(&reply))),
        charge => charge,
    };
    let kind = wallets.kind().clone();
    let steps = CloseSteps::new(wallets.of_kind(&kind), meter, charge)
        .map_err(|stop| stop.into_error(refused))?;
    let balance = steps
        .balance(writer)
        .await
        .map_err(|stop| stop.into_error(refused))?
        .map_err(|e| refused(e.to_string()))?;
    if journal_open(wallets.cells()) {
        return journaled_transfers(wallets.cells(), balance, held, &kind, writer, &payees)
            .map_err(|e| refused(e.to_string()))
            .and_then(|()| steps.paid());
    }
    let needed = total
        .checked_add(held)
        .ok_or_else(|| refused(RevStackError::Overflow.to_string()))?;
    if balance < needed {
        return Err(refused(format!(
            "the writer's wallet holds {balance}, of which {held} is committed, and the stack needs {total}"
        )));
    }
    for (payee, units) in payees {
        steps
            .transfer_keeping(writer, &payee, units, held)
            .await
            .map_err(|stop| stop.into_error(refused))?
            .map_err(|e| refused(e.to_string()))?;
    }
    steps.paid()
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the
/// deposits of `mint_stacks` in the close, one step each (R3-7 (c)).
pub(crate) async fn mint_in_close(
    wallets: &RevStacks,
    minted: Vec<JournalEntry>,
    journaled: bool,
    refused: &(dyn Fn(String) -> InterpreterError + Send + Sync),
) -> Result<(), InterpreterError> {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 18, 19 and 26; step 5, close
    // order): the mint runs through `mint_in_close_charged`, with no charge until S6 part 2 passes
    // the mint's charge (case-2 record C2-7; lanes/S6/requests.md, "From lane CO"). It was:
    // let steps = CloseSteps::new(wallets.of_kind(wallets.kind()), None, MoveCharge::Free)
    //     .map_err(|stop| stop.into_error(refused))?;
    // for entry in minted {
    //     match journaled {
    //         true => record(wallets.cells(), &entry).map_err(|e| refused(e.to_string()))?,
    //         false => steps
    //             .deposit(&entry.to, entry.amount)
    //             .await
    //             .map_err(|stop| stop.into_error(refused))?
    //             .map_err(|e| refused(e.to_string()))?,
    //     }
    // }
    // Ok(())
    mint_in_close_charged(wallets, minted, journaled, refused, None, MoveCharge::Free).await
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 18, 19 and 26; step 5, close order):
/// the seam of C2-7 with S6 part 2. `mint_in_close` with the charge of the mint's stored bytes,
/// which the caller decides with `move_charge` on the close's pre-state (Rule A). The first
/// accepted deposit applies `charge` (C2-6). A dry run that refuses, or an owner who cannot pay
/// (R8), fails the close (C2-7), and a mint that succeeds with its charge still pending is an
/// invariant violation.
pub(crate) async fn mint_in_close_charged(
    wallets: &RevStacks,
    minted: Vec<JournalEntry>,
    journaled: bool,
    refused: &(dyn Fn(String) -> InterpreterError + Send + Sync),
    meter: Option<&dyn NativeStoreMeter>,
    charge: MoveCharge,
) -> Result<(), InterpreterError> {
    let charge = match charge {
        MoveCharge::Refused(reply) => return Err(refused(refusal_reason(&reply))),
        charge => charge,
    };
    let steps = CloseSteps::new(wallets.of_kind(wallets.kind()), meter, charge)
        .map_err(|stop| stop.into_error(refused))?;
    for entry in minted {
        match journaled {
            true => record(wallets.cells(), &entry).map_err(|e| refused(e.to_string()))?,
            false => steps
                .deposit(&entry.to, entry.amount)
                .await
                .map_err(|stop| stop.into_error(refused))?
                .map_err(|e| refused(e.to_string()))?,
        }
    }
    steps.paid()
}
