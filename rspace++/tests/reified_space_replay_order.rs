// Order tests of the rigged replay of spaces (plan section R.10). A test
// scheduler sets the replay order of the jobs of a play log. Each job is one
// transaction with its own lock keys and its declared first operation. A job
// that is not ready parks, and the commit that uses its last missing position
// wakes it. The jobs use plain events of the test types, so no interpreter
// code takes part. Added by R.10 of the replay design.

#[path = "reified_space_store_handle/support.rs"]
mod support;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use rspace_plus_plus::rspace::checkpoint::Checkpoint;
use rspace_plus_plus::rspace::errors::RSpaceError;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::hashing::stable_hash_provider::hash;
use rspace_plus_plus::rspace::rspace_interface::ISpace;
use rspace_plus_plus::rspace::space_store_handle::{
    JobKey, OpSource, ParkOutcome, ProduceOutcome, ReplayTicket, ReplayWaker, SpaceStoreHandle,
    SpaceTxnError,
};
use rspace_plus_plus::rspace::trace::event::{Consume, Produce};
use support::*;

/// One replay job: the lock keys of its transaction and its planned
/// operations.
#[derive(Clone, Debug)]
struct Job {
    keys: Vec<String>,
    plans: Vec<Planned>,
}

/// The counts of a driven replay, and the jobs in commit order.
#[derive(Debug, Default)]
struct Drive {
    attempts: usize,
    parks: usize,
    retries: usize,
    wakes: usize,
    stagings: usize,
    commits: Vec<usize>,
}

/// The jobs that wait for an attempt, and the count of the wakes.
#[derive(Default)]
struct Queue {
    jobs: VecDeque<usize>,
    wakes: usize,
}

/// The count of the jobs of the chain in the test of the linear bounds.
const CHAIN: usize = 1_000;

/// The jobs of `groups`, planned from the empty state. Each job has the lock
/// keys of its group.
async fn jobs_of(groups: Vec<(Vec<&str>, Vec<Op>)>) -> Vec<Job> {
    let ops: Vec<Vec<Op>> = groups.iter().map(|(_, ops)| ops.clone()).collect();
    let plans = plan_groups(&ops).await;
    groups
        .into_iter()
        .zip(plans)
        .map(|((keys, _), plans)| Job {
            keys: names(&keys),
            plans,
        })
        .collect()
}

/// A job that stores `data` on `channel` and locks only that channel.
fn store_job(channel: &str, data: String) -> Job {
    Job {
        keys: names(&[channel]),
        plans: vec![Planned::Produce {
            channel: s(channel),
            data,
            persist: false,
            outcome: ProduceOutcome::Store,
        }],
    }
}

/// Plays `jobs` in their order on a new space. The result holds the space,
/// its checkpoint before the jobs and its checkpoint after them.
async fn play_jobs(jobs: &[Job]) -> (Space, Checkpoint, Checkpoint) {
    let play = play_space().await;
    let start = checkpoint(&play).await;
    let handle = SpaceStoreHandle::new(play.clone());
    for job in jobs {
        let mut txn = handle.begin(&job.keys).await.expect("begin a played job");
        for plan in &job.plans {
            plan.stage_expected(&mut txn)
                .expect("stage a played operation");
        }
        txn.commit().await.expect("commit a played job");
    }
    let played = checkpoint(&play).await;
    (play, start, played)
}

/// A replay space over the history of `play`, rigged with the log of `played`
/// at the root of `start`.
async fn rigged(play: &Space, start: &Checkpoint, played: &Checkpoint) -> Replay {
    let replay = replay_over(play);
    rig(&replay, &start.root, &played.log).await;
    replay
}

/// The event hash of the declared operation of `job`.
fn own_hash(job: &Job) -> Blake2b256Hash {
    own_source(&job.plans)
        .expect("a job with an operation")
        .hash()
        .clone()
}

/// The ticket of `job`, which must not be ready. The attempt stages nothing,
/// and its transaction drops before the ticket comes back.
async fn ticket_of(handle: &Handle, job: &Job) -> Box<ReplayTicket> {
    let mut txn = handle.begin(&job.keys).await.expect("begin an attempt");
    match ready_group(&mut txn, &job.plans) {
        Err(SpaceTxnError::NotReady(ticket)) => ticket,
        other => panic!("expected a job that is not ready, got {other:?}"),
    }
}

