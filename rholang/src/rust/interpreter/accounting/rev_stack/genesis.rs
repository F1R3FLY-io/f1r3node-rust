use std::collections::BTreeMap;
use std::sync::Arc;

use crypto::rust::hash::blake2b256::Blake2b256;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{GPrivate, GUnforgeable, ListParWithRandom, Par};
use rspace_plus_plus::rspace::internal::Datum;
use rspace_plus_plus::rspace::trace::event::Produce;

use super::bond::bond_owner;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): the
// supply, the stakes and the mint lines are token amounts.
use super::cell::{amount_par, stored_amount, surface_amount};
use super::hooks::{install_genesis_hooks, HookAuthority};
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 24, REV natives in native replay;
// step 5): the store is a `CellStore`, which native replay gives as the session's cell view. It was:
// use super::native::RhoHotStore;
// use super::ops::{CellStore, HotStoreCells, RevStacks};
use super::ops::{CellStore, RevStacks};
use super::owner::WalletOwner;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It
// was:
// use super::{RevAmount, RevStackError, MAX_AMOUNT};
use super::{RevAmount, RevStackError};
use crate::rust::interpreter::rho_type::{
    RhoBoolean, RhoByteArray, RhoList, RhoNumber, RhoString, RhoTuple2,
};

pub const REV_GENESIS_URN: &str = "rho:rev:genesis";

pub const SUPPLY_CHANNEL_DOMAIN: &[u8] = b"f1r3fly/rev-stack/genesis-supply/v1";

pub const SUPPLY_TAG: &str = "supply";

pub fn is_genesis_only_urn(urn: &str) -> bool {
    urn.starts_with(REV_GENESIS_URN) || urn.starts_with(super::bond::REV_BOND_ADMIN_URN)
}

pub fn supply_channel() -> Par {
    Par::default().with_unforgeables(vec![GUnforgeable {
        unf_instance: Some(UnfInstance::GPrivateBody(GPrivate {
            id: Blake2b256::hash(SUPPLY_CHANNEL_DOMAIN.to_vec()),
        })),
    }])
}

pub fn genesis_supply(store: &dyn CellStore) -> Result<RevAmount, RevStackError> {
    let data = store.get_data(&supply_channel());
    match data.as_slice() {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3).
        // It was:
        // [] => Ok(0),
        [] => Ok(RevAmount::ZERO),
        [datum] => supply_amount(datum).ok_or_else(|| {
            RevStackError::CorruptWallet("the genesis supply datum is malformed".into())
        }),
        _ => Err(RevStackError::CorruptWallet(
            "more than one genesis supply datum".into(),
        )),
    }
}

pub const LEGACY_BONDS_CHANNEL_DOMAIN: &[u8] = b"f1r3fly/rev-stack/legacy-bonds/v1";

pub fn legacy_bonds_channel() -> Par {
    Par::default().with_unforgeables(vec![GUnforgeable {
        unf_instance: Some(UnfInstance::GPrivateBody(GPrivate {
            id: Blake2b256::hash(LEGACY_BONDS_CHANNEL_DOMAIN.to_vec()),
        })),
    }])
}

pub fn legacy_bonds(store: &dyn CellStore) -> Result<RevAmount, RevStackError> {
    let data = store.get_data(&legacy_bonds_channel());
    match data.as_slice() {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3).
        // It was:
        // [] => Ok(0),
        [] => Ok(RevAmount::ZERO),
        [datum] => supply_amount(datum).ok_or_else(|| {
            RevStackError::CorruptWallet("the legacy bond datum is malformed".into())
        }),
        _ => Err(RevStackError::CorruptWallet(
            "more than one legacy bond datum".into(),
        )),
    }
}

pub fn mint_bonds(
    store: Arc<dyn CellStore>,
    bonds: &[(Vec<u8>, RevAmount)],
) -> Result<RevAmount, RevStackError> {
    let stacks = RevStacks::new(store.clone());
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3).
    // It was:
    // let mut total: RevAmount = 0;
    // for (pk, stake) in bonds {
    //     if *stake == 0 || *stake > MAX_AMOUNT {
    //         return Err(RevStackError::InvalidAmount(*stake));
    //     }
    //     if stacks.balance(&bond_owner(pk))? > 0 {
    let mut total = RevAmount::ZERO;
    for (pk, stake) in bonds {
        if stake.is_zero() {
            return Err(RevStackError::InvalidAmount(*stake));
        }
        if !stacks.balance(&bond_owner(pk))?.is_zero() {
            return Err(RevStackError::CorruptWallet(
                "a genesis bond is already minted".into(),
            ));
        }
        total = add(total, *stake)?;
    }
    let after = add(genesis_supply(store.as_ref())?, total)?;
    for (pk, stake) in bonds {
        stacks.deposit(&bond_owner(pk), *stake)?;
        stacks.combine(&bond_owner(pk))?;
    }
    replace_amount(store.as_ref(), &supply_channel(), after)?;
    Ok(after)
}

