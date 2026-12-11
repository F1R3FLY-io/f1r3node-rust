//! The adversarial replay orders of R.10 of the replay design.
//!
//! Added by R.10 of the replay design. A play script runs its jobs one at a time over a play
//! space. Rigged replay then runs the same jobs over a replay space in another order. A job that
//! is not ready parks with a waker, and the waker puts the job back in the queue. So a test can
//! replay a script in reverse play order or in a seeded permutation and compare each job with
//! play.
//!
//! A job is one operation of the script in one round ([`JobId`]). Round 0 is the operation of the
//! program. The re-issue of round `r` is round `r + 1`, with the origin `Internal`, as the reducer
//! runs it. Each job keeps one environment for all of its attempts. So a parked job charges the
//! issue of its first row once (step 1 of R.4 of the replay design).
//!
//! The module also holds the space of the adversarial checks and the queue offers of the
//! linear-cost checks (item B). The check of the counts and the timed check use the same offers.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

use models::rust::space_factory_urn::{SpaceFactoryUrn, SpaceInner, SpaceOuter};
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::accounting::{membrane, CostManager};
use rholang::rust::interpreter::reified::charges::JobCharges;
use rholang::rust::interpreter::spaces::agent::{
    run_op, OpOrigin, SpaceAgent, SpaceCreation, SpaceEnv, SpaceOp, SpaceOutcome, SpaceReissue,
};
use rholang::rust::interpreter::spaces::errors::SpaceError;
use rholang::rust::interpreter::spaces::families::FamilyAgent;
use rholang::rust::interpreter::spaces::namespace::{Durability, NativeSpace, SID_LEN};
use rholang::rust::interpreter::spaces::types::qualifier::SpaceQualifier;
use rspace_plus_plus::rspace::checkpoint::Checkpoint;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::rspace_interface::ISpace;
use rspace_plus_plus::rspace::space_store_handle::{ParkOutcome, ReplayWaker, SpaceTxnError};
use rspace_plus_plus::rspace::trace::event::Event;

use super::agent::{
    budget, config_of, create, creation, env_over, play_and_replay, send_on, string, ParRSpace,
    ParReplay,
};

/// The phlo of the cost manager of one job. No job of a test script runs out of it.
pub const JOB_PHLO: i64 = 1_000_000_000_000;

/// The most rounds of one operation: the program round and seven re-issues. A divergent pair
/// re-issues without end, so play and replay both stop its chain at this round.
pub const MAX_ROUNDS: u32 = 8;

/// The seeded permutations of [`adversarial_orders`], after reverse play order.
pub const SEEDED_ORDERS: usize = 16;

/// One job of a script: the operation at the index `op`, in the round `round`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JobId {
    /// The index of the operation in the script.
    pub op: usize,
    /// The round of the operation. Round 0 is the operation of the program.
    pub round: u32,
}

/// What one job shows: its result, its cost log and the phlo that it spent.
pub type Metered = (Result<SpaceOutcome, SpaceError>, Vec<Cost>, i64);

/// What each job of a run shows.
pub type Shown = BTreeMap<JobId, Metered>;

/// A job that has not ended: its id, its operation and the environment of all its attempts.
struct Pending {
    id: JobId,
    op: SpaceOp,
    env: SpaceEnv,
    /// True for a re-issue whose first row an earlier round charged (decision D13).
    precharged: bool,
}

impl Pending {
    /// The program job of the operation `op` at the index `index` of the script.
    fn program(env: &SpaceEnv, index: usize, op: &SpaceOp) -> Self {
        Pending {
            id: JobId {
                op: index,
                round: 0,
            },
            op: op.clone(),
            env: job_env(env, OpOrigin::Program),
            precharged: false,
        }
    }

    /// The next round of this job when `result` re-issues it and the chain is below
    /// [`MAX_ROUNDS`].
    fn next_round(
        &self,
        env: &SpaceEnv,
        result: &Result<SpaceOutcome, SpaceError>,
    ) -> Option<Pending> {
        match result {
            Ok(SpaceOutcome {
                reissue: Some(SpaceReissue { op, precharged, .. }),
                ..
            }) if self.id.round + 1 < MAX_ROUNDS => Some(Pending {
                id: JobId {
                    op: self.id.op,
                    round: self.id.round + 1,
                },
                op: op.clone(),
                env: job_env(env, OpOrigin::Internal),
                precharged: *precharged,
            }),
            Ok(_) | Err(_) => None,
        }
    }

    /// One attempt of the job. A precharged re-issue runs under `membrane::precharged`, as the
    /// reducer runs it.
    async fn attempt(&self, agent: &dyn SpaceAgent) -> Result<SpaceOutcome, SpaceError> {
        let run = run_op(agent, &self.env, self.op.clone());
        match self.precharged {
            true => membrane::precharged(run).await,
            false => run.await,
        }
    }

    /// What the job shows when it ends with `result`.
    fn shown(&self, result: Result<SpaceOutcome, SpaceError>) -> Metered {
        (
            result,
            self.env.cost.get_log(),
            JOB_PHLO - self.env.cost.get().value,
        )
    }
}

