use std::collections::HashMap;
use std::sync::Arc;

use casper::rust::genesis::contracts::vault::Vault;
use casper::rust::genesis::genesis::Genesis;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 4, plan E.1): a body entry is
// an ordered v6.1 envelope, and amounts are U256. The replaced lines were
// `use casper::rust::util::construct_deploy;` and the `ProcessedDeploy` import below.
use casper::rust::util::rholang::costacc::slash_deploy::SlashDeploy;
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use casper::rust::util::rholang::system_deploy_enum::SystemDeployEnum;
use casper::rust::v6::backend::ExecutionBackend;
use casper::rust::v6::block_record::{BlockRecord, EnvelopeOutcome};
use casper::rust::v6::executor::BlockExecutor;
use casper::rust::v6::genesis_wallets::{read_bond_balance, read_wallet_balance};
use casper::rust::v6::record::ExecutionRecord;
use casper::rust::v6::resource_policy::PROTOCOL_V6;
use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use models::rhoapi::Par;
use models::rust::block::state_hash::StateHash;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, Body, F1r3flyState, Header, ProcessedUserDeploy,
};
use models::rust::casper::protocol::offered_processed_deploy::OfferedProcessedDeploy;
use prost::bytes::Bytes;
use rholang::rust::interpreter::accounting::rev_stack::compute::compute_wallet_owner;
use rholang::rust::interpreter::accounting::rev_stack::WalletOwner;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): `withdrawing` reads
// a BigInt, so nothing here reads an Int. It was:
// use rholang::rust::interpreter::rho_type::{
//     RhoBigInt, RhoBoolean, RhoNumber, RhoString, RhoTuple2,
// };
use rholang::rust::interpreter::rho_type::{RhoBigInt, RhoBoolean, RhoString, RhoTuple2};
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
}

fn party() -> Party {
    let (sk, pk) = Secp256k1.new_key_pair();
    let owner = WalletOwner::from_public_key(&pk).unwrap();
    Party { sk, pk, owner }
}

async fn shard(
    funded: &[&Party],
    epoch_length: i32,
    quarantine_length: i32,
) -> (Arc<RuntimeManager>, StateHash, Vec<PublicKey>) {
    let rm = mk_runtime_manager("v6-bond-admin", Some(Genesis::default_mergeable_tags_arc())).await;
    let (_, _, mut genesis) = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
    genesis.version = PROTOCOL_V6;
    genesis.proof_of_stake.epoch_length = epoch_length;
    genesis.proof_of_stake.quarantine_length = quarantine_length;
    genesis.vaults = funded
        .iter()
        .map(|p| Vault {
            vault_address: VaultAddress::from_public_key(&p.pk).unwrap(),
            initial_balance: 1_000_000.into(),
        })
        .collect();
    let block =
        Genesis::create_genesis_block_with_policy(&rm, &genesis, Some(&offered_v6_shard_policy()))
            .await
            .unwrap();
    let validators = genesis
        .proof_of_stake
        .validators
        .iter()
        .map(|v| v.pk.clone())
        .collect();
    (
        Arc::new(rm),
        block.body.state.post_state_hash.clone(),
        validators,
    )
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, plan E.1): the body entry is an
// ordered v6.1 envelope with the same signed limit and price. It was:
// fn envelope(term: &str, ts: i64, who: &Party) -> ProcessedDeploy {
//     ProcessedDeploy::empty(
//         construct_deploy::source_deploy(
//             term.to_string(),
//             ts,
//             Some(200_000),
//             Some(1.into()),
//             Some(who.sk.clone()),
//             None,
//             Some("root".to_string()),
//         )
//         .unwrap(),
//     )
// }
//
// fn block(number: i64, deploys: Vec<ProcessedDeploy>, proposer: &Party) -> BlockMessage {
// Changed by the ca-canary merge of 2026-11-25 (decision O-3, calibration): the body moved to
// `limited_envelope`, so that a test can sign the measured cost of a run above 200,000. It was:
// fn envelope(term: &str, ts: i64, who: &Party) -> ProcessedUserDeploy {
//     ProcessedUserDeploy::Offered(
//         OfferedProcessedDeploy::ordered(super::v6_envelope(&who.sk, ts, term, 200_000, 1))
//             .expect("an ordered body entry"),
//     )
// }
fn envelope(term: &str, ts: i64, who: &Party) -> ProcessedUserDeploy {
    limited_envelope(term, ts, who, 200_000)
}

// Added by the ca-canary merge of 2026-11-25 (decision O-3, calibration): `envelope` with the
// given signed limit.
fn limited_envelope(term: &str, ts: i64, who: &Party, limit: u64) -> ProcessedUserDeploy {
    ProcessedUserDeploy::Offered(
        OfferedProcessedDeploy::ordered(super::v6_envelope(&who.sk, ts, term, limit, 1))
            .expect("an ordered body entry"),
    )
}

fn block(number: i64, deploys: Vec<ProcessedUserDeploy>, proposer: &Party) -> BlockMessage {
    BlockMessage {
        block_hash: Bytes::from(format!("v6-bond-admin-{number}").into_bytes()),
        header: Header {
            parents_hash_list: vec![],
            timestamp: number,
            version: 1,
            extra_bytes: Bytes::new(),
            chain_id: Bytes::new(),
        },
        body: Body {
            state: F1r3flyState {
                pre_state_hash: Bytes::new(),
                post_state_hash: Bytes::new(),
                bonds: vec![],
                block_number: number,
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
        seq_num: number as i32,
        sig: Bytes::new(),
        sig_algorithm: String::new(),
        shard_id: "root".to_string(),
        extra_bytes: Bytes::new(),
    }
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

fn debited(settlement: &casper::rust::v6::settle::Settlement) -> U256 {
    settlement.debited().expect("the debit is within range")
}

async fn pos_bond(rm: &RuntimeManager, root: &StateHash, pk: &PublicKey) -> Option<i64> {
    let query = format!(
        r#"new ret, rl(`rho:registry:lookup`), posCh, bondsCh in {{
             rl!(`rho:system:pos`, *posCh) |
             for (@(_, PoS) <- posCh) {{
               @PoS!("getBonds", *bondsCh) |
               for (@bonds <- bondsCh) {{ ret!(bonds.getOrElse("{}".hexToBytes(), -1n)) }}
             }}
           }}"#,
        hex::encode(&pk.bytes)
    );
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6): the strict read. It was:
    // let (answer, _) = rm
    //     .play_exploratory_deploy(query, root, None, Vec::new())
    //     .await
    //     .unwrap();
    let answer = super::v6_explore(rm, query, root).await;
    RhoBigInt::unapply(&answer[0])
        .and_then(|value| i64::try_from(&value).ok())
        .filter(|b| *b >= 0)
}

async fn run_record(
    executor: &BlockExecutor,
    root: &StateHash,
    block: &BlockMessage,
) -> BlockRecord {
    let record = executor
        .execute(root, block)
        .await
        .expect("the block executes");
    for (i, entry) in record.executed().iter().enumerate() {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5, part 3b):
        // the message also gives the block and the recorded COMM and stored-byte phlo of the run.
        // The replaced lines were `"{:?}",` and
        // `record.gate().get(i).map(|g| g.verdict.clone())`.
        assert_eq!(
            entry.outcome,
            EnvelopeOutcome::Completed,
            "{:?}, block {}, run {i}, comm phlo {}, byte phlo {}",
            record.gate().get(i).map(|g| g.verdict.clone()),
            block.body.state.block_number,
            entry.comm_phlo,
            entry.byte_phlo
        );
    }
    let replayed = executor.replay(&record, block).await.unwrap();
    assert_eq!(&replayed, record.post_root());
    record
}

async fn run(executor: &BlockExecutor, root: &StateHash, block: &BlockMessage) -> StateHash {
    run_record(executor, root, block).await.post_root().clone()
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the charge is a U256 amount. The
// replaced line was
// `async fn close_work_charge(rm: &RuntimeManager, pre: &StateHash, record: &BlockRecord) -> u64 {`.
async fn close_work_charge(rm: &RuntimeManager, pre: &StateHash, record: &BlockRecord) -> U256 {
    let compute = compute_wallet_owner();
    let before = read_wallet_balance(rm, pre, &compute).await.unwrap();
    let after = read_wallet_balance(rm, record.post_root(), &compute)
        .await
        .unwrap();
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). It was:
    // after - before - record.settlement().unwrap().compute_credit
    minus(
        minus(after, before),
        record.settlement().unwrap().compute_credit,
    )
}

fn bond_term(bonds: &[(u64, u64, &str)]) -> String {
    let registrations = bonds
        .iter()
        .map(|(native, amount, stash)| {
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): PoS takes
            // a BigInt stake. The registration line of the template was:
            //                        @PoS!("bond", receipt, {amount}, *registered, *handleCh)
            format!(
                r#"new bonded, registered, handleCh in {{
                     rb!("bond", (*deployerId, {native}), *bonded) |
                     for (@(true, receipt) <- bonded) {{
                       @PoS!("bond", receipt, {amount}n, *registered, *handleCh)
                     }} |
                     for (@r <- registered) {{ @"registered-{stash}"!(r) }} |
                     for (@h <- handleCh) {{ @"{stash}"!(h) }}
                   }}"#
            )
        })
        .collect::<Vec<_>>()
        .join(" | ");
    format!(
        r#"new rb(`rho:rev:bond`), deployerId(`rho:system:deployerId`), rl(`rho:registry:lookup`), posCh in {{
             @"published-id"!(*deployerId) |
             rl!(`rho:system:pos`, *posCh) |
             for (@(_, PoS) <- posCh) {{ {registrations} }}
           }}"#
    )
}

