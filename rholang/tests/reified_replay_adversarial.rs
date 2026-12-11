//! The adversarial replay checks of R.10 of the replay design that need a script of their own.
//!
//! Added by R.10 of the replay design. A queue of many offers replays in reverse play order with
//! linear work (item B). A log without the first event of one job leaves a dormant ticket (item
//! C2). An out-of-phlo play whose replay leaves a dormant ticket passes the check of a failed
//! deploy (item C3). The timed check of item B runs only on request, so it is in
//! `reified_replay_timed.rs`.

#[path = "support/mod.rs"]
mod support;

use models::rhoapi::Par;
use models::rust::space_factory_urn::SpaceInner;
use rholang::rust::interpreter::accounting::costs::{searches_cost, Cost};
use rholang::rust::interpreter::accounting::CostManager;
use rholang::rust::interpreter::errors::InterpreterError;
use rholang::rust::interpreter::interpreter::EvaluateResult;
use rholang::rust::interpreter::reified::charges::search_charger;
use rholang::rust::interpreter::spaces::agent::{SpaceEnv, SpaceOp, SpaceOutcome};
use rholang::rust::interpreter::spaces::errors::SpaceError;
use rholang::rust::interpreter::spaces::families::FamilyAgent;
use rholang::rust::interpreter::spaces::namespace;
use rspace_plus_plus::rspace::checkpoint::Checkpoint;
use rspace_plus_plus::rspace::errors::RSpaceError;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::hashing::stable_hash_provider::hash;
use rspace_plus_plus::rspace::rspace_interface::ISpace;
use rspace_plus_plus::rspace::search_charge;
use rspace_plus_plus::rspace::space_store_handle::{ParkOutcome, SpaceTxnError};
use rspace_plus_plus::rspace::trace::event::{Event, IOEvent};
use support::agent::{
    any, budget, create, data_channel, env_over, exactly, play_and_replay, receive_on, run,
    send_on, string, ParRSpace, ParReplay, RecordingHost,
};
use support::replay_order::{
    created, creation_of, drive_replay, offers, play_script, reverse_order, JobId, SPACE,
};

/// The offers of the default linear-cost check.
const OFFERS: usize = 1_000;

/// The constant `c` of the bound `2n + c` on the transactions of a replay.
const STAGING_SLACK: usize = 2;

/// The factor `f` of the bound `f * n` on the wakes of a replay.
const WAKE_FACTOR: usize = 1;

/// Added by R.10 of the replay design: [`OFFERS`] queue offers replay in reverse play order with
/// linear work (item B). Each offer except the first parks once and wakes once. So the attempts
/// are `2n - 1`, the parks and the wakes are `n - 1`, and no park retries. Each attempt begins one
/// transaction. Replay commits `n` transactions that stage what play staged.
#[tokio::test]
async fn replay_reverse_queue_offers_stay_linear() {
    let n = OFFERS;
    let script = offers(n);
    let (play_space, replay_space, start) = created(SpaceInner::Queue).await;
    let (play_host, play_seen) = RecordingHost::new(play_space.clone());
    let (played, _) = play_script(&FamilyAgent, &env_over(play_host, &budget()), &script).await;
    let Checkpoint { root, log } = play_space
        .create_checkpoint()
        .await
        .expect("a checkpoint after play");
    replay_space
        .rig_and_reset(start, log)
        .await
        .expect("the replay rigs the play log");
    let (replay_host, replay_seen) = RecordingHost::new(replay_space.clone());
    let drive = drive_replay(
        &FamilyAgent,
        &env_over(replay_host, &budget()),
        &script,
        &reverse_order(n),
    )
    .await;
    assert_eq!(
        drive.shown, played,
        "the results, the cost logs and the phlo"
    );
    assert_eq!(
        drive.ends,
        (0..n).map(|op| JobId { op, round: 0 }).collect::<Vec<_>>(),
        "the jobs end in play order"
    );
    assert_eq!(
        (drive.attempts, drive.parks, drive.wakes, drive.retries),
        (2 * n - 1, n - 1, n - 1, 0)
    );
    {
        let play_seen = play_seen.lock().expect("the record lock");
        let replay_seen = replay_seen.lock().expect("the record lock");
        assert_eq!(
            replay_seen.begins.len(),
            drive.attempts,
            "one transaction for each attempt"
        );
        assert_eq!(replay_seen.commits.len(), n, "one commit for each job");
        assert_eq!(
            replay_seen.staged.len(),
            play_seen.staged.len(),
            "replay stages what play staged"
        );
        assert!(replay_seen.begins.len() <= 2 * n + STAGING_SLACK);
        assert!(drive.wakes <= WAKE_FACTOR * n);
    }
    replay_space
        .check_replay_data()
        .await
        .expect("every recorded event is used");
    assert_eq!(
        replay_space
            .create_checkpoint()
            .await
            .expect("a checkpoint after replay")
            .root,
        root
    );
}