/// Runs `jobs` on `handle` in the order `order`, one transaction for each
/// attempt. A job that is not ready parks with a waker that queues the job
/// again. A park that finds every missing position used gives the waker back,
/// and the job goes back into the queue. The drive ends when no job waits.
async fn run_jobs(handle: &Handle, jobs: &[Job], order: &[usize]) -> Drive {
    let queue = Arc::new(Mutex::new(Queue {
        jobs: order.iter().copied().collect(),
        wakes: 0,
    }));
    let mut drive = Drive {
        commits: Vec::with_capacity(jobs.len()),
        ..Drive::default()
    };
    loop {
        let next = queue.lock().expect("job queue lock").jobs.pop_front();
        let Some(index) = next else {
            break;
        };
        drive.attempts += 1;
        let job = &jobs[index];
        let mut txn = handle.begin(&job.keys).await.expect("begin a job");
        match ready_group(&mut txn, &job.plans) {
            Ok(()) => {
                for plan in &job.plans {
                    plan.stage_expected(&mut txn)
                        .expect("stage a replayed operation");
                    drive.stagings += 1;
                }
                txn.commit().await.expect("commit a replayed job");
                drive.commits.push(index);
            }
            Err(SpaceTxnError::NotReady(ticket)) => {
                drop(txn);
                let waiting = Arc::clone(&queue);
                let waker: ReplayWaker = Box::new(move || {
                    let mut queue = waiting.lock().expect("job queue lock");
                    queue.wakes += 1;
                    queue.jobs.push_back(index);
                });
                match handle.park(ticket, waker).expect("park a job") {
                    ParkOutcome::Parked => drive.parks += 1,
                    ParkOutcome::Retry(waker) => {
                        drop(waker);
                        drive.retries += 1;
                        queue.lock().expect("job queue lock").jobs.push_back(index);
                    }
                }
            }
            Err(error) => panic!("job {index} fails CHECK-READY: {error:?}"),
        }
    }
    drive.wakes = queue.lock().expect("job queue lock").wakes;
    drive
}

/// Every order of `0..count`, in lexicographic order.
fn permutations(count: usize) -> Vec<Vec<usize>> {
    let mut orders = Vec::with_capacity((1..=count).product());
    let mut order: Vec<usize> = (0..count).collect();
    loop {
        orders.push(order.clone());
        let Some(pivot) = (1..count).rev().find(|&at| order[at - 1] < order[at]) else {
            break;
        };
        let successor = (pivot..count)
            .rev()
            .find(|&at| order[at] > order[pivot - 1])
            .expect("a successor of the pivot");
        order.swap(pivot - 1, successor);
        order[pivot..].reverse();
    }
    orders
}

/// Two stores and two consumes on the channels `a` and `b`. Each consume takes
/// the record of its channel, and each job locks only its channel.
async fn independent_jobs() -> Vec<Job> {
    jobs_of(vec![
        (vec!["a"], vec![Op::produce("a", "x", false)]),
        (vec!["b"], vec![Op::produce("b", "y", false)]),
        (vec!["a"], vec![Op::consume(&["a"], vec![Pat::Any], "ka", false)]),
        (vec!["b"], vec![Op::consume(&["b"], vec![Pat::Any], "kb", false)]),
    ])
    .await
}

/// Two stores and a consume that joins them. The consume locks both channels,
/// so it waits on each one.
async fn join_jobs() -> Vec<Job> {
    jobs_of(vec![
        (vec!["a"], vec![Op::produce("a", "x", false)]),
        (vec!["b"], vec![Op::produce("b", "y", false)]),
        (vec!["b", "a"], vec![Op::consume(&["b", "a"], vec![Pat::Any, Pat::Any], "kj", false)]),
    ])
    .await
}

