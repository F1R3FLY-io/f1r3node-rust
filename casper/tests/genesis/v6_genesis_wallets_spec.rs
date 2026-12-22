use casper::rust::genesis::contracts::vault::Vault;
use casper::rust::genesis::genesis::Genesis;
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use casper::rust::v6::genesis_wallets::{
    bonds_total, genesis_supply_of, read_bond_balance, read_genesis_supply, read_legacy_bonds,
    read_wallet_balance, wallets_supply,
};
use casper::rust::v6::resource_policy::{ShardResourcePolicy, PROTOCOL_V7};
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use rholang::rust::interpreter::accounting::rev_stack::{RevAmount, WalletOwner};
use rholang::rust::interpreter::rho_type::{RhoBigInt, RhoNumber};
use rholang::rust::interpreter::system_processes::BlockData;
use rholang::rust::interpreter::util::vault_address::VaultAddress;
use shared::rust::token_amount::TokenAmount;

use crate::util::genesis_builder::GenesisBuilder;
use crate::util::rholang::resources::mk_runtime_manager;

fn policy() -> ShardResourcePolicy {
    ShardResourcePolicy {
        block_records: 16,
        block_record_bytes: 1 << 20,
        max_envelopes: 32,
        demand_cap: 500_000,
        ..ShardResourcePolicy::default()
    }
}

fn fresh_vault(initial_balance: u128) -> Vault {
    let (_, pk) = Secp256k1.new_key_pair();
    Vault {
        vault_address: VaultAddress::from_public_key(&pk).unwrap(),
        initial_balance: shared::rust::token_amount::TokenAmount::new((initial_balance).into())
            .unwrap(),
    }
}

fn token_vault(initial_balance: TokenAmount) -> Vault {
    let (_, pk) = Secp256k1.new_key_pair();
    Vault {
        vault_address: VaultAddress::from_public_key(&pk).unwrap(),
        initial_balance,
    }
}

fn parameters(version: i64, vaults: Vec<Vault>) -> Genesis {
    let (_, _, mut genesis) = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
    genesis.version = version;
    genesis.vaults = vaults;
    genesis
}

async fn runtime_manager() -> RuntimeManager {
    mk_runtime_manager(
        "v6-genesis-wallets",
        Some(Genesis::default_mergeable_tags_arc()),
    )
    .await
}

const LEGACY_BALANCE_QUERY: &str = r#"
new ret, rl(`rho:registry:lookup`), svCh, vaultCh, balanceCh in {
  rl!(`rho:vault:system`, *svCh) |
  for (@(_, SystemVault) <- svCh) {
    @SystemVault!("findOrCreate", "__ADDRESS__", *vaultCh) |
    for (@(true, vault) <- vaultCh) {
      @vault!("balance", *balanceCh) |
      for (@balance <- balanceCh) { ret!(balance) }
    }
  }
}
"#;

async fn legacy_vault_balance(
    rm: &RuntimeManager,
    state: &models::rust::block::state_hash::StateHash,
    address: &str,
) -> String {
    let (result, _) = rm
        .play_exploratory_deploy(
            LEGACY_BALANCE_QUERY.replace("__ADDRESS__", address),
            state,
            None,
            Vec::new(),
        )
        .await
        .expect("the legacy balance query runs");
    let par = result
        .first()
        .unwrap_or_else(|| panic!("no result for {address}"));
    RhoBigInt::unapply(par)
        .map(|n| n.to_string())
        .or_else(|| RhoNumber::unapply(par).map(|n| n.to_string()))
        .unwrap_or_else(|| panic!("not a number: {result:?}"))
}

const FACADE_BALANCE_QUERY: &str = r#"
new ret, rl(`rho:registry:lookup`), svCh in {
  rl!(`rho:vault:system`, *svCh) |
  for (@(_, SystemVault) <- svCh) { @SystemVault!("balance", "__ADDRESS__", *ret) }
}
"#;

async fn facade_balance(
    rm: &RuntimeManager,
    state: &models::rust::block::state_hash::StateHash,
    address: &str,
) -> i64 {
    let (result, _) = rm
        .play_exploratory_deploy(
            FACADE_BALANCE_QUERY.replace("__ADDRESS__", address),
            state,
            None,
            Vec::new(),
        )
        .await
        .expect("the facade balance query runs");
    let (ok, value) = rholang::rust::interpreter::rho_type::RhoTuple2::unapply(&result[0]).unwrap();
    assert_eq!(
        rholang::rust::interpreter::rho_type::RhoBoolean::unapply(&ok),
        Some(true)
    );
    RhoNumber::unapply(&value).expect("a balance")
}

