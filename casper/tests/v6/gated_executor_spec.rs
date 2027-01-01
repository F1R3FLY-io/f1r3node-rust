use std::sync::Arc;

use casper::rust::genesis::contracts::vault::Vault;
use casper::rust::genesis::genesis::Genesis;
use casper::rust::util::construct_deploy;
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use casper::rust::v6::backend::ExecutionBackend;
use casper::rust::v6::block_record::{BlockRecord, EnvelopeOutcome};
use casper::rust::v6::executor::{BlockExecutor, EnvelopeExecutor, ExecutedBlock};
use casper::rust::v6::genesis_wallets::{
    cells_at, read_bond_balance, read_genesis_supply, read_wallet_balance,
};
use casper::rust::v6::history::{transfers, TransferKind};
use casper::rust::v6::record::ExecutionRecord;
use casper::rust::v6::resource_policy::{ShardResourcePolicy, PROTOCOL_V7};
use casper::rust::v6::settle::{audit, Boxcar};
use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use crypto::rust::signatures::signed::Signed;
use models::rust::block::state_hash::StateHash;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, Body, DeployData, F1r3flyState, Header, ProcessedDeploy,
};
use prost::bytes::Bytes;
use rholang::rust::interpreter::accounting::rev_stack::bond::bond_owner;
use rholang::rust::interpreter::accounting::rev_stack::compute::compute_wallet_owner;
use rholang::rust::interpreter::accounting::rev_stack::{RevAmount, WalletOwner};
use rholang::rust::interpreter::system_processes::BlockData;
use rholang::rust::interpreter::util::vault_address::VaultAddress;
use shared::rust::token_amount::TokenAmount;

use crate::util::genesis_builder::GenesisBuilder;
use crate::util::rholang::resources::{
    mk_runtime_manager, mk_runtime_manager_at, mk_test_rnode_store_manager_with_scope,
};
use crate::util::small;

struct Party {
    sk: PrivateKey,
    pk: PublicKey,
    owner: WalletOwner,
    address: String,
}

fn party() -> Party {
    let (sk, pk): (PrivateKey, PublicKey) = Secp256k1.new_key_pair();
    let owner = WalletOwner::from_public_key(&pk).unwrap();
    let address = VaultAddress::from_public_key(&pk).unwrap().to_base58();
    Party {
        sk,
        pk,
        owner,
        address,
    }
}

async fn shard(funded: &[(&Party, u128)]) -> (Arc<RuntimeManager>, StateHash) {
    let funded: Vec<_> = funded
        .iter()
        .map(|(p, b)| (*p, num_bigint::BigInt::from(*b)))
        .collect();
    let (rm, root, _) = shard_of(&funded).await;
    (rm, root)
}

async fn shard_of(
    funded: &[(&Party, num_bigint::BigInt)],
) -> (Arc<RuntimeManager>, StateHash, Vec<WalletOwner>) {
    let rm = mk_runtime_manager("v6-settlement", Some(Genesis::default_mergeable_tags_arc())).await;
    let (_, _, mut genesis) = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
    genesis.version = PROTOCOL_V7;
    genesis.vaults = funded
        .iter()
        .map(|(p, balance)| Vault {
            vault_address: VaultAddress::from_public_key(&p.pk).unwrap(),
            initial_balance: shared::rust::token_amount::TokenAmount::new(balance.clone()).unwrap(),
        })
        .collect();
    let block = Genesis::create_genesis_block_with_policy(
        &rm,
        &genesis,
        Some(&ShardResourcePolicy::default()),
    )
    .await
    .unwrap();
    let bonds = genesis
        .proof_of_stake
        .validators
        .iter()
        .map(|v| bond_owner(&v.pk.bytes))
        .collect();
    (
        Arc::new(rm),
        block.body.state.post_state_hash.clone(),
        bonds,
    )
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

const TWO_COMMS: &str = "new x in { x!(1) | for (_ <- x) { Nil } | x!(2) | for (_ <- x) { Nil } }";
const ONE_COMM: &str = "new y in { y!(3) | for (_ <- y) { Nil } }";

async fn balance(rm: &RuntimeManager, root: &StateHash, who: &Party) -> u64 {
    read_wallet_balance(rm, root, &who.owner)
        .await
        .unwrap()
        .to_u64()
        .unwrap()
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

#[tokio::test]
async fn comms_are_paid_to_the_proposer_in_the_canonical_form() {
    let (alice, bob, carol, proposer) = (party(), party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 50_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let envelopes = vec![
        envelope(TWO_COMMS, 1, &alice, 1_000, 3),
        envelope(ONE_COMM, 2, &alice, 1_000, 5),
        envelope(ONE_COMM, 3, &bob, 1_000, 7),
        envelope(ONE_COMM, 4, &carol, 1_000, 1),
    ];
    let played = executor
        .execute(&pre, envelopes, block_data(&proposer))
        .await
        .expect("the block executes");

    assert_eq!(played.gate.admitted(), vec![true, true, true, false]);
    assert_eq!(played.merged, vec![true, true, true, false]);
    let comm: Vec<_> = played
        .settlement
        .charges
        .iter()
        .map(|c| c.comm_rev)
        .collect();
    assert_eq!(comm, vec![2 * 3, 5, 7]);
    assert!(played.settlement.is_balanced());

    let settled = &played.settled_root;
    let debits = &played.settlement.debits;
    assert_eq!(
        balance(&rm, settled, &alice).await,
        100_000 - small(debits[&wallet(&alice)])
    );
    assert_eq!(
        balance(&rm, settled, &bob).await,
        50_000 - small(debits[&wallet(&bob)])
    );
    assert_eq!(balance(&rm, settled, &carol).await, 0);
    assert_eq!(
        balance(&rm, settled, &proposer).await,
        small(played.settlement.proposer_credit)
    );

    let again = replay(&executor, &pre, &played, block_data(&proposer)).await;
    assert_eq!(again.settled_root, played.settled_root);
    assert_eq!(again.settlement, played.settlement);
}

#[tokio::test]
async fn the_box_car_size_never_changes_the_state() {
    let (alice, proposer) = (party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000)]).await;
    let envelopes = || {
        vec![
            envelope(TWO_COMMS, 1, &alice, 1_000, 3),
            envelope(TWO_COMMS, 2, &alice, 1_000, 2),
        ]
    };
    let mut roots = Vec::new();
    for boxcar in [Boxcar::unbounded(), Boxcar::of(1), Boxcar::of(3)] {
        let executor = EnvelopeExecutor::new(rm.clone(), 2).with_boxcar(boxcar);
        let played = executor
            .execute(&pre, envelopes(), block_data(&proposer))
            .await
            .unwrap();
        let again = replay(&executor, &pre, &played, block_data(&proposer)).await;
        assert_eq!(again.settled_root, played.settled_root);
        roots.push(played.settled_root);
    }
    assert!(roots.windows(2).all(|w| w[0] == w[1]));
}

#[tokio::test]
async fn a_run_cannot_spend_the_rev_its_block_has_committed() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 10_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let transfer = |amount: u64, out: &str| {
        format!(
            r#"new w(`rho:rev:wallet`), deployerId(`rho:system:deployerId`) in {{
                 w!("transfer", (*deployerId, "{}", {amount}), "{out}")
               }}"#,
            bob.address
        )
    };
    let envelopes = vec![
        envelope(&transfer(8_000, "too-much"), 1, &alice, 1_000, 3),
        envelope(ONE_COMM, 2, &alice, 1_000, 1),
    ];
    let played = executor
        .execute(&pre, envelopes, block_data(&proposer))
        .await
        .unwrap();
    assert_eq!(played.gate.admitted(), vec![true, true]);
    assert_eq!(balance(&rm, &played.mid_root, &bob).await, 0);
    assert_eq!(balance(&rm, &played.mid_root, &alice).await, 10_000);
    let paid = small(played.settlement.debited());
    assert_eq!(
        balance(&rm, &played.settled_root, &alice).await,
        10_000 - paid
    );

    let envelopes = vec![envelope(&transfer(6_000, "fits"), 3, &alice, 1_000, 3)];
    let played = executor
        .execute(&pre, envelopes, block_data(&proposer))
        .await
        .unwrap();
    let settled = &played.settled_root;
    assert_eq!(balance(&rm, settled, &bob).await, 6_000);
    let paid = small(played.settlement.debited());
    assert!(paid > 0);
    assert_eq!(balance(&rm, settled, &alice).await, 4_000 - paid);
    assert_eq!(played.settlement.transfers.len(), 1);
}

type PhaseSamples = Vec<(String, String, Vec<f64>)>;

fn phase_histograms(snapshotter: &metrics_util::debugging::Snapshotter) -> PhaseSamples {
    snapshotter
        .snapshot()
        .into_vec()
        .into_iter()
        .filter_map(|(key, _, _, value)| {
            let phase = key
                .key()
                .labels()
                .find(|label| label.key() == "phase")?
                .value()
                .to_string();
            match value {
                metrics_util::debugging::DebugValue::Histogram(samples) => Some((
                    key.key().name().to_string(),
                    phase,
                    samples.into_iter().map(|s| s.into_inner()).collect(),
                )),
                _ => None,
            }
        })
        .collect()
}

fn phase_histogram(samples: &PhaseSamples, name: &str, phase: &str) -> Vec<f64> {
    samples
        .iter()
        .filter(|(n, p, _)| n == name && p == phase)
        .flat_map(|(_, _, values)| values.iter().copied())
        .collect()
}

