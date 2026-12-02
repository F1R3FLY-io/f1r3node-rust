use std::sync::Arc;

use models::rhoapi::expr::ExprInstance;
use models::rhoapi::{
    cost_signature, BindPattern, Bundle, CostSignature, ListParWithRandom, Par, TaggedContinuation,
};
use models::rust::rholang::implicits::single_expr;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3).
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): `bond_term` no
// longer converts a stake to an Int, so nothing here uses `BigInt`. It was:
// use num_bigint::BigInt;
use rspace_plus_plus::rspace::hot_store::HotStore;

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): the
// amount codec of the REV cells.
use super::cell::{amount_par, surface_amount};
use super::channel::wallet_channel;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 17; step 5): every REV-out move
// keeps the close hold (S7b).
use super::close_hold::{kept, CloseHolds};
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order)
use super::close_order::close_call_active;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order)
use super::close_steps::{answer, CloseSteps, Stop};
use super::compute::compute_wallet_owner;
use super::grant::Grant;
use super::hooks::{hook_authority, replace_rev_hook, seal_authorizes, RevHook};
use super::journal::{journal_open, journaled_transfer, visible_balance, JournalEntry};
use super::kind::{stack_kind, TokenKind};
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 24, REV natives in native replay;
// step 5): the store is a `CellStore`, which native replay gives as the session's cell view. It was:
// use super::ops::RevStacks;
use super::ops::{CellStore, RevStacks};
use super::owner::WalletOwner;
use super::process::process_owner;
use super::region::admissible;
use super::reserve::reservation;
// Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 23; step 5; recording format F6).
// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): the
// dry runs give their replies, which `move_charge` tests (C2-1). It was:
// use super::store_meter::{charge_move, refused_reply, succeeded, NativeStoreMeter, StoreCharge};
use super::store_meter::{charge_move, refused_reply, NativeStoreMeter, StoreCharge};
// Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order)
use super::store_meter::{move_charge, MoveCharge};
use super::{funders, RevAmount, RevStackError};
// Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 23; step 5; recording format F6).
use crate::rust::interpreter::errors::InterpreterError;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 4): under
// the v6.1 envelope `rho:system:deployerId` is a family-1 `GPrincipalId`
// (models/src/rust/normalizer_env.rs:261-275), and `RhoSingleCustodyId` reads
// it and a `GDeployerId` alike. It was:
// use crate::rust::interpreter::rho_type::{
//     RhoBoolean, RhoDeployerId, RhoName, RhoNumber, RhoString, RhoTuple2,
// };
use crate::rust::interpreter::rho_type::{
    RhoBoolean, RhoName, RhoNumber, RhoSingleCustodyId, RhoString, RhoTuple2,
};
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 4; P2-03).
use crate::rust::interpreter::system_processes::{BodyRefs, Definition, FixedChannels};
use crate::rust::interpreter::util::vault_address::VaultAddress;

pub const REV_WALLET_URN: &str = "rho:rev:wallet";

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 4; P2-03):
// the definition of `rho:rev:wallet`. Only a protocol-6 runtime registers it,
// because the event-log merge of other shards does not see native writes.
pub fn rev_wallet_definition() -> Definition {
    Definition {
        urn: REV_WALLET_URN.to_string(),
        fixed_channel: FixedChannels::rev_wallet(),
        arity: 3,
        body_ref: BodyRefs::REV_WALLET,
        handler: Box::new(|ctx| {
            Box::new(move |args| {
                let ctx = ctx.clone();
                Box::pin(async move { ctx.system_processes.clone().rev_wallet(args).await })
            })
        }),
        remainder: None,
    }
}

