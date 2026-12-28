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
use models::rust::casper::protocol::casper_message::{
    Cosignature, DeployData, Event, GuardChargeEvent, ProcessedDeploy,
};
use rholang::rust::interpreter::accounting::rev_stack::{wallet_channel_id, WalletOwner};
use rholang::rust::interpreter::rho_type::RhoString;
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
    Party { sk, pk, owner }
}

async fn shard(funded: &[(&Party, u128)]) -> (Arc<RuntimeManager>, StateHash) {
    let rm = mk_runtime_manager(
        "v6-guard-charge",
        Some(Genesis::default_mergeable_tags_arc()),
    )
    .await;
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

fn cosigned(
    term: &str,
    ts: i64,
    who: &Party,
    cosigner: &Party,
    limit: i64,
    price: i64,
) -> Signed<DeployData> {
    let mut data = envelope(term, ts, who, limit, price).data;
    data.required_cosigners = vec![cosigner.pk.bytes.to_vec()];
    let mut deploy = Signed::create(data, Box::new(Secp256k1), who.sk.clone()).unwrap();
    let cosignature = Cosignature::sign(&deploy, &cosigner.sk, &Secp256k1.name()).unwrap();
    deploy.data.cosignatures.push(cosignature);
    deploy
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
    read_wallet_balance(rm, root, &who.owner)
        .await
        .unwrap()
        .to_u64()
        .unwrap()
}

fn paid(block: &ExecutedBlock, who: &Party) -> u64 {
    block
        .settlement
        .debits
        .get(&wallet_channel_id(&who.owner))
        .copied()
        .unwrap_or_default()
        .to_u64()
        .unwrap()
}

async fn count_at(rm: &RuntimeManager, root: &StateHash, channel: &str) -> usize {
    rm.get_data(root.clone(), &RhoString::create_par(channel.to_string()))
        .await
        .expect("the state is held")
        .len()
}

fn guard_charges(processed: &[ProcessedDeploy]) -> Vec<GuardChargeEvent> {
    processed
        .iter()
        .flat_map(|deploy| deploy.deploy_log.iter())
        .flat_map(|event| match event {
            Event::Produce(produce) => produce.guard_charges.clone(),
            Event::Consume(consume) => consume.guard_charges.clone(),
            Event::Comm(_) => Vec::new(),
        })
        .collect()
}

fn charged_phlo(processed: &[ProcessedDeploy]) -> u64 {
    guard_charges(processed)
        .iter()
        .map(|charge| charge.phlo as u64)
        .sum()
}

fn first_charged_arrival(log: &[Event]) -> usize {
    log.iter()
        .position(|event| match event {
            Event::Produce(produce) => !produce.guard_charges.is_empty(),
            Event::Consume(consume) => !consume.guard_charges.is_empty(),
            Event::Comm(_) => false,
        })
        .expect("an arrival of the played block carries a guard-charge record")
}

fn charges_of(event: &mut Event) -> &mut Vec<GuardChargeEvent> {
    match event {
        Event::Produce(produce) => &mut produce.guard_charges,
        Event::Consume(consume) => &mut consume.guard_charges,
        Event::Comm(_) => panic!("a COMM carries no guard-charge record"),
    }
}

const FUNDED: &str = r#"new d(`rho:system:deployerId`), c(`rho:system:cosignerId:0`) in {
    @"c"!(1) | for (@r <- @"c" where {% r == 1 %}[c]) { @"fired"!(r) }
}"#;

const PLAIN: &str = r#"new x in { x!(1) | for (@r <- x) { @"plain"!(r) } }"#;

fn refusing_data(count: usize) -> String {
    (0..count)
        .map(|index| format!("@\"c\"!({})", index + 2))
        .collect::<Vec<_>>()
        .join(" | ")
}

fn underfunded(count: usize) -> String {
    format!(
        r#"new d(`rho:system:deployerId`), c(`rho:system:cosignerId:0`) in {{
    {} | for (@r <- @"c" where {{% r == 1 %}}[c]) {{ @"fired"!(r) }}
}}"#,
        refusing_data(count)
    )
}

const LIMIT: i64 = 100_000;

