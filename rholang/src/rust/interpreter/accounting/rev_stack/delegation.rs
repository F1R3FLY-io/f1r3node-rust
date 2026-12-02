//! Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the native escrow
//! accounts of stake delegation (lane J design, sections 3.1-3.5; model `DelegationEscrow`).
//! `rho:rev:bond` `delegate` moves REV from the delegator's own wallet to the escrow of the pair
//! (delegator, validator) and answers with a receipt that names the pair. Only
//! `rho:rev:bondAdmin`, which only PoS holds, moves REV out of an escrow: `releaseDelegation`
//! pays the delegator's own wallet, and `slashExposure` moves the validator's stake and the
//! delegated exposure to the compute wallet.

use std::collections::BTreeMap;
use std::sync::Arc;

use crypto::rust::hash::blake2b256::Blake2b256;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::{GPrivate, KeyValuePair, Par};
use models::rust::rholang::implicits::single_expr;

use super::bond::{bond_owner, bytes, funds_error, positive, tuple};
use super::cell::{amount_par, surface_amount};
use super::close_hold::{kept, CloseHolds};
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order)
use super::close_steps::{answer, CloseSteps, Stop};
use super::compute::compute_wallet_owner;
use super::journal::{journal_open, journaled_transfer, JournalEntry};
use super::ops::{CellStore, RevStacks};
use super::owner::WalletOwner;
use super::region::admissible;
use super::{RevAmount, RevStackError};
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order)
use crate::rust::interpreter::errors::InterpreterError;
use crate::rust::interpreter::rho_type::{
    RhoBoolean, RhoByteArray, RhoName, RhoSingleCustodyId, RhoString, RhoTuple2,
};

pub const DELEGATION_DOMAIN: &[u8] = b"f1r3fly/rev-stack/delegation/v1";
const DELEGATION_RECEIPT_DOMAIN: &[u8] = b"f1r3fly/rev-stack/delegation-receipt/v1";
const DELEGATOR_HANDLE_DOMAIN: &[u8] = b"f1r3fly/rev-stack/delegator-handle/v1";
const RECEIPT_NONCE_LENGTH: usize = 32;

fn framed(domain: &[u8], parts: &[&[u8]], tail: &[u8]) -> Vec<u8> {
    let capacity = parts.iter().fold(domain.len() + tail.len(), |size, part| {
        size + 4 + part.len()
    });
    let mut out = Vec::with_capacity(capacity);
    out.extend_from_slice(domain);
    for part in parts {
        let length = u32::try_from(part.len()).expect("a key is shorter than 4 GiB");
        out.extend_from_slice(&length.to_be_bytes());
        out.extend_from_slice(part);
    }
    out.extend_from_slice(tail);
    out
}

fn unframed(framed: &[u8]) -> Option<(&[u8], &[u8])> {
    let (length, rest) = framed.split_first_chunk::<4>()?;
    let length = usize::try_from(u32::from_be_bytes(*length)).ok()?;
    match length <= rest.len() {
        true => Some(rest.split_at(length)),
        false => None,
    }
}

pub fn delegation_owner(delegator_pk: &[u8], validator_pk: &[u8]) -> WalletOwner {
    WalletOwner::Unforgeable(Blake2b256::hash(framed(
        DELEGATION_DOMAIN,
        &[delegator_pk, validator_pk],
        &[],
    )))
}

pub fn delegation_receipt(delegator_pk: &[u8], validator_pk: &[u8], random_state: &[u8]) -> Par {
    let nonce = Blake2b256::hash(random_state.to_vec());
    RhoName::create_par(GPrivate {
        id: framed(
            DELEGATION_RECEIPT_DOMAIN,
            &[delegator_pk, validator_pk],
            &nonce,
        ),
    })
}

pub fn delegation_receipt_key(receipt: &Par) -> Result<(Vec<u8>, Vec<u8>), String> {
    let refused = || "expected a delegation receipt from rho:rev:bond".to_string();
    let id = RhoName::unapply(receipt).ok_or_else(refused)?.id;
    let rest = id
        .strip_prefix(DELEGATION_RECEIPT_DOMAIN)
        .ok_or_else(refused)?;
    let (delegator_pk, rest) = unframed(rest).ok_or_else(refused)?;
    let (validator_pk, nonce) = unframed(rest).ok_or_else(refused)?;
    match nonce.len() {
        RECEIPT_NONCE_LENGTH => Ok((delegator_pk.to_vec(), validator_pk.to_vec())),
        _ => Err(refused()),
    }
}

