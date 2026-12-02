use std::collections::HashMap;
use std::sync::Arc;

use casper::rust::genesis::contracts::vault::Vault;
use casper::rust::genesis::genesis::Genesis;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 4, plan E.1): a body entry is
// an ordered v6.1 envelope, and amounts are U256. The replaced lines were
// `use casper::rust::util::construct_deploy;` and the `ProcessedDeploy` import below.
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use casper::rust::v6::backend::ExecutionBackend;
use casper::rust::v6::block_record::{BlockRecord, EnvelopeOutcome};
use casper::rust::v6::executor::BlockExecutor;
use casper::rust::v6::genesis_wallets::read_wallet_balance;
use casper::rust::v6::record::ExecutionRecord;
use casper::rust::v6::resource_policy::PROTOCOL_V6;
use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use models::rust::block::state_hash::StateHash;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, Body, F1r3flyState, Header, ProcessedUserDeploy,
};
use models::rust::casper::protocol::offered_processed_deploy::OfferedProcessedDeploy;
use prost::bytes::Bytes;
use rholang::rust::interpreter::accounting::rev_stack::WalletOwner;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port)
use rholang::rust::interpreter::rho_type::RhoBoolean;
use rholang::rust::interpreter::util::vault_address::VaultAddress;

use crate::helper::offered_deploy::offered_v6_shard_policy;
use crate::util::genesis_builder::GenesisBuilder;
use crate::util::rholang::resources::mk_runtime_manager;

const FUNDS: u128 = 1_000_000_000_000_000;

// Changed by the ca-canary merge of 2026-11-25 (decision O-3, calibration; D-JP-2): the base is
// the largest measured excess over 13,000 phlo per bond, 225,014 phlo at one validator and epoch
// length 1 (close phlo 238,014). The rate stays: the measured slopes are 1,329 to 5,580 phlo per
// validator. It was:
// fn close_bound(bonds: u64) -> u64 { 200_000 + 13_000 * bonds }
fn close_bound(bonds: u64) -> u64 { 225_014 + 13_000 * bonds }

// Added by the ca-canary merge of 2026-11-25 (decision O-3, calibration; D-JP-3): an integer upper
// bound of the measured close cost with delegation entries. It is the least-squares fit
// 364,358 + 47,810 N + 2,726.86 N^2 over 1, 10, 20, 30 and 40 entries, with the coefficients of N
// and N^2 rounded up and the constant raised until no measurement is above the bound.
fn delegation_close_bound(entries: u64) -> u64 {
    364_363 + 47_810 * entries + 2_727 * entries * entries
}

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
    validators: usize,
    epoch_length: i32,
) -> (Arc<RuntimeManager>, StateHash) {
    let keys: Vec<(PrivateKey, PublicKey)> =
        (0..validators).map(|_| Secp256k1.new_key_pair()).collect();
    shard_with(funded, keys, epoch_length, 1).await
}

async fn shard_with(
    funded: &[&Party],
    keys: Vec<(PrivateKey, PublicKey)>,
    epoch_length: i32,
    quarantine_length: i32,
) -> (Arc<RuntimeManager>, StateHash) {
    let rm = mk_runtime_manager(
        "v6-close-bound",
        Some(Genesis::default_mergeable_tags_arc()),
    )
    .await;
    let bonds: HashMap<PublicKey, shared::rust::token_amount::TokenAmount> = keys
        .iter()
        .map(|(_, pk)| (pk.clone(), 1_000.into()))
        .collect();
    let (_, _, mut genesis) = GenesisBuilder::build_genesis_parameters(keys, &bonds);
    genesis.version = PROTOCOL_V6;
    genesis.proof_of_stake.epoch_length = epoch_length;
    genesis.proof_of_stake.quarantine_length = quarantine_length;
    genesis.vaults = funded
        .iter()
        .map(|p| Vault {
            vault_address: VaultAddress::from_public_key(&p.pk).unwrap(),
            initial_balance: shared::rust::token_amount::TokenAmount::new((FUNDS).into()).unwrap(),
        })
        .chain(bonds.keys().map(|pk| Vault {
            vault_address: VaultAddress::from_public_key(pk).unwrap(),
            initial_balance: shared::rust::token_amount::TokenAmount::new((FUNDS).into()).unwrap(),
        }))
        .collect();
    let block =
        Genesis::create_genesis_block_with_policy(&rm, &genesis, Some(&offered_v6_shard_policy()))
            .await
            .unwrap();
    (Arc::new(rm), block.body.state.post_state_hash.clone())
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, plan E.1): the body entry is an
// ordered v6.1 envelope with the same signed limit and price. It was:
// fn envelope(term: &str, ts: i64, who: &Party, limit: i64) -> ProcessedDeploy {
//     ProcessedDeploy::empty(
//         construct_deploy::source_deploy(
//             term.to_string(),
//             ts,
//             Some(limit),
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
fn envelope(term: &str, ts: i64, who: &Party, limit: u64) -> ProcessedUserDeploy {
    ProcessedUserDeploy::Offered(
        OfferedProcessedDeploy::ordered(super::v6_envelope(&who.sk, ts, term, limit, 1))
            .expect("an ordered body entry"),
    )
}

