use std::sync::Arc;

use casper::rust::genesis::contracts::vault::Vault;
use casper::rust::genesis::genesis::Genesis;
use casper::rust::util::construct_deploy;
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use casper::rust::v6::executor::{EnvelopeExecutor, ExecutedBlock};
use casper::rust::v6::genesis_wallets::read_wallet_balance;
use casper::rust::v6::resource_policy::{ShardResourcePolicy, PROTOCOL_V7};
use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use crypto::rust::signatures::signed::Signed;
use models::rust::block::state_hash::StateHash;
use models::rust::casper::protocol::casper_message::DeployData;
use rholang::rust::interpreter::accounting::rev_stack::WalletOwner;
use rholang::rust::interpreter::system_processes::BlockData;
use rholang::rust::interpreter::util::vault_address::VaultAddress;

use crate::util::genesis_builder::GenesisBuilder;
use crate::util::rholang::resources::mk_runtime_manager;

struct Party {
    sk: PrivateKey,
    pk: PublicKey,
    owner: WalletOwner,
}

fn party() -> Party {
    let (sk, pk): (PrivateKey, PublicKey) = Secp256k1.new_key_pair();
    let owner = WalletOwner::from_public_key(&pk).unwrap();
    Party {
        sk,
        pk,
        owner,
    }
}

async fn shard(funded: &[(&Party, u128)]) -> (Arc<RuntimeManager>, StateHash) {
    let rm = mk_runtime_manager("v6-settlement", Some(Genesis::default_mergeable_tags_arc())).await;
    let (_, _, mut genesis) = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
    genesis.version = PROTOCOL_V7;
    genesis.vaults = funded
        .iter()
        .map(|(p, balance)| Vault {
            vault_address: VaultAddress::from_public_key(&p.pk).unwrap(),
            initial_balance: shared::rust::token_amount::TokenAmount::new((*balance).into())
                .unwrap(),
        })
        .collect();
    let block = Genesis::create_genesis_block_with_policy(
        &rm,
        &genesis,
        Some(&ShardResourcePolicy::default()),
    )
    .await
    .unwrap();
    (Arc::new(rm), block.body.state.post_state_hash.clone())
}

fn envelope(term: &str, ts: i64, who: &Party, limit: i64, price: i64) -> Signed<DeployData> {
    construct_deploy::source_deploy(
        term.to_string(),
        ts,
        Some(limit),
        Some(shared::rust::token_amount::TokenAmount::new((price).into()).unwrap()),
        Some(who.sk.clone()),
        None,
        Some("root".to_string()),
    )
    .unwrap()
}

fn block_data(proposer: &Party) -> BlockData {
    BlockData {
        time_stamp: 1,
        block_number: 1,
        sender: proposer.pk.clone(),
        seq_num: 1,
    }
}


async fn balance(rm: &RuntimeManager, root: &StateHash, who: &Party) -> u64 {
    read_wallet_balance(rm, root, &who.owner).await.unwrap()
}

async fn replay(
    executor: &EnvelopeExecutor,
    pre: &StateHash,
    played: &ExecutedBlock,
    data: BlockData,
) -> ExecutedBlock {
    executor
        .replay(pre, played.processed.clone(), &played.gate.entries, data)
        .await
        .expect("the block replays")
}

fn wallet(who: &Party) -> Vec<u8> {
    rholang::rust::interpreter::accounting::rev_stack::wallet_channel_id(&who.owner)
}


fn held(gap: usize, the_call: bool) -> String {
    let mut chain = String::from("t0!(Nil)");
    let mut names = vec!["t0".to_string()];
    for step in 0..gap {
        names.push(format!("t{}", step + 1));
        chain.push_str(&format!(" | for (_ <- t{step}) {{ t{}!(Nil) }}", step + 1));
    }
    let call = r#"so!("CA-33", *ack)"#;
    let receive = "for (@_ <- ack) { Nil }";
    let (first, last) = if the_call { (receive, call) } else { (call, receive) };
    format!(
        "new so(`rho:io:stdoutAck`), ack, u, {} in {{ u!(Nil) | for (_ <- u) {{ {first} }} | {chain} | for (_ <- t{gap}) {{ {last} }} }}",
        names.join(", ")
    )
}

#[derive(Debug, PartialEq)]
enum Second {
    Answer,
    Receive,
}

struct Fired {
    second: Second,
    cost: u64,
    installer_work: u64,
    installer_debit: u64,
    other_work: Vec<u64>,
    installer_balance: u64,
}

