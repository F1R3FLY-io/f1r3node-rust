//! Added by G3 (DR-135): the network tests of owner funding (G3 plan v3b,
//! §8.2). A stored process runs for its owner, and the owner pays its share
//! at its own signed price. An interaction that an owner cannot pay does not
//! fire, and the run of the client settles without it.
//!
//! Each network test runs three nodes. Node 0 proposes each block, every
//! node processes the block and accepts it, and every node holds the same
//! settlement receipt. The tests check public behavior: the receipt rows and
//! amounts, vault balances, data and continuations at a state root, block
//! validity, and the test records of a node.
//!
//! The module is a child of `offered_funded_api_test`, so it shares that
//! module's fixtures. The helpers of `offered_gateway_slot_api_test` are
//! private to that sibling module. This module therefore builds small
//! helpers of the same form from the shared fixtures.
//!
//! Each party is a key with a funded genesis vault. Every client signs price
//! 2, the price of `owner_direct_offer`. T17 gives its owner price 3.
//!
//! Step S7 added T11, T21, T22 and the check of equal client lanes and owner
//! rooms (G-1). Step S9 added the other network tests. T13 and T23 are not in
//! this module. T13 is a unit test of step S6 (`owner_replay.rs`). T23 is a
//! runtime-level test of step S8 in `offered_batch_runtime_test.rs`, because a
//! test node has no hook that sets the play budget of its proposer.
//!
//! Changed by the ca-canary merge of 2026-11-28 (D.1-D.3, review F5): the suite runs on protocol
//! 6, where an owner pays for the regions that its own seal names and every node fixes one record
//! for each block. It keeps the two network tests whose property no other test checks on a
//! network: racing joins over the data of two owners (T19) and a caller that reserves only its own
//! work (T25). The other tests retire, and the note of each test names the protocol-6 tests and
//! the reducer tests that check its property. The rows of a test are the charge rows and the
//! owner-draw rows of the record's settlement, and the wallets are native wallets.

// Retired by the ca-canary merge of 2026-11-28 (D.3, review F5): imports whose only users retire.
// Restore:
// git show 14b867d52:casper/tests/api/offered_owner_api_test.rs | sed -n '26,27p'
// Retired by the ca-canary merge of 2026-11-28 (D.1-D.3 and deletion-manifest.md section 10; review
// F5): the branch receipt, admission check, direct wallet funding, usage records, grants,
// production limits and vault purses, whose users retire. Restore:
// git show 14b867d52:casper/tests/api/offered_owner_api_test.rs | sed -n '28,38p'
use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use models::rhoapi::Par;
use models::rust::block::state_hash::StateHash;
// Retired by the ca-canary merge of 2026-11-28 (D.3, review F5): imports whose only users retire.
// Restore:
// git show 14b867d52:casper/tests/api/offered_owner_api_test.rs | sed -n '44,46p'
use models::rust::utils::new_gstring_par;
// Retired by the ca-canary merge of 2026-11-28 (D.3, review F5): imports whose only users retire.
// Restore:
// git show 14b867d52:casper/tests/api/offered_owner_api_test.rs | sed -n '48,54p'
// Changed by the ca-canary merge of 2026-11-28 (D.3, review F5): the readers of integers and
// strings retire. It was
// `use rholang::rust::interpreter::rho_type::{RhoBoolean, RhoNumber, RhoString};`.
use rholang::rust::interpreter::rho_type::RhoBoolean;
use rholang::rust::interpreter::util::vault_address::VaultAddress;

use super::*;
// Changed by G3 (DR-135, S11): T25 signs a limit of its own.
// use crate::helper::offered_deploy::{
//     owner_offer_priced, owner_offer_with_lanes, OfferedDeploy, PermittedLane, OFFER_PHLO_LIMIT,
//     TEST_SHARD,
// };
// Changed by the ca-canary merge of 2026-11-28 (D.3, review F5): the builders whose users retire
// leave the import, and the lane builder retires with lane offers. It was:
// git show 14b867d52:casper/tests/api/offered_owner_api_test.rs | sed -n '64,67p'
use crate::helper::offered_deploy::{owner_offer_limited, TEST_SHARD};
use crate::helper::test_node::TestNode;
// Retired by the ca-canary merge of 2026-11-28 (D.3, review F5): imports whose only users retire.
// Restore:
// git show 14b867d52:casper/tests/api/offered_owner_api_test.rs | sed -n '69,69p'

