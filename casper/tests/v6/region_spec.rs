use std::sync::Arc;

use casper::rust::genesis::contracts::vault::Vault;
use casper::rust::genesis::genesis::Genesis;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 4, plan E.1): an envelope is a
// v6.1 offer, and amounts are U256. The replaced line was
// `use casper::rust::util::construct_deploy;`.
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use casper::rust::v6::executor::EnvelopeExecutor;
use casper::rust::v6::gate::{Refusal, Verdict};
use casper::rust::v6::genesis_wallets::{cells_at, read_wallet_balance};
use casper::rust::v6::resource_policy::PROTOCOL_V6;
use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 5 and 12; step 5, ruling O1(b)): the
// items that sign cosigned deploys wait for step 7 and are commented out, and the surfaces of G5
// leave with step 5. The lines were `use crypto::rust::signatures::signed::Signed;` and
// `use models::rust::casper::protocol::casper_message::{Cosignature, DeployData};`.
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rust::block::state_hash::StateHash;
use models::rust::deploy_envelope::DeployEnvelope;
use rholang::rust::interpreter::accounting::rev_stack::journal::Source;
use rholang::rust::interpreter::accounting::rev_stack::{
    wallet_channel_id, CellStore, RevStacks, TokenKind, WalletOwner,
};
use rholang::rust::interpreter::rho_type::RhoString;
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
    let (sk, pk): (PrivateKey, PublicKey) = Secp256k1.new_key_pair();
    let owner = WalletOwner::from_public_key(&pk).unwrap();
    Party { sk, pk, owner }
}

async fn shard(funded: &[(&Party, u128)]) -> (Arc<RuntimeManager>, StateHash) {
    let rm = mk_runtime_manager("v6-region", Some(Genesis::default_mergeable_tags_arc())).await;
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

// Added by the ca-canary merge of 2026-12-01 (decision O-3; DR-139 item 8): `shard` with its
// genesis block, whose adopted resource policy the dry run of Greg's two-signer test takes.
async fn shard_and_genesis(
    funded: &[(&Party, u128)],
) -> (
    Arc<RuntimeManager>,
    models::rust::casper::protocol::casper_message::BlockMessage,
) {
    let rm = mk_runtime_manager("v6-region", Some(Genesis::default_mergeable_tags_arc())).await;
    let (_, _, mut genesis) = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
    genesis.version = PROTOCOL_V6;
    genesis.vaults = funded
        .iter()
        .map(|(p, balance)| Vault {
            vault_address: VaultAddress::from_public_key(&p.pk).expect("a vault address"),
            initial_balance: shared::rust::token_amount::TokenAmount::new((*balance).into())
                .expect("a token amount"),
        })
        .collect();
    let block =
        Genesis::create_genesis_block_with_policy(&rm, &genesis, Some(&offered_v6_shard_policy()))
            .await
            .expect("the genesis block is created");
    (Arc::new(rm), block)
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

fn block_data(proposer: &Party) -> BlockData {
    BlockData {
        time_stamp: 1,
        block_number: 1,
        sender: proposer.pk.clone(),
        seq_num: 1,
    }
}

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

fn wallet(who: &Party) -> Vec<u8> {
    rholang::rust::interpreter::accounting::rev_stack::wallet_channel_id(&who.owner)
}

const PLAIN: &str = r#"new d(`rho:system:deployerId`) in {
    new x in { x!(1) | for (_ <- x) { Nil } }
}"#;

const SIGNED: &str = r#"new d(`rho:system:deployerId`) in {
    {% new x in { x!(1) | for (_ <- x) { Nil } } %}[d]
}"#;

const UNIFORM: &str = r#"new d(`rho:system:deployerId`), x in {
    x!(1) | {% for (_ <- x) { Nil } %}[d]
}"#;

const FOREIGN: &str = r#"new s in { {% new x in { x!(1) | for (_ <- x) { Nil } } %}[s] }"#;

#[tokio::test]
async fn charges_under_the_deployers_signed_term_land_on_the_deployers_wallet() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let envelopes = vec![
        // Changed by the ca-canary merge of 2026-11-25 (decision O-3, calibration): each limit is
        // the measured cost of its run: 2,430, 2,436 and 2,516 phlo. It was:
        // envelope(PLAIN, 1, &alice, 1_000, 3),
        // envelope(SIGNED, 2, &bob, 1_000, 3),
        // envelope(UNIFORM, 3, &bob, 1_000, 5),
        envelope(PLAIN, 1, &alice, 2_430, 3),
        envelope(SIGNED, 2, &bob, 2_436, 3),
        envelope(UNIFORM, 3, &bob, 2_516, 5),
    ];
    let played = executor
        .execute(&pre, envelopes, block_data(&proposer))
        .await
        .expect("the block executes");

    assert_eq!(played.gate.admitted(), vec![true, true, true]);
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 7): the message names the
    // outcome and the phlo of each run. It was:
    // assert_eq!(played.merged, vec![true, true, true]);
    assert_eq!(played.merged, vec![true, true, true], "{}", runs(&played));
    let charges = &played.settlement.charges;
    assert_eq!(charges[1].wallet, wallet(&bob));
    assert_eq!(charges[1].comm_phlo, charges[0].comm_phlo);
    assert_eq!(charges[1].comm_phlo, 1);
    assert_eq!(charges[2].wallet, wallet(&bob));
    assert_eq!(charges[2].comm_phlo, 1);
    assert!(played.settlement.is_balanced());

    let settled = &played.settled_root;
    let debits = &played.settlement.debits;
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): amounts are U256, and the
    // arithmetic is checked. The replaced lines were `100_000 - debits[&wallet(&bob)]` and:
    // charges[1].comm_rev + charges[1].compute_rev + charges[2].comm_rev + charges[2].compute_rev
    assert_eq!(
        balance(&rm, settled, &bob).await,
        minus(rev(100_000), debits[&wallet(&bob)])
    );
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6; step 5, ruling O4): a
    // charge holds its stored-byte REV under the design's name. The lines were
    // `charges[1].compute_rev,` and `charges[2].compute_rev,`.
    assert_eq!(
        debits[&wallet(&bob)],
        total([
            charges[1].comm_rev,
            charges[1].byte_rev,
            charges[2].comm_rev,
            charges[2].byte_rev,
        ])
    );

    let again = executor
        .replay(
            &pre,
            played.processed.clone(),
            &played.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the block replays");
    assert_eq!(again.settled_root, played.settled_root);
    assert_eq!(again.settlement, played.settlement);
}

#[tokio::test]
async fn the_gate_refuses_a_signed_term_that_names_another_signature() {
    let (alice, proposer) = (party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let played = executor
        .execute(
            &pre,
            vec![
                envelope(FOREIGN, 1, &alice, 1_000, 3),
                // Changed by the ca-canary merge of 2026-11-25 (decision O-3, calibration): the
                // limit is the measured cost of the run, 2,436 phlo. The gate refuses the first
                // envelope before it runs, so its limit stays. It was:
                // envelope(SIGNED, 2, &alice, 1_000, 3),
                envelope(SIGNED, 2, &alice, 2_436, 3),
            ],
            block_data(&proposer),
        )
        .await
        .expect("the block executes");

    assert_eq!(
        played.gate.entries[0].verdict,
        Verdict::Refused(Refusal::ForeignSignature)
    );
    assert!(played.gate.entries[1].admitted());
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 7): the message names the
    // outcome and the phlo of each run. It was:
    // assert_eq!(played.merged, vec![false, true]);
    assert_eq!(played.merged, vec![false, true], "{}", runs(&played));
}

#[tokio::test]
async fn a_stack_literal_moves_one_unit_per_cell_and_replays() {
    let (alice, proposer) = (party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let stack = r#"new d(`rho:system:deployerId`), slot in { slot :: slot :: d :: () }"#;
    let played = executor
        .execute(
            &pre,
            vec![envelope(stack, 1, &alice, 1_000, 3)],
            block_data(&proposer),
        )
        .await
        .expect("the block executes");

    assert_eq!(played.gate.admitted(), vec![true]);
    assert!(!played.processed[0].is_failed);
    assert_eq!(played.merged, vec![true]);
    assert!(played.settlement.is_balanced());
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): amounts are U256, and the
    // arithmetic is checked. The replaced lines were
    // `let moved: u64 = played.settlement.transfers.iter().map(|t| t.amount).sum();`,
    // `assert_eq!(moved, 2);` and `100_000 - 2 - played.settlement.debited()`.
    let moved = total(played.settlement.transfers.iter().map(|t| t.amount));
    assert_eq!(moved, rev(2));
    assert_eq!(
        balance(&rm, &played.settled_root, &alice).await,
        minus(minus(rev(100_000), rev(2)), debited(&played.settlement))
    );

    let again = executor
        .replay(
            &pre,
            played.processed.clone(),
            &played.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the block replays");
    assert_eq!(again.settled_root, played.settled_root);
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 12; step 5, ruling O1(b)): this item
// needs the cosigners of step 7 (lane G report, section 2.5), and step 7 restores it. It was:
// #[tokio::test]
// async fn a_stripped_envelope_does_not_decode_and_the_complete_envelope_runs_after_it() {
//     use models::rust::casper::protocol::casper_message::DeployData as Wire;
//
//     let (alice, bob, carol, proposer) = (party(), party(), party(), party());
//     let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 50_000)]).await;
//     let executor = EnvelopeExecutor::new(rm.clone(), 2);
//     let address = VaultAddress::from_public_key(&carol.pk)
//         .unwrap()
//         .to_base58();
//     let term = format!(
//         r#"new w(`rho:rev:wallet`), c(`rho:system:cosignerId:0`) in {{
//              {{% w!("transfer", (*c, "{address}", 700), "out") %}}[c]
//            }}"#
//     );
//     let complete = cosigned(&term, 1, &alice, &bob, 1);
//     let mut stripped = complete.clone();
//     stripped.data.cosignatures.clear();
//     assert!(Wire::from_proto(Wire::to_proto_ref(&stripped)).is_err());
//     let decoded =
//         Wire::from_proto(Wire::to_proto_ref(&complete)).expect("the complete envelope decodes");
//     assert_eq!(decoded.sig, stripped.sig);
//     let played = executor
//         .execute(&pre, vec![decoded], block_data(&proposer))
//         .await
//         .expect("the block executes");
//     assert_eq!(played.gate.admitted(), vec![true]);
//     assert_eq!(balance(&rm, &played.settled_root, &carol).await, 700);
//     let refused = executor
//         .execute(&pre, vec![stripped], block_data(&proposer))
//         .await
//         .expect("the block executes");
//     assert_eq!(
//         refused.gate.entries[0].verdict,
//         Verdict::Refused(Refusal::InvalidTerms)
//     );
// }
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 12; step 7): the test above, rewritten
// for v6.1 (plan C.3). Removing a member's witness leaves the presence bitmap without its
// signature, so the stripped envelope does not decode and never reaches the gate; the complete
// envelope keeps the same DeployIdV6 and runs. The cosigner is named by its index (C-2).
#[tokio::test]
async fn a_stripped_envelope_does_not_decode_and_the_complete_envelope_runs_after_it() {
    let (alice, bob, carol, proposer) = (party(), party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 50_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let address = VaultAddress::from_public_key(&carol.pk)
        .unwrap()
        .to_base58();
    let term = format!(
        r#"new w(`rho:rev:wallet`), c(`rho:system:cosignerId:{}`) in {{
             {{% w!("transfer", (*c, "{address}", 700), "out") %}}[c]
           }}"#,
        index(&alice, &bob, &bob)
    );
    // Changed by the ca-canary merge of 2026-11-25 (decision O-3, calibration): the limit and the
    // intent are the largest measured cost of the complete envelope's run, 2,970 phlo with a
    // 54-character payee address (the cost rises 2 phlo for each address character). The lines
    // were `1_000,` and
    // `&super::gate_spec::Intent::exact(&owners(&[&alice, &bob]), 1_000, 1),`.
    let complete = super::gate_spec::offered_proto(
        &[(&alice.sk, true), (&bob.sk, true)],
        1,
        &term,
        2_970,
        1,
        &super::gate_spec::Intent::exact(&owners(&[&alice, &bob]), 2_970, 1),
    );
    let mut stripped = complete.clone();
    let witnesses = &mut stripped
        .authorization_v61
        .as_mut()
        .expect("a v6.1 envelope has an authorization")
        .witnesses;
    witnesses
        .pop()
        .expect("the envelope has a witness to strip");
    let limits = models::rust::cost_protocol_limits::offered_funded_v6_limits().envelope;
    assert!(DeployEnvelope::from_proto(stripped.clone(), limits).is_err());
    let decoded =
        DeployEnvelope::from_proto(complete, limits).expect("the complete envelope decodes");
    assert_eq!(decoded.identity().as_bytes(), &stripped.deploy_id[..]);
    let played = executor
        .execute(&pre, vec![decoded], block_data(&proposer))
        .await
        .expect("the block executes");
    assert_eq!(played.gate.admitted(), vec![true]);
    assert!(!played.processed[0].is_failed, "{}", runs(&played));
    assert_eq!(balance(&rm, &played.settled_root, &carol).await, rev(700));
}

#[tokio::test]
async fn native_rev_writes_of_a_run_survive_the_merge() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 10_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let address = VaultAddress::from_public_key(&bob.pk).unwrap().to_base58();
    let term = format!(
        r#"new w(`rho:rev:wallet`), deployerId(`rho:system:deployerId`) in {{
             w!("transfer", (*deployerId, "{address}", 6000), "out")
           }}"#
    );
    let played = executor
        .execute(
            &pre,
            // Changed by the ca-canary merge of 2026-11-25 (decision O-3, calibration): the limit
            // is the largest measured cost of the run, 2,963 phlo with a 54-character payee
            // address. The price is 1: at price 3 the commitment would leave less than the 6,000
            // transfer of the 10,000 balance, and the limit 1,000 at price 3 left 7,000. It was:
            // vec![envelope(&term, 1, &alice, 1_000, 3)],
            vec![envelope(&term, 1, &alice, 2_963, 1)],
            block_data(&proposer),
        )
        .await
        .unwrap();
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced line was
    // `assert_eq!(balance(&rm, &played.settled_root, &bob).await, 6_000);`.
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 7): the message names the
    // outcome and the phlo of the run. It was:
    // assert_eq!(balance(&rm, &played.settled_root, &bob).await, rev(6_000));
    assert_eq!(
        balance(&rm, &played.settled_root, &bob).await,
        rev(6_000),
        "{}",
        runs(&played)
    );
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 12; step 5, ruling O1(b)): this item
// needs the cosigners of step 7 (lane G report, section 2.5), and step 7 restores it. It was:
// fn naming(term: &str, ts: i64, who: &Party, cosigner: &Party, price: i64) -> Signed<DeployData> {
//     let mut data = envelope(term, ts, who, 1_000, price).data;
//     data.required_cosigners = vec![cosigner.pk.bytes.to_vec()];
//     Signed::create(data, Box::new(Secp256k1), who.sk.clone()).unwrap()
// }

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 12; step 5, ruling O1(b)): this item
// needs the cosigners of step 7 (lane G report, section 2.5), and step 7 restores it. It was:
// fn cosigned(term: &str, ts: i64, who: &Party, cosigner: &Party, price: i64) -> Signed<DeployData> {
//     let mut deploy = naming(term, ts, who, cosigner, price);
//     let cosignature = Cosignature::sign(&deploy, &cosigner.sk, &Secp256k1.name()).unwrap();
//     deploy.data.cosignatures.push(cosignature);
//     deploy
// }

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 12; step 5, ruling O1(b)): this item
// needs the cosigners of step 7 (lane G report, section 2.5), and step 7 restores it. It was:
// const JOINT: &str = r#"new d(`rho:system:deployerId`), c(`rho:system:cosignerId:0`) in {
//     {% new x in { x!(1) | for (_ <- x) { Nil } } %}[d (*) c]
// }"#;

// Added by the ca-canary merge of 2026-11-25 (DR-139 items 12 and 28; step 7): the three items
// above for a v6.1 envelope. In `naming` the cosigner is a policy member that does not sign; in
// `cosigned` both members sign, so the deployer is their compound. Each envelope signs the exact
// intent of `payers` (B1). A term names a member by its policy index (C-2), so `joint_term` is
// JOINT with both names by index.
fn naming(
    term: &str,
    ts: i64,
    who: &Party,
    cosigner: &Party,
    price: u64,
    payers: &[WalletOwner],
) -> DeployEnvelope {
    super::gate_spec::offered_envelope(
        &[(&who.sk, true), (&cosigner.sk, false)],
        ts,
        term,
        1_000,
        price,
        &super::gate_spec::Intent::exact(payers, 1_000, price),
    )
}

// Changed by the ca-canary merge of 2026-11-30 (decision O-3, calibration; R-17, DR-141): the
// caller gives the limit, so that each test of a compound signs the measured work of its own run,
// as the `cosigned` of forms_spec.rs does. It was:
// fn cosigned(
//     term: &str,
//     ts: i64,
//     who: &Party,
//     cosigner: &Party,
//     price: u64,
//     payers: &[WalletOwner],
// ) -> DeployEnvelope {
//     super::gate_spec::exact_envelope(&[&who.sk, &cosigner.sk], ts, term, 1_000, price, payers)
// }
fn cosigned(
    term: &str,
    ts: i64,
    who: &Party,
    cosigner: &Party,
    limit: u64,
    price: u64,
    payers: &[WalletOwner],
) -> DeployEnvelope {
    super::gate_spec::exact_envelope(&[&who.sk, &cosigner.sk], ts, term, limit, price, payers)
}

fn index(a: &Party, b: &Party, who: &Party) -> usize {
    super::gate_spec::member_index(&[&a.pk, &b.pk], &who.pk)
}

fn owners(parties: &[&Party]) -> Vec<WalletOwner> {
    parties.iter().map(|party| party.owner.clone()).collect()
}

fn joint_term(who: &Party, cosigner: &Party) -> String {
    format!(
        r#"new d(`rho:system:cosignerId:{}`), c(`rho:system:cosignerId:{}`) in {{
    {{% new x in {{ x!(1) | for (_ <- x) {{ Nil }} }} %}}[d (*) c]
}}"#,
        index(who, cosigner, who),
        index(who, cosigner, cosigner)
    )
}

// Added by the ca-canary merge of 2026-11-30 (decision O-3, calibration; R-17, DR-141): the work
// of a run of `joint_term`, counted once, which is what the bound of the run counts. It is the
// least limit at which the run completes: 2,685 phlo in each of three measured runs with each
// component paying, and in each of three with a funded joint wallet.
const JOINT_TERM_WORK: u64 = 2_685;

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 7): the outcome, the failure
// class and the phlo of each run of a block, for the messages of the step-7 tests.
// Changed by the ca-canary merge of 2026-11-28 (DR-139 item 14; step 7): the message also names
// the wallet of each charge and the first attempt of each run that the bound refused, for the
// classification of the failures. It was:
// fn runs(played: &casper::rust::v6::executor::ExecutedBlock) -> String {
//     let mut measured = Vec::with_capacity(played.runs.len());
//     for run in &played.runs {
//         measured.push((&run.failure, run.comm_phlo, run.byte_phlo));
//     }
//     format!(
//         "outcomes {:?}; (failure, comm, byte) {:?}",
//         played.outcomes, measured
//     )
// }
fn runs(played: &casper::rust::v6::executor::ExecutedBlock) -> String {
    let mut measured = Vec::with_capacity(played.runs.len());
    let mut refused = Vec::with_capacity(played.runs.len());
    for run in &played.runs {
        measured.push((&run.failure, run.comm_phlo, run.byte_phlo));
        refused.push(refused_attempt(run));
    }
    let mut payers = Vec::with_capacity(played.settlement.charges.len());
    for charge in &played.settlement.charges {
        payers.push(wallet_prefix(&charge.wallet));
    }
    format!(
        "outcomes {:?}; (failure, comm, byte) {:?}; payers {:?}; refused {:?}",
        played.outcomes, measured, payers, refused
    )
}

// Added by the ca-canary merge of 2026-11-28 (DR-139 item 14; step 7): the first attempt of a run
// that the bound refused (not granted, and no owner refused it), with its stage, the byte phlo of
// its row, its regions and its data-only mask.
fn refused_attempt(run: &casper::rust::v6::run::EnvelopeRun) -> String {
    use casper::rust::util::rholang::costacc::production_limits;
    use rholang::rust::interpreter::accounting::byte_accounting::BYTE_COST_SCHEDULE_V1;

    let decoded = rholang::rust::interpreter::accounting::decode_native_budget_recording(
        &run.metered.evidence.recording,
        production_limits::offered_funded_v6_recording_limits(),
    );
    let Ok(recorded) = decoded else {
        return "no recording".to_string();
    };
    let granted = recorded
        .attempts
        .iter()
        .filter(|attempt| attempt.granted)
        .count();
    let first = recorded
        .attempts
        .iter()
        .find(|attempt| !attempt.granted && !attempt.owner_refused);
    match first {
        None => format!("none after {granted} granted"),
        Some(attempt) => {
            let phlo = attempt
                .observation
                .measurement
                .map(|charge| charge.cost(BYTE_COST_SCHEDULE_V1));
            let mut regions = Vec::with_capacity(attempt.observation.authority.regions.len());
            for region in &attempt.observation.authority.regions {
                regions.push(region_label(region));
            }
            format!(
                "{:?} after {granted} granted: byte phlo {:?}, regions {:?}, mask {:?}",
                attempt.occurrence.stage, phlo, regions, attempt.observation.data_only
            )
        }
    }
}

// Added by the ca-canary merge of 2026-11-28 (DR-139 item 14; step 7): a region as its signature
// kind and the first bytes of its lane wallet.
fn region_label(region: &models::rhoapi::CostRegion) -> String {
    use rholang::rust::interpreter::accounting::authority::is_unit_cost_signature;

    match region.signature.as_ref() {
        None => "no signature".to_string(),
        Some(signature) if is_unit_cost_signature(signature) => "unit".to_string(),
        Some(signature) => match casper::rust::v6::meter::lane_owner(signature) {
            Some(owner) => format!("lane {}", wallet_prefix(&wallet_channel_id(&owner))),
            None => "no lane".to_string(),
        },
    }
}

