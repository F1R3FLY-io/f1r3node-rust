use std::collections::BTreeSet;
use std::sync::Arc;

use proptest::prelude::*;
use rspace_plus_plus::rspace::errors::RSpaceError;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::history::history_repository::HistoryRepositoryInstances;
use rspace_plus_plus::rspace::hot_store::{HotStoreInstances, HotStoreState};
use rspace_plus_plus::rspace::r#match::Match;
use rspace_plus_plus::rspace::replay_rspace::ReplayRSpace;
use rspace_plus_plus::rspace::reporting_rspace::{
    ReportBatch, ReportBudget, ReportContinuations, ReportLimit, ReportingEvent, ReportingRspace,
};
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

const MAX_REFERENCE_REPLAYS: usize = 200;

struct Outcome {
    results: Vec<String>,
    check: Result<(), RSpaceError>,
    root: Result<(Blake2b256Hash, Vec<String>), RSpaceError>,
}

fn same_end(left: &Outcome, right: &Outcome) -> bool {
    left.check == right.check && left.root == right.root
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
    max_report_bytes: usize,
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
    let capturing = ReportingRspace::spawn_from(
        &node_replay_space,
        &pre_state,
        Arc::new(ReportLimit::new(usize::MAX)),
        ReportContinuations::Keep,
    )
    .unwrap();
    let bounded = ReportingRspace::spawn_from(
        &node_replay_space,
        &pre_state,
        Arc::new(ReportLimit::new(max_report_bytes)),
        ReportContinuations::Keep,
    )
    .unwrap();
    let reporter = ReportingRspace::apply(
        history_repo.clone(),
        Arc::new(HotStoreInstances::create_from_hr(history_reader.base())),
        Arc::new(Box::new(StringMatch)),
        ReportContinuations::Keep,
    );
    plain.rig(played.log.clone()).await.unwrap();
    capturing.rig(played.log.clone()).await.unwrap();
    bounded.rig(played.log.clone()).await.unwrap();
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
    let mut limited = Outcome {
        results: Vec::new(),
        check: Ok(()),
        root: Ok((pre_state.clone(), Vec::new())),
    };
    let mut limit_reached = false;
    let mut reported = Vec::new();
    let mut captured: Vec<Report> = Vec::new();
    let mut replayed_reports: Vec<Report> = Vec::new();
    for ops in replayed(&played_ops, &divergence, unique) {
        for (op, tag) in &ops {
            off.results.push(apply(&plain, op, *tag).await);
            on.results.push(apply(&capturing, op, *tag).await);
            limited.results.push(apply(&bounded, op, *tag).await);
            reported.push(apply(&reporter, op, *tag).await);
        }
        let report = capturing.get_report().unwrap();
        match bounded.get_report() {
            Ok(bounded_report) => {
                assert!(!limit_reached, "a stopped report must stay stopped");
                if unique {
                    assert_eq!(bounded_report, report, "report within the limit");
                }
            }
            Err(error) => {
                assert!(matches!(error, RSpaceError::ReportingError(_)), "{error:?}");
                limit_reached = true;
            }
        }
        captured.push(report);
        replayed_reports.push(reporter.get_report().unwrap());
    }
    off.check = normalized(plain.check_replay_data().await);
    on.check = normalized(capturing.check_replay_data().await);
    off.root = checkpoint(plain.create_checkpoint().await, unique);
    on.root = checkpoint(capturing.create_checkpoint().await, unique);
    limited.check = normalized(bounded.check_replay_data().await);
    limited.root = checkpoint(bounded.create_checkpoint().await, unique);

    if unique || matches!(divergence, Divergence::None) {
        assert_eq!(on.check, off.check, "replay data check");
        assert_eq!(on.root, off.root, "post-state");
        assert_eq!(limited.check, off.check, "bounded replay data check");
        assert_eq!(limited.root, off.root, "bounded post-state");
        assert_eq!(comms(&captured), comms(&replayed_reports), "captured COMM events");
    } else {
        let captured_comms = comms(&captured);
        let mut missing = vec![("capture", &on), ("bounded capture", &limited)];
        let mut comms_seen = comms(&replayed_reports) == captured_comms;
        missing.retain(|(_, outcome)| !same_end(outcome, &off));
        for _ in 0..MAX_REFERENCE_REPLAYS {
            if missing.is_empty() && comms_seen {
                break;
            }
            let space = node_replay_space.spawn(&pre_state).unwrap();
            let reference = ReportingRspace::apply(
                history_repo.clone(),
                Arc::new(HotStoreInstances::create_from_hr(history_reader.base())),
                Arc::new(Box::new(StringMatch)),
                ReportContinuations::Keep,
            );
            space.rig(played.log.clone()).await.unwrap();
            reference
                .rig_and_reset(pre_state.clone(), played.log.clone())
                .await
                .unwrap();
            let mut reports: Vec<Report> = Vec::new();
            for ops in replayed(&played_ops, &divergence, unique) {
                for (op, tag) in &ops {
                    apply(&space, op, *tag).await;
                    apply(&reference, op, *tag).await;
                }
                reports.push(reference.get_report().unwrap());
            }
            let end = Outcome {
                results: Vec::new(),
                check: normalized(space.check_replay_data().await),
                root: checkpoint(space.create_checkpoint().await, unique),
            };
            missing.retain(|(_, outcome)| !same_end(outcome, &end));
            comms_seen |= comms(&reports) == captured_comms;
        }
        assert!(
            missing.is_empty(),
            "no plain replay ends like the replay with {:?}",
            missing
                .iter()
                .map(|(name, outcome)| (name, &outcome.check, &outcome.root))
                .collect::<Vec<_>>()
        );
        assert!(comms_seen, "no on-demand report has {captured_comms} COMM events");
    }
    if unique {
        assert_eq!(on.results, off.results, "operation results");
        assert_eq!(limited.results, off.results, "bounded operation results");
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

fn run_blocking(
    deploys: Vec<Vec<Op>>,
    divergence: Divergence,
    unique: bool,
    max_report_bytes: usize,
) {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(run_case(deploys, divergence, unique, max_report_bytes));
}

proptest! {
    #[test]
    fn capture_replay_is_bisimilar_to_plain_replay(deploys in block(), divergence in divergence(), max_report_bytes in 0..4096usize) {
        run_blocking(deploys, divergence, true, max_report_bytes);
    }

    #[test]
    fn capture_replay_keeps_the_post_state_of_plain_replay(deploys in block(), divergence in divergence(), max_report_bytes in 0..4096usize) {
        run_blocking(deploys, divergence, false, max_report_bytes);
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
        0,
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

#[tokio::test]
async fn a_report_beyond_its_limit_is_discarded_and_stays_stopped() {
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
    let root = history_repo.root();
    let history_reader = history_repo.get_history_reader(&root).unwrap();
    let node_replay_space: ReplayRSpace<String, Pattern, String, String> = ReplayRSpace::apply(
        history_repo.clone(),
        Arc::new(HotStoreInstances::create_from_hr(history_reader.base())),
        Arc::new(Box::new(StringMatch)),
    );
    let space = ReportingRspace::spawn_from(
        &node_replay_space,
        &root,
        Arc::new(ReportLimit::new(4096)),
        ReportContinuations::Keep,
    )
    .unwrap();
    let produce = |datum: String| space.produce("a".to_string(), datum, false);

    produce("small".to_string()).await.unwrap();
    let within: Report = space.get_report().unwrap();
    assert_eq!(within.iter().map(|batch| batch.events.len()).sum::<usize>(), 1);

    produce("small again".to_string()).await.unwrap();
    produce("x".repeat(4096)).await.unwrap();
    assert!(matches!(space.get_report(), Err(RSpaceError::ReportingError(_))));

    produce("small once more".to_string()).await.unwrap();
    assert!(matches!(space.get_report(), Err(RSpaceError::ReportingError(_))));
}

#[tokio::test]
async fn reports_that_share_a_budget_charge_it_together_and_free_it_when_dropped() {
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
    let root = history_repo.root();
    let history_reader = history_repo.get_history_reader(&root).unwrap();
    let node_replay_space: ReplayRSpace<String, Pattern, String, String> = ReplayRSpace::apply(
        history_repo.clone(),
        Arc::new(HotStoreInstances::create_from_hr(history_reader.base())),
        Arc::new(Box::new(StringMatch)),
    );
    let budget = Arc::new(ReportBudget::new(4096));
    let spawn = || {
        ReportingRspace::spawn_from(
            &node_replay_space,
            &root,
            Arc::new(ReportLimit::from_budget(budget.clone())),
            ReportContinuations::Keep,
        )
        .unwrap()
    };
    let events = |report: Report| report.iter().map(|batch| batch.events.len()).sum::<usize>();

    // Each datum fits the budget alone, but two of them do not fit together.
    let first = spawn();
    let second = spawn();
    first
        .produce("a".to_string(), "x".repeat(3000), false)
        .await
        .unwrap();
    assert_eq!(events(first.get_report().unwrap()), 1);
    let charged_by_first = budget.used();
    assert!(charged_by_first > 3000, "the first report charged {charged_by_first} bytes");

    second
        .produce("a".to_string(), "y".repeat(3000), false)
        .await
        .unwrap();
    assert!(matches!(second.get_report(), Err(RSpaceError::ReportingError(_))));
    assert_eq!(budget.used(), charged_by_first, "the discarded report must not keep a charge");

    drop(first);
    drop(second);
    assert_eq!(budget.used(), 0, "dropped reports must give their bytes back");

    let third = spawn();
    third
        .produce("a".to_string(), "z".repeat(3000), false)
        .await
        .unwrap();
    assert_eq!(events(third.get_report().unwrap()), 1);
}

#[tokio::test]
async fn a_report_that_omits_continuations_keeps_and_charges_none() {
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
    let root = history_repo.root();
    let history_reader = history_repo.get_history_reader(&root).unwrap();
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

    let continuation = "k".repeat(4096);
    play.consume(
        vec!["a".to_string()],
        vec![Pattern::Wildcard],
        continuation.clone(),
        false,
        BTreeSet::new(),
    )
    .await
    .unwrap();
    play.produce("a".to_string(), "x".to_string(), false)
        .await
        .unwrap();
    let played = play.create_checkpoint().await.unwrap();

    let keeping = ReportingRspace::spawn_from(
        &node_replay_space,
        &root,
        Arc::new(ReportLimit::new(4096)),
        ReportContinuations::Keep,
    )
    .unwrap();
    let omitting = ReportingRspace::spawn_from(
        &node_replay_space,
        &root,
        Arc::new(ReportLimit::new(4096)),
        ReportContinuations::Omit,
    )
    .unwrap();
    for space in [&keeping, &omitting] {
        space.rig(played.log.clone()).await.unwrap();
        space
            .consume(
                vec!["a".to_string()],
                vec![Pattern::Wildcard],
                continuation.clone(),
                false,
                BTreeSet::new(),
            )
            .await
            .unwrap();
        space
            .produce("a".to_string(), "x".to_string(), false)
            .await
            .unwrap();
    }

    assert!(matches!(keeping.get_report(), Err(RSpaceError::ReportingError(_))));
    let report: Report = omitting.get_report().unwrap();
    let events: Vec<_> = report.into_iter().flat_map(|batch| batch.events).collect();
    let consumes: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            ReportingEvent::ReportingConsume(consume) => Some(consume),
            ReportingEvent::ReportingComm(comm) => Some(&comm.consume),
            ReportingEvent::ReportingProduce(_) => None,
        })
        .collect();
    assert_eq!(consumes.len(), 2, "one consume and one comm: {events:?}");
    for consume in consumes {
        assert_eq!(consume.channels, vec!["a".to_string()]);
        assert_eq!(consume.patterns, vec![Pattern::Wildcard]);
        assert!(consume.continuation.is_empty());
    }
}