pub type RhoHotStore =
    Arc<Box<dyn HotStore<Par, BindPattern, ListParWithRandom, TaggedContinuation>>>;

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 17; step 5): the call reads the
// close hold of its runtime, which is present only while the close runs (S7b). It was:
// pub fn handle(
//     store: Option<RhoHotStore>,
//     command: &str,
//     arg: &Par,
//     signers: &[WalletOwner],
//     seal_owner: Option<&WalletOwner>,
//     block_number: i64,
// ) -> Option<Par> {
pub fn handle(
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 24, REV natives in native replay;
    // step 5): native replay gives the session's cell view. It was:
    // store: Option<RhoHotStore>,
    store: Option<Arc<dyn CellStore>>,
    command: &str,
    arg: &Par,
    signers: &[WalletOwner],
    seal_owner: Option<&WalletOwner>,
    block_number: i64,
    close_holds: Option<&dyn CloseHolds>,
) -> Option<Par> {
    let result = match command {
        "find" => owner_of(arg).map(|owner| wallet_handle(&owner)),
        "balance" => with_stacks(store, |stacks| {
            let owner = owner_of(arg)?;
            let balance = stacks.balance(&owner).map_err(|e| e.to_string())?;
            let reserved = reservation(stacks.cells(), &owner).map_err(|e| e.to_string())?;
            let shown = visible_balance(balance, reserved.visible);
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3):
            // the reply is a `BigInt`. It was:
            // Ok(RhoNumber::create_par(shown as i64))
            Ok(amount_par(shown))
        }),
        "kindBalance" => with_stacks(store, |stacks| {
            let (kind, owner) = kind_args(arg)?;
            let wallets = stacks.of_kind(&kind);
            let balance = wallets.balance(&owner).map_err(|e| e.to_string())?;
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3):
            // the reply is a `BigInt`. It was:
            // Ok(RhoNumber::create_par(balance as i64))
            Ok(amount_par(balance))
        }),
        "transfer" => with_stacks(store, |stacks| {
            let (from, presented, to, amount) = transfer_args(arg)?;
            if !presented && !admissible(&from, signers) {
                return Err("the payer must be a signer of this deployment".to_string());
            }
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 17; step 5): the move
            // keeps the close hold (S7b). It was:
            // move_rev(stacks, from, to, amount)
            move_rev(stacks, from, to, amount, close_holds)
        }),
        "fundGrant" => with_stacks(store, |stacks| {
            let usage = "fundGrant expects (deployerId, (slot, opens, closes), amount)";
            let [payer, grant, amount] = tuple_of(arg, usage)?.try_into().map_err(|_| usage)?;
            let from = payer_of(&payer)?;
            if !admissible(&from, signers) {
                return Err("the payer must be a signer of this deployment".to_string());
            }
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 17; step 5): the move
            // keeps the close hold (S7b). It was:
            // move_rev(stacks, from, grant_of(&grant)?.owner(), amount_of(&amount)?)
            move_rev(
                stacks,
                from,
                grant_of(&grant)?.owner(),
                amount_of(&amount)?,
                close_holds,
            )
        }),
        "drawGrant" => with_stacks(store, |stacks| {
            let usage = "drawGrant expects ((slot, opens, closes), payee, amount)";
            let [grant, payee, amount] = tuple_of(arg, usage)?.try_into().map_err(|_| usage)?;
            let grant = grant_of(&grant)?;
            if !grant.open_at(block_number) {
                return Err(format!(
                    "the grant is open from block {} to block {}, not at block {block_number}",
                    grant.opens, grant.closes
                ));
            }
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 17; step 5): the move
            // keeps the close hold (S7b). It was:
            // move_rev(
            //     stacks,
            //     grant.owner(),
            //     owner_of(&payee)?,
            //     amount_of(&amount)?,
            // )
            move_rev(
                stacks,
                grant.owner(),
                owner_of(&payee)?,
                amount_of(&amount)?,
                close_holds,
            )
        }),
        "returnGrant" => with_stacks(store, |stacks| {
            let usage = "returnGrant expects ((slot, opens, closes), funder)";
            let [grant, funder] = tuple_of(arg, usage)?.try_into().map_err(|_| usage)?;
            let grant = grant_of(&grant)?;
            if block_number <= grant.closes {
                return Err(format!(
                    "the grant closes at block {}, so its shares return only after it",
                    grant.closes
                ));
            }
            let (owner, funder) = (grant.owner(), owner_of(&funder)?);
            let share =
                funders::share(stacks.cells(), &owner, &funder).map_err(|e| e.to_string())?;
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3).
            // It was:
            // if share == 0 {
            //     return Err("the funder holds no share of this grant".to_string());
            // }
            // if journal_open(stacks.cells()) {
            //     let balance = stacks.balance(&owner).map_err(|e| e.to_string())?;
            //     return journaled_transfer(
            //         stacks.cells(),
            //         balance,
            //         0,
            //         JournalEntry::refusal(owner, funder, share),
            //     )
            //     .map(|_| Par::default())
            //     .map_err(transfer_error);
            // }
            // stacks
            //     .transfer_keeping(&owner, &funder, share, 0)
            //     .map_err(transfer_error)?;
            if share.is_zero() {
                return Err("the funder holds no share of this grant".to_string());
            }
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 17; step 5): the
            // return keeps `kept(owner)`, the close hold while the close runs and the held
            // reservation, instead of 0 (S7b). It was:
            // if journal_open(stacks.cells()) {
            //     let balance = stacks.balance(&owner).map_err(|e| e.to_string())?;
            //     return journaled_transfer(
            //         stacks.cells(),
            //         balance,
            //         RevAmount::ZERO,
            //         JournalEntry::refusal(owner, funder, share),
            //     )
            //     .map(|_| Par::default())
            //     .map_err(transfer_error);
            // }
            // stacks
            //     .transfer_keeping(&owner, &funder, share, RevAmount::ZERO)
            //     .map_err(transfer_error)?;
            let keep = kept(stacks, &owner, close_holds).map_err(|e| e.to_string())?;
            if journal_open(stacks.cells()) {
                let balance = stacks.balance(&owner).map_err(|e| e.to_string())?;
                return journaled_transfer(
                    stacks.cells(),
                    balance,
                    keep,
                    JournalEntry::refusal(owner, funder, share),
                )
                .map(|_| Par::default())
                .map_err(transfer_error);
            }
            stacks
                .transfer_keeping(&owner, &funder, share, keep)
                .map_err(transfer_error)?;
            funders::refuse(stacks.cells(), &owner, &funder, share).map_err(|e| e.to_string())?;
            Ok(Par::default())
        }),
        "spendCompute" => with_stacks(store, |stacks| {
            let usage = "spendCompute expects (payee, amount)";
            let [payee, amount] = tuple_of(arg, usage)?.try_into().map_err(|_| usage)?;
            let seal = seal_owner.ok_or("spending from the compute wallet needs a seal")?;
            if !seal_authorizes(stacks.cells(), seal).map_err(|e| e.to_string())? {
                return Err(
                    "spending from the compute wallet needs a seal of the hook authority's quorum or of the installed hook"
                        .to_string(),
                );
            }
            let (from, to) = (compute_wallet_owner(), owner_of(&payee)?);
            if to == from {
                return Err("the compute wallet cannot pay itself".to_string());
            }
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 17; step 5): the move
            // keeps the close hold (S7b). It was:
            // move_rev(stacks, from, to, amount_of(&amount)?)
            move_rev(stacks, from, to, amount_of(&amount)?, close_holds)
        }),
        "replaceHook" => with_stacks(store, |stacks| {
            let seal = seal_owner.ok_or("replacing a hook needs a seal")?;
            if journal_open(stacks.cells()) {
                return Err("a hook cannot be replaced inside a gated run".to_string());
            }
            let hook = if *arg == Par::default() {
                RevHook::Noop
            } else {
                RevHook::Contract(arg.clone())
            };
            replace_rev_hook(stacks.cells(), seal, hook)
                .map(|_| Par::default())
                .map_err(|e| e.to_string())
        }),
        "grantBalance" => with_stacks(store, |stacks| {
            let balance = stacks
                .balance(&grant_of(arg)?.owner())
                .map_err(|e| e.to_string())?;
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3):
            // the reply is a `BigInt`. It was:
            // Ok(RhoNumber::create_par(balance as i64))
            Ok(amount_par(balance))
        }),
        "fund" => with_stacks(store, |stacks| {
            let (from, process, amount) = fund_args(arg)?;
            if !admissible(&from, signers) {
                return Err("the payer must be a signer of this deployment".to_string());
            }
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 17; step 5): the move
            // keeps `kept(from)`, which adds the close hold while the close runs (S7b). It was:
            // let held = reservation(stacks.cells(), &from)
            //     .map_err(|e| e.to_string())?
            //     .held;
            let held = kept(stacks, &from, close_holds).map_err(|e| e.to_string())?;
            if journal_open(stacks.cells()) {
                let balance = stacks.balance(&from).map_err(|e| e.to_string())?;
                return journaled_transfer(
                    stacks.cells(),
                    balance,
                    held,
                    JournalEntry::transfer(from, process, amount),
                )
                .map(|_| Par::default())
                .map_err(transfer_error);
            }
            stacks
                .transfer_keeping(&from, &process, amount, held)
                .map_err(transfer_error)?;
            funders::credit(stacks.cells(), &process, &from, amount).map_err(|e| e.to_string())?;
            Ok(Par::default())
        }),
        "share" => with_stacks(store, |stacks| {
            let (process, funder) = share_args(arg)?;
            let share =
                funders::share(stacks.cells(), &process, &funder).map_err(|e| e.to_string())?;
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3):
            // the reply is a `BigInt`. It was:
            // Ok(RhoNumber::create_par(share as i64))
            Ok(amount_par(share))
        }),
        "refuse" => with_stacks(store, |stacks| {
            let (process, funder) = share_args(arg)?;
            let authority = hook_authority(stacks.cells())
                .map_err(|e| e.to_string())?
                .ok_or_else(|| "this shard has no hook authority".to_string())?;
            if !authority.authorizes(signers) {
                return Err("only the hook authority may refuse a funder's share".to_string());
            }
            let share =
                funders::share(stacks.cells(), &process, &funder).map_err(|e| e.to_string())?;
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3).
            // It was:
            // if share == 0 {
            if share.is_zero() {
                return Err("the funder holds no share of this process".to_string());
            }
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 17; step 5): the move
            // keeps `kept(process)`, which adds the close hold while the close runs (S7b). It
            // was:
            // let held = reservation(stacks.cells(), &process)
            //     .map_err(|e| e.to_string())?
            //     .held;
            let held = kept(stacks, &process, close_holds).map_err(|e| e.to_string())?;
            if journal_open(stacks.cells()) {
                let balance = stacks.balance(&process).map_err(|e| e.to_string())?;
                return journaled_transfer(
                    stacks.cells(),
                    balance,
                    held,
                    JournalEntry::refusal(process, funder, share),
                )
                .map(|_| Par::default())
                .map_err(transfer_error);
            }
            stacks
                .transfer_keeping(&process, &funder, share, held)
                .map_err(transfer_error)?;
            funders::refuse(stacks.cells(), &process, &funder, share).map_err(|e| e.to_string())?;
            Ok(Par::default())
        }),
        _ => return None,
    };
    Some(match result {
        Ok(value) => RhoTuple2::create_par((RhoBoolean::create_par(true), value)),
        Err(message) => RhoTuple2::create_par((
            RhoBoolean::create_par(false),
            RhoString::create_par(message),
        )),
    })
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 23; step 5; recording format
/// F6): `handle` with the stored bytes of the move (S1a N1-N3). A move that writes token cells
/// first pays one produce introduction for each datum of `written(move)`. When the owner of the
/// call's region cannot pay (R8), the move writes nothing and the reply is a refusal.
#[allow(clippy::too_many_arguments)]
pub async fn handle_metered(
    store: Option<Arc<dyn CellStore>>,
    meter: &dyn NativeStoreMeter,
    command: &str,
    arg: &Par,
    signers: &[WalletOwner],
    seal_owner: Option<&WalletOwner>,
    block_number: i64,
    close_holds: Option<&dyn CloseHolds>,
) -> Result<Option<Par>, InterpreterError> {
    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): in the
    // close, the call runs through its step driver in both roles (R3-1).
    if close_call_active() {
        return handle_close(
            store,
            meter,
            command,
            arg,
            signers,
            seal_owner,
            block_number,
            close_holds,
        )
        .await;
    }
    // Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order):
    // close holds mark the close, and the close runs each call in its close call through its step
    // driver (C2-4). Without the close call, the call would charge outside its step and take no
    // turn, so the call fails as an invariant violation.
    if close_holds.is_some() {
        return Err(InterpreterError::BugFoundError(
            "a rho:rev:wallet call has close holds but no close call".to_string(),
        ));
    }
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order):
    // one list of the metered moves serves both paths. It was:
    // let writes = matches!(
    //     command,
    //     "transfer" | "fundGrant" | "drawGrant" | "returnGrant" | "spendCompute" | "fund" | "refuse"
    // );
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order):
    // replaceHook pays its stored bytes in the close only (C2-5). Outside the close a gated run
    // refuses it before it writes, and the dry run's overlay hides the journal marker, so a dry
    // run would charge a hook that the run does not write. It was:
    // let writes = metered_move(command);
    let writes = match command {
        "replaceHook" => false,
        _ => metered_move(command),
    };
    if let (true, Some(cells)) = (writes, store.as_ref()) {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close
        // order): the dry run gives its reply (C2-1). After `handle(..)`, it was:
        // .as_ref()
        // .is_some_and(succeeded)
        let charge = charge_move(cells, meter, |overlay| {
            handle(
                Some(overlay),
                command,
                arg,
                signers,
                seal_owner,
                block_number,
                close_holds,
            )
        })
        .await?;
        if charge == StoreCharge::Refused {
            return Ok(Some(refused_reply()));
        }
    }
    Ok(handle(
        store,
        command,
        arg,
        signers,
        seal_owner,
        block_number,
        close_holds,
    ))
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 18, 19 and 26; step 5, close order):
/// the moves whose stored bytes `handle_metered` charges. In the close they are the metered moves
/// of Rule A (case-2 record C2-1), and replaceHook is one of them (C2-5).
fn metered_move(command: &str) -> bool {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order):
    // replaceHook writes a datum of any size, so it pays its stored bytes (C2-5). It was:
    // matches!(
    //     command,
    //     "transfer" | "fundGrant" | "drawGrant" | "returnGrant" | "spendCompute" | "fund" | "refuse"
    // )
    matches!(
        command,
        "transfer"
            | "fundGrant"
            | "drawGrant"
            | "returnGrant"
            | "spendCompute"
            | "fund"
            | "refuse"
            | "replaceHook"
    )
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): `handle`
/// as one sequential async step driver, the same code in play and replay (R3-1). It calls the
/// operations of `handle` in the same order, with a wait before each wallet, funders and hook
/// step. A metered move first runs alone on the close's pre-state: if that dry run refuses, the
/// call ends with the dry run's reply and takes no step (C2-1, Rule A). Otherwise the call pays
/// the charge of `move_charge` inside its first accepted write, before the write and only when
/// it accepts (T8, C2-6), and a call that succeeds with the charge still pending is an invariant
/// violation. A command that takes no step runs `handle`.
// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): Rule
// A and C2-6. The doc comment's fourth sentence was: "A metered move pays the charge of
// `move_charge` inside its first spend, before the spend writes and only when it accepts (T8)."
#[allow(clippy::too_many_arguments)]
async fn handle_close(
    store: Option<Arc<dyn CellStore>>,
    meter: &dyn NativeStoreMeter,
    command: &str,
    arg: &Par,
    signers: &[WalletOwner],
    seal_owner: Option<&WalletOwner>,
    block_number: i64,
    close_holds: Option<&dyn CloseHolds>,
) -> Result<Option<Par>, InterpreterError> {
    let Some(cells) = store.clone() else {
        return Ok(handle(
            None,
            command,
            arg,
            signers,
            seal_owner,
            block_number,
            close_holds,
        ));
    };
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order):
    // the dry run gives its reply (C2-1). After `handle(..)`, it was:
    // .as_ref()
    // .is_some_and(succeeded)
    let charge = match metered_move(command) {
        true => move_charge(&cells, meter, |overlay| {
            handle(
                Some(overlay),
                command,
                arg,
                signers,
                seal_owner,
                block_number,
                close_holds,
            )
        })?,
        false => MoveCharge::Free,
    };
    // Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order):
    // Rule A (case-2 record C2-1). A metered call whose dry run on the close's pre-state refuses
    // ends with the dry run's reply. It takes no step, writes nothing and pays nothing.
    let charge = match charge {
        MoveCharge::Refused(reply) => return Ok(Some(reply)),
        charge => charge,
    };
    let steps = match CloseSteps::new(RevStacks::new(cells), Some(meter), charge) {
        Ok(steps) => steps,
        Err(stop) => return answer(Err(stop)),
    };
    let result = match command {
        "balance" => {
            async {
                let owner = owner_of(arg)?;
                let balance = steps.balance(&owner).await?.map_err(|e| e.to_string())?;
                let reserved =
                    reservation(steps.cells(), &owner).map_err(|e| e.to_string())?;
                let shown = visible_balance(balance, reserved.visible);
                Ok::<Par, Stop>(amount_par(shown))
            }
            .await
        }
        "kindBalance" => {
            async {
                let (kind, owner) = kind_args(arg)?;
                let wallets = steps.of_kind(&kind);
                let balance = wallets.balance(&owner).await?.map_err(|e| e.to_string())?;
                Ok::<Par, Stop>(amount_par(balance))
            }
            .await
        }
        "transfer" => {
            async {
                let (from, presented, to, amount) = transfer_args(arg)?;
                if !presented && !admissible(&from, signers) {
                    return Err(Stop::from("the payer must be a signer of this deployment"));
                }
                move_rev_steps(&steps, from, to, amount, close_holds).await
            }
            .await
        }
        "fundGrant" => {
            async {
                let usage = "fundGrant expects (deployerId, (slot, opens, closes), amount)";
                let [payer, grant, amount] =
                    tuple_of(arg, usage)?.try_into().map_err(|_| usage)?;
                let from = payer_of(&payer)?;
                if !admissible(&from, signers) {
                    return Err(Stop::from("the payer must be a signer of this deployment"));
                }
                let to = grant_of(&grant)?.owner();
                let amount = amount_of(&amount)?;
                move_rev_steps(&steps, from, to, amount, close_holds).await
            }
            .await
        }
        "drawGrant" => {
            async {
                let usage = "drawGrant expects ((slot, opens, closes), payee, amount)";
                let [grant, payee, amount] =
                    tuple_of(arg, usage)?.try_into().map_err(|_| usage)?;
                let grant = grant_of(&grant)?;
                if !grant.open_at(block_number) {
                    return Err(Stop::from(format!(
                        "the grant is open from block {} to block {}, not at block {block_number}",
                        grant.opens, grant.closes
                    )));
                }
                let to = owner_of(&payee)?;
                let amount = amount_of(&amount)?;
                move_rev_steps(&steps, grant.owner(), to, amount, close_holds).await
            }
            .await
        }
        "returnGrant" => {
            async {
                let usage = "returnGrant expects ((slot, opens, closes), funder)";
                let [grant, funder] = tuple_of(arg, usage)?.try_into().map_err(|_| usage)?;
                let grant = grant_of(&grant)?;
                if block_number <= grant.closes {
                    return Err(Stop::from(format!(
                        "the grant closes at block {}, so its shares return only after it",
                        grant.closes
                    )));
                }
                let (owner, funder) = (grant.owner(), owner_of(&funder)?);
                let share = steps
                    .share(&owner, &funder)
                    .await?
                    .map_err(|e| e.to_string())?;
                if share.is_zero() {
                    return Err(Stop::from("the funder holds no share of this grant"));
                }
                let keep = kept(steps.stacks(), &owner, close_holds).map_err(|e| e.to_string())?;
                if journal_open(steps.cells()) {
                    let balance = steps.balance(&owner).await?.map_err(|e| e.to_string())?;
                    return journaled_transfer(
                        steps.cells(),
                        balance,
                        keep,
                        JournalEntry::refusal(owner, funder, share),
                    )
                    .map(|_| Par::default())
                    .map_err(|e| Stop::from(transfer_error(e)));
                }
                steps
                    .transfer_keeping(&owner, &funder, share, keep)
                    .await?
                    .map_err(transfer_error)?;
                steps
                    .refuse(&owner, &funder, share)
                    .await?
                    .map_err(|e| e.to_string())?;
                Ok(Par::default())
            }
            .await
        }
        "spendCompute" => {
            async {
                let usage = "spendCompute expects (payee, amount)";
                let [payee, amount] = tuple_of(arg, usage)?.try_into().map_err(|_| usage)?;
                let seal = seal_owner.ok_or("spending from the compute wallet needs a seal")?;
                if !steps.seal_authorizes(seal).await?.map_err(|e| e.to_string())? {
                    return Err(Stop::from(
                        "spending from the compute wallet needs a seal of the hook authority's quorum or of the installed hook",
                    ));
                }
                let (from, to) = (compute_wallet_owner(), owner_of(&payee)?);
                if to == from {
                    return Err(Stop::from("the compute wallet cannot pay itself"));
                }
                let amount = amount_of(&amount)?;
                move_rev_steps(&steps, from, to, amount, close_holds).await
            }
            .await
        }
        "replaceHook" => {
            async {
                let seal = seal_owner.ok_or("replacing a hook needs a seal")?;
                if journal_open(steps.cells()) {
                    return Err(Stop::from("a hook cannot be replaced inside a gated run"));
                }
                let hook = if *arg == Par::default() {
                    RevHook::Noop
                } else {
                    RevHook::Contract(arg.clone())
                };
                steps
                    .replace_rev_hook(seal, hook)
                    .await?
                    .map(|_| Par::default())
                    .map_err(|e| Stop::from(e.to_string()))
            }
            .await
        }
        "grantBalance" => {
            async {
                let owner = grant_of(arg)?.owner();
                let balance = steps.balance(&owner).await?.map_err(|e| e.to_string())?;
                Ok::<Par, Stop>(amount_par(balance))
            }
            .await
        }
        "fund" => {
            async {
                let (from, process, amount) = fund_args(arg)?;
                if !admissible(&from, signers) {
                    return Err(Stop::from("the payer must be a signer of this deployment"));
                }
                let held = kept(steps.stacks(), &from, close_holds).map_err(|e| e.to_string())?;
                if journal_open(steps.cells()) {
                    let balance = steps.balance(&from).await?.map_err(|e| e.to_string())?;
                    return journaled_transfer(
                        steps.cells(),
                        balance,
                        held,
                        JournalEntry::transfer(from, process, amount),
                    )
                    .map(|_| Par::default())
                    .map_err(|e| Stop::from(transfer_error(e)));
                }
                steps
                    .transfer_keeping(&from, &process, amount, held)
                    .await?
                    .map_err(transfer_error)?;
                steps
                    .credit(&process, &from, amount)
                    .await?
                    .map_err(|e| e.to_string())?;
                Ok(Par::default())
            }
            .await
        }
        "share" => {
            async {
                let (process, funder) = share_args(arg)?;
                let share = steps
                    .share(&process, &funder)
                    .await?
                    .map_err(|e| e.to_string())?;
                Ok::<Par, Stop>(amount_par(share))
            }
            .await
        }
        "refuse" => {
            async {
                let (process, funder) = share_args(arg)?;
                let authority = hook_authority(steps.cells())
                    .map_err(|e| e.to_string())?
                    .ok_or_else(|| "this shard has no hook authority".to_string())?;
                if !authority.authorizes(signers) {
                    return Err(Stop::from(
                        "only the hook authority may refuse a funder's share",
                    ));
                }
                let share = steps
                    .share(&process, &funder)
                    .await?
                    .map_err(|e| e.to_string())?;
                if share.is_zero() {
                    return Err(Stop::from("the funder holds no share of this process"));
                }
                let held =
                    kept(steps.stacks(), &process, close_holds).map_err(|e| e.to_string())?;
                if journal_open(steps.cells()) {
                    let balance = steps.balance(&process).await?.map_err(|e| e.to_string())?;
                    return journaled_transfer(
                        steps.cells(),
                        balance,
                        held,
                        JournalEntry::refusal(process, funder, share),
                    )
                    .map(|_| Par::default())
                    .map_err(|e| Stop::from(transfer_error(e)));
                }
                steps
                    .transfer_keeping(&process, &funder, share, held)
                    .await?
                    .map_err(transfer_error)?;
                steps
                    .refuse(&process, &funder, share)
                    .await?
                    .map_err(|e| e.to_string())?;
                Ok(Par::default())
            }
            .await
        }
        _ => {
            return Ok(handle(
                store,
                command,
                arg,
                signers,
                seal_owner,
                block_number,
                close_holds,
            ))
        }
    };
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): a
    // call that succeeds passes the end-of-call check of C2-6. It was:
    // answer(result)
    answer(result.and_then(|value| steps.paid().map(|()| value).map_err(Stop::Abort)))
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): `move_rev`
/// as steps: the spend and the deposit of `transfer_keeping`, then the credit and the draw of the
/// funders ledgers. `kept` takes no turn.
async fn move_rev_steps(
    steps: &CloseSteps<'_>,
    from: WalletOwner,
    to: WalletOwner,
    amount: RevAmount,
    close_holds: Option<&dyn CloseHolds>,
) -> Result<Par, Stop> {
    let held = kept(steps.stacks(), &from, close_holds).map_err(|e| e.to_string())?;
    if journal_open(steps.cells()) {
        let balance = steps.balance(&from).await?.map_err(|e| e.to_string())?;
        return journaled_transfer(
            steps.cells(),
            balance,
            held,
            JournalEntry::transfer(from, to, amount),
        )
        .map(|_| Par::default())
        .map_err(|e| Stop::from(transfer_error(e)));
    }
    steps
        .transfer_keeping(&from, &to, amount, held)
        .await?
        .map_err(transfer_error)?;
    if to.has_funders() {
        steps
            .credit(&to, &from, amount)
            .await?
            .map_err(|e| e.to_string())?;
    }
    if from.has_funders() {
        steps
            .draw(&from, amount)
            .await?
            .map_err(|e| e.to_string())?;
    }
    Ok(Par::default())
}