// Added by the ca-canary merge of 2026-11-28 (DR-139 item 14; step 7): the first three bytes of a
// wallet, in hexadecimal.
fn wallet_prefix(wallet: &[u8]) -> String {
    let mut prefix = String::with_capacity(6);
    for byte in wallet.iter().take(3) {
        prefix.push_str(&format!("{byte:02x}"));
    }
    prefix
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 12; step 5, ruling O1(b)): this item
// needs the cosigners of step 7 (lane G report, section 2.5), and step 7 restores it. It was:
// #[tokio::test]
// async fn each_component_of_a_compound_pays_the_full_charge() {
//     let (alice, carol, proposer) = (party(), party(), party());
//     let (rm, pre) = shard(&[(&alice, 100_000), (&carol, 100_000)]).await;
//     let executor = EnvelopeExecutor::new(rm.clone(), 2);
//     let played = executor
//         .execute(
//             &pre,
//             vec![cosigned(JOINT, 1, &alice, &carol, 3)],
//             block_data(&proposer),
//         )
//         .await
//         .expect("the block executes");
//
//     assert_eq!(played.gate.admitted(), vec![true]);
//     assert_eq!(played.gate.entries[0].commitments.len(), 2);
//     let charges = &played.settlement.charges;
//     assert_eq!(charges.len(), 2);
//     let of = |p: &Party| charges.iter().find(|c| c.wallet == wallet(p)).unwrap();
//     let (deployer, component) = (of(&alice), of(&carol));
//     assert_eq!(component.comm_phlo, 1);
//     assert_eq!(deployer.comm_phlo, component.comm_phlo);
//     assert!(component.compute_phlo > 0);
//     assert!(
//         deployer.compute_phlo > component.compute_phlo,
//         "the deployer pays the compound's work in full and the top level as well"
//     );
//     assert_eq!(
//         played.settlement.proposer_credit,
//         deployer.comm_rev + component.comm_rev
//     );
//     assert!(played.settlement.is_balanced());
//
//     let settled = &played.settled_root;
//     let total = |c: &casper::rust::v6::settle::EnvelopeCharge| c.comm_rev + c.compute_rev;
//     let each = total(component);
//     assert_eq!(
//         balance(&rm, settled, &alice).await,
//         100_000 - total(deployer)
//     );
//     assert_eq!(balance(&rm, settled, &carol).await, 100_000 - each);
//     assert_eq!(
//         balance(&rm, settled, &proposer).await,
//         played.settlement.proposer_credit
//     );
//
//     let again = executor
//         .replay(
//             &pre,
//             played.processed.clone(),
//             &played.gate.entries,
//             block_data(&proposer),
//         )
//         .await
//         .expect("the block replays");
//     assert_eq!(again.settled_root, played.settled_root);
//     assert_eq!(again.settlement, played.settlement);
// }
// Added by the ca-canary merge of 2026-11-25 (DR-139 items 12 and 22; step 7): the test above for a
// v6.1 envelope that both members sign. The deployer is their compound, so the top level is paid as
// if it named the compound and each component pays it too (plan A.1; F:297, F:519): both charges
// are equal, where Greg's primary deployer paid the top level alone. A charge's stored-byte REV
// stands for its work (DR-131).
#[tokio::test]
async fn each_component_of_a_compound_pays_the_full_charge() {
    let (alice, carol, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&carol, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let played = executor
        .execute(
            &pre,
            vec![cosigned(
                &joint_term(&alice, &carol),
                1,
                &alice,
                &carol,
                // Changed by the ca-canary merge of 2026-11-30 (decision O-3, calibration; R-17,
                // DR-141): the limit is the work of the run counted once. It was 1,000, in
                // `cosigned`.
                JOINT_TERM_WORK,
                3,
                &owners(&[&alice, &carol]),
            )],
            block_data(&proposer),
        )
        .await
        .expect("the block executes");

    assert_eq!(played.gate.admitted(), vec![true]);
    assert_eq!(played.gate.entries[0].commitments.len(), 2);
    let charges = &played.settlement.charges;
    assert_eq!(charges.len(), 2);
    let of = |p: &Party| {
        charges
            .iter()
            .find(|c| c.wallet == wallet(p))
            .expect("each component has a charge")
    };
    let (first, second) = (of(&alice), of(&carol));
    assert_eq!(second.comm_phlo, 1, "{}", runs(&played));
    assert_eq!(first.comm_phlo, second.comm_phlo);
    assert!(second.byte_phlo > 0);
    assert_eq!(
        first.byte_phlo, second.byte_phlo,
        "each component pays the compound's work and the top level in full"
    );
    // Added by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict B'', test (ii)): the
    // limit is the work of the run counted once, and the run completes. Each component pays the
    // whole work, within its own commitment (F:296), so κ, the sum over the components, is twice
    // the limit. The block executes only when the identity of the meter holds: the native usage
    // is κ plus the owner usage (`check_metered_usage`).
    assert!(
        matches!(played.outcomes.as_slice(), [
            casper::rust::v6::block_record::EnvelopeOutcome::Completed
        ]),
        "{}",
        runs(&played)
    );
    assert_eq!(first.comm_phlo + first.byte_phlo, JOINT_TERM_WORK);
    assert_eq!(
        played.runs[0].comm_phlo + played.runs[0].byte_phlo,
        2 * JOINT_TERM_WORK
    );
    for (party, charge) in [(&alice, first), (&carol, second)] {
        let commitment = played.gate.entries[0]
            .commitments
            .iter()
            .find(|c| c.wallet == wallet(party))
            .expect("each component has a commitment");
        assert!(plus(charge.comm_rev, charge.byte_rev) <= commitment.amount);
    }
    assert_eq!(
        played.settlement.proposer_credit,
        plus(first.comm_rev, second.comm_rev)
    );
    assert!(played.settlement.is_balanced());

    let settled = &played.settled_root;
    let each = |c: &casper::rust::v6::settle::EnvelopeCharge| plus(c.comm_rev, c.byte_rev);
    assert_eq!(
        balance(&rm, settled, &alice).await,
        minus(rev(100_000), each(first))
    );
    assert_eq!(
        balance(&rm, settled, &carol).await,
        minus(rev(100_000), each(second))
    );
    assert_eq!(
        balance(&rm, settled, &proposer).await,
        played.settlement.proposer_credit
    );

    let again = executor
        .replay(
            &pre,
            played.processed.clone(),
            &played.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the block replays");
    assert_eq!(again.settled_root, played.settled_root);
    assert_eq!(again.settlement, played.settlement);
}

// Added by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict B'', test (iii)): the test
// above with a limit one phlo below the work of its run. The run is exhausted, so each component
// pays its whole commitment: "exhausted (signed limit reached): k = phloLimit, so the whole
// commitment is spent, each phlo to the counterparty of its work" (r28:699-700).
#[tokio::test]
async fn each_component_of_an_exhausted_compound_pays_its_whole_commitment() {
    let (alice, carol, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&carol, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let played = executor
        .execute(
            &pre,
            vec![cosigned(
                &joint_term(&alice, &carol),
                1,
                &alice,
                &carol,
                JOINT_TERM_WORK - 1,
                3,
                &owners(&[&alice, &carol]),
            )],
            block_data(&proposer),
        )
        .await
        .expect("the block executes");

    assert_eq!(played.gate.admitted(), vec![true]);
    assert!(
        matches!(played.outcomes.as_slice(), [
            casper::rust::v6::block_record::EnvelopeOutcome::Exhausted
        ]),
        "{}",
        runs(&played)
    );
    let entry = &played.gate.entries[0];
    assert_eq!(entry.commitments.len(), 2);
    let charges = &played.settlement.charges;
    assert_eq!(charges.len(), 2, "{}", runs(&played));
    for party in [&alice, &carol] {
        let commitment = entry
            .commitments
            .iter()
            .find(|c| c.wallet == wallet(party))
            .expect("each component has a commitment");
        let charge = charges
            .iter()
            .find(|c| c.wallet == wallet(party))
            .expect("each component has a charge");
        assert_eq!(
            plus(charge.comm_rev, charge.byte_rev),
            commitment.amount,
            "each component pays its whole commitment"
        );
        assert_eq!(
            balance(&rm, &played.settled_root, party).await,
            minus(rev(100_000), commitment.amount)
        );
    }
    assert!(played.settlement.is_balanced());

    let again = executor
        .replay(
            &pre,
            played.processed.clone(),
            &played.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the block replays");
    assert_eq!(again.settled_root, played.settled_root);
    assert_eq!(again.settlement, played.settlement);
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 12; step 5, ruling O1(b)): this item
// needs the cosigners of step 7 (lane G report, section 2.5), and step 7 restores it. It was:
// #[tokio::test]
// async fn the_gate_refuses_a_compound_that_a_component_cannot_cover_or_did_not_sign() {
//     let (alice, carol, proposer) = (party(), party(), party());
//     let (rm, pre) = shard(&[(&alice, 100_000), (&carol, 10)]).await;
//     let executor = EnvelopeExecutor::new(rm.clone(), 2);
//     let mut tampered = cosigned(JOINT, 3, &alice, &carol, 3);
//     tampered.data.cosignatures[0].sig[4] ^= 1;
//     let played = executor
//         .execute(
//             &pre,
//             vec![
//                 cosigned(JOINT, 1, &alice, &carol, 3),
//                 envelope(JOINT, 2, &alice, 1_000, 3),
//                 tampered,
//             ],
//             block_data(&proposer),
//         )
//         .await
//         .expect("the block executes");
//
//     assert!(matches!(
//         played.gate.entries[0].verdict,
//         Verdict::Refused(Refusal::InsufficientFunds { .. })
//     ));
//     assert_eq!(
//         played.gate.entries[1].verdict,
//         Verdict::Refused(Refusal::ForeignSignature)
//     );
//     assert_eq!(
//         played.gate.entries[2].verdict,
//         Verdict::Refused(Refusal::InvalidTerms)
//     );
//     assert_eq!(balance(&rm, &played.settled_root, &carol).await, 10);
// }
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 12; step 7): the test above for v6.1
// envelopes. A member that did not sign is not selected, so `rho:system:cosignerId:<i>` is not
// bound for it (C-2): the term does not normalize, and the gate refuses it with zero charge (Q12).
// A tampered witness fails verification, so that envelope does not decode (plan C.3, as at :221).
#[tokio::test]
async fn the_gate_refuses_a_compound_that_a_component_cannot_cover_or_did_not_sign() {
    let (alice, carol, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&carol, 10)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let joint = joint_term(&alice, &carol);
    let both = owners(&[&alice, &carol]);
    let complete = super::gate_spec::offered_proto(
        &[(&alice.sk, true), (&carol.sk, true)],
        3,
        &joint,
        1_000,
        3,
        &super::gate_spec::Intent::exact(&both, 1_000, 3),
    );
    let limits = models::rust::cost_protocol_limits::offered_funded_v6_limits().envelope;
    assert!(DeployEnvelope::from_proto(complete.clone(), limits).is_ok());
    let mut tampered = complete;
    let witness = &mut tampered
        .authorization_v61
        .as_mut()
        .expect("a v6.1 envelope has an authorization")
        .witnesses[0];
    let mut signature = witness.signature.to_vec();
    signature[4] ^= 1;
    witness.signature = signature.into();
    assert!(DeployEnvelope::from_proto(tampered, limits).is_err());
    let played = executor
        .execute(
            &pre,
            vec![
                // Changed by the ca-canary merge of 2026-11-30 (decision O-3; R-17, DR-141):
                // `cosigned` takes the limit, and this test keeps the limit 1,000 that `cosigned`
                // had.
                cosigned(&joint, 1, &alice, &carol, 1_000, 3, &both),
                naming(&joint, 2, &alice, &carol, 3, &both),
            ],
            block_data(&proposer),
        )
        .await
        .expect("the block executes");

    assert!(matches!(
        played.gate.entries[0].verdict,
        Verdict::Refused(Refusal::InsufficientFunds { .. })
    ));
    assert_eq!(
        played.gate.entries[1].verdict,
        Verdict::Refused(Refusal::InvalidTerms)
    );
    assert!(played
        .gate
        .entries
        .iter()
        .all(|entry| entry.commitments.is_empty()));
    assert!(played.settlement.debits.is_empty());
    assert_eq!(balance(&rm, &played.settled_root, &carol).await, rev(10));
    assert_eq!(
        balance(&rm, &played.settled_root, &alice).await,
        rev(100_000)
    );
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 12; step 5, ruling O1(b)): this item
// needs the cosigners of step 7 (lane G report, section 2.5), and step 7 restores it. It was:
// async fn seed(
//     rm: &RuntimeManager,
//     root: &StateHash,
//     owner: &WalletOwner,
//     amount: u64,
// ) -> StateHash {
//     use rholang::rust::interpreter::accounting::rev_stack::RevStacks;
//     use rholang::rust::interpreter::rho_runtime::RhoRuntime;
//     use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
//     let mut runtime = rm.spawn_runtime().await.unwrap();
//     runtime
//         .reset(&Blake2b256Hash::from_bytes_prost(root))
//         .await
//         .unwrap();
//     RevStacks::over_hot_store(runtime.reducer.space.hot_store().unwrap())
//         // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): a deposit is a U256
//         // amount. The replaced line was `.deposit(owner, amount)`.
//         .deposit(owner, rev(amount))
//         .unwrap();
//     runtime.create_checkpoint().await.root.to_bytes_prost()
// }
// Added by the ca-canary merge of 2026-11-25 (DR-139 items 12 and 28; step 7): the item above.
async fn seed(
    rm: &RuntimeManager,
    root: &StateHash,
    owner: &WalletOwner,
    amount: u64,
) -> StateHash {
    use rholang::rust::interpreter::rho_runtime::RhoRuntime;
    use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
    let mut runtime = rm.spawn_runtime().await.expect("a runtime spawns");
    runtime
        .reset(&Blake2b256Hash::from_bytes_prost(root))
        .await
        .expect("the runtime resets to the root");
    RevStacks::over_hot_store(runtime.reducer.space.hot_store().expect("a hot store"))
        .deposit(owner, rev(amount))
        .expect("the deposit lands");
    runtime.create_checkpoint().await.root.to_bytes_prost()
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 12; step 5, ruling O1(b)): this item
// needs the cosigners of step 7 (lane G report, section 2.5), and step 7 restores it. It was:
// fn joint(a: &Party, b: &Party) -> WalletOwner {
//     WalletOwner::compound(vec![a.owner.clone(), b.owner.clone()]).unwrap()
// }
// Added by the ca-canary merge of 2026-11-25 (DR-139 items 12 and 28; step 7): the item above.
fn joint(a: &Party, b: &Party) -> WalletOwner {
    WalletOwner::compound(vec![a.owner.clone(), b.owner.clone()])
        .expect("two signers form a compound")
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 12; step 5, ruling O1(b)): this item
// needs the cosigners of step 7 (lane G report, section 2.5), and step 7 restores it. It was:
// #[tokio::test]
// async fn a_funded_joint_wallet_pays_once_for_its_compound() {
//     let (alice, carol, proposer) = (party(), party(), party());
//     let (rm, genesis) = shard(&[(&alice, 100_000), (&carol, 100_000)]).await;
//     let pair = joint(&alice, &carol);
//     let pre = seed(&rm, &genesis, &pair, 50_000).await;
//     let executor = EnvelopeExecutor::new(rm.clone(), 2);
//     let played = executor
//         .execute(
//             &pre,
//             vec![cosigned(JOINT, 1, &alice, &carol, 3)],
//             block_data(&proposer),
//         )
//         .await
//         .expect("the block executes");
//
//     assert_eq!(played.gate.admitted(), vec![true]);
//     let charges = &played.settlement.charges;
//     assert_eq!(charges.len(), 2);
//     let joint_wallet = rholang::rust::interpreter::accounting::rev_stack::wallet_channel_id(&pair);
//     let joint_charge = charges.iter().find(|c| c.wallet == joint_wallet).unwrap();
//     let top_level = charges.iter().find(|c| c.wallet == wallet(&alice)).unwrap();
//     assert_eq!(joint_charge.comm_phlo, 1);
//     assert!(played.settlement.is_balanced());
//     let settled = &played.settled_root;
//     let each = joint_charge.comm_rev + joint_charge.compute_rev;
//     assert_eq!(
//         read_wallet_balance(&rm, settled, &pair).await.unwrap(),
//         50_000 - each
//     );
//     assert_eq!(
//         balance(&rm, settled, &alice).await,
//         100_000 - (top_level.comm_rev + top_level.compute_rev)
//     );
//     assert_eq!(balance(&rm, settled, &carol).await, 100_000);
//
//     let again = executor
//         .replay(
//             &pre,
//             played.processed.clone(),
//             &played.gate.entries,
//             block_data(&proposer),
//         )
//         .await
//         .expect("the block replays");
//     assert_eq!(again.settled_root, played.settled_root);
// }
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the test above for a v6.1
// envelope that both members sign. The deployer is the compound, and its joint wallet holds REV,
// so the joint wallet pays its region and the top level, once (plan A.1; F:297): it is the only
// paying wallet, and the signed intent names it alone (B1).
#[tokio::test]
async fn a_funded_joint_wallet_pays_once_for_its_compound() {
    let (alice, carol, proposer) = (party(), party(), party());
    let (rm, genesis) = shard(&[(&alice, 100_000), (&carol, 100_000)]).await;
    let pair = joint(&alice, &carol);
    let pre = seed(&rm, &genesis, &pair, 50_000).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let played = executor
        .execute(
            &pre,
            vec![cosigned(
                &joint_term(&alice, &carol),
                1,
                &alice,
                &carol,
                // Changed by the ca-canary merge of 2026-11-30 (decision O-3, calibration; R-17,
                // DR-141): the limit is the work of the run counted once, which the joint wallet
                // pays once. It was 1,000, in `cosigned`.
                JOINT_TERM_WORK,
                3,
                std::slice::from_ref(&pair),
            )],
            block_data(&proposer),
        )
        .await
        .expect("the block executes");

    assert_eq!(played.gate.admitted(), vec![true]);
    let joint_wallet = wallet_channel_id(&pair);
    let charges = &played.settlement.charges;
    assert_eq!(charges.len(), 1, "{charges:?}");
    let joint_charge = &charges[0];
    assert_eq!(joint_charge.wallet, joint_wallet);
    assert_eq!(joint_charge.comm_phlo, 1, "{}", runs(&played));
    assert!(played.settlement.is_balanced());
    let settled = &played.settled_root;
    assert_eq!(
        read_wallet_balance(&rm, settled, &pair)
            .await
            .expect("the joint wallet reads"),
        minus(
            rev(50_000),
            plus(joint_charge.comm_rev, joint_charge.byte_rev)
        )
    );
    assert_eq!(balance(&rm, settled, &alice).await, rev(100_000));
    assert_eq!(balance(&rm, settled, &carol).await, rev(100_000));

    let again = executor
        .replay(
            &pre,
            played.processed.clone(),
            &played.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the block replays");
    assert_eq!(again.settled_root, played.settled_root);
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 12; step 5, ruling O1(b)): this item
// needs the cosigners of step 7 (lane G report, section 2.5), and step 7 restores it. It was:
// #[tokio::test]
// async fn a_joint_wallet_is_spent_only_by_all_its_signers() {
//     let (alice, carol, bob, proposer) = (party(), party(), party(), party());
//     let (rm, genesis) = shard(&[(&alice, 100_000), (&carol, 100_000)]).await;
//     let pair = joint(&alice, &carol);
//     let pre = seed(&rm, &genesis, &pair, 50_000).await;
//     let executor = EnvelopeExecutor::new(rm.clone(), 2);
//     let address = VaultAddress::from_public_key(&bob.pk).unwrap().to_base58();
//     let spend = format!(
//         r#"new w(`rho:rev:wallet`), d(`rho:system:deployerId`), c(`rho:system:cosignerId:0`) in {{
//              {{% w!("transfer", ((*d, *c), "{address}", 700), "out") %}}[d (*) c]
//            }}"#
//     );
//     let played = executor
//         .execute(
//             &pre,
//             vec![cosigned(&spend, 1, &alice, &carol, 3)],
//             block_data(&proposer),
//         )
//         .await
//         .expect("the block executes");
//     assert_eq!(played.gate.admitted(), vec![true]);
//     let settled = &played.settled_root;
//     let paid = played
//         .settlement
//         .debits
//         .get(&wallet_channel_id(&pair))
//         .copied()
//         .unwrap_or(0);
//     assert_eq!(
//         read_wallet_balance(&rm, settled, &pair).await.unwrap(),
//         50_000 - 700 - paid
//     );
//     assert_eq!(balance(&rm, settled, &bob).await, 700);
//
//     let leak = r#"new d(`rho:system:deployerId`) in { @"carol"!(*d) }"#;
//     let leaked = executor
//         .execute(
//             &pre,
//             vec![envelope(leak, 2, &carol, 1_000, 3)],
//             block_data(&proposer),
//         )
//         .await
//         .expect("the leak executes");
//     let alone = format!(
//         r#"new w(`rho:rev:wallet`), d(`rho:system:deployerId`) in {{
//              for (@c <- @"carol") {{ w!("transfer", ((*d, c), "{address}", 700), "out") }}
//            }}"#
//     );
//     let played = executor
//         .execute(
//             &leaked.settled_root,
//             vec![envelope(&alone, 3, &alice, 1_000, 3)],
//             block_data(&proposer),
//         )
//         .await
//         .expect("the block executes");
//     assert_eq!(played.gate.admitted(), vec![true]);
//     let settled = &played.settled_root;
//     let paid = played
//         .settlement
//         .debits
//         .get(&wallet_channel_id(&pair))
//         .copied()
//         .unwrap_or(0);
//     assert_eq!(
//         read_wallet_balance(&rm, settled, &pair).await.unwrap(),
//         50_000 - paid
//     );
//     assert_eq!(balance(&rm, settled, &bob).await, 0);
// }
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 12; step 7): the test above for v6.1
// envelopes. Both members sign the spend and name each other by index (C-2); the funded joint
// wallet is its only paying wallet (A.1). The leak and the spend that one signer tries alone are
// single-signer envelopes, each paid by its signer.
#[tokio::test]
async fn a_joint_wallet_is_spent_only_by_all_its_signers() {
    let (alice, carol, bob, proposer) = (party(), party(), party(), party());
    let (rm, genesis) = shard(&[(&alice, 100_000), (&carol, 100_000)]).await;
    let pair = joint(&alice, &carol);
    let pre = seed(&rm, &genesis, &pair, 50_000).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let address = VaultAddress::from_public_key(&bob.pk)
        .expect("bob has an address")
        .to_base58();
    let spend = format!(
        r#"new w(`rho:rev:wallet`), d(`rho:system:cosignerId:{}`), c(`rho:system:cosignerId:{}`) in {{
             {{% w!("transfer", ((*d, *c), "{address}", 700), "out") %}}[d (*) c]
           }}"#,
        index(&alice, &carol, &alice),
        index(&alice, &carol, &carol)
    );
    let played = executor
        .execute(
            &pre,
            vec![cosigned(
                &spend,
                1,
                &alice,
                &carol,
                // Changed by the ca-canary merge of 2026-11-30 (decision O-3, calibration; R-17,
                // DR-141): the limit is the largest measured work of the run counted once, 3,389
                // phlo with a 54-character payee address (3,387 with 53). It was 1,000, in
                // `cosigned`.
                3_389,
                3,
                std::slice::from_ref(&pair),
            )],
            block_data(&proposer),
        )
        .await
        .expect("the block executes");
    assert_eq!(played.gate.admitted(), vec![true]);
    let settled = &played.settled_root;
    let paid_by_pair = |block: &casper::rust::v6::executor::ExecutedBlock| {
        block
            .settlement
            .debits
            .get(&wallet_channel_id(&pair))
            .copied()
            .unwrap_or(U256::ZERO)
    };
    assert_eq!(
        read_wallet_balance(&rm, settled, &pair)
            .await
            .expect("the joint wallet reads"),
        minus(minus(rev(50_000), rev(700)), paid_by_pair(&played)),
        "{}",
        runs(&played)
    );
    assert_eq!(balance(&rm, settled, &bob).await, rev(700));

    let leak = r#"new d(`rho:system:deployerId`) in { @"carol"!(*d) }"#;
    let leaked = executor
        .execute(
            &pre,
            vec![super::gate_spec::exact_envelope(
                &[&carol.sk],
                2,
                leak,
                1_000,
                3,
                std::slice::from_ref(&carol.owner),
            )],
            block_data(&proposer),
        )
        .await
        .expect("the leak executes");
    let alone = format!(
        r#"new w(`rho:rev:wallet`), d(`rho:system:deployerId`) in {{
             for (@c <- @"carol") {{ w!("transfer", ((*d, c), "{address}", 700), "out") }}
           }}"#
    );
    let played = executor
        .execute(
            &leaked.settled_root,
            vec![super::gate_spec::exact_envelope(
                &[&alice.sk],
                3,
                &alone,
                // Changed by the ca-canary merge of 2026-11-25 (decision O-3, calibration): the
                // limit is the largest measured cost of the run, 4,846 phlo with a 54-character
                // payee address. It was:
                // 1_000,
                4_846,
                3,
                std::slice::from_ref(&alice.owner),
            )],
            block_data(&proposer),
        )
        .await
        .expect("the block executes");
    assert_eq!(played.gate.admitted(), vec![true]);
    let settled = &played.settled_root;
    assert_eq!(
        read_wallet_balance(&rm, settled, &pair)
            .await
            .expect("the joint wallet reads"),
        minus(rev(50_000), paid_by_pair(&played))
    );
    assert_eq!(balance(&rm, settled, &bob).await, U256::ZERO);
}

