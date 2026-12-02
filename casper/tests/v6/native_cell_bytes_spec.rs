// Added by the ca-canary merge of 2026-11-25 (DR-139 item 18; step 5, S1a and design
// section 6, model NativeCellStorage): the stored bytes of native REV moves. A move pays one
// produce introduction for each datum that it writes, less each datum that it removes unchanged
// (N1); play and replay charge it equally (T3); two runs that deposit one amount to one wallet do
// not conflict and both pay (T7); unit contexts pay nothing (T10); a run that is not kept keeps
// its charge (T12); kept moves settle conserved (T13). The delta pin computes the bytes from
// `make_cell` and `produce_introduction_charge`, never from literal figures.
use std::collections::BTreeMap;
use std::sync::Arc;

use casper::rust::genesis::contracts::vault::Vault;
use casper::rust::genesis::genesis::Genesis;
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use casper::rust::v6::block_record::EnvelopeOutcome;
use casper::rust::v6::conservation::{check_at, KindAudit, WalletIndex};
use casper::rust::v6::executor::{EnvelopeExecutor, ExecutedBlock};
use casper::rust::v6::genesis_wallets::read_wallet_balance;
use casper::rust::v6::resource_policy::PROTOCOL_V6;
use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use models::rust::block::state_hash::StateHash;
use models::rust::casper::protocol::casper_message::BlockMessage;
use models::rust::deploy_envelope::DeployEnvelope;
use rholang::rust::interpreter::accounting::byte_accounting::produce_introduction_charge;
use rholang::rust::interpreter::accounting::rev_stack::cell::make_cell;
use rholang::rust::interpreter::accounting::rev_stack::{
    wallet_channel_id, wallet_channel_of, RevStacks, TokenKind, WalletOwner,
};
use rholang::rust::interpreter::rho_runtime::RhoRuntime;
use rholang::rust::interpreter::system_processes::BlockData;
use rholang::rust::interpreter::util::vault_address::VaultAddress;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use shared::rust::u256::U256;

use crate::helper::offered_deploy::offered_v6_shard_policy;
use crate::util::genesis_builder::GenesisBuilder;
use crate::util::rholang::resources::mk_runtime_manager;

const FUNDS: u64 = 100_000_000;
const LIMIT: u64 = 1_000_000;
const AMOUNT: u64 = 7_000_000;
const OVERDRAW: u64 = 60_000_000;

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

async fn shard(funded: &[&Party]) -> (Arc<RuntimeManager>, BlockMessage) {
    let rm = mk_runtime_manager(
        "v6-native-cell-bytes",
        Some(Genesis::default_mergeable_tags_arc()),
    )
    .await;
    rm.set_protocol_v6(true);
    let (_, _, mut genesis) = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
    genesis.version = PROTOCOL_V6;
    let mut vaults = Vec::with_capacity(funded.len());
    for who in funded {
        vaults.push(Vault {
            vault_address: VaultAddress::from_public_key(&who.pk)
                .expect("a secp256k1 key has a vault address"),
            initial_balance: shared::rust::token_amount::TokenAmount::new(FUNDS.into())
                .expect("a genesis balance is a token amount"),
        });
    }
    genesis.vaults = vaults;
    let block =
        Genesis::create_genesis_block_with_policy(&rm, &genesis, Some(&offered_v6_shard_policy()))
            .await
            .expect("the protocol-6 genesis block is built");
    (Arc::new(rm), block)
}

fn root_of(block: &BlockMessage) -> StateHash { block.body.state.post_state_hash.clone() }

fn transfers(payees: &[(&Party, u64)]) -> String {
    let mut calls = Vec::with_capacity(payees.len());
    for (to, amount) in payees {
        calls.push(format!(
            r#"w!("transfer", (*deployerId, "{}", {amount}), *out)"#,
            to.address
        ));
    }
    format!(
        "new w(`rho:rev:wallet`), deployerId(`rho:system:deployerId`), out in {{ {} }}",
        calls.join(" | ")
    )
}

fn rev(amount: u64) -> U256 { U256::from_u64(amount) }

fn plus(left: U256, right: U256) -> U256 { left.checked_add(right).expect("the sum is in range") }

fn minus(left: U256, right: U256) -> U256 {
    left.checked_sub(right)
        .expect("the difference is not negative")
}

fn block_data(proposer: &Party) -> BlockData {
    BlockData {
        time_stamp: 1,
        block_number: 1,
        sender: proposer.pk.clone(),
        seq_num: 1,
    }
}

