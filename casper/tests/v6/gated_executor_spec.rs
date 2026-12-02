use std::sync::Arc;

use casper::rust::genesis::contracts::vault::Vault;
use casper::rust::genesis::genesis::Genesis;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 4, plan E.1): an envelope is a
// v6.1 offer, a body entry is an ordered offered entry, and amounts are U256. The replaced lines
// were `use casper::rust::util::construct_deploy;` and
// `use models::rust::casper::protocol::casper_message::DeployData;`.
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use casper::rust::v6::executor::{EnvelopeExecutor, ExecutedBlock};
use casper::rust::v6::genesis_wallets::read_wallet_balance;
use casper::rust::v6::resource_policy::PROTOCOL_V6;
use casper::rust::v6::settle::Boxcar;
use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 12; step 5, ruling O1(b)): the tests
// that sign cosigned deploys wait for step 7 and are commented out. It was:
// use crypto::rust::signatures::signed::Signed;
use models::rust::block::state_hash::StateHash;
use models::rust::casper::protocol::casper_message::ProcessedUserDeploy;
use models::rust::casper::protocol::offered_processed_deploy::OfferedProcessedDeploy;
use models::rust::deploy_envelope::DeployEnvelope;
use rholang::rust::interpreter::accounting::rev_stack::WalletOwner;
use rholang::rust::interpreter::system_processes::BlockData;
use rholang::rust::interpreter::util::vault_address::VaultAddress;
use shared::rust::u256::U256;

use crate::helper::offered_deploy::offered_v6_shard_policy;
use crate::util::genesis_builder::GenesisBuilder;
use crate::util::rholang::resources::mk_runtime_manager;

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
    let rm = mk_runtime_manager("v6-settlement", Some(Genesis::default_mergeable_tags_arc())).await;
    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, P2-03): the shard runs protocol
    // 6, so each runtime registers `rho:rev:wallet`, as the node sets it at start.
    rm.set_protocol_v6(true);
    let (_, _, mut genesis) = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
    genesis.version = PROTOCOL_V6;
    genesis.vaults = funded
        .iter()
        .map(|(p, balance)| Vault {
            vault_address: VaultAddress::from_public_key(&p.pk).unwrap(),
            initial_balance: shared::rust::token_amount::TokenAmount::new((*balance).into())
                .unwrap(),
        })
        .collect();
    let block =
        Genesis::create_genesis_block_with_policy(&rm, &genesis, Some(&offered_v6_shard_policy()))
            .await
            .unwrap();
    (Arc::new(rm), block.body.state.post_state_hash.clone())
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, plan E.1): the envelope is a v6.1
// offer that signs the same limit and price. It was:
// fn envelope(term: &str, ts: i64, who: &Party, limit: i64, price: i64) -> Signed<DeployData> {
//     construct_deploy::source_deploy(
//         term.to_string(),
//         ts,
//         Some(limit),
//         Some(shared::rust::token_amount::TokenAmount::new((price).into()).unwrap()),
//         Some(who.sk.clone()),
//         None,
//         Some("root".to_string()),
//     )
//     .unwrap()
// }
fn envelope(term: &str, ts: i64, who: &Party, limit: u64, price: u64) -> DeployEnvelope {
    super::v6_envelope(&who.sk, ts, term, limit, price)
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 4, plan E.1): the ordered body entry of
// a v6.1 envelope.
fn body_entry(envelope: DeployEnvelope) -> ProcessedUserDeploy {
    ProcessedUserDeploy::Offered(
        OfferedProcessedDeploy::ordered(envelope).expect("an ordered body entry"),
    )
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

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): a balance is a U256 amount. The
// replaced line was
// `async fn balance(rm: &RuntimeManager, root: &StateHash, who: &Party) -> u64 {`.
async fn balance(rm: &RuntimeManager, root: &StateHash, who: &Party) -> U256 {
    read_wallet_balance(rm, root, &who.owner).await.unwrap()
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3): checked U256 arithmetic for the
// amount assertions.
fn rev(amount: u64) -> U256 { U256::from_u64(amount) }

fn plus(left: U256, right: U256) -> U256 {
    left.checked_add(right).expect("the sum is within range")
}

fn minus(left: U256, right: U256) -> U256 {
    left.checked_sub(right)
        .expect("the difference is not negative")
}

fn total<I: IntoIterator<Item = U256>>(amounts: I) -> U256 {
    amounts.into_iter().fold(U256::ZERO, plus)
}

fn debited(settlement: &casper::rust::v6::settle::Settlement) -> U256 {
    settlement.debited().expect("the debit is within range")
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 12; step 5, ruling O1(b)): only the
// tests that need the cosigners of step 7 use this item (lane G report, section 2.5), and step 7
// restores it with them. It was:
// fn close_to(left: U256, right: U256, slack: u64) -> bool {
//     let gap = match left >= right {
//         true => minus(left, right),
//         false => minus(right, left),
//     };
//     gap <= rev(slack)
// }
// Added by the ca-canary merge of 2026-11-25 (DR-139 items 12 and 28; step 7): the item above.
fn close_to(left: U256, right: U256, slack: u64) -> bool {
    let gap = match left >= right {
        true => minus(left, right),
        false => minus(right, left),
    };
    gap <= rev(slack)
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): a v6.1 envelope that every
// party of `signers` signs, with the exact intent of `payers` (B1).
fn signed(
    signers: &[&Party],
    ts: i64,
    term: &str,
    limit: u64,
    price: u64,
    payers: &[WalletOwner],
) -> DeployEnvelope {
    let keys: Vec<&PrivateKey> = signers.iter().map(|party| &party.sk).collect();
    super::gate_spec::exact_envelope(&keys, ts, term, limit, price, payers)
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 12; step 7): the policy member index
// that `rho:system:cosignerId:<i>` gives `who` among `members` (C-2).
fn index(members: &[&Party], who: &Party) -> usize {
    let keys: Vec<&PublicKey> = members.iter().map(|party| &party.pk).collect();
    super::gate_spec::member_index(&keys, &who.pk)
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

// Added by the ca-canary merge of 2026-11-25 (DR-139 items 12 and 28; step 7): `replay` with a
// message that names the replayed block, for the step-7 tests that replay more than one block.
async fn replay_named(
    executor: &EnvelopeExecutor,
    pre: &StateHash,
    played: &ExecutedBlock,
    data: BlockData,
    block: &str,
) -> ExecutedBlock {
    executor
        .replay(pre, played.processed.clone(), &played.gate.entries, data)
        .await
        .unwrap_or_else(|error| panic!("the {block} block replays: {error:?}"))
}

fn wallet(who: &Party) -> Vec<u8> {
    rholang::rust::interpreter::accounting::rev_stack::wallet_channel_id(&who.owner)
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 7): the outcome, the failure
// class and the phlo of each run of a block, for the messages of the assertions on runs.
fn runs(played: &ExecutedBlock) -> String {
    let mut measured = Vec::with_capacity(played.runs.len());
    for run in &played.runs {
        measured.push((&run.failure, run.comm_phlo, run.byte_phlo));
    }
    format!(
        "outcomes {:?}; (failure, comm, byte) {:?}",
        played.outcomes, measured
    )
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 7): the outcome and the phlo of
// each entry of a block record, for the messages of the assertions on records.
fn recorded(record: &casper::rust::v6::block_record::BlockRecord) -> String {
    let executed = record.executed();
    let mut measured = Vec::with_capacity(executed.len());
    for entry in &executed {
        measured.push((entry.outcome, entry.comm_phlo, entry.byte_phlo));
    }
    format!("(outcome, comm, byte) {measured:?}")
}

#[tokio::test]
async fn comms_are_paid_to_the_proposer_in_the_canonical_form() {
    let (alice, bob, carol, proposer) = (party(), party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 50_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let envelopes = vec![
        // Changed by the ca-canary merge of 2026-11-25 (decision O-3, calibration): each limit is
        // the measured cost of its run: 4,860, 2,430 and 2,430 phlo. The gate refuses Carol's
        // unfunded envelope before it runs, so its limit stays. It was:
        // envelope(TWO_COMMS, 1, &alice, 1_000, 3),
        // envelope(ONE_COMM, 2, &alice, 1_000, 5),
        // envelope(ONE_COMM, 3, &bob, 1_000, 7),
        envelope(TWO_COMMS, 1, &alice, 4_860, 3),
        envelope(ONE_COMM, 2, &alice, 2_430, 5),
        envelope(ONE_COMM, 3, &bob, 2_430, 7),
        envelope(ONE_COMM, 4, &carol, 1_000, 1),
    ];
    let played = executor
        .execute(&pre, envelopes, block_data(&proposer))
        .await
        .expect("the block executes");

    assert_eq!(played.gate.admitted(), vec![true, true, true, false]);
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 7): the message names the
    // outcome and the phlo of each run. It was:
    // assert_eq!(played.merged, vec![true, true, true, false]);
    assert_eq!(
        played.merged,
        vec![true, true, true, false],
        "{}",
        runs(&played)
    );
    let comm: Vec<_> = played
        .settlement
        .charges
        .iter()
        .map(|c| c.comm_rev)
        .collect();
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the amounts are U256. The
    // replaced lines were `assert_eq!(comm, vec![2 * 3, 5, 7]);`,
    // `100_000 - debits[&wallet(&alice)]`, `50_000 - debits[&wallet(&bob)]` and
    // `assert_eq!(balance(&rm, settled, &carol).await, 0);`.
    assert_eq!(comm, vec![rev(2 * 3), rev(5), rev(7)]);
    assert!(played.settlement.is_balanced());

    let settled = &played.settled_root;
    let debits = &played.settlement.debits;
    assert_eq!(
        balance(&rm, settled, &alice).await,
        minus(rev(100_000), debits[&wallet(&alice)])
    );
    assert_eq!(
        balance(&rm, settled, &bob).await,
        minus(rev(50_000), debits[&wallet(&bob)])
    );
    assert_eq!(balance(&rm, settled, &carol).await, U256::ZERO);
    assert_eq!(
        balance(&rm, settled, &proposer).await,
        played.settlement.proposer_credit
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
        // Changed by the ca-canary merge of 2026-11-25 (decision O-3, calibration): each limit is
        // the largest measured cost of its run, 2,746 phlo with a 54-character payee address and
        // 2,430 phlo, and both prices are 1. At the old prices the two commitments, 10,668, would
        // exceed the 10,000 balance. At price 1 they hold 5,176, so the 8,000 transfer still
        // exceeds the free REV, as at the old limits. It was:
        // envelope(&transfer(8_000, "too-much"), 1, &alice, 1_000, 3),
        // envelope(ONE_COMM, 2, &alice, 1_000, 1),
        envelope(&transfer(8_000, "too-much"), 1, &alice, 2_746, 1),
        envelope(ONE_COMM, 2, &alice, 2_430, 1),
    ];
    let played = executor
        .execute(&pre, envelopes, block_data(&proposer))
        .await
        .unwrap();
    assert_eq!(played.gate.admitted(), vec![true, true]);
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced lines were
    // `assert_eq!(balance(&rm, &played.mid_root, &bob).await, 0);`,
    // `assert_eq!(balance(&rm, &played.mid_root, &alice).await, 10_000);`, `10_000 - paid`,
    // `assert_eq!(balance(&rm, settled, &bob).await, 6_000);`, `assert!(paid > 0);` and
    // `assert_eq!(balance(&rm, settled, &alice).await, 4_000 - paid);`.
    assert_eq!(balance(&rm, &played.mid_root, &bob).await, U256::ZERO);
    assert_eq!(balance(&rm, &played.mid_root, &alice).await, rev(10_000));
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the debit is a checked U256 sum.
    // let paid = played.settlement.debited();
    let paid = debited(&played.settlement);
    assert_eq!(
        balance(&rm, &played.settled_root, &alice).await,
        minus(rev(10_000), paid)
    );

    // Changed by the ca-canary merge of 2026-11-25 (decision O-3, calibration): the limit is the
    // largest measured cost of the run, 2,966 phlo with a 54-character payee address. The price is
    // 1: at price 3 the commitment would leave less than the 6,000 transfer of the 10,000 balance,
    // and the limit 1,000 at price 3 left 7,000. It was:
    // let envelopes = vec![envelope(&transfer(6_000, "fits"), 3, &alice, 1_000, 3)];
    let envelopes = vec![envelope(&transfer(6_000, "fits"), 3, &alice, 2_966, 1)];
    let played = executor
        .execute(&pre, envelopes, block_data(&proposer))
        .await
        .unwrap();
    let settled = &played.settled_root;
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 7): the message names the
    // outcome and the phlo of the run. It was:
    // assert_eq!(balance(&rm, settled, &bob).await, rev(6_000));
    assert_eq!(
        balance(&rm, settled, &bob).await,
        rev(6_000),
        "{}",
        runs(&played)
    );
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the debit is a checked U256 sum.
    // let paid = played.settlement.debited();
    let paid = debited(&played.settlement);
    assert!(!paid.is_zero());
    assert_eq!(balance(&rm, settled, &alice).await, minus(rev(4_000), paid));
    assert_eq!(played.settlement.transfers.len(), 1);
}

