use std::collections::BTreeSet;
use std::sync::Arc;

use rspace_plus_plus::rspace::history::history_repository::HistoryRepositoryInstances;
use rspace_plus_plus::rspace::hot_store::{HotStoreInstances, HotStoreState};
use rspace_plus_plus::rspace::r#match::Match;
use rspace_plus_plus::rspace::replay_rspace::ReplayRSpace;
use rspace_plus_plus::rspace::rspace::RSpace;
use rspace_plus_plus::rspace::rspace_interface::ISpace;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use serde::{Deserialize, Serialize};

const ONLY_A: &str = "guard:only-a";
const ASCENDING: &str = "guard:ascending";
const UNGUARDED: &str = "unguarded";

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq, Eq, Hash)]
enum Pattern {
    #[default]
    Wildcard,
}

#[derive(Clone)]
struct Lax;

impl Match<Pattern, String, String> for Lax {
    fn get(&self, _: &Pattern, a: &String) -> Option<String> { Some(a.clone()) }

    fn pattern_size(&self, _: &Pattern) -> usize { 1 }

    fn data_size(&self, a: &String) -> usize { a.len() }
}

#[derive(Clone)]
struct Guarded;

impl Match<Pattern, String, String> for Guarded {
    fn get(&self, _: &Pattern, a: &String) -> Option<String> { Some(a.clone()) }

    fn pattern_size(&self, _: &Pattern) -> usize { 1 }

    fn data_size(&self, a: &String) -> usize { a.len() }

    fn check_commit(&self, k: &String, matched: &[String]) -> bool {
        match k.as_str() {
            ONLY_A => matched.iter().all(|a| a == "a"),
            ASCENDING => matched.windows(2).all(|pair| pair[0] < pair[1]),
            _ => true,
        }
    }
}

type Spaces =
    (RSpace<String, Pattern, String, String>, ReplayRSpace<String, Pattern, String, String>);

async fn fixture<M, N>(play: M, replay: N) -> Spaces
where
    M: Match<Pattern, String, String> + 'static,
    N: Match<Pattern, String, String> + 'static,
{
    let mut kvm = InMemoryStoreManager::new();
    let store = kvm.r_space_stores().await.unwrap();
    let history_repo = Arc::new(
        HistoryRepositoryInstances::<String, Pattern, String, String>::lmdb_repository(
            store.history.clone(),
            store.roots.clone(),
            store.cold.clone(),
        )
        .unwrap(),
    );
    let history_reader = history_repo
        .get_history_reader(&history_repo.root())
        .unwrap();
    let hot_store = HotStoreInstances::create_from_hs_and_hr(
        HotStoreState::<String, Pattern, String, String>::default(),
        history_reader.base(),
    );
    let space = RSpace::apply(history_repo.clone(), hot_store, Arc::new(Box::new(play)));
    let replay_store = HotStoreInstances::create_from_hs_and_hr(
        HotStoreState::<String, Pattern, String, String>::default(),
        history_reader.base(),
    );
    let replay_space: ReplayRSpace<String, Pattern, String, String> =
        ReplayRSpace::apply(history_repo, Arc::new(replay_store), Arc::new(Box::new(replay)));
    (space, replay_space)
}

async fn join_bindings<S>(space: &S, sends: &[&str], continuation: &str) -> Option<Vec<String>>
where S: ISpace<String, Pattern, String, String> {
    for datum in sends {
        let sent = space
            .produce("c".to_string(), datum.to_string(), false)
            .await
            .unwrap();
        assert!(sent.is_none());
    }
    space
        .consume(
            vec!["c".to_string(), "c".to_string()],
            vec![Pattern::Wildcard, Pattern::Wildcard],
            continuation.to_string(),
            false,
            BTreeSet::new(),
        )
        .await
        .unwrap()
        .map(|(_, results)| {
            results
                .into_iter()
                .map(|result| result.matched_datum)
                .collect()
        })
}