pub fn delegator_handle(delegator_pk: &[u8]) -> Par {
    let mut id = Vec::with_capacity(DELEGATOR_HANDLE_DOMAIN.len() + delegator_pk.len());
    id.extend_from_slice(DELEGATOR_HANDLE_DOMAIN);
    id.extend_from_slice(delegator_pk);
    RhoName::create_par(GPrivate { id })
}

pub fn delegator_key(handle: &Par) -> Result<Vec<u8>, String> {
    let refused = || "Unknown delegator handle".to_string();
    let id = RhoName::unapply(handle).ok_or_else(refused)?.id;
    match id.strip_prefix(DELEGATOR_HANDLE_DOMAIN) {
        Some(delegator_pk) if !delegator_pk.is_empty() => Ok(delegator_pk.to_vec()),
        _ => Err(refused()),
    }
}

pub fn escrow_balance(
    store: Arc<dyn CellStore>,
    delegator_pk: &[u8],
    validator_pk: &[u8],
) -> Result<RevAmount, RevStackError> {
    RevStacks::new(store).balance(&delegation_owner(delegator_pk, validator_pk))
}

pub fn release(
    store: Arc<dyn CellStore>,
    delegator_pk: &[u8],
    validator_pk: &[u8],
    amount: RevAmount,
) -> Result<RevAmount, RevStackError> {
    let to = WalletOwner::from_deployer_id(delegator_pk)?;
    RevStacks::new(store).transfer(&delegation_owner(delegator_pk, validator_pk), &to, amount)
}

pub fn slash_exposure(
    store: Arc<dyn CellStore>,
    validator_pk: &[u8],
    self_stake: RevAmount,
    exposures: &[(Vec<u8>, RevAmount)],
) -> Result<RevAmount, String> {
    let overflow = || RevStackError::Overflow.to_string();
    let mut sums = BTreeMap::<&[u8], RevAmount>::new();
    for (delegator_pk, amount) in exposures {
        let sum = sums
            .entry(delegator_pk.as_slice())
            .or_insert(RevAmount::ZERO);
        *sum = sum.checked_add(*amount).ok_or_else(overflow)?;
    }
    let stacks = RevStacks::new(store);
    let bond = bond_owner(validator_pk);
    if stacks.balance(&bond).map_err(|e| e.to_string())? < self_stake {
        return Err("the bond holds less than the validator's stake".to_string());
    }
    let mut moves = Vec::with_capacity(sums.len());
    let mut total = self_stake;
    for (delegator_pk, amount) in sums {
        if amount.is_zero() {
            continue;
        }
        let escrow = delegation_owner(delegator_pk, validator_pk);
        if stacks.balance(&escrow).map_err(|e| e.to_string())? < amount {
            return Err("the escrow of a delegator holds less than its exposure".to_string());
        }
        total = total.checked_add(amount).ok_or_else(overflow)?;
        moves.push((escrow, amount));
    }
    let compute = compute_wallet_owner();
    if !self_stake.is_zero() {
        stacks
            .transfer(&bond, &compute, self_stake)
            .map_err(|e| e.to_string())?;
    }
    for (escrow, amount) in &moves {
        stacks
            .transfer(escrow, &compute, *amount)
            .map_err(|e| e.to_string())?;
    }
    Ok(total)
}