#[tokio::test]
async fn a_block_records_its_wall_clock_time_and_envelope_count_in_play_and_replay() {
    use casper::rust::v6::backend::ExecutionBackend;
    use casper::rust::v6::block_record::BlockRecord;
    use casper::rust::v6::executor::BlockExecutor;
    use casper::rust::v6::record::ExecutionRecord;
    use models::rust::casper::protocol::casper_message::{
        BlockMessage, Body, F1r3flyState, Header, ProcessedDeploy,
    };
    use prost::bytes::Bytes;

    let recorder = metrics_util::debugging::DebuggingRecorder::new();
    let snapshotter = recorder.snapshotter();
    let _guard = metrics::set_default_local_recorder(&recorder);
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000)]).await;
    let executor = BlockExecutor::new(rm.clone(), 2);
    let deploys = vec![
        ProcessedDeploy::empty(envelope(TWO_COMMS, 1, &alice, 1_000, 3)),
        ProcessedDeploy::empty(envelope(ONE_COMM, 2, &bob, 1_000, 1)),
        ProcessedDeploy::empty(envelope(ONE_COMM, 3, &alice, 1_000, 2)),
    ];
    let b = BlockMessage {
        block_hash: Bytes::from_static(b"v6-timed-block"),
        header: Header {
            parents_hash_list: vec![],
            timestamp: 1,
            version: 1,
            extra_bytes: Bytes::new(),
            chain_id: Bytes::new(),
        },
        body: Body {
            statements: Vec::new(),
            state: F1r3flyState {
                floor: None,
                pre_state_hash: Bytes::new(),
                post_state_hash: Bytes::new(),
                bonds: vec![],
                block_number: 1,
            },
            deploys,
            rejected_deploys: vec![],
            system_deploys: vec![],
            extra_bytes: Bytes::new(),
            applied_from_scope: vec![],
            merge_base: Bytes::new(),
            v6: None,
        },
        justifications: vec![],
        sender: proposer.pk.bytes.clone(),
        seq_num: 1,
        sig: Bytes::new(),
        sig_algorithm: String::new(),
        shard_id: "root".to_string(),
        extra_bytes: Bytes::new(),
    };
    let record = executor
        .execute(&pre, &b)
        .await
        .expect("the block executes");
    let decoded = BlockRecord::decode(&record.encode()).unwrap();
    assert_eq!(
        &executor.replay(&decoded, &b).await.unwrap(),
        record.post_root()
    );

    let samples = phase_histograms(&snapshotter);
    for phase in ["play", "replay"] {
        let times = phase_histogram(&samples, "v7.block.execution.time", phase);
        let envelope_times = phase_histogram(&samples, "v7.envelope.time", phase);
        assert_eq!(times.len(), 1, "{phase}: one time for the block");
        assert_eq!(envelope_times.len(), 2, "{phase}");
        assert!(
            envelope_times.iter().all(|t| *t <= times[0]),
            "{phase}: each envelope time {envelope_times:?} is part of the block time {times:?}"
        );
        assert_eq!(
            phase_histogram(&samples, "v7.block.envelopes", phase),
            vec![3.0],
            "{phase}: the envelope count of the block"
        );
    }
}

#[tokio::test]
async fn a_block_record_carries_the_gate_and_replays_it() {
    use casper::rust::v6::backend::ExecutionBackend;
    use casper::rust::v6::block_record::{BlockRecord, EnvelopeOutcome};
    use casper::rust::v6::executor::BlockExecutor;
    use casper::rust::v6::gate::Verdict;
    use casper::rust::v6::record::ExecutionRecord;
    use models::rust::casper::protocol::casper_message::{
        BlockMessage, Body, F1r3flyState, Header, ProcessedDeploy,
    };
    use prost::bytes::Bytes;

    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000)]).await;
    let executor = BlockExecutor::new(rm.clone(), 2);
    let deploys = vec![
        ProcessedDeploy::empty(envelope(TWO_COMMS, 1, &alice, 1_000, 3)),
        ProcessedDeploy::empty(envelope(ONE_COMM, 2, &bob, 1_000, 1)),
        ProcessedDeploy::empty(envelope(TWO_COMMS, 3, &alice, 5, 2)),
    ];
    let b = BlockMessage {
        block_hash: Bytes::from_static(b"v6-gated-block"),
        header: Header {
            parents_hash_list: vec![],
            timestamp: 1,
            version: 1,
            extra_bytes: Bytes::new(),
            chain_id: Bytes::new(),
        },
        body: Body {
            statements: Vec::new(),
            state: F1r3flyState {
                floor: None,
                pre_state_hash: Bytes::new(),
                post_state_hash: Bytes::new(),
                bonds: vec![],
                block_number: 1,
            },
            deploys,
            rejected_deploys: vec![],
            system_deploys: vec![],
            extra_bytes: Bytes::new(),
            applied_from_scope: vec![],
            merge_base: Bytes::new(),
            v6: None,
        },
        justifications: vec![],
        sender: proposer.pk.bytes.clone(),
        seq_num: 1,
        sig: Bytes::new(),
        sig_algorithm: String::new(),
        shard_id: "root".to_string(),
        extra_bytes: Bytes::new(),
    };
    let record = executor
        .execute(&pre, &b)
        .await
        .expect("the block executes");
    let outcomes: Vec<_> = record.executed().iter().map(|e| e.outcome).collect();
    assert_eq!(outcomes, vec![
        EnvelopeOutcome::Completed,
        EnvelopeOutcome::NotRun,
        EnvelopeOutcome::Exhausted,
    ]);
    assert_eq!(record.gate().len(), 3);
    let settlement = record
        .settlement()
        .expect("the record carries the settlement");
    assert!(settlement.is_balanced());
    assert_eq!(
        settlement.charged_phlo(&b.body.deploys[2].deploy.sig),
        Some(5)
    );
    let policy = casper::rust::v6::resource_policy::ShardResourcePolicy::default();
    let deltas: u64 = record.gate().iter().map(|g| g.delta).sum();
    let bound = policy
        .record_bound(deltas, record.gate().len() as u64)
        .unwrap();
    assert!(
        (record.encode().len() as u128) <= bound,
        "{} > {bound}",
        record.encode().len()
    );
    let without_close = BlockRecord::new(
        record.target().clone(),
        record.pre_root().clone(),
        record.mid_root().clone(),
        record.post_root().clone(),
        record.entries().to_vec(),
        Vec::new(),
    )
    .unwrap()
    .with_gate(record.gate().to_vec())
    .unwrap()
    .with_settlement(settlement.clone());
    assert!((without_close.encode().len() as u128) <= bound);
    assert!(balance(&rm, record.post_root(), &proposer).await > 0);

    let decoded = BlockRecord::decode(&record.encode()).unwrap();
    assert_eq!(decoded, record);
    assert_eq!(
        &executor.replay(&decoded, &b).await.unwrap(),
        record.post_root()
    );

    let mut tampered = settlement.clone();
    tampered.charges[0].comm_phlo += 1;
    tampered.charges[0].comm_rev += tampered.charges[0].phlo_price;
    tampered.proposer_credit = tampered
        .proposer_credit
        .checked_add(RevAmount::from(tampered.charges[0].phlo_price))
        .unwrap();
    let forged = record.clone().with_settlement(tampered);
    assert!(BlockRecord::decode(&forged.encode()).is_ok());
    assert!(executor.replay(&forged, &b).await.is_err());

    let mut gate = record.gate().to_vec();
    gate[1].verdict = Verdict::Admitted;
    let forged = BlockRecord::new(
        b.block_hash.clone(),
        record.pre_root().clone(),
        record.mid_root().clone(),
        record.post_root().clone(),
        record.entries().to_vec(),
        record.system_deploys().to_vec(),
    )
    .unwrap()
    .with_gate(gate)
    .unwrap();
    assert!(executor.replay(&forged, &b).await.is_err());
}

#[tokio::test]
async fn the_record_gives_the_block_s_rev_transfers() {
    use casper::rust::v6::backend::ExecutionBackend;
    use casper::rust::v6::block_record::BlockRecord;
    use casper::rust::v6::executor::BlockExecutor;
    use casper::rust::v6::history::{transfers, wallet_history, TransferKind};
    use casper::rust::v6::record::ExecutionRecord;
    use models::rust::casper::protocol::casper_message::{
        BlockMessage, Body, F1r3flyState, Header, ProcessedDeploy,
    };
    use prost::bytes::Bytes;
    use rholang::rust::interpreter::accounting::rev_stack::compute::compute_wallet_owner;

    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 100_000)]).await;
    let executor = BlockExecutor::new(rm.clone(), 2);
    let b = BlockMessage {
        block_hash: Bytes::from_static(b"v6-history-block"),
        header: Header {
            parents_hash_list: vec![],
            timestamp: 1,
            version: 1,
            extra_bytes: Bytes::new(),
            chain_id: Bytes::new(),
        },
        body: Body {
            statements: Vec::new(),
            state: F1r3flyState {
                floor: None,
                pre_state_hash: Bytes::new(),
                post_state_hash: Bytes::new(),
                bonds: vec![],
                block_number: 1,
            },
            deploys: vec![
                ProcessedDeploy::empty(envelope(TWO_COMMS, 1, &alice, 1_000, 3)),
                ProcessedDeploy::empty(envelope(ONE_COMM, 2, &bob, 1_000, 2)),
            ],
            rejected_deploys: vec![],
            system_deploys: vec![],
            extra_bytes: Bytes::new(),
            applied_from_scope: vec![],
            merge_base: Bytes::new(),
            v6: None,
        },
        justifications: vec![],
        sender: proposer.pk.bytes.clone(),
        seq_num: 1,
        sig: Bytes::new(),
        sig_algorithm: String::new(),
        shard_id: "root".to_string(),
        extra_bytes: Bytes::new(),
    };
    let record = executor.execute(&pre, &b).await.unwrap();
    let record = BlockRecord::decode(&record.encode()).unwrap();

    let all = transfers(&record);
    let settlement = record.settlement().unwrap();
    let moved: u64 = all.iter().map(|t| t.amount.to_u64().unwrap()).sum();
    assert_eq!(moved, small(settlement.debited()));
    let to_proposer: u64 = all
        .iter()
        .filter(|t| t.kind == TransferKind::CommCharge)
        .map(|t| t.amount.to_u64().unwrap())
        .sum();
    assert_eq!(to_proposer, small(settlement.proposer_credit));
    assert_eq!(to_proposer, 2 * 3 + 2);
    let compute = rholang::rust::interpreter::accounting::rev_stack::wallet_channel_id(
        &compute_wallet_owner(),
    );
    assert!(all
        .iter()
        .filter(|t| t.kind == TransferKind::ComputeCharge)
        .all(|t| t.to == compute));

    let alices = wallet_history([&record], &wallet(&alice));
    assert!(alices.iter().all(|t| t.from == wallet(&alice)));
    assert_eq!(
        alices
            .iter()
            .map(|t| t.amount.to_u64().unwrap())
            .sum::<u64>(),
        small(settlement.debits[&wallet(&alice)])
    );
    let proposers = wallet_history([&record], &wallet(&proposer));
    assert_eq!(proposers.len(), 2);
    assert!(balance(&rm, record.post_root(), &proposer).await >= to_proposer);
}