pub fn set_legacy_bonds(store: &dyn CellStore, bonds: RevAmount) -> Result<(), RevStackError> {
    replace_amount(store, &legacy_bonds_channel(), bonds)
}

fn replace_amount(
    store: &dyn CellStore,
    channel: &Par,
    amount: RevAmount,
) -> Result<(), RevStackError> {
    let existing = store.get_data(channel).len();
    for index in (0..existing).rev() {
        store.remove_datum(channel, index as i32)?;
    }
    store.put_datum(channel, make_supply_datum(channel, amount));
    Ok(())
}

pub fn mint(
    store: Arc<dyn CellStore>,
    lines: &[(WalletOwner, RevAmount)],
) -> Result<RevAmount, RevStackError> {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3).
    // It was:
    // let mut batch: RevAmount = 0;
    // let mut per_wallet: BTreeMap<Vec<u8>, (WalletOwner, RevAmount)> = BTreeMap::new();
    // for (owner, amount) in lines {
    //     if *amount == 0 || *amount > MAX_AMOUNT {
    //         return Err(RevStackError::InvalidAmount(*amount));
    //     }
    //     batch = add(batch, *amount)?;
    //     let entry = per_wallet
    //         .entry(owner.canonical_bytes())
    //         .or_insert_with(|| (owner.clone(), 0));
    let mut batch = RevAmount::ZERO;
    let mut per_wallet: BTreeMap<Vec<u8>, (WalletOwner, RevAmount)> = BTreeMap::new();
    for (owner, amount) in lines {
        if amount.is_zero() {
            return Err(RevStackError::InvalidAmount(*amount));
        }
        batch = add(batch, *amount)?;
        let entry = per_wallet
            .entry(owner.canonical_bytes())
            .or_insert_with(|| (owner.clone(), RevAmount::ZERO));
        entry.1 = add(entry.1, *amount)?;
    }
    let before = genesis_supply(store.as_ref())?;
    let after = add(before, batch)?;
    let stacks = RevStacks::new(store.clone());
    for (owner, amount) in per_wallet.values() {
        let held = stacks.balance(owner)?;
        add(held, *amount)?;
    }
    for (owner, amount) in per_wallet.values() {
        stacks.deposit(owner, *amount)?;
        stacks.combine(owner)?;
    }
    replace_amount(store.as_ref(), &supply_channel(), after)?;
    Ok(after)
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 24, REV natives in native replay;
// step 5): native replay gives the session's cell view. It was:
// pub fn handle(store: Option<RhoHotStore>, command: &str, arg: &Par) -> Option<Par> {
pub fn handle(store: Option<Arc<dyn CellStore>>, command: &str, arg: &Par) -> Option<Par> {
    let result = match command {
        "mint" => mint_args(arg).and_then(|lines| {
            let store = store.ok_or_else(|| "native REV layer unavailable".to_string())?;
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 24, REV natives in native
            // replay; step 5): the store is already a `CellStore`. It was:
            // let cells: Arc<dyn CellStore> = Arc::new(HotStoreCells(store));
            let cells: Arc<dyn CellStore> = store;
            mint(cells, &lines)
                // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): the
                // reply is a `BigInt`. It was:
                // .map(|supply| RhoNumber::create_par(supply as i64))
                .map(amount_par)
                .map_err(|e| e.to_string())
        }),
        "bonds" => bonds_args(arg).and_then(|bonds| {
            let store = store.ok_or_else(|| "native REV layer unavailable".to_string())?;
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 24, REV natives in native
            // replay; step 5): the store is already a `CellStore`. It was:
            // let cells: Arc<dyn CellStore> = Arc::new(HotStoreCells(store));
            let cells: Arc<dyn CellStore> = store;
            mint_bonds(cells, &bonds)
                // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): the
                // reply is a `BigInt`. It was:
                // .map(|supply| RhoNumber::create_par(supply as i64))
                .map(amount_par)
                .map_err(|e| e.to_string())
        }),
        "hooks" => hooks_args(arg).and_then(|authority| {
            let store = store.ok_or_else(|| "native REV layer unavailable".to_string())?;
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 24, REV natives in native
            // replay; step 5): the store is already a `CellStore`. It was:
            // install_genesis_hooks(&HotStoreCells(store), &authority)
            install_genesis_hooks(store.as_ref(), &authority)
                .map(|_| Par::default())
                .map_err(|e| e.to_string())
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

fn mint_args(arg: &Par) -> Result<Vec<(WalletOwner, RevAmount)>, String> {
    let usage = "mint expects a list of (revAddress, amount)";
    let items = RhoList::unapply(arg).ok_or_else(|| usage.to_string())?;
    items
        .iter()
        .map(|item| {
            let (address, amount) = RhoTuple2::unapply(item).ok_or_else(|| usage.to_string())?;
            let address = RhoString::unapply(&address).ok_or_else(|| usage.to_string())?;
            let owner = WalletOwner::from_address(&address).map_err(|e| e.to_string())?;
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): an
            // amount is an `Int` or a `BigInt` (Q11). It was:
            // let amount = RhoNumber::unapply(&amount)
            //     .filter(|a| *a > 0)
            //     .ok_or_else(|| "a genesis amount must be positive".to_string())?;
            // Ok((owner, amount as RevAmount))
            let amount = surface_amount(&amount)
                .filter(|a| !a.is_zero())
                .ok_or_else(|| "a genesis amount must be positive".to_string())?;
            Ok((owner, amount))
        })
        .collect()
}

fn bonds_args(arg: &Par) -> Result<Vec<(Vec<u8>, RevAmount)>, String> {
    let usage = "bonds expects a list of (validatorPublicKey, stake)";
    RhoList::unapply(arg)
        .ok_or_else(|| usage.to_string())?
        .iter()
        .map(|item| {
            let (pk, stake) = RhoTuple2::unapply(item).ok_or_else(|| usage.to_string())?;
            let pk = RhoByteArray::unapply(&pk).ok_or_else(|| usage.to_string())?;
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): a
            // stake is an `Int` or a `BigInt` (Q11). It was:
            // let stake = RhoNumber::unapply(&stake)
            //     .filter(|s| *s > 0)
            //     .ok_or_else(|| "a genesis stake must be positive".to_string())?;
            // Ok((pk, stake as RevAmount))
            let stake = surface_amount(&stake)
                .filter(|s| !s.is_zero())
                .ok_or_else(|| "a genesis stake must be positive".to_string())?;
            Ok((pk, stake))
        })
        .collect()
}

fn hooks_args(arg: &Par) -> Result<HookAuthority, String> {
    let usage = "hooks expects (threshold, [revAddress, ...])";
    let (threshold, members) = RhoTuple2::unapply(arg).ok_or_else(|| usage.to_string())?;
    let threshold = RhoNumber::unapply(&threshold)
        .and_then(|t| u32::try_from(t).ok())
        .ok_or_else(|| usage.to_string())?;
    let members = RhoList::unapply(&members)
        .ok_or_else(|| usage.to_string())?
        .iter()
        .map(|m| {
            let address = RhoString::unapply(m).ok_or_else(|| usage.to_string())?;
            WalletOwner::from_address(&address).map_err(|e| e.to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    HookAuthority::new(members, threshold).map_err(|e| e.to_string())
}

fn add(a: RevAmount, b: RevAmount) -> Result<RevAmount, RevStackError> {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3).
    // It was:
    // a.checked_add(b)
    //     .filter(|t| *t <= MAX_AMOUNT)
    //     .ok_or(RevStackError::Overflow)
    a.checked_add(b).ok_or(RevStackError::Overflow)
}

fn make_supply_datum(channel: &Par, amount: RevAmount) -> Datum<ListParWithRandom> {
    let a = ListParWithRandom {
        pars: vec![RhoTuple2::create_par((
            RhoString::create_par(SUPPLY_TAG.to_string()),
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3).
            // It was:
            // RhoNumber::create_par(amount as i64),
            amount_par(amount),
        ))],
        random_state: Vec::new(),
        cost_authority: None,
        cost_stack: None,
    };
    let source = Produce::create(channel, &a, false);
    Datum {
        a,
        persist: false,
        source,
    }
}

fn supply_amount(datum: &Datum<ListParWithRandom>) -> Option<RevAmount> {
    if datum.persist {
        return None;
    }
    let [par] = datum.a.pars.as_slice() else {
        return None;
    };
    let (tag, amount) = RhoTuple2::unapply(par)?;
    if RhoString::unapply(&tag)?.as_str() != SUPPLY_TAG {
        return None;
    }
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3).
    // It was:
    // RhoNumber::unapply(&amount)
    //     .filter(|a| *a >= 0)
    //     .map(|a| a as RevAmount)
    stored_amount(&amount)
}
