use casper::rust::genesis::contracts::vault::Vault;
use casper::rust::genesis::genesis::Genesis;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, plan E.1): a gate input comes from
// a v6.1 envelope. The replaced line was `use casper::rust::util::construct_deploy;`.
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the meter's usage and the
// outcome of each run select its charge (S4).
use casper::rust::v6::block_record::EnvelopeOutcome;
use casper::rust::v6::gate::{gate_block, GateInput, PhloLimitDemand, StoreReader};
use casper::rust::v6::genesis_wallets::read_wallet_balance;
use casper::rust::v6::meter::{MeteredRun, OwnerDraw, WalletUsage};
use casper::rust::v6::resource_policy::PROTOCOL_V6;
use casper::rust::v6::run::EnvelopeRun;
use casper::rust::v6::settle::{settle_block, Boxcar};
use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use models::rust::block::state_hash::StateHash;
use models::rust::deploy_id::DeployIdV6;
use rholang::rust::interpreter::accounting::rev_stack::WalletOwner;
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

async fn shard(funded: &[(&Party, u128)]) -> (RuntimeManager, StateHash) {
    let rm = mk_runtime_manager("v6-settlement", Some(Genesis::default_mergeable_tags_arc())).await;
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
    let root = block.body.state.post_state_hash.clone();
    (rm, root)
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 4, plan E.1): the gate input
// comes from a v6.1 envelope that signs the same limit and price, a run is keyed by a DeployIdV6
// and holds its stored-byte phlo, and a balance is a U256 amount. It was:
// fn input(who: &Party, ts: i64, limit: i64, price: i64) -> GateInput {
//     let deploy = construct_deploy::source_deploy(
//         "Nil".to_string(),
//         ts,
//         Some(limit),
//         Some(shared::rust::token_amount::TokenAmount::new((price).into()).unwrap()),
//         Some(who.sk.clone()),
//         None,
//         Some("root".to_string()),
//     )
//     .unwrap();
//     GateInput::from_deploy(&deploy, Vec::new()).unwrap()
// }
//
// fn run(comms: u64) -> EnvelopeRun { metered(comms, 0) }
//
// fn metered(comms: u64, compute: u64) -> EnvelopeRun {
//     EnvelopeRun {
//         envelope_sig: Default::default(),
//         comm_phlo: comms,
//         compute_phlo: compute,
//         failed: false,
//         user_log: Vec::new(),
//     }
// }
//
// async fn balance(rm: &RuntimeManager, root: &StateHash, who: &Party) -> u64 {
//     read_wallet_balance(rm, root, &who.owner).await.unwrap()
// }
fn input(who: &Party, ts: i64, limit: u64, price: u64) -> GateInput {
    let envelope = super::v6_envelope(&who.sk, ts, "Nil", limit, price);
    GateInput::from_envelope(&envelope, Vec::new()).expect("a gate input")
}