#[tokio::test]
async fn a_user_transfer_and_bond_survive_play_and_replay() {
    use casper::rust::v6::backend::ExecutionBackend;
    use casper::rust::v6::block_record::{BlockRecord, EnvelopeOutcome};
    use casper::rust::v6::executor::BlockExecutor;
    use casper::rust::v6::genesis_wallets::read_bond_balance;
    use casper::rust::v6::history::{transfers, TransferKind};
    use casper::rust::v6::record::ExecutionRecord;
    use models::rust::casper::protocol::casper_message::{
        BlockMessage, Body, F1r3flyState, Header, ProcessedDeploy,
    };
    use prost::bytes::Bytes;
    use rholang::rust::interpreter::rho_type::RhoBoolean;

    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 200_000)]).await;
    let executor = BlockExecutor::new(rm.clone(), 2);
    let term = format!(
        r#"new w(`rho:rev:wallet`), rb(`rho:rev:bond`), deployerId(`rho:system:deployerId`),
               rl(`rho:registry:lookup`), posCh, sent, bonded, registered, handleCh in {{
             w!("transfer", (*deployerId, "{}", 6000), *sent) |
             rb!("bond", (*deployerId, 1000), *bonded) |
             for (@(true, receipt) <- bonded) {{
               rl!(`rho:system:pos`, *posCh) |
               for (@(_, PoS) <- posCh) {{ @PoS!("bond", receipt, 1000, *registered, *handleCh) }}
             }} |
             for (@h <- handleCh) {{ @"handle"!(h) }}
           }}"#,
        bob.address
    );
    let b = BlockMessage {
        block_hash: Bytes::from_static(b"v6-transfer-and-bond"),
        header: Header {
            parents_hash_list: vec![],
            timestamp: 1,
            version: 1,
            extra_bytes: Bytes::new(),
            chain_id: Bytes::new(),
        },
        body: Body {
            statements: Vec::new(),
            state: F1r3flyState {
                floor: None,
                pre_state_hash: Bytes::new(),
                post_state_hash: Bytes::new(),
                bonds: vec![],
                block_number: 1,
            },
            deploys: vec![ProcessedDeploy::empty(envelope(
                &term, 1, &alice, 96_000, 1,
            ))],
            rejected_deploys: vec![],
            system_deploys: vec![],
            extra_bytes: Bytes::new(),
            applied_from_scope: vec![],
            merge_base: Bytes::new(),
            v6: None,
        },
        justifications: vec![],
        sender: proposer.pk.bytes.clone(),
        seq_num: 1,
        sig: Bytes::new(),
        sig_algorithm: String::new(),
        shard_id: "root".to_string(),
        extra_bytes: Bytes::new(),
    };

    let record = executor
        .execute(&pre, &b)
        .await
        .expect("the block executes");
    assert_eq!(record.executed()[0].outcome, EnvelopeOutcome::Completed);
    let post = record.post_root().clone();
    let settlement = record.settlement().unwrap().clone();
    assert_eq!(settlement.transfers.len(), 2);
    assert_eq!(balance(&rm, &post, &bob).await, 6_000);
    assert_eq!(
        read_bond_balance(&rm, &post, &alice.pk.bytes)
            .await
            .unwrap()
            .to_u64()
            .unwrap(),
        1_000
    );
    let compute =
        rholang::rust::interpreter::accounting::rev_stack::compute::compute_wallet_owner();
    let in_close = read_wallet_balance(&rm, &post, &compute)
        .await
        .unwrap()
        .to_u64()
        .unwrap()
        - read_wallet_balance(&rm, &pre, &compute)
            .await
            .unwrap()
            .to_u64()
            .unwrap()
        - small(settlement.compute_credit);
    assert!(
        in_close > 0,
        "the handle continuation fired in the close is paid by its installer"
    );
    assert_eq!(
        balance(&rm, &post, &alice).await,
        200_000 - 7_000 - small(settlement.debited()) - in_close
    );
    let users: Vec<_> = transfers(&record)
        .into_iter()
        .filter(|t| t.kind == TransferKind::UserTransfer)
        .collect();
    assert_eq!(
        users
            .iter()
            .map(|t| t.amount.to_u64().unwrap())
            .sum::<u64>(),
        7_000
    );

    let bonded = format!(
        r#"new ret, rl(`rho:registry:lookup`), posCh, bondsCh in {{
             rl!(`rho:system:pos`, *posCh) |
             for (@(_, PoS) <- posCh) {{
               @PoS!("getBonds", *bondsCh) |
               for (@bonds <- bondsCh) {{ ret!(bonds.contains("{}".hexToBytes())) }}
             }}
           }}"#,
        hex::encode(&alice.pk.bytes)
    );
    let (answer, _) = rm
        .play_exploratory_deploy(bonded, &post, None, Vec::new())
        .await
        .unwrap();
    assert_eq!(RhoBoolean::unapply(&answer[0]), Some(true));
    let handle = rm
        .get_data(
            post.clone(),
            &rholang::rust::interpreter::rho_type::RhoString::create_par("handle".to_string()),
        )
        .await
        .unwrap();
    let (admitted, _) =
        rholang::rust::interpreter::rho_type::RhoTuple2::unapply(&handle[0]).unwrap();
    assert_eq!(RhoBoolean::unapply(&admitted), Some(true));

    let decoded = BlockRecord::decode(&record.encode()).unwrap();
    assert_eq!(executor.replay(&decoded, &b).await.unwrap(), post);
    let mut forged = settlement.clone();
    forged.transfers[0].amount = forged.transfers[0]
        .amount
        .checked_add(RevAmount::from(1u64))
        .unwrap();
    assert!(executor
        .replay(&decoded.clone().with_settlement(forged), &b)
        .await
        .is_err());
}

fn message(
    hash: &'static [u8],
    envelopes: Vec<Signed<DeployData>>,
    proposer: &Party,
) -> BlockMessage {
    BlockMessage {
        block_hash: Bytes::from_static(hash),
        header: Header {
            parents_hash_list: vec![],
            timestamp: 1,
            version: 1,
            extra_bytes: Bytes::new(),
            chain_id: Bytes::new(),
        },
        body: Body {
            statements: Vec::new(),
            state: F1r3flyState {
                floor: None,
                pre_state_hash: Bytes::new(),
                post_state_hash: Bytes::new(),
                bonds: vec![],
                block_number: 1,
            },
            deploys: envelopes.into_iter().map(ProcessedDeploy::empty).collect(),
            rejected_deploys: vec![],
            system_deploys: vec![],
            extra_bytes: Bytes::new(),
            applied_from_scope: vec![],
            merge_base: Bytes::new(),
            v6: None,
        },
        justifications: vec![],
        sender: proposer.pk.bytes.clone(),
        seq_num: 1,
        sig: Bytes::new(),
        sig_algorithm: String::new(),
        shard_id: "root".to_string(),
        extra_bytes: Bytes::new(),
    }
}

struct WideShard {
    alice: Party,
    bob: Party,
    proposer: Party,
    validator: Party,
}

const WIDE_FUNDED: u128 = (1 << 70) + 200_000;
const WIDE_MOVED: u128 = 1 << 65;
const WIDE_STAKE: u128 = (1 << 66) + 3;
const RESTART_STORE: &str = "F1R3NODE_TEST_RESTART_STORE";

impl WideShard {
    fn new() -> Self {
        let party = |seed: u8| {
            let sk = PrivateKey::from_bytes(&[seed; 32]);
            let pk = Secp256k1.to_public(&sk);
            Party {
                owner: WalletOwner::from_public_key(&pk).unwrap(),
                address: VaultAddress::from_public_key(&pk).unwrap().to_base58(),
                sk,
                pk,
            }
        };
        WideShard {
            alice: party(11),
            bob: party(12),
            proposer: party(13),
            validator: party(14),
        }
    }

    async fn genesis(&self, rm: &RuntimeManager) -> StateHash {
        let (_, _, mut genesis) =
            GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
        genesis.version = PROTOCOL_V7;
        genesis.proof_of_stake.maximum_bond = TokenAmount::max();
        for validator in &mut genesis.proof_of_stake.validators {
            validator.pk = self.validator.pk.clone();
            validator.stake = TokenAmount::new(WIDE_STAKE.into()).unwrap();
        }
        genesis.vaults = vec![Vault {
            vault_address: VaultAddress::from_public_key(&self.alice.pk).unwrap(),
            initial_balance: TokenAmount::new(WIDE_FUNDED.into()).unwrap(),
        }];
        Genesis::create_genesis_block_with_policy(
            rm,
            &genesis,
            Some(&ShardResourcePolicy::default()),
        )
        .await
        .unwrap()
        .body
        .state
        .post_state_hash
    }