#[tokio::test]
async fn a_funded_sealed_guard_draws_its_cost_times_the_price_from_the_seals_wallet() {
    let (alice, carol, proposer) = (party(), party(), party());
    let price = 3;
    let (rm, pre) = shard(&[(&alice, 1_000_000), (&carol, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let played = executor
        .execute(
            &pre,
            vec![cosigned(FUNDED, 1, &alice, &carol, LIMIT, price)],
            block_data(&proposer),
        )
        .await
        .expect("the block executes");
    assert!(!played.processed[0].is_failed);
    assert_eq!(
        count_at(&rm, &played.settled_root, "fired").await,
        1,
        "the guard holds and the receive fires"
    );

    let charges = guard_charges(&played.processed);
    let guard_cost = charged_phlo(&played.processed);
    assert!(
        guard_cost > 0,
        "an arrival records the phlo its guard work cost; found records {charges:?}"
    );
    assert!(
        charges.iter().all(|charge| !charge.starved),
        "a funded receive is not starved"
    );
    assert_eq!(
        paid(&played, &carol),
        guard_cost * price as u64,
        "the seal's wallet pays the guard's cost times the price and nothing else"
    );
    assert_eq!(
        balance(&rm, &played.settled_root, &carol).await,
        100_000 - guard_cost * price as u64
    );

    let replayed = executor
        .replay(
            &pre,
            played.processed.clone(),
            &played.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the block replays");
    assert_eq!(replayed.settled_root, played.settled_root);
    assert_eq!(paid(&replayed, &carol), paid(&played, &carol));
    assert_eq!(
        balance(&rm, &replayed.settled_root, &carol).await,
        balance(&rm, &played.settled_root, &carol).await
    );
}

#[tokio::test]
async fn an_underfunded_receive_is_drained_and_starved_and_a_later_arrival_charges_nothing() {
    let (alice, carol, bob, proposer) = (party(), party(), party(), party());
    let price = 1;
    let carol_funds: u64 = 50;
    let (rm, pre) = shard(&[
        (&alice, 1_000_000),
        (&carol, carol_funds as u128),
        (&bob, 1_000_000),
    ])
    .await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let first = executor
        .execute(
            &pre,
            vec![cosigned(&underfunded(120), 1, &alice, &carol, LIMIT, price)],
            block_data(&proposer),
        )
        .await
        .expect("the block executes");
    assert!(
        !first.processed[0].is_failed,
        "the deployer's own work is covered"
    );
    let charges = guard_charges(&first.processed);
    assert!(
        charges.iter().any(|charge| charge.starved),
        "the guard's work passes what the seal's wallet holds, so the receive is starved; \\
         found records {charges:?}"
    );
    let drawn = charged_phlo(&first.processed) * price as u64;
    assert!(
        drawn > 0 && drawn <= carol_funds,
        "the charge never passes the budget: {drawn}"
    );
    assert_eq!(paid(&first, &carol), drawn);
    let drained = balance(&rm, &first.settled_root, &carol).await;
    assert_eq!(drained, carol_funds - drawn);
    assert_eq!(count_at(&rm, &first.settled_root, "fired").await, 0);

    let first_again = executor
        .replay(
            &pre,
            first.processed.clone(),
            &first.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the first block replays");
    assert_eq!(first_again.settled_root, first.settled_root);
    assert_eq!(
        balance(&rm, &first_again.settled_root, &carol).await,
        drained
    );

    let later = executor
        .execute(
            &first.settled_root,
            vec![envelope(r#"@"c"!(1)"#, 2, &bob, LIMIT, price)],
            block_data(&proposer),
        )
        .await
        .expect("the later block executes");
    assert!(
        guard_charges(&later.processed).is_empty(),
        "an arrival at a starved receive does no guard work and records none"
    );
    assert_eq!(paid(&later, &carol), 0);
    assert_eq!(balance(&rm, &later.settled_root, &carol).await, drained);
    assert_eq!(
        count_at(&rm, &later.settled_root, "fired").await,
        0,
        "a starved receive does not fire, though the datum satisfies its guard"
    );
    let later_again = executor
        .replay(
            &first.settled_root,
            later.processed.clone(),
            &later.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the later block replays");
    assert_eq!(later_again.settled_root, later.settled_root);
}

#[tokio::test]
async fn a_record_that_declares_starvation_early_replays_with_the_smaller_charge_and_no_comm() {
    let (alice, carol, proposer) = (party(), party(), party());
    let price = 3;
    let carol_funds: u64 = 100_000;
    let deploy = cosigned(FUNDED, 1, &alice, &carol, LIMIT, price);
    let (rm, pre) = shard(&[(&alice, 1_000_000), (&carol, carol_funds as u128)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let played = executor
        .execute(&pre, vec![deploy.clone()], block_data(&proposer))
        .await
        .expect("the block executes");
    let true_cost = charged_phlo(&played.processed);
    assert!(guard_charges(&played.processed)
        .iter()
        .all(|charge| !charge.starved));
    assert_eq!(count_at(&rm, &played.settled_root, "fired").await, 1);

    let short_funds = (true_cost * price as u64).saturating_sub(1);
    let (short_rm, short_pre) = shard(&[(&alice, 1_000_000), (&carol, short_funds as u128)]).await;
    let short = EnvelopeExecutor::new(short_rm.clone(), 2)
        .execute(&short_pre, vec![deploy], block_data(&proposer))
        .await
        .expect("the same deploy executes where the seal's wallet holds less");
    let recorded = short.processed.clone();
    assert!(
        guard_charges(&recorded).iter().any(|charge| charge.starved),
        "the record declares starvation: {:?}",
        guard_charges(&recorded)
    );
    let declared = charged_phlo(&recorded);
    assert!(
        declared < true_cost,
        "the record stops before the true cost: {declared} < {true_cost}"
    );

    let replayed = executor
        .replay(&pre, recorded, &played.gate.entries, block_data(&proposer))
        .await
        .expect("a record that stops early and charges less is valid");
    assert_eq!(
        paid(&replayed, &carol),
        declared * price as u64,
        "the smaller charge is the one drawn"
    );
    assert_eq!(
        count_at(&rm, &replayed.settled_root, "fired").await,
        0,
        "the COMM did not happen"
    );
    assert_ne!(replayed.settled_root, played.settled_root);
    assert_eq!(
        balance(&rm, &replayed.settled_root, &carol).await,
        carol_funds - declared * price as u64
    );
}

#[tokio::test]
async fn a_record_that_charges_more_than_the_recomputed_cost_makes_the_block_invalid() {
    let (alice, carol, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 1_000_000), (&carol, 100_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let played = executor
        .execute(
            &pre,
            vec![cosigned(FUNDED, 1, &alice, &carol, LIMIT, 3)],
            block_data(&proposer),
        )
        .await
        .expect("the block executes");
    let mut recorded = played.processed.clone();
    let arrival = first_charged_arrival(&recorded[0].deploy_log);
    charges_of(&mut recorded[0].deploy_log[arrival])[0].phlo += 1;
    let replayed = executor
        .replay(&pre, recorded, &played.gate.entries, block_data(&proposer))
        .await;
    assert!(
        replayed.is_err(),
        "one phlo more than the recomputed cost is refused"
    );
}

#[tokio::test]
async fn a_record_that_charges_for_work_not_in_the_run_makes_the_block_invalid() {
    let (alice, proposer) = (party(), party());
    let (rm, pre) = shard(&[(&alice, 1_000_000)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let played = executor
        .execute(
            &pre,
            vec![envelope(PLAIN, 1, &alice, LIMIT, 3)],
            block_data(&proposer),
        )
        .await
        .expect("the block executes");
    assert!(
        guard_charges(&played.processed).is_empty(),
        "a run with no guard records no guard work"
    );
    executor
        .replay(
            &pre,
            played.processed.clone(),
            &played.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the true record replays");

    let mut recorded = played.processed.clone();
    let arrival = recorded[0]
        .deploy_log
        .iter()
        .position(|event| !matches!(event, Event::Comm(_)))
        .expect("the run has an arrival");
    charges_of(&mut recorded[0].deploy_log[arrival]).push(GuardChargeEvent {
        receive: vec![7; 32].into(),
        phlo: 5,
        starved: false,
    });
    let replayed = executor
        .replay(&pre, recorded, &played.gate.entries, block_data(&proposer))
        .await;
    assert!(
        replayed.is_err(),
        "a charge for guard work the run did not do is refused"
    );
}

#[tokio::test]
async fn at_price_zero_nothing_is_owed_and_no_receive_is_starved() {
    let (alice, carol, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, 1_000_000), (&carol, 0)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let term = format!(
        r#"new d(`rho:system:deployerId`), c(`rho:system:cosignerId:0`) in {{
    {} | @"c"!(1) | for (@r <- @"c" where {{% r == 1 %}}[c]) {{ @"fired"!(r) }}
}}"#,
        refusing_data(120)
    );
    let played = executor
        .execute(
            &pre,
            vec![cosigned(&term, 1, &alice, &carol, LIMIT, 0)],
            block_data(&proposer),
        )
        .await
        .expect("the block executes");
    assert!(!played.processed[0].is_failed);
    let charges = guard_charges(&played.processed);
    assert!(
        charges.iter().all(|charge| !charge.starved),
        "no bound at price zero: {charges:?}"
    );
    assert_eq!(
        count_at(&rm, &played.settled_root, "fired").await,
        1,
        "the receive finds its datum"
    );
    assert_eq!(paid(&played, &carol), 0);
    assert_eq!(paid(&played, &alice), 0);
    assert_eq!(balance(&rm, &played.settled_root, &carol).await, 0);
    assert_eq!(balance(&rm, &played.settled_root, &alice).await, 1_000_000);
    let replayed = executor
        .replay(
            &pre,
            played.processed.clone(),
            &played.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the block replays");
    assert_eq!(replayed.settled_root, played.settled_root);
}