pub fn wallet_handle(owner: &WalletOwner) -> Par {
    Par::default().with_bundles(vec![Bundle {
        body: Some(wallet_channel(owner)),
        write_flag: false,
        read_flag: false,
    }])
}

fn with_stacks(
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 24, REV natives in native replay;
    // step 5): native replay gives the session's cell view. It was:
    // store: Option<RhoHotStore>,
    store: Option<Arc<dyn CellStore>>,
    f: impl FnOnce(&RevStacks) -> Result<Par, String>,
) -> Result<Par, String> {
    let store = store.ok_or_else(|| "native REV layer unavailable on this space".to_string())?;
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 24, REV natives in native replay;
    // step 5): the store is already a `CellStore`. It was:
    // f(&RevStacks::over_hot_store(store))
    f(&RevStacks::new(store))
}

fn owner_of(par: &Par) -> Result<WalletOwner, String> {
    if let Some(address) = RhoString::unapply(par) {
        return WalletOwner::from_address(&address).map_err(|e| e.to_string());
    }
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 4).
    // It was:
    // if let Some(deployer_id) = RhoDeployerId::unapply(par) {
    if let Some(deployer_id) = RhoSingleCustodyId::unapply(par) {
        return WalletOwner::from_deployer_id(&deployer_id).map_err(|e| e.to_string());
    }
    if let Some(name) = RhoName::unapply(par) {
        return Ok(WalletOwner::from_unforgeable(&name));
    }
    if let Some(ExprInstance::ETupleBody(tuple)) = single_expr(par).and_then(|e| e.expr_instance) {
        let components = tuple
            .ps
            .iter()
            .map(owner_of)
            .collect::<Result<Vec<_>, _>>()?;
        return WalletOwner::compound(components).map_err(|e| e.to_string());
    }
    Err("expected a REV address, a deployer id, an unforgeable name or a tuple of them".to_string())
}

