use std::collections::BTreeSet;
use std::sync::Arc;

use proptest::prelude::*;
use rspace_plus_plus::rspace::errors::RSpaceError;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::history::history_repository::HistoryRepositoryInstances;
use rspace_plus_plus::rspace::hot_store::{HotStoreInstances, HotStoreState};
use rspace_plus_plus::rspace::r#match::Match;
use rspace_plus_plus::rspace::replay_rspace::ReplayRSpace;
use rspace_plus_plus::rspace::reporting_rspace::{ReportBatch, ReportingEvent, ReportingRspace};
use rspace_plus_plus::rspace::rspace::RSpace;
use rspace_plus_plus::rspace::rspace_interface::ISpace;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use rspace_plus_plus::rspace::trace::event::Event;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq, Eq, Hash)]
enum Pattern {
    #[default]
    Wildcard,
}

#[derive(Clone)]
struct StringMatch;

impl Match<Pattern, String, String> for StringMatch {
    fn pattern_size(&self, _: &Pattern) -> usize { 1 }

    fn data_size(&self, a: &String) -> usize { a.len() }

    fn get(&self, _: &Pattern, a: &String) -> Option<String> { Some(a.clone()) }
}

const CHANNELS: [&str; 3] = ["a", "b", "c"];
const DATA: [&str; 2] = ["x", "y"];

#[derive(Clone, Debug)]
enum Op {
    Produce {
        channel: usize,
        datum: usize,
        persist: bool,
    },
    Consume {
        channels: Vec<usize>,
        continuation: usize,
        persist: bool,
    },
}

#[derive(Clone, Debug)]
enum Divergence {
    None,
    Drop { deploy: usize, index: usize },
    Extra { deploy: usize, op: Op },
}

type Report = Vec<ReportBatch<String, Pattern, String, String>>;

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        (0..CHANNELS.len(), 0..DATA.len(), any::<bool>()).prop_map(|(channel, datum, persist)| {
            Op::Produce {
                channel,
                datum,
                persist,
            }
        }),
        (proptest::sample::subsequence(vec![0usize, 1, 2], 1..=2), 0..3usize, any::<bool>())
            .prop_map(|(channels, continuation, persist)| Op::Consume {
                channels,
                continuation,
                persist,
            }),
    ]
}

fn block() -> impl Strategy<Value = Vec<Vec<Op>>> {
    proptest::collection::vec(proptest::collection::vec(op(), 0..5), 1..4)
}

fn divergence() -> impl Strategy<Value = Divergence> {
    prop_oneof![
        3 => Just(Divergence::None),
        1 => (0..4usize, 0..5usize).prop_map(|(deploy, index)| Divergence::Drop { deploy, index }),
        1 => (0..4usize, op()).prop_map(|(deploy, op)| Divergence::Extra { deploy, op }),
    ]
}

async fn apply<S: ISpace<String, Pattern, String, String>>(
    space: &S,
    op: &Op,
    tag: Option<usize>,
) -> String {
    let suffix = tag.map(|tag| tag.to_string()).unwrap_or_default();
    match op {
        Op::Produce {
            channel,
            datum,
            persist,
        } => format!(
            "{:?}",
            space
                .produce(
                    CHANNELS[*channel].to_string(),
                    format!("{}{suffix}", DATA[*datum]),
                    *persist
                )
                .await
        ),
        Op::Consume {
            channels,
            continuation,
            persist,
        } => format!(
            "{:?}",
            space
                .consume(
                    channels.iter().map(|c| CHANNELS[*c].to_string()).collect(),
                    vec![Pattern::Wildcard; channels.len()],
                    format!("k{continuation}{suffix}"),
                    *persist,
                    BTreeSet::new(),
                )
                .await
        ),
    }
}

fn replayed(
    deploys: &[Vec<(Op, Option<usize>)>],
    divergence: &Divergence,
    unique: bool,
) -> Vec<Vec<(Op, Option<usize>)>> {
    let mut deploys = deploys.to_vec();
    match divergence {
        Divergence::None => {}
        Divergence::Drop { deploy, index } => {
            if let Some(ops) = deploys.get_mut(*deploy) {
                if *index < ops.len() {
                    ops.remove(*index);
                }
            }
        }
        Divergence::Extra { deploy, op } => {
            if let Some(ops) = deploys.get_mut(*deploy) {
                ops.push((op.clone(), unique.then_some(usize::MAX)));
            }
        }
    }
    deploys
}

fn comms(report: &[Report]) -> usize {
    report
        .iter()
        .flatten()
        .flat_map(|batch| batch.events.iter())
        .filter(|event| matches!(event, ReportingEvent::ReportingComm(_)))
        .count()
}

fn normalized<T>(result: Result<T, RSpaceError>) -> Result<T, RSpaceError> {
    result.map_err(|error| match error {
        RSpaceError::UnusedCommEvent {
            leftover_count,
            mut leftover,
        } => {
            if leftover_count > leftover.len() {
                leftover.clear();
            }
            leftover.sort();
            RSpaceError::UnusedCommEvent {
                leftover_count,
                leftover,
            }
        }
        error => error,
    })
}

struct Outcome {
    results: Vec<String>,
    check: Result<(), RSpaceError>,
    root: Result<(Blake2b256Hash, Vec<String>), RSpaceError>,
}

fn checkpoint(
    result: Result<rspace_plus_plus::rspace::checkpoint::Checkpoint, RSpaceError>,
    unique: bool,
) -> Result<(Blake2b256Hash, Vec<String>), RSpaceError> {
    normalized(result.map(|checkpoint| {
        let mut log: Vec<String> = checkpoint
            .log
            .iter()
            .map(|event| format!("{event:?}"))
            .collect();
        if !unique {
            log.sort();
        }
        (checkpoint.root, log)
    }))
}