fn run(comms: u64) -> EnvelopeRun { metered(comms, 0) }

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): a run holds its failure
// class and its measurements (S5). The lines were `failed: false,` and `user_log: Vec::new(),`.
fn metered(comms: u64, bytes: u64) -> EnvelopeRun {
    EnvelopeRun {
        deploy_id: DeployIdV6::try_from([0u8; 32].as_slice()).expect("a 32-byte deploy id"),
        comm_phlo: comms,
        byte_phlo: bytes,
        failure: None,
        user_log: Vec::new(),
        metered: MeteredRun {
            comm_phlo: comms,
            byte_phlo: bytes,
            ..MeteredRun::default()
        },
    }
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the meter bills the phlo of
// each run to the wallet of its deployer (S4), where `client_surfaces` and `client_work` gave it to
// the client.
fn billed(inputs: &[GateInput], runs: &[EnvelopeRun]) -> Vec<EnvelopeRun> {
    inputs
        .iter()
        .zip(runs)
        .map(|(input, run)| {
            let mut run = run.clone();
            if run.comm_phlo > 0 || run.byte_phlo > 0 {
                for owner in input.paying_wallets() {
                    run.metered.by_wallet.insert(
                        rholang::rust::interpreter::accounting::rev_stack::wallet_channel_id(
                            &owner,
                        ),
                        WalletUsage {
                            owner,
                            comm_phlo: run.comm_phlo,
                            byte_phlo: run.byte_phlo,
                        },
                    );
                }
            }
            run
        })
        .collect()
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the meter stops a run at its
// signed limit, so a run that would pass it is exhausted and pays its commitment (S5), where the
// settlement capped its charge at the limit before.
fn outcomes(inputs: &[GateInput], runs: &[EnvelopeRun]) -> Vec<EnvelopeOutcome> {
    inputs
        .iter()
        .zip(runs)
        .map(|(input, run)| {
            let limit = u64::try_from(input.phlo_limit).expect("a signed limit");
            match run.comm_phlo.saturating_add(run.byte_phlo) > limit {
                true => EnvelopeOutcome::Exhausted,
                false => EnvelopeOutcome::Completed,
            }
        })
        .collect()
}

async fn balance(rm: &RuntimeManager, root: &StateHash, who: &Party) -> U256 {
    read_wallet_balance(rm, root, &who.owner)
        .await
        .expect("a wallet balance")
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3): a REV amount in the U256 range.
fn rev(amount: u64) -> U256 { U256::from_u64(amount) }

#[tokio::test]
async fn comms_are_paid_to_the_proposer_in_the_canonical_form() {
    let (alice, bob, carol, proposer) = (party(), party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 50_000)]).await;
    let inputs = vec![
        input(&alice, 1, 1_000, 3),
        input(&alice, 2, 1_000, 5),
        input(&bob, 3, 1_000, 7),
        input(&carol, 4, 1_000, 1),
        input(&bob, 5, 4, 2),
    ];
    let runs = vec![run(2), run(1), run(1), run(1), run(9)];
    let reader = StoreReader::at(&rm, &pre).await.unwrap();
    let gate = gate_block(&reader, &PhloLimitDemand, &inputs).unwrap();
    assert_eq!(gate.admitted(), vec![true, true, true, false, true]);

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the surface draws return beside
    // the settlement.
    // let (settlement, settled) = settle_block(
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5): the owner
    // draws are rows of the settlement (S4). The line was `let (settlement, _, settled) = settle_block(`.
    let (settlement, settled) = settle_block(
        &rm,
        &pre,
        &inputs,
        &gate.entries,
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the runs carry the
        // meter's usage, and the outcomes select the charges (S4). The lines were `&runs,`,
        // `&client_surfaces(&runs),` and `&client_work(&runs),`.
        &billed(&inputs, &runs),
        &outcomes(&inputs, &runs),
        &vec![Vec::new(); runs.len()],
        &vec![true; runs.len()],
        &proposer.owner,
        Boxcar::unbounded(),
    )
    .await
    .unwrap();
    let comm_rev = 2 * 3 + 5 + 7 + 4 * 2;
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the amounts are U256. The
    // replaced lines were `assert_eq!(settlement.proposer_credit, comm_rev);`,
    // `assert_eq!(balance(&rm, &settled, &alice).await, 100_000 - 11);`,
    // `assert_eq!(balance(&rm, &settled, &bob).await, 50_000 - 15);`,
    // `assert_eq!(balance(&rm, &settled, &carol).await, 0);`,
    // `assert_eq!(balance(&rm, &settled, &proposer).await, comm_rev);`, `let mut total = 0;`,
    // `total += balance(&rm, &settled, p).await;` and `assert_eq!(total, 150_000);`.
    assert_eq!(settlement.proposer_credit, rev(comm_rev));
    assert!(settlement.is_balanced());
    assert_eq!(settlement.charges.len(), 4);
    assert_eq!(settlement.charges[3].comm_phlo, 4);

    assert_eq!(balance(&rm, &settled, &alice).await, rev(100_000 - 11));
    assert_eq!(balance(&rm, &settled, &bob).await, rev(50_000 - 15));
    assert_eq!(balance(&rm, &settled, &carol).await, U256::ZERO);
    assert_eq!(balance(&rm, &settled, &proposer).await, rev(comm_rev));
    let mut total = U256::ZERO;
    for p in [&alice, &bob, &carol, &proposer] {
        total = total
            .checked_add(balance(&rm, &settled, p).await)
            .expect("the balances sum within range");
    }
    assert_eq!(total, rev(150_000));

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the surface draws return beside
    // the settlement.
    // let (again, settled_again) = settle_block(
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5): the owner
    // draws are rows of the settlement (S4). The line was `let (again, _, settled_again) = settle_block(`.
    let (again, settled_again) = settle_block(
        &rm,
        &pre,
        &inputs,
        &gate.entries,
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the runs carry the
        // meter's usage, and the outcomes select the charges (S4). The lines were `&runs,`,
        // `&client_surfaces(&runs),` and `&client_work(&runs),`.
        &billed(&inputs, &runs),
        &outcomes(&inputs, &runs),
        &vec![Vec::new(); runs.len()],
        &vec![true; runs.len()],
        &proposer.owner,
        Boxcar::unbounded(),
    )
    .await
    .unwrap();
    assert_eq!(again, settlement);
    assert_eq!(settled_again, settled);
}