pub fn handle(
    store: Option<Arc<dyn CellStore>>,
    command: &str,
    arg: &Par,
    authority: &[WalletOwner],
    random_state: &[u8],
    close_holds: Option<&dyn CloseHolds>,
) -> Option<Par> {
    let cells = || -> Result<Arc<dyn CellStore>, String> {
        store
            .clone()
            .ok_or_else(|| "native REV layer unavailable".to_string())
    };
    let result = match command {
        "delegate" => tuple(arg, 3).and_then(|t| {
            let delegator_pk = RhoSingleCustodyId::unapply(&t[0]).ok_or_else(|| {
                "the delegator must be the deployer's own deployer id".to_string()
            })?;
            let delegator =
                WalletOwner::from_deployer_id(&delegator_pk).map_err(|e| e.to_string())?;
            if !admissible(&delegator, authority) {
                return Err("the delegator must hold the enclosing seal".to_string());
            }
            if close_holds.is_some() {
                return Err("a delegation deposit is refused while the block closes".to_string());
            }
            let validator_pk = bytes(&t[1])?;
            let amount = positive(&t[2])?;
            let cells = cells()?;
            let stacks = RevStacks::new(cells.clone());
            let escrow = delegation_owner(&delegator_pk, &validator_pk);
            let held = kept(&stacks, &delegator, close_holds).map_err(|e| e.to_string())?;
            let receipt = || delegation_receipt(&delegator_pk, &validator_pk, random_state);
            if journal_open(cells.as_ref()) {
                let balance = stacks.balance(&delegator).map_err(|e| e.to_string())?;
                return journaled_transfer(
                    cells.as_ref(),
                    balance,
                    held,
                    JournalEntry::transfer(delegator, escrow, amount),
                )
                .map(|_| receipt())
                .map_err(funds_error);
            }
            stacks
                .transfer_keeping(&delegator, &escrow, amount, held)
                .map(|_| receipt())
                .map_err(funds_error)
        }),
        "delegatorHandle" => RhoSingleCustodyId::unapply(arg)
            .ok_or_else(|| "expected the delegator's deployer id".to_string())
            .and_then(|delegator_pk| {
                let delegator =
                    WalletOwner::from_deployer_id(&delegator_pk).map_err(|e| e.to_string())?;
                if !admissible(&delegator, authority) {
                    return Err("the delegator must hold the enclosing seal".to_string());
                }
                Ok(delegator_handle(&delegator_pk))
            }),
        "delegationBalance" => tuple(arg, 2).and_then(|t| {
            let delegator_pk = bytes(&t[0])?;
            let validator_pk = bytes(&t[1])?;
            escrow_balance(cells()?, &delegator_pk, &validator_pk)
                .map(amount_par)
                .map_err(|e| e.to_string())
        }),
        _ => return None,
    };
    Some(reply(result))
}