    fn block(&self) -> BlockMessage {
        let term = format!(
            r#"new w(`rho:rev:wallet`), deployerId(`rho:system:deployerId`), sent in {{
                 w!("transfer", (*deployerId, "{}", {WIDE_MOVED}n), *sent)
               }}"#,
            self.bob.address
        );
        message(
            b"v6-wide-transfer",
            vec![envelope(&term, 1, &self.alice, 50_000, 1)],
            &self.proposer,
        )
    }

    async fn check_amounts(&self, rm: &RuntimeManager, record: &BlockRecord) {
        let settlement = record.settlement().unwrap();
        let funded = RevAmount::from(WIDE_FUNDED);
        let stake = RevAmount::from(WIDE_STAKE);
        let supply = funded.checked_add(stake).unwrap();
        let left = funded
            .checked_sub(RevAmount::from(WIDE_MOVED))
            .and_then(|left| left.checked_sub(settlement.debited()))
            .unwrap();
        let wallets = [
            &self.alice.owner,
            &self.bob.owner,
            &self.proposer.owner,
            &compute_wallet_owner(),
            &bond_owner(&self.validator.pk.bytes),
        ]
        .map(WalletOwner::clone);
        for (root, alice, bob) in [
            (record.pre_root(), funded, RevAmount::ZERO),
            (record.post_root(), left, RevAmount::from(WIDE_MOVED)),
        ] {
            assert_eq!(
                read_wallet_balance(rm, root, &self.alice.owner)
                    .await
                    .unwrap(),
                alice
            );
            assert_eq!(
                read_wallet_balance(rm, root, &self.bob.owner)
                    .await
                    .unwrap(),
                bob
            );
            assert_eq!(
                read_bond_balance(rm, root, &self.validator.pk.bytes)
                    .await
                    .unwrap(),
                stake
            );
            assert_eq!(read_genesis_supply(rm, root).await.unwrap(), supply);
            let audit = audit(Arc::new(cells_at(rm, root).await.unwrap()), &wallets).unwrap();
            assert_eq!(audit.supply, supply);
            assert!(audit.conserved(), "{audit:?}");
        }
    }
}

async fn runtime_manager_at(store: &std::path::Path) -> RuntimeManager {
    let mut kvm = mk_test_rnode_store_manager_with_scope(store.to_path_buf(), None);
    mk_runtime_manager_at(&mut kvm, Some(Genesis::default_mergeable_tags_arc())).await
}

#[tokio::test]
async fn a_transfer_above_u64_settles_conserves_and_replays_exactly() {
    let shard = WideShard::new();
    let rm =
        Arc::new(mk_runtime_manager("v6-wide", Some(Genesis::default_mergeable_tags_arc())).await);
    let pre = shard.genesis(&rm).await;
    let executor = BlockExecutor::new(rm.clone(), 2);
    let b = shard.block();
    let record = executor
        .execute(&pre, &b)
        .await
        .expect("the block executes");
    assert_eq!(record.executed()[0].outcome, EnvelopeOutcome::Completed);
    let settlement = record.settlement().unwrap();
    assert!(settlement.debited() > 0);
    let users: Vec<_> = transfers(&record)
        .into_iter()
        .filter(|t| t.kind == TransferKind::UserTransfer)
        .collect();
    assert_eq!(users.len(), 1);
    assert_eq!(users[0].amount, RevAmount::from(WIDE_MOVED));
    let proto = settlement.to_proto();
    assert_eq!(proto.transfers[0].amount, 0);
    assert_eq!(proto.transfers[0].wide_amount.len(), 32);
    shard.check_amounts(&rm, &record).await;

    let decoded = BlockRecord::decode(&record.encode()).unwrap();
    assert_eq!(decoded.settlement().unwrap(), settlement);
    assert_eq!(
        &executor.replay(&decoded, &b).await.unwrap(),
        record.post_root()
    );
}

#[tokio::test]
#[ignore = "runs as the first process of the restart test"]
async fn write_the_store_for_a_restart() {
    let Some(dir) = std::env::var_os(RESTART_STORE).map(std::path::PathBuf::from) else {
        return;
    };
    let shard = WideShard::new();
    let rm = Arc::new(runtime_manager_at(&dir.join("store")).await);
    let pre = shard.genesis(&rm).await;
    let record = BlockExecutor::new(rm.clone(), 2)
        .execute(&pre, &shard.block())
        .await
        .expect("the block executes");
    shard.check_amounts(&rm, &record).await;
    std::fs::write(dir.join("record.bin"), record.encode()).unwrap();
}

#[tokio::test]
async fn amounts_above_u64_survive_a_process_restart_and_replay_to_the_same_root() {
    let dir = tempfile::tempdir().unwrap();
    let first = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "--ignored",
            "v6::gated_executor_spec::write_the_store_for_a_restart",
        ])
        .env(RESTART_STORE, dir.path())
        .output()
        .expect("the first process runs");
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stdout)
    );
    let record = std::fs::read(dir.path().join("record.bin")).expect("the first process wrote");
    let record = BlockRecord::decode(&record).unwrap();

    let shard = WideShard::new();
    let rm = Arc::new(runtime_manager_at(&dir.path().join("store")).await);
    shard.check_amounts(&rm, &record).await;
    let replayed = BlockExecutor::new(rm.clone(), 2)
        .replay(&record, &shard.block())
        .await
        .expect("the block replays after the restart");
    assert_eq!(&replayed, record.post_root());
}

#[tokio::test]
async fn a_self_transfer_near_the_maximum_settles_conserves_and_replays() {
    let (alice, proposer) = (party(), party());
    let half: num_bigint::BigInt = num_bigint::BigInt::from(1u8) << 255;
    let funded: num_bigint::BigInt = &half + 1_000_000u32;
    let (rm, pre, bonds) =
        shard_of(&[(&alice, funded.clone()), (&proposer, 1_000_000u32.into())]).await;
    let executor = BlockExecutor::new(rm.clone(), 2);
    let term = format!(
        r#"new w(`rho:rev:wallet`), deployerId(`rho:system:deployerId`), sent in {{
             w!("transfer", (*deployerId, "{}", {half}n), *sent)
           }}"#,
        alice.address
    );
    let b = message(
        b"v6-self-transfer",
        vec![envelope(&term, 1, &alice, 50_000, 1)],
        &proposer,
    );
    let record = executor
        .execute(&pre, &b)
        .await
        .expect("the block executes");
    assert_eq!(record.executed()[0].outcome, EnvelopeOutcome::Completed);
    let settlement = record.settlement().unwrap();
    let half = RevAmount::try_from(&half).unwrap();
    assert!(settlement
        .transfers
        .iter()
        .any(|t| t.to == alice.owner && t.amount == half));
    let funded = RevAmount::try_from(&funded).unwrap();
    assert_eq!(
        read_wallet_balance(&rm, record.post_root(), &alice.owner)
            .await
            .unwrap(),
        funded.checked_sub(settlement.debited()).unwrap()
    );
    let mut wallets = vec![
        alice.owner.clone(),
        proposer.owner.clone(),
        compute_wallet_owner(),
    ];
    wallets.extend(bonds);
    for root in [record.pre_root(), record.post_root()] {
        let audit = audit(Arc::new(cells_at(&rm, root).await.unwrap()), &wallets).unwrap();
        assert!(audit.conserved(), "{audit:?}");
    }
    let decoded = BlockRecord::decode(&record.encode()).unwrap();
    assert_eq!(
        &executor.replay(&decoded, &b).await.unwrap(),
        record.post_root()
    );
}

#[tokio::test]
async fn commitments_whose_sum_passes_u64_execute_and_replay() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 1 << 70), (&bob, 1 << 70)]).await;
    let executor = BlockExecutor::new(rm.clone(), 2);
    let price = 1i64 << 55;
    let limit = 511;
    let term = |ts: i64| {
        (0..3)
            .map(|n| format!("@\"out-{ts}-{n}\"!({n})"))
            .collect::<Vec<_>>()
            .join(" | ")
    };
    let envelopes = [&alice, &alice, &bob, &bob]
        .into_iter()
        .zip(1..)
        .map(|(who, ts)| envelope(&term(ts), ts, who, limit, price))
        .collect();
    let b = message(b"v6-wide-fees", envelopes, &proposer);
    let record = executor
        .execute(&pre, &b)
        .await
        .expect("the block executes");
    assert!(record
        .executed()
        .iter()
        .all(|e| e.outcome == EnvelopeOutcome::Completed));
    let settlement = record.settlement().unwrap();
    let committed = settlement
        .released
        .values()
        .chain(settlement.debits.values())
        .copied();
    assert!(RevAmount::checked_sum(committed).unwrap() > u64::MAX);
    assert!(settlement.debited() > u64::MAX, "{:?}", settlement.charges);
    assert!(settlement.is_balanced());
    for who in [&alice, &bob] {
        assert_eq!(
            read_wallet_balance(&rm, record.post_root(), &who.owner)
                .await
                .unwrap(),
            RevAmount::from(1u128 << 70)
                .checked_sub(settlement.debits[&wallet(who)])
                .unwrap()
        );
    }
    let decoded = BlockRecord::decode(&record.encode()).unwrap();
    assert_eq!(decoded.settlement().unwrap(), settlement);
    assert_eq!(
        &executor.replay(&decoded, &b).await.unwrap(),
        record.post_root()
    );
}