#[tokio::test]
async fn the_gate_admits_a_mint_of_a_kind_and_the_block_replays() {
    let (alice, proposer) = (party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let mint = r#"new k, d(`rho:system:deployerId`) in { {% d :: d :: () %}[k] }"#;
    let played = executor
        .execute(
            &pre,
            vec![envelope(mint, 1, &alice, 1_000, 3)],
            block_data(&proposer),
        )
        .await
        .expect("the block executes");
    assert_eq!(played.gate.admitted(), vec![true]);
    assert!(!played.processed[0].is_failed);
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced line was
    // `assert_eq!(balance(&rm, &played.mid_root, &alice).await, 100_000);`.
    assert_eq!(balance(&rm, &played.mid_root, &alice).await, rev(100_000));
    let again = executor
        .replay(
            &pre,
            played.processed.clone(),
            &played.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the block replays");
    assert_eq!(again.settled_root, played.settled_root);
}

async fn published(rm: &RuntimeManager, root: &StateHash, channel: &str) -> Vec<u8> {
    let cells = cells_at(rm, root).await.unwrap();
    let data = cells.get_data(&RhoString::create_par(channel.to_string()));
    let [datum] = data.as_slice() else {
        panic!("one datum on {channel}");
    };
    let par = &datum.a.pars[0];
    let name = match par.bundles.as_slice() {
        [bundle] => bundle.body.clone().unwrap(),
        _ => par.clone(),
    };
    match &name.unforgeables[0].unf_instance {
        Some(UnfInstance::GPrivateBody(private)) => private.id.clone(),
        other => panic!("{other:?}"),
    }
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): a balance is a U256 amount. The
// replaced line was `) -> u64 {`.
async fn kind_balance(
    rm: &RuntimeManager,
    root: &StateHash,
    kind: &TokenKind,
    owner: &WalletOwner,
) -> U256 {
    RevStacks::new(Arc::new(cells_at(rm, root).await.unwrap()))
        .of_kind(kind)
        .balance(owner)
        .unwrap()
}

#[tokio::test]
async fn a_kind_mint_and_a_kind_transfer_reach_the_settled_root() {
    let (alice, proposer) = (party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let mint = r#"new k, d(`rho:system:deployerId`) in {
        {% d :: d :: d :: () %}[k] | @"pub"!(bundle0{*k})
    }"#;
    let minted = executor
        .execute(
            &pre,
            vec![envelope(mint, 1, &alice, 1_000, 3)],
            block_data(&proposer),
        )
        .await
        .expect("the mint executes");
    assert_eq!(minted.gate.admitted(), vec![true]);
    assert!(!minted.processed[0].is_failed);
    assert!(minted
        .settlement
        .transfers
        .iter()
        .any(|t| t.from == Source::Mint));
    let kind = TokenKind::from_name(published(&rm, &minted.settled_root, "pub").await).unwrap();
    assert!(!kind.is_rev());
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced line was `3`.
    assert_eq!(
        kind_balance(&rm, &minted.settled_root, &kind, &alice.owner).await,
        rev(3)
    );
    let again = executor
        .replay(
            &pre,
            minted.processed.clone(),
            &minted.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the mint replays");
    assert_eq!(again.settled_root, minted.settled_root);

    let give = r#"new slot in {
        for (kind <<- @"pub") { {% slot :: slot :: () %}[kind] } | @"slot"!(*slot)
    }"#;
    let given = executor
        .execute(
            &minted.settled_root,
            // Changed by the ca-canary merge of 2026-12-01 (decision O-3, calibration; R-18,
            // DR-143): the limit is the measured cost of the transfer, 3,611 phlo in each of three
            // runs. It was:
            // vec![envelope(give, 2, &alice, 1_000, 3)],
            vec![envelope(give, 2, &alice, 3_611, 3)],
            block_data(&proposer),
        )
        .await
        .expect("the transfer executes");
    assert_eq!(given.gate.admitted(), vec![true]);
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 7): the message names the
    // outcome and the phlo of the run. It was:
    // assert!(!given.processed[0].is_failed);
    assert!(!given.processed[0].is_failed, "{}", runs(&given));
    let settled = &given.settled_root;
    let slot = WalletOwner::Unforgeable(published(&rm, settled, "slot").await);
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): amounts are U256, and the
    // arithmetic is checked. The replaced lines were:
    // assert_eq!(kind_balance(&rm, settled, &kind, &alice.owner).await, 1);
    // assert_eq!(kind_balance(&rm, settled, &kind, &slot).await, 2);
    // balance(&rm, settled, &alice).await + given.settlement.debited(),
    assert_eq!(
        kind_balance(&rm, settled, &kind, &alice.owner).await,
        rev(1)
    );
    assert_eq!(kind_balance(&rm, settled, &kind, &slot).await, rev(2));
    assert_eq!(
        plus(
            balance(&rm, settled, &alice).await,
            debited(&given.settlement)
        ),
        balance(&rm, &minted.settled_root, &alice).await
    );
    let again = executor
        .replay(
            &minted.settled_root,
            given.processed.clone(),
            &given.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the transfer replays");
    assert_eq!(again.settled_root, given.settled_root);
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 12; step 5, ruling O1(b)): this item
// needs the cosigners of step 7 (lane G report, section 2.5), and step 7 restores it. It was:
// #[tokio::test]
// async fn a_lifted_cosignature_carries_no_authority_under_another_deployer() {
//     let (alice, bob, carol, mallory, proposer) = (party(), party(), party(), party(), party());
//     let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 50_000), (&mallory, 100_000)]).await;
//     let executor = EnvelopeExecutor::new(rm.clone(), 2);
//     let address = VaultAddress::from_public_key(&carol.pk)
//         .unwrap()
//         .to_base58();
//     let term = format!(
//         r#"new w(`rho:rev:wallet`), c(`rho:system:cosignerId:0`) in {{
//              {{% w!("transfer", (*c, "{address}", 700), "out") %}}[c]
//            }}"#
//     );
//     let original = cosigned(&term, 1, &alice, &bob, 1);
//     let mut data = original.data.clone();
//     data.cosignatures.clear();
//     let mut lifted = Signed::create(data, Box::new(Secp256k1), mallory.sk.clone()).unwrap();
//     lifted
//         .data
//         .cosignatures
//         .push(original.data.cosignatures[0].clone());
//     let played = executor
//         .execute(&pre, vec![original, lifted], block_data(&proposer))
//         .await
//         .expect("the block executes");
//     assert_eq!(played.gate.admitted(), vec![true, false]);
//     assert_eq!(
//         played.gate.entries[1].verdict,
//         Verdict::Refused(Refusal::InvalidTerms)
//     );
//     let settled = &played.settled_root;
//     assert_eq!(balance(&rm, settled, &carol).await, 700);
//     assert_eq!(
//         balance(&rm, settled, &bob).await,
//         50_000 - 700 - paid(&played, &bob)
//     );
//     let again = executor
//         .replay(
//             &pre,
//             played.processed.clone(),
//             &played.gate.entries,
//             block_data(&proposer),
//         )
//         .await
//         .expect("the block replays");
//     assert_eq!(again.settled_root, played.settled_root);
// }
// Added by the ca-canary merge of 2026-11-25 (DR-139 items 4 and 12; step 7): the test above,
// rewritten for v6.1 (plan C.3). A member's witness signs the envelope's policy, so Bob's witness
// lifted into an envelope with the same payload and intent under the policy {Mallory, Bob} fails
// verification, and that envelope does not decode; with Bob's own witness it decodes. The
// original runs. Its deployer is the compound of Alice and Bob, whose components pay the top level
// (A.1), and Bob's seal pays the transfer.
#[tokio::test]
async fn a_lifted_cosignature_carries_no_authority_under_another_deployer() {
    let (alice, bob, carol, mallory, proposer) = (party(), party(), party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 50_000), (&mallory, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let address = VaultAddress::from_public_key(&carol.pk)
        .expect("carol has an address")
        .to_base58();
    let term = format!(
        r#"new w(`rho:rev:wallet`), c(`rho:system:cosignerId:{}`) in {{
             {{% w!("transfer", (*c, "{address}", 700), "out") %}}[c]
           }}"#,
        index(&alice, &bob, &bob)
    );
    // Changed by the ca-canary merge of 2026-11-25 (decision O-3, calibration): the intent and both
    // limits are the largest measured cost of the original envelope's run, 2,970 phlo with a
    // 54-character payee address. The line was
    // `let intent = super::gate_spec::Intent::exact(&owners(&[&alice, &bob]), 1_000, 1);`, and
    // each limit was `1_000`.
    let intent = super::gate_spec::Intent::exact(&owners(&[&alice, &bob]), 2_970, 1);
    let original = super::gate_spec::offered_proto(
        &[(&alice.sk, true), (&bob.sk, true)],
        1,
        &term,
        2_970,
        1,
        &intent,
    );
    let mut lifted = super::gate_spec::offered_proto(
        &[(&mallory.sk, true), (&bob.sk, true)],
        1,
        &term,
        2_970,
        1,
        &intent,
    );
    let limits = models::rust::cost_protocol_limits::offered_funded_v6_limits().envelope;
    assert!(DeployEnvelope::from_proto(lifted.clone(), limits).is_ok());
    let bobs_witness = original
        .authorization_v61
        .as_ref()
        .expect("a v6.1 envelope has an authorization")
        .witnesses
        .iter()
        .find(|witness| witness.member_index as usize == index(&alice, &bob, &bob))
        .expect("bob signed the original")
        .signature
        .clone();
    lifted
        .authorization_v61
        .as_mut()
        .expect("a v6.1 envelope has an authorization")
        .witnesses
        .iter_mut()
        .find(|witness| witness.member_index as usize == index(&mallory, &bob, &bob))
        .expect("bob is a member of the lifted envelope")
        .signature = bobs_witness;
    assert!(DeployEnvelope::from_proto(lifted, limits).is_err());
    let original = DeployEnvelope::from_proto(original, limits).expect("the original decodes");
    let played = executor
        .execute(&pre, vec![original], block_data(&proposer))
        .await
        .expect("the block executes");
    assert_eq!(played.gate.admitted(), vec![true]);
    let settled = &played.settled_root;
    assert_eq!(
        balance(&rm, settled, &carol).await,
        rev(700),
        "{}",
        runs(&played)
    );
    assert_eq!(
        balance(&rm, settled, &bob).await,
        minus(minus(rev(50_000), rev(700)), paid(&played, &bob))
    );
    let again = executor
        .replay(
            &pre,
            played.processed.clone(),
            &played.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the block replays");
    assert_eq!(again.settled_root, played.settled_root);
}

// Changed by the ca-canary merge of 2026-11-30 (ruling of 2026-11-29, point 5; DR-139 item 14):
// item D is decided. A receive stored by a deployment keeps that deployment's seal, and its
// continuation is charged there, not to the deployment whose send fired it (F:264, r28:646).
// Bob's owner-draw row replaces Greg's surface charge: its comm_phlo is the cell, its comm_rev is
// the cell at price 1, and its comm_rev + byte_rev is the owed amount, the cell and the work at
// price 1. Amounts are U256 (DR-139 item 3). The test also checks that the store completes, and
// the message of each check names the runs. It was:
// git show 3c5d4fe4c:casper/tests/v6/region_spec.rs | sed -n '714,768p'
#[tokio::test]
async fn a_fired_continuation_draws_on_its_author_not_on_the_firing_region() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let store = r#"new slot in { for (_ <- @"x") { slot :: () } | @"slot"!(*slot) }"#;
    let first = executor
        .execute(
            &pre,
            // Changed by the ca-canary merge of 2026-12-01 (decision O-3, calibration; DR-139 item
            // 14): the limit is the measured cost of the store, 1,625 phlo in each of three runs,
            // as lane T4 measured. It was:
            // vec![envelope(store, 1, &bob, 1_000, 1)],
            vec![envelope(store, 1, &bob, 1_625, 1)],
            block_data(&proposer),
        )
        .await
        .expect("the store executes");
    assert!(!first.processed[0].is_failed, "store: {}", runs(&first));
    let fire = r#"new d(`rho:system:deployerId`) in { {% @"x"!(1) %}[d] }"#;
    let second = executor
        .execute(
            &first.settled_root,
            vec![envelope(fire, 2, &alice, 1_000, 1)],
            block_data(&proposer),
        )
        .await
        .expect("the firing executes");
    assert!(
        !second.processed[0].is_failed,
        "store: {}; firing: {}",
        runs(&first),
        runs(&second)
    );
    let root = &second.settled_root;
    assert_eq!(rev_at(&rm, root, "slot").await, rev(1));
    assert!(paid(&second, &bob) > U256::ZERO);
    let installer = second
        .settlement
        .owner_draws
        .iter()
        .find(|row| row.wallet == wallet(&bob))
        .expect("the installer's region is charged");
    assert_eq!(installer.comm_phlo, 1);
    assert_eq!(installer.comm_rev, U256::ONE);
    assert_eq!(
        plus(installer.comm_rev, installer.byte_rev),
        rev(installer.comm_phlo + installer.byte_phlo)
    );
    assert_eq!(
        balance(&rm, root, &bob).await,
        minus(
            minus(minus(rev(100_000), paid(&first, &bob)), paid(&second, &bob)),
            rev(1)
        )
    );
    assert_eq!(
        balance(&rm, root, &alice).await,
        minus(rev(100_000), paid(&second, &alice))
    );
    let again = executor
        .replay(
            &first.settled_root,
            second.processed.clone(),
            &second.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the firing replays");
    assert_eq!(again.settled_root, second.settled_root);
}

#[tokio::test]
async fn a_region_sealed_in_its_origin_pays_from_its_sealer_for_any_later_runner() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let store = r#"new d(`rho:system:deployerId`), slot in {
        for (_ <= @"pub") { {% slot :: () %}[d] } | @"slot"!(*slot)
    }"#;
    let mut root = pre.clone();
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): amounts are U256, and the
    // arithmetic is checked. The replaced lines were `let mut alice_paid = 0;` and
    // `let mut bob_paid = 0;`.
    let mut alice_paid = U256::ZERO;
    let mut bob_paid = U256::ZERO;
    for (ts, who, term) in [
        (1, &alice, store),
        (2, &bob, r#"@"pub"!(0)"#),
        (3, &alice, r#"@"pub"!(0)"#),
    ] {
        let played = executor
            .execute(
                &root,
                // Changed by the ca-canary merge of 2026-11-25 (decision O-3, calibration): the
                // limit is the largest measured cost of the three runs, 1,712 phlo for the store
                // (769 and 1,589 phlo for the sends). It was:
                // vec![envelope(term, ts, who, 1_000, 1)],
                vec![envelope(term, ts, who, 1_712, 1)],
                block_data(&proposer),
            )
            .await
            .expect("the block executes");
        assert_eq!(played.gate.admitted(), vec![true]);
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 7): the message also
        // names the outcome and the phlo of the run. It was:
        // assert!(!played.processed[0].is_failed, "{term}");
        assert!(!played.processed[0].is_failed, "{term}: {}", runs(&played));
        let again = executor
            .replay(
                &root,
                played.processed.clone(),
                &played.gate.entries,
                block_data(&proposer),
            )
            .await
            .expect("the block replays");
        assert_eq!(again.settled_root, played.settled_root);
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced lines were
        // `alice_paid += paid(&played, &alice);` and `bob_paid += paid(&played, &bob);`.
        alice_paid = plus(alice_paid, paid(&played, &alice));
        bob_paid = plus(bob_paid, paid(&played, &bob));
        root = played.settled_root.clone();
    }
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced lines were:
    // assert_eq!(rev_at(&rm, &root, "slot").await, 2);
    // assert_eq!(balance(&rm, &root, &alice).await, 100_000 - alice_paid - 2);
    // assert_eq!(balance(&rm, &root, &bob).await, 100_000 - bob_paid);
    assert_eq!(rev_at(&rm, &root, "slot").await, rev(2));
    assert_eq!(
        balance(&rm, &root, &alice).await,
        minus(minus(rev(100_000), alice_paid), rev(2))
    );
    assert_eq!(
        balance(&rm, &root, &bob).await,
        minus(rev(100_000), bob_paid)
    );
}

#[tokio::test]
async fn data_sent_to_an_owners_contract_runs_under_the_owners_membrane_and_is_paid_there() {
    let (alice, mallory, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&mallory, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let contract = r#"new d(`rho:system:deployerId`) in {
        @"aid"!(*d) | for (p <= @"eval") { *p }
    }"#;
    let first = executor
        .execute(
            &pre,
            // Changed by the ca-canary merge of 2026-11-25 (decision O-3, calibration): the limit
            // is the measured cost of the run, 1,632 phlo. It was:
            // vec![envelope(contract, 1, &alice, 1_000, 1)],
            vec![envelope(contract, 1, &alice, 1_632, 1)],
            block_data(&proposer),
        )
        .await
        .expect("the contract executes");
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 7): the message names the
    // outcome and the phlo of the run. It was:
    // assert!(!first.processed[0].is_failed);
    assert!(!first.processed[0].is_failed, "{}", runs(&first));
    let sent = r#"new slot in {
        for (a <<- @"aid") { @"eval"!({% slot :: slot :: () %}[a]) } | @"slot"!(*slot)
    }"#;
    let second = executor
        .execute(
            &first.settled_root,
            // Changed by the ca-canary merge of 2026-12-01 (decision O-3, calibration; R-19,
            // DR-144): the limit is the measured cost of the delivery, 3,541 phlo in each of three
            // runs. It was:
            // vec![envelope(sent, 2, &mallory, 1_000, 1)],
            vec![envelope(sent, 2, &mallory, 3_541, 1)],
            block_data(&proposer),
        )
        .await
        .expect("the delivery executes");
    let root = &second.settled_root;
    assert!(!second.processed[0].is_failed);
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): amounts are U256, the
    // arithmetic is checked, and the surface draws are beside the settlement. The replaced lines
    // were `assert_eq!(rev_at(&rm, root, "slot").await, 2);`,
    // `100_000 - paid(&first, &alice) - 2 - paid(&second, &alice)`,
    // `100_000 - paid(&second, &mallory)`, `let owner = second`, `.settlement` and
    // `.surface_charges`.
    assert_eq!(rev_at(&rm, root, "slot").await, rev(2));
    assert_eq!(
        balance(&rm, root, &alice).await,
        minus(
            minus(minus(rev(100_000), paid(&first, &alice)), rev(2)),
            paid(&second, &alice)
        )
    );
    assert_eq!(
        balance(&rm, root, &mallory).await,
        minus(rev(100_000), paid(&second, &mallory))
    );
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5, ruling O4): the
    // owner's draw is an owner-draw row of the settlement (S4). It was:
    // let owner = second
    //     .surface_charges
    //     .iter()
    //     .find(|sc| sc.purse == alice.owner)
    //     .expect("the owner's membrane is charged");
    // assert!(
    //     owner.compute > 0,
    //     "the owner pays for the continuation's work"
    // );
    let owner = second
        .settlement
        .owner_draws
        .iter()
        .find(|row| row.wallet == wallet(&alice))
        .expect("the owner's region is charged");
    assert!(
        owner.comm_phlo + owner.byte_phlo > 0,
        "the owner pays for the continuation's work"
    );
    let sender = second
        .settlement
        .charges
        .iter()
        .find(|c| c.wallet == wallet(&mallory))
        .expect("the sender pays its own part");
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6, DR-131): a run holds
    // its stored-byte phlo. Step 5 of the merge plan re-pins this comparison under the branch
    // meter. The replaced line was `sender.compute_phlo, second.runs[0].compute_phlo,`.
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5, re-pin R4): the
    // client's charge row holds the client usage of its only lane, which is the run's recorded κ
    // (S4, S5). The replaced line was `sender.compute_phlo, second.runs[0].byte_phlo,`.
    assert_eq!(
        (sender.comm_phlo, sender.byte_phlo),
        (second.runs[0].comm_phlo, second.runs[0].byte_phlo),
        "the client's run counts only the client's own work (Decision 86)"
    );
    let again = executor
        .replay(
            &first.settled_root,
            second.processed.clone(),
            &second.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the delivery replays");
    assert_eq!(again.settled_root, second.settled_root);
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 12; step 5, ruling O1(b)): this item
// needs the cosigners of step 7 (lane G report, section 2.5), and step 7 restores it. It was:
// #[tokio::test]
// async fn a_stack_under_a_cosigners_seal_draws_on_the_cosigner_not_the_deployer() {
//     let (alice, bob, proposer) = (party(), party(), party());
//     let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 100_000)]).await;
//     let executor = EnvelopeExecutor::new(rm.clone(), 2);
//     let term = r#"new a(`rho:system:cosignerId:0`), slot in {
//         {% @"x"!(1) | slot :: slot :: () %}[a] | @"slot"!(*slot)
//     }"#;
//     let played = executor
//         .execute(
//             &pre,
//             vec![cosigned(term, 1, &bob, &alice, 1)],
//             block_data(&proposer),
//         )
//         .await
//         .expect("the block executes");
//     assert_eq!(played.gate.admitted(), vec![true]);
//     assert!(!played.processed[0].is_failed);
//     let settled = &played.settled_root;
//     assert_eq!(rev_at(&rm, settled, "slot").await, 2);
//     assert_eq!(
//         balance(&rm, settled, &alice).await,
//         100_000 - paid(&played, &alice) - 2
//     );
//     let top_level = paid(&played, &bob);
//     assert!(
//         top_level > 0,
//         "the deployer pays for the top level under its implicit seal"
//     );
//     assert_eq!(balance(&rm, settled, &bob).await, 100_000 - top_level);
//     let again = executor
//         .replay(
//             &pre,
//             played.processed.clone(),
//             &played.gate.entries,
//             block_data(&proposer),
//         )
//         .await
//         .expect("the block replays");
//     assert_eq!(again.settled_root, played.settled_root);
// }
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 12; step 7): the test above for a v6.1
// envelope that both members sign; the seal names Alice by index (C-2). The deployer is the
// compound of Bob and Alice, so each pays the top level as a component (A.1), and only Alice's
// seal moves the stack's two units.
#[tokio::test]
async fn a_stack_under_a_cosigners_seal_draws_on_the_cosigner_not_the_deployer() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let term = format!(
        r#"new a(`rho:system:cosignerId:{}`), slot in {{
        {{% @"x"!(1) | slot :: slot :: () %}}[a] | @"slot"!(*slot)
    }}"#,
        index(&bob, &alice, &alice)
    );
    let played = executor
        .execute(
            &pre,
            vec![cosigned(
                &term,
                1,
                &bob,
                &alice,
                // Changed by the ca-canary merge of 2026-11-30 (decision O-3, calibration; R-17,
                // DR-141): the limit is the work of the run counted once, 1,906 phlo in each of
                // three measured runs. It was 1,000, in `cosigned`.
                1_906,
                1,
                &owners(&[&alice, &bob]),
            )],
            block_data(&proposer),
        )
        .await
        .expect("the block executes");
    assert_eq!(played.gate.admitted(), vec![true]);
    assert!(!played.processed[0].is_failed, "{}", runs(&played));
    let settled = &played.settled_root;
    assert_eq!(rev_at(&rm, settled, "slot").await, rev(2));
    assert_eq!(
        balance(&rm, settled, &alice).await,
        minus(minus(rev(100_000), paid(&played, &alice)), rev(2))
    );
    let top_level = paid(&played, &bob);
    assert!(
        top_level > U256::ZERO,
        "bob pays the top level as a component of the compound deployer"
    );
    assert_eq!(
        balance(&rm, settled, &bob).await,
        minus(rev(100_000), top_level)
    );
    let again = executor
        .replay(
            &pre,
            played.processed.clone(),
            &played.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the block replays");
    assert_eq!(again.settled_root, played.settled_root);
}

