use std::collections::BTreeMap;
use std::sync::Arc;

use crypto::rust::hash::blake2b256::Blake2b256;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{GPrivate, GUnforgeable, ListParWithRandom, Par};
use rspace_plus_plus::rspace::internal::Datum;
use rspace_plus_plus::rspace::trace::event::Produce;

use super::amount::{amount_par, positive_amount_arg, stored_amount};
use super::bond::bond_owner;
use super::hooks::{install_genesis_hooks, HookAuthority};
use super::native::RhoHotStore;
use super::ops::{CellStore, HotStoreCells, RevStacks};
use super::owner::WalletOwner;
use super::rules::{
    install_combined_credits, install_wide_amounts, COMBINED_CREDITS, WIDE_AMOUNT_BITS,
};
use super::{AmountRules, RevAmount, RevStackError};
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
    let after = supply_after(store.as_ref(), total)?;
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
    let after = supply_after(store.as_ref(), batch)?;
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

pub fn handle(store: Option<RhoHotStore>, command: &str, arg: &Par) -> Option<Par> {
    let cells = || -> Result<Arc<dyn CellStore>, String> {
        let store = store
            .clone()
            .ok_or_else(|| "native REV layer unavailable".to_string())?;
        Ok(Arc::new(HotStoreCells(store)))
    };
    let result = match command {
        "amounts" => cells().and_then(|cells| {
            if RhoNumber::unapply(arg) != Some(WIDE_AMOUNT_BITS) {
                return Err(format!("amounts expects {WIDE_AMOUNT_BITS}"));
            }
            install_wide_amounts(cells.as_ref())
                .map(|_| Par::default())
                .map_err(|e| e.to_string())
        }),
        "credits" => cells().and_then(|cells| {
            if RhoString::unapply(arg).as_deref() != Some(COMBINED_CREDITS) {
                return Err(format!("credits expects \"{COMBINED_CREDITS}\""));
            }
            install_combined_credits(cells.as_ref())
                .map(|_| Par::default())
                .map_err(|e| e.to_string())
        }),
        "mint" => cells().and_then(|cells| {
            let lines = mint_args(arg, rules_of(cells.as_ref())?)?;
            mint(cells, &lines)
                .map(amount_par)
                .map_err(|e| e.to_string())
        }),
        "bonds" => cells().and_then(|cells| {
            let bonds = bonds_args(arg, rules_of(cells.as_ref())?)?;
            mint_bonds(cells, &bonds)
                .map(amount_par)
                .map_err(|e| e.to_string())
        }),
        "hooks" => hooks_args(arg).and_then(|authority| {
            install_genesis_hooks(cells()?.as_ref(), &authority)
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

fn mint_args(arg: &Par, rules: AmountRules) -> Result<Vec<(WalletOwner, RevAmount)>, String> {
    let usage = "mint expects a list of (revAddress, amount)";
    let items = RhoList::unapply(arg).ok_or_else(|| usage.to_string())?;
    items
        .iter()
        .map(|item| {
            let (address, amount) = RhoTuple2::unapply(item).ok_or_else(|| usage.to_string())?;
            let address = RhoString::unapply(&address).ok_or_else(|| usage.to_string())?;
            let owner = WalletOwner::from_address(&address).map_err(|e| e.to_string())?;
            let amount = positive_amount_arg(&amount, rules)
                .ok_or_else(|| "a genesis amount must be positive".to_string())?;
            Ok((owner, amount))
        })
        .collect()
}

fn bonds_args(arg: &Par, rules: AmountRules) -> Result<Vec<(Vec<u8>, RevAmount)>, String> {
    let usage = "bonds expects a list of (validatorPublicKey, stake)";
    RhoList::unapply(arg)
        .ok_or_else(|| usage.to_string())?
        .iter()
        .map(|item| {
            let (pk, stake) = RhoTuple2::unapply(item).ok_or_else(|| usage.to_string())?;
            let pk = RhoByteArray::unapply(&pk).ok_or_else(|| usage.to_string())?;
            let stake = positive_amount_arg(&stake, rules)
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

fn rules_of(store: &dyn CellStore) -> Result<AmountRules, String> {
    AmountRules::at(store).map_err(|e| e.to_string())
}

fn supply_after(store: &dyn CellStore, minted: RevAmount) -> Result<RevAmount, RevStackError> {
    let largest = AmountRules::at(store)?.largest_supply();
    genesis_supply(store)?
        .checked_add(minted)
        .filter(|supply| *supply <= largest)
        .ok_or(RevStackError::Overflow)
}

fn add(a: RevAmount, b: RevAmount) -> Result<RevAmount, RevStackError> {
    a.checked_add(b).ok_or(RevStackError::Overflow)
}

fn make_supply_datum(channel: &Par, amount: RevAmount) -> Datum<ListParWithRandom> {
    let a = ListParWithRandom {
        pars: vec![RhoTuple2::create_par((
            RhoString::create_par(SUPPLY_TAG.to_string()),
            amount_par(amount),
        ))],
        random_state: Vec::new(),
        seal: None,
    };
    let source = Produce::create(channel, &a, false);
    let size = crate::rust::interpreter::matcher::r#match::data_size(&a);
    Datum {
        a,
        persist: false,
        source,
        size,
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
    stored_amount(&amount)
}