#[tokio::test]
async fn one_run_per_block_pays_natively_from_a_wallet() {
    let (alice, bob, carol, proposer) = (party(), party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&carol, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let transfer = |to: &Party, amount: u64| {
        format!(
            r#"new w(`rho:rev:wallet`), deployerId(`rho:system:deployerId`), out in {{
                 w!("transfer", (*deployerId, "{}", {amount}), *out)
               }}"#,
            to.address
        )
    };
    let envelopes = vec![
        envelope(&transfer(&bob, 1_000), 1, &alice, 1_000, 1),
        envelope(&transfer(&bob, 2_000), 2, &alice, 1_000, 1),
        envelope(&transfer(&bob, 3_000), 3, &carol, 1_000, 1),
    ];
    let played = executor
        .execute(&pre, envelopes, block_data(&proposer))
        .await
        .unwrap();
    assert_eq!(played.gate.admitted(), vec![true, true, true]);
    assert_eq!(played.merged, vec![true, false, true]);
    let moved: Vec<u64> = played
        .settlement
        .transfers
        .iter()
        .map(|t| t.amount.to_u64().unwrap())
        .collect();
    assert_eq!(moved, vec![1_000, 3_000]);
    let settled = &played.settled_root;
    assert_eq!(balance(&rm, settled, &bob).await, 4_000);
    let debits = &played.settlement.debits;
    assert_eq!(
        balance(&rm, settled, &alice).await,
        100_000 - 1_000 - small(debits[&wallet(&alice)])
    );

    let again = replay(&executor, &pre, &played, block_data(&proposer)).await;
    assert_eq!(again.merged, played.merged);
    assert_eq!(again.settled_root, played.settled_root);
    assert_eq!(again.settlement, played.settlement);
}

#[tokio::test]
async fn parallel_transfers_that_overdraw_together_fail_the_run_in_play_and_replay() {
    use casper::rust::v6::backend::ExecutionBackend;
    use casper::rust::v6::block_record::{BlockRecord, EnvelopeOutcome};
    use casper::rust::v6::executor::BlockExecutor;
    use casper::rust::v6::record::ExecutionRecord;
    use models::rust::casper::protocol::casper_message::{
        BlockMessage, Body, F1r3flyState, Header, ProcessedDeploy,
    };
    use prost::bytes::Bytes;

    let (alice, bob, carol, proposer) = (party(), party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000)]).await;
    let executor = BlockExecutor::new(rm.clone(), 2);
    let term = format!(
        r#"new w(`rho:rev:wallet`), deployerId(`rho:system:deployerId`), toBob, toCarol in {{
             w!("transfer", (*deployerId, "{}", 30000), *toBob) |
             w!("transfer", (*deployerId, "{}", 30000), *toCarol)
           }}"#,
        bob.address, carol.address
    );
    let b = BlockMessage {
        block_hash: Bytes::from_static(b"v6-overdraw"),
        header: Header {
            parents_hash_list: vec![],
            timestamp: 1,
            version: 1,
            extra_bytes: Bytes::new(),
            chain_id: Bytes::new(),
        },
        body: Body {
            statements: Vec::new(),
            state: F1r3flyState {
                floor: None,
                pre_state_hash: Bytes::new(),
                post_state_hash: Bytes::new(),
                bonds: vec![],
                block_number: 1,
            },
            deploys: vec![ProcessedDeploy::empty(envelope(
                &term, 1, &alice, 50_000, 1,
            ))],
            rejected_deploys: vec![],
            system_deploys: vec![],
            extra_bytes: Bytes::new(),
            applied_from_scope: vec![],
            merge_base: Bytes::new(),
            v6: None,
        },
        justifications: vec![],
        sender: proposer.pk.bytes.clone(),
        seq_num: 1,
        sig: Bytes::new(),
        sig_algorithm: String::new(),
        shard_id: "root".to_string(),
        extra_bytes: Bytes::new(),
    };

    let record = executor
        .execute(&pre, &b)
        .await
        .expect("the block executes");
    assert_eq!(record.executed()[0].outcome, EnvelopeOutcome::Overdrawn);
    let post = record.post_root().clone();
    let settlement = record.settlement().unwrap().clone();
    assert!(settlement.transfers.is_empty());
    assert!(settlement.debited() > 0);
    assert_eq!(balance(&rm, &post, &bob).await, 0);
    assert_eq!(balance(&rm, &post, &carol).await, 0);
    assert_eq!(
        balance(&rm, &post, &alice).await,
        100_000 - small(settlement.debited())
    );

    let decoded = BlockRecord::decode(&record.encode()).unwrap();
    assert_eq!(executor.replay(&decoded, &b).await.unwrap(), post);
}