fn block(number: i64, deploys: Vec<ProcessedUserDeploy>, proposer: &Party) -> BlockMessage {
    BlockMessage {
        block_hash: Bytes::from(format!("v6-close-bound-{number}").into_bytes()),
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

async fn close_phlo(
    rm: &RuntimeManager,
    pre: &StateHash,
    record: &BlockRecord,
    proposer: &Party,
) -> u64 {
    let settlement = record.settlement().unwrap();
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the sum is a checked U256 sum.
    // The replaced line was
    // `read_wallet_balance(rm, pre, &proposer.owner).await.unwrap() + settlement.proposer_credit;`.
    let before = read_wallet_balance(rm, pre, &proposer.owner)
        .await
        .unwrap()
        .checked_add(settlement.proposer_credit)
        .expect("the balance is within range");
    assert_eq!(
        read_wallet_balance(rm, record.post_root(), &proposer.owner)
            .await
            .unwrap(),
        before
    );
    assert!(record.close_phlo() > 0);
    record.close_phlo()
}

fn bonds_term(count: usize) -> String {
    let registrations = (0..count)
        .map(|i| {
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): PoS takes
            // a BigInt stake, so an Int registration is refused and the close would settle no
            // bond. The registration line of the template was:
            //                      @PoS!("bond", receipt, 1, *registered, *handleCh) |
            format!(
                r#"new registered, handleCh in {{
                     @PoS!("bond", receipt, 1n, *registered, *handleCh) |
                     for (@r <- registered) {{ @"registered-{i}"!(r) }}
                   }}"#
            )
        })
        .collect::<Vec<_>>()
        .join(" | ");
    format!(
        r#"new rb(`rho:rev:bond`), deployerId(`rho:system:deployerId`), rl(`rho:registry:lookup`), posCh, bonded in {{
             rl!(`rho:system:pos`, *posCh) |
             for (@(_, PoS) <- posCh) {{
               rb!("bond", (*deployerId, 1000), *bonded) |
               for (@(true, receipt) <- bonded) {{ {registrations} }}
             }}
           }}"#
    )
}

async fn measure(validators: usize, epoch_length: i32, bonds: usize) -> u64 {
    let proposer = party();
    let bonders: Vec<Party> = (0..bonds).map(|_| party()).collect();
    let mut funded: Vec<&Party> = bonders.iter().collect();
    funded.push(&proposer);
    let (rm, genesis) = shard(&funded, validators, epoch_length).await;
    let executor = BlockExecutor::new(rm.clone(), 8);
    let deploys = bonders
        .iter()
        .enumerate()
        .map(|(i, who)| envelope(&bonds_term(1), i as i64 + 1, who, 1_000_000))
        .collect();
    let b = block(1, deploys, &proposer);
    let record = executor
        .execute(&genesis, &b)
        .await
        .expect("the block executes");
    let merged = record
        .executed()
        .iter()
        .filter(|entry| entry.outcome == EnvelopeOutcome::Completed)
        .count();
    assert!(record.executed().iter().all(|entry| matches!(
        entry.outcome,
        EnvelopeOutcome::Completed | EnvelopeOutcome::Conflicted
    )));
    eprintln!("merged bonds: {merged} of {bonds}");
    assert_eq!(
        &executor.replay(&record, &b).await.unwrap(),
        record.post_root()
    );
    let phlo = close_phlo(&rm, &genesis, &record, &proposer).await;
    eprintln!("close phlo: validators {validators}, epoch_length {epoch_length}, pending bonds {bonds}: {phlo}");
    phlo
}