fn with_handle(call: &str, answer: &str) -> String {
    format!(
        r#"new rb(`rho:rev:bond`), d(`rho:system:deployerId`), rl(`rho:registry:lookup`), posCh, handleCh, out in {{
             rb!("handle", *d, *handleCh) |
             for (@(true, handle) <- handleCh) {{
               rl!(`rho:system:pos`, *posCh) |
               for (@(_, PoS) <- posCh) {{ {call} | for (@r <- out) {{ @"{answer}"!(r) }} }}
             }}
           }}"#
    )
}

async fn data(rm: &RuntimeManager, root: &StateHash, channel: &str) -> Vec<Par> {
    rm.get_data(root.clone(), &RhoString::create_par(channel.to_string()))
        .await
        .unwrap()
}

async fn admitted(rm: &RuntimeManager, root: &StateHash, stash: &str) -> bool {
    let answers = data(rm, root, stash).await;
    assert_eq!(answers.len(), 1, "{stash}");
    let (ok, _) = RhoTuple2::unapply(&answers[0]).unwrap();
    RhoBoolean::unapply(&ok).unwrap()
}

async fn answers(rm: &RuntimeManager, root: &StateHash, answer: &str) -> Vec<(bool, Par)> {
    data(rm, root, answer)
        .await
        .iter()
        .map(|par| match RhoTuple2::unapply(par) {
            Some((ok, value)) => (RhoBoolean::unapply(&ok).unwrap(), value),
            None => (RhoBoolean::unapply(par).unwrap(), Par::default()),
        })
        .collect()
}

#[tokio::test]
async fn a_withdrawn_bond_is_released_to_its_validator_after_quarantine() {
    let (alice, proposer) = (party(), party());
    let (rm, genesis, _) = shard(&[&alice], 1, 1).await;
    let executor = BlockExecutor::new(rm.clone(), 2);

    let bond = bond_term(&[(1_000, 1_000, "alice-handle")]);
    let bonded = run(
        &executor,
        &genesis,
        &block(1, vec![envelope(&bond, 1, &alice)], &proposer),
    )
    .await;
    assert!(admitted(&rm, &bonded, "alice-handle").await);
    assert_eq!(
        read_bond_balance(&rm, &bonded, &alice.pk.bytes)
            .await
            .unwrap(),
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): a bond balance is a U256 amount.
        // 1_000
        rev(1_000)
    );
    assert_eq!(pos_bond(&rm, &bonded, &alice.pk).await, Some(1_000));

    let withdraw = with_handle(r#"@PoS!("withdraw", handle, *out)"#, "answer");
    let withdrawn = run(
        &executor,
        &bonded,
        &block(2, vec![envelope(&withdraw, 2, &alice)], &proposer),
    )
    .await;
    assert_eq!(answers(&rm, &withdrawn, "answer").await, vec![(
        true,
        Par::default()
    )]);
    assert_eq!(pos_bond(&rm, &withdrawn, &alice.pk).await, None);
    assert_eq!(
        read_bond_balance(&rm, &withdrawn, &alice.pk.bytes)
            .await
            .unwrap(),
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): a bond balance is a U256 amount.
        // 1_000
        rev(1_000)
    );

    let quarantined = run(&executor, &withdrawn, &block(3, vec![], &proposer)).await;
    assert_eq!(
        read_bond_balance(&rm, &quarantined, &alice.pk.bytes)
            .await
            .unwrap(),
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): a bond balance is a U256 amount.
        // 1_000
        rev(1_000)
    );

    let before = read_wallet_balance(&rm, &quarantined, &alice.owner)
        .await
        .unwrap();
    let released = run(&executor, &quarantined, &block(4, vec![], &proposer)).await;
    assert_eq!(
        read_bond_balance(&rm, &released, &alice.pk.bytes)
            .await
            .unwrap(),
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): a bond balance is a U256 amount.
        // 0
        U256::ZERO
    );
    assert_eq!(
        read_wallet_balance(&rm, &released, &alice.owner)
            .await
            .unwrap(),
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): checked U256 arithmetic.
        // before + 1_000
        plus(before, rev(1_000))
    );
}

#[tokio::test]
async fn two_pos_bonds_on_one_native_bond_admit_the_first_and_release_the_rest() {
    let (alice, proposer) = (party(), party());
    let (rm, genesis, _) = shard(&[&alice], 1, 1).await;
    let executor = BlockExecutor::new(rm.clone(), 2);

    let bond = bond_term(&[(1_000, 1_000, "first"), (500, 1_000, "second")]);
    let record = run_record(
        &executor,
        &genesis,
        &block(1, vec![envelope(&bond, 1, &alice)], &proposer),
    )
    .await;
    let post = record.post_root().clone();
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the debit is an `Option<U256>`.
    // let charge = record.settlement().unwrap().debited();
    let charge = debited(record.settlement().unwrap());

    let first = admitted(&rm, &post, "first").await;
    let second = admitted(&rm, &post, "second").await;
    assert!(first != second, "exactly one is admitted");
    assert_eq!(pos_bond(&rm, &post, &alice.pk).await, Some(1_000));
    assert_eq!(
        read_bond_balance(&rm, &post, &alice.pk.bytes)
            .await
            .unwrap(),
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): a bond balance is a U256 amount.
        // 1_000
        rev(1_000)
    );
    assert_eq!(
        read_wallet_balance(&rm, &post, &alice.owner).await.unwrap(),
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): checked U256 arithmetic.
        // It was:
        // 1_000_000 - 1_500 - charge + 500 - close_work_charge(&rm, &genesis, &record).await
        minus(
            plus(minus(minus(rev(1_000_000), rev(1_500)), charge), rev(500)),
            close_work_charge(&rm, &genesis, &record).await
        )
    );
}

#[tokio::test]
async fn a_pending_bond_backed_only_by_a_withdrawn_bond_is_dropped() {
    let (alice, proposer) = (party(), party());
    let (rm, genesis, _) = shard(&[&alice], 1, 10).await;
    let executor = BlockExecutor::new(rm.clone(), 2);

    let bond = bond_term(&[(1_000, 1_000, "alice-handle")]);
    let bonded = run(
        &executor,
        &genesis,
        &block(1, vec![envelope(&bond, 1, &alice)], &proposer),
    )
    .await;
    let withdraw = with_handle(r#"@PoS!("withdraw", handle, *out)"#, "answer");
    let withdrawn = run(
        &executor,
        &bonded,
        &block(2, vec![envelope(&withdraw, 2, &alice)], &proposer),
    )
    .await;
    assert_eq!(pos_bond(&rm, &withdrawn, &alice.pk).await, None);

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): PoS takes a
    // BigInt stake. The registration line of the term was:
    //         for (@(_, PoS) <- posCh) { @PoS!("bond", receipt, 1000, *registered, *handleCh) }
    let again =
        r#"new rb(`rho:rev:bond`), deployerId(`rho:system:deployerId`), rl(`rho:registry:lookup`),
            posCh, bonded, registered, handleCh in {
          rb!("bond", (*deployerId, 1), *bonded) |
          for (@(true, receipt) <- bonded) {
            rl!(`rho:system:pos`, *posCh) |
            for (@(_, PoS) <- posCh) { @PoS!("bond", receipt, 1000n, *registered, *handleCh) }
          } |
          for (@r <- registered) { @"registered-again"!(r) } |
          for (@h <- handleCh) { @"again"!(h) }
        }"#
        .to_string();
    let before = read_wallet_balance(&rm, &withdrawn, &alice.owner)
        .await
        .unwrap();
    let record = run_record(
        &executor,
        &withdrawn,
        &block(3, vec![envelope(&again, 3, &alice)], &proposer),
    )
    .await;
    let rebonded = record.post_root().clone();
    assert!(!admitted(&rm, &rebonded, "again").await);
    assert_eq!(pos_bond(&rm, &rebonded, &alice.pk).await, None);
    assert_eq!(
        read_bond_balance(&rm, &rebonded, &alice.pk.bytes)
            .await
            .unwrap(),
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): a bond balance is a U256 amount.
        // 1_000
        rev(1_000)
    );
    assert_eq!(
        read_wallet_balance(&rm, &rebonded, &alice.owner)
            .await
            .unwrap(),
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): checked U256 arithmetic.
        // It was:
        // before
        //     - record.settlement().unwrap().debited()
        //     - close_work_charge(&rm, &withdrawn, &record).await
        minus(
            minus(before, debited(record.settlement().unwrap())),
            close_work_charge(&rm, &withdrawn, &record).await
        )
    );
}