#[tokio::test]
async fn a_self_sealed_envelope_is_paid_from_its_process_wallet_in_play_and_replay() {
    use casper::rust::v6::backend::ExecutionBackend;
    use casper::rust::v6::block_record::{BlockRecord, EnvelopeOutcome};
    use casper::rust::v6::executor::BlockExecutor;
    use casper::rust::v6::record::ExecutionRecord;
    use models::rust::casper::protocol::casper_message::{
        BlockMessage, Body, F1r3flyState, Header, ProcessedDeploy,
    };
    use prost::bytes::Bytes;
    use rholang::rust::interpreter::accounting::rev_stack::process::process_owner;
    use rholang::rust::interpreter::accounting::rev_stack::{wallet_channel_id, RevStacks};
    use rholang::rust::interpreter::compiler::compiler::Compiler;
    use rholang::rust::interpreter::rho_runtime::RhoRuntime;
    use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;

    let (alice, proposer) = (party(), party());
    let (rm, genesis_root) = shard(&[]).await;
    let process = process_owner(&Compiler::source_to_adt(r#"@"x"!(1)"#).unwrap());
    let mut runtime = rm.spawn_runtime(&genesis_root).await.unwrap();
    runtime
        .reset(&Blake2b256Hash::from_bytes_prost(&genesis_root))
        .await
        .unwrap();
    RevStacks::over_hot_store(runtime.reducer.space.hot_store().unwrap())
        .deposit(&process, RevAmount::from(10_000u64))
        .unwrap();
    let pre = runtime.create_checkpoint().await.root.to_bytes_prost();

    let executor = BlockExecutor::new(rm.clone(), 2);
    let term = r#"{% @"x"!(1) %}[# { @"x"!(1) }]"#;
    let b = BlockMessage {
        block_hash: Bytes::from_static(b"v6-self-sealed"),
        header: Header {
            parents_hash_list: vec![],
            timestamp: 1,
            version: 1,
            extra_bytes: Bytes::new(),
            chain_id: Bytes::new(),
        },
        body: Body {
            statements: Vec::new(),
            state: F1r3flyState {
                floor: None,
                pre_state_hash: Bytes::new(),
                post_state_hash: Bytes::new(),
                bonds: vec![],
                block_number: 1,
            },
            deploys: vec![ProcessedDeploy::empty(envelope(term, 1, &alice, 1_000, 1))],
            rejected_deploys: vec![],
            system_deploys: vec![],
            extra_bytes: Bytes::new(),
            applied_from_scope: vec![],
            merge_base: Bytes::new(),
            v6: None,
        },
        justifications: vec![],
        sender: proposer.pk.bytes.clone(),
        seq_num: 1,
        sig: Bytes::new(),
        sig_algorithm: String::new(),
        shard_id: "root".to_string(),
        extra_bytes: Bytes::new(),
    };

    let record = executor
        .execute(&pre, &b)
        .await
        .expect("the block executes");
    assert_eq!(record.executed()[0].outcome, EnvelopeOutcome::Completed);
    let settlement = record.settlement().unwrap().clone();
    assert!(settlement.debited() > 0);
    assert!(settlement
        .charges
        .iter()
        .all(|c| c.wallet == wallet_channel_id(&process)));
    let post = record.post_root().clone();
    assert_eq!(balance(&rm, &post, &alice).await, 0);
    assert_eq!(
        read_wallet_balance(&rm, &post, &process)
            .await
            .unwrap()
            .to_u64()
            .unwrap(),
        10_000 - small(settlement.debited())
    );

    let decoded = BlockRecord::decode(&record.encode()).unwrap();
    assert_eq!(executor.replay(&decoded, &b).await.unwrap(), post);
}

async fn shard_with_authority(
    funded: &[(&Party, u128)],
    members: &[&Party],
    quorum: u32,
) -> (Arc<RuntimeManager>, StateHash) {
    let rm = mk_runtime_manager("v6-funders", Some(Genesis::default_mergeable_tags_arc())).await;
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
    genesis.proof_of_stake.pos_multi_sig_public_keys =
        members.iter().map(|m| hex::encode(&m.pk.bytes)).collect();
    genesis.proof_of_stake.pos_multi_sig_quorum = quorum;
    let block = Genesis::create_genesis_block_with_policy(
        &rm,
        &genesis,
        Some(&ShardResourcePolicy::default()),
    )
    .await
    .unwrap();
    (Arc::new(rm), block.body.state.post_state_hash.clone())
}

#[tokio::test]
async fn funders_are_drawn_pro_rata_and_only_the_authority_refuses_a_share_in_play_and_replay() {
    use casper::rust::v6::genesis_wallets::cells_at;
    use models::rust::casper::protocol::casper_message::Cosignature;
    use rholang::rust::interpreter::accounting::rev_stack::funders::share;
    use rholang::rust::interpreter::accounting::rev_stack::journal::Source;
    use rholang::rust::interpreter::accounting::rev_stack::process::process_owner;
    use rholang::rust::interpreter::compiler::compiler::Compiler;

    let (alice, carol, bob, dave, erin, proposer) =
        (party(), party(), party(), party(), party(), party());
    let (rm, genesis) = shard_with_authority(
        &[
            (&alice, 100_000),
            (&carol, 100_000),
            (&bob, 100_000),
            (&dave, 100_000),
        ],
        &[&bob, &dave],
        2,
    )
    .await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let process = process_owner(&Compiler::source_to_adt(r#"@"x"!(1)"#).unwrap());
    let fund = |amount: u64| {
        format!(
            r#"new w(`rho:rev:wallet`), d(`rho:system:deployerId`), ack in {{
                 w!("fund", (*d, {{ @"x"!(1) }}, {amount}), *ack)
               }}"#
        )
    };
    let shares_at = |root: StateHash| {
        let rm = rm.clone();
        let (alice, carol) = (alice.owner.clone(), carol.owner.clone());
        let process = process.clone();
        async move {
            let cells = cells_at(&rm, &root).await.unwrap();
            (
                share(&cells, &process, &alice).unwrap().to_u64().unwrap(),
                share(&cells, &process, &carol).unwrap().to_u64().unwrap(),
                read_wallet_balance(&rm, &root, &process)
                    .await
                    .unwrap()
                    .to_u64()
                    .unwrap(),
            )
        }
    };

    let first = executor
        .execute(
            &genesis,
            vec![
                envelope(&fund(3_000), 1, &alice, 50_000, 1),
                envelope(&fund(1_000), 2, &carol, 50_000, 1),
            ],
            block_data(&proposer),
        )
        .await
        .unwrap();
    assert_eq!(first.merged, vec![true, true]);
    assert_eq!(
        replay(&executor, &genesis, &first, block_data(&proposer))
            .await
            .settled_root,
        first.settled_root
    );
    assert_eq!(
        shares_at(first.settled_root.clone()).await,
        (3_000, 1_000, 4_000)
    );

    let sealed = r#"{% @"x"!(1) %}[# { @"x"!(1) }]"#;
    let second = executor
        .execute(
            &first.settled_root,
            vec![envelope(sealed, 3, &erin, 1_000, 1)],
            block_data(&proposer),
        )
        .await
        .unwrap();
    let drawn = small(second.settlement.debited());
    assert!(drawn > 0);
    let (a, c, held) = shares_at(second.settled_root.clone()).await;
    assert_eq!(a + c, 4_000 - drawn);
    assert_eq!(held, 4_000 - drawn);
    let (from_alice, from_carol) = (3_000 - a, 1_000 - c);
    assert!(
        from_alice.abs_diff(3 * from_carol) <= 3,
        "{from_alice} {from_carol}"
    );
    assert_eq!(
        replay(
            &executor,
            &first.settled_root,
            &second,
            block_data(&proposer)
        )
        .await
        .settled_root,
        second.settled_root
    );

    let refuse = format!(
        r#"new w(`rho:rev:wallet`), d(`rho:system:deployerId`), c(`rho:system:cosignerId:0`), ack in {{ {{% w!("refuse", ({{ @"x"!(1) }}, "{}"), *ack) %}}[d (*) c] }}"#,
        carol.address
    );
    let by_bob = format!(
        r#"new w(`rho:rev:wallet`), d(`rho:system:deployerId`), ack in {{ {{% w!("refuse", ({{ @"x"!(1) }}, "{}"), *ack) %}}[d] }}"#,
        carol.address
    );
    let alone = executor
        .execute(
            &second.settled_root,
            vec![envelope(&by_bob, 4, &bob, 50_000, 1)],
            block_data(&proposer),
        )
        .await
        .unwrap();
    assert!(alone.settlement.transfers.is_empty());

    let unsealed = format!(
        r#"new w(`rho:rev:wallet`), ack in {{ w!("refuse", ({{ @"x"!(1) }}, "{}"), *ack) }}"#,
        carol.address
    );
    let mut unsealed_data = envelope(&unsealed, 6, &bob, 50_000, 1).data;
    unsealed_data.required_cosigners = vec![dave.pk.bytes.to_vec()];
    let mut cosigned_only =
        Signed::create(unsealed_data, Box::new(Secp256k1), bob.sk.clone()).unwrap();
    cosigned_only
        .data
        .cosignatures
        .push(Cosignature::sign(&cosigned_only, &dave.sk, &Secp256k1.name()).unwrap());
    let outside = executor
        .execute(
            &second.settled_root,
            vec![cosigned_only],
            block_data(&proposer),
        )
        .await
        .unwrap();
    assert!(outside.settlement.transfers.is_empty());

    let mut quorum_data = envelope(&refuse, 5, &bob, 50_000, 1).data;
    quorum_data.required_cosigners = vec![dave.pk.bytes.to_vec()];
    let mut by_quorum = Signed::create(quorum_data, Box::new(Secp256k1), bob.sk.clone()).unwrap();
    by_quorum
        .data
        .cosignatures
        .push(Cosignature::sign(&by_quorum, &dave.sk, &Secp256k1.name()).unwrap());
    let third = executor
        .execute(&second.settled_root, vec![by_quorum], block_data(&proposer))
        .await
        .unwrap();
    assert_eq!(third.settlement.transfers.len(), 1);
    assert!(matches!(
        third.settlement.transfers[0].from,
        Source::Share { .. }
    ));
    assert_eq!(third.settlement.transfers[0].amount, c);
    assert_eq!(
        balance(&rm, &third.settled_root, &carol).await,
        balance(&rm, &second.settled_root, &carol).await + c
    );
    assert_eq!(shares_at(third.settled_root.clone()).await, (a, 0, a));
    assert_eq!(
        replay(
            &executor,
            &second.settled_root,
            &third,
            block_data(&proposer)
        )
        .await
        .settled_root,
        third.settled_root
    );
}

#[tokio::test]
async fn a_user_deploy_cannot_reach_the_genesis_mint_through_the_registry_lookup() {
    use casper::rust::v6::genesis_wallets::read_genesis_supply;

    let (alice, proposer) = (party(), party());
    let (rm, genesis) = shard(&[(&alice, 100_000)]).await;
    let supply = read_genesis_supply(&rm, &genesis).await.unwrap();
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let leak = |command: &str, arg: String| {
        format!(
            r#"new lookup(`rho:internal:registry_lookup`), ret in {{
                 lookup!("rho:rev:genesis", *ret) |
                 for (g <- ret) {{ g!("{command}", {arg}, "out") }}
               }}"#
        )
    };
    let played = executor
        .execute(
            &genesis,
            vec![
                envelope(
                    &leak("mint", format!(r#"[("{}", 1000000)]"#, alice.address)),
                    1,
                    &alice,
                    50_000,
                    1,
                ),
                envelope(
                    &leak(
                        "bonds",
                        format!(
                            r#"[("{}".hexToBytes(), 1000000)]"#,
                            hex::encode(&alice.pk.bytes)
                        ),
                    ),
                    2,
                    &alice,
                    50_000,
                    1,
                ),
            ],
            block_data(&proposer),
        )
        .await
        .unwrap();
    assert!(played.runs.iter().all(|r| r.failed));
    let post = played.settled_root.clone();
    assert_eq!(read_genesis_supply(&rm, &post).await.unwrap(), supply);
    assert_eq!(
        balance(&rm, &post, &alice).await,
        100_000 - small(played.settlement.debited())
    );
    assert_eq!(
        replay(&executor, &genesis, &played, block_data(&proposer))
            .await
            .settled_root,
        post
    );
}

#[tokio::test]
async fn a_grant_settles_draws_inside_its_window_in_play_and_replay() {
    let (sponsor, newcomer, proposer) = (party(), party(), party());
    let (rm, genesis) = shard(&[(&sponsor, 100_000), (&newcomer, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let at = |block_number: i64| BlockData {
        time_stamp: 1,
        block_number,
        sender: proposer.pk.clone(),
        seq_num: 1,
    };
    let grant = r#"new w(`rho:rev:wallet`), d(`rho:system:deployerId`), slot, funded in {
        w!("fundGrant", (*d, (*slot, 2, 5), 3000), *funded) |
        for (_ <- funded) { @"grant-slot"!(*slot) }
      }"#;
    let first = executor
        .execute(
            &genesis,
            vec![envelope(grant, 1, &sponsor, 50_000, 1)],
            at(1),
        )
        .await
        .unwrap();
    assert_eq!(first.settlement.transfers.len(), 1);
    let draw = format!(
        r#"new w(`rho:rev:wallet`), out in {{
             for (@slot <<- @"grant-slot") {{ w!("drawGrant", ((slot, 2, 5), "{}", 1000), *out) }}
           }}"#,
        newcomer.address
    );
    let inside = executor
        .execute(
            &first.settled_root,
            vec![envelope(&draw, 2, &newcomer, 50_000, 1)],
            at(3),
        )
        .await
        .unwrap();
    assert_eq!(inside.settlement.transfers.len(), 1);
    assert_eq!(inside.settlement.transfers[0].amount, 1_000);
    assert_eq!(
        replay(&executor, &first.settled_root, &inside, at(3))
            .await
            .settled_root,
        inside.settled_root
    );
    let late = executor
        .execute(
            &inside.settled_root,
            vec![envelope(&draw, 3, &newcomer, 50_000, 1)],
            at(9),
        )
        .await
        .unwrap();
    assert!(late.settlement.transfers.is_empty());
    assert_eq!(
        replay(&executor, &inside.settled_root, &late, at(9))
            .await
            .settled_root,
        late.settled_root
    );
}

#[tokio::test]
async fn a_stack_in_a_self_sealed_region_draws_on_the_funders_shares_pro_rata() {
    use casper::rust::v6::genesis_wallets::cells_at;
    use models::rust::casper::protocol::casper_message::Cosignature;
    use rholang::rust::interpreter::accounting::rev_stack::funders::{share, shares};
    use rholang::rust::interpreter::accounting::rev_stack::process::process_owner;
    use rholang::rust::interpreter::compiler::compiler::Compiler;

    let (alice, carol, bob, dave, erin, proposer) =
        (party(), party(), party(), party(), party(), party());
    let (rm, genesis) = shard_with_authority(
        &[
            (&alice, 100_000),
            (&carol, 100_000),
            (&bob, 100_000),
            (&dave, 100_000),
        ],
        &[&bob, &dave],
        2,
    )
    .await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let cells = vec![r#"# { @"sink"!(1) }"#; 20].join(" :: ");
    let p = format!("{cells} :: ()");
    let sink = process_owner(&Compiler::source_to_adt(r#"@"sink"!(1)"#).unwrap());
    let process = process_owner(&Compiler::source_to_adt(&p).unwrap());
    let fund = |amount: u64| {
        format!(
            r#"new w(`rho:rev:wallet`), d(`rho:system:deployerId`), ack in {{
                 w!("fund", (*d, {{ {p} }}, {amount}), *ack)
               }}"#
        )
    };
    let record = |root: StateHash| {
        let (rm, process) = (rm.clone(), process.clone());
        let (a, c) = (alice.owner.clone(), carol.owner.clone());
        async move {
            let cells = cells_at(&rm, &root).await.unwrap();
            let held: u64 = shares(&cells, &process)
                .unwrap()
                .iter()
                .map(|(_, s)| s.to_u64().unwrap())
                .sum();
            (
                share(&cells, &process, &a).unwrap().to_u64().unwrap(),
                share(&cells, &process, &c).unwrap().to_u64().unwrap(),
                held,
                read_wallet_balance(&rm, &root, &process)
                    .await
                    .unwrap()
                    .to_u64()
                    .unwrap(),
            )
        }
    };

    let funded = executor
        .execute(
            &genesis,
            vec![
                envelope(&fund(3_000), 1, &alice, 50_000, 1),
                envelope(&fund(1_000), 2, &carol, 50_000, 1),
            ],
            block_data(&proposer),
        )
        .await
        .unwrap();
    assert_eq!(
        record(funded.settled_root.clone()).await,
        (3_000, 1_000, 4_000, 4_000)
    );

    let sealed = format!("{{% {p} %}}[# {{ {p} }}]");
    let spent = executor
        .execute(
            &funded.settled_root,
            vec![envelope(&sealed, 3, &erin, 3_000, 1)],
            block_data(&proposer),
        )
        .await
        .unwrap();
    assert!(
        spent.merged[0],
        "gate {:?} failed {} overdrawn {} phlo {}",
        spent.gate.entries[0].verdict,
        spent.runs[0].failed,
        spent.overdrawn[0],
        spent.runs[0].phlo_used()
    );
    let charge = small(spent.settlement.debited());
    let (a, c, held, wallet) = record(spent.settled_root.clone()).await;
    assert_eq!(
        read_wallet_balance(&rm, &spent.settled_root, &sink)
            .await
            .unwrap()
            .to_u64()
            .unwrap(),
        20
    );
    assert_eq!(wallet, 4_000 - 20 - charge);
    assert_eq!(held, wallet);
    assert_eq!(a + c, held);
    assert!((3_000 - a).abs_diff(3 * (1_000 - c)) <= 3, "{a} {c}");
    assert_eq!(
        replay(
            &executor,
            &funded.settled_root,
            &spent,
            block_data(&proposer)
        )
        .await
        .settled_root,
        spent.settled_root
    );

    let refuse = format!(
        r#"new w(`rho:rev:wallet`), d(`rho:system:deployerId`), c(`rho:system:cosignerId:0`), ack in {{ {{% w!("refuse", ({{ {p} }}, "{}"), *ack) %}}[d (*) c] }}"#,
        carol.address
    );
    let mut quorum_data = envelope(&refuse, 4, &bob, 50_000, 1).data;
    quorum_data.required_cosigners = vec![dave.pk.bytes.to_vec()];
    let mut by_quorum = Signed::create(quorum_data, Box::new(Secp256k1), bob.sk.clone()).unwrap();
    by_quorum
        .data
        .cosignatures
        .push(Cosignature::sign(&by_quorum, &dave.sk, &Secp256k1.name()).unwrap());
    let refused = executor
        .execute(&spent.settled_root, vec![by_quorum], block_data(&proposer))
        .await
        .unwrap();
    assert_eq!(refused.settlement.transfers.len(), 1);
    assert_eq!(refused.settlement.transfers[0].amount, c);
    assert_eq!(
        balance(&rm, &refused.settled_root, &carol).await,
        balance(&rm, &spent.settled_root, &carol).await + c
    );
    assert_eq!(record(refused.settled_root.clone()).await, (a, 0, a, a));
    assert_eq!(
        replay(
            &executor,
            &spent.settled_root,
            &refused,
            block_data(&proposer)
        )
        .await
        .settled_root,
        refused.settled_root
    );
}

#[tokio::test]
async fn an_expired_grant_returns_its_funders_shares_in_play_and_replay() {
    use rholang::rust::interpreter::accounting::rev_stack::journal::Source;

    let (sponsor, carol, newcomer, anyone, proposer) =
        (party(), party(), party(), party(), party());
    let (rm, genesis) = shard(&[
        (&sponsor, 100_000),
        (&carol, 100_000),
        (&newcomer, 100_000),
        (&anyone, 100_000),
    ])
    .await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let at = |block_number: i64| BlockData {
        time_stamp: 1,
        block_number,
        sender: proposer.pk.clone(),
        seq_num: 1,
    };
    let step = |pre: StateHash, envelope: Signed<DeployData>, block: i64| {
        let (executor, rm) = (&executor, rm.clone());
        async move {
            let played = executor
                .execute(&pre, vec![envelope], at(block))
                .await
                .unwrap();
            let again = replay(executor, &pre, &played, at(block)).await;
            assert_eq!(again.settled_root, played.settled_root);
            let _ = rm;
            played
        }
    };
    let first = step(
        genesis.clone(),
        envelope(
            r#"new w(`rho:rev:wallet`), d(`rho:system:deployerId`), slot, funded in {
                 w!("fundGrant", (*d, (*slot, 2, 5), 3000), *funded) |
                 for (_ <- funded) { @"grant-slot"!!(*slot) }
               }"#,
            1,
            &sponsor,
            50_000,
            1,
        ),
        1,
    )
    .await;
    let second = step(
        first.settled_root.clone(),
        envelope(
            r#"new w(`rho:rev:wallet`), d(`rho:system:deployerId`), out in {
                 for (@slot <<- @"grant-slot") { w!("fundGrant", (*d, (slot, 2, 5), 1000), *out) }
               }"#,
            2,
            &carol,
            50_000,
            1,
        ),
        2,
    )
    .await;
    assert_eq!(second.settlement.transfers.len(), 1);
    let draw = format!(
        r#"new w(`rho:rev:wallet`), out in {{
             for (@slot <<- @"grant-slot") {{ w!("drawGrant", ((slot, 2, 5), "{}", 1000), *out) }}
           }}"#,
        newcomer.address
    );
    let third = step(
        second.settled_root.clone(),
        envelope(&draw, 3, &newcomer, 50_000, 1),
        3,
    )
    .await;
    assert_eq!(third.settlement.transfers.len(), 1);
    let back = format!(
        r#"new w(`rho:rev:wallet`), a, b in {{
             for (@slot <<- @"grant-slot") {{
               w!("returnGrant", ((slot, 2, 5), "{}"), *a) |
               w!("returnGrant", ((slot, 2, 5), "{}"), *b)
             }}
           }}"#,
        sponsor.address, carol.address
    );
    let early = step(
        third.settled_root.clone(),
        envelope(&back, 4, &anyone, 50_000, 1),
        5,
    )
    .await;
    assert!(early.settlement.transfers.is_empty());
    let late = step(
        third.settled_root.clone(),
        envelope(&back, 5, &anyone, 50_000, 1),
        9,
    )
    .await;
    let mut returned: Vec<(bool, u64)> = late
        .settlement
        .transfers
        .iter()
        .map(|t| {
            (
                matches!(t.from, Source::Share { .. }),
                t.amount.to_u64().unwrap(),
            )
        })
        .collect();
    returned.sort();
    assert_eq!(returned, vec![(true, 750), (true, 2_250)]);
    let peeked = late
        .settlement
        .surface_charges
        .iter()
        .filter(|c| c.purse == sponsor.owner)
        .map(|c| small(c.drawn))
        .sum::<u64>();
    assert_eq!(peeked, 1);
    assert_eq!(
        balance(&rm, &late.settled_root, &sponsor).await,
        balance(&rm, &third.settled_root, &sponsor).await + 2_250 - peeked
    );
    assert_eq!(
        balance(&rm, &late.settled_root, &carol).await,
        balance(&rm, &third.settled_root, &carol).await + 750
    );
}