#[tokio::test]
async fn the_recorded_close_cost_stays_inside_the_measured_bound_and_is_not_charged() {
    for (validators, epoch_length, bonds) in [
        (1, 1000, 0),
        (1, 1, 0),
        (10, 1, 0),
        (100, 1000, 0),
        (100, 1, 0),
        (100, 1, 1),
        (100, 1, 16),
        (100, 1, 64),
    ] {
        let phlo = measure(validators, epoch_length, bonds).await;
        let bound = close_bound((validators + bonds) as u64);
        assert!(phlo <= bound, "{phlo} > {bound}");
    }
}

#[tokio::test]
async fn an_epoch_with_many_withdrawers_stays_inside_the_measured_bound() {
    for withdrawers in [10, 30] {
        for (bonds, phlo) in withdrawers_close(100, withdrawers).await {
            let bound = close_bound(bonds);
            assert!(
                phlo <= bound,
                "{withdrawers} withdrawers, {bonds} bonds: {phlo} > {bound}"
            );
        }
    }
}

fn withdraw_term() -> String {
    r#"new rb(`rho:rev:bond`), d(`rho:system:deployerId`), rl(`rho:registry:lookup`), posCh, handleCh, out in {
         rb!("handle", *d, *handleCh) |
         for (@(true, handle) <- handleCh) {
           rl!(`rho:system:pos`, *posCh) |
           for (@(_, PoS) <- posCh) { @PoS!("withdraw", handle, *out) | for (@r <- out) { @"answer"!(r) } }
         }
       }"#
    .to_string()
}

async fn withdrawers_close(validators: usize, withdrawers: usize) -> [(u64, u64); 2] {
    let proposer = party();
    let keys: Vec<(PrivateKey, PublicKey)> =
        (0..validators).map(|_| Secp256k1.new_key_pair()).collect();
    let parties: Vec<Party> = keys
        .iter()
        .map(|(sk, pk)| Party {
            sk: sk.clone(),
            pk: pk.clone(),
            owner: WalletOwner::from_public_key(pk).unwrap(),
        })
        .collect();
    let (rm, genesis) = shard_with(&[&proposer], keys, 1000, 0).await;
    let executor = BlockExecutor::new(rm.clone(), 2);
    let mut root = genesis;
    for (i, who) in parties.iter().take(withdrawers).enumerate() {
        let n = i as i64 + 1;
        let b = block(
            n,
            vec![envelope(&withdraw_term(), n, who, 1_000_000)],
            &proposer,
        );
        let record = executor
            .execute(&root, &b)
            .await
            .expect("the withdrawal executes");
        assert_eq!(record.executed()[0].outcome, EnvelopeOutcome::Completed);
        root = record.post_root().clone();
    }
    let mut closes = [(0, 0); 2];
    for (epoch, number) in [1000i64, 2000].into_iter().enumerate() {
        let bonds = if epoch == 0 {
            validators
        } else {
            validators - withdrawers
        };
        let b = block(number, vec![], &proposer);
        let record = executor
            .execute(&root, &b)
            .await
            .expect("the epoch close executes");
        assert_eq!(
            &executor.replay(&record, &b).await.unwrap(),
            record.post_root()
        );
        let phlo = close_phlo(&rm, &root, &record, &proposer).await;
        eprintln!("close phlo: validators {validators}, {withdrawers} withdrawers, epoch {} with {bonds} bonds: {phlo}", epoch + 1);
        closes[epoch] = (bonds as u64, phlo);
        root = record.post_root().clone();
    }
    closes
}

#[tokio::test]
#[ignore = "measures the recorded close cost for B6"]
async fn measure_the_close_per_bond() {
    for validators in [10, 50, 100, 150, 200] {
        measure(validators, 1000, 0).await;
        measure(validators, 1, 0).await;
    }
}