// ── Shared helpers ──────────────────────────────────────────────────────────

/// The price that `owner_direct_offer` signs. Every client of this module
/// signs its offers at this price.
const CLIENT_PRICE: u64 = 2;

// Retired by the ca-canary merge of 2026-11-28 (D.3, review F5): the fee, the purse funds, the
// top-up and the drain bound of the retired tests; the fee retires with the branch vault
// settlement. Restore:
// git show 14b867d52:casper/tests/api/offered_owner_api_test.rs | sed -n '77,98p'

/// The key of a test party. `owner_network` gives each party a funded
/// genesis vault.
fn party(seed: u8) -> (PrivateKey, PublicKey) {
    let secret = PrivateKey::from_bytes(&[seed; 32]);
    let public = Secp256k1.to_public(&secret);
    (secret, public)
}

fn vault_of(key: &(PrivateKey, PublicKey)) -> VaultAddress {
    VaultAddress::from_public_key(&key.1).expect("a public key has a vault address")
}

// Added by the ca-canary merge of 2026-11-28 (D.3, review F5): the wallet id of the native wallet
// of `key`, as the rows of a settlement name it.
fn wallet_of(key: &PublicKey) -> Vec<u8> {
    rholang::rust::interpreter::accounting::rev_stack::wallet_channel_id(
        &rholang::rust::interpreter::accounting::rev_stack::WalletOwner::from_public_key(key)
            .expect("a key names a wallet"),
    )
}

// Retired by the ca-canary merge of 2026-11-28 (D.3, review F5): a test reads the roots of a block
// from its record (`Executed::post_root`). Restore:
// git show 14b867d52:casper/tests/api/offered_owner_api_test.rs | sed -n '112,112p'

/// A three-node network whose genesis funds a vault of each of `parties`
/// (`offered_v6_genesis_with_signers`).
async fn owner_network(parties: &[(PrivateKey, PublicKey)]) -> Vec<TestNode> {
    // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.3; review
    // F5): the genesis helper moved to the genesis builder. It was
    // `let genesis = super::offered_v6_genesis_with_signers(3, parties).await;`.
    let genesis = crate::util::genesis_builder::offered_v6_genesis_with_signers(3, parties).await;
    TestNode::create_network(genesis, 3, None, None, None, None)
        .await
        .expect("a three-node network starts")
}

/// Proposes `offer` alone on node 0, and requires that its run settles as a
/// success. Every node processes the block and fixes the same record, and
/// every node holds the same receipt. Returns the record and the receipt.
// Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 10; review F5):
// the result is the protocol-6 record and receipt of the run
// (`accepted_everywhere_with_one_receipt`), and a success is the outcome `Completed`; the branch
// receipt retires. It was:
// git show 14b867d52:casper/tests/api/offered_owner_api_test.rs | sed -n '123,137p'
async fn settle(nodes: &mut [TestNode], offer: models::casper::DeployDataProto) -> super::Executed {
    let (block, id) = super::offered_block(nodes, 0, offer).await;
    let executed = super::accepted_everywhere_with_one_receipt(nodes, &block, &id).await;
    assert_eq!(
        executed.receipt.outcome,
        EnvelopeOutcome::Completed,
        "the run settles as a success"
    );
    executed
}

// Added by the ca-canary merge of 2026-11-28 (D.1 scope B; window step 5, fix F19): the owner-direct
// offer of `owner_direct_offer`, valid after the highest block of the network instead of block 0
// (v6_network.rs `highest_block_number`).
fn fresh_offer(
    nodes: &[TestNode],
    owner: &(PrivateKey, PublicKey),
    time_stamp: i64,
    term: String,
) -> models::casper::DeployDataProto {
    crate::helper::offered_deploy::owner_offer(
        owner,
        time_stamp,
        term,
        crate::helper::v6_network::highest_block_number(nodes),
        TEST_SHARD.to_string(),
    )
}