#[tokio::test]
async fn a_published_deployer_id_does_not_act_for_its_validator() {
    let (alice, mallory, proposer) = (party(), party(), party());
    let (rm, genesis, _) = shard(&[&alice, &mallory], 1, 10).await;
    let executor = BlockExecutor::new(rm.clone(), 2);

    let bond = bond_term(&[(1_000, 1_000, "alice-handle")]);
    let bonded = run(
        &executor,
        &genesis,
        &block(1, vec![envelope(&bond, 1, &alice)], &proposer),
    )
    .await;
    assert!(admitted(&rm, &bonded, "alice-handle").await);

    let impersonate = r#"new rl(`rho:registry:lookup`), rb(`rho:rev:bond`), keccak(`rho:crypto:keccak256Hash`), posCh, imageCh, out in {
        for (@aliceId <<- @"published-id") {
          rl!(`rho:system:pos`, *posCh) |
          keccak!("secret".toByteArray(), *imageCh) |
          for (@(_, PoS) <- posCh & @image <- imageCh) {
            @PoS!("withdraw", aliceId, *out) |
            @PoS!("commitRandomImage", aliceId, image, *out) |
            @PoS!("revealRandom", aliceId, "secret".toByteArray(), *out) |
            rb!("handle", aliceId, *out) |
            new taken in {
              @PoS!("bond", aliceId, 1000, *out, *taken) |
              for (@h <- taken) { @"mallory-handle"!(h) }
            } |
            for (@r <= out) { @"answer"!(r) }
          }
        }
      }"#;
    let refused = run(
        &executor,
        &bonded,
        // Changed by the ca-canary merge of 2026-11-25 (decision O-3, calibration): the limit is
        // the measured cost of Mallory's run, 217,465 phlo. It was:
        // &block(2, vec![envelope(impersonate, 2, &mallory)], &proposer),
        &block(
            2,
            vec![limited_envelope(impersonate, 2, &mallory, 217_465)],
            &proposer,
        ),
    )
    .await;
    let refusals = answers(&rm, &refused, "answer").await;
    assert_eq!(refusals.len(), 5);
    let mut messages: Vec<_> = refusals
        .iter()
        .map(|(ok, message)| {
            assert!(!ok);
            RhoString::unapply(message).unwrap()
        })
        .collect();
    messages.sort();
    assert_eq!(messages, vec![
        "Unknown validator handle".to_string(),
        "Unknown validator handle".to_string(),
        "Unknown validator handle".to_string(),
        "expected a bond receipt from rho:rev:bond".to_string(),
        "the validator must hold the enclosing seal".to_string(),
    ]);
    assert!(
        data(&rm, &refused, "mallory-handle").await.is_empty(),
        "no handle for a published id"
    );
    assert_eq!(pos_bond(&rm, &refused, &alice.pk).await, Some(1_000));

    let own = with_handle(
        r#"new keccak(`rho:crypto:keccak256Hash`), imageCh, committed in {
             keccak!("secret".toByteArray(), *imageCh) |
             for (@image <- imageCh) {
               @PoS!("commitRandomImage", handle, image, *committed) |
               for (@c <- committed) { @PoS!("revealRandom", handle, "secret".toByteArray(), *out) | @"own-answer"!(c) }
             }
           }"#,
        "own-answer",
    );
    let acted = run(
        &executor,
        &refused,
        &block(3, vec![envelope(&own, 3, &alice)], &proposer),
    )
    .await;
    let mut own_answers = answers(&rm, &acted, "own-answer").await;
    own_answers.sort_by_key(|(ok, _)| *ok);
    assert_eq!(own_answers, vec![
        (true, Par::default()),
        (true, Par::default())
    ]);
}

#[tokio::test]
async fn a_slash_moves_the_offenders_bond_to_the_compute_wallet() {
    let proposer = party();
    let (rm, genesis, validators) = shard(&[], 1000, 50_000).await;
    let offender = validators[0].clone();
    let stake = read_bond_balance(&rm, &genesis, &offender.bytes)
        .await
        .unwrap();
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the stake is a U256 amount.
    // assert!(stake > 0);
    assert!(!stake.is_zero());
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the native stake is a U256
    // amount. It was:
    // assert_eq!(pos_bond(&rm, &genesis, &offender).await, Some(stake as i64));
    assert_eq!(
        pos_bond(&rm, &genesis, &offender).await,
        Some(i64::try_from(&num_bigint::BigInt::from(stake)).expect("the stake fits in i64"))
    );
    let compute = read_wallet_balance(&rm, &genesis, &compute_wallet_owner())
        .await
        .unwrap();

    let mut first = block(0, vec![], &proposer);
    first.sender = offender.bytes.clone();
    let mut second = first.clone();
    second.header.timestamp += 1;
    let mut evidence = models::rust::casper::protocol::casper_message::EquivocationEvidence {
        first: casper::rust::util::proto_util::block_commitment(&first),
        second: casper::rust::util::proto_util::block_commitment(&second),
    };
    if casper::rust::util::proto_util::commitment_hash(&evidence.first)
        > casper::rust::util::proto_util::commitment_hash(&evidence.second)
    {
        std::mem::swap(&mut evidence.first, &mut evidence.second);
    }
    let slash = SlashDeploy::new(evidence, proposer.pk.clone(), 1);
    let invalid = slash.cited_block_hash();
    let slash = SystemDeployEnum::Slash(slash);
    let data = BlockData {
        time_stamp: 1,
        block_number: 1,
        sender: proposer.pk.clone(),
        seq_num: 1,
    };
    let invalid_blocks = HashMap::from([(invalid.clone(), offender.bytes.clone())]);
    let (slashed, _, system) = rm
        .compute_state(
            &genesis,
            vec![],
            vec![slash],
            data.clone(),
            Some(invalid_blocks.clone()),
        )
        .await
        .expect("the slash runs");
    assert_eq!(system.len(), 1);
    assert!(!system[0].clone().failed(), "{:?}", system[0]);

    assert_eq!(
        read_bond_balance(&rm, &slashed, &offender.bytes)
            .await
            .unwrap(),
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): a bond balance is a U256 amount.
        // 0
        U256::ZERO
    );
    assert_eq!(pos_bond(&rm, &slashed, &offender).await, Some(0));
    assert_eq!(
        read_wallet_balance(&rm, &slashed, &compute_wallet_owner())
            .await
            .unwrap(),
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): checked U256 arithmetic.
        // compute + stake
        plus(compute, stake)
    );

    let replayed = rm
        .replay_compute_state(&genesis, vec![], system, &data, Some(invalid_blocks), false)
        .await
        .expect("the slash replays");
    assert_eq!(replayed, slashed);
}

#[tokio::test]
async fn a_continuation_fired_inside_the_close_is_paid_by_its_installer() {
    let (alice, proposer) = (party(), party());
    let (rm, genesis, _) = shard(&[&alice], 1, 10).await;
    let executor = BlockExecutor::new(rm.clone(), 2);
    let heavy = "new y in { y!(1) | for (_ <- y) { new z in { z!(2) | for (_ <- z) { Nil } } } }";
    let light = bond_term(&[(1_000, 1_000, "light")]);
    let loaded = light.replace(
        r#"for (@h <- handleCh) { @"light"!(h) }"#,
        &format!(r#"for (@h <- handleCh) {{ @"light"!(h) | {heavy} }}"#),
    );
    assert_ne!(loaded, light);
    let compute = compute_wallet_owner();

    let record = run_record(
        &executor,
        &genesis,
        &block(1, vec![envelope(&loaded, 1, &alice)], &proposer),
    )
    .await;
    let post = record.post_root().clone();
    assert!(admitted(&rm, &post, "light").await);
    let settlement = record.settlement().unwrap().clone();
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the debit is an `Option<U256>`.
    // let charged_in_run = settlement.debited();
    let charged_in_run = debited(&settlement);
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): checked U256 arithmetic.
    // let expected_without_close = 1_000_000 - 1_000 - charged_in_run;
    let expected_without_close = minus(minus(rev(1_000_000), rev(1_000)), charged_in_run);
    let left = read_wallet_balance(&rm, &post, &alice.owner).await.unwrap();
    // Changed by the ca-canary merge of 2026-11-25 (part 4b; C2-2 option α,
    // case2-arbitration-record.md C2-2): the close checks each charge of the installer alone
    // against the installer's close hold and draws nothing (F:448, D119: "The close is recorded,
    // not charged"), so the installer keeps the balance of the block without a close charge, and
    // the compute wallet gets the settlement's credit only (`in_close` is 0 below). The installer
    // pays for the continuation in the close's record: block tag 22 keeps the firings of the
    // continuation, with the installer's wallet as payer, the signed phloLimit 200,000 of the
    // installer's envelope as bound, which an unsealed continuation inherits (F:365, F:366), and
    // the work of the continuation as charge (B2). A charge that the hold cannot cover exhausts
    // its firing, so no firing is exhausted. The hold (`CloseHolds::hold`) is the installer's
    // close room when the Decision 49 scan of the block lists the wallet, and else its free REV at
    // the pre-state (`BlockPurses::free`); the room is the free REV less the owner draws on the
    // wallet and the REV that the kept runs move out of it. No owner draw falls on the wallet, so
    // the free REV less the bond deposit of the run is at most the hold, and the summed charge at
    // the envelope's phlo price 1 is within it. The block replays to the post-state of play
    // (`run_record`), and replay compares the close's firings with tag 22. The assertion was:
    // assert!(
    //     left < expected_without_close,
    //     "the close charged the installer"
    // );
    assert_eq!(
        left, expected_without_close,
        "the close draws nothing from the installer"
    );
    let wallet = rholang::rust::interpreter::accounting::rev_stack::wallet_channel_id(&alice.owner);
    let payer: [u8; 32] = wallet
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
            firing.bound, 200_000,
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
        "the firings charge the work of the continuation"
    );
    assert!(
        settlement
            .owner_draws
            .iter()
            .all(|row| row.wallet != wallet),
        "no owner draw falls on the installer's wallet"
    );
    let committed = record
        .gate()
        .iter()
        .flat_map(|entry| entry.commitments.iter())
        .filter(|commitment| commitment.wallet == wallet)
        .fold(U256::ZERO, |sum, commitment| plus(sum, commitment.amount));
    let floor = minus(minus(rev(1_000_000), committed), rev(1_000));
    assert!(
        rev(charged) <= floor,
        "the recorded charge {charged} is within the installer's close hold, which is at least \
         {floor}"
    );
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): checked U256 arithmetic.
    // let in_close = expected_without_close - left;
    let in_close = minus(expected_without_close, left);
    let before = read_wallet_balance(&rm, &genesis, &compute).await.unwrap();
    let after = read_wallet_balance(&rm, &post, &compute).await.unwrap();
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): checked U256 arithmetic.
    // assert_eq!(after - before, settlement.compute_credit + in_close);
    assert_eq!(
        minus(after, before),
        plus(settlement.compute_credit, in_close)
    );
}

