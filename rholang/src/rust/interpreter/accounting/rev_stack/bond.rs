use std::sync::Arc;

use crypto::rust::hash::blake2b256::Blake2b256;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::{GPrivate, Par};
use models::rust::rholang::implicits::single_expr;

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): the
// amount codec of the REV cells.
use super::cell::{amount_par, surface_amount};
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 17; step 5): a bond keeps the close
// hold (S7b).
use super::close_hold::{kept, CloseHolds};
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order)
use super::close_order::close_call_active;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order)
use super::close_steps::{answer, CloseSteps, Stop};
use super::compute::compute_wallet_owner;
use super::journal::{journal_open, journaled_transfer, JournalEntry};
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 24, REV natives in native replay;
// step 5): the store is a `CellStore`, which native replay gives as the session's cell view. It was:
// use super::native::RhoHotStore;
// use super::ops::{CellStore, HotStoreCells, RevStacks};
use super::ops::{CellStore, RevStacks};
use super::owner::WalletOwner;
use super::region::admissible;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 17; step 5): the bond reads the
// reservation through `kept`. It was:
// use super::reserve::reservation;
// Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 23; step 5; recording format F6).
use super::store_meter::{charge_move, refused_reply, succeeded, NativeStoreMeter, StoreCharge};
// Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order)
use super::store_meter::{move_charge, MoveCharge};
use super::{RevAmount, RevStackError};
// Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 23; step 5; recording format F6).
use crate::rust::interpreter::errors::InterpreterError;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 4): under
// the v6.1 envelope `rho:system:deployerId` is a family-1 `GPrincipalId`
// (models/src/rust/normalizer_env.rs:261-275), and `RhoSingleCustodyId` reads
// it and a `GDeployerId` alike. It was:
// use crate::rust::interpreter::rho_type::{
//     RhoBoolean, RhoByteArray, RhoDeployerId, RhoName, RhoNumber, RhoString, RhoTuple2,
// };
use crate::rust::interpreter::rho_type::{
    RhoBoolean, RhoByteArray, RhoName, RhoSingleCustodyId, RhoString, RhoTuple2,
};

pub const REV_BOND_URN: &str = "rho:rev:bond";
pub const REV_BOND_ADMIN_URN: &str = "rho:rev:bondAdmin";

pub const BOND_DOMAIN: &[u8] = b"f1r3fly/rev-stack/bond/v1";

pub fn bond_owner(validator_pk: &[u8]) -> WalletOwner {
    let mut input = BOND_DOMAIN.to_vec();
    input.extend_from_slice(validator_pk);
    WalletOwner::Unforgeable(Blake2b256::hash(input))
}

pub fn bond(
    store: Arc<dyn CellStore>,
    deployer_pk: &[u8],
    amount: RevAmount,
) -> Result<RevAmount, RevStackError> {
    let from = WalletOwner::from_deployer_id(deployer_pk)?;
    RevStacks::new(store).transfer(&from, &bond_owner(deployer_pk), amount)
}

pub fn release(
    store: Arc<dyn CellStore>,
    validator_pk: &[u8],
    amount: RevAmount,
) -> Result<RevAmount, RevStackError> {
    let to = WalletOwner::from_deployer_id(validator_pk)?;
    RevStacks::new(store).transfer(&bond_owner(validator_pk), &to, amount)
}

pub fn slash(store: Arc<dyn CellStore>, validator_pk: &[u8]) -> Result<RevAmount, RevStackError> {
    let stacks = RevStacks::new(store);
    let owner = bond_owner(validator_pk);
    let held = stacks.balance(&owner)?;
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3).
    // It was:
    // if held > 0 {
    if !held.is_zero() {
        stacks.transfer(&owner, &compute_wallet_owner(), held)?;
    }
    Ok(held)
}

pub fn bond_balance(
    store: Arc<dyn CellStore>,
    validator_pk: &[u8],
) -> Result<RevAmount, RevStackError> {
    RevStacks::new(store).balance(&bond_owner(validator_pk))
}

const RECEIPT_DOMAIN: &[u8] = b"f1r3fly/rev-stack/bond-receipt/v1";