async fn play(
    rm: &Arc<RuntimeManager>,
    pre: &StateHash,
    envelopes: Vec<DeployEnvelope>,
    proposer: &Party,
) -> ExecutedBlock {
    EnvelopeExecutor::new(Arc::clone(rm), 2)
        .execute(pre, envelopes, block_data(proposer))
        .await
        .expect("the block executes")
}

async fn balance(rm: &RuntimeManager, root: &StateHash, owner: &WalletOwner) -> U256 {
    read_wallet_balance(rm, root, owner)
        .await
        .expect("the wallet balance reads")
}

fn cell_introduction(owner: &WalletOwner, amount: U256) -> u64 {
    let channel = wallet_channel_of(owner, &TokenKind::rev());
    let cell = make_cell(&channel, amount).expect("a positive amount makes a cell");
    produce_introduction_charge(&channel, &cell.a)
        .expect("a cell has a byte charge")
        .introduction_bytes
}

fn sum(parts: &[u64]) -> u64 {
    parts
        .iter()
        .try_fold(0u64, |total, part| total.checked_add(*part))
        .expect("the byte sum is small")
}

fn charge_rows(played: &ExecutedBlock) -> BTreeMap<Vec<u8>, U256> {
    let mut rows = BTreeMap::new();
    for charge in &played.settlement.charges {
        let paid = plus(charge.comm_rev, charge.byte_rev);
        let entry = rows.entry(charge.wallet.clone()).or_insert(U256::ZERO);
        *entry = plus(*entry, paid);
    }
    rows
}

async fn split_cells(
    rm: &RuntimeManager,
    root: &StateHash,
    owner: &WalletOwner,
    amount: U256,
) -> StateHash {
    let mut runtime = rm.spawn_runtime().await.expect("a runtime spawns");
    runtime
        .reset(&Blake2b256Hash::from_bytes_prost(root))
        .await
        .expect("the runtime resets to the root");
    {
        let stacks = RevStacks::over_hot_store(
            runtime
                .reducer
                .space
                .hot_store()
                .expect("the runtime has a native REV layer"),
        );
        stacks
            .spend(owner, amount)
            .expect("the wallet covers the amount");
        stacks
            .deposit(owner, amount)
            .expect("the amount is deposited back");
    }
    runtime.create_checkpoint().await.root.to_bytes_prost()
}

async fn rev_audit(rm: &RuntimeManager, root: &StateHash, index: &WalletIndex) -> KindAudit {
    check_at(rm, root, index)
        .await
        .expect("the audit reads the state")
        .into_iter()
        .find(|audit| audit.kind == TokenKind::rev())
        .expect("REV is always audited")
}