/// The data on the public channel `name` at `root`, read on node 0. Every node
/// accepted the block of `root`, so every node holds these data.
async fn data(nodes: &[TestNode], root: &StateHash, name: &str) -> Vec<Par> {
    nodes[0]
        .runtime_manager
        .get_data(
            root.clone(),
            &new_gstring_par(name.to_owned(), Vec::new(), false),
        )
        .await
        .expect("the data at the root are readable")
}

// Retired by the ca-canary merge of 2026-11-28 (D.3, review F5): the integer reader, whose users
// retire. Restore:
// git show 14b867d52:casper/tests/api/offered_owner_api_test.rs | sed -n '152,161p'

/// The booleans on the public channel `name` at `root`.
async fn flags(nodes: &[TestNode], root: &StateHash, name: &str) -> Vec<bool> {
    data(nodes, root, name)
        .await
        .iter()
        .map(|par| RhoBoolean::unapply(par).expect("each datum on the channel is a boolean"))
        .collect()
}

/// The number of continuations that wait on the public channel `name` alone
/// at `root`.
async fn waiting(nodes: &[TestNode], root: &StateHash, name: &str) -> usize {
    nodes[0]
        .runtime_manager
        .get_continuation(root.clone(), vec![new_gstring_par(
            name.to_owned(),
            Vec::new(),
            false,
        )])
        .await
        .expect("the continuations at the root are readable")
        .len()
}

// Retired by the ca-canary merge of 2026-11-28 (D.3, review F5): the helpers of the retired tests:
// the published vault addresses, the purse rows of a receipt, the vault funding by `transferBatch`,
// the drain calibration and the count of the usage records. Restore:
// git show 14b867d52:casper/tests/api/offered_owner_api_test.rs | sed -n '187,466p'

// Retired by the ca-canary merge of 2026-11-28 (D.3, review F5): T5 and T6, an interaction that an
// owner cannot pay, of which
// region_spec::an_unfunded_stored_receive_is_not_a_match_candidate_in_play_or_replay (the engine),
// owner_ledger::comm_refusal_records_position_and_reopens_the_comm_stage and
// body_owner::a_datum_whose_owner_cannot_pay_is_skipped_like_a_pattern_miss (the reducer) check the
// property. On protocol 6 the unsealed service of T5 is paid by the deployment that fires it
// (region_spec::an_unsealed_stored_contract_is_paid_by_the_deployment_that_fires_it), and the purse
// rows, the fee and the drain by vault transfer retire with the branch vault settlement. Restore:
// git show 14b867d52:casper/tests/api/offered_owner_api_test.rs | sed -n '468,656p'

// Retired by the ca-canary merge of 2026-11-28 (D.3, review F5): T7, a fired body that charges its
// owner, of which body_owner::a_fired_body_opens_regions_of_its_owner and
// body_owner::a_client_sender_pays_now_and_as_an_owner_later (the reducer) and
// region_spec::data_sent_to_an_owners_contract_runs_under_the_owners_membrane_and_is_paid_there,
// region_spec::a_region_sealed_in_its_origin_pays_from_its_sealer_for_any_later_runner and
// forms_spec::the_two_party_form_charges_each_surface_and_the_installer_for_its_continuation (the
// engine) check the property. On protocol 6 the unsealed contract of T7 is paid by the deployment
// that fires it (region_spec::an_unsealed_stored_contract_is_paid_by_the_deployment_that_fires_it),
// and the purse rows and the fee retire. Restore:
// git show 14b867d52:casper/tests/api/offered_owner_api_test.rs | sed -n '658,718p'