fn transfer_args(arg: &Par) -> Result<(WalletOwner, bool, WalletOwner, RevAmount), String> {
    let usage = "transfer expects (deployerId or slot, toAddress, amount)";
    let Some(ExprInstance::ETupleBody(tuple)) = single_expr(arg).and_then(|e| e.expr_instance)
    else {
        return Err(usage.to_string());
    };
    let [deployer_id, to, amount] = tuple.ps.as_slice() else {
        return Err(usage.to_string());
    };
    let (from, presented) = match RhoName::unapply(deployer_id) {
        Some(slot) => (WalletOwner::from_unforgeable(&slot), true),
        None => (payer_of(deployer_id)?, false),
    };
    Ok((from, presented, owner_of(to)?, amount_of(amount)?))
}

fn kind_args(arg: &Par) -> Result<(TokenKind, WalletOwner), String> {
    let usage = "kindBalance expects (kind, owner)";
    let Some(ExprInstance::ETupleBody(tuple)) = single_expr(arg).and_then(|e| e.expr_instance)
    else {
        return Err(usage.to_string());
    };
    let [kind, owner] = tuple.ps.as_slice() else {
        return Err(usage.to_string());
    };
    let signature = CostSignature {
        value: Some(cost_signature::Value::Name(kind.clone())),
    };
    let kind = stack_kind(&signature)
        .ok_or_else(|| "a kind is an unforgeable name or its bundle0".to_string())?
        .kind;
    Ok((kind, owner_of(owner)?))
}