// Changed by the ca-canary merge of 2026-12-01 (decision O-3; DR-139 items 12 and 28): the
// cosigners of step 7 have landed (C-2), so the test returns below in the merged cosigner form: the
// seal names Bob by his index, and `cosigned` takes the limit and the paying wallets. The gate
// refuses the term (`InvalidTerms`), and a refusal pays nothing (DR-139 item 28, amended on
// 2026-11-30), so the port keeps Greg's property with each charge read from the run: only the
// deployer can be charged, and the cosigner pays nothing. Greg's checks that the gate admits the
// term and that its run fails do not hold at the merged gate; the test after the port checks the
// refusal. It was: "Changed by the ca-canary merge of 2026-11-25 (DR-139 item 12; step 5, ruling
// O1(b)): this item needs the cosigners of step 7 (lane G report, section 2.5), and step 7
// restores it." Greg's test was:
// #[tokio::test]
// async fn a_term_that_fails_to_normalize_is_charged_to_the_deployer_alone() {
//     let (alice, bob, proposer) = (party(), party(), party());
//     let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 100_000)]).await;
//     let executor = EnvelopeExecutor::new(rm.clone(), 2);
//     let broken = r#"new c(`rho:system:cosignerId:0`), slot in { {% slot :: () %}[c] | nope }"#;
//     let played = executor
//         .execute(
//             &pre,
//             vec![cosigned(broken, 1, &alice, &bob, 1)],
//             block_data(&proposer),
//         )
//         .await
//         .expect("the block executes");
//     assert_eq!(played.gate.admitted(), vec![true]);
//     assert!(played.processed[0].is_failed);
//     assert!(played.settlement.transfers.is_empty());
//     let debited: Vec<_> = played.settlement.debits.keys().cloned().collect();
//     assert_eq!(debited, vec![wallet(&alice)]);
//     let settled = &played.settled_root;
//     assert_eq!(
//         balance(&rm, settled, &alice).await,
//         100_000 - paid(&played, &alice)
//     );
//     assert_eq!(balance(&rm, settled, &bob).await, 100_000);
//     let again = executor
//         .replay(
//             &pre,
//             played.processed.clone(),
//             &played.gate.entries,
//             block_data(&proposer),
//         )
//         .await
//         .expect("the block replays");
//     assert_eq!(again.settled_root, played.settled_root);
// }
#[tokio::test]
async fn a_term_that_fails_to_normalize_is_charged_to_the_deployer_alone() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let broken = format!(
        r#"new c(`rho:system:cosignerId:{}`), slot in {{ {{% slot :: () %}}[c] | nope }}"#,
        index(&alice, &bob, &bob)
    );
    let played = executor
        .execute(
            &pre,
            vec![cosigned(
                &broken,
                1,
                &alice,
                &bob,
                1_000,
                1,
                &owners(&[&alice, &bob]),
            )],
            block_data(&proposer),
        )
        .await
        .expect("the block executes");
    assert!(played.settlement.transfers.is_empty());
    assert!(
        played
            .settlement
            .debits
            .keys()
            .all(|payer| *payer == wallet(&alice)),
        "only the deployer can be charged"
    );
    assert!(
        played
            .settlement
            .charges
            .iter()
            .all(|charge| charge.wallet == wallet(&alice)),
        "only the deployer can have a charge row"
    );
    assert_eq!(paid(&played, &bob), U256::ZERO, "the cosigner pays nothing");
    let settled = &played.settled_root;
    assert_eq!(
        balance(&rm, settled, &alice).await,
        minus(rev(100_000), paid(&played, &alice))
    );
    assert_eq!(balance(&rm, settled, &bob).await, rev(100_000));
    let again = executor
        .replay(
            &pre,
            played.processed.clone(),
            &played.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the block replays");
    assert_eq!(again.settled_root, played.settled_root);
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 12; step 7): the test above under rule
// Q12. A term that fails to normalize is refused at the gate with zero charge, so neither member
// pays and the replay recomputes the refusal. The seal names Bob by index (C-2).
#[tokio::test]
async fn a_term_that_fails_to_normalize_is_refused_with_zero_charge() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let broken = format!(
        r#"new c(`rho:system:cosignerId:{}`), slot in {{ {{% slot :: () %}}[c] | nope }}"#,
        index(&alice, &bob, &bob)
    );
    let played = executor
        .execute(
            &pre,
            vec![cosigned(
                &broken,
                1,
                &alice,
                &bob,
                // Changed by the ca-canary merge of 2026-11-30 (decision O-3; R-17, DR-141):
                // `cosigned` takes the limit, and this test keeps the limit 1,000 that `cosigned`
                // had.
                1_000,
                1,
                &owners(&[&alice, &bob]),
            )],
            block_data(&proposer),
        )
        .await
        .expect("the block executes");
    let entry = &played.gate.entries[0];
    assert_eq!(entry.verdict, Verdict::Refused(Refusal::InvalidTerms));
    assert_eq!(entry.delta, 0);
    assert!(entry.commitments.is_empty());
    assert!(played.settlement.charges.is_empty());
    assert!(played.settlement.debits.is_empty());
    assert!(played.settlement.transfers.is_empty());
    let settled = &played.settled_root;
    assert_eq!(balance(&rm, settled, &alice).await, rev(100_000));
    assert_eq!(balance(&rm, settled, &bob).await, rev(100_000));
    let again = executor
        .replay(
            &pre,
            played.processed.clone(),
            &played.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the block replays");
    assert_eq!(again.gate.entries, played.gate.entries);
    assert_eq!(again.settled_root, played.settled_root);
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): amounts are U256. The replaced
// lines were
// `fn paid(played: &casper::rust::v6::executor::ExecutedBlock, who: &Party) -> u64 {` and
// `.unwrap_or(0)`.
fn paid(played: &casper::rust::v6::executor::ExecutedBlock, who: &Party) -> U256 {
    played
        .settlement
        .debits
        .get(&wallet(who))
        .copied()
        .unwrap_or(U256::ZERO)
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced line was
// `async fn rev_at(rm: &RuntimeManager, root: &StateHash, channel: &str) -> u64 {`.
async fn rev_at(rm: &RuntimeManager, root: &StateHash, channel: &str) -> U256 {
    let slot = WalletOwner::Unforgeable(published(rm, root, channel).await);
    read_wallet_balance(rm, root, &slot).await.unwrap()
}

#[tokio::test]
async fn the_nested_kind_form_passes_the_gate_and_draws_only_on_its_sealer() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let mint = r#"new k, d(`rho:system:deployerId`) in {
        {% d :: d :: d :: () %}[k] | @"pub"!(bundle0{*k}) | @"aid"!(*d)
    }"#;
    let give = r#"new d(`rho:system:deployerId`), s in {
        for (kind <<- @"pub") { {% {% s :: () %}[kind] %}[d] } | @"s"!(*s)
    }"#;
    let steal = r#"new s in {
        for (a <<- @"aid") { for (kind <<- @"pub") { {% {% s :: () %}[kind] %}[a] } }
    }"#;
    let mut root = pre.clone();
    let mut kind = None;
    for (ts, who, term, fails) in [
        (1, &alice, mint, false),
        (2, &alice, give, false),
        (3, &bob, steal, true),
    ] {
        let played = executor
            .execute(
                &root,
                // Changed by the ca-canary merge of 2026-12-01 (decision O-3, calibration; R-18,
                // DR-143): the limit is the largest measured cost of the three runs, 3,649 phlo
                // for the transfer, in each of three runs (1,769 for the mint; the steal fails as
                // a user failure at 3,578). It was:
                // vec![envelope(term, ts, who, 1_000, 1)],
                vec![envelope(term, ts, who, 3_649, 1)],
                block_data(&proposer),
            )
            .await
            .expect("the block executes");
        assert_eq!(played.gate.admitted(), vec![true], "{term}");
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 7): the message also
        // names the outcome and the phlo of the run. It was:
        // assert_eq!(played.processed[0].is_failed, fails, "{term}");
        assert_eq!(
            played.processed[0].is_failed,
            fails,
            "{term}: {}",
            runs(&played)
        );
        let again = executor
            .replay(
                &root,
                played.processed.clone(),
                &played.gate.entries,
                block_data(&proposer),
            )
            .await
            .expect("the block replays");
        assert_eq!(again.settled_root, played.settled_root);
        root = played.settled_root.clone();
        if kind.is_none() {
            kind = TokenKind::from_name(published(&rm, &root, "pub").await);
        }
    }
    let kind = kind.unwrap();
    let s = WalletOwner::Unforgeable(published(&rm, &root, "s").await);
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced lines were:
    // assert_eq!(kind_balance(&rm, &root, &kind, &alice.owner).await, 2);
    // assert_eq!(kind_balance(&rm, &root, &kind, &s).await, 1);
    // assert_eq!(kind_balance(&rm, &root, &kind, &bob.owner).await, 0);
    assert_eq!(kind_balance(&rm, &root, &kind, &alice.owner).await, rev(2));
    assert_eq!(kind_balance(&rm, &root, &kind, &s).await, rev(1));
    assert_eq!(
        kind_balance(&rm, &root, &kind, &bob.owner).await,
        U256::ZERO
    );
}

