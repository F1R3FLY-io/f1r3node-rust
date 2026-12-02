//! Added by the ca-canary merge of 2026-11-28 (open question 16; recording-format revision 2, Part
//! 4, step 6; coordinator decisions of 16:41 UTC; model NativeFiringRecord, part Deferral): the
//! native-replay forms of the rows of open question 16. A firing that ends within its bound spawns
//! its deferred operations in parallel, and the drain of the evaluation collects their errors with
//! no cut (reduce.rs `run_in_firing` and `spawn_deferred_operations`). The reducer-level forms are
//! in reduce_firing_tests.rs.

use super::*;
use crate::rust::interpreter::accounting::native_runtime::NativeReplayError;
use crate::rust::interpreter::reduce::with_sequential_deferred_runs;

const DRAIN_RUN: &str = r#"@"dr-svc"!(0)"#;
const DRAIN_NAMES: [&str; 4] = ["dr-a", "dr-b", "dr-c", "dr-z"];

/// The owner state of the drain row: the service of `owner`, whose body sends on "dr-a", "dr-b"
/// and "dr-c", and two stored receives whose bodies fail: on "dr-a" by a division by zero and on
/// "dr-b" by an index out of bound. No receive waits on "dr-c". The firing limit covers the body.
const DRAIN_STORE: &str = r#"
    {% contract @"dr-svc"(_) = { @"dr-a"!(1) | @"dr-b"!(2) | @"dr-c"!(3) } %}[ owner ; 100000 ] |
    for (@x <- @"dr-a") { @"dr-z"!(x / 0) } |
    for (@x <- @"dr-b") { @"dr-z"!([x].nth(5)) }
"#;

const ORDER_RUN: &str = r#"@"pq-svc"!(0)"#;
const ORDER_NAMES: [&str; 2] = ["pq-svc", "pq"];

/// The owner state of the order rows: the service of `owner`, whose body sends two data on "pq".
/// The two produces are deferred in the firing and share their channel, so their run rows are
/// ordered by play: the later run row has the earlier one as its predecessor.
const ORDER_STORE: &str =
    r#"{% contract @"pq-svc"(_) = { @"pq"!(1) | @"pq"!(2) } %}[ owner ; 100000 ]"#;

/// The worker threads of the multi-thread runtime of the order rows. On one worker, tokio's
/// scheduler runs the task spawned last first (its LIFO slot), so play ran the later deferred
/// produce first in every measured round. The current-thread runtime runs them in spawn order.
const ORDER_WORKERS: usize = 1;

/// The rounds of each order row. `measure_out_of_order_deferred_runs` found the predecessor shape,
/// and the stall of the sequential replay, in 200 of 200 rounds on one worker (lanes/S6/builds/42,
/// 2026-11-28). The one-sided 99.9% lower bound of that rate is p = 0.001^(1/200) = 0.966, and 7
/// independent rounds all miss the shape with probability (1 - p)^7 = 5.2e-11, below 1e-9; 6
/// rounds give 1.5e-9.
const ORDER_ROUNDS: u16 = 7;

/// The rounds of each runtime in the measurement of the rate of out-of-order deferred runs.
const MEASURED_ROUNDS: u16 = 200;

/// The errors of `result` in their order, each aggregate flattened in place.
fn errors_in_order(result: &Result<(), InterpreterError>) -> Vec<String> {
    let mut pending: Vec<&InterpreterError> = result.as_ref().err().into_iter().collect();
    let mut errors = Vec::with_capacity(2);
    while let Some(error) = pending.pop() {
        match error {
            InterpreterError::AggregateError { interpreter_errors } => {
                pending.extend(interpreter_errors.iter().rev())
            }
            other => errors.push(format!("{other:?}")),
        }
    }
    errors
}

/// Whether play ran a deferred operation of a firing before an operation that the firing deferred
/// earlier, on a shared channel: a run row (introduction `Precharged(d)`) has as a predecessor the
/// run row of a later deferral row. A sequential replay in deferral order then starts the earlier
/// operation first, and it waits for the later one.
fn out_of_deferral_order(operations: &[NativeOperationRecord]) -> bool {
    let deferral_of = |row: &NativeOperationRecord| match row.introduction {
        Some(NativeObservationLink::Precharged(deferral)) => Some(deferral),
        _ => None,
    };
    operations.iter().any(|row| {
        deferral_of(row).is_some_and(|deferral| {
            row.predecessors.iter().any(|&predecessor| {
                deferral_of(&operations[predecessor]).is_some_and(|earlier| earlier > deferral)
            })
        })
    })
}