#[tokio::test]
async fn a_v6_genesis_holds_wallets_txt_on_native_stacks() {
    let rm = runtime_manager().await;
    let (alice, bob, carol) = (fresh_vault(1_000), fresh_vault(250), fresh_vault(0));
    let duplicate = Vault {
        initial_balance: 5.into(),
        ..alice.clone()
    };
    let vaults: Vec<Vault> = (0..230)
        .map(|i| fresh_vault(i + 1))
        .chain([alice.clone(), bob.clone(), carol.clone(), duplicate])
        .collect();
    let genesis = parameters(PROTOCOL_V7, vaults.clone());
    let block = Genesis::create_genesis_block_with_policy(&rm, &genesis, Some(&policy()))
        .await
        .expect("a protocol 7 genesis builds");
    assert!(block.body.deploys.iter().all(|d| !d.is_failed));
    let post = &block.body.state.post_state_hash;

    let expected: u64 = vaults
        .iter()
        .map(|v| u64::try_from(v.initial_balance.as_bigint()).unwrap())
        .sum();
    assert_eq!(wallets_supply(&vaults).unwrap(), expected);
    let bonds = bonds_total(&genesis.proof_of_stake).unwrap();
    assert!(bonds > 0);
    let total = RevAmount::from(expected).checked_add(bonds).unwrap();
    assert_eq!(
        genesis_supply_of(&vaults, &genesis.proof_of_stake).unwrap(),
        total
    );
    assert_eq!(read_genesis_supply(&rm, post).await.unwrap(), total);
    assert_eq!(read_legacy_bonds(&rm, post).await.unwrap(), 0);
    for v in &genesis.proof_of_stake.validators {
        assert_eq!(
            read_bond_balance(&rm, post, &v.pk.bytes).await.unwrap(),
            u64::try_from(v.stake.as_bigint()).unwrap()
        );
    }

    let owner = |v: &Vault| WalletOwner::from_vault_address(v.vault_address.clone());
    assert_eq!(
        read_wallet_balance(&rm, post, &owner(&alice))
            .await
            .unwrap(),
        1_005
    );
    assert_eq!(
        read_wallet_balance(&rm, post, &owner(&bob)).await.unwrap(),
        250
    );
    assert_eq!(
        read_wallet_balance(&rm, post, &owner(&carol))
            .await
            .unwrap(),
        0
    );
    let mut held = RevAmount::from(1_005u64 + 250);
    for v in vaults.iter().take(230) {
        held = held
            .checked_add(read_wallet_balance(&rm, post, &owner(v)).await.unwrap())
            .unwrap();
    }
    assert_eq!(held, expected);

    for (v, held) in [(&alice, 1_005), (&bob, 250)] {
        assert_eq!(
            facade_balance(&rm, post, &v.vault_address.to_base58()).await,
            held
        );
    }

    let replayed = rm
        .replay_compute_state(
            &block.body.state.pre_state_hash,
            block.body.deploys.clone(),
            Vec::new(),
            &BlockData::from_block(&block),
            None,
            true,
        )
        .await
        .expect("genesis replays");
    assert_eq!(&replayed, post);
}

#[tokio::test]
async fn a_legacy_genesis_mints_no_native_stacks() {
    let rm = runtime_manager().await;
    let alice = fresh_vault(1_000);
    let genesis = parameters(1, vec![alice.clone()]);
    let block = Genesis::create_genesis_block(&rm, &genesis)
        .await
        .expect("a legacy genesis builds");
    let post = &block.body.state.post_state_hash;
    assert_eq!(read_genesis_supply(&rm, post).await.unwrap(), 0);
    let owner = WalletOwner::from_vault_address(alice.vault_address.clone());
    assert_eq!(read_wallet_balance(&rm, post, &owner).await.unwrap(), 0);
    assert_eq!(
        legacy_vault_balance(&rm, post, &alice.vault_address.to_base58()).await,
        "1000"
    );
}

#[tokio::test]
async fn a_v6_genesis_refuses_a_supply_beyond_the_largest_amount() {
    let rm = runtime_manager().await;
    let wallets_overflow = parameters(PROTOCOL_V7, vec![
        token_vault(TokenAmount::max()),
        fresh_vault(1),
    ]);
    let mut bonds_overflow = parameters(PROTOCOL_V7, vec![fresh_vault(1)]);
    for v in bonds_overflow.proof_of_stake.validators.iter_mut() {
        v.stake = TokenAmount::max();
    }
    let combined_overflow = parameters(PROTOCOL_V7, vec![token_vault(TokenAmount::max())]);
    for genesis in [&wallets_overflow, &bonds_overflow, &combined_overflow] {
        assert!(genesis_supply_of(&genesis.vaults, &genesis.proof_of_stake).is_err());
        assert!(
            Genesis::create_genesis_block_with_policy(&rm, genesis, Some(&policy()))
                .await
                .is_err()
        );
    }
}