#[tokio::test]
async fn a_sealed_stored_receive_that_sends_the_same_datum_on_each_firing_keeps_merging() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let store = r#"new d(`rho:system:deployerId`) in {
        for (_ <= @"pub") { {% @"ran"!(1) %}[d] }
    }"#;
    let mut root = pre.clone();
    for (ts, who, term) in [
        (1, &alice, store),
        (2, &bob, r#"@"pub"!(0)"#),
        (3, &alice, r#"@"pub"!(0)"#),
        (4, &bob, r#"@"pub"!(0)"#),
    ] {
        let played = executor
            .execute(
                &root,
                // Changed by the ca-canary merge of 2026-11-25 (decision O-3, calibration): the
                // limit is the largest measured cost of the four runs, 1,589 phlo for block 3,
                // where Alice pays both measures of the COMM with her own stored receive. It was:
                // vec![envelope(term, ts, who, 1_000, 1)],
                vec![envelope(term, ts, who, 1_589, 1)],
                block_data(&proposer),
            )
            .await
            .expect("the block executes");
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 7): the message also
        // names the outcome and the phlo of the run. It was:
        // assert!(!played.processed[0].is_failed, "{term}");
        // Changed by the ca-canary merge of 2026-11-25 (decision O-3, calibration): the message
        // also names the block. It was:
        // assert!(!played.processed[0].is_failed, "{term}: {}", runs(&played));
        assert!(
            !played.processed[0].is_failed,
            "block {ts}, {term}: {}",
            runs(&played)
        );
        assert_eq!(played.merged, vec![true], "block {ts}");
        let again = executor
            .replay(
                &root,
                played.processed.clone(),
                &played.gate.entries,
                block_data(&proposer),
            )
            .await
            .expect("the block replays");
        assert_eq!(again.settled_root, played.settled_root);
        root = played.settled_root.clone();
    }
}

// Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G5): the commented helper
// `surface_of`, which built Greg's surface, which is not adopted; `owner_drawn` takes its place.
// Restore:
// sed -n '2007,2020p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__tests__v6__region_spec.rs
fn owner_drawn(played: &casper::rust::v6::executor::ExecutedBlock, owner: &WalletOwner) -> U256 {
    let owner = wallet_channel_id(owner);
    total(
        played
            .settlement
            .owner_draws
            .iter()
            .filter(|row| row.wallet == owner)
            .map(|row| plus(row.comm_rev, row.byte_rev)),
    )
}

// Added by the ca-canary merge of 2026-11-28 (DR-139 item 14; step 7): the budget recording of a
// run, with its rows, their byte measures and their data-only masks.
fn recording(
    run: &casper::rust::v6::run::EnvelopeRun,
) -> rholang::rust::interpreter::accounting::NativeBudgetRecording {
    use casper::rust::util::rholang::costacc::production_limits;

    rholang::rust::interpreter::accounting::decode_native_budget_recording(
        &run.metered.evidence.recording,
        production_limits::offered_funded_v6_recording_limits(),
    )
    .expect("the budget recording of play decodes")
}

// Added by the ca-canary merge of 2026-11-28 (DR-139 item 14; step 7): the byte phlo of the
// granted rows of a run, as its recording holds them: its introductions, and the transfer and
// trace of its COMMs.
fn recorded_bytes(run: &casper::rust::v6::run::EnvelopeRun) -> (u64, u64) {
    use rholang::rust::interpreter::accounting::byte_accounting::BYTE_COST_SCHEDULE_V1;
    use rholang::rust::interpreter::accounting::native_phlo_rules::NativeAttemptStage;

    let (mut introduced, mut moved) = (0_u64, 0_u64);
    for attempt in recording(run).attempts.iter() {
        let phlo = attempt.observation.measurement.map(|charge| {
            charge
                .cost(BYTE_COST_SCHEDULE_V1)
                .expect("the byte phlo of a row is within range")
        });
        match (attempt.granted, attempt.occurrence.stage, phlo) {
            (true, NativeAttemptStage::Comm, Some(phlo)) => moved += phlo,
            (true, _, Some(phlo)) => introduced += phlo,
            _ => {}
        }
    }
    (introduced, moved)
}

// Added by the ca-canary merge of 2026-11-28 (DR-139 item 14; step 7): the number of granted COMM
// rows of a run whose data-only mask sets a bit.
fn masked_comms(run: &casper::rust::v6::run::EnvelopeRun) -> usize {
    use rholang::rust::interpreter::accounting::native_phlo_rules::NativeAttemptStage;

    recording(run)
        .attempts
        .iter()
        .filter(|attempt| {
            matches!(
                (attempt.granted, attempt.occurrence.stage),
                (true, NativeAttemptStage::Comm)
            ) && attempt.observation.data_only.iter().any(|byte| *byte != 0)
        })
        .count()
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5, ruling O4): the
// surfaces of G5 leave with step 5 (S4), so the test asserts the rows of the settlement.
// Changed by the ca-canary merge of 2026-11-28 (DR-139 item 14; step 7): a receive stored by a
// deployment keeps that deployment's seal, and its continuation is charged there, not to the
// deployment whose send fired it (F:264). Decision 59's caller metering is withdrawn (F:595,
// r28:646). So the installer pays its cell at its origin price and the transfer and trace bytes of
// the row as the run recorded them, and the caller pays its cell and its own introduction. It was:
// #[tokio::test]
// async fn each_surface_of_a_comm_pays_one_cell_at_its_origin_price() {
//     let (alice, bob, proposer) = (party(), party(), party());
//     let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 100_000)]).await;
//     let executor = EnvelopeExecutor::new(rm.clone(), 2);
//     let store = envelope(r#"contract @"svc"(_) = { Nil }"#, 1, &alice, 1_000, 1);
//     let first = executor
//         .execute(&pre, vec![store.clone()], block_data(&proposer))
//         .await
//         .unwrap();
//     let call = envelope(r#"@"svc"!(0)"#, 2, &bob, 1_000, 2);
//     let second = executor
//         .execute(
//             &first.settled_root,
//             vec![call.clone()],
//             block_data(&proposer),
//         )
//         .await
//         .unwrap();
//     let mut expected = vec![
//         (Some(surface_of(&alice, &store, 1)), 1),
//         (Some(surface_of(&bob, &call, 2)), 1),
//     ];
//     expected.sort();
//     assert_eq!(second.surfaces[0], expected);
//     assert_eq!(second.settlement.charges[0].comm_phlo, 1);
//     let alice_cell = &second.settlement.surface_charges;
//     assert_eq!(alice_cell.len(), 1);
//     assert_eq!(alice_cell[0].purse, alice.owner);
//     assert_eq!(
//         (alice_cell[0].cells, alice_cell[0].owed, alice_cell[0].drawn),
//         (1, 1, 1)
//     );
//     assert!(second.settlement.is_balanced());
//     assert_eq!(paid(&second, &alice), 1);
//     assert_eq!(
//         balance(&rm, &second.settled_root, &alice).await,
//         balance(&rm, &first.settled_root, &alice).await - 1
//     );
//     let again = executor
//         .replay(
//             &first.settled_root,
//             second.processed.clone(),
//             &second.gate.entries,
//             block_data(&proposer),
//         )
//         .await
//         .unwrap();
//     assert_eq!(again.surfaces, second.surfaces);
//     assert_eq!(again.settlement, second.settlement);
//     assert_eq!(again.settled_root, second.settled_root);
// }
#[tokio::test]
async fn each_surface_of_a_comm_pays_one_cell_at_its_origin_price() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let store = envelope(r#"contract @"svc"(_) = { Nil }"#, 1, &alice, 1_000, 1);
    let first = executor
        .execute(&pre, vec![store], block_data(&proposer))
        .await
        .expect("the contract installs");
    let call = envelope(r#"@"svc"!(0)"#, 2, &bob, 1_000, 2);
    let second = executor
        .execute(&first.settled_root, vec![call], block_data(&proposer))
        .await
        .expect("the call executes");
    let (introduced, moved) = recorded_bytes(&second.runs[0]);
    assert_eq!(second.settlement.charges[0].wallet, wallet(&bob));
    assert_eq!(
        second.settlement.charges[0].comm_phlo,
        1,
        "install: {}; call: {}",
        runs(&first),
        runs(&second)
    );
    assert_eq!(second.settlement.charges[0].byte_phlo, introduced);
    let alice_cell = &second.settlement.owner_draws;
    assert_eq!(alice_cell.len(), 1);
    assert_eq!(alice_cell[0].wallet, wallet(&alice));
    assert_eq!(
        (
            alice_cell[0].comm_phlo,
            alice_cell[0].comm_rev,
            alice_cell[0].byte_phlo
        ),
        (1, U256::ONE, moved)
    );
    assert!(second.settlement.is_balanced());
    assert_eq!(paid(&second, &alice), plus(U256::ONE, rev(moved)));
    assert_eq!(
        balance(&rm, &second.settled_root, &alice).await,
        minus(
            balance(&rm, &first.settled_root, &alice).await,
            paid(&second, &alice)
        )
    );
    let again = executor
        .replay(
            &first.settled_root,
            second.processed.clone(),
            &second.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the call replays");
    assert_eq!(again.settlement, second.settlement);
    assert_eq!(again.settled_root, second.settled_root);
}

// Retired by the ca-canary merge of 2026-11-28 (DR-139 item 14): Greg's test is restored above
// (`each_surface_of_a_comm_pays_one_cell_at_its_origin_price`). This replacement rested on
// Decision 59's caller metering, which is withdrawn (F:595, r28:646). It was:
// #[tokio::test]
// async fn an_unsealed_stored_contract_is_paid_by_the_deployment_that_fires_it() {
//     let (alice, bob, proposer) = (party(), party(), party());
//     let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 100_000)]).await;
//     let executor = EnvelopeExecutor::new(rm.clone(), 2);
//     let store = envelope(r#"contract @"svc"(_) = { Nil }"#, 1, &alice, 1_000, 1);
//     let first = executor
//         .execute(&pre, vec![store], block_data(&proposer))
//         .await
//         .expect("the contract installs");
//     let call = envelope(r#"@"svc"!(0)"#, 2, &bob, 1_000, 2);
//     let second = executor
//         .execute(&first.settled_root, vec![call], block_data(&proposer))
//         .await
//         .expect("the call executes");
//     assert!(second.settlement.owner_draws.is_empty());
//     assert_eq!(second.settlement.charges[0].wallet, wallet(&bob));
//     // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 7): the message names the
//     // outcome and the phlo of the install and of the call. It was:
//     // assert_eq!(second.settlement.charges[0].comm_phlo, 1);
//     assert_eq!(
//         second.settlement.charges[0].comm_phlo,
//         1,
//         "install: {}; call: {}",
//         runs(&first),
//         runs(&second)
//     );
//     assert!(second.settlement.is_balanced());
//     assert_eq!(paid(&second, &alice), U256::ZERO);
//     assert_eq!(
//         balance(&rm, &second.settled_root, &alice).await,
//         balance(&rm, &first.settled_root, &alice).await
//     );
//     let again = executor
//         .replay(
//             &first.settled_root,
//             second.processed.clone(),
//             &second.gate.entries,
//             block_data(&proposer),
//         )
//         .await
//         .expect("the call replays");
//     assert_eq!(again.settlement, second.settlement);
//     assert_eq!(again.settled_root, second.settled_root);
// }

#[tokio::test]
async fn surfaces_under_one_seal_pay_once() {
    let (alice, proposer) = (party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    for (ts, term) in [
        (1, r#"new x in { x!(1) | for (_ <- x) { Nil } }"#),
        (
            2,
            r#"new d(`rho:system:deployerId`) in { {% for (_ <- @"q") { Nil } %}[d] | @"q"!(1) }"#,
        ),
    ] {
        // Changed by the ca-canary merge of 2026-11-25 (decision O-3, calibration): the limit is
        // the larger measured cost of the two runs, 2,450 phlo (2,430 phlo for the first). It
        // was:
        // let one = envelope(term, ts, &alice, 1_000, 1);
        let one = envelope(term, ts, &alice, 2_450, 1);
        let played = executor
            .execute(&pre, vec![one.clone()], block_data(&proposer))
            .await
            .unwrap();
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 7): the message also
        // names the outcome and the phlo of the run. It was:
        // assert!(!played.processed[0].is_failed, "{term}");
        assert!(!played.processed[0].is_failed, "{term}: {}", runs(&played));
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5, ruling O4):
        // the deployer's own seal is a client lane of its envelope, so its work is the client's
        // charge and no owner draws (S2, S4). The lines were:
        // assert_eq!(
        //     played.surfaces[0],
        //     vec![(Some(surface_of(&alice, &one, 1)), 1)],
        //     "{term}"
        // );
        // assert!(played.settlement.surface_charges.is_empty());
        assert!(played.settlement.owner_draws.is_empty(), "{term}");
        assert_eq!(played.settlement.charges[0].comm_phlo, 1);
    }
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5, ruling O4): the
// purses that a run draws on, other than its clients', are the wallets of its owner-draw rows
// (S4). It was:
// fn foreign_purses(played: &casper::rust::v6::executor::ExecutedBlock, run: usize) -> Vec<Vec<u8>> {
//     let envelope = &played.gate.entries[run].envelope_sig;
//     played.surfaces[run]
//         .iter()
//         .filter_map(|(s, _)| s.as_ref())
//         .filter(|s| s.envelope.as_slice() != envelope.as_ref())
//         .map(|s| s.owner.clone())
//         .collect()
// }
fn foreign_purses(played: &casper::rust::v6::executor::ExecutedBlock, run: usize) -> Vec<Vec<u8>> {
    let deploy_id = played.gate.entries[run].deploy_id;
    played
        .settlement
        .owner_draws
        .iter()
        .filter(|row| row.deploy_id == deploy_id)
        .map(|row| row.wallet.clone())
        .collect()
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5, ruling O4): the
// surfaces of G5 leave with step 5 (S4), so the test asserts the sender's owner-draw row: its
// comm_rev / comm_phlo, comm_phlo and comm_rev + byte_rev are Greg's price, cells and draw.
// Changed by the ca-canary merge of 2026-11-28 (DR-139 item 14; step 7): stored data keeps its
// author's seal, which governs payment (r28:646), and Decision 59's caller metering is withdrawn
// (F:595). The datum's seal is a data seal outside the receive's seal, so the sender pays its cell
// at its origin price (F:265), and the receive, whose continuation is charged under its own seal
// (F:264), pays the transfer and trace bytes of the row. The message of the receive's check names
// the outcome and the phlo of the run. It was:
// #[tokio::test]
// async fn a_datum_stored_in_an_earlier_block_is_charged_to_its_sender() {
//     let (alice, bob, proposer) = (party(), party(), party());
//     let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 100_000)]).await;
//     let executor = EnvelopeExecutor::new(rm.clone(), 2);
//     let first = executor
//         .execute(
//             &pre,
//             vec![envelope(r#"@"in"!(5)"#, 1, &alice, 1_000, 2)],
//             block_data(&proposer),
//         )
//         .await
//         .expect("the send executes");
//     assert!(!first.processed[0].is_failed);
//     let second = executor
//         .execute(
//             &first.settled_root,
//             vec![envelope(r#"for (_ <- @"in") { Nil }"#, 2, &bob, 1_000, 1)],
//             block_data(&proposer),
//         )
//         .await
//         .expect("the receive executes");
//     assert!(!second.processed[0].is_failed);
//     assert_eq!(foreign_purses(&second, 0), vec![alice
//         .owner
//         .canonical_bytes()]);
//     let charges = &second.settlement.surface_charges;
//     assert_eq!(charges.len(), 1);
//     assert_eq!(charges[0].purse, alice.owner);
//     assert_eq!(
//         (charges[0].phlo_price, charges[0].cells, charges[0].drawn),
//         (2, 1, 2)
//     );
//     let root = &second.settled_root;
//     assert_eq!(paid(&second, &alice), 2);
//     assert_eq!(
//         balance(&rm, root, &alice).await,
//         100_000 - paid(&first, &alice) - 2
//     );
//     assert_eq!(
//         balance(&rm, root, &bob).await,
//         100_000 - paid(&second, &bob)
//     );
//     let again = executor
//         .replay(
//             &first.settled_root,
//             second.processed.clone(),
//             &second.gate.entries,
//             block_data(&proposer),
//         )
//         .await
//         .expect("the receive replays");
//     assert_eq!(again.settled_root, second.settled_root);
//     assert_eq!(again.surfaces, second.surfaces);
// }
#[tokio::test]
async fn a_datum_stored_in_an_earlier_block_is_charged_to_its_sender() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let first = executor
        .execute(
            &pre,
            vec![envelope(r#"@"in"!(5)"#, 1, &alice, 1_000, 2)],
            block_data(&proposer),
        )
        .await
        .expect("the send executes");
    assert!(!first.processed[0].is_failed);
    let second = executor
        .execute(
            &first.settled_root,
            // Changed by the ca-canary merge of 2026-11-25 (decision O-3, calibration): the limit
            // is the measured cost of Bob's receive, 1,599 phlo. It was:
            // vec![envelope(r#"for (_ <- @"in") { Nil }"#, 2, &bob, 1_000, 1)],
            vec![envelope(r#"for (_ <- @"in") { Nil }"#, 2, &bob, 1_599, 1)],
            block_data(&proposer),
        )
        .await
        .expect("the receive executes");
    assert!(!second.processed[0].is_failed, "{}", runs(&second));
    assert_eq!(foreign_purses(&second, 0), vec![wallet(&alice)]);
    let charges = &second.settlement.owner_draws;
    assert_eq!(charges.len(), 1);
    assert_eq!(charges[0].wallet, wallet(&alice));
    let cells = std::num::NonZeroU64::new(charges[0].comm_phlo).expect("the sender pays a cell");
    assert_eq!(
        (
            charges[0].comm_rev.div_rem_u64(cells),
            charges[0].comm_phlo,
            plus(charges[0].comm_rev, charges[0].byte_rev)
        ),
        ((rev(2), 0), 1, rev(2))
    );
    let root = &second.settled_root;
    assert_eq!(paid(&second, &alice), rev(2));
    assert_eq!(
        balance(&rm, root, &alice).await,
        minus(minus(rev(100_000), paid(&first, &alice)), rev(2))
    );
    assert_eq!(
        balance(&rm, root, &bob).await,
        minus(rev(100_000), paid(&second, &bob))
    );
    let again = executor
        .replay(
            &first.settled_root,
            second.processed.clone(),
            &second.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the receive replays");
    assert_eq!(again.settled_root, second.settled_root);
    assert_eq!(again.settlement, second.settlement);
}

// Retired by the ca-canary merge of 2026-11-28 (DR-139 item 14): Greg's test is restored above
// (`a_datum_stored_in_an_earlier_block_is_charged_to_its_sender`). This replacement rested on
// Decision 59's caller metering, which is withdrawn (F:595, r28:646). It was:
// #[tokio::test]
// async fn a_datum_stored_in_an_earlier_block_is_paid_for_by_the_deployment_that_takes_it() {
//     let (alice, bob, proposer) = (party(), party(), party());
//     let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 100_000)]).await;
//     let executor = EnvelopeExecutor::new(rm.clone(), 2);
//     let first = executor
//         .execute(
//             &pre,
//             vec![envelope(r#"@"in"!(5)"#, 1, &alice, 1_000, 2)],
//             block_data(&proposer),
//         )
//         .await
//         .expect("the send executes");
//     assert!(!first.processed[0].is_failed);
//     let second = executor
//         .execute(
//             &first.settled_root,
//             vec![envelope(r#"for (_ <- @"in") { Nil }"#, 2, &bob, 1_000, 1)],
//             block_data(&proposer),
//         )
//         .await
//         .expect("the receive executes");
//     // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 7): the message names the
//     // outcome and the phlo of the run. It was:
//     // assert!(!second.processed[0].is_failed);
//     assert!(!second.processed[0].is_failed, "{}", runs(&second));
//     assert!(foreign_purses(&second, 0).is_empty());
//     let root = &second.settled_root;
//     assert_eq!(paid(&second, &alice), U256::ZERO);
//     assert_eq!(
//         balance(&rm, root, &alice).await,
//         minus(rev(100_000), paid(&first, &alice))
//     );
//     assert_eq!(
//         balance(&rm, root, &bob).await,
//         minus(rev(100_000), paid(&second, &bob))
//     );
//     let again = executor
//         .replay(
//             &first.settled_root,
//             second.processed.clone(),
//             &second.gate.entries,
//             block_data(&proposer),
//         )
//         .await
//         .expect("the receive replays");
//     assert_eq!(again.settled_root, second.settled_root);
//     assert_eq!(again.settlement, second.settlement);
// }

#[tokio::test]
async fn an_unfunded_stored_receive_is_not_a_match_candidate_in_play_or_replay() {
    use rholang::rust::interpreter::accounting::rev_stack::process::process_owner;
    use rholang::rust::interpreter::compiler::compiler::Compiler;
    use rholang::rust::interpreter::rho_runtime::RhoRuntime;
    use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;

    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, genesis_root) = shard(&[(&bob, 100_000)]).await;
    let service = r#"contract @"svc"(_) = { Nil }"#;
    let process = process_owner(&Compiler::source_to_adt(service).unwrap());
    let mut runtime = rm.spawn_runtime().await.unwrap();
    runtime
        .reset(&Blake2b256Hash::from_bytes_prost(&genesis_root))
        .await
        .unwrap();
    RevStacks::over_hot_store(runtime.reducer.space.hot_store().unwrap())
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced line was
        // `.deposit(&process, 10_000)`.
        .deposit(&process, rev(10_000))
        .unwrap();
    let pre = runtime.create_checkpoint().await.root.to_bytes_prost();
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let sealed = format!("{{% {service} %}}[# {{ {service} }}]");
    let first = executor
        .execute(
            &pre,
            vec![envelope(&sealed, 1, &alice, 1_000, 1)],
            block_data(&proposer),
        )
        .await
        .expect("the service installs");
    assert_eq!(
        first.gate.admitted(),
        vec![true],
        "{:?}",
        first.gate.entries[0].verdict
    );
    assert!(!first.processed[0].is_failed);
    let root = first.settled_root.clone();
    let left = read_wallet_balance(&rm, &root, &process).await.unwrap();
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced line was
    // `assert!(left > 1 && left < 10_000);`.
    assert!(left > rev(1) && left < rev(10_000));

    let call = || envelope(r#"@"svc"!(0)"#, 2, &bob, 1_000, 1);
    let funded = executor
        .execute(&root, vec![call()], block_data(&proposer))
        .await
        .expect("the funded call executes");
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5, ruling O4): a
    // foreign purse is the wallet of an owner-draw row (S4). The line was
    // `assert_eq!(foreign_purses(&funded, 0), vec![process.canonical_bytes()]);`.
    assert_eq!(foreign_purses(&funded, 0), vec![wallet_channel_id(
        &process
    )]);
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 4): the surface draws are
    // beside the settlement, amounts are U256, and the envelope limit is a u64. The replaced lines
    // were `assert_eq!(funded.settlement.surface_charges.len(), 1);`,
    // `assert_eq!(funded.settlement.surface_charges[0].drawn, 1);`, `left - 1` and
    // `let holding = envelope(&sealed, 3, &alice, left as i64, 1);`.
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5, ruling O4): the
    // process pays the work of its region as an owner-draw row at the price that the region
    // recorded (S4, DR-135), and the test does not pin a literal amount. The lines were
    // `assert_eq!(funded.surface_charges.len(), 1);`,
    // `assert_eq!(funded.surface_charges[0].drawn, rev(1));` and `minus(left, rev(1))`.
    assert_eq!(funded.settlement.owner_draws.len(), 1);
    let drawn = owner_drawn(&funded, &process);
    assert!(drawn > U256::ZERO);
    assert_eq!(
        read_wallet_balance(&rm, &funded.settled_root, &process)
            .await
            .unwrap(),
        minus(left, drawn)
    );

    let holding = envelope(
        &sealed,
        3,
        &alice,
        u64::try_from(&num_bigint::BigInt::from(left)).expect("the balance fits in a phlo limit"),
        1,
    );
    let held = executor
        .execute(&root, vec![call(), holding], block_data(&proposer))
        .await
        .expect("the held call executes");
    assert_eq!(
        held.gate.admitted(),
        vec![true, true],
        "{:?}",
        held.gate.entries[1].verdict
    );
    assert!(foreign_purses(&held, 0).is_empty());
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 4): the surface draws are
    // beside the settlement, and a draw and a gate entry are keyed by DeployIdV6. The replaced
    // lines were `assert!(held`, `.settlement`, `.surface_charges` and
    // `.all(|c| c.envelope_sig != held.gate.entries[0].envelope_sig));`.
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5, ruling O4): the
    // draws are owner-draw rows of the settlement (S4). The line was `.surface_charges`.
    assert!(held
        .settlement
        .owner_draws
        .iter()
        .all(|c| c.deploy_id != held.gate.entries[0].deploy_id));

    for played in [&funded, &held] {
        let again = executor
            .replay_recorded(
                &root,
                played.processed.clone(),
                &played.gate.entries,
                block_data(&proposer),
            )
            .await
            .expect("the call replays");
        assert_eq!(again.settled_root, played.settled_root);
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5, ruling O4):
        // replay recomputes the owner-draw rows (S4, S6). The line was
        // `assert_eq!(again.surfaces, played.surfaces);`.
        assert_eq!(again.settlement.owner_draws, played.settlement.owner_draws);
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4). The replaced line was
    // `assert_eq!(funded.processed[0].deploy, held.processed[0].deploy);`.
    assert_eq!(funded.processed[0].envelope, held.processed[0].envelope);
    assert_ne!(funded.processed[0].deploy_log, held.processed[0].deploy_log);
    let stale = vec![funded.processed[0].clone(), held.processed[1].clone()];
    assert!(executor
        .replay(&root, stale, &held.gate.entries, block_data(&proposer))
        .await
        .is_err());
}

// Changed by the ca-canary merge of 2026-12-01 (ruling of 2026-11-29, point 5; DR-140): step 6 has
// landed, so the item returns for the firing tests below. The read of the cells expects its
// result. It was:
// git show 3c5d4fe4c:casper/tests/v6/region_spec.rs | sed -n '1327,1333p'
async fn data_on(rm: &RuntimeManager, root: &StateHash, channel: &str) -> usize {
    cells_at(rm, root)
        .await
        .expect("the cells of the root read")
        .get_data(&RhoString::create_par(channel.to_string()))
        .len()
}

// Removed by the ca-canary merge of 2026-12-01 (ruling of 2026-11-29, point 5): Greg's work of a
// seal (`played.work`) is not adopted (D.4), and no live test uses it. It was:
// git show 3c5d4fe4c:casper/tests/v6/region_spec.rs | sed -n '1335,1344p'

// Changed by the ca-canary merge of 2026-12-01 (ruling of 2026-11-29, point 5; DR-140): step 6 has
// landed, so the item returns for the firing tests below. It was:
// git show 3c5d4fe4c:casper/tests/v6/region_spec.rs | sed -n '1346p'
fn payload(bytes: usize) -> String { format!("{:?}", vec![7u8; bytes]).replace(' ', "") }

// Changed by the ca-canary merge of 2026-12-01 (ruling of 2026-11-29, point 5; DR-140 item 7;
// DR-141 item 4): the hold of a firing is its bound at the price of the holder, held against each
// purse of the holder (F:368). The COMM that starts the firing takes its own row beside the hold
// (DR-139 item 14), so the hold has no cell and no COMM event storage, and it is a U256 amount
// (DR-139 item 3). It was:
// git show 3c5d4fe4c:casper/tests/v6/region_spec.rs | sed -n '1348,1351p'
fn firing_hold(bound: u64, price: u64) -> U256 {
    rev(bound).mul_u64(price).expect("the hold is within range")
}

// Changed by the ca-canary merge of 2026-12-01 (ruling of 2026-11-29, point 5; DR-140): step 6 has
// landed, so the item returns for the firing tests below. It was:
// git show 3c5d4fe4c:casper/tests/v6/region_spec.rs | sed -n '1353p'
const ECHO: &str = r#"contract @"svc"(@x) = { @"out"!(x) }"#;

// Changed by the ca-canary merge of 2026-12-01 (ruling of 2026-11-29, point 5; DR-140): step 6 has
// landed, so the item returns for the firing tests below. It was:
// git show 3c5d4fe4c:casper/tests/v6/region_spec.rs | sed -n '1355,1371p'
async fn replays_to(
    executor: &EnvelopeExecutor,
    root: &StateHash,
    played: &casper::rust::v6::executor::ExecutedBlock,
    proposer: &Party,
) -> StateHash {
    executor
        .replay_recorded(
            root,
            played.processed.clone(),
            &played.gate.entries,
            block_data(proposer),
        )
        .await
        .expect("the block replays")
        .settled_root
}

// Added by the ca-canary merge of 2026-12-01 (ruling of 2026-11-29, point 5; DR-139 item 3): an
// amount of REV as the phlo limit of an envelope at price 1.
fn phlo_limit(amount: U256) -> u64 {
    u64::try_from(&num_bigint::BigInt::from(amount)).expect("the amount fits in a phlo limit")
}

// Added by the ca-canary merge of 2026-12-01 (ruling of 2026-11-29, point 5; DR-140 items 6 and 7;
// DR-141 item 4): the holds of the firings of a run, from the plans that its recording holds. For
// each holder of each granted COMM attempt that starts a firing, it gives the bound, the wallet of
// the holder, and its hold, which is the bound at the price of the holder.
fn firing_holds(run: &casper::rust::v6::run::EnvelopeRun) -> Vec<(u64, Vec<u8>, U256)> {
    let recorded = recording(run);
    let firings = recorded.attempts.iter().filter_map(|attempt| {
        match (attempt.granted, attempt.firing.as_ref()) {
            (true, Some(firing)) => Some(firing),
            _ => None,
        }
    });
    let mut holds = Vec::with_capacity(firings.clone().map(|firing| firing.holders.len()).sum());
    for firing in firings {
        for (signature, price) in firing.holders.iter() {
            let owner = casper::rust::v6::meter::lane_owner(signature)
                .expect("a holder of a firing has a wallet");
            let hold = price
                .mul_u64(firing.bound)
                .expect("the hold is within range");
            holds.push((firing.bound, wallet_channel_id(&owner), hold));
        }
    }
    holds
}

// Changed by the ca-canary merge of 2026-12-01 (ruling of 2026-11-29, point 5; DR-140 items 7 and
// 8; DR-139 item 14): Greg's work of a seal is not adopted (D.4), so the usage of the run's firing
// (`metered.firings`) takes its place. The installer pays that usage and the row of the COMM that
// fires the service, as side C of that row, and the rest of the bound is released (F:369). The
// firing holds its bound at the installer's price (F:368). The run checks name the runs, and the
// install is checked. It was:
// git show 3c5d4fe4c:casper/tests/v6/region_spec.rs | sed -n '1373,1405p'
#[tokio::test]
async fn a_firing_within_its_bound_keeps_its_effects_and_its_installer_pays_its_work() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let first = executor
        .execute(
            &pre,
            vec![envelope(ECHO, 1, &alice, 1_500, 1)],
            block_data(&proposer),
        )
        .await
        .expect("the service installs");
    assert!(!first.processed[0].is_failed, "{}", runs(&first));
    let root = first.settled_root.clone();
    let call = envelope(&format!(r#"@"svc"!({})"#, payload(8)), 2, &bob, 50_000, 1);
    let played = executor
        .execute(&root, vec![call], block_data(&proposer))
        .await
        .expect("the call executes");
    assert!(!played.processed[0].is_failed, "{}", runs(&played));
    assert_eq!(data_on(&rm, &played.settled_root, "out").await, 1);
    let [firing] = played.runs[0].metered.firings.as_slice() else {
        panic!("the call starts one firing: {}", runs(&played));
    };
    let worked = firing.charged;
    assert!(worked > 0 && worked < 1_500, "{worked}");
    assert_eq!(
        owner_drawn(&played, &alice.owner),
        rev(1 + recorded_bytes(&played.runs[0]).1 + worked),
        "the installer pays the firing's usage and the COMM's row"
    );
    let held = vec![(1_500, wallet(&alice), firing_hold(1_500, 1))];
    assert_eq!(firing_holds(&played.runs[0]), held);
    assert_eq!(
        replays_to(&executor, &root, &played, &proposer).await,
        played.settled_root
    );
}

// Changed by the ca-canary merge of 2026-12-01 (ruling of 2026-11-29, point 5; DR-140 item 8;
// DR-139 item 14): the usage of each run's firing (`metered.firings`) takes the place of Greg's
// work of a seal, which is not adopted (D.4). An exhausted firing uses its whole bound, and the run
// fails (F:375, F:383). The installer pays the bound and the row of the COMM that fires the
// service, as side C of that row. The run checks name the runs, and the install is checked. It
// was:
// git show 3c5d4fe4c:casper/tests/v6/region_spec.rs | sed -n '1407,1457p'
#[tokio::test]
async fn a_firing_that_passes_its_bound_fails_the_run_and_its_installer_pays_the_bound() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let first = executor
        .execute(
            &pre,
            vec![envelope(ECHO, 1, &alice, 1_500, 1)],
            block_data(&proposer),
        )
        .await
        .expect("the service installs");
    assert!(!first.processed[0].is_failed, "{}", runs(&first));
    let root = first.settled_root.clone();
    let call = |bytes: usize| {
        envelope(
            &format!(r#"@"svc"!({})"#, payload(bytes)),
            2,
            &bob,
            50_000,
            1,
        )
    };
    let firing_usage = |played: &casper::rust::v6::executor::ExecutedBlock| -> u64 {
        match played.runs[0].metered.firings.as_slice() {
            [firing] => firing.charged,
            _ => panic!("the call starts one firing: {}", runs(played)),
        }
    };
    let within = executor
        .execute(&root, vec![call(8)], block_data(&proposer))
        .await
        .expect("the small call executes");
    let passed = executor
        .execute(&root, vec![call(2_000)], block_data(&proposer))
        .await
        .expect("the large call executes");
    assert!(
        passed.processed[0].is_failed,
        "the firing's failure fails the enclosing run (Decision 132): {}",
        runs(&passed)
    );
    assert_eq!(
        data_on(&rm, &passed.settled_root, "out").await,
        0,
        "the firing keeps nothing"
    );
    assert_eq!(
        data_on(&rm, &within.settled_root, "out").await,
        1,
        "{}",
        runs(&within)
    );
    let bound_paid = firing_usage(&passed);
    assert!(bound_paid >= 1_500, "{bound_paid}");
    assert!(bound_paid > firing_usage(&within));
    assert_eq!(
        owner_drawn(&passed, &alice.owner),
        rev(1 + recorded_bytes(&passed.runs[0]).1 + bound_paid),
        "the installer pays the bound and the COMM's row"
    );
    for _ in 0..4 {
        assert_eq!(
            replays_to(&executor, &root, &passed, &proposer).await,
            passed.settled_root
        );
    }
}

// Changed by the ca-canary merge of 2026-12-01 (ruling of 2026-11-29, point 5; DR-140): step 6 has
// landed, so the item returns with the tests that use it. It was:
// git show 3c5d4fe4c:casper/tests/v6/region_spec.rs | sed -n '1459p'
const HOLD: &str = r#"@"hold"!(0)"#;

// Changed by the ca-canary merge of 2026-12-01 (ruling of 2026-11-29, point 5; DR-140 item 7): an
// installer whose share of its free balance cannot hold the bound does not fire, and the tuple
// stays stored (F:367, F:368). The hold is the bound at the installer's price, and `holding`
// commits its whole limit. The install is checked. The installer's owner draws and the run's
// firings take the place of the work and the holds of the run. It was:
// git show 3c5d4fe4c:casper/tests/v6/region_spec.rs | sed -n '1461,1497p'
#[tokio::test]
async fn an_installer_that_cannot_hold_the_bound_is_not_fired_and_pays_nothing() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let first = executor
        .execute(
            &pre,
            vec![envelope(ECHO, 1, &alice, 1_500, 1)],
            block_data(&proposer),
        )
        .await
        .expect("the service installs");
    assert!(!first.processed[0].is_failed, "{}", runs(&first));
    let root = first.settled_root.clone();
    let left = balance(&rm, &root, &alice).await;
    let limit = phlo_limit(plus(minus(left, firing_hold(1_500, 1)), U256::ONE));
    let holding = envelope(HOLD, 3, &alice, limit, 1);
    let call = envelope(&format!(r#"@"svc"!({})"#, payload(8)), 2, &bob, 50_000, 1);
    let held = executor
        .execute(&root, vec![call, holding], block_data(&proposer))
        .await
        .expect("the block executes");
    assert_eq!(held.gate.admitted(), vec![true, true]);
    assert_eq!(held.gate.entries[1].delta, limit);
    assert!(!held.processed[0].is_failed, "{}", runs(&held));
    assert_eq!(data_on(&rm, &held.settled_root, "out").await, 0);
    assert_eq!(owner_drawn(&held, &alice.owner), U256::ZERO);
    assert!(held.runs[0].metered.firings.is_empty());
    assert_eq!(
        replays_to(&executor, &root, &held, &proposer).await,
        held.settled_root
    );
}

// Changed by the ca-canary merge of 2026-12-01 (ruling of 2026-11-29, point 5; DR-140 item 7;
// DR-139 item 14): each run may hold at most free(W) / n, with n the admitted runs of the block
// (F:368, D125). The COMM that starts a firing takes its own row, its cell and the bytes that it
// moves, with the hold, all or nothing, so the need of one firing is read from a block with the
// call alone. The install is checked, and the runs' firings take the place of their holds. It
// was:
// git show 3c5d4fe4c:casper/tests/v6/region_spec.rs | sed -n '1499,1560p'
#[tokio::test]
async fn each_run_holds_at_most_its_share_of_the_installers_free_balance() {
    let (alice, bob, carol, proposer) = (party(), party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 100_000), (&carol, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 4);
    let first = executor
        .execute(
            &pre,
            vec![envelope(ECHO, 1, &alice, 1_500, 1)],
            block_data(&proposer),
        )
        .await
        .expect("the service installs");
    assert!(!first.processed[0].is_failed, "{}", runs(&first));
    let root = first.settled_root.clone();
    let left = balance(&rm, &root, &alice).await;
    let call =
        |ts: i64, who: &Party| envelope(&format!(r#"@"svc"!({})"#, payload(8)), ts, who, 50_000, 1);
    let alone = executor
        .execute(&root, vec![call(4, &bob)], block_data(&proposer))
        .await
        .expect("one run executes");
    assert_eq!(
        data_on(&rm, &alone.settled_root, "out").await,
        1,
        "{}",
        runs(&alone)
    );
    let need = plus(
        firing_hold(1_500, 1),
        rev(1 + recorded_bytes(&alone.runs[0]).1),
    );
    let free = plus(need.mul_u64(2).expect("the need is within range"), rev(10));
    let holding = || envelope(HOLD, 3, &alice, phlo_limit(minus(left, free)), 1);

    let two = executor
        .execute(&root, vec![call(4, &bob), holding()], block_data(&proposer))
        .await
        .expect("two runs execute");
    assert_eq!(two.gate.admitted(), vec![true, true]);
    assert_eq!(
        data_on(&rm, &two.settled_root, "out").await,
        1,
        "free / 2 holds one bound: {}",
        runs(&two)
    );

    let three = executor
        .execute(
            &root,
            vec![call(4, &bob), call(5, &carol), holding()],
            block_data(&proposer),
        )
        .await
        .expect("three runs execute");
    assert_eq!(three.gate.admitted(), vec![true, true, true]);
    assert_eq!(
        data_on(&rm, &three.settled_root, "out").await,
        0,
        "free / 3 is less than one bound, so neither call fires"
    );
    assert!(three.runs.iter().all(|run| run.metered.firings.is_empty()));
    for played in [&two, &three] {
        assert_eq!(
            replays_to(&executor, &root, played, &proposer).await,
            played.settled_root
        );
    }
    let later = executor
        .execute(&root, vec![call(4, &bob), holding()], block_data(&proposer))
        .await
        .expect("a later block executes");
    assert_eq!(
        later.settled_root, two.settled_root,
        "no hold carries into a later block"
    );
}

// Changed by the ca-canary merge of 2026-12-01 (ruling of 2026-11-29, point 5; DR-140): step 6 has
// landed, so the item returns with the test that uses it. The read of the cells expects its
// result. It was:
// git show 3c5d4fe4c:casper/tests/v6/region_spec.rs | sed -n '1562,1569p'
async fn continuations_on(rm: &RuntimeManager, root: &StateHash, channel: &str) -> usize {
    cells_at(rm, root)
        .await
        .expect("the cells of the root read")
        .0
        .get_continuations(&[RhoString::create_par(channel.to_string())])
        .len()
}

// Changed by the ca-canary merge of 2026-12-01 (ruling of 2026-11-29, point 5; DR-140 items 7 and
// 8; DR-139 items 3 and 14): amounts are U256. An exhausted firing bills its bound at the
// installer's price, and the run fails with its effects (F:375, F:383). The COMM that fires the
// service draws its cell and the bytes that it moves from the installer, as side C of its row, so
// the wallet pays the bound and that row, at its price; the run's recording gives the moved bytes.
// The deployment pays its commitment, its signed limit (F:329, F:383). The install is checked, and
// the installer's limit, which is the bound (F:365), is one variable. It was:
// git show 3c5d4fe4c:casper/tests/v6/region_spec.rs | sed -n '1667,1741p'
#[tokio::test]
async fn a_firing_over_its_bound_costs_its_wallet_exactly_the_bound_and_leaves_no_storage() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let service = r#"contract @"svc"(@x) = {
        @"out"!(x) | for (_ <- @"in") { Nil } | contract @"c2"(_) = { Nil }
    }"#;
    // Changed by the ca-canary merge of 2026-12-01 (decision O-3, calibration; lane T5): the bound
    // is the measured usage of the small call's firing plus one, 2,376 phlo (usage 2,375 at the
    // bound 4,000 in each of three runs, as lane T5 measured), because the check of the small call
    // is strict. It was:
    // let (bound, price): (u64, u64) = (1_500, 2);
    let (bound, price): (u64, u64) = (2_376, 2);
    let first = executor
        .execute(
            &pre,
            vec![envelope(service, 1, &alice, bound, price)],
            block_data(&proposer),
        )
        .await
        .expect("the service installs");
    assert!(!first.processed[0].is_failed, "{}", runs(&first));
    let root = first.settled_root.clone();
    let before = balance(&rm, &root, &alice).await;
    let call = |bytes: usize| {
        envelope(
            &format!(r#"@"svc"!({})"#, payload(bytes)),
            2,
            &bob,
            50_000,
            1,
        )
    };
    let bound_and_row = |played: &casper::rust::v6::executor::ExecutedBlock| {
        rev(bound + 1 + recorded_bytes(&played.runs[0]).1)
            .mul_u64(price)
            .expect("the cost is within range")
    };

    let within = executor
        .execute(&root, vec![call(8)], block_data(&proposer))
        .await
        .expect("the small call executes");
    assert_eq!(
        data_on(&rm, &within.settled_root, "out").await,
        1,
        "{}",
        runs(&within)
    );
    assert_eq!(continuations_on(&rm, &within.settled_root, "in").await, 1);
    assert_eq!(continuations_on(&rm, &within.settled_root, "c2").await, 1);
    assert!(
        minus(before, balance(&rm, &within.settled_root, &alice).await) < bound_and_row(&within)
    );

    let over = executor
        .execute(&root, vec![call(2_000)], block_data(&proposer))
        .await
        .expect("the large call executes");
    assert!(
        over.processed[0].is_failed,
        "a firing over its bound fails the enclosing run: {}",
        runs(&over)
    );
    assert!(!over.merged[0], "the failed run's effects are not merged");
    let after = over.settled_root.clone();
    assert_eq!(
        minus(before, balance(&rm, &after, &alice).await),
        bound_and_row(&over),
        "the wallet pays exactly the bound and the COMM's row, at its price"
    );
    assert_eq!(data_on(&rm, &after, "out").await, 0);
    assert_eq!(continuations_on(&rm, &after, "in").await, 0);
    assert_eq!(continuations_on(&rm, &after, "c2").await, 0);
    assert_eq!(
        continuations_on(&rm, &after, "svc").await,
        1,
        "the stored contract stays"
    );
    assert_eq!(
        data_on(&rm, &after, "svc").await,
        0,
        "the client's message is discarded with the run"
    );
    let client = over
        .settlement
        .charges
        .iter()
        .find(|charge| charge.wallet == wallet(&bob))
        .expect("the deployment pays");
    assert_eq!(
        client.comm_phlo + client.byte_phlo,
        50_000,
        "the deployment pays its own part, as for any error"
    );
    assert_eq!(replays_to(&executor, &root, &over, &proposer).await, after);
}

// Changed by the ca-canary merge of 2026-12-01 (ruling of 2026-11-29, point 5; DR-139 item 3): the
// payment is a U256 amount. It was:
// git show 3c5d4fe4c:casper/tests/v6/region_spec.rs | sed -n '1743,1748p'
struct Innermost {
    played: casper::rust::v6::executor::ExecutedBlock,
    out: usize,
    paid: U256,
    replayed: StateHash,
}

// Changed by the ca-canary merge of 2026-12-01 (ruling of 2026-11-29, point 5; DR-139 item 3): the
// payment is a U256 amount, and the message of the install check names the runs. It was:
// git show 3c5d4fe4c:casper/tests/v6/region_spec.rs | sed -n '1750,1782p'
async fn innermost(install: &str, bytes: usize) -> Innermost {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let first = executor
        .execute(
            &pre,
            vec![envelope(install, 1, &alice, 30_000, 1)],
            block_data(&proposer),
        )
        .await
        .expect("the service installs");
    assert!(!first.processed[0].is_failed, "{}", runs(&first));
    let root = first.settled_root.clone();
    let before = balance(&rm, &root, &alice).await;
    let call = envelope(
        &format!(r#"@"svc"!({})"#, payload(bytes)),
        2,
        &bob,
        50_000,
        1,
    );
    let played = executor
        .execute(&root, vec![call], block_data(&proposer))
        .await
        .expect("the call executes");
    Innermost {
        out: data_on(&rm, &played.settled_root, "out").await,
        paid: minus(before, balance(&rm, &played.settled_root, &alice).await),
        replayed: replays_to(&executor, &root, &played, &proposer).await,
        played,
    }
}

// Changed by the ca-canary merge of 2026-12-01 (ruling of 2026-11-29, point 5; DR-140 item 6): the
// service is formatted in two steps, so that each line stays within 100 columns; the term is the
// same. It was:
// git show 3c5d4fe4c:casper/tests/v6/region_spec.rs | sed -n '1784,1792p'
fn layered(inner: Option<u64>, outer: u64) -> String {
    let body = match inner {
        Some(n) => format!(r#"{{% @"out"!(x) %}}[d ; {n}]"#),
        None => r#"@"out"!(x)"#.to_string(),
    };
    let service = format!(r#"{{% contract @"svc"(@x) = {{ {body} }} %}}[d ; {outer}]"#);
    format!(r#"new d(`rho:system:deployerId`) in {{ {service} }}"#)
}

// Changed by the ca-canary merge of 2026-12-01 (ruling of 2026-11-29, point 5; DR-140 items 6 and
// 8; DR-139 items 3 and 14): the payment is a U256 amount. The firing passes n and bills it (F:366,
// F:383), and the COMM that fires the service draws its cell and the bytes that it moves from the
// owner of its seal, as side C of its row, so the owner pays n and that row, not m. It was:
// git show 3c5d4fe4c:casper/tests/v6/region_spec.rs | sed -n '1794,1804p'
#[tokio::test]
async fn the_innermost_seal_bounds_the_firing_when_it_is_smaller_than_the_enclosing_one() {
    let run = innermost(&layered(Some(1_500), 20_000), 2_000).await;
    assert!(
        run.played.processed[0].is_failed,
        "P passes n = 1,500, so the run fails: {}",
        runs(&run.played)
    );
    assert_eq!(run.out, 0);
    let moved = recorded_bytes(&run.played.runs[0]).1;
    assert_eq!(
        run.paid,
        rev(1_500 + 1 + moved),
        "the owner pays n and the COMM's row, not m"
    );
    assert_eq!(run.replayed, run.played.settled_root);
}

// Changed by the ca-canary merge of 2026-12-01 (ruling of 2026-11-29, point 5; DR-140 item 6;
// DR-139 item 3): the payment is a U256 amount, and the message of each run check names the runs.
// It was:
// git show 3c5d4fe4c:casper/tests/v6/region_spec.rs | sed -n '1806,1821p'
#[tokio::test]
async fn the_innermost_seal_bounds_the_firing_when_it_is_larger_than_the_enclosing_one() {
    let past_m = innermost(&layered(None, 1_500), 400).await;
    assert!(
        past_m.played.processed[0].is_failed,
        "this payload passes m = 1,500: {}",
        runs(&past_m.played)
    );
    let run = innermost(&layered(Some(20_000), 1_500), 400).await;
    assert!(
        !run.played.processed[0].is_failed,
        "P fits n = 20,000 though it passes m = 1,500: {}",
        runs(&run.played)
    );
    assert_eq!(run.out, 1);
    assert!(
        run.paid > rev(1_500 + 1) && run.paid < rev(20_000),
        "{}",
        run.paid
    );
    assert_eq!(run.replayed, run.played.settled_root);
}

// Changed by the ca-canary merge of 2026-12-01 (ruling of 2026-11-29, point 5; DR-140 items 6 and
// 8; DR-139 items 3 and 14): the payment is a U256 amount, and the owner pays m and the row of the
// COMM that fires the service, as side C of the row (F:366, F:383). The message of each run check
// names the runs. It was:
// git show 3c5d4fe4c:casper/tests/v6/region_spec.rs | sed -n '1823,1837p'
#[tokio::test]
async fn an_undecorated_continuation_is_bounded_by_the_enclosing_seal() {
    let over = innermost(&layered(None, 1_500), 2_000).await;
    assert!(
        over.played.processed[0].is_failed,
        "P passes m = 1,500, so the run fails: {}",
        runs(&over.played)
    );
    assert_eq!(over.out, 0);
    let moved = recorded_bytes(&over.played.runs[0]).1;
    assert_eq!(over.paid, rev(1_500 + 1 + moved));
    assert_eq!(over.replayed, over.played.settled_root);
    let within = innermost(&layered(None, 1_500), 8).await;
    assert!(
        !within.played.processed[0].is_failed,
        "{}",
        runs(&within.played)
    );
    assert_eq!(within.out, 1);
    assert_eq!(within.replayed, within.played.settled_root);
}

// Changed by the ca-canary merge of 2026-12-01 (decision O-3; DR-139 item 8, amended on
// 2026-12-01): steps 6 and 7 have landed, so the test returns below, amended to the merged rule,
// with its control after it. It was: "Changed by the ca-canary merge of 2026-11-25 (DR-139 item
// 12; DR-140 items 2 and 6; step 5, ruling O1(b)): this item needs the declared per-firing limit of
// step 6 and the cosigners of step 7 (lane G report, section 2.5), and step 7 restores it after
// step 6." Greg's test was:
// #[tokio::test]
// async fn with_two_signers_the_inner_seals_owner_pays_the_bound_and_the_outer_pays_its_cell() {
//     let (u1, u2, client, proposer) = (party(), party(), party(), party());
//     let (rm, pre) = shard(&[(&u1, 100_000), (&u2, 100_000), (&client, 100_000)]).await;
//     let executor = EnvelopeExecutor::new(rm.clone(), 2);
//     let term = r#"new d(`rho:system:deployerId`), c(`rho:system:cosignerId:0`) in {
//         {% contract @"svc"(@x) = { {% @"out"!(x) %}[d ; 1500] } %}[c ; 20000]
//     }"#;
//     let mut data = envelope(term, 1, &u1, 30_000, 1).data;
//     data.required_cosigners = vec![u2.pk.bytes.to_vec()];
//     let mut install = Signed::create(data, Box::new(Secp256k1), u1.sk.clone()).unwrap();
//     let cosignature = Cosignature::sign(&install, &u2.sk, &Secp256k1.name()).unwrap();
//     install.data.cosignatures.push(cosignature);
//     let first = executor
//         .execute(&pre, vec![install], block_data(&proposer))
//         .await
//         .expect("the service installs");
//     assert_eq!(
//         first.gate.admitted(),
//         vec![true],
//         "{:?}",
//         first.gate.entries[0].verdict
//     );
//     assert!(!first.processed[0].is_failed, "{:?}", first.processed[0]);
//     let root = first.settled_root.clone();
//     let before = (
//         balance(&rm, &root, &u1).await,
//         balance(&rm, &root, &u2).await,
//     );
//     let call = |bytes: usize| {
//         envelope(
//             &format!(r#"@"svc"!({})"#, payload(bytes)),
//             2,
//             &client,
//             50_000,
//             1,
//         )
//     };
//     let paid = |after: (u64, u64)| (before.0 - after.0, before.1 - after.1);
//
//     let within = executor
//         .execute(&root, vec![call(8)], block_data(&proposer))
//         .await
//         .expect("the small call executes");
//     assert!(!within.processed[0].is_failed);
//     assert_eq!(data_on(&rm, &within.settled_root, "out").await, 1);
//     let (p1, p2) = paid((
//         balance(&rm, &within.settled_root, &u1).await,
//         balance(&rm, &within.settled_root, &u2).await,
//     ));
//     assert!(p1 > 0 && p1 < 1_500, "u1 pays the work under t: {p1}");
//     assert_eq!(p2, 1, "u2 pays only s1's cell");
//     assert_eq!(
//         replays_to(&executor, &root, &within, &proposer).await,
//         within.settled_root
//     );
//
//     let over = executor
//         .execute(&root, vec![call(2_000)], block_data(&proposer))
//         .await
//         .expect("the large call executes");
//     assert!(
//         over.processed[0].is_failed,
//         "P passes n = 1,500, so the run fails"
//     );
//     assert_eq!(data_on(&rm, &over.settled_root, "out").await, 0);
//     assert_eq!(
//         paid((
//             balance(&rm, &over.settled_root, &u1).await,
//             balance(&rm, &over.settled_root, &u2).await,
//         )),
//         (1_500, 1),
//         "u1 pays the bound n, and u2 pays only s1's cell"
//     );
//     assert_eq!(
//         replays_to(&executor, &root, &over, &proposer).await,
//         over.settled_root
//     );
// }

// Added by the ca-canary merge of 2026-12-01 (decision O-3; DR-139 item 8): Greg's two-signer
// program, with the name of its inner seal as a parameter. u1 signs the install and u2 cosigns it;
// d names u1, and c names u2, the owner of the outer seal (C-2). A client calls the service with 8
// bytes and with 2,000 bytes at the install's root. Each call gives its block, its replayed root,
// the data on "out", and what u1 and u2 paid.
struct TwoSignerCall {
    played: casper::rust::v6::executor::ExecutedBlock,
    replayed: StateHash,
    out: usize,
    paid: (U256, U256),
}

struct TwoSignerService {
    rm: Arc<RuntimeManager>,
    genesis: models::rust::casper::protocol::casper_message::BlockMessage,
    root: StateHash,
    client: Party,
    calls: Vec<TwoSignerCall>,
}

fn two_signer_call(bytes: usize) -> String { format!(r#"@"svc"!({})"#, payload(bytes)) }

async fn two_signer_service(inner: &str) -> TwoSignerService {
    let (u1, u2, client, proposer) = (party(), party(), party(), party());
    let (rm, genesis) =
        shard_and_genesis(&[(&u1, 100_000), (&u2, 100_000), (&client, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let term = format!(
        r#"new d(`rho:system:cosignerId:{}`), c(`rho:system:cosignerId:{}`) in {{
        {{% contract @"svc"(@x) = {{ {{% @"out"!(x) %}}[{inner} ; 1500] }} %}}[c ; 20000]
    }}"#,
        index(&u1, &u2, &u1),
        index(&u1, &u2, &u2)
    );
    let first = executor
        .execute(
            &genesis.body.state.post_state_hash,
            vec![cosigned(
                &term,
                1,
                &u1,
                &u2,
                30_000,
                1,
                &owners(&[&u1, &u2]),
            )],
            block_data(&proposer),
        )
        .await
        .expect("the service installs");
    assert_eq!(
        first.gate.admitted(),
        vec![true],
        "{:?}",
        first.gate.entries[0].verdict
    );
    assert!(!first.processed[0].is_failed, "{}", runs(&first));
    let root = first.settled_root.clone();
    let before = (
        balance(&rm, &root, &u1).await,
        balance(&rm, &root, &u2).await,
    );
    let mut calls = Vec::with_capacity(2);
    for bytes in [8, 2_000] {
        let played = executor
            .execute(
                &root,
                vec![envelope(&two_signer_call(bytes), 2, &client, 50_000, 1)],
                block_data(&proposer),
            )
            .await
            .expect("the call executes");
        let replayed = replays_to(&executor, &root, &played, &proposer).await;
        let out = data_on(&rm, &played.settled_root, "out").await;
        let paid = (
            minus(before.0, balance(&rm, &played.settled_root, &u1).await),
            minus(before.1, balance(&rm, &played.settled_root, &u2).await),
        );
        calls.push(TwoSignerCall {
            played,
            replayed,
            out,
            paid,
        });
    }
    TwoSignerService {
        rm,
        genesis,
        root,
        client,
        calls,
    }
}

/// Added by the ca-canary merge of 2026-12-01 (decision O-3; DR-139 item 8, amended on
/// 2026-12-01): Greg's test, commented above, amended to the merged rule under the ruling of the
/// user of 2026-11-29 (the tests target the new code). It keeps Greg's program and test name. The
/// fired body runs under the outer seal c of u2, and the merged owner check admits only the owner
/// of the running body, so it refuses the inner seal [d ; 1500] of u1, who signed the install. The
/// refusal fails the client's run before any work under that seal (F:375). So both calls are user
/// failures, "out" stays empty, the firing charges 0 of its bound, u1 pays nothing, and u2 pays
/// the cell of the COMM's row and the bytes that it moves, which the run's recording gives (DR-139
/// item 14). Each block replays. A run keeps no error text, so the test reads the refusal's text
/// from the exploratory dry run of the small call, which returns the first error of the
/// evaluation. The dry run also refuses the inner seal of the control below, which the run admits
/// (lane S5-C, measurement m3), so the text names the check, and the runs against the control
/// show that the run refuses only d. The origin record that would admit the seal of u1 (r28:648)
/// is follow-up work outside the merge (pgmcp note 14729).
#[tokio::test]
async fn with_two_signers_the_inner_seals_owner_pays_the_bound_and_the_outer_pays_its_cell() {
    let service = two_signer_service("d").await;
    for call in &service.calls {
        let run = &call.played.runs[0];
        assert_eq!(
            run.failure,
            Some(casper::rust::v6::meter::RunFailure::User),
            "the owner check refuses the inner seal [d ; 1500]: {}",
            runs(&call.played)
        );
        assert_eq!(call.out, 0, "the failed run's effects are discarded");
        let firings: Vec<(u64, u64, bool)> = run
            .metered
            .firings
            .iter()
            .map(|firing| (firing.bound, firing.charged, firing.exhausted))
            .collect();
        assert_eq!(
            firings,
            vec![(1_500, 0, false)],
            "no work runs under the refused seal"
        );
        assert_eq!(call.paid.0, U256::ZERO, "u1 pays nothing");
        assert_eq!(
            call.paid.1,
            rev(1 + recorded_bytes(run).1),
            "u2 pays the cell of the COMM's row and the bytes that it moves"
        );
        assert_eq!(call.replayed, call.played.settled_root);
    }
    let policy =
        casper::rust::util::rholang::costacc::genesis_resource_policy::AdoptedResourcePolicy::load(
            &service.rm,
            &service.genesis,
            &casper::rust::casper::CasperShardConf {
                min_phlo_price: 0.into(),
                ..crate::util::rholang::resources::offered_shard_conf(&service.genesis)
            },
        )
        .await
        .expect("the shard adopts its genesis policy at its minimum phlo price 0");
    let refusal = service
        .rm
        .play_exploratory_dry_run(
            two_signer_call(8),
            &service.root,
            Some(service.client.pk.clone()),
            &policy,
            Vec::new(),
        )
        .await
        .expect_err("the dry run of the small call fails");
    assert!(
        refusal
            .to_string()
            .contains("a signed term may name only the signatures of the deployment's signers: "),
        "the dry run fails with the refusal of the owner check (DR-139 item 8)"
    );
}

/// Added by the ca-canary merge of 2026-12-01 (decision O-3; DR-139 item 8, amended on
/// 2026-12-01): the control of the test above. Its inner seal names c, u2, the owner of the outer
/// seal, so the owner check admits it, and the test keeps Greg's bound, exhaustion and payer
/// checks. The innermost seal bounds the firing by 1,500 phlo (F:366). With 8 bytes the call
/// completes, the firing charges more than 0 and less than its bound, and u2 pays that work, the
/// cell of the COMM's row and the bytes that it moves. With 2,000 bytes the firing exhausts its
/// bound and the run fails (F:375): "out" stays empty, and u2 pays the bound, the cell and the
/// moved bytes (F:383). u1 pays nothing, and each block replays. The cell and the moved bytes
/// restate Greg's single cell of u2 (DR-139 item 14).
#[tokio::test]
async fn an_inner_seal_of_the_outer_owner_is_admitted_and_that_owner_pays_the_bound_and_its_cell() {
    let service = two_signer_service("c").await;
    let within = &service.calls[0];
    let run = &within.played.runs[0];
    assert!(
        !within.played.processed[0].is_failed,
        "{}",
        runs(&within.played)
    );
    assert_eq!(within.out, 1);
    let [firing] = &run.metered.firings[..] else {
        panic!("one firing: {}", runs(&within.played));
    };
    assert_eq!(
        firing.bound, 1_500,
        "the innermost seal bounds the firing (F:366)"
    );
    assert!(
        firing.charged > 0 && firing.charged < firing.bound,
        "u2 pays the work under the inner seal: {}",
        firing.charged
    );
    assert_eq!(within.paid.0, U256::ZERO, "u1 pays nothing");
    assert_eq!(
        within.paid.1,
        rev(1 + recorded_bytes(run).1 + firing.charged),
        "u2 pays the work under the inner seal, the cell and the moved bytes"
    );
    assert_eq!(within.replayed, within.played.settled_root);

    let over = &service.calls[1];
    let run = &over.played.runs[0];
    assert_eq!(
        run.failure,
        Some(casper::rust::v6::meter::RunFailure::FiringExhausted),
        "P passes n = 1,500, so the run fails: {}",
        runs(&over.played)
    );
    assert_eq!(over.out, 0);
    let [firing] = &run.metered.firings[..] else {
        panic!("one firing: {}", runs(&over.played));
    };
    assert_eq!(
        (firing.bound, firing.charged, firing.exhausted),
        (1_500, 1_500, true)
    );
    assert_eq!(over.paid.0, U256::ZERO, "u1 pays nothing");
    assert_eq!(
        over.paid.1,
        rev(1_500 + 1 + recorded_bytes(run).1),
        "u2 pays the bound n, the cell and the moved bytes"
    );
    assert_eq!(over.replayed, over.played.settled_root);
}

// Changed by the ca-canary merge of 2026-11-30 (ruling of 2026-11-29, point 5; DR-139 items 3
// and 14): the phlo of Alice's owner-draw rows replaces Greg's work table, and the client's part
// is the COMM phlo and the byte phlo of the run (DR-131). Only COMMs and stored bytes are metered,
// so the wide body costs its installer more through the bytes of the datum that it leaves on
// "sink" (F:264, F:282, F:288, F:305). Each call also replays. It was:
// git show 3c5d4fe4c:casper/tests/v6/region_spec.rs | sed -n '1919,1963p'
#[tokio::test]
async fn substitution_into_a_fired_continuation_is_charged_to_its_installer() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let install = r#"
        contract @"wide"(@x) = { @"sink"!([x, x, x, x, x, x, x, x, x, x, x, x, x, x, x, x]) } |
        contract @"thin"(@x) = { Nil }
    "#;
    let first = executor
        .execute(
            &pre,
            vec![envelope(install, 1, &alice, 20_000, 1)],
            block_data(&proposer),
        )
        .await
        .expect("the services install");
    assert!(!first.processed[0].is_failed, "{}", runs(&first));
    let payload = format!("{:?}", vec![7u8; 40]).replace(' ', "");
    let call = |name: &str| envelope(&format!(r#"@"{name}"!({payload})"#), 2, &bob, 50_000, 1);
    let mut owners = Vec::with_capacity(2);
    let mut clients = Vec::with_capacity(2);
    for name in ["wide", "thin"] {
        let played = executor
            .execute(&first.settled_root, vec![call(name)], block_data(&proposer))
            .await
            .expect("the call executes");
        assert!(!played.processed[0].is_failed, "{name}: {}", runs(&played));
        let owner: u64 = played
            .settlement
            .owner_draws
            .iter()
            .filter(|row| row.wallet == wallet(&alice))
            .map(|row| row.comm_phlo + row.byte_phlo)
            .sum();
        owners.push(owner);
        clients.push((played.runs[0].comm_phlo, played.runs[0].byte_phlo));
        let again = executor
            .replay(
                &first.settled_root,
                played.processed.clone(),
                &played.gate.entries,
                block_data(&proposer),
            )
            .await
            .expect("the call replays");
        assert_eq!(again.settled_root, played.settled_root, "{name}");
    }
    assert!(owners[0] > owners[1], "{owners:?}");
    assert_eq!(
        clients[0], clients[1],
        "the firer pays the same for either body"
    );
}

async fn funded_process(
    rm: &RuntimeManager,
    root: &StateHash,
    term: &str,
    amount: u64,
) -> (WalletOwner, StateHash) {
    use rholang::rust::interpreter::accounting::rev_stack::process::process_owner;
    use rholang::rust::interpreter::compiler::compiler::Compiler;
    use rholang::rust::interpreter::rho_runtime::RhoRuntime;
    use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;

    let process = process_owner(&Compiler::source_to_adt(term).unwrap());
    let mut runtime = rm.spawn_runtime().await.unwrap();
    runtime
        .reset(&Blake2b256Hash::from_bytes_prost(root))
        .await
        .unwrap();
    RevStacks::over_hot_store(runtime.reducer.space.hot_store().unwrap())
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced line was
        // `.deposit(&process, amount)`.
        .deposit(&process, rev(amount))
        .unwrap();
    (
        process,
        runtime.create_checkpoint().await.root.to_bytes_prost(),
    )
}

#[tokio::test]
async fn two_runs_that_each_fit_a_gated_wallet_but_not_together_pay_in_full() {
    let (alice, bob, carol, proposer) = (party(), party(), party(), party());
    let (rm, genesis_root) = shard(&[(&bob, 100_000), (&carol, 100_000)]).await;
    let service = r#"contract @"svc"(_) = {
        new loop in { contract loop(@n) = { if (n > 0) { loop!(n - 1) } } | loop!(300) }
    }"#;
    let (process, pre) = funded_process(&rm, &genesis_root, service, 56_000).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 4);
    let sealed = format!("{{% {service} %}}[# {{ {service} }}]");
    let first = executor
        .execute(
            &pre,
            vec![envelope(&sealed, 1, &alice, 1_000, 1)],
            block_data(&proposer),
        )
        .await
        .expect("the service installs");
    let root = first.settled_root.clone();
    let left = read_wallet_balance(&rm, &root, &process).await.unwrap();
    let room = left;
    let calls = vec![
        envelope(r#"@"svc"!(0)"#, 4, &bob, 1_000, 1),
        envelope(r#"@"svc"!(0)"#, 5, &carol, 1_000, 1),
    ];
    let outcome = executor.execute(&root, calls, block_data(&proposer)).await;
    let block = outcome.expect("two runs that each fit execute");
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the surface draws are beside
    // the settlement, and amounts are U256. The replaced lines were `.settlement` and
    // `let drawn: u64 = charges.iter().map(|sc| sc.drawn).sum();`.
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5, ruling O4): the
    // process's draws are owner-draw rows (S4). An owner region that its budget cannot pay is
    // refused (DR-135), so each row is its measured phlo at the price that the region recorded,
    // the installer's price 1. It was:
    // let charges: Vec<_> = block
    //     .surface_charges
    //     .iter()
    //     .filter(|sc| sc.purse == process)
    //     .collect();
    // let drawn = total(charges.iter().map(|sc| sc.drawn));
    // assert!(drawn <= room, "{drawn} > {room}");
    // assert!(
    //     charges.iter().all(|sc| sc.drawn == sc.owed),
    //     "no step under the membrane runs unpaid: {charges:?}"
    // );
    let purse = wallet_channel_id(&process);
    let charges: Vec<_> = block
        .settlement
        .owner_draws
        .iter()
        .filter(|row| row.wallet == purse)
        .collect();
    let drawn = owner_drawn(&block, &process);
    assert!(drawn <= room, "{drawn} > {room}");
    assert!(
        charges
            .iter()
            .all(|row| row.comm_rev == rev(row.comm_phlo) && row.byte_rev == rev(row.byte_phlo)),
        "no step under the owner's region runs unpaid: {charges:?}"
    );
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 12; step 5, ruling O1(b)): this item
// needs the cosigners of step 7 (lane G report, section 2.5), and step 7 restores it. It was:
// #[tokio::test]
// async fn the_gate_refuses_a_seal_that_resolves_only_at_run_time() {
//     let (alice, bob, proposer) = (party(), party(), party());
//     let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 100_000)]).await;
//     let executor = EnvelopeExecutor::new(rm.clone(), 2);
//     let shapes = [
//         r#"new c(`rho:system:cosignerId:0`), ch in {
//              ch!(*c) | for (s <- ch) { {% new x in { x!(1) } %}[s] }
//            }"#,
//         r#"new c(`rho:system:cosignerId:0`), ch, slot in {
//              ch!(*c) | for (s <- ch) { {% new x in { x!(1) } | slot :: () %}[s] }
//            }"#,
//         r#"new c(`rho:system:cosignerId:0`), ch, slot in {
//              ch!(*c) | for (s <- ch) { {% @"x"!(1) | slot :: slot :: () %}[s] } | @"slot"!(*slot)
//            }"#,
//     ];
//     for (i, term) in shapes.iter().enumerate() {
//         let played = executor
//             .execute(
//                 &pre,
//                 vec![cosigned(term, i as i64 + 1, &alice, &bob, 1)],
//                 block_data(&proposer),
//             )
//             .await
//             .expect("the block executes");
//         assert_eq!(
//             played.gate.entries[0].verdict,
//             Verdict::Refused(Refusal::ForeignSignature),
//             "shape {i}"
//         );
//     }
// }
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 12; step 7): the test above for v6.1
// envelopes that both members sign; `c` names Bob by index (C-2).
#[tokio::test]
async fn the_gate_refuses_a_seal_that_resolves_only_at_run_time() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let c = format!("c(`rho:system:cosignerId:{}`)", index(&alice, &bob, &bob));
    let shapes = [
        format!(
            r#"new {c}, ch in {{
             ch!(*c) | for (s <- ch) {{ {{% new x in {{ x!(1) }} %}}[s] }}
           }}"#
        ),
        format!(
            r#"new {c}, ch, slot in {{
             ch!(*c) | for (s <- ch) {{ {{% new x in {{ x!(1) }} | slot :: () %}}[s] }}
           }}"#
        ),
        format!(
            r#"new {c}, ch, slot in {{
             ch!(*c) | for (s <- ch) {{ {{% @"x"!(1) | slot :: slot :: () %}}[s] }} | @"slot"!(*slot)
           }}"#
        ),
    ];
    for (i, term) in shapes.iter().enumerate() {
        let played = executor
            .execute(
                &pre,
                vec![cosigned(
                    term,
                    i as i64 + 1,
                    &alice,
                    &bob,
                    // Changed by the ca-canary merge of 2026-11-30 (decision O-3; R-17, DR-141):
                    // `cosigned` takes the limit, and this test keeps the limit 1,000 that
                    // `cosigned` had.
                    1_000,
                    1,
                    &owners(&[&alice, &bob]),
                )],
                block_data(&proposer),
            )
            .await
            .expect("the block executes");
        assert_eq!(
            played.gate.entries[0].verdict,
            Verdict::Refused(Refusal::ForeignSignature),
            "shape {i}"
        );
        assert!(played.gate.entries[0].commitments.is_empty(), "shape {i}");
    }
}

#[tokio::test]
async fn the_gate_refuses_every_seal_whose_owner_resolves_only_at_run_time() {
    let (alice, proposer) = (party(), party());
    let (rm, pre) = shard(&[(&alice, 1_000_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let d = "d(`rho:system:deployerId`)";
    let p = r#"@"x"!(1)"#;
    let shapes: Vec<(String, bool)> = vec![
        (format!("new {d} in {{ {{% {p} %}}[d] }}"), true),
        (format!("new x, {d} in {{ {{% {p} %}}[x] }}"), false),
        (format!("new x, {d} in {{ {{% {p} %}}[d] }}"), true),
        (format!("new {d}, x in {{ {{% {p} %}}[x] }}"), false),
        (format!("new {d}, x in {{ {{% {p} %}}[d] }}"), true),
        (
            format!("new a(`rho:registry:lookup`), {d}, b in {{ {{% {p} %}}[a] }}"),
            false,
        ),
        (
            format!("new a(`rho:registry:lookup`), {d}, b in {{ {{% {p} %}}[b] }}"),
            false,
        ),
        (
            format!("new a(`rho:registry:lookup`), {d}, b in {{ {{% {p} %}}[d] }}"),
            true,
        ),
        (
            format!("new {d} in {{ new d in {{ {{% {p} %}}[d] }} }}"),
            false,
        ),
        (
            format!("new {d} in {{ new e in {{ {{% {p} %}}[d] }} }}"),
            true,
        ),
        (
            format!(r#"new {d} in {{ for (y <- @"c") {{ {{% {p} %}}[y] }} }}"#),
            false,
        ),
        (
            format!(r#"new {d} in {{ for (y <- @"c") {{ {{% {p} %}}[d] }} | @"c"!(0) }}"#),
            true,
        ),
        (
            format!(r#"new {d} in {{ for (@a, y <- @"c"; z <- @"e") {{ {{% {p} %}}[z] }} }}"#),
            false,
        ),
        (
            format!(r#"new {d} in {{ for (@a, y <- @"c"; z <- @"e") {{ {{% {p} %}}[y] }} }}"#),
            false,
        ),
        (
            format!(r#"new {d} in {{ for (@a, y <- @"c"; z <- @"e") {{ {{% {p} %}}[d] }} }}"#),
            true,
        ),
        (
            format!("new {d} in {{ match 1 {{ z => {{% {p} %}}[d] }} }}"),
            true,
        ),
        (
            format!("new {d} in {{ match [1, 2] {{ [a, b] => {{% {p} %}}[d] }} }}"),
            true,
        ),
        (
            format!("new {d} in {{ for (y <= @\"c\") {{ {{% {p} %}}[y] }} }}"),
            false,
        ),
        (
            format!("new {d} in {{ for (y <<- @\"c\") {{ {{% {p} %}}[y] }} }}"),
            false,
        ),
        (
            format!(r#"new {d} in {{ contract @"k"(y, z) = {{ {{% {p} %}}[d] }} }}"#),
            true,
        ),
        (
            format!(r#"new {d} in {{ contract @"k"(y, z) = {{ {{% {p} %}}[y] }} }}"#),
            false,
        ),
        (
            format!(r#"new {d} in {{ @"q"!({{ {{% {p} %}}[d] }}) }}"#),
            true,
        ),
        (
            format!(r#"new x in {{ @"q"!({{ {{% {p} %}}[x] }}) }}"#),
            false,
        ),
        (
            format!(r#"for (y <- @"c") {{ @"q"!([{{ {{% {p} %}}[y] }}]) }}"#),
            false,
        ),
        (
            format!(r#"new x in {{ @"q"!([{{ {{% {p} %}}[x] }}].nth(0)) }}"#),
            false,
        ),
        (
            format!(r#"new x in {{ @"q"!({{"k": {{ {{% {p} %}}[x] }}}}) }}"#),
            false,
        ),
        (
            format!(r#"new x in {{ @"q"!(({{ {{% {p} %}}[x] }}, 1)) }}"#),
            false,
        ),
        (
            format!("new x in {{ if (true) {{ {{% {p} %}}[x] }} else {{ Nil }} }}"),
            false,
        ),
        (format!("new {d}, x in {{ {{% {p} %}}[d (*) x] }}"), false),
        (
            format!("new {d}, x in {{ {{% {{% {p} %}}[x] %}}[d] }}"),
            false,
        ),
        (
            format!("new {d}, x in {{ {{% {{% {p} %}}[d] %}}[d] }}"),
            true,
        ),
        (format!("new {d} in {{ @{{ {{% {p} %}}[d] }}!(1) }}"), true),
        (format!("new x in {{ @{{ {{% {p} %}}[x] }}!(1) }}"), false),
        (
            format!(r#"new x in {{ for (@y <- @"c") {{ y }} | @"c"!({{ {{% {p} %}}[x] }}) }}"#),
            false,
        ),
    ];
    let mut wrong = Vec::new();
    for (i, (term, admitted)) in shapes.iter().enumerate() {
        let played = executor
            .execute(
                &pre,
                vec![envelope(term, i as i64 + 1, &alice, 10_000, 1)],
                block_data(&proposer),
            )
            .await
            .expect("the block executes");
        let verdict = played.gate.entries[0].verdict.clone();
        let ok = if *admitted {
            verdict == Verdict::Admitted && !played.processed[0].is_failed
        } else {
            verdict == Verdict::Refused(Refusal::ForeignSignature)
        };
        if !ok {
            wrong.push((term.clone(), verdict, played.processed[0].is_failed));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): an envelope that signs an
// intent the gate does not accept (B1-B3) is refused at the gate with zero charge, before any
// state change, and the replay recomputes the refusal. Its control is the exact intent of the
// same signer for the same term, which the gate admits.
#[tokio::test]
async fn an_envelope_whose_intent_is_not_exact_is_refused_with_zero_charge() {
    use super::gate_spec::{offered_envelope, Intent, IntentConversion};

    let (alice, carol, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&carol, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let exact = Intent::exact(std::slice::from_ref(&alice.owner), 1_000, 3);
    let mut fee = exact.clone();
    fee.sources[0].fee_permitted = true;
    let mut extra = exact.clone();
    extra
        .sources
        .extend(Intent::exact(std::slice::from_ref(&carol.owner), 1_000, 3).sources);
    let mut grant = exact.clone();
    grant.grant_use = true;
    let mut converted = exact.clone();
    converted.conversion = IntentConversion::AtomicQuote;
    let refused = [fee, extra, grant, converted];
    let mut envelopes = Vec::with_capacity(refused.len());
    for (ts, intent) in (1..).zip(refused.iter()) {
        envelopes.push(offered_envelope(
            &[(&alice.sk, true)],
            ts,
            "Nil",
            1_000,
            3,
            intent,
        ));
    }
    let played = executor
        .execute(&pre, envelopes, block_data(&proposer))
        .await
        .expect("the block executes");
    for entry in &played.gate.entries {
        assert_eq!(entry.verdict, Verdict::Refused(Refusal::InvalidTerms));
        assert!(entry.commitments.is_empty());
    }
    assert_eq!(played.gate.entries.len(), refused.len());
    assert!(played.settlement.charges.is_empty());
    assert!(played.settlement.debits.is_empty());
    assert!(played.settlement.transfers.is_empty());
    let settled = &played.settled_root;
    assert_eq!(balance(&rm, settled, &alice).await, rev(100_000));
    assert_eq!(balance(&rm, settled, &carol).await, rev(100_000));
    let again = executor
        .replay(
            &pre,
            played.processed.clone(),
            &played.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the block replays");
    assert_eq!(again.gate.entries, played.gate.entries);
    assert_eq!(again.settled_root, played.settled_root);

    let control = executor
        .execute(
            &pre,
            vec![offered_envelope(
                &[(&alice.sk, true)],
                9,
                "Nil",
                1_000,
                3,
                &exact,
            )],
            block_data(&proposer),
        )
        .await
        .expect("the control executes");
    assert_eq!(control.gate.admitted(), vec![true]);
}

/// Added by the ca-canary merge of 2026-11-28 (DR-139 item 14; step 7): a client's send fires a
/// join of two owners: the installer's stored join is the continuation's seal (C), and a datum
/// that another owner stored in an earlier block is a data seal (D), as the client's send is. The
/// installer pays its cell and the transfer and trace bytes of the row, and each data region pays
/// one cell at its origin price (F:264, F:265). It binds EachMeasurePaidOnce (control EveryRegion
/// of CommRowAttribution.tla and NativeOwnerRefusal.tla) and ContinuationPaysItsWork (control
/// OwnerOnly of CommRowAttribution.tla). Its shape is lane K3's scratch witness WMaskedJoin of
/// NativeOwnerRefusal.tla, which the repository does not register.
#[tokio::test]
async fn a_join_of_two_owners_with_a_clients_send_charges_each_data_region_one_cell() {
    let (alice, carol, bob, proposer) = (party(), party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 1_000_000), (&carol, 1_000_000), (&bob, 1_000_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let join = r#"for (_ <- @"left" & _ <- @"right") { Nil }"#;
    let mut root = pre;
    for (ts, term, who, price) in [(1, join, &alice, 1), (2, r#"@"left"!(1)"#, &carol, 2)] {
        let played = executor
            .execute(
                &root,
                vec![envelope(term, ts, who, 50_000, price)],
                block_data(&proposer),
            )
            .await
            .expect("the block executes");
        assert!(!played.processed[0].is_failed, "{term}: {}", runs(&played));
        root = played.settled_root.clone();
    }
    let fired = executor
        .execute(
            &root,
            vec![envelope(r#"@"right"!(2)"#, 3, &bob, 50_000, 3)],
            block_data(&proposer),
        )
        .await
        .expect("the client's send executes");
    assert!(!fired.processed[0].is_failed, "{}", runs(&fired));
    let (introduced, moved) = recorded_bytes(&fired.runs[0]);
    let draw = |who: &Party| {
        fired
            .settlement
            .owner_draws
            .iter()
            .find(|row| row.wallet == wallet(who))
            .map(|row| (row.comm_phlo, row.comm_rev, row.byte_phlo))
    };
    assert_eq!(fired.settlement.owner_draws.len(), 2);
    assert_eq!(
        draw(&alice),
        Some((1, U256::ONE, moved)),
        "the join pays its cell and the bytes of the row"
    );
    assert_eq!(
        draw(&carol),
        Some((1, rev(2), 0)),
        "the stored datum pays one cell at its origin price"
    );
    let client = &fired.settlement.charges[0];
    assert_eq!(client.wallet, wallet(&bob));
    assert_eq!(
        (client.comm_phlo, client.byte_phlo),
        (1, introduced),
        "the client's send pays one cell and its own introduction"
    );
    assert!(fired.settlement.is_balanced());
    let again = executor
        .replay(
            &root,
            fired.processed.clone(),
            &fired.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the client's send replays");
    assert_eq!(again.settlement, fired.settlement);
    assert_eq!(again.settled_root, fired.settled_root);
}

/// Added by the ca-canary merge of 2026-11-28 (DR-139 item 14; step 7): a client's send meets the
/// registry's lookup contract, which is genesis code under a Unit seal. The continuation's seal
/// has no units, so the guard fails: the row has no mask, and the client's region pays its cell
/// and the bytes of the row, as before design C+. It binds BytesNeverVanish (control NoGuard of
/// CommRowAttribution.tla and NativeOwnerRefusal.tla). Its shape is lane K3's scratch witnesses
/// WGuardFailsWithUnitC of CommRowAttribution.tla and WUnitContinuation of NativeOwnerRefusal.tla,
/// which the repository does not register.
#[tokio::test]
async fn a_unit_continuation_sets_no_mask_and_keeps_todays_charges() {
    use rholang::rust::interpreter::accounting::authority::is_unit_cost_signature;
    use rholang::rust::interpreter::accounting::native_phlo_rules::NativeAttemptStage;

    let (bob, proposer) = (party(), party());
    let (rm, pre) = shard(&[(&bob, 100_000_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let lookup = r#"new rl(`rho:registry:lookup`), ret in { rl!(`rho:lang:either`, *ret) }"#;
    let played = executor
        .execute(
            &pre,
            vec![envelope(lookup, 1, &bob, 1_000_000, 1)],
            block_data(&proposer),
        )
        .await
        .expect("the lookup executes");
    assert!(!played.processed[0].is_failed, "{}", runs(&played));
    let recorded = recording(&played.runs[0]);
    let call = recorded
        .attempts
        .iter()
        .find(|attempt| {
            matches!(
                (attempt.granted, attempt.occurrence.stage),
                (true, NativeAttemptStage::Comm)
            )
        })
        .expect("the call of the registry is a COMM");
    let regions = &call.observation.authority.regions;
    assert!(
        regions.iter().any(|region| region
            .signature
            .as_ref()
            .is_some_and(is_unit_cost_signature)),
        "the registry's contract runs under a Unit seal: {regions:?}"
    );
    assert!(regions.iter().any(|region| region
        .signature
        .as_ref()
        .and_then(casper::rust::v6::meter::lane_owner)
        .is_some_and(|owner| wallet_channel_id(&owner) == wallet(&bob))));
    assert!(
        call.observation.data_only.is_empty(),
        "the guard fails, so the row has no mask"
    );
    assert!(played.settlement.owner_draws.is_empty());
    let charge = &played.settlement.charges[0];
    assert_eq!(charge.wallet, wallet(&bob));
    assert_eq!(
        charge.comm_phlo + charge.byte_phlo,
        recorded.used,
        "the client pays every measure of its run"
    );
    let again = executor
        .replay(
            &pre,
            played.processed.clone(),
            &played.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the lookup replays");
    assert_eq!(again.settlement, played.settlement);
    assert_eq!(again.settled_root, played.settled_root);
}

/// Added by the ca-canary merge of 2026-11-28 (DR-139 item 14; step 7): decision 85 (F:531).
/// AuthKey's `check` runs in the client's deployment and leaves its receive for the reply to the
/// challenge. That receive is in-deployment residue: it resolves to the client's region (DR-101)
/// and keeps the entropy identity of its occurrence. The client's key contract replies from a
/// body of the client's own origin, so the COMM of the reply has two regions of the client, and the
/// client pays two cells for it. The resolved residue has units, so the guard holds and the row is
/// masked. It binds MembraneIsOneOrigin (control ClientLaneWide of CommRowAttribution.tla) and the
/// lemma `in_deploy_residue_has_units` of SystemResidueSeal.v. Its shape is lane K3's scratch
/// witness WResidueTwoClientCells of CommRowAttribution.tla, which the repository does not
/// register.
#[tokio::test]
async fn a_clients_send_meeting_its_resolved_residue_pays_two_client_cells() {
    let (alice, proposer) = (party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let check = |reply: &str| {
        format!(
            r#"new rl(`rho:registry:lookup`), ret, key, out in {{
                 contract key(@"challenge", retCh) = {{ {reply} }} |
                 rl!(`rho:system:authKey`, *ret) |
                 for (@(_, authKey) <- ret) {{ @authKey!("check", *key, Nil, *out) }}
               }}"#
        )
    };
    let mut played = Vec::with_capacity(2);
    for (ts, reply) in [(1, "Nil"), (2, "retCh!(Nil)")] {
        let one = executor
            .execute(
                &pre,
                vec![envelope(&check(reply), ts, &alice, 1_000_000, 1)],
                block_data(&proposer),
            )
            .await
            .expect("the check executes");
        assert!(!one.processed[0].is_failed, "{reply}: {}", runs(&one));
        assert!(one.settlement.owner_draws.is_empty(), "{reply}");
        assert_eq!(one.settlement.charges[0].wallet, wallet(&alice));
        played.push(one);
    }
    let (silent, replied) = (&played[0], &played[1]);
    assert_eq!(
        replied.settlement.charges[0].comm_phlo,
        silent.settlement.charges[0].comm_phlo + 2,
        "the reply meets the resolved residue in a COMM of two client cells"
    );
    assert_eq!(
        masked_comms(&replied.runs[0]),
        masked_comms(&silent.runs[0]) + 1,
        "the resolved residue satisfies the guard"
    );
    let again = executor
        .replay(
            &pre,
            replied.processed.clone(),
            &replied.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the replied check replays");
    assert_eq!(again.settlement, replied.settlement);
    assert_eq!(again.settled_root, replied.settled_root);
}

// Changed by the ca-canary merge of 2026-12-01 (decision O-3; R-21, DR-145 item 4): the lines on
// Bob's part and on the receive's limit follow DR-145 and the measurement. They were:
// /// (DR-135 item 13). So Alice draws nothing, and Bob's client part keeps Alice's cell with his own
// /// cell and the transfer and trace bytes of the row: Bob pays every measure of his run. The exact
// /// identity of decision 7 (`check_metered_usage`, meter.rs) holds with the price-0 share, and
// /// replay agrees with play. The send's limit is its measured cost, 767 phlo. The receive's limit
// /// is the measured usage of the same receive when the datum has price 2 (test 6(b)), 1,600 phlo,
// /// which is the client part when the data owner's price is 0. The test binds a premise of the
/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 14 (k); step 7): an owner of D at
/// price 0, a premise of the casper tests of the ruling. Alice stores a datum at price 0, and in a
/// later block Bob's receive at price 1 meets it. The datum's seal is a data seal outside the
/// receive's seal, so the row is masked and Alice's region pays one cell at its origin price
/// (F:265). A share at price 0 has no amount, so its usage stays in the caller's part
/// (`priced_usage`, owner_funding.rs), and owner work at price 0 counts against the caller's bound
/// (DR-135 item 13). So Alice draws nothing. Bob's row holds his own cell and every byte of his
/// run, the recorded κ also keeps Alice's cell at price 0, and the used phlo is Bob's row plus that
/// cell (DR-145 item 4). The exact identity of decision 7 (`check_metered_usage`, meter.rs) holds
/// with the price-0 share, and replay agrees with play. The send's limit is its measured cost, 767
/// phlo. The receive's limit is its measured κ, 1,600 phlo: Bob's row of 1,599 phlo and Alice's
/// cell. The test binds a premise of the
/// models (CommRowAttribution.tla, "an owner of D with price 0 stays in the client part"), not a
/// control. Its name is lane K3's (handback-20261128-k3-3.md).
#[tokio::test]
async fn a_price_zero_data_owner_stays_in_the_client_part() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let first = executor
        .execute(
            &pre,
            vec![envelope(r#"@"in"!(5)"#, 1, &alice, 767, 0)],
            block_data(&proposer),
        )
        .await
        .expect("the send executes");
    assert!(!first.processed[0].is_failed, "{}", runs(&first));
    assert_eq!(
        paid(&first, &alice),
        U256::ZERO,
        "a run at price 0 pays nothing"
    );
    let second = executor
        .execute(
            &first.settled_root,
            vec![envelope(r#"for (_ <- @"in") { Nil }"#, 2, &bob, 1_600, 1)],
            block_data(&proposer),
        )
        .await
        .expect("the receive executes");
    assert!(!second.processed[0].is_failed, "{}", runs(&second));
    assert_eq!(
        masked_comms(&second.runs[0]),
        1,
        "the datum is a data region of the row"
    );
    assert!(
        second.settlement.owner_draws.is_empty(),
        "the data owner at price 0 draws nothing"
    );
    let (introduced, moved) = recorded_bytes(&second.runs[0]);
    let client = &second.settlement.charges[0];
    assert_eq!(client.wallet, wallet(&bob));
    // Changed by the ca-canary merge of 2026-12-01 (decision O-3; R-21, DR-145 item 4): Bob's row
    // holds his own cell and every byte of his run, the recorded κ keeps the data owner's cell at
    // price 0, and the used phlo is Bob's row plus that cell. It was:
    // assert_eq!(
    //     (client.comm_phlo, client.byte_phlo),
    //     (2, introduced + moved),
    //     "the client part keeps the data owner's cell with the client's cell and bytes"
    // );
    // assert_eq!(
    //     client.comm_phlo + client.byte_phlo,
    //     recording(&second.runs[0]).used,
    //     "the client pays every measure of its run"
    // );
    assert_eq!(
        (client.comm_phlo, client.byte_phlo),
        (1, introduced + moved),
        "Bob's row holds his own cell and every byte of his run"
    );
    assert_eq!(
        (second.runs[0].comm_phlo, second.runs[0].byte_phlo),
        (2, introduced + moved),
        "the recorded κ keeps the data owner's cell at price 0"
    );
    assert_eq!(
        recording(&second.runs[0]).used,
        client.comm_phlo + client.byte_phlo + 1,
        "the used phlo is Bob's row plus the data owner's cell"
    );
    let root = &second.settled_root;
    assert_eq!(paid(&second, &alice), U256::ZERO);
    assert_eq!(balance(&rm, root, &alice).await, rev(100_000));
    assert_eq!(
        balance(&rm, root, &bob).await,
        minus(rev(100_000), paid(&second, &bob))
    );
    assert!(second.settlement.is_balanced());
    let again = executor
        .replay(
            &first.settled_root,
            second.processed.clone(),
            &second.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the receive replays");
    assert_eq!(again.settlement, second.settlement);
    assert_eq!(again.settled_root, second.settled_root);
}

// Added by the ca-canary merge of 2026-11-30 (R-18; arbitration of 2026-11-30, section 1).
#[tokio::test]
async fn a_kind_give_whose_comm_body_is_a_kind_stack_moves_its_units() {
    use casper::rust::util::rholang::costacc::production_limits;
    use rholang::rust::interpreter::accounting::decode_native_operation_journal;

    let (alice, proposer) = (party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let mint = r#"new k, d(`rho:system:deployerId`) in {
        {% d :: d :: d :: () %}[k] | @"pub"!(bundle0{*k})
    }"#;
    let minted = executor
        .execute(
            &pre,
            vec![envelope(mint, 1, &alice, 10_000, 1)],
            block_data(&proposer),
        )
        .await
        .expect("the mint executes");
    assert!(!minted.processed[0].is_failed, "{}", runs(&minted));
    let kind = TokenKind::from_name(published(&rm, &minted.settled_root, "pub").await)
        .expect("a token kind");
    let give = r#"new slot in {
        for (kind <<- @"pub") { {% slot :: slot :: () %}[kind] } | @"slot"!(*slot)
    }"#;
    let given = executor
        .execute(
            &minted.settled_root,
            vec![envelope(give, 2, &alice, 10_000, 1)],
            block_data(&proposer),
        )
        .await
        .expect("the give executes");
    assert_eq!(given.gate.admitted(), vec![true]);
    assert!(!given.processed[0].is_failed, "{}", runs(&given));
    let settled = &given.settled_root;
    let slot = WalletOwner::Unforgeable(published(&rm, settled, "slot").await);
    let mut decoded = recording(&given.runs[0]);
    let refused_comms: usize = decode_native_operation_journal(
        &given.runs[0].metered.evidence.operations,
        &mut decoded,
        production_limits::offered_funded_v6_recording_limits(),
    )
    .expect("the operation journal of play decodes")
    .iter()
    .map(|row| row.refusals.len())
    .sum();
    assert_eq!(
        (
            kind_balance(&rm, settled, &kind, &alice.owner).await,
            kind_balance(&rm, settled, &kind, &slot).await,
            refused_comms,
        ),
        (rev(1), rev(2), 0),
        "a stack signed with the read-only bundle of a kind transfers from the writer's stack \
         (F:502, D42, r28:676) and opens no region, so its COMM has no A5 transferee and the \
         owner funding refuses none of the COMMs of the run: {}",
        runs(&given)
    );
    let again = executor
        .replay(
            &minted.settled_root,
            given.processed.clone(),
            &given.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the give replays");
    assert_eq!(again.settled_root, given.settled_root);
    assert_eq!(again.settlement, given.settlement);
}

// Added by the ca-canary merge of 2026-11-30 (R-18; arbitration of 2026-11-30, section 1).
#[tokio::test]
async fn a_persistent_minting_contract_mints_when_another_deployer_calls_it() {
    use casper::rust::util::rholang::costacc::production_limits;
    use rholang::rust::interpreter::accounting::decode_native_operation_journal;

    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let install = r#"new k in {
        for (x <= @"mint") { {% x :: () %}[k] } | @"pub"!(bundle0{*k})
    }"#;
    let installed = executor
        .execute(
            &pre,
            vec![envelope(install, 1, &alice, 10_000, 1)],
            block_data(&proposer),
        )
        .await
        .expect("the install executes");
    assert!(!installed.processed[0].is_failed, "{}", runs(&installed));
    let kind = TokenKind::from_name(published(&rm, &installed.settled_root, "pub").await)
        .expect("a token kind");
    let call = r#"new slot in { @"mint"!(*slot) | @"slot"!(*slot) }"#;
    let called = executor
        .execute(
            &installed.settled_root,
            vec![envelope(call, 2, &bob, 10_000, 1)],
            block_data(&proposer),
        )
        .await
        .expect("the call executes");
    assert_eq!(called.gate.admitted(), vec![true]);
    assert!(!called.processed[0].is_failed, "{}", runs(&called));
    let settled = &called.settled_root;
    let slot = WalletOwner::Unforgeable(published(&rm, settled, "slot").await);
    let mut decoded = recording(&called.runs[0]);
    let refused_comms: usize = decode_native_operation_journal(
        &called.runs[0].metered.evidence.operations,
        &mut decoded,
        production_limits::offered_funded_v6_recording_limits(),
    )
    .expect("the operation journal of play decodes")
    .iter()
    .map(|row| row.refusals.len())
    .sum();
    assert_eq!(
        (
            kind_balance(&rm, settled, &kind, &slot).await,
            refused_comms
        ),
        (rev(1), 0),
        "a stack signed with a kind's name mints, and only the holder of the name can write it \
         (F:502, r28:676): the holder's contract mints for any caller, because its COMM has no A5 \
         transferee and the owner funding refuses none of the COMMs of the run: {}",
        runs(&called)
    );
    let again = executor
        .replay(
            &installed.settled_root,
            called.processed.clone(),
            &called.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the call replays");
    assert_eq!(again.settled_root, called.settled_root);
    assert_eq!(again.settlement, called.settlement);
}

// Added by the ca-canary merge of 2026-11-30 (R-19; arbitration of 2026-11-30, section 2).
#[tokio::test]
async fn a_stack_sealed_by_the_owner_of_the_contract_that_runs_it_is_paid_at_the_owners_price() {
    let (alice, mallory, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&mallory, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let contract = r#"new d(`rho:system:deployerId`) in {
        @"aid"!(*d) | for (p <= @"eval") { *p }
    }"#;
    let installed = executor
        .execute(
            &pre,
            vec![envelope(contract, 1, &alice, 10_000, 1)],
            block_data(&proposer),
        )
        .await
        .expect("the contract executes");
    assert!(!installed.processed[0].is_failed, "{}", runs(&installed));
    let root = installed.settled_root.clone();
    let before = balance(&rm, &root, &alice).await;
    let delivery = r#"new slot in {
        for (a <<- @"aid") { @"eval"!({% slot :: slot :: () %}[a]) } | @"slot"!(*slot)
    }"#;
    let mut debits = Vec::with_capacity(2);
    for (ts, price) in [(2, 1), (3, 3)] {
        let played = executor
            .execute(
                &root,
                vec![envelope(delivery, ts, &mallory, 10_000, price)],
                block_data(&proposer),
            )
            .await
            .expect("the delivery executes");
        assert!(
            !played.processed[0].is_failed,
            "Mallory at price {price}: the seal of Alice is checked against the membrane of \
             Alice's contract that runs it, and Alice pays (F:306): {}",
            runs(&played)
        );
        let settled = &played.settled_root;
        assert_eq!(rev_at(&rm, settled, "slot").await, rev(2), "price {price}");
        let drawn_phlo: u64 = played
            .settlement
            .owner_draws
            .iter()
            .filter(|row| row.wallet == wallet(&alice))
            .map(|row| row.comm_phlo + row.byte_phlo)
            .sum();
        let drawn = owner_drawn(&played, &alice.owner);
        assert_eq!(
            drawn,
            rev(drawn_phlo),
            "Alice's region is charged at Alice's price, 1 (F:524), price {price}"
        );
        let debit = minus(before, balance(&rm, settled, &alice).await);
        assert_eq!(debit, plus(rev(2), drawn), "price {price}");
        let again = executor
            .replay(
                &root,
                played.processed.clone(),
                &played.gate.entries,
                block_data(&proposer),
            )
            .await
            .expect("the delivery replays");
        assert_eq!(again.settled_root, played.settled_root, "price {price}");
        assert_eq!(again.settlement, played.settlement, "price {price}");
        debits.push(debit);
    }
    assert_eq!(
        debits[0], debits[1],
        "Alice's REV debit does not depend on Mallory's price (F:524, r28:647)"
    );
}

// Added by the ca-canary merge of 2026-11-30 (R-19; arbitration of 2026-11-30, section 2).
#[tokio::test]
async fn a_sealed_datum_that_another_deployer_runs_is_refused_and_its_owner_pays_its_cell() {
    let (alice, mallory, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&mallory, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let sealed = r#"new d(`rho:system:deployerId`) in { @"sealed"!({% @"ran"!(1) %}[d]) }"#;
    let stored = executor
        .execute(
            &pre,
            vec![envelope(sealed, 1, &alice, 10_000, 1)],
            block_data(&proposer),
        )
        .await
        .expect("the sealed datum executes");
    assert!(!stored.processed[0].is_failed, "{}", runs(&stored));
    let root = stored.settled_root.clone();
    let lift = r#"for (p <- @"sealed") { *p }"#;
    let played = executor
        .execute(
            &root,
            vec![envelope(lift, 2, &mallory, 10_000, 1)],
            block_data(&proposer),
        )
        .await
        .expect("the run of the sealed datum executes");
    let alice_draws: Vec<(u64, u64)> = played
        .settlement
        .owner_draws
        .iter()
        .filter(|row| row.wallet == wallet(&alice))
        .map(|row| (row.comm_phlo, row.byte_phlo))
        .collect();
    assert!(
        played.processed[0].is_failed,
        "a seal of Alice names neither a signer of Mallory's deployment nor a wallet that it \
         holds, so it is refused and not lifted (F:307): {}; Alice's draws {alice_draws:?}",
        runs(&played)
    );
    assert_eq!(
        alice_draws,
        vec![(1, 0)],
        "Alice pays only the cell of her datum (F:265)"
    );
    let again = executor
        .replay(
            &root,
            played.processed.clone(),
            &played.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the run of the sealed datum replays");
    assert_eq!(again.settled_root, played.settled_root);
    assert_eq!(again.settlement, played.settlement);
}

// Added by the ca-canary merge of 2026-11-30 (R-19; arbitration of 2026-11-30, section 2).
#[tokio::test]
async fn a_seal_of_the_sender_that_the_owners_contract_runs_is_refused() {
    let (alice, mallory, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&mallory, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let installed = executor
        .execute(
            &pre,
            vec![envelope(
                r#"for (p <= @"eval") { *p }"#,
                1,
                &alice,
                10_000,
                1,
            )],
            block_data(&proposer),
        )
        .await
        .expect("the contract executes");
    assert!(!installed.processed[0].is_failed, "{}", runs(&installed));
    let root = installed.settled_root.clone();
    let sent = r#"new d(`rho:system:deployerId`) in { @"eval"!({% @"ran"!(1) %}[d]) }"#;
    let played = executor
        .execute(
            &root,
            vec![envelope(sent, 2, &mallory, 10_000, 1)],
            block_data(&proposer),
        )
        .await
        .expect("the delivery executes");
    assert!(
        played.processed[0].is_failed,
        "the seal of Mallory is checked against the membrane of Alice's contract that runs it, \
         not against Mallory's deployment that wrote it, so it is refused (F:204, F:306): {}",
        runs(&played)
    );
    let again = executor
        .replay(
            &root,
            played.processed.clone(),
            &played.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the delivery replays");
    assert_eq!(again.settled_root, played.settled_root);
    assert_eq!(again.settlement, played.settlement);
}

// Added by the ca-canary merge of 2026-11-30 (R-21; arbitration of 2026-11-30, section 3).
#[tokio::test]
async fn a_price_zero_owner_of_a_called_continuation_stays_in_the_callers_bound() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let first = executor
        .execute(
            &pre,
            vec![envelope(
                r#"contract @"svc"(_) = { Nil }"#,
                1,
                &alice,
                10_000,
                0,
            )],
            block_data(&proposer),
        )
        .await
        .expect("the install executes");
    assert!(!first.processed[0].is_failed, "{}", runs(&first));
    assert_eq!(
        paid(&first, &alice),
        U256::ZERO,
        "a run at price 0 pays nothing"
    );
    let second = executor
        .execute(
            &first.settled_root,
            vec![envelope(r#"@"svc"!(0)"#, 2, &bob, 10_000, 1)],
            block_data(&proposer),
        )
        .await
        .expect("the call executes");
    assert!(!second.processed[0].is_failed, "{}", runs(&second));
    assert_eq!(
        masked_comms(&second.runs[0]),
        1,
        "Bob's datum is a data region of the row"
    );
    assert!(
        second.settlement.owner_draws.is_empty(),
        "the owner of the continuation at price 0 draws nothing"
    );
    let (introduced, moved) = recorded_bytes(&second.runs[0]);
    let client = &second.settlement.charges[0];
    assert_eq!(client.wallet, wallet(&bob));
    assert_eq!(
        (client.comm_phlo, client.byte_phlo),
        (1, introduced),
        "Bob's data region pays only its cell, and Bob pays his own introduction (F:265)"
    );
    assert_eq!(
        (second.runs[0].comm_phlo, second.runs[0].byte_phlo),
        (2, introduced + moved),
        "the recorded κ keeps the owner's cell and bytes at price 0 (DR-135 item 13)"
    );
    assert_eq!(
        recording(&second.runs[0]).used,
        client.comm_phlo + client.byte_phlo + 1 + moved,
        "the used phlo is κ, and the owner term of the identity counts only priced shares"
    );
    let root = &second.settled_root;
    assert_eq!(paid(&second, &alice), U256::ZERO);
    assert_eq!(balance(&rm, root, &alice).await, rev(100_000));
    assert_eq!(
        balance(&rm, root, &bob).await,
        minus(rev(100_000), paid(&second, &bob))
    );
    assert!(second.settlement.is_balanced());
    let again = executor
        .replay(
            &first.settled_root,
            second.processed.clone(),
            &second.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the call replays");
    assert_eq!(again.settlement, second.settlement);
    assert_eq!(again.settled_root, second.settled_root);
}

// Added by the ca-canary merge of 2026-11-30 (R-21; arbitration of 2026-11-30, section 3).
#[tokio::test]
async fn the_metered_identity_counts_each_leaf_of_a_priced_owner_beside_a_price_zero_owner() {
    let (alice, carol, dave, bob, proposer) = (party(), party(), party(), party(), party());
    let (rm, pre) = shard(&[
        (&alice, 100_000),
        (&carol, 100_000),
        (&dave, 100_000),
        (&bob, 100_000),
    ])
    .await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let service = format!(
        r#"new d(`rho:system:cosignerId:{}`), c(`rho:system:cosignerId:{}`) in {{
    {{% contract @"joint-svc"(_) = {{ Nil }} %}}[d (*) c]
}}"#,
        index(&alice, &carol, &alice),
        index(&alice, &carol, &carol)
    );
    let installed = executor
        .execute(
            &pre,
            vec![cosigned(
                &service,
                1,
                &alice,
                &carol,
                10_000,
                2,
                &owners(&[&alice, &carol]),
            )],
            block_data(&proposer),
        )
        .await
        .expect("the install executes");
    assert!(!installed.processed[0].is_failed, "{}", runs(&installed));
    let sent = executor
        .execute(
            &installed.settled_root,
            vec![envelope(r#"@"zero-in"!(5)"#, 2, &dave, 10_000, 0)],
            block_data(&proposer),
        )
        .await
        .expect("the send executes");
    assert!(!sent.processed[0].is_failed, "{}", runs(&sent));
    let root = sent.settled_root.clone();
    let both = r#"@"joint-svc"!(0) | for (_ <- @"zero-in") { Nil }"#;
    let played = executor
        .execute(
            &root,
            vec![envelope(both, 3, &bob, 10_000, 1)],
            block_data(&proposer),
        )
        .await
        .expect("the run executes");
    assert!(!played.processed[0].is_failed, "{}", runs(&played));
    let draws = &played.settlement.owner_draws;
    assert!(
        draws.iter().all(|row| row.wallet != wallet(&dave)),
        "the data owner at price 0 draws nothing"
    );
    let leaf = |party: &Party| {
        draws
            .iter()
            .find(|row| row.wallet == wallet(party))
            .map(|row| {
                (
                    row.comm_phlo + row.byte_phlo,
                    plus(row.comm_rev, row.byte_rev),
                )
            })
            .expect("each leaf of the compound owner draws")
    };
    let (first, second) = (leaf(&alice), leaf(&carol));
    assert_eq!(
        first, second,
        "each component of the compound owner pays the whole charge (F:296)"
    );
    assert_eq!(
        first.1,
        rev(2 * first.0),
        "the compound owner pays at its own price, 2 (F:524)"
    );
    let owner_phlo: u64 = draws.iter().map(|row| row.comm_phlo + row.byte_phlo).sum();
    assert_eq!(
        recording(&played.runs[0]).used,
        played.runs[0].comm_phlo + played.runs[0].byte_phlo + owner_phlo,
        "the used phlo is κ plus the priced owner usage with each leaf counted (DR-141 item 1)"
    );
    let again = executor
        .replay(
            &root,
            played.processed.clone(),
            &played.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the run replays");
    assert_eq!(again.settlement, played.settlement);
    assert_eq!(again.settled_root, played.settled_root);
}

// Added by the ca-canary merge of 2026-12-01 (DR-146; A1, Greg's test C, `git show
// 3c5d4fe4c:casper/tests/v6/region_spec.rs | sed -n '1571,1576p;1578,1665p'`, with RT3's three port
// changes: the installer's firing bounds the received term, so a heavy term exhausts the bound, and
// neither the client's limit nor a received seal changes the firing (F:256, F:305, F:365, F:366);
// the install limit of 1,500 is an open mark for the calibration lane S5-C).
#[tokio::test]
async fn the_bound_comes_only_from_the_installers_seal_and_no_received_term_changes_it() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 1_000_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let run = r#"contract @"run"(x) = { *x }"#;
    let first = executor
        .execute(
            &pre,
            // Changed by the ca-canary merge of 2026-12-01 (decision O-3, calibration; the open
            // mark above): the install limit, which is the bound (F:365), is the measured charge
            // of the light call, 1,532 phlo in each of three runs and in lane F305's run. The
            // light call fits it, because a firing is exhausted only above its bound, and the
            // heavy call passes it. It was:
            // vec![envelope(run, 1, &alice, 1_500, 1)],
            vec![envelope(run, 1, &alice, 1_532, 1)],
            block_data(&proposer),
        )
        .await
        .expect("the service installs");
    assert!(!first.processed[0].is_failed, "{}", runs(&first));
    let root = first.settled_root.clone();
    let heavy = |sends: usize| {
        (0..sends)
            .map(|i| format!(r#"@"z"!({i})"#))
            .collect::<Vec<_>>()
            .join(" | ")
    };
    let light = format!(r#"@"run"!({{ {} }})"#, heavy(2));
    let unsealed = format!(r#"@"run"!({{ {} }})"#, heavy(60));
    let sealed = format!(
        r#"new d(`rho:system:deployerId`) in {{ @"run"!({{ {{% {} %}}[d] }}) }}"#,
        heavy(2)
    );
    // Changed by the ca-canary merge of 2026-12-01 (decision O-3, calibration): the bound of the
    // install, as above. It was:
    // let alice_hold = vec![(1_500, wallet(&alice), firing_hold(1_500, 1))];
    let alice_hold = vec![(1_532, wallet(&alice), firing_hold(1_532, 1))];
    let mut outcomes = Vec::with_capacity(5);
    for (ts, (term, limit)) in [
        (&light, 10_000),
        (&light, 900_000),
        (&unsealed, 10_000),
        (&unsealed, 900_000),
        (&sealed, 900_000),
    ]
    .into_iter()
    .enumerate()
    {
        let played = executor
            .execute(
                &root,
                vec![envelope(term, ts as i64 + 2, &bob, limit, 1)],
                block_data(&proposer),
            )
            .await
            .expect("the call executes");
        assert_eq!(
            played.gate.admitted(),
            vec![true],
            "{:?}",
            played.gate.entries[0].verdict
        );
        let z = data_on(&rm, &played.settled_root, "z").await;
        let firings: Vec<(u64, u64, bool)> = played.runs[0]
            .metered
            .firings
            .iter()
            .map(|firing| (firing.bound, firing.charged, firing.exhausted))
            .collect();
        assert_eq!(
            played.processed[0].is_failed,
            ts >= 2,
            "call {ts}: a firing over its bound fails the run; data on z {z}; firings (bound, \
             charged, exhausted) {firings:?}; {}",
            runs(&played)
        );
        let holds = firing_holds(&played.runs[0]);
        assert_eq!(
            holds, alice_hold,
            "call {ts}: the hold is the installer's bound whatever the client sends"
        );
        assert!(
            holds.iter().all(|(_, purse, _)| *purse != wallet(&bob)),
            "call {ts}: a received seal holds nothing"
        );
        outcomes.push((
            z,
            firings.iter().map(|(_, charged, _)| charged).sum::<u64>(),
        ));
    }
    // Added by the ca-canary merge of 2026-12-01 (DR-146; the open mark of S5-C): the data on z and
    // the charged phlo of each call, so that the cost of the light call is measured.
    println!("A1 (data on z, charged) per call: {outcomes:?}");
    assert_eq!(outcomes[0].0, 2, "a light term runs within the bound");
    assert_eq!(
        outcomes[0], outcomes[1],
        "the client's limit does not change the firing"
    );
    // Changed by the ca-canary merge of 2026-12-01 (decision O-3, calibration): the bound of the
    // install, as above. It was:
    // let exhausted = (0, 1_500);
    let exhausted = (0, 1_532);
    assert_eq!(
        outcomes[2], exhausted,
        "a heavy term passes the installer's bound"
    );
    assert_eq!(
        outcomes[3], exhausted,
        "a larger client limit does not raise the bound"
    );
    assert_eq!(
        outcomes[4].0, 0,
        "the run-time check refuses a received seal that the installer did not sign (Decision 112)"
    );
}

// Added by the ca-canary merge of 2026-12-01 (DR-146; A3, the drain: Alice leaves code in a datum and
// Mallory's receive runs it, so the code runs under Mallory's membrane and Alice pays only the cell
// of her datum (F:264, F:265, F:305)).
#[tokio::test]
async fn code_left_in_a_datum_runs_under_its_receivers_membrane_and_its_sender_pays_one_cell() {
    let (alice, mallory, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&mallory, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let left = executor
        .execute(
            &pre,
            vec![envelope(r#"@"code"!(@"pong"!(1))"#, 1, &alice, 10_000, 1)],
            block_data(&proposer),
        )
        .await
        .expect("the datum is stored");
    assert!(!left.processed[0].is_failed, "{}", runs(&left));
    let drained = executor
        .execute(
            &left.settled_root,
            vec![envelope(
                r#"for (p <- @"code") { *p } | for (_ <- @"pong") { @"done"!(1) }"#,
                2,
                &mallory,
                10_000,
                1,
            )],
            block_data(&proposer),
        )
        .await
        .expect("the receive executes");
    assert!(!drained.processed[0].is_failed, "{}", runs(&drained));
    assert_eq!(
        data_on(&rm, &drained.settled_root, "done").await,
        1,
        "the code of Alice runs"
    );
    let alice_rows: Vec<(u64, U256, u64)> = drained
        .settlement
        .owner_draws
        .iter()
        .filter(|row| row.wallet == wallet(&alice))
        .map(|row| (row.comm_phlo, row.comm_rev, row.byte_phlo))
        .collect();
    assert_eq!(
        alice_rows,
        vec![(1, U256::ONE, 0)],
        "(COMM phlo, COMM REV, byte phlo): Alice pays one cell at her price for her datum, and \
         nothing for the run of its code; {}",
        runs(&drained)
    );
}

// Added by the ca-canary merge of 2026-12-01 (DR-146; K2, a guard: received code that the body of a
// price-0 owner runs counts against the caller's limit, so a light term completes and a heavy term
// fails at the caller's signed limit (DR-135 item 13, "Owner work at price 0 still counts against
// the caller's bound"; F:305)).
#[tokio::test]
async fn received_code_in_a_price_zero_owner_body_counts_against_the_callers_limit() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 1_000_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let installed = executor
        .execute(
            &pre,
            vec![envelope(
                r#"contract @"k2-svc"(x) = { *x }"#,
                1,
                &alice,
                900_000,
                0,
            )],
            block_data(&proposer),
        )
        .await
        .expect("the service installs");
    assert!(!installed.processed[0].is_failed, "{}", runs(&installed));
    let root = installed.settled_root.clone();
    let heavy = |sends: usize| {
        (0..sends)
            .map(|i| format!(r#"@"z"!({i})"#))
            .collect::<Vec<_>>()
            .join(" | ")
    };
    let light = executor
        .execute(
            &root,
            vec![envelope(
                &format!(r#"@"k2-svc"!({{ {} }})"#, heavy(2)),
                2,
                &bob,
                10_000,
                1,
            )],
            block_data(&proposer),
        )
        .await
        .expect("the light call executes");
    assert!(!light.processed[0].is_failed, "{}", runs(&light));
    assert_eq!(
        data_on(&rm, &light.settled_root, "z").await,
        2,
        "the light term runs"
    );
    let heavy_call = executor
        .execute(
            &root,
            vec![envelope(
                &format!(r#"@"k2-svc"!({{ {} }})"#, heavy(60)),
                3,
                &bob,
                10_000,
                1,
            )],
            block_data(&proposer),
        )
        .await
        .expect("the heavy call executes");
    assert_eq!(
        (
            heavy_call.processed[0].is_failed,
            heavy_call.runs[0].failure
        ),
        (true, Some(casper::rust::v6::meter::RunFailure::SignedLimit)),
        "the heavy term exhausts the caller's limit: {}",
        runs(&heavy_call)
    );
}