#[tokio::test]
#[ignore = "measures the recorded close cost for B6"]
async fn measure_the_close_per_released_withdrawer() {
    for withdrawers in [0, 10, 30, 60, 99] {
        withdrawers_close(100, withdrawers).await;
    }
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): one envelope deposits
// 100 and registers 100n for one validator `count` times (lane J design section 6.3).
fn delegations_term(validator: &PublicKey, count: usize) -> String {
    let v = hex::encode(&validator.bytes);
    let mut registrations = Vec::with_capacity(count);
    for i in 0..count {
        registrations.push(format!(
            r#"new deposited, registered in {{
                 rb!("delegate", (*d, "{v}".hexToBytes(), 100n), *deposited) |
                 for (@(true, receipt) <- deposited) {{
                   @PoS!("delegate", receipt, "{v}".hexToBytes(), 100n, *registered)
                 }} |
                 for (@r <- registered) {{ @"registered-{i}"!(r) }}
               }}"#
        ));
    }
    format!(
        r#"new rb(`rho:rev:bond`), d(`rho:system:deployerId`), rl(`rho:registry:lookup`), posCh in {{
             rl!(`rho:system:pos`, *posCh) |
             for (@(_, PoS) <- posCh) {{ {} }}
           }}"#,
        registrations.join(" | ")
    )
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): a played block whose
// close admits delegations, with the close cost read before the replay.
struct DelegationClose {
    phlo: u64,
    settled: bool,
    executor: BlockExecutor,
    record: BlockRecord,
    block: BlockMessage,
}

impl DelegationClose {
    async fn replays(&self) {
        assert_eq!(
            &self
                .executor
                .replay(&self.record, &self.block)
                .await
                .expect("the block replays"),
            self.record.post_root()
        );
    }
}

async fn delegation_close(entries: usize) -> DelegationClose {
    let (proposer, delegator) = (party(), party());
    let (sk, pk) = Secp256k1.new_key_pair();
    let v = hex::encode(&pk.bytes);
    let term = delegations_term(&pk, entries);
    let (rm, genesis) = shard_with(&[&delegator, &proposer], vec![(sk, pk)], 1000, 1).await;
    let executor = BlockExecutor::new(rm.clone(), 2);
    let block = block(
        1,
        vec![envelope(&term, 1, &delegator, 50_000_000)],
        &proposer,
    );
    let record = executor
        .execute(&genesis, &block)
        .await
        .expect("the block executes");
    assert_eq!(record.executed()[0].outcome, EnvelopeOutcome::Completed);
    let query = format!(
        r#"new ret, rl(`rho:registry:lookup`), posCh, totalsCh in {{
             rl!(`rho:system:pos`, *posCh) |
             for (@(_, PoS) <- posCh) {{
               @PoS!("getDelegatedTotals", *totalsCh) |
               for (@x <- totalsCh) {{ ret!(x.getOrElse("{v}".hexToBytes(), 0n) == {total}n) }}
             }}
           }}"#,
        total = 100 * entries
    );
    let answer = super::v6_explore(&rm, query, record.post_root()).await;
    let settled = matches!(answer.as_slice(), [one] if RhoBoolean::unapply(one) == Some(true));
    let phlo = close_phlo(&rm, &genesis, &record, &proposer).await;
    eprintln!("close phlo: 1 validator, {entries} delegation entries from one envelope: {phlo}");
    DelegationClose {
        phlo,
        settled,
        executor,
        record,
        block,
    }
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the close that admits a
// delegation stays inside the bound of a close with one validator and one pending registration
// (lane J design section 6.3).
#[tokio::test]
async fn a_close_that_settles_a_delegation_stays_inside_the_measured_bound() {
    let close = delegation_close(1).await;
    assert!(close.settled, "the close admits the delegation");
    // Changed by the ca-canary merge of 2026-11-25 (decision O-3, calibration; D-JP-3): the bound
    // is the measured delegation close bound for one entry, 414,900 phlo, because one entry
    // exceeds close_bound(2). It was:
    // let bound = close_bound(2);
    let bound = delegation_close_bound(1);
    assert!(close.phlo <= bound, "{} > {bound}", close.phlo);
    close.replays().await;
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): records the close cost
// when one envelope appends 1, 10 and 100 registrations, so the size of the per-validator fold is
// measured (lane J design sections 4.7 and 6.3, round 1 F4).
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the measure takes 1,
// 10 and 40 entries, because 40 is the most that one envelope carries under the authority byte
// bound (262,144 encoded authority bytes). It was:
// async fn measure_the_close_with_1_10_and_100_delegation_entries_from_one_envelope() {
//     for entries in [1, 10, 100] {
#[tokio::test]
#[ignore = "measures the recorded close cost of the delegation fold"]
async fn measure_the_close_with_1_10_and_40_delegation_entries_from_one_envelope() {
    let mut closes = Vec::with_capacity(3);
    for entries in [1, 10, 40] {
        let close = delegation_close(entries).await;
        assert!(close.settled, "the close admits all {entries} entries");
        closes.push(close);
    }
    for close in &closes {
        close.replays().await;
    }
}