async fn fired_under_another_seal(body: &str) -> Fired {
    use models::rust::casper::protocol::casper_message::Event;

    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 10_000_000), (&bob, 10_000_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 1);
    let installed = executor
        .execute(
            &pre,
            vec![envelope(
                &format!(r#"for (_ <- @"ca-33-go") {{ {body} }}"#),
                1,
                &alice,
                100_000,
                1,
            )],
            block_data(&proposer),
        )
        .await
        .expect("the installing block executes");
    assert!(!installed.runs[0].failed);
    let root = installed.settled_root.clone();
    let before = balance(&rm, &root, &alice).await;
    let play = executor
        .execute(
            &root,
            vec![envelope(r#"@"ca-33-go"!(Nil)"#, 2, &bob, 100_000, 1)],
            block_data(&proposer),
        )
        .await
        .expect("the firing block executes");
    assert!(!play.runs[0].failed);
    let replayed = replay(&executor, &root, &play, block_data(&proposer)).await;
    assert_eq!(replayed.settled_root, play.settled_root, "post-state root");
    assert_eq!(replayed.settlement, play.settlement, "settlement");
    assert_eq!(replayed.work, play.work, "work of the seals");
    assert_eq!(
        replayed.processed[0].cost.cost,
        play.processed[0].cost.cost,
        "recorded cost"
    );

    let log = &play.runs[0].user_log;
    let last = log
        .iter()
        .rposition(|event| matches!(event, Event::Comm(_)))
        .expect("a COMM");
    let second = match &log[last - 1] {
        Event::Produce(_) => Second::Answer,
        Event::Consume(_) => Second::Receive,
        Event::Comm(_) => panic!("two COMMs with no arrival between them"),
    };
    let of = |owner: &WalletOwner| {
        play.work[0]
            .iter()
            .filter(|(surface, _)| {
                surface
                    .as_ref()
                    .is_some_and(|surface| surface.owner == owner.canonical_bytes())
            })
            .map(|(_, phlo)| *phlo)
            .sum::<u64>()
    };
    let installer_work = of(&alice.owner);
    let other_work = vec![
        of(&bob.owner),
        play.work[0]
            .iter()
            .filter(|(surface, _)| surface.is_none())
            .map(|(_, phlo)| *phlo)
            .sum(),
    ];
    let after = balance(&rm, &play.settled_root, &alice).await;
    Fired {
        second,
        cost: play.processed[0].cost.cost,
        installer_work,
        installer_debit: play
            .settlement
            .debits
            .get(&wallet(&alice))
            .copied()
            .unwrap_or(0),
        other_work,
        installer_balance: before - after,
    }
}

#[tokio::test]
async fn on_the_v6_executor_the_order_does_not_change_what_the_installer_pays() {
    for gap in [3, 6] {
        let receive = fired_under_another_seal(&held(gap, false)).await;
        let answer = fired_under_another_seal(&held(gap, true)).await;
        assert_eq!(receive.second, Second::Receive, "gap {gap}");
        assert_eq!(answer.second, Second::Answer, "gap {gap}");
        assert_eq!(receive.cost, answer.cost, "the recorded cost of the firing deploy");
        assert_eq!(
            receive.other_work, answer.other_work,
            "the work of the firing deploy and of no seal"
        );
        assert_eq!(receive.installer_work, answer.installer_work, "gap {gap}");
        assert_eq!(receive.installer_debit, answer.installer_debit, "gap {gap}");
        assert_eq!(receive.installer_balance, answer.installer_balance, "gap {gap}");
    }
}

const RECEIVE_OF_ONE_PARTY: &str = r#"for (_ <- @"ca-33-go") { for (@_ <- @"ca-33-ack") { Nil } }"#;

const CALL_FIRST: &str = r#"new so(`rho:io:stdoutAck`), t0, t1, t2, t3 in {
  so!("CA-33", "ca-33-ack") | t0!(Nil) | for (_ <- t0) { t1!(Nil) } | for (_ <- t1) { t2!(Nil) } |
  for (_ <- t2) { t3!(Nil) } | for (_ <- t3) { @"ca-33-go"!(Nil) }
}"#;

const TOGETHER: &str =
    r#"@"ca-33-go"!(Nil) | new so(`rho:io:stdoutAck`) in { so!("CA-33", "ca-33-ack") }"#;

#[tokio::test]
async fn a_receive_of_one_party_and_an_answer_called_by_another_replay_to_the_same_accounts() {
    for firing in [TOGETHER, CALL_FIRST] {
        let (alice, bob, proposer) = (party(), party(), party());
        let (rm, pre) = shard(&[(&alice, 10_000_000), (&bob, 10_000_000)]).await;
        let executor = EnvelopeExecutor::new(rm.clone(), 1);
        let installed = executor
            .execute(
                &pre,
                vec![envelope(RECEIVE_OF_ONE_PARTY, 1, &alice, 100_000, 1)],
                block_data(&proposer),
            )
            .await
            .expect("the installing block executes");
        assert!(!installed.runs[0].failed);
        let root = installed.settled_root.clone();
        let play = executor
            .execute(
                &root,
                vec![envelope(firing, 2, &bob, 100_000, 1)],
                block_data(&proposer),
            )
            .await
            .expect("the firing block executes");
        assert!(!play.runs[0].failed);
        let of = |owner: &WalletOwner| {
            play.work[0]
                .iter()
                .filter(|(surface, _)| {
                    surface
                        .as_ref()
                        .is_some_and(|surface| surface.owner == owner.canonical_bytes())
                })
                .map(|(_, phlo)| *phlo)
                .sum::<u64>()
        };
        assert!(of(&alice.owner) > 0, "the receive's party has work in the firing block");
        assert!(of(&bob.owner) > 0, "the calling party has work in the firing block");

        let replayed = replay(&executor, &root, &play, block_data(&proposer)).await;
        assert_eq!(replayed.work, play.work, "the work of each seal");
        assert_eq!(replayed.settlement, play.settlement, "settlement");
        assert_eq!(replayed.settled_root, play.settled_root, "post-state root");
        assert_eq!(
            replayed.processed[0].cost.cost,
            play.processed[0].cost.cost,
            "recorded cost"
        );
    }
}