fn payer_of(par: &Par) -> Result<WalletOwner, String> {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 4).
    // It was:
    // if let Some(deployer_id) = RhoDeployerId::unapply(par) {
    if let Some(deployer_id) = RhoSingleCustodyId::unapply(par) {
        return WalletOwner::from_deployer_id(&deployer_id).map_err(|e| e.to_string());
    }
    if let Some(ExprInstance::ETupleBody(tuple)) = single_expr(par).and_then(|e| e.expr_instance) {
        let components = tuple
            .ps
            .iter()
            .map(payer_of)
            .collect::<Result<Vec<_>, _>>()?;
        return WalletOwner::compound(components).map_err(|e| e.to_string());
    }
    Err("the payer must be a signer's deployer id, or a tuple of them".to_string())
}

fn transfer_error(e: RevStackError) -> String {
    match e {
        RevStackError::InsufficientFunds { .. } => "Insufficient funds".to_string(),
        other => other.to_string(),
    }
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): the
// amount is a token amount, and the term passes it as a `BigInt` (Q11). It
// was:
// pub fn transfer_term(to: &str, amount: i64) -> Result<String, String> {
//     checked_address(to)?;
//     if amount <= 0 {
//         return Err("Amount must be positive value".to_string());
//     }
//     Ok(format!(
//         "new w(`{REV_WALLET_URN}`), deployerId(`rho:system:deployerId`), \
//          deployId(`rho:system:deployId`) in {{\n  \
//          w!(\"transfer\", (*deployerId, \"{to}\", {amount}), *deployId)\n}}\n"
//     ))
// }
//
// pub fn bond_term(amount: i64) -> Result<String, String> {
//     if amount <= 0 {
//         return Err("Amount must be positive value".to_string());
//     }
//     Ok(format!(
//         "new rb(`rho:rev:bond`), deployerId(`rho:system:deployerId`), \
//          deployId(`rho:system:deployId`), rl(`rho:registry:lookup`), posCh, bonded in {{\n  \
//          rb!(\"bond\", (*deployerId, {amount}), *bonded) |\n  \
//          for (@(true, receipt) <- bonded) {{\n    \
//          rl!(`rho:system:pos`, *posCh) |\n    \
//          for (@(_, PoS) <- posCh) {{ @PoS!(\"bond\", receipt, {amount}, *deployId, *deployId) }}\n  \
//          }} |\n  \
//          for (@(false, message) <- bonded) {{ deployId!((false, message)) }}\n}}\n"
//     ))
// }
pub fn transfer_term(to: &str, amount: RevAmount) -> Result<String, String> {
    checked_address(to)?;
    if amount.is_zero() {
        return Err("Amount must be positive value".to_string());
    }
    Ok(format!(
        "new w(`{REV_WALLET_URN}`), deployerId(`rho:system:deployerId`), \
         deployId(`rho:system:deployId`) in {{\n  \
         w!(\"transfer\", (*deployerId, \"{to}\", {amount}n), *deployId)\n}}\n"
    ))
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): the
// native bond takes the amount as a `BigInt`. PoS keeps a stake as an `Int`,
// as dev's PoS does, so the stake must fit one.
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): a stake is a
// BigInt, as in dev's PoS (D PoS.rhox bond); PoSV6 refuses an Int stake. The term passes the
// stake as a BigInt and has no i64 cap. It was:
// pub fn bond_term(amount: RevAmount) -> Result<String, String> {
//     if amount.is_zero() {
//         return Err("Amount must be positive value".to_string());
//     }
//     let stake = i64::try_from(&BigInt::from(amount))
//         .map_err(|_| format!("a stake is at most {}", i64::MAX))?;
//     Ok(format!(
//         "new rb(`rho:rev:bond`), deployerId(`rho:system:deployerId`), \
//          deployId(`rho:system:deployId`), rl(`rho:registry:lookup`), posCh, bonded in {{\n  \
//          rb!(\"bond\", (*deployerId, {amount}n), *bonded) |\n  \
//          for (@(true, receipt) <- bonded) {{\n    \
//          rl!(`rho:system:pos`, *posCh) |\n    \
//          for (@(_, PoS) <- posCh) {{ @PoS!(\"bond\", receipt, {stake}, *deployId, *deployId) }}\n  \
//          }} |\n  \
//          for (@(false, message) <- bonded) {{ deployId!((false, message)) }}\n}}\n"
//     ))
// }
pub fn bond_term(amount: RevAmount) -> Result<String, String> {
    if amount.is_zero() {
        return Err("Amount must be positive value".to_string());
    }
    Ok(format!(
        "new rb(`rho:rev:bond`), deployerId(`rho:system:deployerId`), \
         deployId(`rho:system:deployId`), rl(`rho:registry:lookup`), posCh, bonded in {{\n  \
         rb!(\"bond\", (*deployerId, {amount}n), *bonded) |\n  \
         for (@(true, receipt) <- bonded) {{\n    \
         rl!(`rho:system:pos`, *posCh) |\n    \
         for (@(_, PoS) <- posCh) {{ @PoS!(\"bond\", receipt, {amount}n, *deployId, *deployId) }}\n  \
         }} |\n  \
         for (@(false, message) <- bonded) {{ deployId!((false, message)) }}\n}}\n"
    ))
}