#[tokio::test]
async fn a_v6_genesis_at_18_decimals_holds_wallets_and_bonds_past_the_signed_64_bit_bound() {
    let rm = runtime_manager().await;
    let token = 1_000_000_000_000_000_000u128;
    let alice = fresh_vault(5 * token);
    let whale = fresh_vault(u64::MAX as u128 + 7);
    let mut genesis = parameters(PROTOCOL_V7, vec![alice.clone(), whale.clone()]);
    genesis.native_token_decimals = 18;
    for v in genesis.proof_of_stake.validators.iter_mut() {
        v.stake = TokenAmount::new((5 * token).into()).unwrap();
    }
    let bonds = bonds_total(&genesis.proof_of_stake).unwrap();
    let expected = RevAmount::from(5 * token)
        .checked_add(RevAmount::from(u64::MAX as u128 + 7))
        .and_then(|w| w.checked_add(bonds))
        .unwrap();
    assert!(RevAmount::from(10 * token) > RevAmount::from(i64::MAX as u64));
    assert_eq!(
        genesis_supply_of(&genesis.vaults, &genesis.proof_of_stake).unwrap(),
        expected
    );

    let block = Genesis::create_genesis_block_with_policy(&rm, &genesis, Some(&policy()))
        .await
        .expect("a protocol 7 genesis with 18 decimals builds");
    assert!(block.body.deploys.iter().all(|d| !d.is_failed));
    let post = &block.body.state.post_state_hash;
    assert_eq!(read_genesis_supply(&rm, post).await.unwrap(), expected);
    let owner = |v: &Vault| WalletOwner::from_vault_address(v.vault_address.clone());
    assert_eq!(
        read_wallet_balance(&rm, post, &owner(&alice))
            .await
            .unwrap(),
        RevAmount::from(5 * token)
    );
    assert_eq!(
        read_wallet_balance(&rm, post, &owner(&whale))
            .await
            .unwrap(),
        RevAmount::from(u64::MAX as u128 + 7)
    );
    for v in &genesis.proof_of_stake.validators {
        assert_eq!(
            read_bond_balance(&rm, post, &v.pk.bytes).await.unwrap(),
            RevAmount::from(5 * token)
        );
    }

    let replayed = rm
        .replay_compute_state(
            &block.body.state.pre_state_hash,
            block.body.deploys.clone(),
            Vec::new(),
            &BlockData::from_block(&block),
            None,
            true,
        )
        .await
        .expect("genesis replays");
    assert_eq!(&replayed, post);

    let again = Genesis::create_genesis_block_with_policy(&rm, &genesis, Some(&policy()))
        .await
        .expect("the same genesis builds again");
    assert_eq!(&again.body.state.post_state_hash, post);
}

#[test]
fn only_pos_v6_binds_the_bond_admin_name_and_only_the_rev_genesis_deploys_bind_the_mint() {
    use casper::rust::genesis::contracts::standard_deploys::pos_v6_generator;

    let (_, _, mut genesis) = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
    genesis.version = PROTOCOL_V7;
    genesis.vaults = (0..3)
        .map(|_| Vault {
            vault_address: VaultAddress::from_public_key(&Secp256k1.new_key_pair().1).unwrap(),
            initial_balance: 1_000.into(),
        })
        .collect();
    let terms: Vec<String> = Genesis::default_blessed_terms_with_policy(
        &genesis.proof_of_stake,
        &genesis.vaults,
        genesis.supply,
        &genesis.shard_id,
        &genesis.native_token_name,
        &genesis.native_token_symbol,
        genesis.native_token_decimals,
        &genesis.fs_bundle,
        genesis.consensus_fs_snapshot_cadence,
        Some(&ShardResourcePolicy::default()),
    )
    .into_iter()
    .map(|deploy| deploy.data.term)
    .collect();
    let binding =
        |urn: &str| -> Vec<&String> { terms.iter().filter(|t| t.contains(urn)).collect() };

    let pos = pos_v6_generator(&genesis.proof_of_stake, &genesis.shard_id)
        .data
        .term;
    assert_eq!(binding("rho:rev:bondAdmin"), vec![&pos]);

    let mints = binding("rho:rev:genesis");
    assert_eq!(
        mints.len(),
        5,
        "the amount rules, the credit rules, one wallet batch, the hooks and the bonds"
    );
    assert!(mints[0].contains(r#""amounts", 256"#));
    assert!(mints[1].contains(r#""credits", "combined""#));
    assert!(!mints.contains(&&pos));
    assert!(mints.iter().all(|t| !t.contains("rho:rev:bondAdmin")));

    assert!(binding("rho:internal:registry_lookup").is_empty());
}

#[test]
fn every_genesis_deploy_has_its_own_name_seed() {
    let vaults: Vec<Vault> = (0..250).map(|_| fresh_vault(1)).collect();
    let genesis = parameters(PROTOCOL_V7, vaults);
    let policy = policy();
    let deploys = Genesis::default_blessed_terms_with_policy(
        &genesis.proof_of_stake,
        &genesis.vaults,
        genesis.supply.clone(),
        &genesis.shard_id,
        &genesis.native_token_name,
        &genesis.native_token_symbol,
        genesis.native_token_decimals,
        &genesis.fs_bundle,
        genesis.consensus_fs_snapshot_cadence,
        Some(&policy),
    );
    let mints = deploys
        .iter()
        .filter(|d| d.data.term.contains("revGenesis!(\"mint\""))
        .count();
    assert_eq!(mints, 3);
    let seeds: std::collections::HashSet<_> = deploys
        .iter()
        .map(models::rust::deploy_seed::deploy_name_seed)
        .collect();
    assert_eq!(seeds.len(), deploys.len());
}
