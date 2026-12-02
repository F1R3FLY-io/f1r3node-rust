use models::rust::block::state_hash::StateHash;
use rholang::rust::interpreter::accounting::rev_stack::genesis::genesis_supply;
use rholang::rust::interpreter::accounting::rev_stack::{
    HotStoreCells, RevAmount, RevStacks, WalletOwner, MAX_AMOUNT,
};
use rholang::rust::interpreter::rho_runtime::RhoRuntime;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;

use crate::rust::errors::CasperError;
use crate::rust::genesis::contracts::vault::Vault;
use crate::rust::util::rholang::runtime_manager::RuntimeManager;

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, DR-138 item 22): a REV amount is
// a 256-bit amount, so each wallets.txt balance in dev's token range is a REV amount, and the
// supply is a checked sum that must not exceed 2^256-1. The replaced lines were
// `let mut total: RevAmount = 0;`, the conversion
// `let amount = RevAmount::try_from(vault.initial_balance.as_bigint()).ok().filter(|a| *a <= MAX_AMOUNT)`
// with its error "wallets.txt balance {} for {address} exceeds the largest REV amount
// {MAX_AMOUNT}", `if amount > 0 {` and, in `wallets_supply`,
// `Ok(genesis_lines(vaults)?.iter().map(|(_, a)| *a).sum())`.
pub fn genesis_lines(vaults: &[Vault]) -> Result<Vec<(String, RevAmount)>, CasperError> {
    let mut total = RevAmount::ZERO;
    let mut lines = Vec::with_capacity(vaults.len());
    for vault in vaults {
        let address = vault.vault_address.to_base58();
        let amount = RevAmount::from(vault.initial_balance.clone());
        total = total
            .checked_add(amount)
            .filter(|t| *t <= MAX_AMOUNT)
            .ok_or_else(|| {
                CasperError::RuntimeError(format!(
                    "the wallets.txt supply exceeds the largest REV amount {MAX_AMOUNT}"
                ))
            })?;
        if !amount.is_zero() {
            lines.push((address, amount));
        }
    }
    Ok(lines)
}

pub fn wallets_supply(vaults: &[Vault]) -> Result<RevAmount, CasperError> {
    genesis_lines(vaults)?
        .iter()
        .try_fold(RevAmount::ZERO, |total, (_, amount)| {
            total.checked_add(*amount)
        })
        .ok_or_else(|| {
            CasperError::RuntimeError(format!(
                "the wallets.txt supply exceeds the largest REV amount {MAX_AMOUNT}"
            ))
        })
}

pub async fn read_genesis_supply(
    runtime_manager: &RuntimeManager,
    state_hash: &StateHash,
) -> Result<RevAmount, CasperError> {
    let cells = cells_at(runtime_manager, state_hash).await?;
    genesis_supply(&cells).map_err(|e| CasperError::RuntimeError(e.to_string()))
}

pub async fn read_wallet_balance(
    runtime_manager: &RuntimeManager,
    state_hash: &StateHash,
    owner: &WalletOwner,
) -> Result<RevAmount, CasperError> {
    let cells = cells_at(runtime_manager, state_hash).await?;
    RevStacks::new(std::sync::Arc::new(cells))
        .balance(owner)
        .map_err(|e| CasperError::RuntimeError(e.to_string()))
}

pub async fn cells_at(
    runtime_manager: &RuntimeManager,
    state_hash: &StateHash,
) -> Result<HotStoreCells, CasperError> {
    let mut runtime = runtime_manager.spawn_runtime().await?;
    runtime
        .reset(&Blake2b256Hash::from_bytes_prost(state_hash))
        .await?;
    let store = runtime.reducer.space.hot_store().ok_or_else(|| {
        CasperError::RuntimeError("the runtime's space has no native REV layer".to_string())
    })?;
    Ok(HotStoreCells(store))
}

pub fn bonds_total(
    pos: &crate::rust::genesis::contracts::proof_of_stake::ProofOfStake,
) -> Result<RevAmount, CasperError> {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, DR-138 item 22): each stake
    // in dev's token range is a REV amount. The replaced lines were
    // `pos.validators.iter().try_fold(0 as RevAmount, |total, v| {`,
    // `RevAmount::try_from(v.stake.as_bigint())`, `.ok()` and `.and_then(|s| total.checked_add(s))`.
    pos.validators.iter().try_fold(RevAmount::ZERO, |total, v| {
        total
            .checked_add(RevAmount::from(v.stake.clone()))
            .filter(|t| *t <= MAX_AMOUNT)
            .ok_or_else(|| {
                CasperError::RuntimeError("the genesis bonds exceed the largest REV amount".into())
            })
    })
}

pub fn genesis_supply_of(
    vaults: &[Vault],
    pos: &crate::rust::genesis::contracts::proof_of_stake::ProofOfStake,
) -> Result<RevAmount, CasperError> {
    wallets_supply(vaults)?
        .checked_add(bonds_total(pos)?)
        .filter(|t| *t <= MAX_AMOUNT)
        .ok_or_else(|| {
            CasperError::RuntimeError("the genesis supply exceeds the largest REV amount".into())
        })
}

pub async fn read_legacy_bonds(
    runtime_manager: &RuntimeManager,
    state_hash: &StateHash,
) -> Result<RevAmount, CasperError> {
    let cells = cells_at(runtime_manager, state_hash).await?;
    rholang::rust::interpreter::accounting::rev_stack::genesis::legacy_bonds(&cells)
        .map_err(|e| CasperError::RuntimeError(e.to_string()))
}

pub async fn read_bond_balance(
    runtime_manager: &RuntimeManager,
    state_hash: &StateHash,
    validator_pk: &[u8],
) -> Result<RevAmount, CasperError> {
    let cells = cells_at(runtime_manager, state_hash).await?;
    rholang::rust::interpreter::accounting::rev_stack::bond::bond_balance(
        std::sync::Arc::new(cells),
        validator_pk,
    )
    .map_err(|e| CasperError::RuntimeError(e.to_string()))
}