#[tokio::test]
async fn a_process_with_new_hashes_the_same_in_every_deploy_and_is_funded_across_deploys() {
    use casper::rust::v6::genesis_wallets::cells_at;
    use models::rust::normalizer_env::with_deployer_id;
    use rholang::rust::interpreter::accounting::rev_stack::funders::{share, shares};
    use rholang::rust::interpreter::accounting::rev_stack::process::process_owner;
    use rholang::rust::interpreter::compiler::compiler::Compiler;

    let (alice, carol, bob, proposer) = (party(), party(), party(), party());
    let (rm, genesis) = shard_with_authority(
        &[(&alice, 100_000), (&carol, 100_000), (&bob, 100_000)],
        &[&bob],
        1,
    )
    .await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let p = r#"new x in { x!(1) | for (_ <- x) { @"sink"!(1) } }"#;
    let under = |party: &Party| {
        process_owner(
            &Compiler::source_to_adt_with_normalizer_env(p, with_deployer_id(&party.pk)).unwrap(),
        )
    };
    let process = process_owner(&Compiler::source_to_adt(p).unwrap());
    assert_eq!(under(&alice), process);
    assert_eq!(under(&carol), process);
    let fund = |amount: u64| {
        format!(
            r#"new w(`rho:rev:wallet`), d(`rho:system:deployerId`), ack in {{
                 w!("fund", (*d, {{ {p} }}, {amount}), *ack)
               }}"#
        )
    };
    let record = |root: StateHash| {
        let (rm, process) = (rm.clone(), process.clone());
        let (a, c) = (alice.owner.clone(), carol.owner.clone());
        async move {
            let cells = cells_at(&rm, &root).await.unwrap();
            let held: u64 = shares(&cells, &process)
                .unwrap()
                .iter()
                .map(|(_, s)| s.to_u64().unwrap())
                .sum();
            (
                share(&cells, &process, &a).unwrap().to_u64().unwrap(),
                share(&cells, &process, &c).unwrap().to_u64().unwrap(),
                held,
                read_wallet_balance(&rm, &root, &process)
                    .await
                    .unwrap()
                    .to_u64()
                    .unwrap(),
            )
        }
    };

    let first = executor
        .execute(
            &genesis,
            vec![envelope(&fund(3_000), 1, &alice, 50_000, 1)],
            block_data(&proposer),
        )
        .await
        .unwrap();
    assert_eq!(
        record(first.settled_root.clone()).await,
        (3_000, 0, 3_000, 3_000)
    );
    let second = executor
        .execute(
            &first.settled_root,
            vec![envelope(&fund(1_000), 2, &carol, 50_000, 1)],
            block_data(&proposer),
        )
        .await
        .unwrap();
    assert_eq!(
        record(second.settled_root.clone()).await,
        (3_000, 1_000, 4_000, 4_000)
    );
    assert_eq!(
        replay(
            &executor,
            &first.settled_root,
            &second,
            block_data(&proposer)
        )
        .await
        .settled_root,
        second.settled_root
    );
}