#[tokio::test]
async fn t3_replay_accepts_a_true_guard_when_the_receive_arrives() {
    let (space, replay_space) = fixture(Guarded, Guarded).await;
    let empty_point = space.create_checkpoint().await.unwrap();

    let sent = space
        .produce("ch".to_string(), "a".to_string(), false)
        .await
        .unwrap();
    let received = space
        .consume(
            vec!["ch".to_string()],
            vec![Pattern::Wildcard],
            ONLY_A.to_string(),
            false,
            BTreeSet::new(),
        )
        .await
        .unwrap();
    let rig_point = space.create_checkpoint().await.unwrap();
    assert!(sent.is_none());
    assert!(received.is_some());

    replay_space
        .rig_and_reset(empty_point.root, rig_point.log)
        .await
        .unwrap();
    let replay_sent = replay_space
        .produce("ch".to_string(), "a".to_string(), false)
        .await
        .unwrap();
    let replay_received = replay_space
        .consume(
            vec!["ch".to_string()],
            vec![Pattern::Wildcard],
            ONLY_A.to_string(),
            false,
            BTreeSet::new(),
        )
        .await
        .unwrap();
    assert!(replay_sent.is_none());
    assert!(replay_received.is_some());
    assert!(replay_space.replay_data.lock().unwrap().is_empty());
}

#[tokio::test]
async fn t4_replay_refuses_a_false_guard_when_the_send_arrives() {
    let (space, replay_space) = fixture(Lax, Guarded).await;
    let empty_point = space.create_checkpoint().await.unwrap();

    let received = space
        .consume(
            vec!["ch".to_string()],
            vec![Pattern::Wildcard],
            ONLY_A.to_string(),
            false,
            BTreeSet::new(),
        )
        .await
        .unwrap();
    let sent = space
        .produce("ch".to_string(), "b".to_string(), false)
        .await
        .unwrap();
    let rig_point = space.create_checkpoint().await.unwrap();
    assert!(received.is_none());
    assert!(sent.is_some());

    replay_space
        .rig_and_reset(empty_point.root, rig_point.log)
        .await
        .unwrap();
    let replay_received = replay_space
        .consume(
            vec!["ch".to_string()],
            vec![Pattern::Wildcard],
            ONLY_A.to_string(),
            false,
            BTreeSet::new(),
        )
        .await
        .unwrap();
    let replay_sent = replay_space
        .produce("ch".to_string(), "b".to_string(), false)
        .await;
    assert!(replay_received.is_none());
    assert!(!matches!(replay_sent, Ok(Some(_))));
}

#[tokio::test]
#[ignore = "fails on ca-canary: docs/f1r3lang-ca/design/P4b-1-replay-consume-hook.md section 3.1"]
async fn t1_replay_refuses_a_false_guard_when_the_receive_arrives() {
    let (space, replay_space) = fixture(Lax, Guarded).await;
    let empty_point = space.create_checkpoint().await.unwrap();

    let sent = space
        .produce("ch".to_string(), "b".to_string(), false)
        .await
        .unwrap();
    let received = space
        .consume(
            vec!["ch".to_string()],
            vec![Pattern::Wildcard],
            ONLY_A.to_string(),
            false,
            BTreeSet::new(),
        )
        .await
        .unwrap();
    let rig_point = space.create_checkpoint().await.unwrap();
    assert!(sent.is_none());
    assert!(received.is_some());

    replay_space
        .rig_and_reset(empty_point.root, rig_point.log)
        .await
        .unwrap();
    let replay_sent = replay_space
        .produce("ch".to_string(), "b".to_string(), false)
        .await
        .unwrap();
    let replay_received = replay_space
        .consume(
            vec!["ch".to_string()],
            vec![Pattern::Wildcard],
            ONLY_A.to_string(),
            false,
            BTreeSet::new(),
        )
        .await;
    assert!(replay_sent.is_none());
    assert!(!matches!(replay_received, Ok(Some(_))));
}

#[tokio::test]
#[ignore = "fails on ca-canary: docs/f1r3lang-ca/design/P4b-1-replay-consume-hook.md section 3.2"]
async fn t2_replay_binds_a_guarded_same_channel_join_as_play_did() {
    let mut differences = Vec::new();
    for sends in [["1", "2"], ["2", "1"]] {
        let (space, replay_space) = fixture(Guarded, Guarded).await;
        let empty_point = space.create_checkpoint().await.unwrap();
        let play = join_bindings(&space, &sends, ASCENDING).await;
        let rig_point = space.create_checkpoint().await.unwrap();
        assert_eq!(play, Some(vec!["1".to_string(), "2".to_string()]));

        replay_space
            .rig_and_reset(empty_point.root, rig_point.log)
            .await
            .unwrap();
        let replay = join_bindings(&replay_space, &sends, ASCENDING).await;
        if replay != play {
            differences.push((sends, play, replay));
        }
    }
    assert!(differences.is_empty(), "play and replay bound differently: {differences:?}");
}