pub fn withdraw_term() -> String {
    "new rb(`rho:rev:bond`), deployerId(`rho:system:deployerId`), \
     deployId(`rho:system:deployId`), rl(`rho:registry:lookup`), posCh, handleCh in {\n  \
     rb!(\"handle\", *deployerId, *handleCh) |\n  \
     for (@(true, handle) <- handleCh) {\n    \
     rl!(`rho:system:pos`, *posCh) |\n    \
     for (@(_, PoS) <- posCh) { @PoS!(\"withdraw\", handle, *deployId) }\n  \
     } |\n  \
     for (@(false, message) <- handleCh) { deployId!((false, message)) }\n}\n"
        .to_string()
}

pub fn balance_term(address: &str) -> Result<String, String> {
    checked_address(address)?;
    Ok(format!(
        "new return, w(`{REV_WALLET_URN}`) in {{\n  w!(\"balance\", \"{address}\", *return)\n}}\n"
    ))
}

pub fn parse_balance(par: &Par) -> Result<RevAmount, String> {
    let (flag, value) =
        RhoTuple2::unapply(par).ok_or_else(|| "expected an (ok, value) pair".to_string())?;
    match RhoBoolean::unapply(&flag) {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3):
        // a balance is a `BigInt`, or an `Int` from an older reply. It was:
        // Some(true) => RhoNumber::unapply(&value)
        //     .filter(|n| *n >= 0)
        //     .map(|n| n as RevAmount)
        //     .ok_or_else(|| "expected a non-negative balance".to_string()),
        Some(true) => {
            surface_amount(&value).ok_or_else(|| "expected a non-negative balance".to_string())
        }
        Some(false) => {
            Err(RhoString::unapply(&value).unwrap_or_else(|| "lookup failed".to_string()))
        }
        None => Err("expected an (ok, value) pair".to_string()),
    }
}

