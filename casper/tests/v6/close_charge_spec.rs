use std::sync::Arc;

use casper::rust::genesis::contracts::vault::Vault;
use casper::rust::genesis::genesis::Genesis;
// Added by the ca-canary merge of 2026-11-28 (D.1, scope D; review decision F2): the block report
// tests.
use casper::rust::reporting_casper::ReportingRuntime;
use casper::rust::util::construct_deploy;
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use casper::rust::v6::backend::ExecutionBackend;
use casper::rust::v6::block_record::{BlockRecord, EnvelopeOutcome};
use casper::rust::v6::executor::BlockExecutor;
use casper::rust::v6::genesis_wallets::read_wallet_balance;
use casper::rust::v6::record::{ExecutionRecord, VoidReason};
use casper::rust::v6::resource_policy::PROTOCOL_V6;
use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use models::rust::block::state_hash::StateHash;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 4, plan E.1): a body entry is
// an ordered v6.1 envelope, and amounts are U256. The replaced line was
// `BlockMessage, Body, F1r3flyState, Header, ProcessedDeploy,`.
use models::rust::casper::protocol::casper_message::{
    BlockMessage, Body, F1r3flyState, Header, ProcessedDeploy, ProcessedUserDeploy,
};
use models::rust::casper::protocol::offered_processed_deploy::OfferedProcessedDeploy;
use prost::bytes::Bytes;
use rholang::rust::interpreter::accounting::rev_stack::compute::compute_wallet_owner;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port)
use rholang::rust::interpreter::accounting::rev_stack::delegation::delegation_owner;
use rholang::rust::interpreter::accounting::rev_stack::WalletOwner;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port)
use rholang::rust::interpreter::rho_type::{RhoBoolean, RhoString, RhoTuple2};
use rholang::rust::interpreter::util::vault_address::VaultAddress;
// Added by the ca-canary merge of 2026-11-28 (D.1, scope D; review decision F2): the store of the
// block report tests.
use rspace_plus_plus::rspace::rspace::RSpaceStore;
use shared::rust::u256::U256;

use crate::helper::offered_deploy::offered_v6_shard_policy;
use crate::util::genesis_builder::GenesisBuilder;
// Changed by the ca-canary merge of 2026-11-28 (D.1, scope D; review decision F2): the shard opens
// its store, which the block report tests share. It was
// `use crate::util::rholang::resources::mk_runtime_manager;`.
use crate::util::rholang::resources::{
    generate_scope_id, mk_runtime_manager_at, mk_test_rnode_store_manager_shared,
};

const FUNDS: u64 = 20_000_000;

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

async fn shard(funded: &[&Party]) -> (Arc<RuntimeManager>, StateHash) {
    shard_at_floor(funded, 1).await
}

// Changed by the ca-canary merge of 2026-11-28 (D.1, scope D; review decision F2): the shard is
// built by `reporting_shard_at_floor`, which also gives the RSpace store of the shard. It was:
// git show 3c5d4fe4c:casper/tests/v6/close_charge_spec.rs | sed -n '47,52p'
async fn shard_at_floor(funded: &[&Party], floor: i64) -> (Arc<RuntimeManager>, StateHash) {
    let (rm, genesis, _) = reporting_shard_at_floor(funded, floor).await;
    (rm, genesis)
}

// Added by the ca-canary merge of 2026-11-28 (D.1, scope D; review decision F2): a shard and the
// RSpace store of its runtime manager, which a reporting runtime opens as the block report does
// (`RhoReporterCasper::trace_v6`).
async fn reporting_shard_at_floor(
    funded: &[&Party],
    floor: i64,
) -> (Arc<RuntimeManager>, StateHash, RSpaceStore) {
    let mut kvm = mk_test_rnode_store_manager_shared(generate_scope_id());
    let store = kvm
        .r_space_stores()
        .await
        .expect("the RSpace stores of the shard open");
    let rm = mk_runtime_manager_at(&mut *kvm, Some(Genesis::default_mergeable_tags_arc())).await;
    let (_, _, mut genesis) = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
    genesis.version = PROTOCOL_V6;
    genesis.proof_of_stake.epoch_length = 1;
    genesis.proof_of_stake.quarantine_length = 10;
    genesis.proof_of_stake.min_phlo_price =
        shared::rust::token_amount::TokenAmount::new((floor).into()).unwrap();
    genesis.vaults = funded
        .iter()
        .map(|p| Vault {
            vault_address: VaultAddress::from_public_key(&p.pk).unwrap(),
            initial_balance: shared::rust::token_amount::TokenAmount::new((FUNDS as u128).into())
                .unwrap(),
        })
        .collect();
    let block =
        Genesis::create_genesis_block_with_policy(&rm, &genesis, Some(&offered_v6_shard_policy()))
            .await
            .unwrap();
    // Changed by the ca-canary merge of 2026-11-28 (D.1, scope D; review decision F2): the RSpace
    // store of the shard returns with it. It was
    // `(Arc::new(rm), block.body.state.post_state_hash.clone())`.
    (
        Arc::new(rm),
        block.body.state.post_state_hash.clone(),
        store,
    )
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, plan E.1): the body entry is an
// ordered v6.1 envelope with the same signed limit and price. It was:
// fn envelope(term: &str, ts: i64, who: &Party) -> ProcessedDeploy {
//     envelope_limited(term, ts, who, 200_000)
// }
//
// fn envelope_limited(term: &str, ts: i64, who: &Party, limit: i64) -> ProcessedDeploy {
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
fn envelope(term: &str, ts: i64, who: &Party) -> ProcessedUserDeploy {
    envelope_limited(term, ts, who, 200_000)
}

fn envelope_limited(term: &str, ts: i64, who: &Party, limit: u64) -> ProcessedUserDeploy {
    ProcessedUserDeploy::Offered(
        OfferedProcessedDeploy::ordered(super::v6_envelope(&who.sk, ts, term, limit, 1))
            .expect("an ordered body entry"),
    )
}