#[tokio::test]
async fn a_bond_receipt_is_spent_by_its_first_registration() {
    let (alice, proposer) = (party(), party());
    let (rm, genesis, _) = shard(&[&alice], 1, 10).await;
    let executor = BlockExecutor::new(rm.clone(), 2);
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): PoS takes a
    // BigInt stake. The two registration lines of the term were:
    //               @PoS!("bond", receipt, 500, *first, *h1) |
    //                 @PoS!("bond", receipt, 500, *second, *h2) |
    let twice = r#"new rb(`rho:rev:bond`), d(`rho:system:deployerId`), rl(`rho:registry:lookup`),
            posCh, bonded, first, second, h1, h2 in {
          rb!("bond", (*d, 1000), *bonded) |
          for (@(true, receipt) <- bonded) {
            rl!(`rho:system:pos`, *posCh) |
            for (@(_, PoS) <- posCh) {
              @PoS!("bond", receipt, 500n, *first, *h1) |
              for (@r <- first) {
                @"first"!(r) |
                @PoS!("bond", receipt, 500n, *second, *h2) |
                for (@r2 <- second) { @"second"!(r2) }
              }
            }
          } |
          for (@h <- h1) { @"h1"!(h) } |
          for (@h <- h2) { @"h2"!(h) }
        }"#;
    let post = run(
        &executor,
        &genesis,
        &block(1, vec![envelope(twice, 1, &alice)], &proposer),
    )
    .await;
    let reply = |channel: &'static str| {
        let (rm, post) = (rm.clone(), post.clone());
        async move {
            let d = data(&rm, &post, channel).await;
            assert_eq!(d.len(), 1, "{channel}");
            let (ok, why) = RhoTuple2::unapply(&d[0]).unwrap();
            (RhoBoolean::unapply(&ok).unwrap(), RhoString::unapply(&why))
        }
    };
    assert_eq!(reply("first").await, (true, None));
    assert_eq!(
        reply("second").await,
        (
            false,
            Some("This bond receipt is already spent.".to_string())
        )
    );
    assert!(admitted(&rm, &post, "h1").await);
    assert!(data(&rm, &post, "h2").await.is_empty());
    assert_eq!(pos_bond(&rm, &post, &alice.pk).await, Some(500));
}

#[tokio::test]
async fn a_genesis_validator_takes_its_handle_at_its_own_seal() {
    let proposer = party();
    let rm = mk_runtime_manager("v6-bond-admin", Some(Genesis::default_mergeable_tags_arc())).await;
    let (validator_keys, _, mut genesis) =
        GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
    genesis.version = PROTOCOL_V6;
    let (sk, pk) = validator_keys[0].clone();
    let validator = Party {
        owner: WalletOwner::from_public_key(&pk).unwrap(),
        sk,
        pk,
    };
    genesis.vaults = vec![Vault {
        vault_address: VaultAddress::from_public_key(&validator.pk).unwrap(),
        initial_balance: 1_000_000.into(),
    }];
    let block0 =
        Genesis::create_genesis_block_with_policy(&rm, &genesis, Some(&offered_v6_shard_policy()))
            .await
            .unwrap();
    let rm = Arc::new(rm);
    let pre = block0.body.state.post_state_hash.clone();
    assert!(pos_bond(&rm, &pre, &validator.pk).await.is_some());
    let executor = BlockExecutor::new(rm.clone(), 2);
    let own = with_handle(
        r#"new keccak(`rho:crypto:keccak256Hash`), imageCh, committed in {
             keccak!("secret".toByteArray(), *imageCh) |
             for (@image <- imageCh) {
               @PoS!("commitRandomImage", handle, image, *committed) |
               for (@c <- committed) { @PoS!("revealRandom", handle, "secret".toByteArray(), *out) | @"genesis-answer"!(c) }
             }
           }"#,
        "genesis-answer",
    );
    let post = run(
        &executor,
        &pre,
        &block(1, vec![envelope(&own, 1, &validator)], &proposer),
    )
    .await;
    let mut got = answers(&rm, &post, "genesis-answer").await;
    got.sort_by_key(|(ok, _)| *ok);
    assert_eq!(got, vec![(true, Par::default()), (true, Par::default())]);
}

async fn active(rm: &RuntimeManager, root: &StateHash, pk: &PublicKey) -> bool {
    let query = format!(
        r#"new ret, rl(`rho:registry:lookup`), posCh, activeCh in {{
             rl!(`rho:system:pos`, *posCh) |
             for (@(_, PoS) <- posCh) {{
               @PoS!("getActiveValidators", *activeCh) |
               for (@active <- activeCh) {{ ret!(active.contains("{}".hexToBytes())) }}
             }}
           }}"#,
        hex::encode(&pk.bytes)
    );
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6): the strict read. It was:
    // let (answer, _) = rm
    //     .play_exploratory_deploy(query, root, None, Vec::new())
    //     .await
    //     .unwrap();
    let answer = super::v6_explore(rm, query, root).await;
    RhoBoolean::unapply(&answer[0]).unwrap()
}

#[tokio::test]
async fn an_epoch_starts_at_the_first_close_at_or_past_its_boundary() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, genesis, _) = shard(&[&alice, &bob], 3, 10).await;
    let executor = BlockExecutor::new(rm.clone(), 2);
    let bond = |stash: &str| bond_term(&[(1_000, 1_000, stash)]);

    let first = run(
        &executor,
        &genesis,
        &block(1, vec![envelope(&bond("a"), 1, &alice)], &proposer),
    )
    .await;
    assert_eq!(pos_bond(&rm, &first, &alice.pk).await, Some(1_000));
    assert!(
        !active(&rm, &first, &alice.pk).await,
        "block 1 is inside epoch 0"
    );

    let past_void = run(&executor, &first, &block(4, vec![], &proposer)).await;
    assert!(
        active(&rm, &past_void, &alice.pk).await,
        "block 3 was void, so the close of block 4 starts epoch 1"
    );

    let same_epoch = run(
        &executor,
        &past_void,
        &block(5, vec![envelope(&bond("b"), 5, &bob)], &proposer),
    )
    .await;
    assert_eq!(pos_bond(&rm, &same_epoch, &bob.pk).await, Some(1_000));
    assert!(
        !active(&rm, &same_epoch, &bob.pk).await,
        "epoch 1 starts only once"
    );

    let next = run(&executor, &same_epoch, &block(6, vec![], &proposer)).await;
    assert!(
        active(&rm, &next, &bob.pk).await,
        "block 6 is the boundary of epoch 2"
    );
}

#[tokio::test]
async fn an_epoch_close_releases_every_withdrawer_whose_quarantine_has_ended() {
    let (alice, bob, carol, proposer) = (party(), party(), party(), party());
    let (rm, genesis, _) = shard(&[&alice, &bob, &carol], 10, 0).await;
    let executor = BlockExecutor::new(rm.clone(), 2);
    let parties = [&alice, &bob, &carol];

    let mut root = genesis.clone();
    for (i, who) in parties.iter().enumerate() {
        let n = i as i64 + 1;
        let bond = bond_term(&[(1_000, 1_000, "handle")]);
        root = run(
            &executor,
            &root,
            &block(n, vec![envelope(&bond, n, who)], &proposer),
        )
        .await;
        assert_eq!(pos_bond(&rm, &root, &who.pk).await, Some(1_000));
    }
    let withdraw = with_handle(r#"@PoS!("withdraw", handle, *out)"#, "answer");
    for (i, who) in parties.iter().enumerate() {
        let n = i as i64 + 4;
        root = run(
            &executor,
            &root,
            &block(n, vec![envelope(&withdraw, n, who)], &proposer),
        )
        .await;
        let said = answers(&rm, &root, "answer").await;
        assert!(said.iter().all(|(ok, _)| *ok), "{said:?}");
    }

    assert_eq!(released(&rm, &root, &parties).await, 0);
    let inside = run(&executor, &root, &block(9, vec![], &proposer)).await;
    assert_eq!(
        released(&rm, &inside, &parties).await,
        0,
        "no release inside the epoch"
    );
    let epoch = run(&executor, &inside, &block(10, vec![], &proposer)).await;
    assert_eq!(
        released(&rm, &epoch, &parties).await,
        3,
        "the epoch close releases all three"
    );
    for who in parties {
        assert_eq!(pos_bond(&rm, &epoch, &who.pk).await, None);
    }
    let after = run(&executor, &epoch, &block(20, vec![], &proposer)).await;
    assert_eq!(released(&rm, &after, &parties).await, 3);
}

async fn released(rm: &RuntimeManager, root: &StateHash, parties: &[&Party]) -> usize {
    let mut count = 0;
    for who in parties {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): a bond balance is a U256 amount.
        // if read_bond_balance(rm, root, &who.pk.bytes).await.unwrap() == 0 {
        if read_bond_balance(rm, root, &who.pk.bytes)
            .await
            .unwrap()
            .is_zero()
        {
            count += 1;
        }
    }
    count
}

