use casper::rust::errors::CasperError;
use casper::rust::genesis::contracts::vault::Vault;
use casper::rust::genesis::genesis::Genesis;
use casper::rust::util::rholang::costacc::offered_only::PROTOCOL_6_GENESIS_REQUIRED;
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use casper::rust::v6::genesis_wallets::{
    bonds_total, genesis_supply_of, read_bond_balance, read_genesis_supply, read_legacy_bonds,
    read_wallet_balance, wallets_supply,
};
use casper::rust::v6::resource_policy::{ShardGenesisPolicy, ShardResourcePolicy, PROTOCOL_V6};
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use rholang::rust::interpreter::accounting::rev_stack::{WalletOwner, MAX_AMOUNT};
// Changed by the ca-canary merge of 2026-11-25 (row F2(a)): `RhoBigInt` served
// only the legacy balance query, which is disabled below. It was:
// use rholang::rust::interpreter::rho_type::{RhoBigInt, RhoNumber};
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the native wallet replies with a
// `BigInt` balance, so the facade read uses `RhoBigInt`, and amounts are U256. The replaced line
// was `use rholang::rust::interpreter::rho_type::RhoNumber;`.
use rholang::rust::interpreter::rho_type::RhoBigInt;
use rholang::rust::interpreter::system_processes::BlockData;
use rholang::rust::interpreter::util::vault_address::VaultAddress;
use shared::rust::u256::U256;

use crate::helper::offered_deploy::{offered_v6_policy, offered_v6_shard_policy};
use crate::util::genesis_builder::GenesisBuilder;
use crate::util::rholang::resources::mk_runtime_manager;