#[tokio::test]
async fn the_close_cost_is_recorded_not_charged_and_replay_checks_it() {
    use casper::rust::v6::backend::ExecutionBackend;
    use casper::rust::v6::executor::BlockExecutor;
    use casper::rust::v6::gate::Verdict;
    use casper::rust::v6::genesis_wallets::read_wallet_balance;
    use casper::rust::v6::record::ExecutionRecord;
    use models::rust::casper::protocol::casper_message::{
        BlockMessage, Body, F1r3flyState, Header, ProcessedDeploy,
    };
    use prost::bytes::Bytes;

    let proposer = party();
    let (rm, pre) = shard(&[(&proposer, 3_000)]).await;
    let block = BlockMessage {
        block_hash: Bytes::from_static(b"v6-close-cost"),
        header: Header {
            parents_hash_list: vec![],
            timestamp: 1,
            version: 1,
            extra_bytes: Bytes::new(),
            chain_id: Bytes::new(),
        },
        body: Body {
            statements: Vec::new(),
            state: F1r3flyState {
                floor: None,
                pre_state_hash: Bytes::new(),
                post_state_hash: Bytes::new(),
                bonds: vec![],
                block_number: 1,
            },
            deploys: vec![ProcessedDeploy::empty(envelope(
                ONE_COMM, 1, &proposer, 1_000, 1,
            ))],
            rejected_deploys: vec![],
            system_deploys: vec![],
            extra_bytes: Bytes::new(),
            applied_from_scope: vec![],
            merge_base: Bytes::new(),
            v6: None,
        },
        justifications: vec![],
        sender: proposer.pk.bytes.clone(),
        seq_num: 1,
        sig: Bytes::new(),
        sig_algorithm: String::new(),
        shard_id: "root".to_string(),
        extra_bytes: Bytes::new(),
    };
    let executor = BlockExecutor::new(rm.clone(), 2);
    let record = executor
        .execute(&pre, &block)
        .await
        .expect("the block executes");
    assert_eq!(record.gate()[0].verdict, Verdict::Admitted);
    assert!(record.close_phlo() > 0);
    assert_eq!(
        read_wallet_balance(&rm, record.post_root(), &proposer.owner)
            .await
            .unwrap()
            .to_u64()
            .unwrap(),
        3_000 - small(record.settlement().unwrap().debited())
            + small(record.settlement().unwrap().proposer_credit)
    );
    assert_eq!(
        &executor
            .replay(&record, &block)
            .await
            .expect("the block replays"),
        record.post_root()
    );
    let other = record.clone().with_close_phlo(record.close_phlo() + 1);
    let refused = executor
        .replay(&other, &block)
        .await
        .unwrap_err()
        .to_string();
    assert!(refused.contains("the close's cost"), "{refused}");
}

fn static_bound(term: &str) -> Option<u64> {
    use rholang::rust::interpreter::accounting::delta_sigma::DeltaEstimate;
    use rholang::rust::interpreter::compiler::compiler::Compiler;
    DeltaEstimate::of_source(&Compiler::source_to_adt(term).unwrap(), term.len() as u64).bound()
}

#[tokio::test]
async fn a_deployment_with_a_small_static_bound_commits_less_than_its_phlo_limit() {
    let (alice, proposer) = (party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let bound = static_bound(TWO_COMMS).expect("a closed linear term has a bound");
    assert!(bound < 1_000_000);
    let played = executor
        .execute(
            &pre,
            vec![envelope(TWO_COMMS, 1, &alice, 1_000_000, 3)],
            block_data(&proposer),
        )
        .await
        .expect("the block executes");
    let entry = &played.gate.entries[0];
    assert!(entry.admitted());
    assert_eq!(entry.delta, bound);
    assert_eq!(
        entry.commitments.iter().map(|c| c.amount).sum::<u64>(),
        3 * bound
    );
    assert!(played.settlement.debited() <= 3 * bound);
    assert!(!played.runs[0].failed);
    let again = replay(&executor, &pre, &played, block_data(&proposer)).await;
    assert_eq!(again.settled_root, played.settled_root);
    assert_eq!(again.settlement, played.settlement);
}

#[tokio::test]
async fn a_recursive_deployment_commits_its_phlo_limit() {
    let (alice, proposer) = (party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let recursive =
        r#"new loop in { contract loop(@n) = { if (n > 0) { loop!(n - 1) } } | loop!(3) }"#;
    assert_eq!(static_bound(recursive), None);
    let played = executor
        .execute(
            &pre,
            vec![envelope(recursive, 1, &alice, 400_000, 2)],
            block_data(&proposer),
        )
        .await
        .expect("the block executes");
    let entry = &played.gate.entries[0];
    assert_eq!(entry.delta, 400_000);
    assert_eq!(
        entry.commitments.iter().map(|c| c.amount).sum::<u64>(),
        800_000
    );
    assert!(played.settlement.debited() <= 800_000);
}

#[tokio::test]
async fn a_failed_run_pays_its_commitment_and_a_run_never_spends_more() {
    let (alice, proposer) = (party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let failing = r#"new x in { x!(1 / 0) }"#;
    let bound = static_bound(failing).expect("the term is in the estimated fragment");
    let below = (bound / 2) as i64;
    let envelopes = vec![
        envelope(failing, 1, &alice, 1_000_000, 1),
        envelope(TWO_COMMS, 2, &alice, below, 1),
    ];
    let played = executor
        .execute(&pre, envelopes, block_data(&proposer))
        .await
        .expect("the block executes");
    assert_eq!(played.gate.entries[0].delta, bound);
    assert_eq!(played.gate.entries[1].delta, below as u64);
    assert!(played.runs[0].failed);
    assert_eq!(
        played.runs[0].compute_phlo, bound,
        "a failed run records its commitment, not its phloLimit"
    );
    let failed = played
        .settlement
        .charges
        .iter()
        .find(|c| c.envelope_sig == played.gate.entries[0].envelope_sig)
        .unwrap();
    assert_eq!(
        failed.compute_rev + failed.comm_rev,
        bound,
        "a failed run pays its commitment (Decision 136)"
    );
    assert_eq!(
        failed.compute_phlo, played.runs[0].compute_phlo,
        "the record equals the debit"
    );
    assert_eq!(
        balance(&rm, &played.settled_root, &alice).await,
        100_000_000 - small(played.settlement.debits[&wallet(&alice)])
    );
    for charge in &played.settlement.charges {
        let entry = played
            .gate
            .entries
            .iter()
            .find(|e| e.envelope_sig == charge.envelope_sig)
            .unwrap();
        assert!(charge.comm_rev + charge.compute_rev <= entry.delta * charge.phlo_price);
    }
    let again = replay(&executor, &pre, &played, block_data(&proposer)).await;
    assert_eq!(again.settled_root, played.settled_root);
    assert_eq!(again.settlement, played.settlement);
    for changed in [bound - 1, bound + 1, 1_000_000] {
        let mut forged = played.processed.clone();
        forged[0].cost.cost = changed;
        assert!(
            executor
                .replay(&pre, forged, &played.gate.entries, block_data(&proposer))
                .await
                .is_err(),
            "a failed run recorded at {changed} does not replay"
        );
    }
}

#[tokio::test]
async fn the_fee_wallets_keep_one_cell_over_many_blocks() {
    use rholang::rust::interpreter::accounting::rev_stack::{wallet_channel, CellStore};

    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, mut root) = shard(&[(&alice, 1_000_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let owners = [
        alice.owner.clone(),
        bob.owner.clone(),
        proposer.owner.clone(),
        compute_wallet_owner(),
    ];
    let mut credited = [RevAmount::ZERO; 2];
    for n in 1..=5i64 {
        let term = format!(
            r#"new w(`rho:rev:wallet`), deployerId(`rho:system:deployerId`), out in {{
                 w!("transfer", (*deployerId, "{}", 10), *out)
               }}"#,
            bob.address
        );
        let played = executor
            .execute(
                &root,
                vec![envelope(&term, n, &alice, 5_000, 1)],
                block_data(&proposer),
            )
            .await
            .unwrap();
        let again = replay(&executor, &root, &played, block_data(&proposer)).await;
        assert_eq!(again.settled_root, played.settled_root);
        for (total, credit) in credited.iter_mut().zip([
            played.settlement.proposer_credit,
            played.settlement.compute_credit,
        ]) {
            *total = total.checked_add(credit).unwrap();
        }
        root = played.settled_root.clone();
        let cells = cells_at(&rm, &root).await.unwrap();
        for owner in &owners {
            assert_eq!(
                cells.get_data(&wallet_channel(owner)).len(),
                1,
                "block {n}: a wallet holds more than one cell"
            );
        }
    }
    assert_eq!(balance(&rm, &root, &bob).await, 50);
    for (owner, total) in owners[2..].iter().zip(credited) {
        assert!(!total.is_zero());
        assert_eq!(read_wallet_balance(&rm, &root, owner).await.unwrap(), total);
    }
}
