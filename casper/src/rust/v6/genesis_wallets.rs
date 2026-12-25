use models::rust::block::state_hash::StateHash;
use rholang::rust::interpreter::accounting::rev_stack::genesis::genesis_supply;
use rholang::rust::interpreter::accounting::rev_stack::{
    HotStoreCells, RevAmount, RevStacks, WalletOwner,
};
use rholang::rust::interpreter::rho_runtime::RhoRuntime;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;

use crate::rust::errors::CasperError;
use crate::rust::genesis::contracts::vault::Vault;
use crate::rust::util::rholang::runtime_manager::RuntimeManager;

pub fn genesis_lines(vaults: &[Vault]) -> Result<Vec<(String, RevAmount)>, CasperError> {
    let mut total = RevAmount::ZERO;
    let mut lines = Vec::with_capacity(vaults.len());
    for vault in vaults {
        let address = vault.vault_address.to_base58();
        let amount =
            RevAmount::from_bigint(vault.initial_balance.as_bigint()).ok_or_else(|| {
                CasperError::RuntimeError(format!(
                    "wallets.txt balance {} for {address} exceeds the largest REV amount {}",
                    vault.initial_balance,
                    RevAmount::MAX
                ))
            })?;
        total = total.checked_add(amount).ok_or_else(|| {
            CasperError::RuntimeError(format!(
                "the wallets.txt supply exceeds the largest REV amount {}",
                RevAmount::MAX
            ))
        })?;
        if !amount.is_zero() {
            lines.push((address, amount));
        }
    }
    Ok(lines)
}

pub fn wallets_supply(vaults: &[Vault]) -> Result<RevAmount, CasperError> {
    let lines = genesis_lines(vaults)?;
    RevAmount::checked_sum(lines.iter().map(|(_, a)| *a)).ok_or_else(|| {
        CasperError::RuntimeError("the wallets.txt supply exceeds the largest REV amount".into())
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
    let mut runtime = runtime_manager.spawn_runtime(state_hash).await?;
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
    pos.validators.iter().try_fold(RevAmount::ZERO, |total, v| {
        RevAmount::from_bigint(v.stake.as_bigint())
            .and_then(|s| total.checked_add(s))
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
