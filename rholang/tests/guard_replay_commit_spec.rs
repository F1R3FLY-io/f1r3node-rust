use std::collections::HashMap;
use std::sync::Arc;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use crypto::rust::public_key::PublicKey;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{
    BindPattern, GDeployerId, GUnforgeable, ListParWithRandom, Par, TaggedContinuation,
};
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::external_services::ExternalServices;
use rholang::rust::interpreter::matcher::r#match::Matcher;
use rholang::rust::interpreter::rho_runtime::{
    create_replay_rho_runtime, create_rho_runtime, RhoRuntime, RhoRuntimeImpl,
};
use rholang::rust::interpreter::rho_type::RhoString;
use rholang::rust::interpreter::system_processes::DeployData;
use rspace_plus_plus::rspace::guard_pass::{GuardBudget, GuardWork};
use rspace_plus_plus::rspace::r#match::Match;
use rspace_plus_plus::rspace::rspace::RSpace;
use rspace_plus_plus::rspace::search_charge::GuardSize;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

struct CommitsAnything;

impl Match<BindPattern, ListParWithRandom, TaggedContinuation> for CommitsAnything {
    fn get(&self, p: &BindPattern, a: &ListParWithRandom) -> Option<ListParWithRandom> {
        Matcher.get(p, a)
    }

    fn pattern_size(&self, p: &BindPattern) -> usize { Matcher.pattern_size(p) }

    fn data_size(&self, a: &ListParWithRandom) -> usize { Matcher.data_size(a) }

    fn guard_size(&self, k: &TaggedContinuation) -> Option<GuardSize> { Matcher.guard_size(k) }

    fn check_commit(&self, _k: &TaggedContinuation, _matched: &[ListParWithRandom]) -> bool { true }

    fn admits_waiting(&self, k: &TaggedContinuation) -> bool { Matcher.admits_waiting(k) }

    fn charges_guard(&self, k: &TaggedContinuation) -> bool { Matcher.charges_guard(k) }

    fn guard_budget(&self, k: &TaggedContinuation) -> GuardBudget { Matcher.guard_budget(k) }

    fn guard_charge(&self, k: &TaggedContinuation, phlo: i64) -> bool {
        Matcher.guard_charge(k, phlo)
    }