fn completed(played: &ExecutedBlock, runs: usize) {
    assert_eq!(
        played.outcomes,
        vec![EnvelopeOutcome::Completed; runs],
        "{:?}",
        played
            .runs
            .iter()
            .map(|run| (run.failure, run.comm_phlo, run.byte_phlo))
            .collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn a_move_pays_one_introduction_for_each_cell_that_it_writes() {
    let (alice, proposer) = (party(), party());
    let (rm, genesis) = shard(&[&alice]).await;
    let one_cell = root_of(&genesis);
    let funds = balance(&rm, &one_cell, &alice.owner).await;
    let two_cells = split_cells(&rm, &one_cell, &alice.owner, rev(AMOUNT)).await;
    assert_eq!(balance(&rm, &two_cells, &alice.owner).await, funds);

    let envelope = super::v6_envelope(&alice.sk, 1, &transfers(&[(&alice, AMOUNT)]), LIMIT, 1);
    let with_cells = play(&rm, &one_cell, vec![envelope.clone()], &proposer).await;
    let without_cells = play(&rm, &two_cells, vec![envelope], &proposer).await;
    completed(&with_cells, 1);
    completed(&without_cells, 1);

    let written = sum(&[
        cell_introduction(&alice.owner, minus(funds, rev(AMOUNT))),
        cell_introduction(&alice.owner, rev(AMOUNT)),
    ]);
    assert_eq!(
        with_cells.runs[0].comm_phlo,
        without_cells.runs[0].comm_phlo
    );
    assert_eq!(
        with_cells.runs[0]
            .byte_phlo
            .checked_sub(without_cells.runs[0].byte_phlo),
        Some(written),
        "a self-transfer over one cell writes the remainder and the deposit; over the same two \
         cells it removes and puts back both, so it writes nothing new"
    );
}

#[tokio::test]
async fn play_and_replay_charge_native_cell_bytes_equally() {
    let (alice, bob, carol, proposer) = (party(), party(), party(), party());
    let (rm, genesis) = shard(&[&alice, &carol]).await;
    let pre = root_of(&genesis);
    let envelopes = vec![
        super::v6_envelope(
            &alice.sk,
            1,
            &transfers(&[(&bob, AMOUNT), (&bob, AMOUNT)]),
            LIMIT,
            1,
        ),
        super::v6_envelope(&carol.sk, 2, &transfers(&[(&bob, AMOUNT)]), LIMIT, 1),
    ];
    let played = play(&rm, &pre, envelopes, &proposer).await;
    completed(&played, 2);
    assert_eq!(
        balance(&rm, &played.settled_root, &bob.owner).await,
        rev(AMOUNT * 3)
    );

    let replayed = EnvelopeExecutor::new(Arc::clone(&rm), 2)
        .replay_recorded(
            &pre,
            played.processed.clone(),
            &played.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the block replays");
    assert_eq!(replayed.outcomes, played.outcomes);
    assert_eq!(
        replayed
            .runs
            .iter()
            .map(|run| (run.comm_phlo, run.byte_phlo))
            .collect::<Vec<_>>(),
        played
            .runs
            .iter()
            .map(|run| (run.comm_phlo, run.byte_phlo))
            .collect::<Vec<_>>()
    );
    assert_eq!(replayed.settlement, played.settlement);
    assert_eq!(replayed.settled_root, played.settled_root);
}

#[tokio::test]
async fn two_regions_depositing_one_amount_to_one_wallet_do_not_conflict() {
    let (alice, bob, carol, proposer) = (party(), party(), party(), party());
    let (rm, genesis) = shard(&[&alice, &carol]).await;
    let pre = root_of(&genesis);
    let from_alice = super::v6_envelope(&alice.sk, 1, &transfers(&[(&bob, AMOUNT)]), LIMIT, 1);
    let from_carol = super::v6_envelope(&carol.sk, 2, &transfers(&[(&bob, AMOUNT)]), LIMIT, 1);
    let alone_alice = play(&rm, &pre, vec![from_alice.clone()], &proposer).await;
    let alone_carol = play(&rm, &pre, vec![from_carol.clone()], &proposer).await;
    completed(&alone_alice, 1);
    completed(&alone_carol, 1);

    let together = play(&rm, &pre, vec![from_alice, from_carol], &proposer).await;
    completed(&together, 2);
    assert_eq!(together.merged, vec![true, true]);
    assert_eq!(
        together.runs[0].byte_phlo, alone_alice.runs[0].byte_phlo,
        "each run pays its own deposit cell"
    );
    assert_eq!(together.runs[1].byte_phlo, alone_carol.runs[0].byte_phlo);
    let deposit = cell_introduction(&bob.owner, rev(AMOUNT));
    assert!(together.runs.iter().all(|run| run.byte_phlo >= deposit));
    let rows = charge_rows(&together);
    assert!(rows.contains_key(&wallet_channel_id(&alice.owner)));
    assert!(rows.contains_key(&wallet_channel_id(&carol.owner)));
    assert_eq!(
        balance(&rm, &together.settled_root, &bob.owner).await,
        rev(AMOUNT * 2)
    );
}

#[tokio::test]
async fn unit_contexts_charge_no_native_cell_bytes() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, genesis) = shard(&[&alice]).await;
    let pre = root_of(&genesis);
    assert_eq!(
        balance(&rm, &pre, &alice.owner).await,
        rev(FUNDS),
        "the genesis mint charges its wallets nothing"
    );
    let index = WalletIndex::from_genesis(&genesis);
    let audit = rev_audit(&rm, &pre, &index).await;
    assert!(audit.conserved(), "{audit:?}");

    let envelope = super::v6_envelope(&alice.sk, 1, &transfers(&[(&bob, AMOUNT)]), LIMIT, 1);
    let played = play(&rm, &pre, vec![envelope], &proposer).await;
    completed(&played, 1);
    let settlement = &played.settlement;
    assert!(settlement.is_balanced(), "{settlement:?}");
    assert_eq!(
        settlement.debits,
        charge_rows(&played),
        "only the run's charge rows are debited: the settlement and the close write unmetered"
    );
    assert!(!settlement
        .debits
        .contains_key(&wallet_channel_id(&proposer.owner)));
    assert_eq!(
        balance(&rm, &played.settled_root, &proposer.owner).await,
        settlement.proposer_credit,
        "the proposer pays nothing for the close's own work"
    );
}

#[tokio::test]
async fn a_failed_run_keeps_its_native_cell_charge() {
    let (alice, bob, carol, proposer) = (party(), party(), party(), party());
    let (rm, genesis) = shard(&[&alice]).await;
    let pre = root_of(&genesis);
    let envelope = super::v6_envelope(
        &alice.sk,
        1,
        &transfers(&[(&bob, OVERDRAW), (&carol, OVERDRAW)]),
        LIMIT,
        1,
    );
    let played = play(&rm, &pre, vec![envelope], &proposer).await;
    assert_eq!(
        played.outcomes,
        vec![EnvelopeOutcome::Overdrawn],
        "{:?}",
        played.runs[0].failure
    );
    assert!(played.settlement.transfers.is_empty());
    assert_eq!(
        balance(&rm, &played.settled_root, &bob.owner).await,
        U256::ZERO
    );
    assert_eq!(
        balance(&rm, &played.settled_root, &carol.owner).await,
        U256::ZERO
    );

    let remainder = cell_introduction(&alice.owner, minus(rev(FUNDS), rev(OVERDRAW)));
    let moves = sum(&[
        remainder,
        cell_introduction(&bob.owner, rev(OVERDRAW)),
        remainder,
        cell_introduction(&carol.owner, rev(OVERDRAW)),
    ]);
    assert!(
        played.runs[0].byte_phlo >= moves,
        "the run paid {} for its moves' cells of {moves} bytes",
        played.runs[0].byte_phlo
    );
    let debit = played
        .settlement
        .debits
        .get(&wallet_channel_id(&alice.owner))
        .copied()
        .unwrap_or(U256::ZERO);
    assert!(
        debit >= rev(moves),
        "the charge of the moves stays: {debit:?}"
    );
    assert_eq!(
        balance(&rm, &played.settled_root, &alice.owner).await,
        minus(rev(FUNDS), debit)
    );
}

#[tokio::test]
async fn kept_transfers_settle_conserved_with_cell_bytes() {
    let (alice, bob, carol, dave, proposer) = (party(), party(), party(), party(), party());
    let (rm, genesis) = shard(&[&alice, &carol]).await;
    let pre = root_of(&genesis);
    let played = play(
        &rm,
        &pre,
        vec![
            super::v6_envelope(&alice.sk, 1, &transfers(&[(&bob, AMOUNT)]), LIMIT, 1),
            super::v6_envelope(&carol.sk, 2, &transfers(&[(&dave, AMOUNT * 2)]), LIMIT, 1),
        ],
        &proposer,
    )
    .await;
    completed(&played, 2);
    assert!(
        played.runs[0].byte_phlo
            >= sum(&[
                cell_introduction(&alice.owner, minus(rev(FUNDS), rev(AMOUNT))),
                cell_introduction(&bob.owner, rev(AMOUNT)),
            ])
    );
    assert!(
        played.runs[1].byte_phlo
            >= sum(&[
                cell_introduction(&carol.owner, minus(rev(FUNDS), rev(AMOUNT * 2))),
                cell_introduction(&dave.owner, rev(AMOUNT * 2)),
            ])
    );
    let settlement = &played.settlement;
    assert!(settlement.is_balanced(), "{settlement:?}");
    let stored = sum(&played
        .runs
        .iter()
        .map(|run| run.byte_phlo)
        .collect::<Vec<_>>());
    assert_eq!(settlement.compute_credit, rev(stored));
    assert_eq!(
        balance(&rm, &played.settled_root, &bob.owner).await,
        rev(AMOUNT)
    );
    assert_eq!(
        balance(&rm, &played.settled_root, &dave.owner).await,
        rev(AMOUNT * 2)
    );

    let mut index = WalletIndex::from_genesis(&genesis);
    index
        .observe_settlement(b"v6-native-cell-bytes", settlement)
        .expect("the settlement indexes its wallets");
    for owner in [&bob.owner, &dave.owner, &proposer.owner] {
        index.insert_owner(TokenKind::rev(), owner);
    }
    let audit = rev_audit(&rm, &played.settled_root, &index).await;
    assert!(audit.conserved(), "{audit:?}");
}