/// The seed of the deploy of round `round` of an order row.
fn order_seed(round: u16) -> [u8; 4] {
    let [high, low] = round.to_be_bytes();
    [b'p', b'q', high, low]
}

/// Plays the order service with the seed of `round`.
async fn play_order(round: u16, binding: &Arc<OwnerFundingBinding>, context: &str) -> Played {
    let played = play(ORDER_STORE, ORDER_RUN, &order_seed(round), binding).await;
    assert!(
        played.outcome.0.is_ok(),
        "{context}: play fails: {:?}",
        played.outcome.0
    );
    played
}

/// Replays `played` with its own journal.
async fn replay_order(
    played: &Played,
    binding: &Arc<OwnerFundingBinding>,
) -> Result<Replayed, String> {
    replay(
        played,
        &played.recording,
        Arc::clone(&played.operations),
        binding,
        &ORDER_NAMES,
    )
    .await
}

/// Whether the replay ended in the stall verdict of native replay (`NativeReplayError::Stalled`).
fn stalled(replayed: &Result<Replayed, String>) -> bool {
    let verdict = NativeReplayError::Stalled.to_string();
    match replayed {
        Ok(replayed) => {
            errors_in_order(&replayed.outcome.0)
                .iter()
                .any(|error| error.contains(&verdict))
                || replayed
                    .complete
                    .as_ref()
                    .is_err_and(|error| error.contains(&verdict))
        }
        Err(_) => false,
    }
}

/// Open question 16 (P; recording-format revision 2, Part 4, step 6
/// `deferred_ops_errors_are_drained_with_no_cut`; model NativeFiringRecord `DeferredErrorsDrained`,
/// control `CutAtFirstError`): the firing of the service ends within its bound and spawns its three
/// deferred produces. Two of them fire stored bodies that fail, and the third stores a datum on
/// "dr-c". Play reports both failures and keeps the datum, so the first failure cut neither the
/// other failure nor the third produce. Replay reports the same failures in the same order and
/// keeps the datum. The run uses the current thread: there the drain meets the failing bodies in
/// the order of their spawn, in play and in replay.
#[test]
fn deferred_ops_errors_are_drained_with_no_cut() {
    runtime(0).block_on(async {
        let funded = binding(&[]);
        let played = play(DRAIN_STORE, DRAIN_RUN, b"oq16-drain", &funded).await;
        let failures = errors_in_order(&played.outcome.0);
        assert_eq!(failures.len(), 2, "two failures: {failures:?}");
        assert!(
            failures
                .iter()
                .any(|failure| failure.contains("Division by zero")),
            "{failures:?}"
        );
        assert!(
            failures
                .iter()
                .any(|failure| failure.contains("index out of bound")),
            "{failures:?}"
        );
        let data = played_data(&played, &DRAIN_NAMES).await;
        assert_eq!(
            data.iter().map(Vec::len).collect::<Vec<_>>(),
            vec![0, 0, 1, 0],
            "the stored bodies took the data on dr-a and dr-b, and the datum on dr-c stays"
        );
        let replayed = replay(
            &played,
            &played.recording,
            Arc::clone(&played.operations),
            &funded,
            &DRAIN_NAMES,
        )
        .await;
        match &replayed {
            Ok(replayed) => assert_eq!(
                errors_in_order(&replayed.outcome.0),
                failures,
                "replay reports the failures of play in the same order"
            ),
            Err(error) => panic!("replay rejected: {error}"),
        }
        assert_replays(&played, replayed, &DRAIN_NAMES, "the drain").await;
    });
}

/// Open question 16 (P; recording-format revision 2, Part 4, step 6
/// `deferred_ops_spawn_in_parallel_replay_does_not_stall`; model NativeFiringRecord
/// `NoStallOnDeferredRuns`, control `SequentialDeferredRuns`): the firing defers two produces on
/// one channel and spawns them in parallel. On the one worker of a multi-thread runtime, play runs
/// the later deferred produce first, so the run row of the earlier one has the run row of the later
/// one as its predecessor (`out_of_deferral_order`). Replay spawns the deferred produces in
/// parallel too, so it does not stall on such a record, and it reproduces play in every round.
/// Anti-vacuity: at least one round has the predecessor shape. `measure_out_of_order_deferred_runs`
/// measured the rate of the shape; `ORDER_ROUNDS` makes a round set without the shape less likely
/// than 1e-9 at the measured rate.
#[test]
fn deferred_ops_spawn_in_parallel_replay_does_not_stall() {
    let runtime = runtime(ORDER_WORKERS);
    let mut out_of_order = 0_u16;
    for round in 0..ORDER_ROUNDS {
        let context = format!("workers {ORDER_WORKERS}, round {round}");
        let shaped = runtime.block_on(async {
            let funded = binding(&[]);
            let played = play_order(round, &funded, &context).await;
            let shaped = out_of_deferral_order(&played.operations);
            let replayed = replay_order(&played, &funded).await;
            assert_replays(&played, replayed, &ORDER_NAMES, &context).await;
            shaped
        });
        out_of_order += u16::from(shaped);
    }
    assert!(
        out_of_order > 0,
        "no round ran a deferred operation before an operation deferred earlier"
    );
}