// Changed by the ca-canary merge of 2026-11-25 (row F2(a)): a protocol-6
// genesis holds the composite policy, these caps with the offered schedule.
// It was:
// fn policy() -> ShardResourcePolicy {
//     ShardResourcePolicy {
//         block_records: 16,
//         block_record_bytes: 1 << 20,
//         max_envelopes: 32,
//         demand_cap: 500_000,
//         ..ShardResourcePolicy::default()
//     }
// }
fn policy() -> ShardGenesisPolicy {
    ShardGenesisPolicy {
        caps: ShardResourcePolicy {
            block_records: 16,
            block_record_bytes: 1 << 20,
            max_envelopes: 32,
            demand_cap: 500_000,
            ..ShardResourcePolicy::default()
        },
        schedule: offered_v6_policy(),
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

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3): checked U256 arithmetic for the
// amount assertions.
fn rev(amount: u64) -> U256 { U256::from_u64(amount) }

fn plus(left: U256, right: U256) -> U256 {
    left.checked_add(right).expect("the sum is within range")
}

fn total<I: IntoIterator<Item = U256>>(amounts: I) -> U256 {
    amounts.into_iter().fold(U256::ZERO, plus)
}

// Changed by the ca-canary merge of 2026-11-25 (row F2(a)): the legacy
// balance query served only the legacy genesis test, which now asserts that a
// legacy genesis is refused (DR-134). It was:
// const LEGACY_BALANCE_QUERY: &str = r#"
// new ret, rl(`rho:registry:lookup`), svCh, vaultCh, balanceCh in {
//   rl!(`rho:vault:system`, *svCh) |
//   for (@(_, SystemVault) <- svCh) {
//     @SystemVault!("findOrCreate", "__ADDRESS__", *vaultCh) |
//     for (@(true, vault) <- vaultCh) {
//       @vault!("balance", *balanceCh) |
//       for (@balance <- balanceCh) { ret!(balance) }
//     }
//   }
// }
// "#;
//
// async fn legacy_vault_balance(
//     rm: &RuntimeManager,
//     state: &models::rust::block::state_hash::StateHash,
//     address: &str,
// ) -> String {
//     let (result, _) = rm
//         .play_exploratory_deploy(
//             LEGACY_BALANCE_QUERY.replace("__ADDRESS__", address),
//             state,
//             None,
//             Vec::new(),
//         )
//         .await
//         .expect("the legacy balance query runs");
//     let par = result
//         .first()
//         .unwrap_or_else(|| panic!("no result for {address}"));
//     RhoBigInt::unapply(par)
//         .map(|n| n.to_string())
//         .or_else(|| RhoNumber::unapply(par).map(|n| n.to_string()))
//         .unwrap_or_else(|| panic!("not a number: {result:?}"))
// }

const FACADE_BALANCE_QUERY: &str = r#"
new ret, rl(`rho:registry:lookup`), svCh in {
  rl!(`rho:vault:system`, *svCh) |
  for (@(_, SystemVault) <- svCh) { @SystemVault!("balance", "__ADDRESS__", *ret) }
}
"#;

// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6): DR-134 deleted the legacy
// exploratory deploy, so the query is the strict read on a runtime of the shard
// (`crate::v6::v6_explore`), and the native wallet replies with a `BigInt` balance. It was:
// async fn facade_balance(
//     rm: &RuntimeManager,
//     state: &models::rust::block::state_hash::StateHash,
//     address: &str,
// ) -> i64 {
//     let (result, _) = rm
//         .play_exploratory_deploy(
//             FACADE_BALANCE_QUERY.replace("__ADDRESS__", address),
//             state,
//             None,
//             Vec::new(),
//         )
//         .await
//         .expect("the facade balance query runs");
//     let (ok, value) = rholang::rust::interpreter::rho_type::RhoTuple2::unapply(&result[0]).unwrap();
//     assert_eq!(
//         rholang::rust::interpreter::rho_type::RhoBoolean::unapply(&ok),
//         Some(true)
//     );
//     RhoNumber::unapply(&value).expect("a balance")
// }
async fn facade_balance(
    rm: &RuntimeManager,
    state: &models::rust::block::state_hash::StateHash,
    address: &str,
) -> num_bigint::BigInt {
    let result = crate::v6::v6_explore(
        rm,
        FACADE_BALANCE_QUERY.replace("__ADDRESS__", address),
        state,
    )
    .await;
    let (ok, value) = rholang::rust::interpreter::rho_type::RhoTuple2::unapply(&result[0]).unwrap();
    assert_eq!(
        rholang::rust::interpreter::rho_type::RhoBoolean::unapply(&ok),
        Some(true)
    );
    RhoBigInt::unapply(&value).expect("a balance")
}

#[tokio::test]
async fn a_v6_genesis_holds_wallets_txt_on_native_stacks() {
    let rm = runtime_manager().await;
    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, P2-03): the shard runs protocol
    // 6, so the read runtime registers `rho:rev:wallet`, which the vault facade calls.
    rm.set_protocol_v6(true);
    let (alice, bob, carol) = (fresh_vault(1_000), fresh_vault(250), fresh_vault(0));
    let duplicate = Vault {
        initial_balance: 5.into(),
        ..alice.clone()
    };
    let vaults: Vec<Vault> = (0..230)
        .map(|i| fresh_vault(i + 1))
        .chain([alice.clone(), bob.clone(), carol.clone(), duplicate])
        .collect();
    let genesis = parameters(PROTOCOL_V6, vaults.clone());
    let block = Genesis::create_genesis_block_with_policy(&rm, &genesis, Some(&policy()))
        .await
        .expect("a protocol 6 genesis builds");
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 4): a body entry reports
    // failure through `is_failed()`, amounts are U256, and the sums are checked. The replaced
    // lines were `assert!(block.body.deploys.iter().all(|d| !d.is_failed));`,
    // `let expected: u64 = vaults`, `.iter()`,
    // `.map(|v| u64::try_from(v.initial_balance.as_bigint()).unwrap())`, `.sum();`,
    // `assert!(bonds > 0);`, `expected + bonds` (twice),
    // `assert_eq!(read_legacy_bonds(&rm, post).await.unwrap(), 0);` and
    // `u64::try_from(v.stake.as_bigint()).unwrap()`.
    assert!(block.body.deploys.iter().all(|d| !d.is_failed()));
    let post = &block.body.state.post_state_hash;

    let expected = total(vaults.iter().map(|v| U256::from(v.initial_balance.clone())));
    assert_eq!(wallets_supply(&vaults).unwrap(), expected);
    let bonds = bonds_total(&genesis.proof_of_stake).unwrap();
    assert!(!bonds.is_zero());
    assert_eq!(
        genesis_supply_of(&vaults, &genesis.proof_of_stake).unwrap(),
        plus(expected, bonds)
    );
    assert_eq!(
        read_genesis_supply(&rm, post).await.unwrap(),
        plus(expected, bonds)
    );
    assert_eq!(read_legacy_bonds(&rm, post).await.unwrap(), U256::ZERO);
    for v in &genesis.proof_of_stake.validators {
        assert_eq!(
            read_bond_balance(&rm, post, &v.pk.bytes).await.unwrap(),
            U256::from(v.stake.clone())
        );
    }

    let owner = |v: &Vault| WalletOwner::from_vault_address(v.vault_address.clone());
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 4): amounts are U256, the
    // sum is checked, the facade replies with a `BigInt`, and a protocol-6 genesis replays its
    // body entries. The replaced lines were `1_005`, `250`, `0`, `let mut held = 0;`,
    // `held += read_wallet_balance(&rm, post, &owner(v)).await.unwrap();`,
    // `assert_eq!(held + 1_005 + 250, expected);`, `held` in the facade loop and
    // `.replay_compute_state(`.
    assert_eq!(
        read_wallet_balance(&rm, post, &owner(&alice))
            .await
            .unwrap(),
        rev(1_005)
    );
    assert_eq!(
        read_wallet_balance(&rm, post, &owner(&bob)).await.unwrap(),
        rev(250)
    );
    assert_eq!(
        read_wallet_balance(&rm, post, &owner(&carol))
            .await
            .unwrap(),
        U256::ZERO
    );
    let mut held = U256::ZERO;
    for v in vaults.iter().take(230) {
        held = plus(
            held,
            read_wallet_balance(&rm, post, &owner(v)).await.unwrap(),
        );
    }
    assert_eq!(plus(plus(held, rev(1_005)), rev(250)), expected);

    for (v, held) in [(&alice, 1_005), (&bob, 250)] {
        assert_eq!(
            facade_balance(&rm, post, &v.vault_address.to_base58()).await,
            num_bigint::BigInt::from(held)
        );
    }

    // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
    // genesis replay runs through `replay_compute_state`, because the envelope replay retires. It
    // was:
    // sed -n '262,272p' ~/.claude/plans/ca-merge-d123-pre-apply/casper__tests__genesis__v6_genesis_wallets_spec.rs
    let replayed = rm
        .replay_compute_state(
            &block.body.state.pre_state_hash,
            casper::rust::util::proto_util::legacy_deploys(block.body.deploys.clone())
                .expect("the genesis deploys are legacy deploys"),
            Vec::new(),
            &BlockData::from_block(&block),
            None,
            true,
        )
        .await
        .expect("genesis replays");
    assert_eq!(&replayed, post);
}