/// The environment of one job over the store of `env`: a cost manager and job charges of its
/// own, and the origin `origin`.
fn job_env(env: &SpaceEnv, origin: OpOrigin) -> SpaceEnv {
    SpaceEnv {
        cost: CostManager::new(Cost::create(JOB_PHLO, "rrs replay order job")),
        charges: JobCharges::new(),
        origin,
        ..env.clone()
    }
}

/// Plays `script` with `agent` over the store of `env`, one job at a time. The jobs run in
/// script order, and each re-issue joins the back of the queue. The result is what each job
/// showed, and the jobs in play order.
pub async fn play_script(
    agent: &dyn SpaceAgent,
    env: &SpaceEnv,
    script: &[SpaceOp],
) -> (Shown, Vec<JobId>) {
    let mut queue: VecDeque<Pending> = script
        .iter()
        .enumerate()
        .map(|(index, op)| Pending::program(env, index, op))
        .collect();
    let mut shown = Shown::new();
    let mut order = Vec::with_capacity(script.len());
    while let Some(job) = queue.pop_front() {
        let result = job.attempt(agent).await;
        if let Some(next) = job.next_round(env, &result) {
            queue.push_back(next);
        }
        order.push(job.id);
        shown.insert(job.id, job.shown(result));
    }
    (shown, order)
}

/// The counts of a replay drive, and what each job showed.
#[derive(Debug, Default)]
pub struct Drive {
    /// The attempts of all jobs.
    pub attempts: usize,
    /// The attempts that parked.
    pub parks: usize,
    /// The parks that gave the waker back, because every missing position was used.
    pub retries: usize,
    /// The wakers that a commit ran.
    pub wakes: usize,
    /// The jobs in the order in which they ended.
    pub ends: Vec<JobId>,
    /// What each job that ended showed.
    pub shown: Shown,
    /// Each job that still waits when the drive ends, with the debug form of its last ticket.
    pub waiting: BTreeMap<JobId, String>,
}

/// The queue of the jobs that can try again, and the count of the wakers that ran.
#[derive(Default)]
struct Ready {
    slots: VecDeque<usize>,
    wakes: usize,
}

/// Replays `script` with `agent` over the rigged replay store of `env`. The program jobs start in
/// `order`, a permutation of the indices of the script. A job that is not ready parks with a
/// waker that puts it back in the queue. A park that finds every missing position used gives the
/// waker back, and the job goes back in the queue. Each re-issue joins the back of the queue when
/// its round ends. The drive ends when the queue is empty.
pub async fn drive_replay(
    agent: &dyn SpaceAgent,
    env: &SpaceEnv,
    script: &[SpaceOp],
    order: &[usize],
) -> Drive {
    let ready = Arc::new(Mutex::new(Ready {
        slots: order.iter().copied().collect(),
        wakes: 0,
    }));
    let mut jobs: Vec<Pending> = Vec::with_capacity(script.len());
    jobs.extend(
        script
            .iter()
            .enumerate()
            .map(|(index, op)| Pending::program(env, index, op)),
    );
    let mut drive = Drive {
        ends: Vec::with_capacity(script.len()),
        ..Drive::default()
    };
    loop {
        let next = ready
            .lock()
            .expect("the ready queue lock")
            .slots
            .pop_front();
        let Some(slot) = next else {
            break;
        };
        drive.attempts += 1;
        let job = &jobs[slot];
        let result = job.attempt(agent).await;
        match result {
            Err(SpaceError::Substrate(SpaceTxnError::NotReady(ticket))) => {
                drive.waiting.insert(job.id, format!("{ticket:?}"));
                let waiting = Arc::clone(&ready);
                let waker: ReplayWaker = Box::new(move || {
                    let mut ready = waiting.lock().expect("the ready queue lock");
                    ready.wakes += 1;
                    ready.slots.push_back(slot);
                });
                match job.env.store.park(ticket, waker).expect("a job parks") {
                    ParkOutcome::Parked => drive.parks += 1,
                    ParkOutcome::Retry(waker) => {
                        drop(waker);
                        drive.retries += 1;
                        ready
                            .lock()
                            .expect("the ready queue lock")
                            .slots
                            .push_back(slot);
                    }
                }
            }
            result => {
                let next = job.next_round(env, &result);
                drive.waiting.remove(&job.id);
                drive.ends.push(job.id);
                drive.shown.insert(job.id, job.shown(result));
                if let Some(next) = next {
                    jobs.push(next);
                    ready
                        .lock()
                        .expect("the ready queue lock")
                        .slots
                        .push_back(jobs.len() - 1);
                }
            }
        }
    }
    drive.wakes = ready.lock().expect("the ready queue lock").wakes;
    drive
}

/// The order `count - 1, ..., 1, 0`: reverse play order.
pub fn reverse_order(count: usize) -> Vec<usize> { (0..count).rev().collect() }