fn block(number: i64, deploys: Vec<ProcessedUserDeploy>, proposer: &Party) -> BlockMessage {
    BlockMessage {
        block_hash: Bytes::from(format!("v6-close-charge-{number}").into_bytes()),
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

async fn run_record(
    executor: &BlockExecutor,
    root: &StateHash,
    block: &BlockMessage,
) -> BlockRecord {
    let record = executor
        .execute(root, block)
        .await
        .expect("the block executes");
    for entry in record.executed() {
        assert_eq!(entry.outcome, EnvelopeOutcome::Completed);
    }
    let replayed = executor
        .replay(&record, block)
        .await
        .expect("the block replays");
    assert_eq!(&replayed, record.post_root());
    record
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): balances and close amounts are
// U256 amounts. The replaced lines were
// `async fn balance(rm: &RuntimeManager, root: &StateHash, owner: &WalletOwner) -> u64 {`,
// `proposer: u64,` and `compute: u64,`.
async fn balance(rm: &RuntimeManager, root: &StateHash, owner: &WalletOwner) -> U256 {
    read_wallet_balance(rm, root, owner).await.unwrap()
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

struct Close {
    proposer: U256,
    compute: U256,
}

async fn close(
    rm: &RuntimeManager,
    pre: &StateHash,
    record: &BlockRecord,
    proposer: &Party,
) -> Close {
    let settlement = record.settlement().unwrap();
    let post = record.post_root();
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the arithmetic is checked.
    // The replaced lines were:
    // balance(rm, pre, &proposer.owner).await + settlement.proposer_credit;
    // balance(rm, pre, &compute_wallet_owner()).await + settlement.compute_credit;
    // proposer: proposer_after_settlement - balance(rm, post, &proposer.owner).await,
    // compute: balance(rm, post, &compute_wallet_owner()).await - compute_after_settlement,
    let proposer_after_settlement = plus(
        balance(rm, pre, &proposer.owner).await,
        settlement.proposer_credit,
    );
    let compute_after_settlement = plus(
        balance(rm, pre, &compute_wallet_owner()).await,
        settlement.compute_credit,
    );
    Close {
        proposer: minus(
            proposer_after_settlement,
            balance(rm, post, &proposer.owner).await,
        ),
        compute: minus(
            balance(rm, post, &compute_wallet_owner()).await,
            compute_after_settlement,
        ),
    }
}

fn bond_term(continuation: &str) -> String {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): PoS takes a
    // BigInt stake. The registration line of the template was:
    //                for (@(true, receipt) <- bonded) {{ @PoS!("bond", receipt, 1000, *registered, *handleCh) }} |
    format!(
        r#"new rb(`rho:rev:bond`), deployerId(`rho:system:deployerId`), rl(`rho:registry:lookup`), posCh,
               bonded, registered, handleCh in {{
             rl!(`rho:system:pos`, *posCh) |
             for (@(_, PoS) <- posCh) {{
               rb!("bond", (*deployerId, 1000), *bonded) |
               for (@(true, receipt) <- bonded) {{ @PoS!("bond", receipt, 1000n, *registered, *handleCh) }} |
               for (@r <- registered) {{ @"registered"!(r) }} |
               for (@h <- handleCh) {{ @"handle"!(h) | {continuation} }}
             }}
           }}"#
    )
}

fn charging(rm: &Arc<RuntimeManager>, _root: &StateHash) -> BlockExecutor {
    BlockExecutor::new(rm.clone(), 2)
}

// Added by the ca-canary merge of 2026-11-25 (part 4b; C2-2 option α, case2-arbitration-record.md):
// the charge in phlo that the close of `record` records for the continuations of `installer` that
// it fires. Under option α the close checks each charge of an owner alone against the owner's close
// hold and draws nothing (F:448, D119: "The close is recorded, not charged"). So the installer's
// wallet ends at its pre-state balance, less `moved`, the REV that the installer's run moves out,
// less the settlement's debit, plus `credited`, the REV that the close pays into it. Block tag 22
// keeps each firing of the installer: its payer is the installer's wallet, its bound is `bound`,
// the signed phloLimit of the installer's envelope, which an unsealed continuation inherits (F:365,
// F:366), and its charge is the summed priced usage of its accepted steps (B2). A charge that the
// hold cannot cover exhausts its firing, so no firing is exhausted when each charge passes the
// check against the hold. The hold (`CloseHolds::hold`) is the installer's close room when the
// Decision 49 scan of the block lists the wallet, and else the free REV of the wallet at the
// pre-state, its balance less the block's commitments on it (`BlockPurses::free`). The room is the
// free REV less the owner draws on the wallet and the REV that the kept runs move out of it. No
// owner draw falls on the wallet, so the free REV less `moved` is at most the hold, and the summed
// charge at the envelope's phlo price 1 is within it. The close does not fail, so the close refused
// no stack payment or mint (C2-7). Replay compares the close's firings with tag 22
// (`BlockExecutor::replay`).
async fn recorded_close_charge(
    rm: &RuntimeManager,
    pre: &StateHash,
    record: &BlockRecord,
    installer: &Party,
    moved: U256,
    credited: U256,
    bound: u64,
) -> u64 {
    assert!(
        record.void_reason().is_none(),
        "the close does not fail: {:?}",
        record.void_reason()
    );
    let wallet =
        rholang::rust::interpreter::accounting::rev_stack::wallet_channel_id(&installer.owner);
    let settlement = record.settlement().expect("the block settles");
    assert!(
        settlement
            .owner_draws
            .iter()
            .all(|row| row.wallet != wallet),
        "no owner draw falls on the installer's wallet"
    );
    let pre_balance = balance(rm, pre, &installer.owner).await;
    let debit = settlement
        .debits
        .get(&wallet)
        .copied()
        .unwrap_or(U256::ZERO);
    assert_eq!(
        balance(rm, record.post_root(), &installer.owner).await,
        plus(minus(minus(pre_balance, moved), debit), credited),
        "the close draws nothing from the installer"
    );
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
            firing.bound, bound,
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
    let committed = record
        .gate()
        .iter()
        .flat_map(|entry| entry.commitments.iter())
        .filter(|commitment| commitment.wallet == wallet)
        .fold(U256::ZERO, |sum, commitment| plus(sum, commitment.amount));
    let floor = minus(minus(pre_balance, committed), moved);
    assert!(
        rev(charged) <= floor,
        "the recorded charge {charged} is within the installer's close hold, which is at least \
         {floor}"
    );
    charged
}

#[tokio::test]
async fn the_close_cost_is_recorded_and_nobody_is_charged_for_it() {
    let (alice, proposer, other) = (party(), party(), party());
    let (rm, genesis) = shard(&[&alice, &proposer, &other]).await;
    let executor = charging(&rm, &genesis);

    let record = run_record(&executor, &genesis, &block(1, vec![], &proposer)).await;
    let charged = close(&rm, &genesis, &record, &proposer).await;
    assert!(record.close_phlo() > 0, "the close's PoS code is metered");
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the close amounts are U256.
    // The replaced lines were `assert_eq!(charged.proposer, 0, "the proposer is not charged");`,
    // `charged.compute, 0,` and
    // `assert_eq!(close(&rm, &genesis, &by_other, &other).await.proposer, 0);`.
    assert_eq!(charged.proposer, U256::ZERO, "the proposer is not charged");
    assert_eq!(
        charged.compute,
        U256::ZERO,
        "the compute wallet gets nothing from the close"
    );

    let by_other = run_record(&executor, &genesis, &block(1, vec![], &other)).await;
    assert_eq!(by_other.close_phlo(), record.close_phlo());
    assert_eq!(
        close(&rm, &genesis, &by_other, &other).await.proposer,
        U256::ZERO
    );
}

#[tokio::test]
async fn the_close_cost_is_phlo_and_does_not_follow_the_shard_floor() {
    let proposer = party();
    let (rm1, genesis1) = shard_at_floor(&[&proposer], 1).await;
    let (rm3, genesis3) = shard_at_floor(&[&proposer], 3).await;
    let at1 = run_record(
        &charging(&rm1, &genesis1),
        &genesis1,
        &block(1, vec![], &proposer),
    )
    .await;
    let at3 = run_record(
        &charging(&rm3, &genesis3),
        &genesis3,
        &block(1, vec![], &proposer),
    )
    .await;
    assert_eq!(at1.close_phlo(), at3.close_phlo());
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced line was
    // `assert_eq!(close(&rm3, &genesis3, &at3, &proposer).await.proposer, 0);`.
    assert_eq!(
        close(&rm3, &genesis3, &at3, &proposer).await.proposer,
        U256::ZERO
    );
}

#[tokio::test]
async fn a_record_with_another_close_cost_does_not_replay() {
    let (alice, proposer) = (party(), party());
    let (rm, genesis) = shard(&[&alice, &proposer]).await;
    let executor = charging(&rm, &genesis);
    let b = block(
        1,
        vec![envelope("new x in { x!(1) }", 1, &alice)],
        &proposer,
    );
    let record = run_record(&executor, &genesis, &b).await;
    for kappa in [0, record.close_phlo() - 1, record.close_phlo() + 1] {
        let forged = BlockRecord::decode(&record.encode())
            .unwrap()
            .with_close_phlo(kappa);
        let refused = executor.replay(&forged, &b).await.unwrap_err().to_string();
        assert!(refused.contains("the close's cost"), "{refused}");
    }
}

#[tokio::test]
async fn a_continuation_fired_in_the_close_charges_its_installer() {
    let (alice, proposer) = (party(), party());
    let (rm, genesis) = shard(&[&alice, &proposer]).await;
    let executor = charging(&rm, &genesis);
    let heavy = "new y in { y!(1) | for (_ <- y) { new z in { z!(2) | for (_ <- z) { Nil } } } }";

    let light = run_record(
        &executor,
        &genesis,
        &block(1, vec![envelope(&bond_term("Nil"), 1, &alice)], &proposer),
    )
    .await;
    let loaded = run_record(
        &executor,
        &genesis,
        &block(1, vec![envelope(&bond_term(heavy), 1, &alice)], &proposer),
    )
    .await;

    let light_close = close(&rm, &genesis, &light, &proposer).await;
    let loaded_close = close(&rm, &genesis, &loaded, &proposer).await;
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the close amounts are U256,
    // and the arithmetic is checked. The replaced lines were
    // `assert_eq!((light_close.proposer, loaded_close.proposer), (0, 0));` and
    // `let installer_pays = |close: &Close| close.compute - close.proposer;`.
    assert_eq!(
        (light_close.proposer, loaded_close.proposer),
        (U256::ZERO, U256::ZERO)
    );
    // Changed by the ca-canary merge of 2026-11-25 (part 4b; C2-2 option α,
    // case2-arbitration-record.md C2-2): the close checks each charge of the installer alone
    // against the installer's close hold and draws nothing (F:448, D119: "The close is recorded,
    // not charged"), so the compute wallet gets no credit beyond the settlement, and the installer
    // pays for the continuation in the close's record, not in REV: block tag 22 keeps the firings
    // of the continuation with their charges (B2), and the heavier continuation has the larger
    // recorded charge (`recorded_close_charge`). Each block replays to the post-state of play
    // (`run_record`). The lines were:
    // let installer_pays = |close: &Close| minus(close.compute, close.proposer);
    // assert!(installer_pays(&loaded_close) > installer_pays(&light_close));
    // let light_left = balance(&rm, light.post_root(), &alice.owner).await;
    // let loaded_left = balance(&rm, loaded.post_root(), &alice.owner).await;
    // assert!(
    //     loaded_left < light_left,
    //     "the installer pays more for the heavier continuation"
    // );
    assert_eq!(
        (light_close.compute, loaded_close.compute),
        (U256::ZERO, U256::ZERO),
        "the close credits the compute wallet nothing beyond the settlement"
    );
    let light_charge = recorded_close_charge(
        &rm,
        &genesis,
        &light,
        &alice,
        rev(1_000),
        U256::ZERO,
        200_000,
    )
    .await;
    let loaded_charge = recorded_close_charge(
        &rm,
        &genesis,
        &loaded,
        &alice,
        rev(1_000),
        U256::ZERO,
        200_000,
    )
    .await;
    assert!(
        loaded_charge > light_charge,
        "the installer's recorded charge is larger for the heavier continuation: {loaded_charge} \
         against {light_charge}"
    );
}

#[tokio::test]
async fn genesis_charges_nobody() {
    let (alice, bob) = (party(), party());
    let (rm, genesis) = shard(&[&alice, &bob]).await;
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced lines were:
    // assert_eq!(balance(&rm, &genesis, &compute_wallet_owner()).await, 0);
    // assert_eq!(balance(&rm, &genesis, &alice.owner).await, FUNDS);
    // assert_eq!(balance(&rm, &genesis, &bob.owner).await, FUNDS);
    assert_eq!(
        balance(&rm, &genesis, &compute_wallet_owner()).await,
        U256::ZERO
    );
    assert_eq!(balance(&rm, &genesis, &alice.owner).await, rev(FUNDS));
    assert_eq!(balance(&rm, &genesis, &bob.owner).await, rev(FUNDS));
}

#[tokio::test]
async fn no_deployment_makes_the_close_fail() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, genesis) = shard(&[&alice, &bob, &proposer]).await;
    let executor = charging(&rm, &genesis);
    let endless = r#"contract @"spin"(@n) = { @"spin"!(n + 1) } | @"spin"!(0)"#;
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the junk also calls
    // delegate, undelegate and completeUndelegate with junk arguments, and registers a valid
    // delegation receipt with an Int amount (lane J design section 6.3). It was:
    // let junk = r#"new rl(`rho:registry:lookup`), posCh, ret in {
    //     rl!(`rho:system:pos`, *posCh) |
    //     for (@(_, PoS) <- posCh) {
    //       @PoS!("bond", "junk", -5, *ret, *ret) |
    //       @PoS!("withdraw", Nil, *ret) |
    //       @PoS!("closeBlock", Nil, *ret) |
    //       @PoS!("slash", Nil, Nil, *ret) |
    //       @PoS!("noSuchMethod")
    //     }
    //   }"#;
    let junk = format!(
        r#"new rb(`rho:rev:bond`), d(`rho:system:deployerId`), rl(`rho:registry:lookup`), posCh, ret, deposited in {{
        rl!(`rho:system:pos`, *posCh) |
        for (@(_, PoS) <- posCh) {{
          @PoS!("bond", "junk", -5, *ret, *ret) |
          @PoS!("withdraw", Nil, *ret) |
          @PoS!("closeBlock", Nil, *ret) |
          @PoS!("slash", Nil, Nil, *ret) |
          @PoS!("noSuchMethod") |
          @PoS!("delegate", "junk", Nil, -5, *ret) |
          @PoS!("undelegate", Nil, Nil, -5, *ret) |
          @PoS!("completeUndelegate", Nil, Nil, *ret) |
          rb!("delegate", (*d, "{v}".hexToBytes(), 100), *deposited) |
          for (@(true, receipt) <- deposited) {{ @PoS!("delegate", receipt, "{v}".hexToBytes(), 100, *ret) }}
        }}
      }}"#,
        v = hex::encode(&bob.pk.bytes)
    );
    let b = block(
        1,
        vec![
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4): the envelope limit is
            // a u64. The replaced line was
            // `envelope_limited(&bond_term(endless), 1, &alice, (FUNDS - 120_000) as i64),`.
            envelope_limited(&bond_term(endless), 1, &alice, FUNDS - 120_000),
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the junk
            // term is formatted. It was:
            // envelope(junk, 2, &bob),
            envelope(&junk, 2, &bob),
        ],
        &proposer,
    );
    let record = executor
        .execute(&genesis, &b)
        .await
        .expect("the close runs to completion");
    assert!(!record.system_deploys().is_empty());
    let replayed = executor
        .replay(&record, &b)
        .await
        .expect("the block replays");
    assert_eq!(&replayed, record.post_root());
    let left = balance(&rm, record.post_root(), &alice.owner).await;
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced line was
    // `left < FUNDS,`.
    assert!(
        left < rev(FUNDS),
        "the installer pays for the work that the close fired"
    );
}