#[tokio::test]
async fn a_block_record_carries_the_gate_and_replays_it() {
    use casper::rust::v6::backend::ExecutionBackend;
    use casper::rust::v6::block_record::{BlockRecord, EnvelopeOutcome};
    use casper::rust::v6::executor::BlockExecutor;
    use casper::rust::v6::gate::Verdict;
    use casper::rust::v6::record::ExecutionRecord;
    use models::rust::casper::protocol::casper_message::{
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4): a body entry is an ordered v6.1
        // envelope, built by `body_entry`.
        // BlockMessage, Body, F1r3flyState, Header, ProcessedDeploy,
        BlockMessage,
        Body,
        F1r3flyState,
        Header,
    };
    use prost::bytes::Bytes;

    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000)]).await;
    let executor = BlockExecutor::new(rm.clone(), 2);
    let deploys = vec![
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4).
        // ProcessedDeploy::empty(envelope(TWO_COMMS, 1, &alice, 1_000, 3)),
        // Changed by the ca-canary merge of 2026-11-25 (decision O-3, calibration): the limit is
        // the measured cost of the run, 4,860 phlo. The other two entries keep their limits: the
        // test expects them not run and exhausted. It was:
        // body_entry(envelope(TWO_COMMS, 1, &alice, 1_000, 3)),
        body_entry(envelope(TWO_COMMS, 1, &alice, 4_860, 3)),
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4).
        // ProcessedDeploy::empty(envelope(ONE_COMM, 2, &bob, 1_000, 1)),
        body_entry(envelope(ONE_COMM, 2, &bob, 1_000, 1)),
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4).
        // ProcessedDeploy::empty(envelope(TWO_COMMS, 3, &alice, 5, 2)),
        body_entry(envelope(TWO_COMMS, 3, &alice, 5, 2)),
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
            state: F1r3flyState {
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
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 7): the message names the
    // phlo of each entry. It was:
    // assert_eq!(outcomes, vec![
    //     EnvelopeOutcome::Completed,
    //     EnvelopeOutcome::NotRun,
    //     EnvelopeOutcome::Exhausted,
    // ]);
    assert_eq!(
        outcomes,
        vec![
            EnvelopeOutcome::Completed,
            EnvelopeOutcome::NotRun,
            EnvelopeOutcome::Exhausted,
        ],
        "{}",
        recorded(&record)
    );
    assert_eq!(record.gate().len(), 3);
    let settlement = record
        .settlement()
        .expect("the record carries the settlement");
    assert!(settlement.is_balanced());
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4): a charge is found by the
    // entry's DeployIdV6. The replaced line was
    // `settlement.charged_phlo(&b.body.deploys[2].deploy.sig),`.
    assert_eq!(
        settlement.charged_phlo(b.body.deploys[2].identity_bytes()),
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
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced line was
    // `assert!(balance(&rm, record.post_root(), &proposer).await > 0);`.
    assert!(!balance(&rm, record.post_root(), &proposer).await.is_zero());

    let decoded = BlockRecord::decode(&record.encode()).unwrap();
    assert_eq!(decoded, record);
    assert_eq!(
        &executor.replay(&decoded, &b).await.unwrap(),
        record.post_root()
    );

    let mut tampered = settlement.clone();
    tampered.charges[0].comm_phlo += 1;
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the amounts are U256. The
    // replaced lines were `tampered.charges[0].comm_rev += tampered.charges[0].phlo_price;` and
    // `tampered.proposer_credit += tampered.charges[0].phlo_price;`.
    tampered.charges[0].comm_rev =
        plus(tampered.charges[0].comm_rev, tampered.charges[0].phlo_price);
    tampered.proposer_credit = plus(tampered.proposer_credit, tampered.charges[0].phlo_price);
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
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4): a body entry is an ordered v6.1
        // envelope, built by `body_entry`.
        // BlockMessage, Body, F1r3flyState, Header, ProcessedDeploy,
        BlockMessage,
        Body,
        F1r3flyState,
        Header,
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
            state: F1r3flyState {
                pre_state_hash: Bytes::new(),
                post_state_hash: Bytes::new(),
                bonds: vec![],
                block_number: 1,
            },
            deploys: vec![
                // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4).
                // ProcessedDeploy::empty(envelope(TWO_COMMS, 1, &alice, 1_000, 3)),
                // Changed by the ca-canary merge of 2026-11-25 (decision O-3, calibration): each
                // limit is the measured cost of its run: 4,860 and 2,430 phlo. It was:
                // body_entry(envelope(TWO_COMMS, 1, &alice, 1_000, 3)),
                body_entry(envelope(TWO_COMMS, 1, &alice, 4_860, 3)),
                // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4).
                // ProcessedDeploy::empty(envelope(ONE_COMM, 2, &bob, 1_000, 2)),
                // Changed by the ca-canary merge of 2026-11-25 (decision O-3, calibration). It
                // was:
                // body_entry(envelope(ONE_COMM, 2, &bob, 1_000, 2)),
                body_entry(envelope(ONE_COMM, 2, &bob, 2_430, 2)),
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
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the amounts are U256 and the
    // sums are checked. It was:
    // let moved: u64 = all.iter().map(|t| t.amount).sum();
    // assert_eq!(moved, settlement.debited());
    // let to_proposer: u64 = all
    //     .iter()
    //     .filter(|t| t.kind == TransferKind::CommCharge)
    //     .map(|t| t.amount)
    //     .sum();
    // assert_eq!(to_proposer, settlement.proposer_credit);
    // assert_eq!(to_proposer, 2 * 3 + 2);
    let moved = total(all.iter().map(|t| t.amount));
    assert_eq!(Some(moved), settlement.debited());
    let to_proposer = total(
        all.iter()
            .filter(|t| t.kind == TransferKind::CommCharge)
            .map(|t| t.amount),
    );
    assert_eq!(to_proposer, settlement.proposer_credit);
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 7): the message names the
    // outcome and the phlo of each entry. It was:
    // assert_eq!(to_proposer, rev(2 * 3 + 2));
    assert_eq!(to_proposer, rev(2 * 3 + 2), "{}", recorded(&record));
    let compute = rholang::rust::interpreter::accounting::rev_stack::wallet_channel_id(
        &compute_wallet_owner(),
    );
    assert!(all
        .iter()
        .filter(|t| t.kind == TransferKind::ComputeCharge)
        .all(|t| t.to == compute));

    let alices = wallet_history([&record], &wallet(&alice));
    assert!(alices.iter().all(|t| t.from == wallet(&alice)));
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced line was
    // `alices.iter().map(|t| t.amount).sum::<u64>(),`.
    assert_eq!(
        total(alices.iter().map(|t| t.amount)),
        settlement.debits[&wallet(&alice)]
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
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4): a body entry is an ordered v6.1
        // envelope, built by `body_entry`.
        // BlockMessage, Body, F1r3flyState, Header, ProcessedDeploy,
        BlockMessage,
        Body,
        F1r3flyState,
        Header,
    };
    use prost::bytes::Bytes;
    use rholang::rust::interpreter::rho_type::RhoBoolean;

    let (alice, bob, proposer) = (party(), party(), party());
    // Changed by the ca-canary merge of 2026-11-25 (decision O-3, calibration): Alice holds
    // 1,000,000, as each validator of pos_bond_admin_spec does, because the measured cost of the
    // run, 132,799 phlo, does not fit in 100,000. It was:
    // let (rm, pre) = shard(&[(&alice, 100_000)]).await;
    let (rm, pre) = shard(&[(&alice, 1_000_000)]).await;
    let executor = BlockExecutor::new(rm.clone(), 2);
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; step 7): a PoSV6 stake is a
    // BigInt, as in dev's PoS, and PoSV6 refuses an Int stake (request JP-1). The replaced line
    // of the term was
    // `for (@(_, PoS) <- posCh) {{ @PoS!("bond", receipt, 1000, *registered, *handleCh) }}`.
    let term = format!(
        r#"new w(`rho:rev:wallet`), rb(`rho:rev:bond`), deployerId(`rho:system:deployerId`),
               rl(`rho:registry:lookup`), posCh, sent, bonded, registered, handleCh in {{
             w!("transfer", (*deployerId, "{}", 6000), *sent) |
             rb!("bond", (*deployerId, 1000), *bonded) |
             for (@(true, receipt) <- bonded) {{
               rl!(`rho:system:pos`, *posCh) |
               for (@(_, PoS) <- posCh) {{ @PoS!("bond", receipt, 1000n, *registered, *handleCh) }}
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
            state: F1r3flyState {
                pre_state_hash: Bytes::new(),
                post_state_hash: Bytes::new(),
                bonds: vec![],
                block_number: 1,
            },
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4).
            // deploys: vec![ProcessedDeploy::empty(envelope(
            deploys: vec![body_entry(envelope(
                // Changed by the ca-canary merge of 2026-11-25 (decision O-3, calibration): the
                // limit is the largest measured cost of the run, 132,799 phlo with a 54-character
                // payee address. It was:
                // &term, 1, &alice, 48_000, 1,
                &term, 1, &alice, 132_799, 1,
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
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 7): the message names the
    // phlo of the entry. It was:
    // assert_eq!(record.executed()[0].outcome, EnvelopeOutcome::Completed);
    assert_eq!(
        record.executed()[0].outcome,
        EnvelopeOutcome::Completed,
        "{}",
        recorded(&record)
    );
    let post = record.post_root().clone();
    let settlement = record.settlement().unwrap().clone();
    assert_eq!(settlement.transfers.len(), 2);
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the amounts are U256 and the
    // arithmetic is checked. It was:
    // assert_eq!(balance(&rm, &post, &bob).await, 6_000);
    // assert_eq!(
    //     read_bond_balance(&rm, &post, &alice.pk.bytes)
    //         .await
    //         .unwrap(),
    //     1_000
    // );
    // let compute =
    //     rholang::rust::interpreter::accounting::rev_stack::compute::compute_wallet_owner();
    // let in_close = read_wallet_balance(&rm, &post, &compute).await.unwrap()
    //     - read_wallet_balance(&rm, &pre, &compute).await.unwrap()
    //     - settlement.compute_credit;
    // assert!(
    //     in_close > 0,
    //     "the handle continuation fired in the close is paid by its installer"
    // );
    // assert_eq!(
    //     balance(&rm, &post, &alice).await,
    //     100_000 - 7_000 - settlement.debited() - in_close
    // );
    // let users: Vec<_> = transfers(&record)
    //     .into_iter()
    //     .filter(|t| t.kind == TransferKind::UserTransfer)
    //     .collect();
    // assert_eq!(users.iter().map(|t| t.amount).sum::<u64>(), 7_000);
    assert_eq!(balance(&rm, &post, &bob).await, rev(6_000));
    assert_eq!(
        read_bond_balance(&rm, &post, &alice.pk.bytes)
            .await
            .unwrap(),
        rev(1_000)
    );
    let compute =
        rholang::rust::interpreter::accounting::rev_stack::compute::compute_wallet_owner();
    let in_close = minus(
        minus(
            read_wallet_balance(&rm, &post, &compute).await.unwrap(),
            read_wallet_balance(&rm, &pre, &compute).await.unwrap(),
        ),
        settlement.compute_credit,
    );
    // Changed by the ca-canary merge of 2026-11-25 (R-20; C2-2 option α,
    // case2-arbitration-record.md C2-2; F:448, Decision 119): "The close is recorded, not charged.
    // Each close records its cost $\kappa$ in the block record; charging it is enforced in a later
    // release" (F:448; Decision 119, F:575). The close checks each charge of the installer alone
    // against the installer's close hold and draws nothing, so the compute wallet gets the
    // settlement's credit only and `in_close` is 0. Block tag 22 records the firings of the handle
    // continuation, with Alice's wallet as payer, the signed phloLimit 132,799 of her envelope as
    // bound, which an unsealed continuation takes (F:365, F:366), and the work of the continuation
    // as charge (B2). The replay below compares the close's firings with tag 22. It was:
    // assert!(
    //     !in_close.is_zero(),
    //     "the handle continuation fired in the close is paid by its installer"
    // );
    assert!(
        in_close.is_zero(),
        "the close is recorded, not charged: the compute wallet got {in_close} above the credit"
    );
    let payer: [u8; 32] = wallet(&alice)
        .as_slice()
        .try_into()
        .expect("a wallet custody key has 32 bytes");
    let firings: Vec<_> = record
        .close_firings()
        .iter()
        .filter(|firing| matches!(firing.payer.as_slice(), [only] if *only == payer))
        .collect();
    assert!(
        !firings.is_empty(),
        "the close records a firing of the installer: {:?}",
        record.close_firings()
    );
    for firing in &firings {
        assert_eq!(
            firing.bound, 132_799,
            "the bound is the signed phloLimit: {firing:?}"
        );
        assert!(
            !firing.exhausted,
            "each charge passed the check against the hold: {firing:?}"
        );
        assert!(firing.charged <= firing.bound, "{firing:?}");
    }
    let charged = firings.iter().fold(0u64, |sum, firing| {
        sum.checked_add(firing.charged)
            .expect("the summed charge is within range")
    });
    assert!(
        charged > 0,
        "the firings record the work of the continuation"
    );
    assert!(
        settlement
            .owner_draws
            .iter()
            .all(|row| row.wallet != wallet(&alice)),
        "no owner draw falls on the installer's wallet"
    );
    assert_eq!(
        balance(&rm, &post, &alice).await,
        // Changed by the ca-canary merge of 2026-11-25 (decision O-3, calibration): Alice holds
        // 1,000,000. It was:
        // minus(minus(rev(100_000 - 7_000), debited(&settlement)), in_close)
        minus(
            minus(rev(1_000_000 - 7_000), debited(&settlement)),
            in_close
        )
    );
    let users: Vec<_> = transfers(&record)
        .into_iter()
        .filter(|t| t.kind == TransferKind::UserTransfer)
        .collect();
    assert_eq!(total(users.iter().map(|t| t.amount)), rev(7_000));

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
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6): the strict read
    // (`super::v6_explore`). It was:
    // let (answer, _) = rm
    //     .play_exploratory_deploy(bonded, &post, None, Vec::new())
    //     .await
    //     .unwrap();
    let answer = super::v6_explore(&rm, bonded, &post).await;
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
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced line was
    // `forged.transfers[0].amount += 1;`.
    forged.transfers[0].amount = plus(forged.transfers[0].amount, U256::ONE);
    assert!(executor
        .replay(&decoded.clone().with_settlement(forged), &b)
        .await
        .is_err());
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
        // Changed by the ca-canary merge of 2026-11-25 (decision O-3, calibration): each limit is
        // the largest measured cost of its run, 3,057 phlo with a 54-character payee address. It
        // was:
        // envelope(&transfer(&bob, 1_000), 1, &alice, 1_000, 1),
        // envelope(&transfer(&bob, 2_000), 2, &alice, 1_000, 1),
        // envelope(&transfer(&bob, 3_000), 3, &carol, 1_000, 1),
        envelope(&transfer(&bob, 1_000), 1, &alice, 3_057, 1),
        envelope(&transfer(&bob, 2_000), 2, &alice, 3_057, 1),
        envelope(&transfer(&bob, 3_000), 3, &carol, 3_057, 1),
    ];
    let played = executor
        .execute(&pre, envelopes, block_data(&proposer))
        .await
        .unwrap();
    assert_eq!(played.gate.admitted(), vec![true, true, true]);
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 7): the message names the
    // outcome and the phlo of each run. It was:
    // assert_eq!(played.merged, vec![true, false, true]);
    // Changed by the ca-canary merge of 2026-11-25 (R-20; F:594, r28:650, Decision 49): the
    // publications replace Decision 45, "One native payer per wallet per block", with Decision 49
    // (F:594, the table of superseded decisions): "Owner draws are admitted cumulatively, in block
    // order, before the merge; this replaces the earlier rule of one native payer per wallet per
    // block (Decisions 45, 49)" (r28:650). Each native move is checked alone against the wallet's
    // balance less what the block holds against it (r28:650; Decision 48, F:512), and Alice holds
    // enough for both of her transfers, so all three runs merge. It was:
    // assert_eq!(played.merged, vec![true, false, true], "{}", runs(&played));
    assert_eq!(played.merged, vec![true, true, true], "{}", runs(&played));
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the amounts are U256. The
    // replaced lines were `let moved: Vec<u64> = played`,
    // `assert_eq!(moved, vec![1_000, 3_000]);`,
    // `assert_eq!(balance(&rm, settled, &bob).await, 4_000);` and
    // `100_000 - 1_000 - debits[&wallet(&alice)]`.
    let moved: Vec<U256> = played
        .settlement
        .transfers
        .iter()
        .map(|t| t.amount)
        .collect();
    // Changed by the ca-canary merge of 2026-11-25 (R-20; F:594, r28:650, Decision 49): the three
    // transfers move. It was:
    // assert_eq!(moved, vec![rev(1_000), rev(3_000)]);
    assert_eq!(moved, vec![rev(1_000), rev(2_000), rev(3_000)]);
    let settled = &played.settled_root;
    // Changed by the ca-canary merge of 2026-11-25 (R-20; F:594, r28:650, Decision 49): Bob
    // receives the three transfers. It was:
    // assert_eq!(balance(&rm, settled, &bob).await, rev(4_000));
    assert_eq!(balance(&rm, settled, &bob).await, rev(6_000));
    let debits = &played.settlement.debits;
    assert_eq!(
        balance(&rm, settled, &alice).await,
        // Changed by the ca-canary merge of 2026-11-25 (R-20; F:594, r28:650, Decision 49): Alice's
        // wallet pays both of her transfers. It was:
        // minus(rev(100_000 - 1_000), debits[&wallet(&alice)])
        minus(rev(100_000 - 1_000 - 2_000), debits[&wallet(&alice)])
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
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4): a body entry is an ordered v6.1
        // envelope, built by `body_entry`.
        // BlockMessage, Body, F1r3flyState, Header, ProcessedDeploy,
        BlockMessage,
        Body,
        F1r3flyState,
        Header,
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
            state: F1r3flyState {
                pre_state_hash: Bytes::new(),
                post_state_hash: Bytes::new(),
                bonds: vec![],
                block_number: 1,
            },
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4).
            // deploys: vec![ProcessedDeploy::empty(envelope(
            deploys: vec![body_entry(envelope(&term, 1, &alice, 50_000, 1))],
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
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the debit is a checked U256 sum.
    // assert!(settlement.debited() > 0);
    assert!(!debited(&settlement).is_zero());
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced lines were
    // `assert_eq!(balance(&rm, &post, &bob).await, 0);`,
    // `assert_eq!(balance(&rm, &post, &carol).await, 0);` and `100_000 - settlement.debited()`.
    assert_eq!(balance(&rm, &post, &bob).await, U256::ZERO);
    assert_eq!(balance(&rm, &post, &carol).await, U256::ZERO);
    assert_eq!(
        balance(&rm, &post, &alice).await,
        minus(rev(100_000), debited(&settlement))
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
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4): a body entry is an ordered v6.1
        // envelope, built by `body_entry`.
        // BlockMessage, Body, F1r3flyState, Header, ProcessedDeploy,
        BlockMessage,
        Body,
        F1r3flyState,
        Header,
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
    let mut runtime = rm.spawn_runtime().await.unwrap();
    runtime
        .reset(&Blake2b256Hash::from_bytes_prost(&genesis_root))
        .await
        .unwrap();
    RevStacks::over_hot_store(runtime.reducer.space.hot_store().unwrap())
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3).
        // .deposit(&process, 10_000)
        .deposit(&process, rev(10_000))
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
            state: F1r3flyState {
                pre_state_hash: Bytes::new(),
                post_state_hash: Bytes::new(),
                bonds: vec![],
                block_number: 1,
            },
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4).
            // deploys: vec![ProcessedDeploy::empty(envelope(term, 1, &alice, 1_000, 1))],
            deploys: vec![body_entry(envelope(term, 1, &alice, 1_000, 1))],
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
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the debit is a checked U256 sum.
    // assert!(settlement.debited() > 0);
    assert!(!debited(&settlement).is_zero());
    assert!(settlement
        .charges
        .iter()
        .all(|c| c.wallet == wallet_channel_id(&process)));
    let post = record.post_root().clone();
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced lines were
    // `assert_eq!(balance(&rm, &post, &alice).await, 0);` and `10_000 - settlement.debited()`.
    assert_eq!(balance(&rm, &post, &alice).await, U256::ZERO);
    assert_eq!(
        read_wallet_balance(&rm, &post, &process).await.unwrap(),
        minus(rev(10_000), debited(&settlement))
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
    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, P2-03): the shard runs protocol
    // 6, so each runtime registers `rho:rev:wallet`, as the node sets it at start.
    rm.set_protocol_v6(true);
    let (_, _, mut genesis) = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
    genesis.version = PROTOCOL_V6;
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
    let block =
        Genesis::create_genesis_block_with_policy(&rm, &genesis, Some(&offered_v6_shard_policy()))
            .await
            .unwrap();
    (Arc::new(rm), block.body.state.post_state_hash.clone())
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 12; step 5, ruling O1(b)): this item
// needs the cosigners of step 7 (lane G report, section 2.5), and step 7 restores it. It was:
// #[tokio::test]
// async fn funders_are_drawn_pro_rata_and_only_the_authority_refuses_a_share_in_play_and_replay() {
//     use casper::rust::v6::genesis_wallets::cells_at;
//     use models::rust::casper::protocol::casper_message::Cosignature;
//     use rholang::rust::interpreter::accounting::rev_stack::funders::share;
//     use rholang::rust::interpreter::accounting::rev_stack::journal::Source;
//     use rholang::rust::interpreter::accounting::rev_stack::process::process_owner;
//     use rholang::rust::interpreter::compiler::compiler::Compiler;
//
//     let (alice, carol, bob, dave, erin, proposer) =
//         (party(), party(), party(), party(), party(), party());
//     let (rm, genesis) = shard_with_authority(
//         &[
//             (&alice, 100_000),
//             (&carol, 100_000),
//             (&bob, 100_000),
//             (&dave, 100_000),
//         ],
//         &[&bob, &dave],
//         2,
//     )
//     .await;
//     let executor = EnvelopeExecutor::new(rm.clone(), 2);
//     let process = process_owner(&Compiler::source_to_adt(r#"@"x"!(1)"#).unwrap());
//     let fund = |amount: u64| {
//         format!(
//             r#"new w(`rho:rev:wallet`), d(`rho:system:deployerId`), ack in {{
//                  w!("fund", (*d, {{ @"x"!(1) }}, {amount}), *ack)
//                }}"#
//         )
//     };
//     let shares_at = |root: StateHash| {
//         let rm = rm.clone();
//         let (alice, carol) = (alice.owner.clone(), carol.owner.clone());
//         let process = process.clone();
//         async move {
//             let cells = cells_at(&rm, &root).await.unwrap();
//             (
//                 share(&cells, &process, &alice).unwrap(),
//                 share(&cells, &process, &carol).unwrap(),
//                 read_wallet_balance(&rm, &root, &process).await.unwrap(),
//             )
//         }
//     };
//
//     let first = executor
//         .execute(
//             &genesis,
//             vec![
//                 envelope(&fund(3_000), 1, &alice, 50_000, 1),
//                 envelope(&fund(1_000), 2, &carol, 50_000, 1),
//             ],
//             block_data(&proposer),
//         )
//         .await
//         .unwrap();
//     assert_eq!(first.merged, vec![true, true]);
//     assert_eq!(
//         replay(&executor, &genesis, &first, block_data(&proposer))
//             .await
//             .settled_root,
//         first.settled_root
//     );
//     // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced line was
//     // `(3_000, 1_000, 4_000)`.
//     assert_eq!(
//         shares_at(first.settled_root.clone()).await,
//         (rev(3_000), rev(1_000), rev(4_000))
//     );
//
//     let sealed = r#"{% @"x"!(1) %}[# { @"x"!(1) }]"#;
//     let second = executor
//         .execute(
//             &first.settled_root,
//             vec![envelope(sealed, 3, &erin, 1_000, 1)],
//             block_data(&proposer),
//         )
//         .await
//         .unwrap();
//     // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the amounts are U256 and the
//     // arithmetic is checked. It was:
//     // let drawn = second.settlement.debited();
//     // assert!(drawn > 0);
//     // let (a, c, held) = shares_at(second.settled_root.clone()).await;
//     // assert_eq!(a + c, 4_000 - drawn);
//     // assert_eq!(held, 4_000 - drawn);
//     // let (from_alice, from_carol) = (3_000 - a, 1_000 - c);
//     // assert!(
//     //     from_alice.abs_diff(3 * from_carol) <= 3,
//     //     "{from_alice} {from_carol}"
//     // );
//     let drawn = debited(&second.settlement);
//     assert!(!drawn.is_zero());
//     let (a, c, held) = shares_at(second.settled_root.clone()).await;
//     assert_eq!(plus(a, c), minus(rev(4_000), drawn));
//     assert_eq!(held, minus(rev(4_000), drawn));
//     let (from_alice, from_carol) = (minus(rev(3_000), a), minus(rev(1_000), c));
//     assert!(
//         close_to(
//             from_alice,
//             from_carol.mul_u64(3).expect("the triple is within range"),
//             3
//         ),
//         "{from_alice} {from_carol}"
//     );
//     assert_eq!(
//         replay(
//             &executor,
//             &first.settled_root,
//             &second,
//             block_data(&proposer)
//         )
//         .await
//         .settled_root,
//         second.settled_root
//     );
//
//     let refuse = format!(
//         r#"new w(`rho:rev:wallet`), d(`rho:system:deployerId`), c(`rho:system:cosignerId:0`), ack in {{ {{% w!("refuse", ({{ @"x"!(1) }}, "{}"), *ack) %}}[d (*) c] }}"#,
//         carol.address
//     );
//     let by_bob = format!(
//         r#"new w(`rho:rev:wallet`), d(`rho:system:deployerId`), ack in {{ {{% w!("refuse", ({{ @"x"!(1) }}, "{}"), *ack) %}}[d] }}"#,
//         carol.address
//     );
//     let alone = executor
//         .execute(
//             &second.settled_root,
//             vec![envelope(&by_bob, 4, &bob, 50_000, 1)],
//             block_data(&proposer),
//         )
//         .await
//         .unwrap();
//     assert!(alone.settlement.transfers.is_empty());
//
//     let unsealed = format!(
//         r#"new w(`rho:rev:wallet`), ack in {{ w!("refuse", ({{ @"x"!(1) }}, "{}"), *ack) }}"#,
//         carol.address
//     );
//     let mut unsealed_data = envelope(&unsealed, 6, &bob, 50_000, 1).data;
//     unsealed_data.required_cosigners = vec![dave.pk.bytes.to_vec()];
//     let mut cosigned_only =
//         Signed::create(unsealed_data, Box::new(Secp256k1), bob.sk.clone()).unwrap();
//     cosigned_only
//         .data
//         .cosignatures
//         .push(Cosignature::sign(&cosigned_only, &dave.sk, &Secp256k1.name()).unwrap());
//     let outside = executor
//         .execute(
//             &second.settled_root,
//             vec![cosigned_only],
//             block_data(&proposer),
//         )
//         .await
//         .unwrap();
//     assert!(outside.settlement.transfers.is_empty());
//
//     let mut quorum_data = envelope(&refuse, 5, &bob, 50_000, 1).data;
//     quorum_data.required_cosigners = vec![dave.pk.bytes.to_vec()];
//     let mut by_quorum = Signed::create(quorum_data, Box::new(Secp256k1), bob.sk.clone()).unwrap();
//     by_quorum
//         .data
//         .cosignatures
//         .push(Cosignature::sign(&by_quorum, &dave.sk, &Secp256k1.name()).unwrap());
//     let third = executor
//         .execute(&second.settled_root, vec![by_quorum], block_data(&proposer))
//         .await
//         .unwrap();
//     assert_eq!(third.settlement.transfers.len(), 1);
//     assert!(matches!(
//         third.settlement.transfers[0].from,
//         Source::Share { .. }
//     ));
//     assert_eq!(third.settlement.transfers[0].amount, c);
//     // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced lines were
//     // `balance(&rm, &second.settled_root, &carol).await + c` and
//     // `assert_eq!(shares_at(third.settled_root.clone()).await, (a, 0, a));`.
//     assert_eq!(
//         balance(&rm, &third.settled_root, &carol).await,
//         plus(balance(&rm, &second.settled_root, &carol).await, c)
//     );
//     assert_eq!(
//         shares_at(third.settled_root.clone()).await,
//         (a, U256::ZERO, a)
//     );
//     assert_eq!(
//         replay(
//             &executor,
//             &second.settled_root,
//             &third,
//             block_data(&proposer)
//         )
//         .await
//         .settled_root,
//         third.settled_root
//     );
// }
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the test above for v6.1
// envelopes. Each envelope signs the exact intent of its paying wallets (B1): a funder pays its
// own call, the self-sealed envelope is paid by the process wallet, and an envelope that Bob and
// Dave both sign is paid by both, the components of its compound deployer (A.1). The seals name
// the members by index (C-2). A v6.1 envelope has no primary signer, so the unsealed top level of
// the envelope that Bob and Dave both sign runs in the region of their compound (Q14; the implicit
// top-level seal, `opened_region` in owner_funding.rs): that refusal is the quorum's, and it
// returns Carol's share, where the test above, whose top level was Bob's alone, returned nothing.
// The self-sealed block replays after the later plays, so that a failure of that replay does not
// hide their results.
#[tokio::test]
async fn funders_are_drawn_pro_rata_and_only_the_authority_refuses_a_share_in_play_and_replay() {
    use casper::rust::v6::genesis_wallets::cells_at;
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
    let process =
        process_owner(&Compiler::source_to_adt(r#"@"x"!(1)"#).expect("the process compiles"));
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
            let cells = cells_at(&rm, &root).await.expect("the cells of the root");
            (
                share(&cells, &process, &alice).expect("alice's share reads"),
                share(&cells, &process, &carol).expect("carol's share reads"),
                read_wallet_balance(&rm, &root, &process)
                    .await
                    .expect("the process wallet reads"),
            )
        }
    };

    let first = executor
        .execute(
            &genesis,
            vec![
                signed(
                    &[&alice],
                    1,
                    &fund(3_000),
                    50_000,
                    1,
                    std::slice::from_ref(&alice.owner),
                ),
                signed(
                    &[&carol],
                    2,
                    &fund(1_000),
                    50_000,
                    1,
                    std::slice::from_ref(&carol.owner),
                ),
            ],
            block_data(&proposer),
        )
        .await
        .expect("the funding block executes");
    assert_eq!(first.merged, vec![true, true]);
    assert_eq!(
        replay_named(
            &executor,
            &genesis,
            &first,
            block_data(&proposer),
            "funding"
        )
        .await
        .settled_root,
        first.settled_root
    );
    assert_eq!(
        shares_at(first.settled_root.clone()).await,
        (rev(3_000), rev(1_000), rev(4_000))
    );

    let sealed = r#"{% @"x"!(1) %}[# { @"x"!(1) }]"#;
    let second = executor
        .execute(
            &first.settled_root,
            vec![signed(
                &[&erin],
                3,
                sealed,
                1_000,
                1,
                std::slice::from_ref(&process),
            )],
            block_data(&proposer),
        )
        .await
        .expect("the self-sealed block executes");
    let drawn = debited(&second.settlement);
    assert!(!drawn.is_zero());
    let (a, c, held) = shares_at(second.settled_root.clone()).await;
    assert_eq!(plus(a, c), minus(rev(4_000), drawn));
    assert_eq!(held, minus(rev(4_000), drawn));
    let (from_alice, from_carol) = (minus(rev(3_000), a), minus(rev(1_000), c));
    assert!(
        close_to(
            from_alice,
            from_carol.mul_u64(3).expect("the triple is within range"),
            3
        ),
        "{from_alice} {from_carol}"
    );

    let members = [&bob, &dave];
    let both = [bob.owner.clone(), dave.owner.clone()];
    let refuse = format!(
        r#"new w(`rho:rev:wallet`), d(`rho:system:cosignerId:{}`), c(`rho:system:cosignerId:{}`), ack in {{ {{% w!("refuse", ({{ @"x"!(1) }}, "{}"), *ack) %}}[d (*) c] }}"#,
        index(&members, &bob),
        index(&members, &dave),
        carol.address
    );
    let by_bob = format!(
        r#"new w(`rho:rev:wallet`), d(`rho:system:deployerId`), ack in {{ {{% w!("refuse", ({{ @"x"!(1) }}, "{}"), *ack) %}}[d] }}"#,
        carol.address
    );
    let alone = executor
        .execute(
            &second.settled_root,
            vec![signed(
                &[&bob],
                4,
                &by_bob,
                50_000,
                1,
                std::slice::from_ref(&bob.owner),
            )],
            block_data(&proposer),
        )
        .await
        .expect("bob's refusal executes");
    assert!(alone.settlement.transfers.is_empty());

    let unsealed = format!(
        r#"new w(`rho:rev:wallet`), ack in {{ w!("refuse", ({{ @"x"!(1) }}, "{}"), *ack) }}"#,
        carol.address
    );
    let outside = executor
        .execute(
            &second.settled_root,
            vec![signed(&members, 6, &unsealed, 50_000, 1, &both)],
            block_data(&proposer),
        )
        .await
        .expect("the unsealed refusal executes");
    assert_eq!(outside.settlement.transfers.len(), 1);
    assert!(matches!(
        outside.settlement.transfers[0].from,
        Source::Share { .. }
    ));
    assert_eq!(outside.settlement.transfers[0].amount, c);

    let third = executor
        .execute(
            &second.settled_root,
            vec![signed(&members, 5, &refuse, 50_000, 1, &both)],
            block_data(&proposer),
        )
        .await
        .expect("the quorum's refusal executes");
    assert_eq!(third.settlement.transfers.len(), 1);
    assert!(matches!(
        third.settlement.transfers[0].from,
        Source::Share { .. }
    ));
    assert_eq!(third.settlement.transfers[0].amount, c);
    assert_eq!(
        balance(&rm, &third.settled_root, &carol).await,
        plus(balance(&rm, &second.settled_root, &carol).await, c)
    );
    assert_eq!(
        shares_at(third.settled_root.clone()).await,
        (a, U256::ZERO, a)
    );
    assert_eq!(
        replay_named(
            &executor,
            &first.settled_root,
            &second,
            block_data(&proposer),
            "self-sealed"
        )
        .await
        .settled_root,
        second.settled_root
    );
    assert_eq!(
        replay_named(
            &executor,
            &second.settled_root,
            &third,
            block_data(&proposer),
            "refusal"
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
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5): the run
    // holds its failure class (S5). The line was `assert!(played.runs.iter().all(|r| r.failed));`.
    assert!(played.runs.iter().all(|r| r.failed()));
    let post = played.settled_root.clone();
    assert_eq!(read_genesis_supply(&rm, &post).await.unwrap(), supply);
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced line was
    // `100_000 - played.settlement.debited()`.
    assert_eq!(
        balance(&rm, &post, &alice).await,
        minus(rev(100_000), debited(&played.settlement))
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
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced line was
    // `assert_eq!(inside.settlement.transfers[0].amount, 1_000);`.
    assert_eq!(inside.settlement.transfers[0].amount, rev(1_000));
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

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 12; step 5, ruling O1(b)): this item
// needs the cosigners of step 7 (lane G report, section 2.5), and step 7 restores it. It was:
// #[tokio::test]
// async fn a_stack_in_a_self_sealed_region_draws_on_the_funders_shares_pro_rata() {
//     use casper::rust::v6::genesis_wallets::cells_at;
//     use models::rust::casper::protocol::casper_message::Cosignature;
//     use rholang::rust::interpreter::accounting::rev_stack::funders::{share, shares};
//     use rholang::rust::interpreter::accounting::rev_stack::process::process_owner;
//     use rholang::rust::interpreter::compiler::compiler::Compiler;
//
//     let (alice, carol, bob, dave, erin, proposer) =
//         (party(), party(), party(), party(), party(), party());
//     let (rm, genesis) = shard_with_authority(
//         &[
//             (&alice, 100_000),
//             (&carol, 100_000),
//             (&bob, 100_000),
//             (&dave, 100_000),
//         ],
//         &[&bob, &dave],
//         2,
//     )
//     .await;
//     let executor = EnvelopeExecutor::new(rm.clone(), 2);
//     let cells = vec![r#"# { @"sink"!(1) }"#; 20].join(" :: ");
//     let p = format!("{cells} :: ()");
//     let sink = process_owner(&Compiler::source_to_adt(r#"@"sink"!(1)"#).unwrap());
//     let process = process_owner(&Compiler::source_to_adt(&p).unwrap());
//     let fund = |amount: u64| {
//         format!(
//             r#"new w(`rho:rev:wallet`), d(`rho:system:deployerId`), ack in {{
//                  w!("fund", (*d, {{ {p} }}, {amount}), *ack)
//                }}"#
//         )
//     };
//     let record = |root: StateHash| {
//         let (rm, process) = (rm.clone(), process.clone());
//         let (a, c) = (alice.owner.clone(), carol.owner.clone());
//         async move {
//             let cells = cells_at(&rm, &root).await.unwrap();
//             // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): a share is a U256 amount, and
//             // the sum is checked.
//             // let held: u64 = shares(&cells, &process)
//             let held = shares(&cells, &process)
//                 .unwrap()
//                 .iter()
//                 // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3).
//                 // .map(|(_, s)| s)
//                 .map(|(_, s)| *s)
//                 // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3).
//                 // .sum();
//                 .fold(U256::ZERO, plus);
//             (
//                 share(&cells, &process, &a).unwrap(),
//                 share(&cells, &process, &c).unwrap(),
//                 held,
//                 read_wallet_balance(&rm, &root, &process).await.unwrap(),
//             )
//         }
//     };
//
//     let funded = executor
//         .execute(
//             &genesis,
//             vec![
//                 envelope(&fund(3_000), 1, &alice, 50_000, 1),
//                 envelope(&fund(1_000), 2, &carol, 50_000, 1),
//             ],
//             block_data(&proposer),
//         )
//         .await
//         .unwrap();
//     assert_eq!(
//         record(funded.settled_root.clone()).await,
//         // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the amounts are U256.
//         // (3_000, 1_000, 4_000, 4_000)
//         (rev(3_000), rev(1_000), rev(4_000), rev(4_000))
//     );
//
//     let sealed = format!("{{% {p} %}}[# {{ {p} }}]");
//     let spent = executor
//         .execute(
//             &funded.settled_root,
//             vec![envelope(&sealed, 3, &erin, 3_000, 1)],
//             block_data(&proposer),
//         )
//         .await
//         .unwrap();
//     assert!(
//         spent.merged[0],
//         "gate {:?} failed {} overdrawn {} phlo {}",
//         spent.gate.entries[0].verdict,
//         spent.runs[0].failed,
//         spent.overdrawn[0],
//         spent.runs[0].phlo_used()
//     );
//     // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the amounts are U256 and the
//     // arithmetic is checked. It was:
//     // let charge = spent.settlement.debited();
//     // let (a, c, held, wallet) = record(spent.settled_root.clone()).await;
//     // assert_eq!(
//     //     read_wallet_balance(&rm, &spent.settled_root, &sink)
//     //         .await
//     //         .unwrap(),
//     //     20
//     // );
//     // assert_eq!(wallet, 4_000 - 20 - charge);
//     // assert_eq!(held, wallet);
//     // assert_eq!(a + c, held);
//     // assert!((3_000 - a).abs_diff(3 * (1_000 - c)) <= 3, "{a} {c}");
//     let charge = debited(&spent.settlement);
//     let (a, c, held, wallet) = record(spent.settled_root.clone()).await;
//     assert_eq!(
//         read_wallet_balance(&rm, &spent.settled_root, &sink)
//             .await
//             .unwrap(),
//         rev(20)
//     );
//     assert_eq!(wallet, minus(rev(4_000 - 20), charge));
//     assert_eq!(held, wallet);
//     assert_eq!(plus(a, c), held);
//     assert!(
//         close_to(
//             minus(rev(3_000), a),
//             minus(rev(1_000), c)
//                 .mul_u64(3)
//                 .expect("the triple is within range"),
//             3
//         ),
//         "{a} {c}"
//     );
//     assert_eq!(
//         replay(
//             &executor,
//             &funded.settled_root,
//             &spent,
//             block_data(&proposer)
//         )
//         .await
//         .settled_root,
//         spent.settled_root
//     );
//
//     let refuse = format!(
//         r#"new w(`rho:rev:wallet`), d(`rho:system:deployerId`), c(`rho:system:cosignerId:0`), ack in {{ {{% w!("refuse", ({{ {p} }}, "{}"), *ack) %}}[d (*) c] }}"#,
//         carol.address
//     );
//     let mut quorum_data = envelope(&refuse, 4, &bob, 50_000, 1).data;
//     quorum_data.required_cosigners = vec![dave.pk.bytes.to_vec()];
//     let mut by_quorum = Signed::create(quorum_data, Box::new(Secp256k1), bob.sk.clone()).unwrap();
//     by_quorum
//         .data
//         .cosignatures
//         .push(Cosignature::sign(&by_quorum, &dave.sk, &Secp256k1.name()).unwrap());
//     let refused = executor
//         .execute(&spent.settled_root, vec![by_quorum], block_data(&proposer))
//         .await
//         .unwrap();
//     assert_eq!(refused.settlement.transfers.len(), 1);
//     assert_eq!(refused.settlement.transfers[0].amount, c);
//     // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced lines were
//     // `balance(&rm, &spent.settled_root, &carol).await + c` and
//     // `assert_eq!(record(refused.settled_root.clone()).await, (a, 0, a, a));`.
//     assert_eq!(
//         balance(&rm, &refused.settled_root, &carol).await,
//         plus(balance(&rm, &spent.settled_root, &carol).await, c)
//     );
//     assert_eq!(
//         record(refused.settled_root.clone()).await,
//         (a, U256::ZERO, a, a)
//     );
//     assert_eq!(
//         replay(
//             &executor,
//             &spent.settled_root,
//             &refused,
//             block_data(&proposer)
//         )
//         .await
//         .settled_root,
//         refused.settled_root
//     );
// }
// Added by the ca-canary merge of 2026-11-25 (DR-139 items 12 and 28; step 7): the test above for
// v6.1 envelopes, with the exact intents and the member indexes of the test before it (B1; C-2). A
// run keeps its failure class and its COMM and stored-byte phlo, so the message of the merge check
// shows those. The self-sealed block replays after the refusal plays, so that a failure of that
// replay does not hide its result.
#[tokio::test]
async fn a_stack_in_a_self_sealed_region_draws_on_the_funders_shares_pro_rata() {
    use casper::rust::v6::genesis_wallets::cells_at;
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
    let sink =
        process_owner(&Compiler::source_to_adt(r#"@"sink"!(1)"#).expect("the sink compiles"));
    let process = process_owner(&Compiler::source_to_adt(&p).expect("the stack compiles"));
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
            let cells = cells_at(&rm, &root).await.expect("the cells of the root");
            let held = shares(&cells, &process)
                .expect("the shares read")
                .iter()
                .map(|(_, s)| *s)
                .fold(U256::ZERO, plus);
            (
                share(&cells, &process, &a).expect("alice's share reads"),
                share(&cells, &process, &c).expect("carol's share reads"),
                held,
                read_wallet_balance(&rm, &root, &process)
                    .await
                    .expect("the process wallet reads"),
            )
        }
    };

    let funded = executor
        .execute(
            &genesis,
            vec![
                signed(
                    &[&alice],
                    1,
                    &fund(3_000),
                    50_000,
                    1,
                    std::slice::from_ref(&alice.owner),
                ),
                signed(
                    &[&carol],
                    2,
                    &fund(1_000),
                    50_000,
                    1,
                    std::slice::from_ref(&carol.owner),
                ),
            ],
            block_data(&proposer),
        )
        .await
        .expect("the funding block executes");
    assert_eq!(
        record(funded.settled_root.clone()).await,
        (rev(3_000), rev(1_000), rev(4_000), rev(4_000))
    );

    let sealed = format!("{{% {p} %}}[# {{ {p} }}]");
    let spent = executor
        .execute(
            &funded.settled_root,
            vec![signed(
                &[&erin],
                3,
                &sealed,
                3_000,
                1,
                std::slice::from_ref(&process),
            )],
            block_data(&proposer),
        )
        .await
        .expect("the self-sealed block executes");
    assert!(
        spent.merged[0],
        "gate {:?} failure {:?} overdrawn {} phlo {} + {}",
        spent.gate.entries[0].verdict,
        spent.runs[0].failure,
        spent.overdrawn[0],
        spent.runs[0].comm_phlo,
        spent.runs[0].byte_phlo
    );
    let charge = debited(&spent.settlement);
    let (a, c, held, wallet) = record(spent.settled_root.clone()).await;
    assert_eq!(
        read_wallet_balance(&rm, &spent.settled_root, &sink)
            .await
            .expect("the sink wallet reads"),
        rev(20)
    );
    assert_eq!(wallet, minus(rev(4_000 - 20), charge));
    assert_eq!(held, wallet);
    assert_eq!(plus(a, c), held);
    assert!(
        close_to(
            minus(rev(3_000), a),
            minus(rev(1_000), c)
                .mul_u64(3)
                .expect("the triple is within range"),
            3
        ),
        "{a} {c}"
    );

    let members = [&bob, &dave];
    let payers = [bob.owner.clone(), dave.owner.clone()];
    let refuse = format!(
        r#"new w(`rho:rev:wallet`), d(`rho:system:cosignerId:{}`), c(`rho:system:cosignerId:{}`), ack in {{ {{% w!("refuse", ({{ {p} }}, "{}"), *ack) %}}[d (*) c] }}"#,
        index(&members, &bob),
        index(&members, &dave),
        carol.address
    );
    let refused = executor
        .execute(
            &spent.settled_root,
            vec![signed(&members, 4, &refuse, 50_000, 1, &payers)],
            block_data(&proposer),
        )
        .await
        .expect("the quorum's refusal executes");
    assert_eq!(refused.settlement.transfers.len(), 1);
    assert_eq!(refused.settlement.transfers[0].amount, c);
    assert_eq!(
        balance(&rm, &refused.settled_root, &carol).await,
        plus(balance(&rm, &spent.settled_root, &carol).await, c)
    );
    assert_eq!(
        record(refused.settled_root.clone()).await,
        (a, U256::ZERO, a, a)
    );
    assert_eq!(
        replay_named(
            &executor,
            &funded.settled_root,
            &spent,
            block_data(&proposer),
            "self-sealed"
        )
        .await
        .settled_root,
        spent.settled_root
    );
    assert_eq!(
        replay_named(
            &executor,
            &spent.settled_root,
            &refused,
            block_data(&proposer),
            "refusal"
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
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4). The replaced line was
    // `let step = |pre: StateHash, envelope: Signed<DeployData>, block: i64| {`.
    let step = |pre: StateHash, envelope: DeployEnvelope, block: i64| {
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
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the amounts are U256, and the
    // surface draws return beside the settlement in the executed block. It was:
    // let mut returned: Vec<(bool, u64)> = late
    //     .settlement
    //     .transfers
    //     .iter()
    //     .map(|t| (matches!(t.from, Source::Share { .. }), t.amount))
    //     .collect();
    // returned.sort();
    // assert_eq!(returned, vec![(true, 750), (true, 2_250)]);
    // let peeked = late
    //     .settlement
    //     .surface_charges
    //     .iter()
    //     .filter(|c| c.purse == sponsor.owner)
    //     .map(|c| c.drawn)
    //     .sum::<u64>();
    // assert_eq!(peeked, 1);
    // assert_eq!(
    //     balance(&rm, &late.settled_root, &sponsor).await,
    //     balance(&rm, &third.settled_root, &sponsor).await + 2_250 - peeked
    // );
    // assert_eq!(
    //     balance(&rm, &late.settled_root, &carol).await,
    //     balance(&rm, &third.settled_root, &carol).await + 750
    // );
    let mut returned: Vec<(bool, U256)> = late
        .settlement
        .transfers
        .iter()
        .map(|t| (matches!(t.from, Source::Share { .. }), t.amount))
        .collect();
    returned.sort();
    assert_eq!(returned, vec![(true, rev(750)), (true, rev(2_250))]);
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5, ruling O4): the
    // owner draws are rows of the settlement (S4).
    // Changed by the ca-canary merge of 2026-11-28 (DR-139 item 14; step 7): the peek takes a datum
    // that the sponsor's deployment sent. The datum's seal is a data seal outside the seal of the
    // receive, so the sponsor pays one cell at its origin price (F:265), and the receive, whose
    // continuation is charged under its own seal (F:264), pays the transfer and trace bytes of the
    // row. Decision 59's caller metering (docs/rev-stacks/decisions/FX-2.md:45) is withdrawn
    // (F:595, r28:646). The assertion of 2026-11-25 was `assert_eq!(peeked, U256::ZERO);`: the
    // sponsor drew nothing, because the peek metered to the firing deployment (Decision 59 (1)).
    // The lines before 2026-11-25 were:
    // let peeked = total(
    //     late.surface_charges
    //         .iter()
    //         .filter(|c| c.purse == sponsor.owner)
    //         .map(|c| c.drawn),
    // );
    // assert_eq!(peeked, U256::ONE);
    let peeked = total(
        late.settlement
            .owner_draws
            .iter()
            .filter(|row| row.wallet == wallet(&sponsor))
            .map(|row| plus(row.comm_rev, row.byte_rev)),
    );
    assert_eq!(peeked, U256::ONE);
    assert_eq!(
        balance(&rm, &late.settled_root, &sponsor).await,
        minus(
            plus(
                balance(&rm, &third.settled_root, &sponsor).await,
                rev(2_250)
            ),
            peeked
        )
    );
    assert_eq!(
        balance(&rm, &late.settled_root, &carol).await,
        plus(balance(&rm, &third.settled_root, &carol).await, rev(750))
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
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): a share is a U256 amount, and
            // the sum is checked.
            // let held: u64 = shares(&cells, &process)
            let held = shares(&cells, &process)
                .unwrap()
                .iter()
                // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3).
                // .map(|(_, s)| s)
                .map(|(_, s)| *s)
                // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3).
                // .sum();
                .fold(U256::ZERO, plus);
            (
                share(&cells, &process, &a).unwrap(),
                share(&cells, &process, &c).unwrap(),
                held,
                read_wallet_balance(&rm, &root, &process).await.unwrap(),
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
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced line was
    // `(3_000, 0, 3_000, 3_000)`.
    assert_eq!(
        record(first.settled_root.clone()).await,
        (rev(3_000), U256::ZERO, rev(3_000), rev(3_000))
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
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the amounts are U256.
        // (3_000, 1_000, 4_000, 4_000)
        (rev(3_000), rev(1_000), rev(4_000), rev(4_000))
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
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4): a body entry is an ordered v6.1
        // envelope, built by `body_entry`.
        // BlockMessage, Body, F1r3flyState, Header, ProcessedDeploy,
        BlockMessage,
        Body,
        F1r3flyState,
        Header,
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
            state: F1r3flyState {
                pre_state_hash: Bytes::new(),
                post_state_hash: Bytes::new(),
                bonds: vec![],
                block_number: 1,
            },
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4).
            // deploys: vec![ProcessedDeploy::empty(envelope(
            deploys: vec![body_entry(envelope(ONE_COMM, 1, &proposer, 1_000, 1))],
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
            .unwrap(),
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced lines were
        // `3_000 - record.settlement().unwrap().debited()` and
        // `+ record.settlement().unwrap().proposer_credit`.
        plus(
            minus(rev(3_000), debited(record.settlement().unwrap())),
            record.settlement().unwrap().proposer_credit
        )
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

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the gate's bound is the
// branch estimate of the offered envelope under the shard's meter policy (S1), so the helper
// classifies the envelope that the block runs. It was:
// fn static_bound(term: &str) -> Option<u64> {
//     use rholang::rust::interpreter::accounting::delta_sigma::DeltaEstimate;
//     use rholang::rust::interpreter::compiler::compiler::Compiler;
//     DeltaEstimate::of_source(&Compiler::source_to_adt(term).unwrap(), term.len() as u64).bound()
// }
async fn static_bound(
    rm: &RuntimeManager,
    pre: &StateHash,
    offered: &DeployEnvelope,
) -> Option<u64> {
    use casper::rust::v6::meter::{classify, EnvelopeDemand, MeterSource};
    let policy = MeterSource::default()
        .policy(rm, pre)
        .await
        .expect("the meter policy reads")
        .expect("the shard holds a genesis policy");
    let runtime = rm
        .spawn_v6_runtime()
        .await
        .expect("a protocol-6 runtime spawns");
    match classify(Some(policy.as_ref()), &runtime.reducer, offered)
        .expect("the envelope classifies")
        .demand
    {
        EnvelopeDemand::Estimated(demand) => demand.bound,
        EnvelopeDemand::Unparsed | EnvelopeDemand::InvalidTerms => None,
    }
}

#[tokio::test]
async fn a_deployment_with_a_small_static_bound_commits_less_than_its_phlo_limit() {
    let (alice, proposer) = (party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the bound is the
    // estimate of the envelope that the block runs. The replaced lines were
    // `let bound = static_bound(TWO_COMMS).expect("a closed linear term has a bound");` and
    // `vec![envelope(TWO_COMMS, 1, &alice, 1_000_000, 3)],`.
    let offered = envelope(TWO_COMMS, 1, &alice, 1_000_000, 3);
    let bound = static_bound(&rm, &pre, &offered)
        .await
        .expect("a closed linear term has a bound");
    assert!(bound < 1_000_000);
    let played = executor
        .execute(&pre, vec![offered], block_data(&proposer))
        .await
        .expect("the block executes");
    let entry = &played.gate.entries[0];
    assert!(entry.admitted());
    assert_eq!(entry.delta, bound);
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced lines were
    // `entry.commitments.iter().map(|c| c.amount).sum::<u64>(),`, `3 * bound` and
    // `assert!(played.settlement.debited() <= 3 * bound);`.
    assert_eq!(
        total(entry.commitments.iter().map(|c| c.amount)),
        rev(3 * bound)
    );
    assert!(debited(&played.settlement) <= rev(3 * bound));
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5): the run
    // holds its failure class (S5). The line was `assert!(!played.runs[0].failed);`.
    assert!(!played.runs[0].failed());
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
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the bound is the
    // estimate of the envelope that the block runs. The replaced lines were
    // `assert_eq!(static_bound(recursive), None);` and
    // `vec![envelope(recursive, 1, &alice, 400_000, 2)],`.
    let offered = envelope(recursive, 1, &alice, 400_000, 2);
    assert_eq!(static_bound(&rm, &pre, &offered).await, None);
    let played = executor
        .execute(&pre, vec![offered], block_data(&proposer))
        .await
        .expect("the block executes");
    let entry = &played.gate.entries[0];
    assert_eq!(entry.delta, 400_000);
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced lines were
    // `entry.commitments.iter().map(|c| c.amount).sum::<u64>(),`, `800_000` and
    // `assert!(played.settlement.debited() <= 800_000);`.
    assert_eq!(
        total(entry.commitments.iter().map(|c| c.amount)),
        rev(800_000)
    );
    assert!(debited(&played.settlement) <= rev(800_000));
}

#[tokio::test]
async fn a_failed_run_pays_its_commitment_and_a_run_never_spends_more() {
    let (alice, proposer) = (party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let failing = r#"new x in { x!(1 / 0) }"#;
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the bound is the
    // estimate of the envelope that the block runs. The replaced lines were
    // `let bound = static_bound(failing).expect("the term is in the estimated fragment");` and
    // `envelope(failing, 1, &alice, 1_000_000, 1),`.
    let offered = envelope(failing, 1, &alice, 1_000_000, 1);
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5, re-pin R5): the step-5
    // estimator evaluates each datum with the reducer and gives no bound when the evaluation
    // fails (estimate.rs:1703-1710), so the gate commits the signed limit 1,000,000 for the
    // failing term. It was:
    // let bound = static_bound(&rm, &pre, &offered)
    //     .await
    //     .expect("the term is in the estimated fragment");
    assert_eq!(static_bound(&rm, &pre, &offered).await, None);
    let bound = 1_000_000;
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4): the signed limit is a u64. The
    // replaced lines were `let below = (bound / 2) as i64;` and
    // `assert_eq!(played.gate.entries[1].delta, below as u64);`.
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5, re-pin R5): the second
    // envelope signs half of its own bound, so its Δ is its signed limit and its run is out of
    // phlo. It was:
    // let below = bound / 2;
    let below = static_bound(&rm, &pre, &envelope(TWO_COMMS, 2, &alice, 1_000_000, 1))
        .await
        .expect("the term is in the estimated fragment")
        / 2;
    let envelopes = vec![offered, envelope(TWO_COMMS, 2, &alice, below, 1)];
    let played = executor
        .execute(&pre, envelopes, block_data(&proposer))
        .await
        .expect("the block executes");
    assert_eq!(played.gate.entries[0].delta, bound);
    assert_eq!(played.gate.entries[1].delta, below);
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5): the run
    // holds its failure class (S5). The line was `assert!(played.runs[0].failed);`.
    assert!(played.runs[0].failed());
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3, 4 and 6): a run records its
    // stored-byte phlo, charges and entries are keyed by DeployIdV6, and the amounts are U256.
    // Step 5 of the merge plan re-pins what a failed run pays under the branch meter. It was:
    // assert_eq!(
    //     played.runs[0].compute_phlo, bound,
    //     "a failed run records its commitment, not its phloLimit"
    // );
    // let failed = played
    //     .settlement
    //     .charges
    //     .iter()
    //     .find(|c| c.envelope_sig == played.gate.entries[0].envelope_sig)
    //     .unwrap();
    // assert_eq!(
    //     failed.compute_rev + failed.comm_rev,
    //     bound,
    //     "a failed run pays its commitment (Decision 136)"
    // );
    // assert_eq!(
    //     failed.compute_phlo, played.runs[0].compute_phlo,
    //     "the record equals the debit"
    // );
    // assert_eq!(
    //     balance(&rm, &played.settled_root, &alice).await,
    //     100_000_000 - played.settlement.debits[&wallet(&alice)]
    // );
    // for charge in &played.settlement.charges {
    //     let entry = played
    //         .gate
    //         .entries
    //         .iter()
    //         .find(|e| e.envelope_sig == charge.envelope_sig)
    //         .unwrap();
    //     assert!(charge.comm_rev + charge.compute_rev <= entry.delta * charge.phlo_price);
    // }
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5, re-pin R5): the
    // entry records the client usage κ, which is at most Δ, and the charge row of a failed run
    // records its commitment (S4, S5). It was:
    // assert_eq!(
    //     played.runs[0].byte_phlo, bound,
    //     "a failed run records its commitment, not its phloLimit"
    // );
    assert!(
        played.runs[0].comm_phlo + played.runs[0].byte_phlo <= bound,
        "a failed run's recorded usage is within its commitment"
    );
    let failed = played
        .settlement
        .charges
        .iter()
        .find(|c| c.deploy_id == played.gate.entries[0].deploy_id)
        .unwrap();
    assert_eq!(
        failed.comm_phlo + failed.byte_phlo,
        bound,
        "a failed run's charge row records its commitment, not its phloLimit"
    );
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6; step 5, ruling O4): a
    // charge holds its stored-byte phlo and REV under the design's names. The line was
    // `plus(failed.compute_rev, failed.comm_rev),`.
    assert_eq!(
        plus(failed.byte_rev, failed.comm_rev),
        rev(bound),
        "a failed run pays its commitment (Decision 136)"
    );
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5, re-pin R5): the
    // COMM part of a failed run's debit is its measured COMM usage, at most its share, and the
    // byte part is the rest of the commitment (S4). It was:
    // assert_eq!(
    //     failed.compute_phlo, played.runs[0].byte_phlo,
    //     "the record equals the debit"
    // );
    assert_eq!(
        failed.comm_phlo,
        played.runs[0].comm_phlo.min(bound),
        "the COMM part of the debit is the recorded COMM usage"
    );
    assert_eq!(
        balance(&rm, &played.settled_root, &alice).await,
        minus(rev(100_000_000), played.settlement.debits[&wallet(&alice)])
    );
    for charge in &played.settlement.charges {
        let entry = played
            .gate
            .entries
            .iter()
            .find(|e| e.deploy_id == charge.deploy_id)
            .unwrap();
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6; step 5, ruling O4).
        // The line was `plus(charge.comm_rev, charge.compute_rev)`.
        assert!(
            plus(charge.comm_rev, charge.byte_rev)
                <= charge
                    .phlo_price
                    .mul_u64(entry.delta)
                    .expect("the bound is within range")
        );
    }
    let again = replay(&executor, &pre, &played, block_data(&proposer)).await;
    assert_eq!(again.settled_root, played.settled_root);
    assert_eq!(again.settlement, played.settlement);
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5, re-pin R5): the
    // record holds the measured stored-byte phlo, so each forgery differs from the recorded value,
    // and the commitment itself is one of them (S5). The replaced line was
    // `for changed in [bound - 1, bound + 1, 1_000_000] {`.
    let recorded = played.processed[0].byte_phlo;
    for changed in [recorded + 1, bound, 1_000_000]
        .into_iter()
        .filter(|changed| *changed != recorded)
    {
        let mut forged = played.processed.clone();
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6): the recorded run
        // holds its stored-byte phlo. The replaced line was `forged[0].cost.cost = changed;`.
        forged[0].byte_phlo = changed;
        assert!(
            executor
                .replay(&pre, forged, &played.gate.entries, block_data(&proposer))
                .await
                .is_err(),
            "a failed run recorded at {changed} does not replay"
        );
    }
}