// Retired by the ca-canary merge of 2026-11-28 (D.3, review F5): T8, the lollipop transferee, of
// which forms_spec::the_lollipop_charges_the_comm_to_s1_and_the_continuation_to_s2 (the engine,
// with cosigned seals) and body_owner::an_unfunded_transferee_refuses_the_comm_and_both_items_stay
// (the reducer) check the property. The seals of T8 name `entry` and `slot`, names that the run
// creates, which the protocol-6 gate refuses
// (region_spec::the_gate_refuses_every_seal_whose_owner_resolves_only_at_run_time), and their vault
// purses retire with the branch vault settlement. Restore:
// git show 14b867d52:casper/tests/api/offered_owner_api_test.rs | sed -n '720,864p'

// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1; review F5):
// T9, a compound owner of names that the run creates, with the lane vaults of those names
// (`fromUnforgeable`, `transferBatch`), which retire with the branch vault settlement; the
// protocol-6 gate refuses a seal by such a name
// (region_spec::the_gate_refuses_every_seal_whose_owner_resolves_only_at_run_time). A protocol-6
// compound is a set of cosigners, whose payment rules
// region_spec::each_component_of_a_compound_pays_the_full_charge,
// region_spec::a_funded_joint_wallet_pays_once_for_its_compound and
// region_spec::the_gate_refuses_a_compound_that_a_component_cannot_cover_or_did_not_sign check.
// Restore:
// sed -n '866,1126p' ~/.claude/plans/ca-merge-d123-pre-apply/casper__tests__api__offered_owner_api_test.rs

// Retired by the ca-canary merge of 2026-11-28 (D.3, review F5): T10, a forgeable owner seal. The
// protocol-6 gate refuses a term whose seal names a signature that the deployment does not hold
// (gate.rs `ForeignSignature`;
// region_spec::the_gate_refuses_a_signed_term_that_names_another_signature), so such a seal never
// draws. The lane offer and the lane vault of T10 retire. Restore:
// git show 14b867d52:casper/tests/api/offered_owner_api_test.rs | sed -n '1107,1193p'

// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.2; review F5):
// T11, the held-capacity guard of the branch settlement (direct_wallet_funding/execution), which
// retires with direct wallet funding. On protocol 6 the gate holds the commitments and the owner
// shares before any run, so moves and draws never overdraw a wallet
// (meter_block_spec::moves_and_draws_never_overdraw_a_wallet); the contract of T11 calls the vault
// method `find`, which retires. Restore:
// git show 14b867d52:casper/tests/api/offered_owner_api_test.rs | sed -n '1195,1304p'

// Retired by the ca-canary merge of 2026-11-28 (D.3, review F5): T12, a peek on owner data, of
// which body_owner::a_peek_records_its_restoration_and_the_journal_folds,
// owner_ledger::peek_comm_reserves_restorations_and_the_restoration_consumes_them and
// body_owner::a_datum_whose_owner_cannot_pay_is_skipped_like_a_pattern_miss (the reducer) and
// meter_block_spec::a_peek_of_a_datum_that_a_system_body_sent_replays_as_played (the engine) check
// the property. On protocol 6 the unsealed data of T12 are paid by the deployment that takes them
// (region_spec::a_datum_stored_in_an_earlier_block_is_paid_for_by_the_deployment_that_takes_it),
// and the drain of T12 calibrates with the branch dry run and fee, which retire. Restore:
// git show 14b867d52:casper/tests/api/offered_owner_api_test.rs | sed -n '1306,1389p'

// Retired by the ca-canary merge of 2026-11-28 (D.3 and the evidence-bearing body; review F5): T17,
// the owner's own price, of which
// forms_spec::the_two_party_form_charges_each_surface_and_the_installer_for_its_continuation (the
// engine: the installer's draw row at its origin price beside a sender at another price),
// body_owner::a_fired_body_opens_regions_of_its_owner and
// region_price::a_region_records_the_price_of_its_creating_context (the reducer) check the
// property. T17 reads the price from the branch cost evidence and fee, which retire. Restore:
// git show 14b867d52:casper/tests/api/offered_owner_api_test.rs | sed -n '1391,1477p'