#[tokio::test]
async fn substitution_into_a_continuation_fired_in_the_close_is_not_charged_to_the_proposer() {
    let (alice, proposer) = (party(), party());
    let (rm, genesis) = shard(&[&alice, &proposer]).await;
    let executor = charging(&rm, &genesis);
    let wide =
        r#"@"wide"!([h, h, h, h, h, h, h, h, h, h, h, h, h, h, h, h, h, h, h, h, h, h, h, h])"#;
    let thin = r#"@"wide"!(Nil)"#;
    let mut closes = Vec::new();
    // Added by the ca-canary merge of 2026-11-25 (part 4b; C2-2 option α): the charge that each
    // close records for the installer.
    let mut charges = Vec::with_capacity(2);
    for continuation in [thin, wide] {
        let term = bond_term(continuation);
        let record = run_record(
            &executor,
            &genesis,
            &block(1, vec![envelope(&term, 1, &alice)], &proposer),
        )
        .await;
        closes.push(close(&rm, &genesis, &record, &proposer).await);
        // Added by the ca-canary merge of 2026-11-25 (part 4b; C2-2 option α).
        charges.push(
            recorded_close_charge(
                &rm,
                &genesis,
                &record,
                &alice,
                rev(1_000),
                U256::ZERO,
                200_000,
            )
            .await,
        );
    }
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the close amounts are U256,
    // and the arithmetic is checked. The replaced lines were
    // `let installer = |c: &Close| c.compute - c.proposer;` and `(0, 0),`.
    // Changed by the ca-canary merge of 2026-11-25 (part 4b; C2-2 option α,
    // case2-arbitration-record.md C2-2): the close checks each charge of the installer alone
    // against the installer's close hold and draws nothing (F:448, D119: "The close is recorded,
    // not charged"), so the compute wallet gets no credit beyond the settlement, and the installer
    // pays for the wider body in the close's record: block tag 22 keeps the firings of the
    // continuation with their charges (B2), and the wider body has the larger recorded charge
    // (`recorded_close_charge`). Each block replays to the post-state of play (`run_record`). The
    // lines were:
    // let installer = |c: &Close| minus(c.compute, c.proposer);
    // assert!(
    //     installer(&closes[1]) > installer(&closes[0]),
    //     "the installer pays for the wider body"
    // );
    assert_eq!(
        (closes[0].compute, closes[1].compute),
        (U256::ZERO, U256::ZERO),
        "the close credits the compute wallet nothing beyond the settlement"
    );
    assert!(
        charges[1] > charges[0],
        "the installer's recorded charge is larger for the wider body: {charges:?}"
    );
    assert_eq!(
        (closes[0].proposer, closes[1].proposer),
        (U256::ZERO, U256::ZERO),
        "the proposer is not charged for the close"
    );
}