#[tokio::test]
async fn the_box_car_size_never_changes_the_state() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 100_000)]).await;
    let inputs = vec![
        input(&alice, 1, 1_000, 3),
        input(&bob, 2, 1_000, 2),
        input(&alice, 3, 1_000, 1),
    ];
    let runs = vec![run(10), run(7), run(1)];
    let reader = StoreReader::at(&rm, &pre).await.unwrap();
    let gate = gate_block(&reader, &PhloLimitDemand, &inputs).unwrap();
    let mut roots = Vec::new();
    for boxcar in [
        Boxcar::unbounded(),
        Boxcar::of(1),
        Boxcar::of(3),
        Boxcar::of(64),
    ] {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the surface draws return beside
        // the settlement.
        // let (_, root) = settle_block(
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5): the owner
        // draws are rows of the settlement (S4). The line was `let (_, _, root) = settle_block(`.
        let (_, root) = settle_block(
            &rm,
            &pre,
            &inputs,
            &gate.entries,
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the runs carry the
            // meter's usage, and the outcomes select the charges (S4). The lines were `&runs,`,
            // `&client_surfaces(&runs),` and `&client_work(&runs),`.
            &billed(&inputs, &runs),
            &outcomes(&inputs, &runs),
            &vec![Vec::new(); runs.len()],
            &vec![true; runs.len()],
            &proposer.owner,
            boxcar,
        )
        .await
        .unwrap();
        roots.push(root);
    }
    assert!(roots.windows(2).all(|w| w[0] == w[1]));
    assert_ne!(roots[0], pre);
}