pub fn bond_receipt(validator_pk: &[u8], random_state: &[u8]) -> Par {
    let mut id = RECEIPT_DOMAIN.to_vec();
    id.extend_from_slice(validator_pk);
    id.extend_from_slice(&Blake2b256::hash(random_state.to_vec()));
    RhoName::create_par(GPrivate { id })
}

pub fn receipt_key(receipt: &Par) -> Result<Vec<u8>, String> {
    let refused = || "expected a bond receipt from rho:rev:bond".to_string();
    let id = RhoName::unapply(receipt).ok_or_else(refused)?.id;
    let rest = id.strip_prefix(RECEIPT_DOMAIN).ok_or_else(refused)?;
    if rest.len() <= 32 {
        return Err(refused());
    }
    Ok(rest[..rest.len() - 32].to_vec())
}

const HANDLE_DOMAIN: &[u8] = b"f1r3fly/rev-stack/validator-handle/v1";

pub fn validator_handle(validator_pk: &[u8]) -> Par {
    let mut id = HANDLE_DOMAIN.to_vec();
    id.extend_from_slice(validator_pk);
    RhoName::create_par(GPrivate { id })
}

pub fn handle_key(handle: &Par) -> Result<Vec<u8>, String> {
    let refused = || "Unknown validator handle".to_string();
    let id = RhoName::unapply(handle).ok_or_else(refused)?.id;
    let pk = id.strip_prefix(HANDLE_DOMAIN).ok_or_else(refused)?;
    if pk.is_empty() {
        return Err(refused());
    }
    Ok(pk.to_vec())
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 17; step 5): the call reads the
// close hold of its runtime, which is present only while the close runs (S7b). It was:
// pub fn handle(
//     store: Option<RhoHotStore>,
//     command: &str,
//     arg: &Par,
//     authority: &[WalletOwner],
//     random_state: &[u8],
// ) -> Option<Par> {
pub fn handle(
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 24, REV natives in native replay;
    // step 5): native replay gives the session's cell view. It was:
    // store: Option<RhoHotStore>,
    store: Option<Arc<dyn CellStore>>,
    command: &str,
    arg: &Par,
    authority: &[WalletOwner],
    random_state: &[u8],
    close_holds: Option<&dyn CloseHolds>,
) -> Option<Par> {
    let cells = || -> Result<Arc<dyn CellStore>, String> {
        let store = store
            .clone()
            .ok_or_else(|| "native REV layer unavailable".to_string())?;
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 24, REV natives in native
        // replay; step 5): the store is already a `CellStore`. It was:
        // Ok(Arc::new(HotStoreCells(store)))
        Ok(store)
    };
    let result = match command {
        "bond" => tuple(arg, 2).and_then(|t| {
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 4).
            // It was:
            // let pk = RhoDeployerId::unapply(&t[0])
            let pk = RhoSingleCustodyId::unapply(&t[0])
                .ok_or_else(|| "the bonder must be the deployer's own deployer id".to_string())?;
            let bonder = WalletOwner::from_deployer_id(&pk).map_err(|e| e.to_string())?;
            if !admissible(&bonder, authority) {
                return Err("the bonder must hold the enclosing seal".to_string());
            }
            let amount = positive(&t[1])?;
            let cells = cells()?;
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 17; step 5): the bond
            // keeps `kept(from)` on both paths. With the journal closed it kept 0, so stored
            // code that the close fires could bond REV that the close draws (S7b). It was:
            // if journal_open(cells.as_ref()) {
            //     let from = WalletOwner::from_deployer_id(&pk).map_err(|e| e.to_string())?;
            //     let stacks = RevStacks::new(cells.clone());
            //     let balance = stacks.balance(&from).map_err(|e| e.to_string())?;
            //     let held = reservation(cells.as_ref(), &from)
            //         .map_err(|e| e.to_string())?
            //         .held;
            //     return journaled_transfer(
            //         cells.as_ref(),
            //         balance,
            //         held,
            //         JournalEntry::transfer(from, bond_owner(&pk), amount),
            //     )
            //     .map(|_| bond_receipt(&pk, random_state))
            //     .map_err(funds_error);
            // }
            // bond(cells, &pk, amount)
            //     .map(|_| bond_receipt(&pk, random_state))
            //     .map_err(funds_error)
            let stacks = RevStacks::new(cells.clone());
            let held = kept(&stacks, &bonder, close_holds).map_err(|e| e.to_string())?;
            if journal_open(cells.as_ref()) {
                let balance = stacks.balance(&bonder).map_err(|e| e.to_string())?;
                return journaled_transfer(
                    cells.as_ref(),
                    balance,
                    held,
                    JournalEntry::transfer(bonder, bond_owner(&pk), amount),
                )
                .map(|_| bond_receipt(&pk, random_state))
                .map_err(funds_error);
            }
            stacks
                .transfer_keeping(&bonder, &bond_owner(&pk), amount, held)
                .map(|_| bond_receipt(&pk, random_state))
                .map_err(funds_error)
        }),
        "handle" => {
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 4).
            // It was:
            // let pk = RhoDeployerId::unapply(arg)
            let pk = RhoSingleCustodyId::unapply(arg)
                .ok_or_else(|| "expected the validator's deployer id".to_string());
            pk.and_then(|pk| {
                let validator = WalletOwner::from_deployer_id(&pk).map_err(|e| e.to_string())?;
                if !admissible(&validator, authority) {
                    return Err("the validator must hold the enclosing seal".to_string());
                }
                Ok(validator_handle(&pk))
            })
        }
        "balance" => bytes(arg).and_then(|pk| {
            bond_balance(cells()?, &pk)
                // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3):
                // the reply is a `BigInt`. It was:
                // .map(|b| RhoNumber::create_par(b as i64))
                .map(amount_par)
                .map_err(|e| e.to_string())
        }),
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the user
        // commands of the delegation escrows (`delegate`, `delegatorHandle`,
        // `delegationBalance`) are on `rho:rev:bond`, with the bond's close hold. It was:
        // _ => return None,
        _ => {
            return super::delegation::handle(
                store,
                command,
                arg,
                authority,
                random_state,
                close_holds,
            )
        }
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
/// F6): `handle` with the stored bytes of a bond (S1a N1-N3). The bond first pays one produce
/// introduction for each datum of `written(move)`. When the owner of the call's region cannot
/// pay (R8), the bond writes nothing and the reply is a refusal.
pub async fn handle_metered(
    store: Option<Arc<dyn CellStore>>,
    meter: &dyn NativeStoreMeter,
    command: &str,
    arg: &Par,
    authority: &[WalletOwner],
    random_state: &[u8],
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
            authority,
            random_state,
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
            "a rho:rev:bond call has close holds but no close call".to_string(),
        ));
    }
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 13, 18 and 19; PoSV6 port; S1a): a
    // delegation deposit moves REV out of the delegator's wallet, so it pays its stored bytes at
    // the call as the bond does. It was:
    // if let ("bond", Some(cells)) = (command, store.as_ref()) {
    if let ("bond" | "delegate", Some(cells)) = (command, store.as_ref()) {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close
        // order): the dry run gives its reply (C2-1). After `handle(..)`, it was:
        // .as_ref()
        // .is_some_and(succeeded)
        let charge = charge_move(cells, meter, |overlay| {
            handle(
                Some(overlay),
                command,
                arg,
                authority,
                random_state,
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
        authority,
        random_state,
        close_holds,
    ))
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order):
/// `handle` as one sequential async step driver, the same code in play and replay (R3-1). A bond or
/// a delegation deposit first runs alone on the close's pre-state: if that dry run refuses, the
/// call ends with the dry run's reply and takes no step (C2-1, Rule A). Otherwise it pays the
/// charge of `move_charge` inside its first accepted write, before the write and only when it
/// accepts (T8, C2-6), and a call that succeeds with the charge still pending is an invariant
/// violation. A command that takes no step runs `handle`.
// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): Rule
// A and C2-6. The doc comment's second sentence was: "A bond pays the charge of `move_charge`
// inside its spend, before the spend writes and only when it accepts (T8)."
async fn handle_close(
    store: Option<Arc<dyn CellStore>>,
    meter: &dyn NativeStoreMeter,
    command: &str,
    arg: &Par,
    authority: &[WalletOwner],
    random_state: &[u8],
    close_holds: Option<&dyn CloseHolds>,
) -> Result<Option<Par>, InterpreterError> {
    let Some(cells) = store.clone() else {
        return Ok(handle(
            None,
            command,
            arg,
            authority,
            random_state,
            close_holds,
        ));
    };
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order):
    // the dry run gives its reply (C2-1). After `handle(..)`, it was:
    // .as_ref()
    // .is_some_and(succeeded)
    let charge = match command {
        "bond" | "delegate" => move_charge(&cells, meter, |overlay| {
            handle(
                Some(overlay),
                command,
                arg,
                authority,
                random_state,
                close_holds,
            )
        })?,
        _ => MoveCharge::Free,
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
        "bond" => {
            async {
                let t = tuple(arg, 2)?;
                let pk = RhoSingleCustodyId::unapply(&t[0]).ok_or_else(|| {
                    "the bonder must be the deployer's own deployer id".to_string()
                })?;
                let bonder = WalletOwner::from_deployer_id(&pk).map_err(|e| e.to_string())?;
                if !admissible(&bonder, authority) {
                    return Err(Stop::from("the bonder must hold the enclosing seal"));
                }
                let amount = positive(&t[1])?;
                let held = kept(steps.stacks(), &bonder, close_holds).map_err(|e| e.to_string())?;
                if journal_open(steps.cells()) {
                    let balance = steps.balance(&bonder).await?.map_err(|e| e.to_string())?;
                    return journaled_transfer(
                        steps.cells(),
                        balance,
                        held,
                        JournalEntry::transfer(bonder, bond_owner(&pk), amount),
                    )
                    .map(|_| bond_receipt(&pk, random_state))
                    .map_err(|e| Stop::from(funds_error(e)));
                }
                steps
                    .transfer_keeping(&bonder, &bond_owner(&pk), amount, held)
                    .await?
                    .map(|_| bond_receipt(&pk, random_state))
                    .map_err(|e| Stop::from(funds_error(e)))
            }
            .await
        }
        "balance" => {
            async {
                let pk = bytes(arg)?;
                let balance = steps
                    .balance(&bond_owner(&pk))
                    .await?
                    .map_err(|e| e.to_string())?;
                Ok::<Par, Stop>(amount_par(balance))
            }
            .await
        }
        "handle" => {
            return Ok(handle(
                store,
                command,
                arg,
                authority,
                random_state,
                close_holds,
            ))
        }
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close
        // order): an escrow command that succeeds passes the end-of-call check of C2-6. It was:
        // _ => {
        //     return super::delegation::handle_close(
        //         &steps,
        //         store,
        //         command,
        //         arg,
        //         authority,
        //         random_state,
        //         close_holds,
        //     )
        //     .await
        // }
        _ => {
            let reply = super::delegation::handle_close(
                &steps,
                store,
                command,
                arg,
                authority,
                random_state,
                close_holds,
            )
            .await?;
            return match reply.as_ref().is_some_and(succeeded) {
                true => steps.paid().map(|()| reply),
                false => Ok(reply),
            };
        }
    };
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): a
    // call that succeeds passes the end-of-call check of C2-6. It was:
    // answer(result)
    answer(result.and_then(|value| steps.paid().map(|()| value).map_err(Stop::Abort)))
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the async
/// form of `admin_handle`. In the close, the admin natives run through their step driver, the
/// same code in play and replay (R3-1, C3). Outside the close, it is `admin_handle`.
pub async fn admin_handle_async(
    store: Option<Arc<dyn CellStore>>,
    command: &str,
    arg: &Par,
) -> Result<Option<Par>, InterpreterError> {
    let cells = match (close_call_active(), store.clone()) {
        (true, Some(cells)) => cells,
        _ => return Ok(admin_handle(store, command, arg)),
    };
    let steps = match CloseSteps::new(RevStacks::new(cells), None, MoveCharge::Free) {
        Ok(steps) => steps,
        Err(stop) => return answer(Err(stop)),
    };
    let result = match command {
        "release" => {
            async {
                let t = tuple(arg, 2)?;
                let pk = bytes(&t[0])?;
                let amount = positive(&t[1])?;
                let to = WalletOwner::from_deployer_id(&pk).map_err(funds_error)?;
                steps
                    .transfer_keeping(&bond_owner(&pk), &to, amount, RevAmount::ZERO)
                    .await?
                    .map(|_| Par::default())
                    .map_err(|e| Stop::from(funds_error(e)))
            }
            .await
        }
        "slash" => {
            async {
                let pk = bytes(arg)?;
                let owner = bond_owner(&pk);
                let held = steps.balance(&owner).await?.map_err(|e| e.to_string())?;
                if !held.is_zero() {
                    steps
                        .transfer_keeping(&owner, &compute_wallet_owner(), held, RevAmount::ZERO)
                        .await?
                        .map_err(|e| e.to_string())?;
                }
                Ok::<Par, Stop>(amount_par(held))
            }
            .await
        }
        "receipt" | "handleKey" | "handleOf" => return Ok(admin_handle(store, command, arg)),
        _ => return super::delegation::admin_handle_close(&steps, store, command, arg).await,
    };
    answer(result)
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the delegation
// natives (delegation.rs) parse their arguments as the bond does. It was:
// fn tuple(arg: &Par, n: usize) -> Result<Vec<Par>, String> {
pub(super) fn tuple(arg: &Par, n: usize) -> Result<Vec<Par>, String> {
    match single_expr(arg).and_then(|e| e.expr_instance) {
        Some(ExprInstance::ETupleBody(t)) if t.ps.len() == n => Ok(t.ps),
        _ => Err(format!("expected a tuple of {n}")),
    }
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the delegation
// natives (delegation.rs) parse their arguments as the bond does. It was:
// fn bytes(par: &Par) -> Result<Vec<u8>, String> {
pub(super) fn bytes(par: &Par) -> Result<Vec<u8>, String> {
    RhoByteArray::unapply(par).ok_or_else(|| "expected a public key as bytes".to_string())
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the delegation
// natives (delegation.rs) parse their arguments as the bond does. It was:
// fn positive(par: &Par) -> Result<RevAmount, String> {
pub(super) fn positive(par: &Par) -> Result<RevAmount, String> {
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

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the delegation
// natives (delegation.rs) answer a shortfall as the bond does. It was:
// fn funds_error(e: RevStackError) -> String {
pub(super) fn funds_error(e: RevStackError) -> String {
    match e {
        RevStackError::InsufficientFunds { .. } => "Insufficient funds".to_string(),
        other => other.to_string(),
    }
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 24, REV natives in native replay;
// step 5): native replay gives the session's cell view. It was:
// pub fn admin_handle(store: Option<RhoHotStore>, command: &str, arg: &Par) -> Option<Par> {
pub fn admin_handle(store: Option<Arc<dyn CellStore>>, command: &str, arg: &Par) -> Option<Par> {
    let cells = || -> Result<Arc<dyn CellStore>, String> {
        let store = store
            .clone()
            .ok_or_else(|| "native REV layer unavailable".to_string())?;
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 24, REV natives in native
        // replay; step 5): the store is already a `CellStore`. It was:
        // Ok(Arc::new(HotStoreCells(store)))
        Ok(store)
    };
    let result = match command {
        "release" => tuple(arg, 2).and_then(|t| {
            let pk = bytes(&t[0])?;
            let amount = positive(&t[1])?;
            release(cells()?, &pk, amount)
                .map(|_| Par::default())
                .map_err(funds_error)
        }),
        "receipt" => receipt_key(arg).map(|pk| RhoByteArray::create_par(pk)),
        "handleKey" => handle_key(arg).map(|pk| RhoByteArray::create_par(pk)),
        "handleOf" => bytes(arg).map(|pk| validator_handle(&pk)),
        "slash" => bytes(arg).and_then(|pk| {
            slash(cells()?, &pk)
                // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3):
                // the reply is a `BigInt`. It was:
                // .map(|held| RhoNumber::create_par(held as i64))
                .map(amount_par)
                .map_err(|e| e.to_string())
        }),
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the admin
        // commands of the delegation escrows (`delegationReceipt`, `delegatorKey`,
        // `releaseDelegation`, `slashExposure`) are on `rho:rev:bondAdmin`, with no meter and no
        // close hold, as `release` and `slash`. It was:
        // _ => return None,
        _ => return super::delegation::admin_handle(store, command, arg),
    };
    Some(match result {
        Ok(value) => RhoTuple2::create_par((RhoBoolean::create_par(true), value)),
        Err(message) => RhoTuple2::create_par((
            RhoBoolean::create_par(false),
            RhoString::create_par(message),
        )),
    })
}