fn checked_address(address: &str) -> Result<(), String> {
    VaultAddress::parse(address)
        .map(|_| ())
        .map_err(|e| format!("invalid REV address: {e}"))
}

fn tuple_of(arg: &Par, usage: &str) -> Result<Vec<Par>, String> {
    match single_expr(arg).and_then(|e| e.expr_instance) {
        Some(ExprInstance::ETupleBody(tuple)) => Ok(tuple.ps),
        _ => Err(usage.to_string()),
    }
}

fn fund_args(arg: &Par) -> Result<(WalletOwner, WalletOwner, RevAmount), String> {
    let usage = "fund expects (deployerId, process, amount)";
    let [deployer_id, process, amount] = tuple_of(arg, usage)?.try_into().map_err(|_| usage)?;
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3).
    // It was:
    // let amount = RhoNumber::unapply(&amount)
    //     .filter(|a| *a > 0)
    //     .ok_or_else(|| "Amount must be positive value".to_string())?;
    // Ok((
    //     payer_of(&deployer_id)?,
    //     process_owner(&process),
    //     amount as RevAmount,
    // ))
    let amount = surface_amount(&amount)
        .filter(|a| !a.is_zero())
        .ok_or_else(|| "Amount must be positive value".to_string())?;
    Ok((payer_of(&deployer_id)?, process_owner(&process), amount))
}