// Retired by the ca-canary merge of 2026-11-28 (D.3, review F5): T18, a held process in the
// `"map2 <-"` chain of `Either.rho`, of which
// body_owner::a_client_map2_chain_never_charges_the_owner_that_feeds_it,
// body_owner::either_map2_runs_f_for_the_caller_that_passed_it and
// body_owner::a_code_carrying_map2_chain_never_draws_the_feeding_owner (the reducer) and
// offered_funded_api_test::the_leftover_receive_charges_its_caller (the network) check the
// property. The purse rows and the fee of T18 retire with the branch vault settlement. Restore:
// git show 14b867d52:casper/tests/api/offered_owner_api_test.rs | sed -n '1479,1570p'

// ── T19: racing joins over the data of two owners ───────────────────────────

// Added by the ca-canary merge of 2026-11-28 (D.3, review F5): the persistent data of the two
// owners in T19. Each owner seals its datum with its own signature, so a COMM that takes the datum
// draws on that owner.
const RACING_OWNER_DATA: [&str; 2] = [
    r#"new d(`rho:system:deployerId`) in { {% @"race-own-a"!!(1) %}[d] }"#,
    r#"new d(`rho:system:deployerId`) in { {% @"race-own-b"!!(2) %}[d] }"#,
];

/// The racing joins of C in T19. Each owner keeps a persistent datum on its
/// own channel, and C adds a datum on each channel.
const RACING_JOINS: &str = r#"@"race-own-a"!(3) | @"race-own-b"!(4) |
    for (@x <- @"race-own-a" & @y <- @"race-own-b") { @"race-own-out"!(x + y) } |
    for (@x <- @"race-own-a" & @y <- @"race-own-b") { @"race-own-out"!(x * y) }"#;

/// T19 (DR-135 items 5 and 6, DR-132): two owners keep persistent data on two
/// channels, and C runs two racing joins over both channels with data of its
/// own, with 8 seeds. Each block replays on every node with equal receipts
/// and equal outputs. Only C and the two owners pay, and the wallet of each
/// owner falls by exactly its rows.
// Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md sections 3.1 and 10;
// review F5): each owner seals its persistent datum with its own signature, because protocol 6
// bills a datum to the owner that its seal names (`RACING_OWNER_DATA`). Every node fixes one record
// for each block (`settle`), the rows are the charge rows and the owner-draw rows of the record's
// settlement, and the wallets are native wallets. The fee and the purse rows retire with the branch
// vault settlement. It was:
// git show 14b867d52:casper/tests/api/offered_owner_api_test.rs | sed -n '1580,1672p'
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_racing_join_seal_replays_on_every_node() {
    let [first_owner, second_owner, client] = [party(0x60), party(0x64), party(0x65)];
    let mut nodes =
        owner_network(&[first_owner.clone(), second_owner.clone(), client.clone()]).await;
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; window step 5, fix F19): each offer
    // of the test is valid after the highest block (`fresh_offer`), so a later offer does not expire
    // while the records of the earlier offers are fixed. The offers were valid after block 0
    // (`owner_direct_offer`). It was:
    // settle(
    //     &mut nodes,
    //     owner_direct_offer(&first_owner, 1, RACING_OWNER_DATA[0].to_string()),
    // )
    // .await;
    // let stored = settle(
    //     &mut nodes,
    //     owner_direct_offer(&second_owner, 1, RACING_OWNER_DATA[1].to_string()),
    // )
    // .await;
    let offer = fresh_offer(&nodes, &first_owner, 1, RACING_OWNER_DATA[0].to_string());
    settle(&mut nodes, offer).await;
    let offer = fresh_offer(&nodes, &second_owner, 1, RACING_OWNER_DATA[1].to_string());
    let stored = settle(&mut nodes, offer).await;
    let mut root = stored.post_root();
    let owners = [first_owner.1.clone(), second_owner.1.clone()];
    let client_wallet = wallet_of(&client.1);
    let payers = [
        client_wallet.clone(),
        wallet_of(&owners[0]),
        wallet_of(&owners[1]),
    ];
    let out = new_gstring_par("race-own-out".to_string(), Vec::new(), false);
    for seed in 1..=8 {
        let mut balances = Vec::with_capacity(owners.len());
        for owner in &owners {
            balances.push(super::wallet_balance(&nodes, &root, owner).await);
        }
        // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; window step 5, fix F19). It was:
        // let executed = settle(
        //     &mut nodes,
        //     owner_direct_offer(&client, 100 + seed, RACING_JOINS.to_string()),
        // )
        // .await;
        let offer = fresh_offer(&nodes, &client, 100 + seed, RACING_JOINS.to_string());
        let executed = settle(&mut nodes, offer).await;
        root = executed.post_root();
        let draws = executed
            .settlement()
            .owner_draws
            .iter()
            .filter(|row| row.deploy_id == executed.id)
            .collect::<Vec<_>>();
        assert!(
            executed
                .charges()
                .iter()
                .map(|charge| &charge.wallet)
                .chain(draws.iter().map(|row| &row.wallet))
                .all(|wallet| payers.contains(wallet)),
            "seed {seed}: only C and the two owners pay"
        );
        assert!(
            executed
                .charges()
                .iter()
                .any(|charge| charge.wallet == client_wallet),
            "seed {seed}: C pays its own side"
        );
        for (owner, before) in owners.iter().zip(&balances) {
            let wallet = wallet_of(owner);
            let paid = draws
                .iter()
                .filter(|row| row.wallet == wallet)
                .try_fold(U256::ZERO, |sum, row| {
                    sum.checked_add(row.comm_rev)?.checked_add(row.byte_rev)
                })
                .expect("the draw rows are within range");
            assert_eq!(
                super::wallet_balance(&nodes, &root, owner)
                    .await
                    .checked_add(paid),
                Some(*before),
                "seed {seed}: the owner wallet falls by exactly its rows"
            );
        }
        let mut outputs = Vec::with_capacity(nodes.len());
        for node in &nodes {
            outputs.push(
                node.runtime_manager
                    .get_data(root.clone(), &out)
                    .await
                    .expect("each node reads the output channel at the post-state"),
            );
        }
        assert!(
            outputs.windows(2).all(|pair| pair[0] == pair[1]),
            "seed {seed}: every node holds the same output"
        );
    }
}