/// Added by R.10 of the replay design (item C2). A log without the first event of one job leaves
/// that job dormant, and the replay data check fails. Three queue jobs run in play. The test
/// removes the anchor consume of the second job from the log. Replay then finds no row for the
/// second job, so its ticket has no position. The third job waits on the rows of the second job.
#[tokio::test]
async fn replay_without_the_anchor_of_a_job_fails_its_data_check() {
    let (play_space, replay_space, start) = created(SpaceInner::Queue).await;
    let (a, b) = (string("rrs-c2-a"), string("rrs-c2-b"));
    let script = vec![
        SpaceOp::Produce(send_on(SPACE, &a, 1, false)),
        SpaceOp::Produce(send_on(SPACE, &b, 2, false)),
        SpaceOp::Consume(receive_on(SPACE, &a, "taker", any())),
    ];
    let play_env = env_over(play_space.clone(), &budget());
    let (played, _) = play_script(&FamilyAgent, &play_env, &script).await;
    let Checkpoint { log, .. } = play_space
        .create_checkpoint()
        .await
        .expect("a checkpoint after play");
    let config = hash(&namespace::gprivate(namespace::config_channel(SPACE)));
    let anchors: Vec<usize> = log
        .iter()
        .enumerate()
        .filter_map(|(at, event)| match event {
            Event::IoEvent(IOEvent::Consume(consume))
                if consume.channel_hashes == [config.clone()] =>
            {
                Some(at)
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        anchors.len(),
        3,
        "each job stages its anchor first (rule R0)"
    );
    let mut without = log.clone();
    without.remove(anchors[1]);
    replay_space
        .rig_and_reset(start, without)
        .await
        .expect("the replay rigs the log without the anchor");
    let drive = drive_replay(
        &FamilyAgent,
        &env_over(replay_space.clone(), &budget()),
        &script,
        &[0, 1, 2],
    )
    .await;
    let first = JobId { op: 0, round: 0 };
    assert_eq!(
        drive.ends,
        vec![first],
        "only the job before the removed anchor ends"
    );
    assert_eq!(drive.shown.get(&first), played.get(&first));
    let second = drive
        .waiting
        .get(&JobId { op: 1, round: 0 })
        .expect("the second job waits");
    assert!(
        second.contains("position: None"),
        "the second job is dormant: {second}"
    );
    let third = drive
        .waiting
        .get(&JobId { op: 2, round: 0 })
        .expect("the third job waits");
    assert!(
        !third.contains("position: None"),
        "the third job has a row: {third}"
    );
    match replay_space.check_replay_data().await {
        Err(RSpaceError::UnusedCommEvent { leftover_count, .. }) => assert!(
            leftover_count >= 2,
            "the two tickets are left: {leftover_count}"
        ),
        other => panic!("a replay without the first event of a job fails the check: {other:?}"),
    }
}

/// The phlo of the setup and of the probe of the out-of-phlo check.
const AMPLE_PHLO: i64 = 1_000_000_000;

/// The records that the receive of the out-of-phlo check searches.
const CANDIDATES: i64 = 400;

/// A play space and its replay space with [`SPACE`] created as a bag and [`CANDIDATES`] records
/// stored on `x`, and the root after the setup.
async fn seeded(x: &Par) -> (ParRSpace, ParReplay, Blake2b256Hash) {
    let (play_space, replay_space) = play_and_replay().await;
    let setup = CostManager::new(Cost::create(AMPLE_PHLO, "rrs c3 setup"));
    let env = env_over(play_space.clone(), &setup);
    create(&FamilyAgent, &env, creation_of(SpaceInner::Bag)).await;
    for value in 0..CANDIDATES {
        run(
            &FamilyAgent,
            &env,
            SpaceOp::Produce(send_on(SPACE, x, value, false)),
        )
        .await
        .expect("a candidate is stored");
    }
    let start = play_space
        .create_checkpoint()
        .await
        .expect("a checkpoint after the setup")
        .root;
    (play_space, replay_space, start)
}

/// Runs `script` as the jobs of one deploy over `env`. Each job has job charges of its own, and
/// all jobs charge the cost manager of `env`. The jobs run in the scope of its search charger, as
/// `run_job` runs a space job (cost mapping C1.5).
async fn deploy_jobs(env: &SpaceEnv, script: &[SpaceOp]) -> Vec<Result<SpaceOutcome, SpaceError>> {
    search_charge::charged(search_charger(&env.cost), async {
        let mut results = Vec::with_capacity(script.len());
        for op in script {
            results.push(run(&FamilyAgent, env, op.clone()).await);
        }
        results
    })
    .await
}

/// True when `result` failed out of phlo, by the class that the reducer gives it (C1.6).
fn out_of_phlo(result: &Result<SpaceOutcome, SpaceError>) -> bool {
    matches!(
        result,
        Err(error) if matches!(
            InterpreterError::from(error.clone()),
            InterpreterError::OutOfPhlogistonsError
        )
    )
}

/// Added by R.10 of the replay design: an out-of-phlo play whose replay leaves a dormant ticket
/// passes the check of a failed deploy (item C3). The deploy has two bag jobs. The receive `X`
/// searches many records and runs out of phlo at that search. The send `Y` then fails at its first
/// charge, so the log has no row of it. Replay charges no search inline, so `Y` reaches
/// CHECK-READY and parks with a dormant ticket. The search charge of legacy replay then gives out
/// of phlo at the limit, as play does.
#[tokio::test]
async fn out_of_phlo_play_with_a_dormant_replay_ticket_passes() {
    let (x, y) = (string("rrs-c3-x"), string("rrs-c3-y"));
    let script = vec![
        SpaceOp::Consume(receive_on(SPACE, &x, "probe", exactly(-1))),
        SpaceOp::Produce(send_on(SPACE, &y, 1, false)),
    ];
    let (probe_space, _, _) = seeded(&x).await;
    let probe = CostManager::new(Cost::create(AMPLE_PHLO, "rrs c3 probe"));
    let probed = deploy_jobs(&env_over(probe_space.clone(), &probe), &script).await;
    assert!(
        probed.iter().all(Result::is_ok),
        "the probe has enough phlo: {probed:?}"
    );
    let charges = probe.get_log();
    let search = charges
        .iter()
        .enumerate()
        .filter(|(_, charge)| charge.operation == "search")
        .max_by_key(|(_, charge)| charge.value)
        .map(|(at, _)| at)
        .expect("the probe charges a search");
    let before: i64 = charges[..search]
        .iter()
        .map(|charge| charge.value.max(0))
        .sum();
    let limit = before + charges[search].value - 1;

    let (play_space, replay_space, start) = seeded(&x).await;
    let play_cost = CostManager::new(Cost::create(limit, "rrs c3 play"));
    let played = deploy_jobs(&env_over(play_space.clone(), &play_cost), &script).await;
    assert!(
        played.iter().all(out_of_phlo),
        "both jobs run out of phlo: {played:?}"
    );
    let Checkpoint { log, .. } = play_space
        .create_checkpoint()
        .await
        .expect("a checkpoint after play");
    let (x_key, y_key) = (
        hash(&data_channel(SPACE, &x)),
        hash(&data_channel(SPACE, &y)),
    );
    assert!(
        log.iter().any(|event| matches!(
            event,
            Event::IoEvent(IOEvent::Consume(consume)) if consume.channel_hashes == [x_key.clone()]
        )),
        "play logs the receive before its search charge"
    );
    assert!(
        !log.iter().any(|event| matches!(
            event,
            Event::IoEvent(IOEvent::Produce(produce)) if produce.channel_hash == y_key
        )),
        "the log has no row of Y"
    );

    replay_space
        .rig_and_reset(start, log.clone())
        .await
        .expect("the replay rigs the play log");
    let pre_state = replay_space.create_soft_checkpoint().await;
    let replay_cost = CostManager::new(Cost::create(limit, "rrs c3 replay"));
    let replay_env = env_over(replay_space.clone(), &replay_cost);
    let replayed = deploy_jobs(&replay_env, &script).await;
    let ticket = match replayed.as_slice() {
        [Ok(_), Err(SpaceError::Substrate(SpaceTxnError::NotReady(ticket)))] => ticket.clone(),
        other => panic!("X replays its rows and Y waits on a dormant ticket: {other:?}"),
    };
    let charged = limit - replay_cost.get().value;
    let mut replay_result = EvaluateResult {
        cost: Cost::create(charged.saturating_sub(replay_cost.credits()), "deploy"),
        ..EvaluateResult::default()
    };
    let work = replay_space
        .search_work(&pre_state, 0..log.len())
        .await
        .expect("legacy replay walks the log");
    replay_result.charge_search(searches_cost(&work), limit, replay_cost.credits());
    assert!(
        matches!(replay_result.errors.as_slice(), [
            InterpreterError::OutOfPhlogistonsError
        ]),
        "replay is out of phlo, as play is: {:?}",
        replay_result.errors
    );
    assert_eq!(
        replay_result.cost.value, limit,
        "replay costs the limit, as play does"
    );

    let dormant = format!("{ticket:?}");
    assert!(dormant.contains("position: None"), "{dormant}");
    assert!(matches!(
        replay_env.store.park(ticket, Box::new(|| ())),
        Ok(ParkOutcome::Parked)
    ));
    assert_eq!(
        replay_space.check_replay_data().await,
        Err(RSpaceError::UnusedCommEvent {
            leftover_count: 1,
            leftover: vec![dormant]
        }),
        "only the dormant ticket of Y is left"
    );
    replay_space
        .rig(Vec::new())
        .await
        .expect("the check of a failed deploy discards what is left");
    replay_space
        .check_replay_data()
        .await
        .expect("the discard leaves a clean order state");
}