async fn move_native(
    rm: &RuntimeManager,
    root: &StateHash,
    from: &WalletOwner,
    to: &WalletOwner,
    amount: u64,
) -> StateHash {
    use rholang::rust::interpreter::accounting::rev_stack::RevStacks;
    use rholang::rust::interpreter::rho_runtime::RhoRuntime;
    use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;

    let mut runtime = rm.spawn_runtime().await.unwrap();
    runtime
        .reset(&Blake2b256Hash::from_bytes_prost(root))
        .await
        .unwrap();
    RevStacks::over_hot_store(runtime.reducer.space.hot_store().unwrap())
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): a native transfer moves a U256
        // amount.
        // .transfer(from, to, amount)
        .transfer(from, to, rev(amount))
        .unwrap();
    runtime.create_checkpoint().await.root.to_bytes_prost()
}

async fn withdrawing(rm: &RuntimeManager, root: &StateHash, pk: &PublicKey) -> Option<i64> {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): getWithdrawers
    // answers dev's shape {pk: (stake, end)}, where the stake is already the sum over the ends
    // that hold the key (lane J design section 4.4, round 1 F7). The query reads that stake. It
    // was:
    // let query = format!(
    //     r#"new ret, rl(`rho:registry:lookup`), posCh, wCh, lo, sum in {{
    //          rl!(`rho:system:pos`, *posCh) |
    //          rl!(`rho:lang:listOps`, *lo) |
    //          contract sum(@(_, entry), @acc, r) = {{ r!(acc + entry.getOrElse("{pk}".hexToBytes(), 0)) }} |
    //          for (@(_, PoS) <- posCh; @(_, ListOps) <- lo) {{
    //            @PoS!("getWithdrawers", *wCh) |
    //            for (@w <- wCh) {{ @ListOps!("fold", w.toList(), 0, *sum, *ret) }}
    //          }}
    //        }}"#,
    //     pk = hex::encode(&pk.bytes)
    // );
    let query = format!(
        r#"new ret, rl(`rho:registry:lookup`), posCh, wCh in {{
             rl!(`rho:system:pos`, *posCh) |
             for (@(_, PoS) <- posCh) {{
               @PoS!("getWithdrawers", *wCh) |
               for (@w <- wCh) {{
                 match w.getOrElse("{pk}".hexToBytes(), (0n, 0)) {{ (stake, _) => {{ ret!(stake) }} }}
               }}
             }}
           }}"#,
        pk = hex::encode(&pk.bytes)
    );
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6): the strict read. It was:
    // let (answer, _) = rm
    //     .play_exploratory_deploy(query, root, None, Vec::new())
    //     .await
    //     .unwrap();
    let answer = super::v6_explore(rm, query, root).await;
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the sum is a
    // BigInt. It was:
    // RhoNumber::unapply(&answer[0]).filter(|b| *b > 0)
    RhoBigInt::unapply(&answer[0])
        .and_then(|value| i64::try_from(&value).ok())
        .filter(|b| *b > 0)
}

#[tokio::test]
async fn a_failed_release_keeps_the_withdrawer_and_the_next_epoch_tries_again() {
    use rholang::rust::interpreter::accounting::rev_stack::bond::bond_owner;

    let (alice, proposer) = (party(), party());
    let (rm, genesis, _) = shard(&[&alice], 10, 0).await;
    let executor = BlockExecutor::new(rm.clone(), 2);
    let bond = bond_term(&[(1_000, 1_000, "handle")]);
    let bonded = run(
        &executor,
        &genesis,
        &block(1, vec![envelope(&bond, 1, &alice)], &proposer),
    )
    .await;
    let withdraw = with_handle(r#"@PoS!("withdraw", handle, *out)"#, "answer");
    let withdrawn = run(
        &executor,
        &bonded,
        &block(2, vec![envelope(&withdraw, 2, &alice)], &proposer),
    )
    .await;

    let native = bond_owner(&alice.pk.bytes);
    let elsewhere = WalletOwner::Unforgeable(vec![7; 32]);
    let drained = move_native(&rm, &withdrawn, &native, &elsewhere, 1_000).await;
    let before = read_wallet_balance(&rm, &drained, &alice.owner)
        .await
        .unwrap();

    let failed = run(&executor, &drained, &block(10, vec![], &proposer)).await;
    assert_eq!(
        pos_bond(&rm, &failed, &alice.pk).await,
        None,
        "the epoch moved the withdrawer"
    );
    assert_eq!(
        withdrawing(&rm, &failed, &alice.pk).await,
        Some(1_000),
        "the failed release keeps the withdrawer"
    );
    assert_eq!(
        read_wallet_balance(&rm, &failed, &alice.owner)
            .await
            .unwrap(),
        before
    );

    let restored = move_native(&rm, &failed, &elsewhere, &native, 1_000).await;
    let retried = run(&executor, &restored, &block(20, vec![], &proposer)).await;
    assert_eq!(
        withdrawing(&rm, &retried, &alice.pk).await,
        None,
        "the next epoch releases it"
    );
    assert_eq!(
        read_bond_balance(&rm, &retried, &alice.pk.bytes)
            .await
            .unwrap(),
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): a bond balance is a U256 amount.
        // 0
        U256::ZERO
    );
    assert_eq!(
        read_wallet_balance(&rm, &retried, &alice.owner)
            .await
            .unwrap(),
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): checked U256 arithmetic.
        // before + 1_000
        plus(before, rev(1_000))
    );
}

#[tokio::test]
async fn a_bond_made_during_quarantine_is_released_at_its_own_end_and_the_first_at_its_own() {
    let (alice, proposer) = (party(), party());
    let (rm, genesis, _) = shard(&[&alice], 10, 15).await;
    let executor = BlockExecutor::new(rm.clone(), 2);
    let withdraw = with_handle(r#"@PoS!("withdraw", handle, *out)"#, "answer");

    let b1 = run(
        &executor,
        &genesis,
        &block(
            1,
            vec![envelope(&bond_term(&[(1_000, 1_000, "first")]), 1, &alice)],
            &proposer,
        ),
    )
    .await;
    let b2 = run(
        &executor,
        &b1,
        &block(2, vec![envelope(&withdraw, 2, &alice)], &proposer),
    )
    .await;
    let moved = run(&executor, &b2, &block(10, vec![], &proposer)).await;
    assert_eq!(
        withdrawing(&rm, &moved, &alice.pk).await,
        Some(1_000),
        "quarantine ends at block 25"
    );

    let b11 = run(
        &executor,
        &moved,
        &block(
            11,
            vec![envelope(&bond_term(&[(500, 500, "again")]), 11, &alice)],
            &proposer,
        ),
    )
    .await;
    assert_eq!(pos_bond(&rm, &b11, &alice.pk).await, Some(500));
    let b12 = run(
        &executor,
        &b11,
        &block(12, vec![envelope(&withdraw, 12, &alice)], &proposer),
    )
    .await;
    let moved_again = run(&executor, &b12, &block(20, vec![], &proposer)).await;
    assert_eq!(
        withdrawing(&rm, &moved_again, &alice.pk).await,
        Some(1_500),
        "each amount has its own entry: 1,000 ending at block 25, 500 ending at block 35"
    );

    let before = read_wallet_balance(&rm, &moved_again, &alice.owner)
        .await
        .unwrap();
    let first_end = run(&executor, &moved_again, &block(30, vec![], &proposer)).await;
    assert_eq!(
        withdrawing(&rm, &first_end, &alice.pk).await,
        Some(500),
        "the 1,000 is released at its own end"
    );
    assert_eq!(
        read_wallet_balance(&rm, &first_end, &alice.owner)
            .await
            .unwrap(),
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): checked U256 arithmetic.
        // before + 1_000
        plus(before, rev(1_000))
    );
    assert_eq!(
        read_bond_balance(&rm, &first_end, &alice.pk.bytes)
            .await
            .unwrap(),
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): a bond balance is a U256 amount.
        // 500
        rev(500)
    );

    let second_end = run(&executor, &first_end, &block(40, vec![], &proposer)).await;
    assert_eq!(withdrawing(&rm, &second_end, &alice.pk).await, None);
    assert_eq!(
        read_wallet_balance(&rm, &second_end, &alice.owner)
            .await
            .unwrap(),
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): checked U256 arithmetic.
        // before + 1_500
        plus(before, rev(1_500))
    );
    assert_eq!(
        read_bond_balance(&rm, &second_end, &alice.pk.bytes)
            .await
            .unwrap(),
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): a bond balance is a U256
        // amount. It was `0,`.
        U256::ZERO,
        "nothing stays locked"
    );
}