// Retired by the ca-canary merge of 2026-11-28 (D.3, review F5): T20, a persistent receive of an
// owner without budget, of which owner_ledger::persistent_retry_has_zero_share and
// owner_ledger::total_work_stays_within_the_bound_and_the_owner_budgets (the reducer) and
// meter_block_spec::owners_never_draw_more_than_their_free_share and
// owner_budget_spec::n_budgets_never_pass_the_free_amount (the engine) check the property. The
// drain of T20 calibrates with the branch dry run and fee, which retire. Restore:
// git show 14b867d52:casper/tests/api/offered_owner_api_test.rs | sed -n '1674,1761p'

// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5):
// T21, owner discovery, of which owner_budget_spec::end_check_passes_with_a_full_table,
// owner_budget_spec::pass_with_room_records_no_unlisted_consultation,
// owner_budget_spec::replay_end_check_rejects_an_omitted_consulted_purse and
// owner_budget_spec::an_honest_final_pass_of_a_repeated_join_is_accepted check the property. T21
// counts the passes of the branch offered play by its usage records, which retire with that play.
// Restore:
// sed -n '1784,1884p' ~/.claude/plans/ca-merge-d123-pre-apply/casper__tests__api__offered_owner_api_test.rs

// Retired by the ca-canary merge of 2026-11-28 (D.3 and the evidence-bearing body; review F5): T22,
// a tampered owner table, of which
// meter_block_spec::a_raised_owner_budget_in_the_record_differs_in_replay and
// owner_budget_spec::replay_rejects_a_read_entry_with_a_wrong_budget check the property. T22
// re-encodes the cost evidence of a branch block, which retires with the evidence-bearing body.
// Restore:
// sed -n '1886,1992p' ~/.claude/plans/ca-merge-d123-pre-apply/casper__tests__api__offered_owner_api_test.rs