struct OneSlash;

impl casper::rust::v6::slash::SlashSource for OneSlash {
    fn slashes(
        &self,
        _block: &BlockMessage,
    ) -> Result<Vec<casper::rust::v6::slash::SlashRecord>, casper::rust::errors::CasperError> {
        Ok(vec![casper::rust::v6::slash::SlashRecord {
            evidence: [7; 32],
            offender: Bytes::from_static(b"V2"),
        }])
    }
}

async fn void_replays(
    executor: &BlockExecutor,
    pre: &StateHash,
    b: &BlockMessage,
    reason: VoidReason,
) -> BlockRecord {
    let record = executor
        .execute(pre, b)
        .await
        .expect("a void block executes");
    assert_eq!(record.void_reason(), Some(reason));
    assert_eq!(record.post_root(), pre);
    if reason != VoidReason::CloseFailed {
        for entry in record.executed() {
            assert_eq!(entry.outcome, EnvelopeOutcome::Voided);
        }
    }
    let replayed = executor
        .replay(&record, b)
        .await
        .expect("the void record replays");
    assert_eq!(&replayed, pre);
    record
}

#[tokio::test]
async fn a_proposer_with_no_funds_closes_its_block_and_reason_a_stays_reserved() {
    let (alice, proposer) = (party(), party());
    let (rm, genesis) = shard(&[&alice]).await;
    let executor = charging(&rm, &genesis);
    let b = block(1, vec![envelope(&bond_term("Nil"), 1, &alice)], &proposer);
    let record = run_record(&executor, &genesis, &b).await;
    assert_eq!(record.void_reason(), None);
    assert!(record.close_phlo() > 0);
    assert_eq!(
        balance(&rm, record.post_root(), &proposer.owner).await,
        record.settlement().unwrap().proposer_credit
    );
    assert!(VoidReason::from_tag(casper::rust::v6::record::RESERVED_CLOSE_UNCOVERED).is_err());
}

#[tokio::test]
async fn a_block_with_slash_records_is_void_for_reason_b() {
    let (alice, proposer) = (party(), party());
    let (rm, genesis) = shard(&[&alice, &proposer]).await;
    let executor = charging(&rm, &genesis).with_slash_source(Arc::new(OneSlash));
    let b = block(1, vec![envelope(&bond_term("Nil"), 1, &alice)], &proposer);
    void_replays(&executor, &genesis, &b, VoidReason::SlashRecords).await;
}