// The reverse play order. Each consume parks until the commit of the store of
// its channel wakes it. Every job commits once, and each parked job wakes once.
// The replay reaches the play root with every event used.
#[tokio::test]
async fn replay_order_reverse_play_order_parks_and_wakes() {
    let jobs = independent_jobs().await;
    let (play, start, played) = play_jobs(&jobs).await;
    let replay = rigged(&play, &start, &played).await;
    let drive = run_jobs(&SpaceStoreHandle::new(replay.clone()), &jobs, &[3, 2, 1, 0]).await;
    assert_eq!(drive.commits, vec![1, 0, 3, 2]);
    assert_eq!(
        (drive.attempts, drive.parks, drive.wakes, drive.retries, drive.stagings),
        (6, 2, 2, 0, 4)
    );
    replay
        .check_replay_data()
        .await
        .expect("the replay uses every event");
    assert_eq!(checkpoint(&replay).await.root, played.root);
}

// Every order of four independent jobs replays to the play root. So does every
// order of two stores and the consume that joins them. The joining consume
// waits on both of its channels and wakes only after both stores commit. Each
// parked job wakes exactly once.
#[tokio::test]
async fn replay_order_every_permutation_reaches_the_play_root() {
    for jobs in [independent_jobs().await, join_jobs().await] {
        let (play, start, played) = play_jobs(&jobs).await;
        let operations: usize = jobs.iter().map(|job| job.plans.len()).sum();
        for order in permutations(jobs.len()) {
            let replay = rigged(&play, &start, &played).await;
            let drive = run_jobs(&SpaceStoreHandle::new(replay.clone()), &jobs, &order).await;
            assert_eq!(drive.commits.len(), jobs.len(), "order {order:?}");
            assert_eq!(drive.stagings, operations, "order {order:?}");
            assert_eq!(drive.retries, 0, "order {order:?}");
            assert_eq!(drive.wakes, drive.parks, "order {order:?}");
            assert_eq!(drive.attempts, jobs.len() + drive.parks, "order {order:?}");
            if let Err(error) = replay.check_replay_data().await {
                panic!("order {order:?}: {error:?}");
            }
            assert_eq!(checkpoint(&replay).await.root, played.root, "order {order:?}");
        }
    }
}

// A job that is not ready parks with its ticket. Until its predecessor
// commits, `check_replay_data` reports the ticket as the park keeps it. The
// commit of the predecessor runs the waker, and the woken job then commits.
#[tokio::test]
async fn replay_order_parked_job_wakes_after_its_predecessor_commits() {
    let jobs = independent_jobs().await;
    let (play, start, played) = play_jobs(&jobs).await;
    let replay = rigged(&play, &start, &played).await;
    let handle = SpaceStoreHandle::new(replay.clone());
    let ticket = ticket_of(&handle, &jobs[2]).await;
    assert_eq!(ticket.job(), &JobKey {
        anchor: None,
        declared: Some(own_hash(&jobs[2]))
    });
    let parked = format!("{ticket:?}");
    let woken = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&woken);
    let waker: ReplayWaker = Box::new(move || flag.store(true, Ordering::SeqCst));
    assert!(matches!(handle.park(ticket, waker), Ok(ParkOutcome::Parked)));
    match replay.check_replay_data().await {
        Err(RSpaceError::UnusedCommEvent { leftover, .. }) => {
            assert!(leftover.contains(&parked), "{leftover:?}")
        }
        other => panic!("expected the parked ticket, got {other:?}"),
    }
    assert!(!woken.load(Ordering::SeqCst));
    assert_eq!(run_jobs(&handle, &jobs, &[0]).await.commits, vec![0]);
    assert!(woken.load(Ordering::SeqCst));
    assert_eq!(run_jobs(&handle, &jobs, &[2, 1, 3]).await.commits, vec![2, 1, 3]);
    replay
        .check_replay_data()
        .await
        .expect("the replay uses every event");
    assert_eq!(checkpoint(&replay).await.root, played.root);
}