// Retired by the ca-canary merge of 2026-11-28 (D.3, review F5): T24, an owner-refused
// introduction, of which
// body_owner::an_owner_refused_introduction_stores_nothing_and_the_run_continues and
// owner_ledger::introduction_refused_records_owner_refused_and_a_rejected_row (the reducer) check
// the property. The signed send of T24 names `slot`, a name that the run creates, and the
// protocol-6 gate refuses such a seal
// (region_spec::the_gate_refuses_every_seal_whose_owner_resolves_only_at_run_time); the vault purse
// of `slot` retires with the branch vault settlement. Restore:
// git show 14b867d52:casper/tests/api/offered_owner_api_test.rs | sed -n '1939,1994p'

// ── T25: a caller that reserves only its own work ───────────────────────────

// Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md sections 3.1, 3.2 and 10;
// review F5): T25 runs on protocol 6. The trigger is a contract that its owner seals with its own
// signature, because the gate refuses a seal by a name that the run creates
// (region_spec::the_gate_refuses_every_seal_whose_owner_resolves_only_at_run_time). The caller's
// part is the phlo of its charge row, the sponsor funds the user by a native wallet transfer, and
// the test is named for what it checks. The fee, the lane vaults of `entry` and `slot`, and the
// cost evidence of the block retire. It was:
// git show 14b867d52:casper/tests/api/offered_owner_api_test.rs | sed -n '1996,2143p'
/// The sponsored trigger of T25: a contract that its owner seals with its own
/// signature, so the owner pays for each firing. The body runs four COMMs of
/// its own, stores a datum of 256 bytes, and reports.
fn sponsored_trigger() -> String {
    format!(
        r#"new d(`rho:system:deployerId`) in {{
          {{% contract @"sponsored-trigger"(_) = {{
            new a, b, c, e in {{
              a!(0) | for (_ <- a) {{ Nil }} |
              b!(0) | for (_ <- b) {{ Nil }} |
              c!(0) | for (_ <- c) {{ Nil }} |
              e!(0) | for (_ <- e) {{ Nil }}
            }} |
            @"sponsored-pad"!("{pad}") |
            @"sponsored-ran"!(true)
          }} %}}[d]
        }}"#,
        pad = "x".repeat(256),
    )
}

/// The phlo that T25 adds to the measured part of the caller in the user's
/// limit, so that a few more bytes of the user's own deploy stay within the
/// limit. The owner's work in the body is larger.
const SPONSORED_MARGIN: u64 = 32;