#[tokio::test]
async fn a_block_with_no_charge_leaves_the_state_alone() {
    let (alice, proposer) = (party(), party());
    let (rm, pre) = shard(&[(&alice, 100)]).await;
    let inputs = vec![input(&alice, 1, 10, 0)];
    let reader = StoreReader::at(&rm, &pre).await.unwrap();
    let gate = gate_block(&reader, &PhloLimitDemand, &inputs).unwrap();
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the surface draws return beside
    // the settlement.
    // let (settlement, root) = settle_block(
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5): the owner
    // draws are rows of the settlement (S4). The line was `let (settlement, _, root) = settle_block(`.
    let (settlement, root) = settle_block(
        &rm,
        &pre,
        &inputs,
        &gate.entries,
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the run carries the
        // meter's usage, and the outcome selects the charge (S4). The lines were `&[run(5)],`,
        // `&client_surfaces(&[run(5)]),` and `&client_work(&[run(5)]),`.
        &billed(&inputs, &[run(5)]),
        &outcomes(&inputs, &[run(5)]),
        &[Vec::new()],
        &[true],
        &proposer.owner,
        Boxcar::unbounded(),
    )
    .await
    .unwrap();
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced line was
    // `assert_eq!(settlement.proposer_credit, 0);`.
    assert_eq!(settlement.proposer_credit, U256::ZERO);
    assert_eq!(root, pre);
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the balance is a U256 amount. The
// replaced line was `async fn compute_wallet(rm: &RuntimeManager, root: &StateHash) -> u64 {`.
async fn compute_wallet(rm: &RuntimeManager, root: &StateHash) -> U256 {
    let cells = casper::rust::v6::genesis_wallets::cells_at(rm, root)
        .await
        .unwrap();
    rholang::rust::interpreter::accounting::rev_stack::compute::compute_balance(
        std::sync::Arc::new(cells),
    )
    .unwrap()
}

#[tokio::test]
async fn compute_is_paid_to_the_compute_wallet_and_the_charge_never_passes_delta() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 100_000)]).await;
    let inputs = vec![
        input(&alice, 1, 1_000, 3),
        input(&bob, 2, 50, 2),
        input(&bob, 3, 10, 1),
    ];
    let runs = vec![metered(4, 600), metered(20, 500), metered(30, 5)];
    let reader = StoreReader::at(&rm, &pre).await.unwrap();
    let gate = gate_block(&reader, &PhloLimitDemand, &inputs).unwrap();
    let mut roots = Vec::new();
    for boxcar in [Boxcar::unbounded(), Boxcar::of(7)] {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the surface draws return beside
        // the settlement.
        // let (settlement, settled) = settle_block(
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5): the owner
        // draws are rows of the settlement (S4). The line was `let (settlement, _, settled) = settle_block(`.
        let (settlement, settled) = settle_block(
            &rm,
            &pre,
            &inputs,
            &gate.entries,
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the runs carry the
            // meter's usage, and the outcomes select the charges (S4). The lines were `&runs,`,
            // `&client_surfaces(&runs),` and `&client_work(&runs),`.
            &billed(&inputs, &runs),
            &outcomes(&inputs, &runs),
            &vec![Vec::new(); runs.len()],
            &vec![true; runs.len()],
            &proposer.owner,
            boxcar,
        )
        .await
        .unwrap();
        let c = &settlement.charges;
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6, DR-131): a charge
        // holds its stored-byte phlo. The lines were
        // `assert_eq!((c[0].comm_phlo, c[0].compute_phlo), (4, 600));`,
        // `assert_eq!((c[1].comm_phlo, c[1].compute_phlo), (20, 30));` and
        // `assert_eq!((c[2].comm_phlo, c[2].compute_phlo), (10, 0));`.
        assert_eq!((c[0].comm_phlo, c[0].byte_phlo), (4, 600));
        assert_eq!((c[1].comm_phlo, c[1].byte_phlo), (20, 30));
        assert_eq!((c[2].comm_phlo, c[2].byte_phlo), (10, 0));
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the amounts are U256. The
        // replaced lines were
        // `assert_eq!(settlement.proposer_credit, 4 * 3 + 20 * 2 + 10);`,
        // `assert_eq!(settlement.compute_credit, 600 * 3 + 30 * 2);`,
        // `assert_eq!(balance(&rm, &settled, &alice).await, 100_000 - 12 - 1_800);`,
        // `assert_eq!(balance(&rm, &settled, &bob).await, 100_000 - 100 - 10);`,
        // `assert_eq!(balance(&rm, &settled, &proposer).await, 62);`,
        // `assert_eq!(compute_wallet(&rm, &settled).await, 1_860);` and
        // `assert_eq!(compute_wallet(&rm, &pre).await, 0);`.
        assert_eq!(settlement.proposer_credit, rev(4 * 3 + 20 * 2 + 10));
        assert_eq!(settlement.compute_credit, rev(600 * 3 + 30 * 2));
        assert!(settlement.is_balanced());
        assert_eq!(
            balance(&rm, &settled, &alice).await,
            rev(100_000 - 12 - 1_800)
        );
        assert_eq!(balance(&rm, &settled, &bob).await, rev(100_000 - 100 - 10));
        assert_eq!(balance(&rm, &settled, &proposer).await, rev(62));
        assert_eq!(compute_wallet(&rm, &settled).await, rev(1_860));
        assert_eq!(compute_wallet(&rm, &pre).await, U256::ZERO);
        roots.push(settled);
    }
    assert_eq!(roots[0], roots[1]);
}