// A ticket whose missing positions are used before its park is stale. The park
// gives the waker back with `Retry`, and the job then commits.
#[tokio::test]
async fn replay_order_stale_ticket_retries_at_park() {
    let jobs = independent_jobs().await;
    let (play, start, played) = play_jobs(&jobs).await;
    let replay = rigged(&play, &start, &played).await;
    let handle = SpaceStoreHandle::new(replay.clone());
    let ticket = ticket_of(&handle, &jobs[2]).await;
    assert_eq!(run_jobs(&handle, &jobs, &[0]).await.commits, vec![0]);
    let woken = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&woken);
    let waker: ReplayWaker = Box::new(move || flag.store(true, Ordering::SeqCst));
    match handle.park(ticket, waker).expect("park the stale ticket") {
        ParkOutcome::Retry(waker) => waker(),
        ParkOutcome::Parked => panic!("a stale ticket parks"),
    }
    assert!(woken.load(Ordering::SeqCst));
    assert_eq!(run_jobs(&handle, &jobs, &[2, 1, 3]).await.commits, vec![2, 1, 3]);
    replay.check_replay_data().await.expect("no ticket is left");
    assert_eq!(checkpoint(&replay).await.root, played.root);
}

// LOCATE takes the earliest unused row over the candidates of a job (rule R1).
// The anchor A(J) is a parked consume, and the declared operation O(J) is a
// store. With both candidates, the job starts at the earlier one. With the
// anchor alone, the job starts at the anchor. With the store alone, the first
// row is the store. The unused row of the anchor below it then keeps the job
// waiting, and its parked ticket fails `check_replay_data`.
#[tokio::test]
async fn replay_order_locate_takes_the_earliest_candidate_of_the_job() {
    let anchor_first = jobs_of(vec![(vec!["b", "a"], vec![
        Op::consume(&["a"], vec![Pat::Any], "ka", false),
        Op::produce("b", "y", false),
    ])])
    .await;
    let own_first = jobs_of(vec![(vec!["b", "a"], vec![
        Op::produce("b", "y", false),
        Op::consume(&["a"], vec![Pat::Any], "ka", false),
    ])])
    .await;
    let anchor = Consume::create(&names(&["a"]), &vec![Pat::Any], &s("ka"), false);
    let own = OpSource::Produce(Produce::create(&s("b"), &s("y"), false));
    for (jobs, declared) in [(&anchor_first, true), (&own_first, true), (&anchor_first, false)] {
        let (play, start, played) = play_jobs(jobs).await;
        let replay = rigged(&play, &start, &played).await;
        let handle = SpaceStoreHandle::new(replay.clone());
        let mut txn = handle.begin(&jobs[0].keys).await.expect("begin the job");
        if declared {
            txn.declare_own(own.clone(), &s(CONFIG))
                .expect("declare the store");
        }
        txn.check_ready(Some(&anchor))
            .expect("the job is ready at its earliest candidate");
        for plan in &jobs[0].plans {
            plan.stage_expected(&mut txn).expect("stage the job");
        }
        txn.commit().await.expect("commit the job");
        replay
            .check_replay_data()
            .await
            .expect("the job uses its whole record");
        assert_eq!(checkpoint(&replay).await.root, played.root);
    }
    let (play, start, played) = play_jobs(&anchor_first).await;
    let replay = rigged(&play, &start, &played).await;
    let handle = SpaceStoreHandle::new(replay.clone());
    let mut txn = handle
        .begin(&anchor_first[0].keys)
        .await
        .expect("begin the job");
    txn.declare_own(own.clone(), &s(CONFIG))
        .expect("declare the store");
    let ticket = match txn.check_ready(None) {
        Err(SpaceTxnError::NotReady(ticket)) => ticket,
        other => panic!("expected the job to wait for the row of its anchor, got {other:?}"),
    };
    drop(txn);
    assert_eq!(ticket.job(), &JobKey {
        anchor: None,
        declared: Some(own.hash().clone())
    });
    let missing = format!("missing: {:?}", vec![(hash(&s("a")), 1usize)]);
    assert!(format!("{ticket:?}").contains(&missing), "{ticket:?}");
    let parked = format!("{ticket:?}");
    assert!(matches!(handle.park(ticket, Box::new(|| ())), Ok(ParkOutcome::Parked)));
    assert_eq!(
        replay.check_replay_data().await,
        Err(RSpaceError::UnusedCommEvent {
            leftover_count: 1,
            leftover: vec![parked]
        })
    );
}

