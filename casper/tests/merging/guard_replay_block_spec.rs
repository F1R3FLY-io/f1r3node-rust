use std::collections::HashMap;
use std::sync::Arc;

use casper::rust::genesis::genesis::Genesis;
use casper::rust::util::construct_deploy;
use casper::rust::util::rholang::runtime_manager::{
    ExploratoryDeployConfig, ReplayLock, RuntimeManager,
};
use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::signed::Signed;
use models::rhoapi::{BindPattern, ListParWithRandom, Par, TaggedContinuation};
use models::rust::casper::protocol::casper_message::{
    DeployData, ProcessedDeploy, ProcessedSystemDeploy,
};
use prost::bytes::Bytes;
use rholang::rust::interpreter::accounting::rev_stack::{CellStore, HotStoreCells};
use rholang::rust::interpreter::external_services::ExternalServices;
use rholang::rust::interpreter::matcher::r#match::Matcher;
use rholang::rust::interpreter::rho_type::RhoString;
use rholang::rust::interpreter::system_processes::BlockData;
use rspace_plus_plus::rspace::guard_pass::{GuardBudget, GuardWork};
use rspace_plus_plus::rspace::r#match::Match;
use rspace_plus_plus::rspace::rspace::RSpace;
use rspace_plus_plus::rspace::search_charge::GuardSize;

use crate::util::rholang::resources::{
    genesis_context, mergeable_store_from_dyn, mk_runtime_manager_with_history_at,
    mk_test_rnode_store_manager_from_genesis,
};

struct CommitsAnything;

impl Match<BindPattern, ListParWithRandom, TaggedContinuation> for CommitsAnything {
    fn get(&self, p: &BindPattern, a: &ListParWithRandom) -> Option<ListParWithRandom> {
        Matcher.get(p, a)
    }

    fn pattern_size(&self, p: &BindPattern) -> usize {
        Matcher.pattern_size(p)
    }

    fn data_size(&self, a: &ListParWithRandom) -> usize {
        Matcher.data_size(a)
    }

    fn guard_size(&self, k: &TaggedContinuation) -> Option<GuardSize> {
        Matcher.guard_size(k)
    }

    fn check_commit(&self, _k: &TaggedContinuation, _matched: &[ListParWithRandom]) -> bool {
        true
    }

    fn admits_waiting(&self, k: &TaggedContinuation) -> bool {
        Matcher.admits_waiting(k)
    }

    fn charges_guard(&self, k: &TaggedContinuation) -> bool {
        Matcher.charges_guard(k)
    }

    fn guard_budget(&self, k: &TaggedContinuation) -> GuardBudget {
        Matcher.guard_budget(k)
    }

    fn guard_charge(&self, k: &TaggedContinuation, phlo: i64) -> bool {
        Matcher.guard_charge(k, phlo)
    }

    fn is_starved(&self, k: &TaggedContinuation) -> bool {
        Matcher.is_starved(k)
    }

    fn marked_starved(&self, k: &TaggedContinuation, starved: bool) -> Option<TaggedContinuation> {
        Matcher.marked_starved(k, starved)
    }

    fn guard_work(
        &self,
        k: &TaggedContinuation,
        matched: &[ListParWithRandom],
        budget: i64,
    ) -> Option<GuardWork> {
        Matcher.guard_work(k, matched, budget)
    }
}

struct Validators {
    honest: RuntimeManager,
    forger: RuntimeManager,
    genesis_state: Bytes,
    vault: PrivateKey,
    creator: PublicKey,
}

async fn validators() -> Validators {
    let context = genesis_context().await.expect("the genesis context builds");
    let mut honest_store = mk_test_rnode_store_manager_from_genesis(&context);
    let (honest, _) = mk_runtime_manager_with_history_at(&mut *honest_store).await;
    let mut forger_store = mk_test_rnode_store_manager_from_genesis(&context);
    let stores = forger_store.r_space_stores().await.unwrap();
    let mergeable = mergeable_store_from_dyn(&mut *forger_store).await.unwrap();
    let (space, replay) =
        RSpace::<Par, BindPattern, ListParWithRandom, TaggedContinuation>::create_with_replay(
            stores,
            Arc::new(Box::new(CommitsAnything)),
        )
        .unwrap();
    let history = space.get_history_repository();
    let forger = RuntimeManager::create_with_space_config(
        space,
        replay,
        history,
        mergeable,
        Genesis::default_mergeable_tags_arc(),
        ExternalServices::noop(),
        ExploratoryDeployConfig::for_tests(),
        Arc::new(ReplayLock::new()),
    );
    Validators {
        honest,
        forger,
        genesis_state: context.genesis_block.body.state.post_state_hash.clone(),
        vault: context.genesis_vaults[0].0.clone(),
        creator: context.validator_key_pairs[0].1.clone(),
    }
}

struct Block {
    pre_state: Bytes,
    post_state: Bytes,
    block_data: BlockData,
    processed: Vec<ProcessedDeploy>,
    processed_system: Vec<ProcessedSystemDeploy>,
}

fn deploy(term: &str, vault: &PrivateKey) -> Signed<DeployData> {
    construct_deploy::source_deploy_now_full(
        term.to_string(),
        Some(5_000_000),
        None,
        Some(vault.clone()),
        None,
        None,
    )
    .unwrap()
}

fn deploys(validators: &Validators, terms: &[String]) -> Vec<Signed<DeployData>> {
    terms
        .iter()
        .map(|term| deploy(term, &validators.vault))
        .collect()
}

