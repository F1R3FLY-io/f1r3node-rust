use std::collections::HashMap;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rust::utils::new_gstring_par;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::rho_runtime::RhoRuntime;
use rholang::rust::interpreter::test_utils::resources::create_runtimes;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

const RUNS: usize = 64;
const LITERAL_JOIN: &str = r#"for (@x <- @"c" & @y <- @"c") { @"left"!(x) | @"right"!(y) }"#;
const SENDS_ON_ONE_CHANNEL: &str = r#"@"c"!(1) | @"c"!(2)"#;
const SENDS_ON_TWO_CHANNELS: &str = r#"@"c"!(1) | @"d"!(2)"#;
const ALIASED_JOIN: &str = r#"new f in {
  contract f(a, b) = { for (@x <- a & @y <- b) { @"left"!(x) | @"right"!(y) } } |
  f!("c", "c")
}"#;
const TWO_CHANNEL_JOIN: &str = r#"new f in {
  contract f(a, b) = { for (@x <- a & @y <- b) { @"left"!(x) | @"right"!(y) } } |
  f!("c", "d")
}"#;

#[derive(Debug, Default)]
struct Tally {
    fired: usize,
    same_hash: usize,
    different_hash: usize,
    replay_evaluation_errors: usize,
    replay_data_errors: usize,
}

fn name(value: &str) -> models::rhoapi::Par { new_gstring_par(value.to_string(), Vec::new(), false) }

async fn play_then_replay(sends: &str, deploy: &str) -> Tally {
    let mut tally = Tally::default();
    for _ in 0..RUNS {
        let mut kvm = InMemoryStoreManager::new();
        let store = kvm.r_space_stores().await.unwrap();
        let (mut runtime, mut replay_runtime, _) =
            create_runtimes(store, false, &mut Vec::new()).await;
        let phlo = Cost::create(i64::MAX, "same-channel join replay".to_string());

        let sent = runtime
            .evaluate(
                sends,
                phlo.clone(),
                HashMap::new(),
                Blake2b512Random::create_from_bytes(&[1]),
            )
            .await
            .unwrap();
        assert!(sent.errors.is_empty(), "{:?}", sent.errors);
        let pre_state = runtime.create_checkpoint().await;

        let rand = Blake2b512Random::create_from_bytes(&[2]);
        let play = runtime
            .evaluate(deploy, phlo.clone(), HashMap::new(), rand.clone())
            .await
            .unwrap();
        assert!(play.errors.is_empty(), "{:?}", play.errors);
        let left = runtime.get_data(&name("left")).await.len();
        let right = runtime.get_data(&name("right")).await.len();
        assert_eq!(left, right);
        if left == 1 {
            tally.fired += 1;
        }
        let post_state = runtime.create_checkpoint().await;

        replay_runtime.reset(&pre_state.root).await.unwrap();
        replay_runtime.rig(post_state.log).await.unwrap();
        let replay = replay_runtime
            .evaluate(deploy, phlo, HashMap::new(), rand)
            .await;
        let replay_failed = match replay {
            Ok(result) => !result.errors.is_empty(),
            Err(_) => true,
        };
        if replay_failed {
            tally.replay_evaluation_errors += 1;
            continue;
        }
        if replay_runtime.check_replay_data().await.is_err() {
            tally.replay_data_errors += 1;
            continue;
        }
        let replay_post_state = replay_runtime.create_checkpoint().await;
        if replay_post_state.root == post_state.root {
            tally.same_hash += 1;
        } else {
            tally.different_hash += 1;
        }
    }
    println!("{tally:?}");
    tally
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_compiler_refuses_a_join_that_names_one_channel_twice() {
    let mut kvm = InMemoryStoreManager::new();
    let store = kvm.r_space_stores().await.unwrap();
    let (mut runtime, _, _) = create_runtimes(store, false, &mut Vec::new()).await;
    let result = runtime
        .evaluate(
            LITERAL_JOIN,
            Cost::create(i64::MAX, "same-channel join replay".to_string()),
            HashMap::new(),
            Blake2b512Random::create_from_bytes(&[2]),
        )
        .await
        .unwrap();
    let errors = format!("{:?}", result.errors);
    assert!(errors.contains("Receiving on the same channels"), "{errors}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_join_whose_names_resolve_to_one_channel_never_fires_and_replays_to_the_same_state() {
    let tally = play_then_replay(SENDS_ON_ONE_CHANNEL, ALIASED_JOIN).await;
    assert_eq!(tally.fired, 0, "{tally:?}");
    assert_eq!(tally.same_hash, RUNS, "{tally:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_join_on_two_channels_fires_and_replays_to_the_same_state() {
    let tally = play_then_replay(SENDS_ON_TWO_CHANNELS, TWO_CHANNEL_JOIN).await;
    assert_eq!(tally.fired, RUNS, "{tally:?}");
    assert_eq!(tally.same_hash, RUNS, "{tally:?}");
}