#[tokio::test]
async fn the_active_set_expression_picks_what_the_old_loop_picked() {
    let (alice, _) = (party(), party());
    let (rm, genesis, _) = shard(&[&alice], 10, 10).await;
    for (size, active) in [(12usize, 5usize), (101, 100), (150, 100)] {
        let bonds = (0..size)
            .map(|i| {
                let pk = Secp256k1.new_key_pair().1;
                format!(r#""{}".hexToBytes(): {}"#, hex::encode(&pk.bytes), 10 + i)
            })
            .collect::<Vec<_>>()
            .join(", ");
        let query = format!(
            r#"new ret, rl(`rho:registry:lookup`), lo, mapped, fst in {{
                 contract fst(@(first, _), r) = {{ r!(first) }} |
                 rl!(`rho:lang:listOps`, *lo) |
                 for (@(_, ListOps) <- lo) {{
                   @ListOps!("map", {{{bonds}}}.toList(), *fst, *mapped) |
                   for (@pks <- mapped) {{
                     ret!((pks.take({active}).toSet(), {{{bonds}}}.keys().toList().take({active}).toSet()))
                   }}
                 }}
               }}"#
        );
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6, plan E.1): DR-134 deleted
        // `play_exploratory_deploy_with_phlo_limit`. The unmetered strict read replaces it, as in
        // merge_number_channel_spec. It was:
        // let mut ops =
        //     casper::rust::rholang::runtime::RuntimeOps::new(rm.spawn_runtime().await.unwrap());
        // let (answer, _) = ops
        //     .play_exploratory_deploy_with_phlo_limit(
        //         query,
        //         &genesis,
        //         None,
        //         1_000_000_000,
        //         Vec::new(),
        //     )
        //     .await
        //     .unwrap();
        let answer = super::v6_explore(&rm, query, &genesis).await;
        let (old, new) = RhoTuple2::unapply(&answer[0]).expect("a pair of sets");
        assert_eq!(old, new, "{size} bonds, {active} active");
    }
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): helpers of the BigInt
// stake tests (lane J design sections 4.1 and 6.1). A test that plays first checks its play
// assertions before `replay_all` replays its blocks.
async fn play(executor: &BlockExecutor, root: &StateHash, block: &BlockMessage) -> BlockRecord {
    let record = executor
        .execute(root, block)
        .await
        .expect("the block executes");
    for (i, entry) in record.executed().iter().enumerate() {
        assert_eq!(
            entry.outcome,
            EnvelopeOutcome::Completed,
            "{:?}",
            record.gate().get(i).map(|g| g.verdict.clone())
        );
    }
    record
}

async fn replay_all(executor: &BlockExecutor, played: &[(&BlockRecord, &BlockMessage)]) {
    for (record, block) in played {
        let replayed = executor
            .replay(record, block)
            .await
            .expect("the block replays");
        assert_eq!(&replayed, record.post_root());
    }
}

async fn pos_stake(
    rm: &RuntimeManager,
    root: &StateHash,
    pk: &PublicKey,
) -> Option<num_bigint::BigInt> {
    let query = format!(
        r#"new ret, rl(`rho:registry:lookup`), posCh, bondsCh in {{
             rl!(`rho:system:pos`, *posCh) |
             for (@(_, PoS) <- posCh) {{
               @PoS!("getBonds", *bondsCh) |
               for (@bonds <- bondsCh) {{ ret!(bonds.getOrElse("{}".hexToBytes(), -1n)) }}
             }}
           }}"#,
        hex::encode(&pk.bytes)
    );
    let answer = super::v6_explore(rm, query, root).await;
    RhoBigInt::unapply(&answer[0]).filter(|stake| *stake >= num_bigint::BigInt::from(0))
}