/// A permutation of `0..count` from `seed`. It is the shuffle of Fisher and Yates over SplitMix64.
/// The shuffle is algorithm P of Knuth (The Art of Computer Programming, volume 2, section
/// 3.4.2). SplitMix64 is from Steele, Lea and Flood (2014). The same seed gives the same order on
/// each host.
pub fn seeded_order(count: usize, seed: u64) -> Vec<usize> {
    let mut state = seed;
    let mut next = move || {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = state;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        mixed ^ (mixed >> 31)
    };
    let mut order: Vec<usize> = (0..count).collect();
    for top in (1..count).rev() {
        let bound = u64::try_from(top + 1).expect("a script index fits a u64");
        let pick = usize::try_from(next() % bound).expect("a pick below the count fits a usize");
        order.swap(top, pick);
    }
    order
}

/// Reverse play order, then [`SEEDED_ORDERS`] seeded permutations, of a script of `count` jobs.
pub fn adversarial_orders(count: usize) -> Vec<Vec<usize>> {
    let mut orders = Vec::with_capacity(1 + SEEDED_ORDERS);
    orders.push(reverse_order(count));
    for seed in 0..SEEDED_ORDERS {
        orders.push(seeded_order(
            count,
            u64::try_from(seed).expect("a seed fits a u64"),
        ));
    }
    orders
}

/// Every order of `0..count`, in lexicographic order.
pub fn permutations(count: usize) -> Vec<Vec<usize>> {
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

/// What [`replay_in_orders`] saw: each job of play, the play order, the log of play and the drive
/// of each order.
pub struct Replayed {
    pub shown: Shown,
    pub play_order: Vec<JobId>,
    pub log: Vec<Event>,
    pub drives: Vec<Drive>,
}

/// Plays `script` with `agent` over `play_space`, which holds the created space and no event.
/// Then it replays the log of play on `replay_space` in each order of `orders`. Each replay must
/// show what play showed for each job and leave no job waiting. It must use every recorded event
/// and reach the root of play.
pub async fn replay_in_orders(
    agent: &dyn SpaceAgent,
    play_space: &ParRSpace,
    replay_space: &ParReplay,
    script: &[SpaceOp],
    orders: &[Vec<usize>],
) -> Replayed {
    let start = play_space
        .create_checkpoint()
        .await
        .expect("a checkpoint after the creation")
        .root;
    let (shown, play_order) =
        play_script(agent, &env_over(play_space.clone(), &budget()), script).await;
    let Checkpoint { root, log } = play_space
        .create_checkpoint()
        .await
        .expect("a checkpoint after play");
    let mut drives = Vec::with_capacity(orders.len());
    for order in orders {
        replay_space
            .rig_and_reset(start.clone(), log.clone())
            .await
            .expect("the replay rigs the play log");
        let replay_env = env_over(replay_space.clone(), &budget());
        let drive = drive_replay(agent, &replay_env, script, order).await;
        assert_eq!(
            drive.shown, shown,
            "order {order:?}: the results, the cost logs and the phlo"
        );
        assert!(
            drive.waiting.is_empty(),
            "order {order:?}: a job waits: {:?}",
            drive.waiting
        );
        replay_space.take_event_log().await;
        replay_space
            .check_replay_data()
            .await
            .unwrap_or_else(|error| panic!("order {order:?}: an event is unused: {error:?}"));
        let replayed = replay_space
            .create_checkpoint()
            .await
            .expect("a checkpoint after replay")
            .root;
        assert_eq!(replayed, root, "order {order:?}: the root of play");
        drives.push(drive);
    }
    Replayed {
        shown,
        play_order,
        log,
        drives,
    }
}

/// The space of the adversarial checks.
pub const SPACE: NativeSpace = NativeSpace {
    sid: [0xA1; SID_LEN],
    durability: Durability::Durable,
};

/// The creation of [`SPACE`] as a `hashmap` space of the discipline `inner`.
pub fn creation_of(inner: SpaceInner) -> SpaceCreation {
    creation(
        SPACE,
        config_of(
            SPACE,
            SpaceOuter::HashMap.as_str(),
            inner.as_str(),
            SpaceQualifier::Default,
        ),
        SpaceFactoryUrn {
            outer: SpaceOuter::HashMap,
            inner,
        },
    )
}

/// A play space and its replay space, with [`SPACE`] created as a space of `inner`, and the root
/// after the creation.
pub async fn created(inner: SpaceInner) -> (ParRSpace, ParReplay, Blake2b256Hash) {
    let (play_space, replay_space) = play_and_replay().await;
    create(
        &FamilyAgent,
        &env_over(play_space.clone(), &budget()),
        creation_of(inner),
    )
    .await;
    let start = play_space
        .create_checkpoint()
        .await
        .expect("a checkpoint after the creation")
        .root;
    (play_space, replay_space, start)
}

/// The offers of a linear-cost check: `count` sends of distinct values on one collection of
/// [`SPACE`].
pub fn offers(count: usize) -> Vec<SpaceOp> {
    let channel = string("rrs-linear-offers");
    (0..count)
        .map(|value| {
            SpaceOp::Produce(send_on(
                SPACE,
                &channel,
                i64::try_from(value).expect("an offer count fits an i64"),
                false,
            ))
        })
        .collect()
}
