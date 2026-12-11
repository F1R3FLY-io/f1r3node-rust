//! The timed check of R.10 of the replay design.
//!
//! Added by R.10 of the replay design (item B). The time of a replay of queue offers in reverse
//! play order grows linearly with the offers. The check runs only on request, with the release
//! profile on one idle core, so it has a test target of its own. The test
//! `replay_reverse_queue_offers_stay_linear` of `reified_replay_adversarial.rs` checks the counts
//! of the same replay in each run.

#[path = "support/mod.rs"]
mod support;

use std::time::{Duration, Instant};

use models::rust::space_factory_urn::SpaceInner;
use rholang::rust::interpreter::spaces::agent::SpaceOp;
use rholang::rust::interpreter::spaces::families::FamilyAgent;
use rspace_plus_plus::rspace::checkpoint::Checkpoint;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::rspace_interface::ISpace;
use rspace_plus_plus::rspace::trace::event::Event;
use support::agent::{budget, env_over, ParReplay};
use support::replay_order::{created, drive_replay, offers, play_script, reverse_order};

/// The sizes of the timed linear-cost check.
const TIMED_SIZES: [usize; 4] = [1_000, 2_000, 4_000, 8_000];

/// The runs of each size. The check keeps the fastest run.
const TIMED_RUNS: usize = 5;

/// The largest time ratio of two sizes in a row. Linear work gives a ratio near 2.
const DOUBLING_RATIO: f64 = 2.5;

/// The fastest of [`TIMED_RUNS`] drives of `script` in `order` over a replay rigged at `start`
/// with `log`. Only the drive is timed. The rig and the checks are outside the timed section.
async fn fastest_drive(
    replay_space: &ParReplay,
    start: &Blake2b256Hash,
    log: &[Event],
    script: &[SpaceOp],
    order: &[usize],
) -> Duration {
    let mut fastest = Duration::MAX;
    for _ in 0..TIMED_RUNS {
        replay_space
            .rig_and_reset(start.clone(), log.to_vec())
            .await
            .expect("the replay rigs the play log");
        let env = env_over(replay_space.clone(), &budget());
        let began = Instant::now();
        let drive = drive_replay(&FamilyAgent, &env, script, order).await;
        let took = began.elapsed();
        assert!(
            drive.waiting.is_empty(),
            "every job ends: {:?}",
            drive.waiting
        );
        fastest = fastest.min(took);
    }
    fastest
}

/// Added by R.10 of the replay design (item B). The time of a reverse-order replay of queue offers
/// grows less than 2.5 times for each doubling from 1,000 to 8,000 offers. The check keeps the
/// fastest of five runs of each size. It also prints the time of a replay in play order. That time
/// tells a cost of the store from a cost of the order state. Run it with the release profile on
/// one idle core.
#[tokio::test]
#[ignore = "timed: run with --release on an idle core (R.10 of the replay design)"]
async fn replay_reverse_queue_offers_time_grows_linearly() {
    let mut reverse = Vec::with_capacity(TIMED_SIZES.len());
    let mut forward = Vec::with_capacity(TIMED_SIZES.len());
    for size in TIMED_SIZES {
        let script = offers(size);
        let (play_space, replay_space, start) = created(SpaceInner::Queue).await;
        play_script(
            &FamilyAgent,
            &env_over(play_space.clone(), &budget()),
            &script,
        )
        .await;
        let Checkpoint { log, .. } = play_space
            .create_checkpoint()
            .await
            .expect("a checkpoint after play");
        let in_play_order: Vec<usize> = (0..size).collect();
        let in_reverse_order = reverse_order(size);
        reverse.push(fastest_drive(&replay_space, &start, &log, &script, &in_reverse_order).await);
        forward.push(fastest_drive(&replay_space, &start, &log, &script, &in_play_order).await);
    }
    for ((size, reverse_time), forward_time) in TIMED_SIZES.iter().zip(&reverse).zip(&forward) {
        eprintln!("offers {size}: reverse order {reverse_time:?}, play order {forward_time:?}");
    }
    for (pair, sizes) in reverse.windows(2).zip(TIMED_SIZES.windows(2)) {
        let ratio = pair[1].as_secs_f64() / pair[0].as_secs_f64();
        assert!(
            ratio < DOUBLING_RATIO,
            "from {} to {} offers the reverse replay takes {ratio:.2} times as long",
            sizes[0],
            sizes[1]
        );
    }
}