#[tokio::test]
async fn a_block_with_terms_the_gate_cannot_read_is_void_for_reason_c() {
    let (alice, proposer) = (party(), party());
    let (rm, genesis) = shard(&[&alice, &proposer]).await;
    let executor = charging(&rm, &genesis);
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, note 30695 item 3): a
    // protocol-6 body carries v6.1 envelopes, and the gate reads a body deploy only as one, so a
    // legacy body deploy is the term that the gate cannot read. The replaced lines were
    // `let mut unreadable = envelope("Nil", 2, &alice);` and
    // `unreadable.deploy.pk = PublicKey::from_bytes(&[1, 2, 3]);`.
    let unreadable = ProcessedUserDeploy::Legacy(ProcessedDeploy::empty(
        construct_deploy::source_deploy(
            "Nil".to_string(),
            2,
            Some(200_000),
            Some(1.into()),
            Some(alice.sk.clone()),
            None,
            Some("root".to_string()),
        )
        .expect("a legacy deploy signs"),
    ));
    let b = block(
        1,
        vec![envelope(&bond_term("Nil"), 1, &alice), unreadable],
        &proposer,
    );
    void_replays(&executor, &genesis, &b, VoidReason::UnreadableTerms).await;
}

#[tokio::test]
async fn a_block_whose_close_fails_is_void_for_reason_d_and_replay_runs_the_close() {
    let proposer = party();
    let (rm, _) = shard(&[&proposer]).await;
    let empty = RuntimeManager::empty_state_hash_fixed();
    let executor = BlockExecutor::new(rm.clone(), 2);
    let b = block(1, vec![], &proposer);
    let record = void_replays(&executor, &empty, &b, VoidReason::CloseFailed).await;
    assert_eq!(record.system_deploys().len(), 1);
}

// Added by the ca-canary merge of 2026-11-28 (D.1, scope D; review decision F2): the record replay
// of a block report, in the steps of `RhoReporterCasper::trace_v6`. The executor replays the runs
// of `record`. A reporting runtime on the shard's store replays the system deploys of the close
// from the settled root with the gate of the close, as a report does: it takes no consensus permit
// and saves no mergeable channels. The executor then checks the replayed close against the record.
// The result is the number of system deploy reports and the reported post-state, or `None` for a
// record that ran no entries.
async fn reported(
    store: &RSpaceStore,
    executor: &BlockExecutor,
    record: &BlockRecord,
    b: &BlockMessage,
) -> Result<Option<(usize, StateHash)>, casper::rust::errors::CasperError> {
    let loggers = b.body.deploys.iter().map(|_| None).collect();
    let Some(runs) = executor
        .report_runs(record, b, &casper::rust::v6::record::Prior::new(), loggers)
        .await?
    else {
        return Ok(None);
    };
    let space = ReportingRuntime::create_reporting_rspace(store.clone())
        .expect("a reporting space opens on the shard's store");
    let mut system_processes =
        vec![rholang::rust::interpreter::accounting::rev_stack::native::rev_wallet_definition()];
    let mut runtime = ReportingRuntime::create_reporting_runtime(
        space,
        Genesis::default_mergeable_tags_arc(),
        &mut system_processes,
        rholang::rust::interpreter::external_services::ExternalServices::noop(),
    )
    .await
    .expect("a reporting runtime starts");
    let (reports, replayed_close) = runtime
        .replay_close_gated(
            &runs.settled_root,
            &rholang::rust::interpreter::system_processes::BlockData::from_block(b),
            record.system_deploys(),
            &runs.gate,
        )
        .await
        .expect("the system deploys report their events");
    let post_root = executor.report_close(record, runs, replayed_close).await?;
    Ok(Some((reports.len(), post_root)))
}

// Added by the ca-canary merge of 2026-11-28 (D.1, scope D; review decision F2): the run of the
// block leaves a continuation that the close fires, and the close charges the firing against the
// installer's close hold. The report of the block replays the close with the close order and the
// close holds of the record, as consensus replay does. It reaches the record's post-state, with one
// report for each system deploy. A record with another close cost does not report.
#[tokio::test]
async fn a_report_replays_a_close_that_charges_a_close_hold_to_the_record_post_state() {
    let (alice, proposer) = (party(), party());
    let (rm, genesis, store) = reporting_shard_at_floor(&[&alice, &proposer], 1).await;
    let executor = charging(&rm, &genesis);
    let heavy = "new y in { y!(1) | for (_ <- y) { new z in { z!(2) | for (_ <- z) { Nil } } } }";
    let b = block(1, vec![envelope(&bond_term(heavy), 1, &alice)], &proposer);
    let record = run_record(&executor, &genesis, &b).await;
    assert!(
        !record.close_firings().is_empty(),
        "premise: the close fires the installer's continuation"
    );
    assert_eq!(
        reported(&store, &executor, &record, &b)
            .await
            .expect("the block reports"),
        Some((record.system_deploys().len(), record.post_root().clone()))
    );
    let forged = BlockRecord::decode(&record.encode())
        .expect("the record decodes")
        .with_close_phlo(record.close_phlo() + 1);
    let refused = reported(&store, &executor, &forged, &b)
        .await
        .expect_err("a record with another close cost does not report")
        .to_string();
    assert!(refused.contains("the close's cost"), "{refused}");
}

// Added by the ca-canary merge of 2026-11-28 (D.1, scope D; review decision F2): a record that is
// void because its close failed (reason d) holds the runs of its entries. So its report replays the
// runs and then the failed close, which reports its events, and reaches the record's post-state,
// which is the pre-state. Only a record that is void before its runs (reasons b and c) reports no
// runs.
#[tokio::test]
async fn a_close_failed_record_reports_its_runs_and_its_failed_close() {
    let (alice, proposer) = (party(), party());
    let (rm, _, store) = reporting_shard_at_floor(&[&alice, &proposer], 1).await;
    let empty = RuntimeManager::empty_state_hash_fixed();
    let executor = BlockExecutor::new(rm.clone(), 2);
    let b = block(1, vec![envelope("Nil", 1, &alice)], &proposer);
    let record = void_replays(&executor, &empty, &b, VoidReason::CloseFailed).await;
    assert_eq!(
        reported(&store, &executor, &record, &b)
            .await
            .expect("the void record reports"),
        Some((record.system_deploys().len(), empty))
    );
}

#[tokio::test]
async fn a_valid_block_with_a_void_record_is_rejected() {
    let (alice, proposer) = (party(), party());
    let (rm, genesis) = shard(&[&alice, &proposer]).await;
    let executor = charging(&rm, &genesis);
    let b = block(1, vec![envelope(&bond_term("Nil"), 1, &alice)], &proposer);
    let normal = run_record(&executor, &genesis, &b).await;
    for reason in [VoidReason::SlashRecords, VoidReason::UnreadableTerms] {
        let forged = BlockRecord::voided(
            b.block_hash.clone(),
            genesis.clone(),
            normal.envelope_ids(),
            reason,
        );
        assert!(
            executor.replay(&forged, &b).await.is_err(),
            "reason ({})",
            reason.label()
        );
    }
    let forged = BlockRecord::decode(&normal.encode())
        .unwrap()
        .with_failed_close();
    let refused = executor.replay(&forged, &b).await.unwrap_err().to_string();
    assert!(refused.contains("the close runs"), "{refused}");
}