/// T25 (DR-135 item 13): a caller reserves only its own work. An owner seals
/// a persistent trigger with its own signature. A funded caller measures the
/// caller's part of a call: the phlo of its charge row. A fresh user, funded
/// with exactly that part and a margin at the client price, signs that phlo
/// as its limit and calls. The run uses more than the user's limit, the owner
/// pays its share, and every node fixes one record for the block.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_caller_funded_only_for_its_own_work_triggers_a_sponsored_contract() {
    let [installer, sponsor, caller] = [party(0x6d), party(0x6e), party(0x6f)];
    let user = party(0x71);
    let mut nodes = owner_network(&[installer.clone(), sponsor.clone(), caller.clone()]).await;
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; window step 5, fix F19): each offer
    // of the test is valid after the highest block (`fresh_offer`), as in
    // `a_racing_join_seal_replays_on_every_node`. The offers were valid after block 0. It was:
    // let installed = settle(
    //     &mut nodes,
    //     owner_direct_offer(&installer, 1, sponsored_trigger()),
    // )
    // .await;
    let offer = fresh_offer(&nodes, &installer, 1, sponsored_trigger());
    let installed = settle(&mut nodes, offer).await;
    assert_eq!(
        waiting(&nodes, &installed.post_root(), "sponsored-trigger").await,
        1,
        "the install run stores the trigger"
    );
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; window step 5, fix F19). It was:
    // let calibrated = settle(
    //     &mut nodes,
    //     owner_direct_offer(&caller, 3, r#"@"sponsored-trigger"!(1)"#.to_string()),
    // )
    // .await;
    let offer = fresh_offer(
        &nodes,
        &caller,
        3,
        r#"@"sponsored-trigger"!(1)"#.to_string(),
    );
    let calibrated = settle(&mut nodes, offer).await;
    super::assert_owner_row(&nodes, &calibrated, &installer.1).await;
    let caller_charges = calibrated.charges();
    assert_eq!(caller_charges.len(), 1, "the caller has one charge row");
    let limit = caller_charges[0].comm_phlo + caller_charges[0].byte_phlo + SPONSORED_MARGIN;
    let funds = U256::from_u64(CLIENT_PRICE)
        .mul_u64(limit)
        .expect("the user's part is a token amount");
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; window step 5, fix F19). It was:
    // let funded = settle(
    //     &mut nodes,
    //     owner_direct_offer(&sponsor, 2, super::wallet_transfer(&vault_of(&user), funds)),
    // )
    // .await;
    let offer = fresh_offer(
        &nodes,
        &sponsor,
        2,
        super::wallet_transfer(&vault_of(&user), funds),
    );
    let funded = settle(&mut nodes, offer).await;
    assert_eq!(
        super::wallet_balance(&nodes, &funded.post_root(), &user.1).await,
        funds,
        "the sponsor funds exactly the user's part"
    );
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; window step 5, fix F19): the offer
    // is valid after the highest block. The valid-after block was 0. It was:
    // let called = settle(
    //     &mut nodes,
    //     owner_offer_limited(
    //         &user,
    //         3,
    //         r#"@"sponsored-trigger"!(2)"#.to_string(),
    //         0,
    //         TEST_SHARD.to_string(),
    //         limit,
    //     ),
    // )
    // .await;
    let offer = owner_offer_limited(
        &user,
        3,
        r#"@"sponsored-trigger"!(2)"#.to_string(),
        crate::helper::v6_network::highest_block_number(&nodes),
        TEST_SHARD.to_string(),
        limit,
    );
    let called = settle(&mut nodes, offer).await;
    let root = called.post_root();
    assert_eq!(
        flags(&nodes, &root, "sponsored-ran").await,
        vec![true, true],
        "both calls run the body"
    );
    let user_charges = called.charges();
    assert_eq!(user_charges.len(), 1, "the user has one charge row");
    assert_eq!(
        user_charges[0].wallet,
        wallet_of(&user.1),
        "the user pays its own part"
    );
    let user_phlo = user_charges[0].comm_phlo + user_charges[0].byte_phlo;
    assert!(
        user_phlo <= limit,
        "the user's part {user_phlo} fits its limit {limit}"
    );
    let owner_phlo = called
        .settlement()
        .owner_draws
        .iter()
        .filter(|row| row.deploy_id == called.id)
        .map(|row| row.comm_phlo + row.byte_phlo)
        .sum::<u64>();
    assert!(
        user_phlo + owner_phlo > limit,
        "the run uses {}, more than the user's limit {limit}",
        user_phlo + owner_phlo
    );
    super::assert_owner_row(&nodes, &called, &installer.1).await;
    assert_eq!(
        super::wallet_balance(&nodes, &root, &user.1)
            .await
            .checked_add(called.rev_spent()),
        Some(funds),
        "the user's wallet pays the user's row"
    );
}

// Retired by the ca-canary merge of 2026-11-28 (D.3 and deletion-manifest.md section 10; review
// F5): G-1, the branch admission check at R0 (`check_on`): the client lanes that the sources of an
// offer permit, and the owner room, the receipt rows that the payer leaves free. Lane offers and
// the receipt chain retire. On protocol 6 the replay recomputes the gate
// (gate_spec::the_replay_recomputes_a_refusal_of_the_intent) and stores the seals that play stores
// (meter_block_spec::play_and_replay_store_the_same_filled_seal). Restore:
// git show 14b867d52:casper/tests/api/offered_owner_api_test.rs | sed -n '2145,2275p'