/// Open question 16 (NC; recording-format revision 2, Part 4, step 6
/// `sequential_deferred_runs_stall_native_replay`; model NativeFiringRecord control
/// `SequentialDeferredRuns`, which refutes `NoStallOnDeferredRuns`): the records of the rounds of
/// `deferred_ops_spawn_in_parallel_replay_does_not_stall` that have the predecessor shape, replayed
/// in the test-only sequential mode of reduce.rs `spawn_deferred_operations`, in which the deferred
/// operations run one at a time in deferral order. When replay defers the produces in play's
/// deferral order, the earlier operation waits for its predecessor, which never starts, so every
/// live task waits and native replay declares its stall verdict (`NativeReplayError::Stalled`).
/// When replay defers them in the other order, the sequential replay reproduces play; no other end
/// is allowed. The same record replays with the parallel spawn, so the sequential mode alone causes
/// the stall. Anti-vacuity: at least one round ends in the stall verdict (`ORDER_ROUNDS`).
#[test]
fn sequential_deferred_runs_stall_native_replay() {
    let runtime = runtime(ORDER_WORKERS);
    let mut stalls = 0_u16;
    for round in 0..ORDER_ROUNDS {
        let context = format!("workers {ORDER_WORKERS}, round {round}");
        let stalled_round = runtime.block_on(async {
            let funded = binding(&[]);
            let played = play_order(round, &funded, &context).await;
            if !out_of_deferral_order(&played.operations) {
                return false;
            }
            let sequential = with_sequential_deferred_runs(replay_order(&played, &funded)).await;
            let stalled_round = stalled(&sequential);
            if !stalled_round {
                assert_replays(&played, sequential, &ORDER_NAMES, &context).await;
            }
            let parallel = replay_order(&played, &funded).await;
            assert_replays(&played, parallel, &ORDER_NAMES, &context).await;
            stalled_round
        });
        stalls += u16::from(stalled_round);
    }
    assert!(
        stalls > 0,
        "no sequential replay of a record out of deferral order stalled"
    );
}

/// Open question 16 (coordinator decision 2 of 16:41 UTC): the measurement behind `ORDER_WORKERS`
/// and `ORDER_ROUNDS`. On the current thread and on 1, 2 and 8 workers, it plays the order service
/// `MEASURED_ROUNDS` times and prints the number of rounds whose record has the predecessor shape,
/// how many of those the parallel replay reproduces, and how many of those end in the stall verdict
/// in the sequential mode. It measures; it checks nothing, so it runs only on demand.
#[test]
#[ignore = "measurement of the rate of out-of-order deferred runs, run on demand"]
fn measure_out_of_order_deferred_runs() {
    for workers in [0, 1, 2, 8] {
        let runtime = runtime(workers);
        let (mut shaped, mut reproduced, mut stalls) = (0_u16, 0_u16, 0_u16);
        for round in 0..MEASURED_ROUNDS {
            let context = format!("workers {workers}, round {round}");
            let (shape, parallel, sequential) = runtime.block_on(async {
                let funded = binding(&[]);
                let played = play_order(round, &funded, &context).await;
                if !out_of_deferral_order(&played.operations) {
                    return (false, false, false);
                }
                let parallel = replay_order(&played, &funded)
                    .await
                    .is_ok_and(|replayed| replayed.outcome.0.is_ok() && replayed.complete.is_ok());
                let sequential =
                    stalled(&with_sequential_deferred_runs(replay_order(&played, &funded)).await);
                (true, parallel, sequential)
            });
            shaped += u16::from(shape);
            reproduced += u16::from(parallel);
            stalls += u16::from(sequential);
        }
        println!(
            "workers {workers}: {shaped} of {MEASURED_ROUNDS} rounds out of deferral order; \
             the parallel replay reproduced {reproduced} of them; the sequential replay stalled \
             in {stalls} of them"
        );
    }
}