#[tokio::test]
async fn settlement_releases_unspent_commitments_and_conserves_the_supply() {
    use casper::rust::v6::settle::audit;
    use rholang::rust::interpreter::accounting::rev_stack::wallet_channel_id;

    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&bob, 100_000)]).await;
    let inputs = vec![
        input(&alice, 1, 1_000, 3),
        input(&alice, 2, 100, 2),
        input(&bob, 3, 500, 1),
    ];
    let runs = vec![metered(4, 96), metered(50, 90), metered(0, 0)];
    let reader = StoreReader::at(&rm, &pre).await.unwrap();
    let gate = gate_block(&reader, &PhloLimitDemand, &inputs).unwrap();
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the surface draws return beside
    // the settlement.
    // let (settlement, settled) = settle_block(
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5): the owner
    // draws are rows of the settlement (S4). The line was `let (settlement, _, settled) = settle_block(`.
    let (settlement, settled) = settle_block(
        &rm,
        &pre,
        &inputs,
        &gate.entries,
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the runs carry the
        // meter's usage, and the outcomes select the charges (S4). The lines were `&runs,`,
        // `&client_surfaces(&runs),` and `&client_work(&runs),`.
        &billed(&inputs, &runs),
        &outcomes(&inputs, &runs),
        &vec![Vec::new(); runs.len()],
        &vec![true; runs.len()],
        &proposer.owner,
        Boxcar::unbounded(),
    )
    .await
    .unwrap();

    let a = wallet_channel_id(&alice.owner);
    let b = wallet_channel_id(&bob.owner);
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the amounts are U256. The
    // replaced lines were `assert_eq!(settlement.debits[&a], 300 + 200);`,
    // `assert_eq!(settlement.released[&a], 3_000 + 200 - 500);`,
    // `assert_eq!(settlement.released[&b], 500);` and
    // `assert!(!settlement.debits.contains_key(&b) || settlement.debits[&b] == 0);`.
    assert_eq!(settlement.debits[&a], rev(300 + 200));
    assert_eq!(settlement.released[&a], rev(3_000 + 200 - 500));
    assert_eq!(settlement.released[&b], rev(500));
    assert!(!settlement.debits.contains_key(&b) || settlement.debits[&b].is_zero());

    let (_, _, params) = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
    let validators = &params.proof_of_stake.validators;
    let bonds: u128 = validators
        .iter()
        .map(|v| u128::try_from(v.stake.as_bigint()).unwrap())
        .sum();
    let mut wallets = vec![
        alice.owner.clone(),
        bob.owner.clone(),
        proposer.owner.clone(),
    ];
    wallets.extend(
        validators.iter().map(|v| {
            rholang::rust::interpreter::accounting::rev_stack::bond::bond_owner(&v.pk.bytes)
        }),
    );
    for root in [&pre, &settled] {
        let cells = casper::rust::v6::genesis_wallets::cells_at(&rm, root)
            .await
            .unwrap();
        let audit = audit(std::sync::Arc::new(cells), &wallets).unwrap();
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the audit amounts are U256.
        // The replaced lines were `assert_eq!(audit.legacy_bonds, 0);` and
        // `assert_eq!(audit.supply as u128, 200_000 + bonds);`.
        assert_eq!(audit.legacy_bonds, U256::ZERO);
        assert!(bonds > 0);
        assert_eq!(audit.supply, U256::from_u128(200_000 + bonds));
        assert!(audit.conserved(), "{audit:?}");
    }
}