fn share_args(arg: &Par) -> Result<(WalletOwner, WalletOwner), String> {
    let usage = "expects (process, funder)";
    let [process, funder] = tuple_of(arg, usage)?.try_into().map_err(|_| usage)?;
    Ok((process_owner(&process), owner_of(&funder)?))
}

fn amount_of(par: &Par) -> Result<RevAmount, String> {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): an
    // amount is an `Int` or a `BigInt` in the token range (Q11). It was:
    // RhoNumber::unapply(par)
    //     .filter(|a| *a > 0)
    //     .map(|a| a as RevAmount)
    //     .ok_or_else(|| "Amount must be positive value".to_string())
    surface_amount(par)
        .filter(|a| !a.is_zero())
        .ok_or_else(|| "Amount must be positive value".to_string())
}

fn grant_of(par: &Par) -> Result<Grant, String> {
    let usage = "a grant is (slot, opens, closes)";
    let [slot, opens, closes] = tuple_of(par, usage)?.try_into().map_err(|_| usage)?;
    let slot = RhoName::unapply(&slot).ok_or("a grant's slot must be an unforgeable name")?;
    let opens = RhoNumber::unapply(&opens).ok_or(usage)?;
    let closes = RhoNumber::unapply(&closes).ok_or(usage)?;
    Grant::new(slot.id, opens, closes)
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 17; step 5): the move keeps
// `kept(from)`, which adds the close hold while the close runs (S7b). It was:
// fn move_rev(
//     stacks: &RevStacks,
//     from: WalletOwner,
//     to: WalletOwner,
//     amount: RevAmount,
// ) -> Result<Par, String> {
//     let held = reservation(stacks.cells(), &from)
//         .map_err(|e| e.to_string())?
//         .held;
fn move_rev(
    stacks: &RevStacks,
    from: WalletOwner,
    to: WalletOwner,
    amount: RevAmount,
    close_holds: Option<&dyn CloseHolds>,
) -> Result<Par, String> {
    let held = kept(stacks, &from, close_holds).map_err(|e| e.to_string())?;
    if journal_open(stacks.cells()) {
        let balance = stacks.balance(&from).map_err(|e| e.to_string())?;
        return journaled_transfer(
            stacks.cells(),
            balance,
            held,
            JournalEntry::transfer(from, to, amount),
        )
        .map(|_| Par::default())
        .map_err(transfer_error);
    }
    stacks
        .transfer_keeping(&from, &to, amount, held)
        .map_err(transfer_error)?;
    if to.has_funders() {
        funders::credit(stacks.cells(), &to, &from, amount).map_err(|e| e.to_string())?;
    }
    if from.has_funders() {
        funders::draw(stacks.cells(), &from, amount).map_err(|e| e.to_string())?;
    }
    Ok(Par::default())
}