pub fn admin_handle(store: Option<Arc<dyn CellStore>>, command: &str, arg: &Par) -> Option<Par> {
    let outside_run = || -> Result<Arc<dyn CellStore>, String> {
        let cells = store
            .clone()
            .ok_or_else(|| "native REV layer unavailable".to_string())?;
        match journal_open(cells.as_ref()) {
            true => Err("an escrow moves only outside a deployment's run".to_string()),
            false => Ok(cells),
        }
    };
    let result = match command {
        "delegationReceipt" => delegation_receipt_key(arg).map(|(delegator_pk, validator_pk)| {
            RhoTuple2::create_par((
                RhoByteArray::create_par(delegator_pk),
                RhoByteArray::create_par(validator_pk),
            ))
        }),
        "delegatorKey" => delegator_key(arg).map(RhoByteArray::create_par),
        "releaseDelegation" => outside_run().and_then(|cells| {
            let t = tuple(arg, 3)?;
            let delegator_pk = bytes(&t[0])?;
            let validator_pk = bytes(&t[1])?;
            let amount = positive(&t[2])?;
            release(cells, &delegator_pk, &validator_pk, amount)
                .map(|_| Par::default())
                .map_err(funds_error)
        }),
        "slashExposure" => outside_run().and_then(|cells| {
            let t = tuple(arg, 4)?;
            let validator_pk = bytes(&t[0])?;
            let self_stake = stake(&t[1])?;
            let active = exposure_map(&t[2])?;
            let pending = exposure_map(&t[3])?;
            let mut exposures = Vec::with_capacity(active.len() + pending.len());
            for pair in active.iter().chain(pending.iter()) {
                exposures.push(exposure(pair)?);
            }
            slash_exposure(cells, &validator_pk, self_stake, &exposures).map(amount_par)
        }),
        _ => return None,
    };
    Some(reply(result))
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the user
/// commands of the escrows as steps in the close (R3-1). `delegate` is refused while close holds
/// are present, before any step; a command that takes no step runs `handle`.
pub(super) async fn handle_close(
    steps: &CloseSteps<'_>,
    store: Option<Arc<dyn CellStore>>,
    command: &str,
    arg: &Par,
    authority: &[WalletOwner],
    random_state: &[u8],
    close_holds: Option<&dyn CloseHolds>,
) -> Result<Option<Par>, InterpreterError> {
    let result = match command {
        "delegate" => {
            async {
                let t = tuple(arg, 3)?;
                let delegator_pk = RhoSingleCustodyId::unapply(&t[0]).ok_or_else(|| {
                    "the delegator must be the deployer's own deployer id".to_string()
                })?;
                let delegator =
                    WalletOwner::from_deployer_id(&delegator_pk).map_err(|e| e.to_string())?;
                if !admissible(&delegator, authority) {
                    return Err(Stop::from("the delegator must hold the enclosing seal"));
                }
                if close_holds.is_some() {
                    return Err(Stop::from(
                        "a delegation deposit is refused while the block closes",
                    ));
                }
                let validator_pk = bytes(&t[1])?;
                let amount = positive(&t[2])?;
                let escrow = delegation_owner(&delegator_pk, &validator_pk);
                let held =
                    kept(steps.stacks(), &delegator, close_holds).map_err(|e| e.to_string())?;
                let receipt = || delegation_receipt(&delegator_pk, &validator_pk, random_state);
                if journal_open(steps.cells()) {
                    let balance = steps
                        .balance(&delegator)
                        .await?
                        .map_err(|e| e.to_string())?;
                    return journaled_transfer(
                        steps.cells(),
                        balance,
                        held,
                        JournalEntry::transfer(delegator, escrow, amount),
                    )
                    .map(|_| receipt())
                    .map_err(|e| Stop::from(funds_error(e)));
                }
                steps
                    .transfer_keeping(&delegator, &escrow, amount, held)
                    .await?
                    .map(|_| receipt())
                    .map_err(|e| Stop::from(funds_error(e)))
            }
            .await
        }
        "delegationBalance" => {
            async {
                let t = tuple(arg, 2)?;
                let delegator_pk = bytes(&t[0])?;
                let validator_pk = bytes(&t[1])?;
                let balance = steps
                    .balance(&delegation_owner(&delegator_pk, &validator_pk))
                    .await?
                    .map_err(|e| e.to_string())?;
                Ok::<Par, Stop>(amount_par(balance))
            }
            .await
        }
        _ => {
            return Ok(handle(
                store,
                command,
                arg,
                authority,
                random_state,
                close_holds,
            ))
        }
    };
    answer(result)
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the admin
/// commands of the escrows as steps in the close (R3-1, JP's list): `releaseDelegation` is one
/// transfer, and `slashExposure` reads the bond and each escrow before it moves (JP open item
/// 2). A command that takes no step runs `admin_handle`.
pub(super) async fn admin_handle_close(
    steps: &CloseSteps<'_>,
    store: Option<Arc<dyn CellStore>>,
    command: &str,
    arg: &Par,
) -> Result<Option<Par>, InterpreterError> {
    let outside_run = || -> Result<(), String> {
        match journal_open(steps.cells()) {
            true => Err("an escrow moves only outside a deployment's run".to_string()),
            false => Ok(()),
        }
    };
    let result = match command {
        "releaseDelegation" => {
            async {
                outside_run()?;
                let t = tuple(arg, 3)?;
                let delegator_pk = bytes(&t[0])?;
                let validator_pk = bytes(&t[1])?;
                let amount = positive(&t[2])?;
                let to = WalletOwner::from_deployer_id(&delegator_pk).map_err(funds_error)?;
                steps
                    .transfer_keeping(
                        &delegation_owner(&delegator_pk, &validator_pk),
                        &to,
                        amount,
                        RevAmount::ZERO,
                    )
                    .await?
                    .map(|_| Par::default())
                    .map_err(|e| Stop::from(funds_error(e)))
            }
            .await
        }
        "slashExposure" => {
            async {
                outside_run()?;
                let t = tuple(arg, 4)?;
                let validator_pk = bytes(&t[0])?;
                let self_stake = stake(&t[1])?;
                let active = exposure_map(&t[2])?;
                let pending = exposure_map(&t[3])?;
                let mut exposures = Vec::with_capacity(active.len() + pending.len());
                for pair in active.iter().chain(pending.iter()) {
                    exposures.push(exposure(pair)?);
                }
                slash_exposure_steps(steps, &validator_pk, self_stake, &exposures)
                    .await
                    .map(amount_par)
            }
            .await
        }
        _ => return Ok(admin_handle(store, command, arg)),
    };
    answer(result)
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order):
/// `slash_exposure` as steps: the balance read of the bond and of each escrow, then the spend and
/// the deposit of each transfer, in the order of `slash_exposure`.
async fn slash_exposure_steps(
    steps: &CloseSteps<'_>,
    validator_pk: &[u8],
    self_stake: RevAmount,
    exposures: &[(Vec<u8>, RevAmount)],
) -> Result<RevAmount, Stop> {
    let overflow = || RevStackError::Overflow.to_string();
    let mut sums = BTreeMap::<&[u8], RevAmount>::new();
    for (delegator_pk, amount) in exposures {
        let sum = sums
            .entry(delegator_pk.as_slice())
            .or_insert(RevAmount::ZERO);
        *sum = sum.checked_add(*amount).ok_or_else(overflow)?;
    }
    let bond = bond_owner(validator_pk);
    if steps.balance(&bond).await?.map_err(|e| e.to_string())? < self_stake {
        return Err(Stop::from("the bond holds less than the validator's stake"));
    }
    let mut moves = Vec::with_capacity(sums.len());
    let mut total = self_stake;
    for (delegator_pk, amount) in sums {
        if amount.is_zero() {
            continue;
        }
        let escrow = delegation_owner(delegator_pk, validator_pk);
        if steps.balance(&escrow).await?.map_err(|e| e.to_string())? < amount {
            return Err(Stop::from(
                "the escrow of a delegator holds less than its exposure",
            ));
        }
        total = total.checked_add(amount).ok_or_else(overflow)?;
        moves.push((escrow, amount));
    }
    let compute = compute_wallet_owner();
    if !self_stake.is_zero() {
        steps
            .transfer_keeping(&bond, &compute, self_stake, RevAmount::ZERO)
            .await?
            .map_err(|e| e.to_string())?;
    }
    for (escrow, amount) in &moves {
        steps
            .transfer_keeping(escrow, &compute, *amount, RevAmount::ZERO)
            .await?
            .map_err(|e| e.to_string())?;
    }
    Ok(total)
}

fn stake(par: &Par) -> Result<RevAmount, String> {
    surface_amount(par).ok_or_else(|| "expected a non-negative amount".to_string())
}

fn exposure_map(par: &Par) -> Result<Vec<KeyValuePair>, String> {
    match single_expr(par).and_then(|e| e.expr_instance) {
        Some(ExprInstance::EMapBody(map)) => Ok(map.kvs),
        _ => Err("expected a map of delegator keys to amounts".to_string()),
    }
}

fn exposure(pair: &KeyValuePair) -> Result<(Vec<u8>, RevAmount), String> {
    match (&pair.key, &pair.value) {
        (Some(delegator_pk), Some(amount)) => Ok((bytes(delegator_pk)?, stake(amount)?)),
        _ => Err("expected a map of delegator keys to amounts".to_string()),
    }
}

fn reply(result: Result<Par, String>) -> Par {
    match result {
        Ok(value) => RhoTuple2::create_par((RhoBoolean::create_par(true), value)),
        Err(message) => RhoTuple2::create_par((
            RhoBoolean::create_par(false),
            RhoString::create_par(message),
        )),
    }
}

#[cfg(test)]
mod tests {
    use models::rhoapi::Par;
    use proptest::prelude::*;

    use super::super::bond::{
        bond_owner, bond_receipt, handle_key, receipt_key, validator_handle, BOND_DOMAIN,
    };
    use super::super::compute::{compute_wallet_owner, COMPUTE_WALLET_DOMAIN};
    use super::*;

    const DELEGATOR: [u8; 65] = [4; 65];
    const VALIDATOR: [u8; 65] = [5; 65];

    fn first_difference(left: &[u8], right: &[u8]) -> Option<usize> {
        left.iter().zip(right.iter()).position(|(l, r)| l != r)
    }

    #[test]
    fn an_escrow_owner_is_separated_from_the_bond_and_compute_domains() {
        for domain in [BOND_DOMAIN, COMPUTE_WALLET_DOMAIN] {
            assert!(
                first_difference(DELEGATION_DOMAIN, domain).is_some(),
                "the domains differ inside both, so no input gives one preimage to both"
            );
        }
        let escrow = delegation_owner(&DELEGATOR, &VALIDATOR);
        assert_ne!(escrow, bond_owner(&VALIDATOR));
        assert_ne!(escrow, bond_owner(&DELEGATOR));
        assert_ne!(escrow, compute_wallet_owner());
        assert_ne!(escrow, delegation_owner(&VALIDATOR, &DELEGATOR));
        match &escrow {
            WalletOwner::Unforgeable(id) => assert_eq!(id.len(), 32),
            other => panic!("an escrow is an unforgeable owner, not {other:?}"),
        }
    }

    #[test]
    fn the_framing_tells_the_delegator_and_validator_keys_apart() {
        assert_ne!(delegation_owner(b"ab", b"c"), delegation_owner(b"a", b"bc"));
        assert_ne!(delegation_owner(b"abc", b""), delegation_owner(b"", b"abc"));
        for (delegator, validator) in [
            (&b"ab"[..], &b"c"[..]),
            (&b"a"[..], &b"bc"[..]),
            (&b""[..], &b"abc"[..]),
        ] {
            let receipt = delegation_receipt(delegator, validator, b"state");
            assert_eq!(
                delegation_receipt_key(&receipt),
                Ok((delegator.to_vec(), validator.to_vec()))
            );
        }
    }

    #[test]
    fn a_receipt_and_a_handle_round_trip() {
        let first = delegation_receipt(&DELEGATOR, &VALIDATOR, b"first call");
        let second = delegation_receipt(&DELEGATOR, &VALIDATOR, b"second call");
        assert_ne!(first, second, "two calls get two receipts");
        for receipt in [&first, &second] {
            assert_eq!(
                delegation_receipt_key(receipt),
                Ok((DELEGATOR.to_vec(), VALIDATOR.to_vec()))
            );
        }
        let handle = delegator_handle(&DELEGATOR);
        assert_eq!(delegator_key(&handle), Ok(DELEGATOR.to_vec()));
        assert_eq!(handle, delegator_handle(&DELEGATOR));
    }

    #[test]
    fn each_parser_refuses_the_names_of_the_other_parsers() {
        let receipt = delegation_receipt(&DELEGATOR, &VALIDATOR, b"state");
        let handle = delegator_handle(&DELEGATOR);
        let bond = bond_receipt(&VALIDATOR, b"state");
        let validator = validator_handle(&VALIDATOR);
        assert!(receipt_key(&receipt).is_err());
        assert!(handle_key(&receipt).is_err());
        assert!(delegator_key(&receipt).is_err());
        assert!(receipt_key(&handle).is_err());
        assert!(handle_key(&handle).is_err());
        assert!(delegation_receipt_key(&handle).is_err());
        assert!(delegation_receipt_key(&bond).is_err());
        assert!(delegator_key(&bond).is_err());
        assert!(delegation_receipt_key(&validator).is_err());
        assert!(delegator_key(&validator).is_err());
        assert!(delegation_receipt_key(&Par::default()).is_err());
        assert!(delegator_key(&Par::default()).is_err());
        assert!(delegator_key(&delegator_handle(&[])).is_err());
        let mut short = framed(
            DELEGATION_RECEIPT_DOMAIN,
            &[&DELEGATOR, &VALIDATOR],
            &[0; 31],
        );
        assert!(
            delegation_receipt_key(&RhoName::create_par(GPrivate { id: short.clone() })).is_err()
        );
        short.extend_from_slice(&[0; 2]);
        assert!(delegation_receipt_key(&RhoName::create_par(GPrivate { id: short })).is_err());
        let mut truncated = DELEGATION_RECEIPT_DOMAIN.to_vec();
        truncated.extend_from_slice(&66u32.to_be_bytes());
        truncated.extend_from_slice(&DELEGATOR);
        assert!(delegation_receipt_key(&RhoName::create_par(GPrivate { id: truncated })).is_err());
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]

        #[test]
        fn receipts_round_trip_and_escrows_are_injective(
            first in (prop::collection::vec(any::<u8>(), 0..70), prop::collection::vec(any::<u8>(), 0..70)),
            second in (prop::collection::vec(any::<u8>(), 0..70), prop::collection::vec(any::<u8>(), 0..70)),
            state in prop::collection::vec(any::<u8>(), 0..40),
        ) {
            let receipt = delegation_receipt(&first.0, &first.1, &state);
            prop_assert_eq!(delegation_receipt_key(&receipt), Ok(first.clone()));
            prop_assert_eq!(
                first == second,
                framed(DELEGATION_DOMAIN, &[&first.0, &first.1], &[])
                    == framed(DELEGATION_DOMAIN, &[&second.0, &second.1], &[])
            );
            prop_assert_eq!(
                first == second,
                delegation_owner(&first.0, &first.1) == delegation_owner(&second.0, &second.1)
            );
        }
    }
}