// NEED counts only the positions on the channels that the job locks (rule R2).
// A store on `b` that locks `b` is ready before the store on `a` that comes
// before it in the log. The same store with the lock keys `a` and `b` waits for
// the position of `a`. It wakes when the store on `a` commits.
#[tokio::test]
async fn replay_order_need_counts_only_the_locked_channels() {
    let jobs = vec![store_job("a", s("x")), store_job("b", s("y"))];
    let (play, start, played) = play_jobs(&jobs).await;
    let narrow = rigged(&play, &start, &played).await;
    let drive = run_jobs(&SpaceStoreHandle::new(narrow.clone()), &jobs, &[1, 0]).await;
    assert_eq!(drive.commits, vec![1, 0]);
    assert_eq!(drive.parks, 0);
    narrow
        .check_replay_data()
        .await
        .expect("the narrow replay uses every event");
    assert_eq!(checkpoint(&narrow).await.root, played.root);
    let wide_jobs = vec![jobs[0].clone(), Job {
        keys: canonical(&["a", "b"]),
        plans: jobs[1].plans.clone(),
    }];
    let wide = rigged(&play, &start, &played).await;
    let handle = SpaceStoreHandle::new(wide.clone());
    let ticket = ticket_of(&handle, &wide_jobs[1]).await;
    let missing = format!("missing: {:?}", vec![(hash(&s("a")), 1usize)]);
    assert!(format!("{ticket:?}").contains(&missing), "{ticket:?}");
    drop(ticket);
    let drive = run_jobs(&handle, &wide_jobs, &[1, 0]).await;
    assert_eq!(drive.commits, vec![0, 1]);
    assert_eq!((drive.parks, drive.wakes), (1, 1));
    wide.check_replay_data()
        .await
        .expect("the wide replay uses every event");
    assert_eq!(checkpoint(&wide).await.root, played.root);
}

// A job whose operations the log does not hold has no first row. CHECK-READY
// gives its dormant ticket, and the park keeps the ticket and drops the waker.
// After the rest of the log replays, `check_replay_data` reports the dormant
// ticket alone (base edit E4). So a dropped record of a job fails the replay.
#[tokio::test]
async fn replay_order_dormant_ticket_fails_check_replay_data() {
    let jobs = independent_jobs().await;
    let (play, start, played) = play_jobs(&jobs[..2]).await;
    let replay = rigged(&play, &start, &played).await;
    let handle = SpaceStoreHandle::new(replay.clone());
    assert_eq!(run_jobs(&handle, &jobs[..2], &[0, 1]).await.commits, vec![0, 1]);
    replay
        .check_replay_data()
        .await
        .expect("the stores use the whole log");
    let ticket = ticket_of(&handle, &jobs[2]).await;
    let dormant = format!("{ticket:?}");
    assert!(dormant.contains("position: None"), "{dormant}");
    let woken = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&woken);
    let waker: ReplayWaker = Box::new(move || flag.store(true, Ordering::SeqCst));
    assert!(matches!(handle.park(ticket, waker), Ok(ParkOutcome::Parked)));
    assert_eq!(
        replay.check_replay_data().await,
        Err(RSpaceError::UnusedCommEvent {
            leftover_count: 1,
            leftover: vec![dormant]
        })
    );
    assert!(!woken.load(Ordering::SeqCst));
    assert!(replay.create_checkpoint().await.is_err());
}

// A job whose staging leaves its record ends the record. The commit applies
// the operations before that point, keeps a cut ticket at the first row of the
// job and fails with `RecordCut`. `check_replay_data` then reports the cut
// ticket (base edit E4).
#[tokio::test]
async fn replay_order_cut_ticket_fails_check_replay_data() {
    let jobs = jobs_of(vec![(vec!["b", "a"], vec![
        Op::produce("a", "x", false),
        Op::produce("b", "y", false),
    ])])
    .await;
    let (play, start, played) = play_jobs(&jobs).await;
    let replay = rigged(&play, &start, &played).await;
    let handle = SpaceStoreHandle::new(replay.clone());
    let mut txn = handle.begin(&jobs[0].keys).await.expect("begin the job");
    ready_group(&mut txn, &jobs[0].plans).expect("the job is ready");
    jobs[0].plans[0]
        .stage_expected(&mut txn)
        .expect("stage the recorded store");
    let unrecorded = Planned::Produce {
        channel: s("b"),
        data: s("z"),
        persist: false,
        outcome: ProduceOutcome::Store,
    };
    assert!(matches!(unrecorded.stage(&mut txn), Err(SpaceTxnError::RecordEnded)));
    assert_eq!(txn.commit().await, Err(SpaceTxnError::RecordCut));
    assert_eq!(replay.get_data(&s("a")).await.len(), 1);
    assert!(replay.get_data(&s("b")).await.is_empty());
    match replay.check_replay_data().await {
        Err(RSpaceError::UnusedCommEvent {
            leftover_count: 1,
            leftover,
        }) => assert!(
            leftover[0].contains("position: Some(0)") && leftover[0].contains("missing: []"),
            "{leftover:?}"
        ),
        other => panic!("expected the cut ticket, got {other:?}"),
    }
}