    fn is_starved(&self, k: &TaggedContinuation) -> bool { Matcher.is_starved(k) }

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

type Space = RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>;

async fn leader_and_follower(
    honest_leader: bool,
    recorded: bool,
) -> (RhoRuntimeImpl, RhoRuntimeImpl) {
    let mut kvm = InMemoryStoreManager::new();
    let stores = kvm.r_space_stores().await.unwrap();
    let (space, _) = if honest_leader {
        Space::create_with_replay(stores.clone(), Arc::new(Box::new(Matcher))).unwrap()
    } else {
        Space::create_with_replay(stores.clone(), Arc::new(Box::new(CommitsAnything))).unwrap()
    };
    let (_, replay) = Space::create_with_replay(stores, Arc::new(Box::new(Matcher))).unwrap();
    let leader = create_rho_runtime(
        space,
        Arc::new(HashMap::new()),
        true,
        &mut Vec::new(),
        ExternalServices::noop(),
    )
    .await
    .expect("the leader runtime starts");
    let follower = create_replay_rho_runtime(
        replay,
        Arc::new(HashMap::new()),
        true,
        &mut Vec::new(),
        ExternalServices::noop(),
    )
    .await
    .expect("the follower runtime starts");
    for runtime in [&leader, &follower] {
        runtime.cost.set(Cost::unsafe_max());
        runtime.set_seal_records(recorded);
    }
    (leader, follower)
}

const ALICE: [u8; 65] = [4; 65];

fn deployer_env() -> HashMap<String, Par> {
    let id = Par::default().with_unforgeables(vec![GUnforgeable {
        unf_instance: Some(UnfInstance::GDeployerIdBody(GDeployerId {
            public_key: ALICE.to_vec(),
        })),
    }]);
    HashMap::from([("rho:system:deployerId".to_string(), id)])
}

async fn run(runtime: &RhoRuntimeImpl, term: &str, seed: u8) {
    runtime
        .set_deploy_data(DeployData {
            timestamp: 1,
            deployer_id: PublicKey::from_bytes(&ALICE),
            deploy_id: vec![seed],
            cosigners: vec![],
            phlo_price: 0,
            phlo_limit: 0,
        })
        .await;
    let result = runtime
        .evaluate(
            term,
            Cost::unsafe_max(),
            deployer_env(),
            Blake2b512Random::create_from_bytes(&[seed; 32]),
        )
        .await
        .expect("the deploy evaluates");
    assert!(
        result.errors.is_empty(),
        "deploy errors: {:?}",
        result.errors
    );
}

async fn fired(runtime: &RhoRuntimeImpl) -> usize {
    runtime
        .get_data(&RhoString::create_par("fired".to_string()))
        .await
        .len()
}

const RECEIVE: &str = r#"for (@r <- @"c" where r > 2) { @"fired"!(r) }"#;

struct Replayed {
    leader_fired: usize,
    follower_fired: usize,
    refusal: Option<String>,
    same_root: bool,
}

async fn play_then_replay(honest_leader: bool, recorded: bool, datum: i64) -> Replayed {
    let send = format!(r#"@"c"!({datum})"#);
    play_then_replay_of(honest_leader, recorded, &send, RECEIVE).await
}

async fn play_then_replay_of(
    honest_leader: bool,
    recorded: bool,
    send: &str,
    receive: &str,
) -> Replayed {
    let (mut leader, mut follower) = leader_and_follower(honest_leader, recorded).await;
    let before = leader.create_checkpoint().await;
    let deploys = [send.to_string(), receive.to_string()];
    for (index, term) in deploys.iter().enumerate() {
        run(&leader, term, index as u8 + 1).await;
    }
    let leader_fired = fired(&leader).await;
    let played = leader.create_checkpoint().await;

    follower.reset(&before.root).await.unwrap();
    follower.rig(played.log).await.unwrap();
    for (index, term) in deploys.iter().enumerate() {
        run(&follower, term, index as u8 + 1).await;
    }
    let refusal = follower
        .check_replay_data()
        .await
        .err()
        .map(|error| format!("{error:?}"));
    let follower_fired = fired(&follower).await;
    let same_root = match refusal {
        None => follower.create_checkpoint().await.root == played.root,
        Some(_) => false,
    };
    Replayed {
        leader_fired,
        follower_fired,
        refusal,
        same_root,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_recorded_comm_whose_guard_does_not_hold_is_refused_on_replay() {
    for recorded in [false, true] {
        let outcome = play_then_replay(false, recorded, 1).await;
        assert_eq!(
            outcome.leader_fired, 1,
            "the leader that commits anything records the COMM"
        );
        assert_eq!(outcome.follower_fired, 0, "replay does not make the COMM");
        let refusal = outcome.refusal.expect("replay refuses the log");
        assert!(refusal.contains("UnusedCommEvent"), "{refusal}");
        assert!(!outcome.same_root);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_recorded_comm_whose_guard_holds_replays_to_the_same_root() {
    for recorded in [false, true] {
        for honest_leader in [true, false] {
            let outcome = play_then_replay(honest_leader, recorded, 5).await;
            assert_eq!((outcome.leader_fired, outcome.follower_fired), (1, 1));
            assert_eq!(outcome.refusal, None);
            assert!(outcome.same_root);
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_honest_leader_records_no_comm_for_a_guard_that_does_not_hold() {
    for recorded in [false, true] {
        let outcome = play_then_replay(true, recorded, 1).await;
        assert_eq!((outcome.leader_fired, outcome.follower_fired), (0, 0));
        assert_eq!(outcome.refusal, None);
        assert!(outcome.same_root);
    }
}

const BOUND_OUTSIDE: &str =
    r#"match "ab".hexToBytes() { k => for (@x <- @"c" where x == k) { @"fired"!(true) } }"#;
const BOUND_OUTSIDE_HOLDS: &str = r#"@"c"!("ab".hexToBytes())"#;
const BOUND_OUTSIDE_DOES_NOT_HOLD: &str = r#"@"c"!("cd".hexToBytes())"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_byte_array_bound_outside_the_receive_is_compared_on_play_and_on_replay() {
    for recorded in [true, false] {
        for honest_leader in [true, false] {
            let outcome =
                play_then_replay_of(honest_leader, recorded, BOUND_OUTSIDE_HOLDS, BOUND_OUTSIDE)
                    .await;
            assert_eq!(
                (outcome.leader_fired, outcome.follower_fired),
                (1, 1),
                "seal records {recorded}"
            );
            assert_eq!(outcome.refusal, None, "seal records {recorded}");
            assert!(outcome.same_root, "seal records {recorded}");
        }
        let outcome =
            play_then_replay_of(true, recorded, BOUND_OUTSIDE_DOES_NOT_HOLD, BOUND_OUTSIDE).await;
        assert_eq!(
            (outcome.leader_fired, outcome.follower_fired),
            (0, 0),
            "seal records {recorded}"
        );
        assert_eq!(outcome.refusal, None, "seal records {recorded}");
        assert!(outcome.same_root, "seal records {recorded}");
        let outcome =
            play_then_replay_of(false, recorded, BOUND_OUTSIDE_DOES_NOT_HOLD, BOUND_OUTSIDE).await;
        assert_eq!(outcome.follower_fired, 0, "seal records {recorded}");
        let refusal = outcome.refusal.expect("replay refuses the log");
        assert!(
            refusal.contains("UnusedCommEvent"),
            "seal records {recorded}: {refusal}"
        );
        assert!(!outcome.same_root, "seal records {recorded}");
    }
}

const THE_EXAMPLE: &str = r#"match [1, 2, 3, 4] { targetColl =>
  for (@((a, b), coll) <- @"c" where (a ++ b ++ coll) == targetColl) { @"fired"!(true) }
}"#;

const WITH_OPERATORS: [(&str, &str, &str); 12] = [
    (
        THE_EXAMPLE,
        r#"@"c"!((([1], [2]), [3, 4]))"#,
        r#"@"c"!((([1], [2]), [3, 5]))"#,
    ),
    (
        r#"for (@(a, b) <- @"c" where (a ++ b) == "abcd") { @"fired"!(true) }"#,
        r#"@"c"!(("ab", "cd"))"#,
        r#"@"c"!(("ab", "cX"))"#,
    ),
    (
        r#"for (@(a, b) <- @"c" where (a * b) > 10i32) { @"fired"!(true) }"#,
        r#"@"c"!((4i32, 3i32))"#,
        r#"@"c"!((3i32, 3i32))"#,
    ),
    (
        r#"for (@(a, b) <- @"c" where (a / b) == 3.5f64) { @"fired"!(true) }"#,
        r#"@"c"!((7.0f64, 2.0f64))"#,
        r#"@"c"!((7.0f64, 4.0f64))"#,
    ),
    (
        r#"for (@(a, b) <- @"c" where (a - b) < 0n) { @"fired"!(true) }"#,
        r#"@"c"!((2n, 3n))"#,
        r#"@"c"!((3n, 2n))"#,
    ),
    (
        r#"for (@(a, b) <- @"c" where (-a) < b) { @"fired"!(true) }"#,
        r#"@"c"!((7.5f32, 0.0f32))"#,
        r#"@"c"!((-7.5f32, 0.0f32))"#,
    ),
    (
        r#"for (@(a, b) <- @"c" where (a + b) > 0) { @"fired"!(true) }"#,
        r#"@"c"!((9223372036854775806, 1))"#,
        r#"@"c"!((9223372036854775807, 1))"#,
    ),
    (
        r#"for (@(a, b) <- @"c" where not ((a + b) > 0)) { @"fired"!(true) }"#,
        r#"@"c"!((-5, 1))"#,
        r#"@"c"!((9223372036854775807, 1))"#,
    ),
    (
        r#"for (@(a, b) <- @"c" where (a - b) == 255u8) { @"fired"!(true) }"#,
        r#"@"c"!((255u8, 0u8))"#,
        r#"@"c"!((0u8, 1u8))"#,
    ),
    (
        r#"for (@(a, b) <- @"c" where not (a < b)) { @"fired"!(true) }"#,
        r#"@"c"!((2.5f64, 1.5f64))"#,
        r#"@"c"!((0.0f64 / 0.0f64, 1.5f64))"#,
    ),
    (
        r#"for (@(a, b) <- @"c" where a != b) { @"fired"!(true) }"#,
        r#"@"c"!((2.5f64, 1.5f64))"#,
        r#"@"c"!((0.0f64 / 0.0f64, 1.5f64))"#,
    ),
    (
        r#"for (@(a, b) <- @"c" where (-a) != b) { @"fired"!(true) }"#,
        r#"@"c"!((7, 7))"#,
        r#"@"c"!((7u8, 7u8))"#,
    ),
];

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_recorded_comm_whose_guard_with_an_operator_does_not_hold_is_refused_on_replay() {
    for (receive, _, send) in WITH_OPERATORS {
        let outcome = play_then_replay_of(false, true, send, receive).await;
        assert_eq!(
            outcome.leader_fired, 1,
            "{receive}, {send}: the leader records the COMM"
        );
        assert_eq!(outcome.follower_fired, 0, "{receive}, {send}");
        let refusal = outcome.refusal.expect("replay refuses the log");
        assert!(
            refusal.contains("UnusedCommEvent"),
            "{receive}, {send}: {refusal}"
        );
        assert!(!outcome.same_root);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_guard_with_an_operator_plays_and_replays_to_the_same_root() {
    for (receive, holds, does_not_hold) in WITH_OPERATORS {
        for honest_leader in [true, false] {
            let outcome = play_then_replay_of(honest_leader, true, holds, receive).await;
            assert_eq!(
                (outcome.leader_fired, outcome.follower_fired),
                (1, 1),
                "{receive}, {holds}"
            );
            assert_eq!(outcome.refusal, None, "{receive}, {holds}");
            assert!(outcome.same_root, "{receive}, {holds}");
        }
        let outcome = play_then_replay_of(true, true, does_not_hold, receive).await;
        assert_eq!(
            (outcome.leader_fired, outcome.follower_fired),
            (0, 0),
            "{receive}, {does_not_hold}"
        );
        assert_eq!(outcome.refusal, None, "{receive}, {does_not_hold}");
        assert!(outcome.same_root, "{receive}, {does_not_hold}");
    }
}

const BUILTIN: [(&str, &str, &str); 11] = [
    (
        r#"for (@(a, b) <- @"c" where (a + b) == Set(1, 2)) { @"fired"!(true) }"#,
        r#"@"c"!((Set(1), 2))"#,
        r#"@"c"!((Set(1), 3))"#,
    ),
    (
        r#"for (@(a, b) <- @"c" where (a - b) == Set(1)) { @"fired"!(true) }"#,
        r#"@"c"!((Set(1, 2), 2))"#,
        r#"@"c"!((Set(1, 2), 1))"#,
    ),
    (
        r#"for (@(a, b) <- @"c" where (a - b) == {1: 2}) { @"fired"!(true) }"#,
        r#"@"c"!(({1: 2, 3: 4}, 3))"#,
        r#"@"c"!(({1: 2, 3: 4}, 1))"#,
    ),
    (
        r#"for (@(a, b) <- @"c" where (a ++ b) == Set(1, 2)) { @"fired"!(true) }"#,
        r#"@"c"!((Set(1), Set(2)))"#,
        r#"@"c"!((Set(1), Set(3)))"#,
    ),
    (
        r#"for (@(a, b) <- @"c" where (a ++ b) == {1: 2, 3: 4}) { @"fired"!(true) }"#,
        r#"@"c"!(({1: 2}, {3: 4}))"#,
        r#"@"c"!(({1: 2}, {3: 5}))"#,
    ),
    (
        r#"for (@(a, b) <- @"c" where (a -- b) == Set(1, 3)) { @"fired"!(true) }"#,
        r#"@"c"!((Set(1, 2, 3), Set(2)))"#,
        r#"@"c"!((Set(1, 2, 3), Set(1)))"#,
    ),
    (
        r#"for (@(a, b) <- @"c" where (a %% b) == "hi x") { @"fired"!(true) }"#,
        r#"@"c"!(("hi ${n}", {"n": "x"}))"#,
        r#"@"c"!(("hi ${n}", {"n": "y"}))"#,
    ),
    (
        r#"for (@(a, b) <- @"c" where a matches [_, _]) { @"fired"!(true) }"#,
        r#"@"c"!(([1, 2], 0))"#,
        r#"@"c"!(([1, 2, 3], 0))"#,
    ),
    (
        r#"for (@(a, b) <- @"c" where a matches 5) { @"fired"!(true) }"#,
        r#"@"c"!((5, 0))"#,
        r#"@"c"!((@0!(1), 0))"#,
    ),
    (
        r#"for (@(a, b) <- @"c" where not (a matches _)) { @"fired"!(true) }"#,
        r#"@"c"!((5, 0))"#,
        r#"@"c"!((5, 0))"#,
    ),
    (
        r#"for (@(a, b) <- @"c" where (a -- b) == Set() or true) { @"fired"!(true) }"#,
        r#"@"c"!((Set(1), Set(1)))"#,
        r#"@"c"!(([1], Set(1)))"#,
    ),
];

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_guard_with_a_builtin_operator_or_matches_plays_and_replays_in_both_seal_modes() {
    for recorded in [true, false] {
        for (index, (receive, holds, does_not_hold)) in BUILTIN.iter().enumerate() {
            let always_false = index == 9;
            if !always_false {
                for honest_leader in [true, false] {
                    let outcome =
                        play_then_replay_of(honest_leader, recorded, holds, receive).await;
                    assert_eq!(
                        (outcome.leader_fired, outcome.follower_fired),
                        (1, 1),
                        "seal records {recorded}, {receive}"
                    );
                    assert_eq!(outcome.refusal, None, "seal records {recorded}, {receive}");
                    assert!(outcome.same_root, "seal records {recorded}, {receive}");
                }
            }
            let outcome = play_then_replay_of(true, recorded, does_not_hold, receive).await;
            assert_eq!(
                (outcome.leader_fired, outcome.follower_fired),
                (0, 0),
                "seal records {recorded}, {receive}"
            );
            assert_eq!(outcome.refusal, None, "seal records {recorded}, {receive}");
            assert!(outcome.same_root, "seal records {recorded}, {receive}");
            let outcome = play_then_replay_of(false, recorded, does_not_hold, receive).await;
            assert_eq!(
                outcome.follower_fired, 0,
                "seal records {recorded}, {receive}"
            );
            let refusal = outcome.refusal.expect("replay refuses the log");
            assert!(
                refusal.contains("UnusedCommEvent"),
                "seal records {recorded}, {receive}: {refusal}"
            );
            assert!(!outcome.same_root, "seal records {recorded}, {receive}");
        }
    }
}