#[tokio::test]
async fn a_chain_of_moves_in_one_run_settles_in_any_order() {
    use rholang::rust::interpreter::accounting::rev_stack::journal::JournalEntry;

    let (alice, bob, carol, proposer) = (party(), party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000)]).await;
    let inputs = vec![input(&alice, 1, 1_000, 1)];
    let runs = vec![metered(0, 0)];
    let reader = StoreReader::at(&rm, &pre).await.unwrap();
    let gate = gate_block(&reader, &PhloLimitDemand, &inputs).unwrap();
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): a journal amount is a U256.
    // The replaced lines were
    // `JournalEntry::transfer(bob.owner.clone(), carol.owner.clone(), 40),` and
    // `JournalEntry::transfer(alice.owner.clone(), bob.owner.clone(), 40),`.
    let journal = vec![
        JournalEntry::transfer(bob.owner.clone(), carol.owner.clone(), rev(40)),
        JournalEntry::transfer(alice.owner.clone(), bob.owner.clone(), rev(40)),
    ];
    let mut settled_roots = Vec::new();
    for order in [journal.clone(), journal.into_iter().rev().collect()] {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the surface draws return beside
        // the settlement.
        // let (settlement, settled) = settle_block(
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5): the owner
        // draws are rows of the settlement (S4). The line was `let (settlement, _, settled) = settle_block(`.
        let (settlement, settled) = settle_block(
            &rm,
            &pre,
            &inputs,
            &gate.entries,
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the runs carry the
            // meter's usage, and the outcomes select the charges (S4). The lines were `&runs,`,
            // `&client_surfaces(&runs),` and `&client_work(&runs),`.
            &billed(&inputs, &runs),
            &outcomes(&inputs, &runs),
            &[order],
            &[true],
            &proposer.owner,
            Boxcar::unbounded(),
        )
        .await
        .unwrap();
        assert_eq!(settlement.transfers.len(), 2);
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced lines were
        // `assert_eq!(balance(&rm, &settled, &alice).await, 100_000 - 40);`,
        // `assert_eq!(balance(&rm, &settled, &bob).await, 0);` and
        // `assert_eq!(balance(&rm, &settled, &carol).await, 40);`.
        assert_eq!(balance(&rm, &settled, &alice).await, rev(100_000 - 40));
        assert_eq!(balance(&rm, &settled, &bob).await, U256::ZERO);
        assert_eq!(balance(&rm, &settled, &carol).await, rev(40));
        settled_roots.push(settled);
    }
    assert_eq!(settled_roots[0], settled_roots[1]);
}

// Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G5): the commented surface
// helpers (`client_surfaces` and the rest), which built Greg's surfaces, which are not adopted;
// `billed` and `outcomes` take their place. Restore:
// sed -n '558,582p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__tests__v6__settlement_spec.rs

// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6, DR-131): the merged rholang
// has no comm ledger, so Greg's surface type and its region charges wait for step 5 of the merge
// plan, and the settlement no longer itemizes surface draws. The test was:
// #[tokio::test]
// async fn an_own_region_whose_owner_the_gate_did_not_commit_is_charged_to_that_owner() {
//     use rholang::rust::interpreter::accounting::comm_ledger::Surface;
//
//     let (alice, carol, proposer) = (party(), party(), party());
//     let (rm, pre) = shard(&[(&alice, 100_000), (&carol, 1_000)]).await;
//     let inputs = vec![input(&alice, 1, 1_000, 3)];
//     let reader = StoreReader::at(&rm, &pre).await.unwrap();
//     let gate = gate_block(&reader, &PhloLimitDemand, &inputs).unwrap();
//     assert_eq!(gate.admitted(), vec![true]);
//     let region = Some(Surface {
//         owner: carol.owner.canonical_bytes(),
//         envelope: gate.entries[0].envelope_sig.to_vec(),
//         phlo_price: 3,
//     });
//     let surfaces = vec![vec![(None, 2), (region.clone(), 4)]];
//     let work = vec![vec![(region, 10)]];
//     let (settlement, settled) = settle_block(
//         &rm,
//         &pre,
//         &inputs,
//         &gate.entries,
//         &[run(6)],
//         &surfaces,
//         &work,
//         &[Vec::new()],
//         &[true],
//         &proposer.owner,
//         Boxcar::unbounded(),
//     )
//     .await
//     .unwrap();
//     let client: Vec<_> = settlement
//         .charges
//         .iter()
//         .map(|c| (c.comm_phlo, c.compute_phlo))
//         .collect();
//     assert_eq!(
//         client,
//         vec![(2, 0)],
//         "the client pays only for its own unsealed cells"
//     );
//     let region_charge = settlement
//         .surface_charges
//         .iter()
//         .find(|sc| sc.purse == carol.owner)
//         .expect("the region's owner pays");
//     assert_eq!((region_charge.cells, region_charge.compute), (4, 10));
//     assert_eq!(region_charge.drawn, 14 * 3);
//     assert_eq!(balance(&rm, &settled, &carol).await, 1_000 - 42);
//     assert_eq!(balance(&rm, &settled, &alice).await, 100_000 - 6);
// }
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the test returns with the
// owner draws, which take the place of the surface charges (O4): the region's owner pays its
// COMMs and its stored bytes in an owner-draw row of the settlement.
#[tokio::test]
async fn an_own_region_whose_owner_the_gate_did_not_commit_is_charged_to_that_owner() {
    let (alice, carol, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 100_000), (&carol, 1_000)]).await;
    let inputs = vec![input(&alice, 1, 1_000, 3)];
    let reader = StoreReader::at(&rm, &pre)
        .await
        .expect("a pre-state reader");
    let gate = gate_block(&reader, &PhloLimitDemand, &inputs).expect("a gate outcome");
    assert_eq!(gate.admitted(), vec![true]);
    let carol_wallet =
        rholang::rust::interpreter::accounting::rev_stack::wallet_channel_id(&carol.owner);
    let mut runs = billed(&inputs, &[metered(2, 0)]);
    runs[0]
        .metered
        .owner_draws
        .insert(carol_wallet.clone(), OwnerDraw {
            owner: carol.owner.clone(),
            comm_phlo: 4,
            comm_rev: rev(4 * 3),
            byte_phlo: 10,
            byte_rev: rev(10 * 3),
        });
    let (settlement, settled) = settle_block(
        &rm,
        &pre,
        &inputs,
        &gate.entries,
        &runs,
        &[EnvelopeOutcome::Completed],
        &[Vec::new()],
        &[true],
        &proposer.owner,
        Boxcar::unbounded(),
    )
    .await
    .expect("a settlement");
    let client: Vec<_> = settlement
        .charges
        .iter()
        .map(|c| (c.comm_phlo, c.byte_phlo))
        .collect();
    assert_eq!(
        client,
        vec![(2, 0)],
        "the client pays only for its own unsealed cells"
    );
    let region_charge = settlement
        .owner_draws
        .iter()
        .find(|draw| draw.wallet == carol_wallet)
        .expect("the region's owner pays");
    assert_eq!((region_charge.comm_phlo, region_charge.byte_phlo), (4, 10));
    assert_eq!(
        region_charge.comm_rev.checked_add(region_charge.byte_rev),
        Some(rev(14 * 3))
    );
    assert!(settlement.is_balanced());
    assert_eq!(balance(&rm, &settled, &carol).await, rev(1_000 - 42));
    assert_eq!(balance(&rm, &settled, &alice).await, rev(100_000 - 6));
}