#[tokio::test]
async fn an_envelope_with_a_prior_status_is_refused_at_no_charge_and_replay_needs_the_same_prior() {
    use casper::rust::v6::gate::{Refusal, Verdict};
    use casper::rust::v6::record::{Prior, PriorStatus};
    let (alice, proposer) = (party(), party());
    let (rm, genesis) = shard(&[&alice, &proposer]).await;
    let executor = BlockExecutor::new(rm.clone(), 2);
    let first = envelope(&bond_term("Nil"), 1, &alice);
    let second = envelope("Nil", 2, &alice);
    for (status, refusal) in [
        (PriorStatus::Included, Refusal::AlreadyIncluded),
        (PriorStatus::Discarded, Refusal::Discarded),
    ] {
        let b = block(2, vec![first.clone(), second.clone()], &proposer);
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4): a prior status is keyed by
        // the DeployIdV6 of the envelope. The replaced line was
        // `let prior = Prior::from([(first.deploy.sig.clone(), status)]);`.
        let first_id = models::rust::deploy_id::DeployIdV6::try_from(first.identity_bytes())
            .expect("an ordered entry has a DeployIdV6");
        let prior = Prior::from([(first_id, status)]);
        let record = executor.execute_after(&genesis, &b, &prior).await.unwrap();
        assert_eq!(record.gate()[0].verdict, Verdict::Refused(refusal));
        assert_eq!(record.gate()[0].delta, 0);
        assert_eq!(record.executed()[0].outcome, EnvelopeOutcome::NotRun);
        assert!(record.gate()[1].admitted());
        assert_eq!(
            executor.replay_after(&record, &b, &prior).await.unwrap(),
            *record.post_root()
        );
        assert!(executor
            .replay_after(&record, &b, &Prior::new())
            .await
            .is_err());
    }
}

#[tokio::test]
async fn a_failed_close_is_part_of_the_trace_and_replay_checks_it() {
    use models::rust::casper::protocol::casper_message::ProcessedSystemDeploy;
    let proposer = party();
    let (rm, _) = shard(&[&proposer]).await;
    let empty = RuntimeManager::empty_state_hash_fixed();
    let executor = BlockExecutor::new(rm.clone(), 2);
    let b = block(1, vec![], &proposer);
    let record = executor.execute(&empty, &b).await.unwrap();
    assert_eq!(record.void_reason(), Some(VoidReason::CloseFailed));
    let [ProcessedSystemDeploy::Failed {
        event_list,
        error_msg,
    }] = record.system_deploys()
    else {
        panic!("a (d) record carries its failed close");
    };
    assert!(error_msg.starts_with("close failed: "), "{error_msg}");
    assert!(BlockRecord::decode(&record.encode()).is_ok());
    let forged = |failed: ProcessedSystemDeploy| {
        let mut proto = record.clone();
        proto = BlockRecord::new(
            proto.target().clone(),
            proto.pre_root().clone(),
            proto.mid_root().clone(),
            proto.pre_root().clone(),
            proto.entries().to_vec(),
            vec![failed],
        )
        .unwrap()
        .with_gate(proto.gate().to_vec())
        .unwrap()
        .with_settlement(record.settlement().cloned().unwrap())
        .with_failed_close();
        proto
    };
    assert_eq!(
        executor
            .replay(&forged(record.system_deploys()[0].clone()), &b)
            .await
            .unwrap(),
        empty,
        "the unaltered trace replays"
    );
    let other_failure = forged(ProcessedSystemDeploy::Failed {
        event_list: event_list.clone(),
        error_msg: "close failed: something else".to_string(),
    });
    assert!(executor.replay(&other_failure, &b).await.is_err());
}

#[tokio::test]
async fn a_deployment_twice_in_one_block_runs_only_its_first_copy() {
    use casper::rust::v6::gate::{Refusal, Verdict};
    let (alice, proposer) = (party(), party());
    let (rm, genesis) = shard(&[&alice, &proposer]).await;
    let executor = BlockExecutor::new(rm.clone(), 2);
    let once = envelope("Nil", 1, &alice);
    let b = block(
        1,
        vec![once.clone(), envelope("Nil", 2, &alice), once],
        &proposer,
    );
    let record = executor.execute(&genesis, &b).await.unwrap();
    assert!(record.gate()[0].admitted());
    assert!(record.gate()[1].admitted());
    assert_eq!(
        record.gate()[2].verdict,
        Verdict::Refused(Refusal::AlreadyIncluded)
    );
    assert_eq!(record.executed()[2].outcome, EnvelopeOutcome::NotRun);
    assert_eq!(
        executor.replay(&record, &b).await.unwrap(),
        *record.post_root()
    );
}

#[tokio::test]
async fn a_d_record_whose_traced_close_succeeds_is_rejected() {
    use models::rust::casper::protocol::casper_message::ProcessedSystemDeploy;
    let (alice, proposer) = (party(), party());
    let (rm, genesis) = shard(&[&alice, &proposer]).await;
    let executor = BlockExecutor::new(rm.clone(), 2);
    let b = block(1, vec![envelope("Nil", 1, &alice)], &proposer);
    let normal = run_record(&executor, &genesis, &b).await;
    let [ProcessedSystemDeploy::Succeeded { event_list, .. }] = normal.system_deploys() else {
        panic!("a normal record carries its close");
    };
    let forged = BlockRecord::new(
        normal.target().clone(),
        normal.pre_root().clone(),
        normal.mid_root().clone(),
        normal.pre_root().clone(),
        normal.entries().to_vec(),
        vec![ProcessedSystemDeploy::Failed {
            event_list: event_list.clone(),
            error_msg: "close failed: Unable to consume results of system deploy".to_string(),
        }],
    )
    .unwrap()
    .with_gate(normal.gate().to_vec())
    .unwrap()
    .with_settlement(normal.settlement().cloned().unwrap())
    .with_failed_close();
    assert!(BlockRecord::decode(&forged.encode()).is_ok());
    assert!(executor.replay(&forged, &b).await.is_err());
}

#[tokio::test]
async fn an_honest_d_record_replays_under_one_two_and_four_workers() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, _) = shard(&[&alice, &bob, &proposer]).await;
    let empty = RuntimeManager::empty_state_hash_fixed();
    let b = block(
        1,
        vec![
            envelope("Nil", 1, &alice),
            envelope("Nil", 2, &bob),
            envelope("Nil", 3, &alice),
        ],
        &proposer,
    );
    let mut records = Vec::new();
    for workers in [1, 2, 4] {
        let record = BlockExecutor::new(rm.clone(), workers)
            .execute(&empty, &b)
            .await
            .unwrap();
        assert_eq!(
            record.void_reason(),
            Some(VoidReason::CloseFailed),
            "{workers} workers"
        );
        records.push(record);
    }
    for record in &records {
        assert_eq!(
            record, &records[0],
            "the record does not depend on the workers"
        );
        for workers in [1, 2, 4] {
            let replayed = BlockExecutor::new(rm.clone(), workers)
                .replay(record, &b)
                .await;
            assert_eq!(replayed.unwrap(), empty, "{workers} workers");
        }
    }
}

// Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G5): the commented test
// `replay_recomputes_the_cost_of_each_firing_and_rejects_a_changed_one`, which checked forged
// surface charges; Greg's surface record is not adopted, so the test has no subject. Restore:
// sed -n '1082,1147p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__tests__v6__close_charge_spec.rs

// Changed by the ca-canary merge of 2026-11-30 (F-1; FX-20 D1): step 6 gives a firing its declared
// bound at run time, so this test runs again. Its replay checks that an accepted (d) close replays
// with the close cost 0 that its record carries. The ca-canary merge of 2026-11-25 (DR-140 item 10;
// step 5, ruling O1(b)) had commented it out until step 6.
#[tokio::test]
async fn a_firing_set_off_by_the_close_over_its_bound_fails_the_close_and_the_void_record_replays()
{
    let (alice, proposer) = (party(), party());
    let (rm, genesis) = shard(&[&alice, &proposer]).await;
    let executor = charging(&rm, &genesis);
    let mut doubling = r#"@"w"!(s18)"#.to_string();
    for i in (0..18).rev() {
        doubling = format!("match s{i} ++ s{i} {{ s{} => {{ {doubling} }} }}", i + 1);
    }
    let doubling = format!(r#"match "aaaaaaaa" {{ s0 => {{ {doubling} }} }}"#);
    let b = block(
        1,
        vec![envelope_limited(&bond_term(&doubling), 1, &alice, 200_000)],
        &proposer,
    );
    let record = void_replays(&executor, &genesis, &b, VoidReason::CloseFailed).await;
    assert_eq!(record.executed()[0].outcome, EnvelopeOutcome::Completed);
    assert_eq!(record.close_phlo(), 0);
    let failure = match record.system_deploys() {
        [models::rust::casper::protocol::casper_message::ProcessedSystemDeploy::Failed {
            error_msg,
            ..
        }] => error_msg.clone(),
        other => panic!("one failed close is traced: {other:?}"),
    };
    assert!(failure.contains("FiringExhausted"), "{failure}");
    for workers in [1, 2, 4] {
        let replayed = BlockExecutor::new(rm.clone(), workers)
            .replay(&record, &b)
            .await;
        assert_eq!(replayed.unwrap(), genesis, "{workers} workers");
    }
}

// Added by the ca-canary merge of 2026-11-30 (F-1; FX-20 D1): the block of the test above, with
// its report. The record is void for reason (d) with close cost 0. The report replays the failed
// close with that close cost, as consensus replay does, and reaches the record's post-state, which
// is the pre-state.
#[tokio::test]
async fn a_firing_set_off_by_the_close_over_its_bound_fails_the_close_and_the_void_record_reports()
{
    let (alice, proposer) = (party(), party());
    let (rm, genesis, store) = reporting_shard_at_floor(&[&alice, &proposer], 1).await;
    let executor = charging(&rm, &genesis);
    let mut doubling = r#"@"w"!(s18)"#.to_string();
    for i in (0..18).rev() {
        doubling = format!("match s{i} ++ s{i} {{ s{} => {{ {doubling} }} }}", i + 1);
    }
    let doubling = format!(r#"match "aaaaaaaa" {{ s0 => {{ {doubling} }} }}"#);
    let b = block(
        1,
        vec![envelope_limited(&bond_term(&doubling), 1, &alice, 200_000)],
        &proposer,
    );
    let record = executor
        .execute(&genesis, &b)
        .await
        .expect("the block executes");
    assert_eq!(record.void_reason(), Some(VoidReason::CloseFailed));
    assert_eq!(record.close_phlo(), 0);
    assert_eq!(
        reported(&store, &executor, &record, &b)
            .await
            .expect("the void record reports"),
        Some((record.system_deploys().len(), genesis))
    );
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): plays a block, checks
// that each envelope completed and that the close did not void, and keeps the replay for later
// (lane J design section 6.3, D-f (f)).
async fn play_closed(
    executor: &BlockExecutor,
    root: &StateHash,
    block: &BlockMessage,
) -> BlockRecord {
    let record = executor
        .execute(root, block)
        .await
        .expect("the block executes");
    for entry in record.executed() {
        assert_eq!(entry.outcome, EnvelopeOutcome::Completed);
    }
    assert!(
        record.void_reason().is_none(),
        "block {}: {:?}",
        block.body.state.block_number,
        record.void_reason()
    );
    record
}

async fn stashed(rm: &RuntimeManager, root: &StateHash, name: &str) -> Vec<(bool, Option<String>)> {
    rm.get_data(root.clone(), &RhoString::create_par(name.to_string()))
        .await
        .expect("the data of a public channel")
        .iter()
        .map(|par| {
            let (ok, why) = RhoTuple2::unapply(par).expect("an (ok, value) reply");
            (
                RhoBoolean::unapply(&ok).expect("a boolean"),
                RhoString::unapply(&why),
            )
        })
        .collect()
}

const REFUSED_IN_THE_CLOSE: &str = "a delegation deposit is refused while the block closes";

fn delegate_in_the_close(validator: &PublicKey, amount: &str, stash: &str) -> String {
    format!(
        r#"new depositCh in {{
             rb!("delegate", (*deployerId, "{}".hexToBytes(), {amount}n), *depositCh) |
             for (@r <- depositCh) {{ @"{stash}"!(r) }}
           }}"#,
        hex::encode(&validator.bytes)
    )
}

fn delegation_term(validator: &PublicKey, amount: u64) -> String {
    format!(
        r#"new rb(`rho:rev:bond`), d(`rho:system:deployerId`), rl(`rho:registry:lookup`), posCh, deposited, registered in {{
             rl!(`rho:system:pos`, *posCh) |
             for (@(_, PoS) <- posCh) {{
               rb!("delegate", (*d, "{v}".hexToBytes(), {amount}n), *deposited) |
               for (@(true, receipt) <- deposited) {{
                 @PoS!("delegate", receipt, "{v}".hexToBytes(), {amount}n, *registered)
               }} |
               for (@r <- registered) {{ @"delegated"!(r) }}
             }}
           }}"#,
        v = hex::encode(&validator.bytes)
    )
}

fn undelegation_term(validator: &PublicKey, amount: u64) -> String {
    format!(
        r#"new rb(`rho:rev:bond`), d(`rho:system:deployerId`), rl(`rho:registry:lookup`), posCh, handleCh, out in {{
             rb!("delegatorHandle", *d, *handleCh) |
             for (@(true, handle) <- handleCh) {{
               rl!(`rho:system:pos`, *posCh) |
               for (@(_, PoS) <- posCh) {{
                 @PoS!("undelegate", handle, "{}".hexToBytes(), {amount}n, *out) |
                 for (@r <- out) {{ @"undelegated"!(r) }}
               }}
             }}
           }}"#,
        hex::encode(&validator.bytes)
    )
}

