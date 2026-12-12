use std::collections::HashMap;
use std::sync::Arc;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::{BindPattern, ListParWithRandom, Par, TaggedContinuation};
use models::rust::utils::new_gstring_par;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::external_services::ExternalServices;
use rholang::rust::interpreter::matcher::r#match::Matcher;
use rholang::rust::interpreter::merging::mergeable_tags::default_mergeable_tags;
use rholang::rust::interpreter::rho_runtime::{create_runtime_from_kv_store, RhoRuntime};
use rholang::rust::interpreter::test_utils::resources::create_runtimes;
use rspace_plus_plus::rspace::r#match::Match;
use rspace_plus_plus::rspace::search_charge::GuardSize;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

const SEND: &str = r#"@"c"!(1)"#;
const GUARDED_RECEIVE: &str = r#"for (@x <- @"c" where x > 5) { @"out"!(x) }"#;

struct IgnoresGuards;

impl Match<BindPattern, ListParWithRandom, TaggedContinuation> for IgnoresGuards {
    fn get(&self, p: &BindPattern, a: &ListParWithRandom) -> Option<ListParWithRandom> {
        Matcher.get(p, a)
    }

    fn pattern_size(&self, p: &BindPattern) -> usize { Matcher.pattern_size(p) }

    fn data_size(&self, a: &ListParWithRandom) -> usize { Matcher.data_size(a) }

    fn guard_size(&self, k: &TaggedContinuation) -> Option<GuardSize> { Matcher.guard_size(k) }

    fn check_commit(&self, _: &TaggedContinuation, _: &[ListParWithRandom]) -> bool { true }

    fn admits_waiting(&self, k: &TaggedContinuation) -> bool { Matcher.admits_waiting(k) }
}

#[derive(Debug, PartialEq, Eq)]
enum Replay {
    Accepted,
    EvaluationError,
    UnusedComm,
    DifferentPostState,
}

fn out() -> Par { new_gstring_par("out".to_string(), Vec::new(), false) }

fn phlo() -> Cost { Cost::create(i64::MAX, "false guard replay".to_string()) }

async fn replay_of_a_dishonest_play(first: &str, second: &str) -> Replay {
    let mut kvm = InMemoryStoreManager::new();
    let store = kvm.r_space_stores().await.unwrap();
    let (mut honest, mut replay, _) = create_runtimes(store.clone(), false, &mut Vec::new()).await;
    let mut dishonest = create_runtime_from_kv_store(
        store,
        Arc::new(default_mergeable_tags()),
        false,
        &mut Vec::new(),
        Arc::new(Box::new(IgnoresGuards)),
        ExternalServices::noop(),
    )
    .await
    .unwrap();

    let setup = honest
        .evaluate(first, phlo(), HashMap::new(), Blake2b512Random::create_from_bytes(&[1]))
        .await
        .unwrap();
    assert!(setup.errors.is_empty(), "{:?}", setup.errors);
    let pre_state = honest.create_checkpoint().await;

    let rand = Blake2b512Random::create_from_bytes(&[2]);
    let honest_play = honest
        .evaluate(second, phlo(), HashMap::new(), rand.clone())
        .await
        .unwrap();
    assert!(honest_play.errors.is_empty(), "{:?}", honest_play.errors);
    assert!(honest.get_data(&out()).await.is_empty());

    dishonest.reset(&pre_state.root).await.unwrap();
    let dishonest_play = dishonest
        .evaluate(second, phlo(), HashMap::new(), rand.clone())
        .await
        .unwrap();
    assert!(dishonest_play.errors.is_empty(), "{:?}", dishonest_play.errors);
    assert_eq!(dishonest.get_data(&out()).await.len(), 1);
    let post_state = dishonest.create_checkpoint().await;

    replay.reset(&pre_state.root).await.unwrap();
    replay.rig(post_state.log).await.unwrap();
    let replayed = replay
        .evaluate(second, phlo(), HashMap::new(), rand)
        .await;
    match replayed {
        Ok(result) if result.errors.is_empty() => {
            println!(
                "cost in the dishonest play: {}; cost in replay: {}",
                dishonest_play.cost.value, result.cost.value
            );
        }
        _ => return Replay::EvaluationError,
    }
    if replay.check_replay_data().await.is_err() {
        return Replay::UnusedComm;
    }
    if replay.create_checkpoint().await.root == post_state.root {
        Replay::Accepted
    } else {
        Replay::DifferentPostState
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "fails on ca-canary: docs/f1r3lang-ca/design/P4b-1-replay-consume-hook.md section 3.1"]
async fn replay_refuses_a_false_guard_when_the_receive_arrives_at_the_stored_datum() {
    let outcome = replay_of_a_dishonest_play(SEND, GUARDED_RECEIVE).await;
    println!("receive arrives: {outcome:?}");
    assert_ne!(outcome, Replay::Accepted);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn replay_refuses_a_false_guard_when_the_send_arrives_at_the_stored_receive() {
    let outcome = replay_of_a_dishonest_play(GUARDED_RECEIVE, SEND).await;
    println!("send arrives: {outcome:?}");
    assert_ne!(outcome, Replay::Accepted);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn replay_accepts_a_true_guard_when_the_receive_arrives_at_the_stored_datum() {
    let mut kvm = InMemoryStoreManager::new();
    let store = kvm.r_space_stores().await.unwrap();
    let (mut honest, mut replay, _) = create_runtimes(store, false, &mut Vec::new()).await;
    let setup = honest
        .evaluate(
            r#"@"c"!(9)"#,
            phlo(),
            HashMap::new(),
            Blake2b512Random::create_from_bytes(&[1]),
        )
        .await
        .unwrap();
    assert!(setup.errors.is_empty(), "{:?}", setup.errors);
    let pre_state = honest.create_checkpoint().await;

    let rand = Blake2b512Random::create_from_bytes(&[2]);
    let play = honest
        .evaluate(GUARDED_RECEIVE, phlo(), HashMap::new(), rand.clone())
        .await
        .unwrap();
    assert!(play.errors.is_empty(), "{:?}", play.errors);
    assert_eq!(honest.get_data(&out()).await.len(), 1);
    let post_state = honest.create_checkpoint().await;

    replay.reset(&pre_state.root).await.unwrap();
    replay.rig(post_state.log).await.unwrap();
    let replayed = replay
        .evaluate(GUARDED_RECEIVE, phlo(), HashMap::new(), rand)
        .await
        .unwrap();
    assert!(replayed.errors.is_empty(), "{:?}", replayed.errors);
    println!(
        "cost in the honest play: {}; cost in replay: {}",
        play.cost.value, replayed.cost.value
    );
    replay.check_replay_data().await.unwrap();
    assert_eq!(replay.create_checkpoint().await.root, post_state.root);
}