async fn big_stake_shard(
    funded: &[&Party],
    big: &num_bigint::BigInt,
) -> (Arc<RuntimeManager>, StateHash, Vec<PublicKey>) {
    let rm = mk_runtime_manager("v6-bond-admin", Some(Genesis::default_mergeable_tags_arc())).await;
    let (_, _, mut genesis) = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
    let amount = |times: u32| {
        shared::rust::token_amount::TokenAmount::new(big * times).expect("a token amount")
    };
    genesis.version = PROTOCOL_V6;
    genesis.proof_of_stake.epoch_length = 1;
    genesis.proof_of_stake.quarantine_length = 1;
    genesis.proof_of_stake.maximum_bond = amount(2);
    genesis.proof_of_stake.validators[0].stake = amount(1);
    genesis.vaults = funded
        .iter()
        .map(|p| Vault {
            vault_address: VaultAddress::from_public_key(&p.pk).expect("a valid key"),
            initial_balance: amount(3),
        })
        .collect();
    let block =
        Genesis::create_genesis_block_with_policy(&rm, &genesis, Some(&offered_v6_shard_policy()))
            .await
            .expect("the genesis block");
    let validators = genesis
        .proof_of_stake
        .validators
        .iter()
        .map(|v| v.pk.clone())
        .collect();
    (
        Arc::new(rm),
        block.body.state.post_state_hash.clone(),
        validators,
    )
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): PoS refuses an Int
/// stake with dev's text "Bond amount must be a BigInt." (lane J design sections 4.1 and 6.1). The
/// refusal spends nothing, so a BigInt registration of the same receipt is then admitted.
#[tokio::test]
async fn an_int_stake_is_refused_with_devs_message() {
    let (alice, proposer) = (party(), party());
    let (rm, genesis, _) = shard(&[&alice], 1, 10).await;
    let executor = BlockExecutor::new(rm.clone(), 2);
    let term = r#"new rb(`rho:rev:bond`), d(`rho:system:deployerId`), rl(`rho:registry:lookup`),
            posCh, bonded, int, big, h1, h2 in {
          rb!("bond", (*d, 1000), *bonded) |
          for (@(true, receipt) <- bonded) {
            rl!(`rho:system:pos`, *posCh) |
            for (@(_, PoS) <- posCh) {
              @PoS!("bond", receipt, 500, *int, *h1) |
              for (@r <- int) {
                @"int"!(r) |
                @PoS!("bond", receipt, 500n, *big, *h2) |
                for (@r2 <- big) { @"big"!(r2) }
              }
            }
          } |
          for (@h <- h1) { @"h1"!(h) } |
          for (@h <- h2) { @"h2"!(h) }
        }"#;
    let proposal = block(1, vec![envelope(term, 1, &alice)], &proposer);
    let record = play(&executor, &genesis, &proposal).await;
    let post = record.post_root().clone();
    let reply = |channel: &'static str| {
        let (rm, post) = (rm.clone(), post.clone());
        async move {
            let d = data(&rm, &post, channel).await;
            assert_eq!(d.len(), 1, "{channel}");
            let (ok, why) = RhoTuple2::unapply(&d[0]).expect("an (ok, value) reply");
            (
                RhoBoolean::unapply(&ok).expect("a boolean"),
                RhoString::unapply(&why),
            )
        }
    };
    assert_eq!(
        reply("int").await,
        (false, Some("Bond amount must be a BigInt.".to_string()))
    );
    assert_eq!(reply("big").await, (true, None));
    assert!(data(&rm, &post, "h1").await.is_empty());
    assert_eq!(pos_bond(&rm, &post, &alice.pk).await, Some(500));
    replay_all(&executor, &[(&record, &proposal)]).await;
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): a stake above
/// i64::MAX bonds, releases and slashes (lane J design sections 4.1 and 6.1). A user bonds it
/// natively and registers it with PoS, withdraws, and receives it back after the quarantine; a
/// genesis validator holds it from genesis, and the slash moves it to the compute wallet.
#[tokio::test]
async fn a_stake_above_i64_max_bonds_releases_and_slashes() {
    let big = num_bigint::BigInt::from(i64::MAX) + 1_000;
    let (alice, proposer) = (party(), party());
    let (rm, genesis, validators) = big_stake_shard(&[&alice], &big).await;
    let executor = BlockExecutor::new(rm.clone(), 2);

    let bond = format!(
        r#"new rb(`rho:rev:bond`), deployerId(`rho:system:deployerId`), rl(`rho:registry:lookup`),
               posCh, bonded, registered, handleCh in {{
             rb!("bond", (*deployerId, {big}n), *bonded) |
             for (@(true, receipt) <- bonded) {{
               rl!(`rho:system:pos`, *posCh) |
               for (@(_, PoS) <- posCh) {{ @PoS!("bond", receipt, {big}n, *registered, *handleCh) }}
             }} |
             for (@r <- registered) {{ @"registered-big"!(r) }} |
             for (@h <- handleCh) {{ @"big-handle"!(h) }}
           }}"#
    );
    let first = block(1, vec![envelope(&bond, 1, &alice)], &proposer);
    let bonded = play(&executor, &genesis, &first).await;
    assert_eq!(
        answers(&rm, bonded.post_root(), "registered-big").await,
        vec![(true, Par::default())]
    );
    let bond_balance = read_bond_balance(&rm, bonded.post_root(), &alice.pk.bytes)
        .await
        .expect("a bond balance");
    assert_eq!(num_bigint::BigInt::from(bond_balance), big);
    assert_eq!(
        pos_stake(&rm, bonded.post_root(), &alice.pk).await,
        Some(big.clone())
    );

    let withdraw = with_handle(r#"@PoS!("withdraw", handle, *out)"#, "answer");
    let second = block(2, vec![envelope(&withdraw, 2, &alice)], &proposer);
    let withdrawn = play(&executor, bonded.post_root(), &second).await;
    assert_eq!(answers(&rm, withdrawn.post_root(), "answer").await, vec![(
        true,
        Par::default()
    )]);
    assert_eq!(pos_stake(&rm, withdrawn.post_root(), &alice.pk).await, None);
    let third = block(3, vec![], &proposer);
    let quarantined = play(&executor, withdrawn.post_root(), &third).await;
    let before = read_wallet_balance(&rm, quarantined.post_root(), &alice.owner)
        .await
        .expect("a wallet balance");
    let fourth = block(4, vec![], &proposer);
    let released = play(&executor, quarantined.post_root(), &fourth).await;
    assert_eq!(
        read_bond_balance(&rm, released.post_root(), &alice.pk.bytes)
            .await
            .expect("a bond balance"),
        U256::ZERO
    );
    let after = read_wallet_balance(&rm, released.post_root(), &alice.owner)
        .await
        .expect("a wallet balance");
    assert_eq!(
        num_bigint::BigInt::from(after) - num_bigint::BigInt::from(before),
        big
    );

    let offender = validators[0].clone();
    let stake = read_bond_balance(&rm, &genesis, &offender.bytes)
        .await
        .expect("a bond balance");
    assert_eq!(num_bigint::BigInt::from(stake), big);
    assert_eq!(pos_stake(&rm, &genesis, &offender).await, Some(big.clone()));
    let compute = read_wallet_balance(&rm, &genesis, &compute_wallet_owner())
        .await
        .expect("a wallet balance");
    let mut equivocation = block(0, vec![], &proposer);
    equivocation.sender = offender.bytes.clone();
    let mut twin = equivocation.clone();
    twin.header.timestamp += 1;
    let mut evidence = models::rust::casper::protocol::casper_message::EquivocationEvidence {
        first: casper::rust::util::proto_util::block_commitment(&equivocation),
        second: casper::rust::util::proto_util::block_commitment(&twin),
    };
    if casper::rust::util::proto_util::commitment_hash(&evidence.first)
        > casper::rust::util::proto_util::commitment_hash(&evidence.second)
    {
        std::mem::swap(&mut evidence.first, &mut evidence.second);
    }
    let slash = SlashDeploy::new(evidence, proposer.pk.clone(), 1);
    let invalid = slash.cited_block_hash();
    let slash = SystemDeployEnum::Slash(slash);
    let data = BlockData {
        time_stamp: 1,
        block_number: 1,
        sender: proposer.pk.clone(),
        seq_num: 1,
    };
    let invalid_blocks = HashMap::from([(invalid, offender.bytes.clone())]);
    let (slashed, _, system) = rm
        .compute_state(
            &genesis,
            vec![],
            vec![slash],
            data.clone(),
            Some(invalid_blocks.clone()),
        )
        .await
        .expect("the slash runs");
    assert_eq!(system.len(), 1);
    assert!(!system[0].clone().failed(), "{:?}", system[0]);
    assert_eq!(
        read_bond_balance(&rm, &slashed, &offender.bytes)
            .await
            .expect("a bond balance"),
        U256::ZERO
    );
    assert_eq!(
        pos_stake(&rm, &slashed, &offender).await,
        Some(num_bigint::BigInt::from(0))
    );
    let slashed_compute = read_wallet_balance(&rm, &slashed, &compute_wallet_owner())
        .await
        .expect("a wallet balance");
    assert_eq!(
        num_bigint::BigInt::from(slashed_compute) - num_bigint::BigInt::from(compute),
        big
    );
    let replayed = rm
        .replay_compute_state(&genesis, vec![], system, &data, Some(invalid_blocks), false)
        .await
        .expect("the slash replays");
    assert_eq!(replayed, slashed);

    replay_all(&executor, &[
        (&bonded, &first),
        (&withdrawn, &second),
        (&quarantined, &third),
        (&released, &fourth),
    ])
    .await;
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): decision D-a. A slash
/// takes a withdrawn stake that is still in quarantine, does not add the validator back to the
/// bonds, and the close at the end of the quarantine then pays nothing (lane J design sections
/// 4.6 and 6.1).
#[tokio::test]
async fn a_withdrawn_stake_in_quarantine_is_slashed() {
    let (alice, proposer) = (party(), party());
    let (rm, genesis, _) = shard(&[&alice], 1, 10).await;
    let executor = BlockExecutor::new(rm.clone(), 2);

    let bond = bond_term(&[(1_000, 1_000, "alice-handle")]);
    let first = block(1, vec![envelope(&bond, 1, &alice)], &proposer);
    let bonded = play(&executor, &genesis, &first).await;
    assert_eq!(
        answers(&rm, bonded.post_root(), "registered-alice-handle").await,
        vec![(true, Par::default())]
    );
    assert_eq!(
        pos_bond(&rm, bonded.post_root(), &alice.pk).await,
        Some(1_000)
    );

    let withdraw = with_handle(r#"@PoS!("withdraw", handle, *out)"#, "answer");
    let second = block(2, vec![envelope(&withdraw, 2, &alice)], &proposer);
    let withdrawn = play(&executor, bonded.post_root(), &second).await;
    assert_eq!(answers(&rm, withdrawn.post_root(), "answer").await, vec![(
        true,
        Par::default()
    )]);
    assert_eq!(pos_bond(&rm, withdrawn.post_root(), &alice.pk).await, None);
    assert_eq!(
        withdrawing(&rm, withdrawn.post_root(), &alice.pk).await,
        Some(1_000)
    );
    assert_eq!(
        read_bond_balance(&rm, withdrawn.post_root(), &alice.pk.bytes)
            .await
            .expect("a bond balance"),
        rev(1_000)
    );
    let compute = read_wallet_balance(&rm, withdrawn.post_root(), &compute_wallet_owner())
        .await
        .expect("a wallet balance");

    let mut equivocation = block(0, vec![], &proposer);
    equivocation.sender = alice.pk.bytes.clone();
    let mut twin = equivocation.clone();
    twin.header.timestamp += 1;
    let mut evidence = models::rust::casper::protocol::casper_message::EquivocationEvidence {
        first: casper::rust::util::proto_util::block_commitment(&equivocation),
        second: casper::rust::util::proto_util::block_commitment(&twin),
    };
    if casper::rust::util::proto_util::commitment_hash(&evidence.first)
        > casper::rust::util::proto_util::commitment_hash(&evidence.second)
    {
        std::mem::swap(&mut evidence.first, &mut evidence.second);
    }
    let slash = SlashDeploy::new(evidence, proposer.pk.clone(), 1);
    let invalid = slash.cited_block_hash();
    let slash = SystemDeployEnum::Slash(slash);
    let data = BlockData {
        time_stamp: 3,
        block_number: 3,
        sender: proposer.pk.clone(),
        seq_num: 3,
    };
    let invalid_blocks = HashMap::from([(invalid, alice.pk.bytes.clone())]);
    let (slashed, _, system) = rm
        .compute_state(
            withdrawn.post_root(),
            vec![],
            vec![slash],
            data.clone(),
            Some(invalid_blocks.clone()),
        )
        .await
        .expect("the slash runs");
    assert_eq!(system.len(), 1);
    assert!(!system[0].clone().failed(), "{:?}", system[0]);
    assert_eq!(
        read_bond_balance(&rm, &slashed, &alice.pk.bytes)
            .await
            .expect("a bond balance"),
        U256::ZERO
    );
    assert_eq!(withdrawing(&rm, &slashed, &alice.pk).await, None);
    assert_eq!(pos_bond(&rm, &slashed, &alice.pk).await, None);
    assert_eq!(
        read_wallet_balance(&rm, &slashed, &compute_wallet_owner())
            .await
            .expect("a wallet balance"),
        plus(compute, rev(1_000))
    );
    let replayed = rm
        .replay_compute_state(
            withdrawn.post_root(),
            vec![],
            system,
            &data,
            Some(invalid_blocks),
            false,
        )
        .await
        .expect("the slash replays");
    assert_eq!(replayed, slashed);

    let before = read_wallet_balance(&rm, &slashed, &alice.owner)
        .await
        .expect("a wallet balance");
    let late = block(20, vec![], &proposer);
    let after_quarantine = play(&executor, &slashed, &late).await;
    assert!(
        after_quarantine.void_reason().is_none(),
        "{:?}",
        after_quarantine.void_reason()
    );
    assert_eq!(
        read_wallet_balance(&rm, after_quarantine.post_root(), &alice.owner)
            .await
            .expect("a wallet balance"),
        before
    );
    assert_eq!(
        withdrawing(&rm, after_quarantine.post_root(), &alice.pk).await,
        None
    );

    replay_all(&executor, &[
        (&bonded, &first),
        (&withdrawn, &second),
        (&after_quarantine, &late),
    ])
    .await;
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 20; step 5, part 3c; O-11 with
// C2-2 option α; s5c-part3b-decisions.md, R-11): binds model 6.5 `CloseVerdictOrderFree`
// (NativeCloseOrder.tla): each verdict on a charge of the close is the verdict of option α, the
// charge checked alone against the closePre budget of its owner, which is the owner's close hold.
// Alice registers two bonds in one run (a second run of hers in the block is Conflicted), and the
// continuation of each handle does more work in the close. Both continuations fire in the close in
// both orders of the registrations in the term, the close draws nothing from Alice and credits
// nothing to the compute wallet (F:448, D119), and replay
// reaches the post-state of play (`run_record`). The control `ClosePurseRaceUnsafe`
// (NativeCloseOrderClosePurseRaceUnsafe.cfg) draws the budget within the close, so the later of two
// charges whose sum is above the budget is refused. Casper has no drawing close binding, so the
// control runs in rholang (owner_funding/tests/close_budgets.rs,
// `a_drawn_close_purse_refuses_the_later_charge`, and native_runtime/tests/close_budgets.rs,
// `a_drawn_close_budget_refuses_the_later_charge`). A casper budget between the larger charge and
// the sum of the two needs the close charges that B2 and the calibration of part 4 give.
#[tokio::test]
async fn continuations_of_one_owner_fired_in_the_close_fire_in_either_order_and_draw_nothing() {
    let (alice, proposer) = (party(), party());
    let (rm, genesis, _) = shard(&[&alice], 1, 1).await;
    let executor = BlockExecutor::new(rm.clone(), 2);
    let heavy = "new y in { y!(1) | for (_ <- y) { new z in { z!(2) | for (_ <- z) { Nil } } } }";
    let load = |term: String, stash: &str| {
        let loaded = term.replace(
            &format!(r#"for (@h <- handleCh) {{ @"{stash}"!(h) }}"#),
            &format!(r#"for (@h <- handleCh) {{ @"{stash}"!(h) | {heavy} }}"#),
        );
        assert_ne!(
            loaded, term,
            "the continuation of {stash} does more work in the close"
        );
        loaded
    };
    // Changed by the ca-canary merge of 2026-11-25 (clippy row 18, clippy::type_complexity): the
    // type of an order of the two registrations is an alias. It was:
    // let orders: [(&str, [(u64, u64, &str); 2]); 2] = [
    type RegistrationOrder = (&'static str, [(u64, u64, &'static str); 2]);
    let orders: [RegistrationOrder; 2] = [
        ("first, second", [
            (1_000, 1_000, "first"),
            (500, 1_000, "second"),
        ]),
        ("second, first", [
            (500, 1_000, "second"),
            (1_000, 1_000, "first"),
        ]),
    ];
    for (label, bonds) in orders {
        let term = load(load(bond_term(&bonds), "first"), "second");
        let record = run_record(
            &executor,
            &genesis,
            &block(1, vec![envelope(&term, 1, &alice)], &proposer),
        )
        .await;
        let post = record.post_root().clone();
        for stash in ["first", "second"] {
            assert_eq!(
                data(&rm, &post, stash).await.len(),
                1,
                "{label}: the continuation of {stash} fires in the close"
            );
        }
        assert_eq!(
            close_work_charge(&rm, &genesis, &record).await,
            U256::ZERO,
            "{label}: the close credits the compute wallet nothing"
        );
        let settlement = record.settlement().expect("the block settles");
        let wallet = read_wallet_balance(&rm, &post, &alice.owner)
            .await
            .expect("a wallet balance");
        let bond = read_bond_balance(&rm, &post, &alice.pk.bytes)
            .await
            .expect("a bond balance");
        assert_eq!(
            plus(wallet, bond),
            minus(rev(1_000_000), debited(settlement)),
            "{label}: the close draws nothing from the owner"
        );
    }
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5, part 3c; request R-10;
// coordinator message of 16:45 UTC, item 2): binds block tag 22, the close's firings. Alice seals
// the continuation of her registration's handle with her deployer id and a declared firing limit,
// and the close fires it when it admits the registration. Under the close budgets of option α the
// close fires it as a firing of its owner: play records one firing in tag 22, with the payer of
// its plan, the custody key of the purse of Alice's seal (`FiringPlan::payer`), and the declared
// limit as its bound, and replay collects the same firings (`run_record`). Until B2 no charge
// reaches the scope of a firing, so the test asserts
// only that the firing charges at most its bound and is not exhausted. Control: a record whose tag
// 22 differs (no firing, or another bound) does not replay, and the failure is Differs.
#[tokio::test]
async fn a_continuation_sealed_by_its_owner_and_fired_in_the_close_is_tag_22_in_play_and_replay() {
    use casper::rust::v6::backend::ReplayFailureV6;
    use casper::rust::v6::meter::{seal_lanes, FiringUsage};
    use models::rust::normalizer_env::normalizer_env_from_envelope;
    use rholang::rust::interpreter::compiler::compiler::Compiler;

    const CLOSE_FIRING_LIMIT: u64 = 5_000;
    let (alice, proposer) = (party(), party());
    let (rm, genesis, _) = shard(&[&alice], 1, 10).await;
    let executor = BlockExecutor::new(rm.clone(), 2);
    let plain = bond_term(&[(1_000, 1_000, "sealed")]);
    let term = plain.replace(
        r#"for (@h <- handleCh) { @"sealed"!(h) }"#,
        &format!(
            r#"{{% for (@h <- handleCh) {{ @"sealed"!(h) }} %}}[ deployerId ; {CLOSE_FIRING_LIMIT} ]"#
        ),
    );
    assert_ne!(term, plain, "the continuation of the handle is sealed");
    let signed = super::v6_envelope(&alice.sk, 1, &term, 200_000, 1);
    let lanes = seal_lanes(
        &Compiler::source_to_adt_with_normalizer_env(
            &term,
            normalizer_env_from_envelope(&signed).expect("the envelope names its signer"),
        )
        .expect("the term compiles"),
    );
    let Some((owner, seal_lane)) = lanes.first().cloned() else {
        panic!("the term has a seal whose owner is known before the run");
    };
    assert!(
        lanes
            .iter()
            .all(|(other_owner, lane)| *other_owner == owner && *lane == seal_lane),
        "each region of the sealed continuation carries Alice's one seal: {lanes:?}"
    );
    assert_eq!(owner, alice.owner, "Alice owns her seal");
    let payer: [u8; 32] =
        rholang::rust::interpreter::accounting::rev_stack::wallet_channel_id(&owner)
            .try_into()
            .expect("a wallet custody key has 32 bytes");
    let b = block(
        1,
        vec![ProcessedUserDeploy::Offered(
            OfferedProcessedDeploy::ordered(signed).expect("an ordered body entry"),
        )],
        &proposer,
    );
    let record = run_record(&executor, &genesis, &b).await;
    assert!(
        admitted(&rm, record.post_root(), "sealed").await,
        "the close admits the registration and fires the sealed continuation"
    );
    let [firing] = record.close_firings() else {
        panic!(
            "the close fires one sealed continuation: {:?}",
            record.close_firings()
        );
    };
    assert_eq!(
        firing.payer,
        vec![payer],
        "Alice pays the firing of her seal"
    );
    assert_eq!(
        firing.bound, CLOSE_FIRING_LIMIT,
        "the bound is the declared limit"
    );
    assert!(
        firing.charged <= firing.bound,
        "a firing charges at most its bound: {firing:?}"
    );
    assert!(!firing.exhausted, "the firing stays within its bound");
    assert_ne!(firing.firing_id, [0; 32]);
    let decoded = BlockRecord::decode(&record.encode()).expect("the record decodes");
    assert_eq!(
        decoded.close_firings(),
        record.close_firings(),
        "the record keeps tag 22"
    );
    let other_bound = FiringUsage {
        bound: firing.bound + 1,
        ..firing.clone()
    };
    for (label, firings) in [
        ("no firing", Vec::new()),
        ("another bound", vec![other_bound]),
    ] {
        let forged = BlockRecord::decode(&record.encode())
            .expect("the record decodes")
            .with_close_firings(firings)
            .expect("the forged tag 22 keeps the decoder rule");
        let refused = executor
            .replay(&forged, &b)
            .await
            .expect_err("a record with other close firings does not replay");
        assert!(
            refused.to_string().contains("the close's firings"),
            "{label}: {refused}"
        );
        assert!(
            matches!(
                ReplayFailureV6::classify(refused),
                ReplayFailureV6::Differs(_)
            ),
            "{label}: other close firings are Differs"
        );
    }
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5, part 3c; request R-10): tag
// 22 is a sorted multiset. The firings that finish in two orders give one tag 22, which the decoder
// rule of the record accepts, a repeated firing stays, and each payer list keeps the order of its
// plan (the vault and then the atoms of a compound purse set). The meter of one close keeps its
// firings once.
#[test]
fn the_close_keeps_its_firings_as_a_sorted_multiset() {
    use std::collections::BTreeMap;

    use casper::rust::errors::CasperError;
    use casper::rust::v6::gate::{CommitmentTable, WalletReader};
    use casper::rust::v6::meter::{CloseBudgets, CloseMeter, FiringUsage, MeterPolicy};
    use casper::rust::v6::surface::BlockPurses;
    use rholang::rust::interpreter::accounting::rev_stack::RevAmount;

    struct EmptyWallets;

    impl WalletReader for EmptyWallets {
        fn balance(&self, _: &WalletOwner) -> Result<RevAmount, CasperError> { Ok(RevAmount::ZERO) }
    }

    let meter = || {
        let purses = Arc::new(BlockPurses::new(
            Box::new(EmptyWallets),
            CommitmentTable::default(),
        ));
        CloseMeter::new(
            Arc::new(MeterPolicy::at_genesis(
                Arc::new(offered_v6_shard_policy()),
                U256::ONE,
            )),
            Arc::new(CloseBudgets::new(BTreeMap::new(), purses)),
        )
    };
    let firing = |id: u8, payer: Vec<[u8; 32]>, charged: u64| FiringUsage {
        firing_id: [id; 32],
        payer,
        bound: 9,
        charged,
        exhausted: charged == 9,
    };
    let compound = vec![[7; 32], [3; 32], [5; 32]];
    let finished = vec![
        firing(2, compound.clone(), 4),
        firing(1, vec![[5; 32]], 9),
        firing(2, compound.clone(), 4),
    ];
    let mut reversed = finished.clone();
    reversed.reverse();
    let (forward, backward) = (meter(), meter());
    assert!(
        forward.firings().is_empty(),
        "a meter starts with no firings"
    );
    forward
        .keep_firings(finished)
        .expect("a close keeps its firings");
    backward
        .keep_firings(reversed)
        .expect("a close keeps its firings");
    let kept = forward.firings();
    assert_eq!(
        kept,
        backward.firings(),
        "the finish order does not change tag 22"
    );
    assert_eq!(kept.len(), 3, "a repeated firing stays in the multiset");
    assert_eq!(
        kept.iter()
            .filter(|firing| firing.payer == compound)
            .count(),
        2,
        "a payer list keeps the vault first and then the atoms: {kept:?}"
    );
    BlockRecord::new(
        Bytes::from_static(b"v6-tag-22"),
        StateHash::new(),
        StateHash::new(),
        StateHash::new(),
        Vec::new(),
        Vec::new(),
    )
    .and_then(|record| record.with_close_firings(kept))
    .expect("the decoder rule accepts the kept firings");
    assert!(
        forward.keep_firings(Vec::new()).is_err(),
        "the meter of one close keeps its firings once"
    );
}