fn tagged(deploys: &[Vec<Op>], unique: bool) -> Vec<Vec<(Op, Option<usize>)>> {
    let mut next = 0;
    deploys
        .iter()
        .map(|ops| {
            ops.iter()
                .map(|op| {
                    next += 1;
                    (op.clone(), unique.then_some(next))
                })
                .collect()
        })
        .collect()
}

async fn run_case(
    deploys: Vec<Vec<Op>>,
    divergence: Divergence,
    unique: bool,
) -> (Outcome, Outcome) {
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
    let play = RSpace::apply(
        history_repo.clone(),
        HotStoreInstances::create_from_hs_and_hr(
            HotStoreState::<String, Pattern, String, String>::default(),
            history_reader.base(),
        ),
        Arc::new(Box::new(StringMatch)),
    );
    let node_replay_space: ReplayRSpace<String, Pattern, String, String> = ReplayRSpace::apply(
        history_repo.clone(),
        Arc::new(HotStoreInstances::create_from_hr(history_reader.base())),
        Arc::new(Box::new(StringMatch)),
    );

    for op in [
        Op::Produce {
            channel: 0,
            datum: 0,
            persist: true,
        },
        Op::Consume {
            channels: vec![1],
            continuation: 2,
            persist: false,
        },
    ] {
        apply(&play, &op, Some(0)).await;
    }
    let pre_state = play.create_checkpoint().await.unwrap().root;
    let played_ops = tagged(&deploys, unique);
    for (op, tag) in played_ops.iter().flatten() {
        apply(&play, op, *tag).await;
    }
    let played = play.create_checkpoint().await.unwrap();
    let recorded_comms = played
        .log
        .iter()
        .filter(|event| matches!(event, Event::Comm(_)))
        .count();

    let plain = node_replay_space.spawn(&pre_state).unwrap();
    let capturing = ReportingRspace::spawn_from(&node_replay_space, &pre_state).unwrap();
    let reporter = ReportingRspace::apply(
        history_repo.clone(),
        Arc::new(HotStoreInstances::create_from_hr(history_reader.base())),
        Arc::new(Box::new(StringMatch)),
    );
    plain.rig(played.log.clone()).await.unwrap();
    capturing.rig(played.log.clone()).await.unwrap();
    reporter
        .rig_and_reset(pre_state.clone(), played.log.clone())
        .await
        .unwrap();

    let mut off = Outcome {
        results: Vec::new(),
        check: Ok(()),
        root: Ok((pre_state.clone(), Vec::new())),
    };
    let mut on = Outcome {
        results: Vec::new(),
        check: Ok(()),
        root: Ok((pre_state.clone(), Vec::new())),
    };
    let mut reported = Vec::new();
    let mut captured: Vec<Report> = Vec::new();
    let mut replayed_reports: Vec<Report> = Vec::new();
    for ops in replayed(&played_ops, &divergence, unique) {
        for (op, tag) in &ops {
            off.results.push(apply(&plain, op, *tag).await);
            on.results.push(apply(&capturing, op, *tag).await);
            reported.push(apply(&reporter, op, *tag).await);
        }
        captured.push(capturing.get_report().unwrap());
        replayed_reports.push(reporter.get_report().unwrap());
    }
    off.check = normalized(plain.check_replay_data().await);
    on.check = normalized(capturing.check_replay_data().await);
    off.root = checkpoint(plain.create_checkpoint().await, unique);
    on.root = checkpoint(capturing.create_checkpoint().await, unique);

    assert_eq!(on.check, off.check, "replay data check");
    assert_eq!(on.root, off.root, "post-state");
    assert_eq!(comms(&captured), comms(&replayed_reports), "captured COMM events");
    if unique {
        assert_eq!(on.results, off.results, "operation results");
        assert_eq!(reported, off.results, "on-demand reporter results");
        assert_eq!(captured, replayed_reports, "captured report");
    }
    if matches!(divergence, Divergence::None) {
        assert_eq!(off.check, Ok(()));
        assert_eq!(off.root.as_ref().map(|(root, _)| root.clone()), Ok(played.root.clone()));
        assert_eq!(comms(&captured), recorded_comms);
    }
    (off, on)
}

fn run_blocking(deploys: Vec<Vec<Op>>, divergence: Divergence, unique: bool) {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(run_case(deploys, divergence, unique));
}

proptest! {
    #[test]
    fn capture_replay_is_bisimilar_to_plain_replay(deploys in block(), divergence in divergence()) {
        run_blocking(deploys, divergence, true);
    }

    #[test]
    fn capture_replay_keeps_the_post_state_of_plain_replay(deploys in block(), divergence in divergence()) {
        run_blocking(deploys, divergence, false);
    }
}

#[tokio::test]
async fn a_replay_that_skips_a_recorded_comm_fails_the_same_way_with_capture() {
    let deploys = vec![vec![
        Op::Consume {
            channels: vec![0],
            continuation: 0,
            persist: false,
        },
        Op::Produce {
            channel: 0,
            datum: 0,
            persist: false,
        },
    ]];
    let (off, on) = run_case(
        deploys,
        Divergence::Drop {
            deploy: 0,
            index: 0,
        },
        true,
    )
    .await;
    for outcome in [&off, &on] {
        assert!(
            matches!(
                outcome.check,
                Err(RSpaceError::UnusedCommEvent {
                    leftover_count: 1,
                    ..
                })
            ),
            "{:?}",
            outcome.check
        );
    }
}