async fn block(
    creator: &RuntimeManager,
    validators: &Validators,
    deploys: &[Signed<DeployData>],
) -> Block {
    let deploys = deploys.to_vec();
    let block_data = BlockData {
        time_stamp: deploys[0].data.time_stamp,
        seq_num: 1,
        block_number: 1,
        sender: validators.creator.clone(),
    };
    let (post_state, processed, processed_system) = creator
        .compute_state(
            &validators.genesis_state,
            deploys,
            vec![],
            block_data.clone(),
            Some(HashMap::new()),
        )
        .await
        .expect("the creator plays the block");
    Block {
        pre_state: validators.genesis_state.clone(),
        post_state,
        block_data,
        processed,
        processed_system,
    }
}

async fn fired(manager: &RuntimeManager, state: &Bytes) -> usize {
    let runtime = manager
        .spawn_runtime(state)
        .await
        .expect("the state is held");
    HotStoreCells(
        runtime
            .reducer
            .space
            .hot_store()
            .expect("the space has a hot store"),
    )
    .get_data(&RhoString::create_par("guard-replay-fired".to_string()))
    .len()
}

#[derive(Debug, PartialEq)]
enum Replay {
    SameRoot,
    AnotherRoot,
    Refused(String),
}

async fn replay(validator: &RuntimeManager, block: &Block) -> Replay {
    match validator
        .replay_compute_state(
            &block.pre_state,
            block.processed.clone(),
            block.processed_system.clone(),
            &block.block_data,
            Some(HashMap::new()),
            false,
        )
        .await
    {
        Ok(state) if state == block.post_state => Replay::SameRoot,
        Ok(_) => Replay::AnotherRoot,
        Err(error) => Replay::Refused(format!("{error:?}")),
    }
}

fn send(datum: i64) -> String {
    format!(r#"@"guard-replay-c"!({datum})"#)
}

const RECEIVE: &str = r#"for (@r <- @"guard-replay-c" where r > 2) { @"guard-replay-fired"!(r) }"#;

const RECEIVE_BESIDE_AN_ERROR: &str = r#"for (@r <- @"guard-replay-c" where r > 2) { @"guard-replay-fired"!(r) } | @"guard-replay-e"!(1 + "a")"#;

fn failed(block: &Block) -> Vec<bool> {
    block.processed.iter().map(|d| d.is_failed).collect()
}

fn costs(block: &Block) -> Vec<u64> {
    block.processed.iter().map(|d| d.cost.cost).collect()
}

fn log_lengths(block: &Block) -> Vec<usize> {
    block.processed.iter().map(|d| d.deploy_log.len()).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_block_that_records_a_comm_for_a_false_guard_is_refused_by_a_second_validator() {
    let v = validators().await;
    let signed = deploys(&v, &[send(1), RECEIVE.to_string()]);
    let forged = block(&v.forger, &v, &signed).await;
    assert_eq!(failed(&forged), [false, false]);
    assert_eq!(
        fired(&v.forger, &forged.post_state).await,
        1,
        "the forger made the COMM"
    );
    let verdict = replay(&v.honest, &forged).await;
    println!("forged block on the honest validator: {verdict:?}");
    assert!(matches!(verdict, Replay::Refused(_)), "{verdict:?}");

    let honest = block(&v.honest, &v, &signed).await;
    assert_eq!(fired(&v.honest, &honest.post_state).await, 0);
    assert_eq!(replay(&v.honest, &honest).await, Replay::SameRoot);
    assert_ne!(honest.post_state, forged.post_state);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_same_block_with_a_true_guard_replays_to_the_same_root() {
    let v = validators().await;
    let signed = deploys(&v, &[send(5), RECEIVE.to_string()]);
    let lax = block(&v.forger, &v, &signed).await;
    assert_eq!(fired(&v.forger, &lax.post_state).await, 1);
    assert_eq!(replay(&v.honest, &lax).await, Replay::SameRoot);
    let honest = block(&v.honest, &v, &signed).await;
    assert_eq!(fired(&v.honest, &honest.post_state).await, 1);
    assert_eq!(honest.post_state, lax.post_state);
    assert_eq!(replay(&v.honest, &honest).await, Replay::SameRoot);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_forged_comm_inside_a_deploy_that_also_fails_on_replay_is_not_refused() {
    let v = validators().await;
    let signed = deploys(&v, &[send(1), RECEIVE_BESIDE_AN_ERROR.to_string()]);
    let forged = block(&v.forger, &v, &signed).await;
    let honest = block(&v.honest, &v, &signed).await;
    println!(
        "forged: failed {:?} costs {:?} log lengths {:?}",
        failed(&forged),
        costs(&forged),
        log_lengths(&forged)
    );
    println!(
        "honest: failed {:?} costs {:?} log lengths {:?}",
        failed(&honest),
        costs(&honest),
        log_lengths(&honest)
    );
    assert_eq!(failed(&forged), [false, true]);
    assert_eq!(failed(&honest), [false, true]);
    assert_eq!(replay(&v.honest, &honest).await, Replay::SameRoot);

    assert_ne!(
        log_lengths(&forged),
        log_lengths(&honest),
        "the forged log holds the COMM"
    );
    assert_eq!(costs(&forged), costs(&honest));
    assert_eq!(forged.post_state, honest.post_state);
    assert_eq!(fired(&v.honest, &forged.post_state).await, 0);
    assert_eq!(replay(&v.honest, &forged).await, Replay::SameRoot);
}