fn completion_and_bond_term(validator: &PublicKey, continuation: &str) -> String {
    format!(
        r#"new rb(`rho:rev:bond`), deployerId(`rho:system:deployerId`), rl(`rho:registry:lookup`), posCh,
               delegatorHandleCh, completed, bonded, registered, handleCh in {{
             rl!(`rho:system:pos`, *posCh) |
             for (@(_, PoS) <- posCh) {{
               rb!("delegatorHandle", *deployerId, *delegatorHandleCh) |
               for (@(true, delegatorHandle) <- delegatorHandleCh) {{
                 @PoS!("completeUndelegate", delegatorHandle, "{}".hexToBytes(), *completed) |
                 for (@c <- completed) {{
                   @"completed"!(c) |
                   rb!("bond", (*deployerId, 1000), *bonded) |
                   for (@(true, receipt) <- bonded) {{ @PoS!("bond", receipt, 1000n, *registered, *handleCh) }} |
                   for (@r <- registered) {{ @"registered"!(r) }} |
                   for (@h <- handleCh) {{ @"handle"!(h) | {continuation} }}
                 }}
               }}
             }}
           }}"#,
        hex::encode(&validator.bytes)
    )
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): code that the close
// fires cannot deposit into a delegation escrow, so the close draw of its installer is never short
// (lane J design sections 4.4 and 6.3, D-f (d) and (f)). The second half repeats the refusal in the
// close that pays a completed undelegation into the installer's wallet (step 3 of the close).
#[tokio::test]
async fn a_delegation_deposit_fired_in_the_close_is_refused_and_no_close_draw_is_short() {
    let (alice, carol, proposer) = (party(), party(), party());
    let (rm, genesis) = shard(&[&alice, &carol, &proposer]).await;
    let executor = charging(&rm, &genesis);
    let mut played = Vec::with_capacity(4);

    let refusal = delegate_in_the_close(&carol.pk, &FUNDS.to_string(), "carol-in-close");
    let first = block(
        1,
        vec![envelope_limited(&bond_term(&refusal), 1, &carol, 1_000_000)],
        &proposer,
    );
    let record = play_closed(&executor, &genesis, &first).await;
    let root = record.post_root().clone();
    assert_eq!(stashed(&rm, &root, "carol-in-close").await, vec![(
        false,
        Some(REFUSED_IN_THE_CLOSE.to_string())
    )]);
    assert_eq!(
        balance(
            &rm,
            &root,
            &delegation_owner(&carol.pk.bytes, &carol.pk.bytes)
        )
        .await,
        U256::ZERO
    );
    let first_close = close(&rm, &genesis, &record, &proposer).await;
    assert_eq!(first_close.proposer, U256::ZERO);
    // Changed by the ca-canary merge of 2026-11-25 (part 4b; C2-2 option α,
    // case2-arbitration-record.md C2-2): the close checks each charge of the installer alone
    // against the installer's close hold and draws nothing (F:448, D119: "The close is recorded,
    // not charged"), so no close draw exists that the refused deposit could make short. Block tag
    // 22 keeps the firings of the installer's continuation, within the hold
    // (`recorded_close_charge`). The assertion was:
    // assert!(
    //     first_close.compute > U256::ZERO,
    //     "the installer paid its close draw"
    // );
    assert_eq!(
        first_close.compute,
        U256::ZERO,
        "the close credits the compute wallet nothing beyond the settlement"
    );
    recorded_close_charge(
        &rm,
        &genesis,
        &record,
        &carol,
        rev(1_000),
        U256::ZERO,
        1_000_000,
    )
    .await;
    played.push((record, first));

    let second = block(
        2,
        vec![envelope_limited(
            &delegation_term(&carol.pk, 300),
            2,
            &alice,
            1_000_000,
        )],
        &proposer,
    );
    let record = play_closed(&executor, &root, &second).await;
    let after_delegation = record.post_root().clone();
    assert_eq!(stashed(&rm, &after_delegation, "delegated").await, vec![(
        true, None
    )]);
    assert_eq!(
        balance(
            &rm,
            &after_delegation,
            &delegation_owner(&alice.pk.bytes, &carol.pk.bytes)
        )
        .await,
        rev(300)
    );
    played.push((record, second));

    let third = block(
        3,
        vec![envelope_limited(
            &undelegation_term(&carol.pk, 300),
            3,
            &alice,
            1_000_000,
        )],
        &proposer,
    );
    let record = play_closed(&executor, &after_delegation, &third).await;
    let after_undelegation = record.post_root().clone();
    assert_eq!(
        stashed(&rm, &after_undelegation, "undelegated").await,
        vec![(true, None)]
    );
    played.push((record, third));

    let before_payment = balance(&rm, &after_undelegation, &alice.owner).await;
    let over_balance = plus(before_payment, rev(100)).to_string();
    let refusal = delegate_in_the_close(&alice.pk, &over_balance, "alice-in-close");
    let fourth = block(
        4,
        vec![envelope_limited(
            &completion_and_bond_term(&carol.pk, &refusal),
            4,
            &alice,
            1_000_000,
        )],
        &proposer,
    );
    let record = play_closed(&executor, &after_undelegation, &fourth).await;
    let paid = record.post_root().clone();
    assert_eq!(stashed(&rm, &paid, "completed").await, vec![(true, None)]);
    assert_eq!(
        balance(
            &rm,
            &paid,
            &delegation_owner(&alice.pk.bytes, &carol.pk.bytes)
        )
        .await,
        U256::ZERO,
        "step 3 of the close paid the completed undelegation"
    );
    assert_eq!(stashed(&rm, &paid, "alice-in-close").await, vec![(
        false,
        Some(REFUSED_IN_THE_CLOSE.to_string())
    )]);
    assert_eq!(
        balance(
            &rm,
            &paid,
            &delegation_owner(&alice.pk.bytes, &alice.pk.bytes)
        )
        .await,
        U256::ZERO
    );
    let fourth_close = close(&rm, &after_undelegation, &record, &proposer).await;
    assert_eq!(fourth_close.proposer, U256::ZERO);
    // Changed by the ca-canary merge of 2026-11-25 (part 4b; C2-2 option α,
    // case2-arbitration-record.md C2-2): the close checks each charge of the installer alone
    // against the installer's close hold and draws nothing (F:448, D119: "The close is recorded,
    // not charged"), so no close draw exists that the refused deposit could make short. The close
    // pays the completed undelegation of 300 into the installer's wallet (step 3), and block tag 22
    // keeps the firings of the installer's continuation, within the hold
    // (`recorded_close_charge`). The assertion was:
    // assert!(
    //     fourth_close.compute > U256::ZERO,
    //     "the installer paid its close draw"
    // );
    assert_eq!(
        fourth_close.compute,
        U256::ZERO,
        "the close credits the compute wallet nothing beyond the settlement"
    );
    recorded_close_charge(
        &rm,
        &after_undelegation,
        &record,
        &alice,
        rev(1_000),
        rev(300),
        1_000_000,
    )
    .await;
    played.push((record, fourth));

    for (record, block) in &played {
        assert_eq!(
            &executor
                .replay(record, block)
                .await
                .expect("the block replays"),
            record.post_root()
        );
    }
}