// Changed by the ca-canary merge of 2026-11-25 (row F2(a)): a genesis needs the
// active protocol-6 policy (DR-134), so a legacy genesis is refused and no
// legacy state holds legacy vaults beside native stacks. It was:
// #[tokio::test]
// async fn a_legacy_genesis_mints_no_native_stacks() {
//     let rm = runtime_manager().await;
//     let alice = fresh_vault(1_000);
//     let genesis = parameters(1, vec![alice.clone()]);
//     let block = Genesis::create_genesis_block(&rm, &genesis)
//         .await
//         .expect("a legacy genesis builds");
//     let post = &block.body.state.post_state_hash;
//     assert_eq!(read_genesis_supply(&rm, post).await.unwrap(), 0);
//     let owner = WalletOwner::from_vault_address(alice.vault_address.clone());
//     assert_eq!(read_wallet_balance(&rm, post, &owner).await.unwrap(), 0);
//     assert_eq!(
//         legacy_vault_balance(&rm, post, &alice.vault_address.to_base58()).await,
//         "1000"
//     );
// }
#[tokio::test]
async fn a_legacy_genesis_is_refused() {
    let rm = runtime_manager().await;
    let alice = fresh_vault(1_000);
    let genesis = parameters(1, vec![alice]);
    assert!(matches!(
        Genesis::create_genesis_block(&rm, &genesis).await,
        Err(CasperError::RuntimeError(message)) if message == PROTOCOL_6_GENESIS_REQUIRED
    ));
}

#[tokio::test]
async fn a_v6_genesis_refuses_a_supply_beyond_the_largest_amount() {
    let rm = runtime_manager().await;
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the largest amount is
    // 2^256-1, the bound of a token amount, so no wallets.txt balance can pass it; two balances
    // whose sum passes it still make the genesis fail. The replaced lines were:
    // let too_big = parameters(PROTOCOL_V6, vec![fresh_vault(MAX_AMOUNT as u128 + 1)]);
    // assert!(
    //     Genesis::create_genesis_block_with_policy(&rm, &too_big, Some(&policy()))
    //         .await
    //         .is_err()
    // );
    // let overflow = parameters(PROTOCOL_V6, vec![
    //     fresh_vault(MAX_AMOUNT as u128),
    //     fresh_vault(1),
    // ]);
    let beyond = num_bigint::BigInt::from(MAX_AMOUNT) + 1;
    assert!(shared::rust::token_amount::TokenAmount::new(beyond).is_err());
    let largest = Vault {
        initial_balance: shared::rust::token_amount::TokenAmount::from(MAX_AMOUNT),
        ..fresh_vault(0)
    };
    let overflow = parameters(PROTOCOL_V6, vec![largest, fresh_vault(1)]);
    assert!(
        Genesis::create_genesis_block_with_policy(&rm, &overflow, Some(&policy()))
            .await
            .is_err()
    );
}

#[test]
fn only_pos_v6_binds_the_bond_admin_name_and_only_the_rev_genesis_deploys_bind_the_mint() {
    use casper::rust::genesis::contracts::standard_deploys::pos_v6_generator;

    let (_, _, mut genesis) = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
    genesis.version = PROTOCOL_V6;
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
        Some(&offered_v6_shard_policy()),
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
    assert_eq!(mints.len(), 3, "one wallet batch, the hooks and the bonds");
    assert!(!mints.contains(&&pos));
    assert!(mints.iter().all(|t| !t.contains("rho:rev:bondAdmin")));

    assert!(binding("rho:internal:registry_lookup").is_empty());
}