#[tokio::test]
#[ignore = "fails on ca-canary: docs/f1r3lang-ca/design/P4b-1-replay-consume-hook.md section 6, O-1"]
async fn t6_replay_binds_an_unguarded_same_channel_join_as_play_did() {
    let runs = 64;
    let mut differences = 0;
    for _ in 0..runs {
        let (space, replay_space) = fixture(Lax, Lax).await;
        let empty_point = space.create_checkpoint().await.unwrap();
        let play = join_bindings(&space, &["1", "2"], UNGUARDED).await;
        let rig_point = space.create_checkpoint().await.unwrap();
        assert!(play.is_some());

        replay_space
            .rig_and_reset(empty_point.root, rig_point.log)
            .await
            .unwrap();
        let replay = join_bindings(&replay_space, &["1", "2"], UNGUARDED).await;
        if replay != play {
            differences += 1;
        }
    }
    assert_eq!(differences, 0, "play and replay bound differently in {differences} of {runs} runs");
}

async fn stored_join_bindings<S>(
    space: &S,
    sends: &[&str],
    continuation: &str,
) -> Option<Vec<String>>
where
    S: ISpace<String, Pattern, String, String>,
{
    let received = space
        .consume(
            vec!["c".to_string(); sends.len()],
            vec![Pattern::Wildcard; sends.len()],
            continuation.to_string(),
            false,
            BTreeSet::new(),
        )
        .await
        .unwrap();
    assert!(received.is_none());
    let mut bindings = None;
    for datum in sends {
        let sent = space
            .produce("c".to_string(), datum.to_string(), false)
            .await
            .unwrap();
        if let Some((_, results, _)) = sent {
            assert!(bindings.is_none());
            bindings = Some(
                results
                    .into_iter()
                    .map(|result| result.matched_datum)
                    .collect(),
            );
        }
    }
    bindings
}

#[tokio::test]
async fn t2_send_arrives_replay_binds_a_guarded_same_channel_join_as_play_did() {
    let mut differences = Vec::new();
    for sends in [["1", "2"], ["2", "1"]] {
        let (space, replay_space) = fixture(Guarded, Guarded).await;
        let empty_point = space.create_checkpoint().await.unwrap();
        let play = stored_join_bindings(&space, &sends, ASCENDING).await;
        let rig_point = space.create_checkpoint().await.unwrap();
        assert_eq!(play, Some(vec!["1".to_string(), "2".to_string()]));

        replay_space
            .rig_and_reset(empty_point.root, rig_point.log)
            .await
            .unwrap();
        let replay = stored_join_bindings(&replay_space, &sends, ASCENDING).await;
        if replay != play {
            differences.push((sends, play, replay));
        }
    }
    assert!(
        differences.is_empty(),
        "play and replay bound differently: {differences:?}"
    );
}

#[tokio::test]
async fn t6_send_arrives_replay_binds_an_unguarded_same_channel_join_as_play_did() {
    let runs = 64;
    let mut differences = 0;
    for _ in 0..runs {
        let (space, replay_space) = fixture(Lax, Lax).await;
        let empty_point = space.create_checkpoint().await.unwrap();
        let play = stored_join_bindings(&space, &["1", "2"], UNGUARDED).await;
        let rig_point = space.create_checkpoint().await.unwrap();
        assert!(play.is_some());

        replay_space
            .rig_and_reset(empty_point.root, rig_point.log)
            .await
            .unwrap();
        let replay = stored_join_bindings(&replay_space, &["1", "2"], UNGUARDED).await;
        if replay != play {
            differences += 1;
        }
    }
    assert_eq!(
        differences, 0,
        "play and replay bound differently in {differences} of {runs} runs"
    );
}

#[tokio::test]
#[ignore = "fails on ca-canary: docs/f1r3lang-ca/design/P4b-1-replay-consume-hook.md section 6, O-1"]
async fn t6_send_arrives_replay_binds_an_unguarded_three_bind_join_as_play_did() {
    let runs = 64;
    let mut differences = 0;
    for _ in 0..runs {
        let (space, replay_space) = fixture(Lax, Lax).await;
        let empty_point = space.create_checkpoint().await.unwrap();
        let play = stored_join_bindings(&space, &["1", "2", "3"], UNGUARDED).await;
        let rig_point = space.create_checkpoint().await.unwrap();
        assert!(play.is_some());

        replay_space
            .rig_and_reset(empty_point.root, rig_point.log)
            .await
            .unwrap();
        let replay = stored_join_bindings(&replay_space, &["1", "2", "3"], UNGUARDED).await;
        if replay != play {
            differences += 1;
        }
    }
    assert_eq!(
        differences, 0,
        "play and replay bound differently in {differences} of {runs} runs"
    );
}
