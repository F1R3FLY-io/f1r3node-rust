// Added by the ca-canary merge of 2026-11-25 (DR-139 items 4 and 6; step 5, the coordinator's
// request on R10 and cli_transfer_test): a REV transfer by an elaborated v6 offered deploy, paid by
// the deploy's signer. The executor runs the signed envelope under its signer's implicit seal, so
// `rho:system:deployerId` names the signer, and the native transfer of `rho:rev:wallet` debits the
// signer's wallet. REV transfer is a legacy feature that the protocol-6 API keeps.
use std::sync::Arc;

use casper::rust::genesis::contracts::vault::Vault;
use casper::rust::genesis::genesis::Genesis;
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use casper::rust::v6::block_record::EnvelopeOutcome;
use casper::rust::v6::executor::{EnvelopeExecutor, ExecutedBlock};
use casper::rust::v6::genesis_wallets::read_wallet_balance;
use casper::rust::v6::resource_policy::PROTOCOL_V6;
use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use models::rust::block::state_hash::StateHash;
use rholang::rust::interpreter::accounting::rev_stack::{
    wallet_channel_id, TokenKind, WalletOwner,
};
use rholang::rust::interpreter::system_processes::BlockData;
use rholang::rust::interpreter::util::vault_address::VaultAddress;
use shared::rust::u256::U256;

use crate::helper::offered_deploy::offered_v6_shard_policy;
use crate::util::genesis_builder::GenesisBuilder;
use crate::util::rholang::resources::mk_runtime_manager;

const FUNDS: u64 = 100_000_000;
const LIMIT: u64 = 1_000_000;
const AMOUNT: u64 = 7_000_000;

struct Party {
    sk: PrivateKey,
    pk: PublicKey,
    owner: WalletOwner,
    address: String,
}

fn party() -> Party {
    let (sk, pk): (PrivateKey, PublicKey) = Secp256k1.new_key_pair();
    let owner = WalletOwner::from_public_key(&pk).expect("a secp256k1 key names a wallet");
    let address = VaultAddress::from_public_key(&pk)
        .expect("a secp256k1 key has a vault address")
        .to_base58();
    Party {
        sk,
        pk,
        owner,
        address,
    }
}

async fn shard(funded: &Party) -> (Arc<RuntimeManager>, StateHash) {
    let rm = mk_runtime_manager(
        "v6-offered-transfer",
        Some(Genesis::default_mergeable_tags_arc()),
    )
    .await;
    rm.set_protocol_v6(true);
    let (_, _, mut genesis) = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
    genesis.version = PROTOCOL_V6;
    genesis.vaults = vec![Vault {
        vault_address: VaultAddress::from_public_key(&funded.pk)
            .expect("a secp256k1 key has a vault address"),
        initial_balance: shared::rust::token_amount::TokenAmount::new(FUNDS.into())
            .expect("a genesis balance is a token amount"),
    }];
    let block =
        Genesis::create_genesis_block_with_policy(&rm, &genesis, Some(&offered_v6_shard_policy()))
            .await
            .expect("the protocol-6 genesis block is built");
    (Arc::new(rm), block.body.state.post_state_hash.clone())
}

fn transfer(to: &Party, amount: u64) -> String {
    format!(
        r#"new w(`rho:rev:wallet`), deployerId(`rho:system:deployerId`), out in {{
             w!("transfer", (*deployerId, "{}", {amount}), *out)
           }}"#,
        to.address
    )
}

fn rev(amount: u64) -> U256 { U256::from_u64(amount) }

fn minus(left: U256, right: U256) -> U256 {
    left.checked_sub(right)
        .expect("the difference is not negative")
}

async fn balance(rm: &RuntimeManager, root: &StateHash, owner: &WalletOwner) -> U256 {
    read_wallet_balance(rm, root, owner)
        .await
        .expect("the wallet balance reads")
}

fn debit_of(played: &ExecutedBlock, who: &Party) -> U256 {
    played
        .settlement
        .debits
        .get(&wallet_channel_id(&who.owner))
        .copied()
        .unwrap_or(U256::ZERO)
}

#[tokio::test]
async fn an_offered_deploy_transfers_rev_from_its_signer() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&alice).await;
    let envelope = super::v6_envelope(&alice.sk, 1, &transfer(&bob, AMOUNT), LIMIT, 1);
    let deploy_id = super::v6_id(&envelope);
    let played = EnvelopeExecutor::new(rm.clone(), 2)
        .execute(&pre, vec![envelope], BlockData {
            time_stamp: 1,
            block_number: 1,
            sender: proposer.pk.clone(),
            seq_num: 1,
        })
        .await
        .expect("the block executes");

    assert_eq!(played.gate.admitted(), vec![true]);
    assert_eq!(
        played.outcomes,
        vec![EnvelopeOutcome::Completed],
        "{:?}",
        played.runs[0].failure
    );
    assert!(!played.processed[0].is_failed);

    assert_eq!(
        played.settlement.transfers.len(),
        1,
        "{:?}",
        played.settlement.transfers
    );
    let moved = &played.settlement.transfers[0];
    assert_eq!(moved.deploy_id, deploy_id);
    assert_eq!(moved.kind, TokenKind::rev());
    assert_eq!(
        moved.from.payer(),
        Some(&alice.owner),
        "the signer's wallet pays the transfer"
    );
    assert_eq!(moved.to, bob.owner);
    assert_eq!(moved.amount, rev(AMOUNT));

    let phlo_debit = debit_of(&played, &alice);
    assert!(!phlo_debit.is_zero(), "the signer also pays for its run");
    assert_eq!(
        balance(&rm, &played.settled_root, &bob.owner).await,
        rev(AMOUNT)
    );
    assert_eq!(
        balance(&rm, &played.settled_root, &alice.owner).await,
        minus(minus(rev(FUNDS), rev(AMOUNT)), phlo_debit)
    );
}