// A pooled replay space starts clean after `rig` (base edit E3). A first replay
// leaves a parked ticket and a dormant ticket. A new `rig` with the same log
// drops both, and their wakers never run. The full replay then uses every event
// and reaches the play root. A `rig` with an empty log leaves nothing.
#[tokio::test]
async fn replay_order_pooled_replay_starts_clean_after_rig() {
    let jobs = independent_jobs().await;
    let (play, start, played) = play_jobs(&jobs).await;
    let replay = rigged(&play, &start, &played).await;
    let handle = SpaceStoreHandle::new(replay.clone());
    let woken = Arc::new(AtomicUsize::new(0));
    let parked = ticket_of(&handle, &jobs[2]).await;
    let counter = Arc::clone(&woken);
    let waker: ReplayWaker = Box::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    });
    assert!(matches!(handle.park(parked, waker), Ok(ParkOutcome::Parked)));
    let absent = Job {
        keys: names(&["c"]),
        plans: vec![Planned::Produce {
            channel: s("c"),
            data: s("z"),
            persist: false,
            outcome: ProduceOutcome::Store,
        }],
    };
    let dormant = ticket_of(&handle, &absent).await;
    assert!(matches!(handle.park(dormant, Box::new(|| ())), Ok(ParkOutcome::Parked)));
    assert!(matches!(replay.check_replay_data().await, Err(RSpaceError::UnusedCommEvent { .. })));
    rig(&replay, &start.root, &played.log).await;
    assert_eq!(run_jobs(&handle, &jobs, &[0, 1, 2, 3]).await.commits, vec![0, 1, 2, 3]);
    assert_eq!(woken.load(Ordering::SeqCst), 0);
    replay
        .check_replay_data()
        .await
        .expect("no ticket of the first replay is left");
    assert_eq!(checkpoint(&replay).await.root, played.root);
    rig(&replay, &played.root, &[]).await;
    replay
        .check_replay_data()
        .await
        .expect("an empty log leaves nothing");
}

// The linear bounds of plan R.10 for a chain of stores on one channel, replayed
// in reverse play order. Each job except the first in the log parks once and
// wakes once. So for n jobs the stagings stay at n, the wakes at n - 1 and the
// attempts at 2n - 1.
#[tokio::test]
async fn replay_order_reverse_chain_stays_linear() {
    let jobs: Vec<Job> = (0..CHAIN)
        .map(|index| store_job("a", format!("v{index}")))
        .collect();
    let (play, start, played) = play_jobs(&jobs).await;
    let replay = rigged(&play, &start, &played).await;
    let order: Vec<usize> = (0..CHAIN).rev().collect();
    let drive = run_jobs(&SpaceStoreHandle::new(replay.clone()), &jobs, &order).await;
    assert_eq!(drive.commits, (0..CHAIN).collect::<Vec<_>>());
    assert_eq!(drive.stagings, CHAIN);
    assert_eq!(drive.parks, CHAIN - 1);
    assert_eq!(drive.wakes, CHAIN - 1);
    assert_eq!(drive.retries, 0);
    assert_eq!(drive.attempts, 2 * CHAIN - 1);
    replay
        .check_replay_data()
        .await
        .expect("the chain uses every event");
    assert_eq!(checkpoint(&replay).await.root, played.root);
}
