// P4 integration tests of the replay of space operations (P4 design D.5, the leaf
// rrs-consensus-replay-consult, readiness review S10).
//
// Play and replay run on one in-memory store, as a validator and a block producer share a
// history. Each test plays deploys with space operations, then replays them from the same start
// root with the play logs, and requires the same roots, the same costs and a replay that
// consumes the complete logs. Two protocols run, as in the ordinary regression suite:
//
// * Protocol D creates a checkpoint after each deploy, in play and in replay. The session of the
//   shared harness (`support::session`) runs it: each deploy plays as Casper plays a deploy
//   (`process_deploy`), and rigged replay certifies it from its pre-state.
// * Protocol B is the block protocol of Casper. Play takes the event log of each deploy and
//   creates one checkpoint for the block. Replay replays the deploys on one replay runtime and
//   creates one checkpoint, as `replay_deploys` does (`support::certify`, `certify_block`).
//
// A tampered log must fail the certification, with the typed code `ReplayDivergence` or with
// COMM events of the log unused. A reporting runtime must replay the space operations like a
// replay runtime, as Casper reports a block (`casper/src/rust/reporting_casper.rs`). A deploy
// that fails, also when it runs out of phlo inside a space transaction, must replay to the same
// error and the same cost (decision 36). Casper settles a failed deploy at its pre-state root.

#[path = "../../models/tests/support/reified_strategies.rs"]
mod reified_strategies;

#[path = "support/mod.rs"]
mod support;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::Duration;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::Par;
use reified_strategies::{gint, gstring};
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::errors::InterpreterError;
use rholang::rust::interpreter::interpreter::EvaluateResult;
use rholang::rust::interpreter::reified::costs::FIRE_ROUND_CAP;
use rholang::rust::interpreter::reified::scope::{classify_space_ref, SpaceRef};
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::spaces::namespace::{self, CollectionKey, NativeSpace};
use rholang::rust::interpreter::spaces::record;
use rholang::rust::interpreter::test_utils::resources::replay_charged;
use rspace_plus_plus::rspace::errors::RSpaceError;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::hashing::stable_hash_provider::hash;
use rspace_plus_plus::rspace::reporting_rspace::ReportingEvent;
use rspace_plus_plus::rspace::trace::event::{Event, IOEvent};
use support::certify::{
    assert_block_certified, assert_certified, assert_reproduces, certify, certify_block,
    initial_phlo, play_block, rejected, verdict, BlockDeploy, Chain, Played, PlayedBlock,
    AMPLE_LIMIT,
};
use support::session::{Injections, Session};

/// True when `event` is a COMM whose consume is on the channel with the hash `key`.
fn is_comm_on(event: &Event, key: &Blake2b256Hash) -> bool {
    match event {
        Event::Comm(comm) => comm.consume.channel_hashes.as_slice() == std::slice::from_ref(key),
        Event::IoEvent(_) => false,
    }
}

const PHLO: u64 = AMPLE_LIMIT;

/// A deploy that creates a space and two names of it. The handle goes to `@"rrs-handle"` and
/// the names go to `@"rrs-names"`.
const SETUP: &str = r#"
new factory(`rho:space:hashmap:queue`) in {
  for (queue <- factory!?("default")) {
    @"rrs-handle"!(*queue) |
    for (a <- queue!?("gensym")) {
      for (b <- queue!?("gensym")) {
        @"rrs-names"!(*a, *b)
      }
    }
  }
}
"#;

/// `body` with the handle of the setup space bound to `queue` and its names bound to `a` and
/// `b`.
fn with_space(body: &str) -> String {
    format!("for (queue <<- @\"rrs-handle\") {{ for (a, b <<- @\"rrs-names\") {{\n{body}\n}} }}")
}

/// A deploy of a test: its label (the source of its random state) and its source.
struct Program {
    label: String,
    source: String,
}

fn program(label: &str, source: String) -> Program {
    Program {
        label: label.to_owned(),
        source,
    }
}

fn error_codes(errors: &[InterpreterError]) -> Vec<String> {
    let mut codes = Vec::with_capacity(errors.len());
    for error in errors {
        push_codes(error, &mut codes);
    }
    codes
}

fn push_codes(error: &InterpreterError, codes: &mut Vec<String>) {
    match error {
        InterpreterError::AggregateError { interpreter_errors } => {
            for inner in interpreter_errors {
                push_codes(inner, codes);
            }
        }
        InterpreterError::ReduceError(message) => codes.push(
            message
                .strip_prefix("reified:")
                .and_then(|rest| rest.split(':').next())
                .map(str::to_owned)
                .unwrap_or_else(|| message.clone()),
        ),
        other => codes.push(format!("{other:?}")),
    }
}

/// The URI of an injected name.
fn injected(name: &str) -> String { format!("rho:rrs:test:{name}") }

/// Plays `programs` in order under protocol D and under protocol B, each on a fresh store. Each
/// deploy must succeed. Under protocol D, the session checkpoints each deploy and certifies it by
/// rigged replay from its pre-state. Under protocol B, the deploys play as one block, and rigged
/// replay certifies the block on one replay runtime. The logs of protocol D, replayed as one
/// block, reach the post-state of protocol D.
/// Returns the session of protocol D and the event log of each deploy.
async fn play_replay_equal(programs: &[Program]) -> (Session, Vec<Vec<Event>>) {
    let mut session = Session::new().await;
    let start = session.play.get_root().await;
    let mut played = Vec::with_capacity(programs.len());
    for program in programs {
        let deploy = session.run(&program.source, &program.label).await;
        played.push((deploy.result, deploy.log));
    }
    let logs: Vec<Vec<Event>> = played.iter().map(|(_, log)| log.clone()).collect();
    let deploys: Vec<BlockDeploy> = programs
        .iter()
        .map(|program| BlockDeploy {
            term: program.source.clone(),
            label: program.label.clone(),
            limit: PHLO,
        })
        .collect();
    let block = play_block(&deploys).await;
    for ((result, _), program) in block.deploys.iter().zip(programs) {
        assert!(
            result.errors.is_empty(),
            "{}: the play in the block fails: {:?}",
            program.label,
            result.errors
        );
    }
    let certification = certify_block(&deploys, &block).await;
    assert_block_certified("protocol B", &block, &certification);
    // Changed by the base change to ca-canary: play orders the transactions of one space by the
    // schedule. So two plays of one program can reach two post-states. Before, the scheduler of
    // record I-11 ordered them, and the two plays reached one post-state. Now one replay runtime
    // replays the logs of protocol D as one block, and it must reach the post-state of protocol D.
    // The check compares no cost. On ca-canary, a COMM with a continuation that an earlier
    // checkpoint holds costs more than a COMM with a continuation in the hot store. This is also
    // true for a host COMM.
    let root = session.checkpoint().await;
    let protocol_d = PlayedBlock {
        deploys: played,
        pre_root: start,
        root: root.clone(),
        validator: session.validator().clone(),
    };
    let replayed = certify_block(&deploys, &protocol_d).await;
    for ((evaluation, complete), program) in replayed.deploys.iter().zip(programs) {
        let evaluation = evaluation.as_ref().unwrap_or_else(|error| {
            panic!(
                "{}: the replay as one block evaluates: {error:?}",
                program.label
            )
        });
        assert!(
            evaluation.errors.is_empty(),
            "{}: the replay as one block fails: {:?}",
            program.label,
            evaluation.errors
        );
        assert_eq!(
            complete,
            &Ok(()),
            "{}: the replay as one block uses each COMM event of the log",
            program.label
        );
    }
    assert_eq!(
        replayed.root.as_ref(),
        Ok(&root),
        "the logs of protocol D, replayed as one block, reach the post-state of protocol D"
    );
    (session, logs)
}

/// Plays `program` on `chain` with the phlo limit [`PHLO`]. The play must succeed, and rigged
/// replay must certify it from its pre-state.
async fn play_certified(chain: &mut Chain, program: &Program) -> Played {
    let played = chain.play(&program.source, &program.label, PHLO).await;
    assert!(
        played.result.errors.is_empty(),
        "{}: the play fails: {:?}",
        program.label,
        played.result.errors
    );
    let certification = certify(&played, &program.source, PHLO).await;
    assert_reproduces(&program.label, &played, &certification);
    played
}

/// The space of the setup of a play runtime.
async fn setup_space(runtime: &RhoRuntimeImpl) -> (NativeSpace, Vec<Par>) {
    let handle = runtime.get_data(&gstring("rrs-handle")).await;
    let handle = handle
        .first()
        .and_then(|datum| datum.a.pars.first())
        .expect("the setup stores the handle")
        .clone();
    let space = match classify_space_ref(&handle) {
        Ok(SpaceRef::Native(space)) => space,
        other => panic!("the handle is not a native space: {other:?}"),
    };
    let names = runtime.get_data(&gstring("rrs-names")).await;
    let names = names
        .first()
        .expect("the setup stores the names")
        .a
        .pars
        .clone();
    (space, names)
}

fn data_channel(space: NativeSpace, channel: &Par) -> Par {
    let key = CollectionKey::of_channel(channel).expect("a channel has a collection key");
    namespace::gprivate(namespace::data_channel(space, &key))
}

fn counter_channel(space: NativeSpace, channel: &Par) -> Par {
    let key = CollectionKey::of_channel(channel).expect("a channel has a collection key");
    namespace::gprivate(namespace::collection_counter(space, &key))
}

/// The number of COMMs of `log` whose consume is on `channel`.
fn comms_on(log: &[Event], channel: &Par) -> usize {
    let key = hash(channel);
    log.iter().filter(|event| is_comm_on(event, &key)).count()
}

/// The number of space COMMs of `log`: COMMs whose consume is on a Reified channel of
/// `channels`.
fn space_comms(log: &[Event], channels: &[Par]) -> usize {
    channels.iter().map(|channel| comms_on(log, channel)).sum()
}

async fn values(runtime: &RhoRuntimeImpl, channel: &str) -> Vec<Vec<Par>> {
    runtime
        .get_data(&gstring(channel))
        .await
        .into_iter()
        .map(|datum| datum.a.pars)
        .collect()
}

/// The step of the phlo sweep, in phlo.
const SWEEP_STEP: usize = 37;

/// The phlo limit of the divergent pair. It stops the endless re-issue after a few rounds.
const DIVERGENT_PHLO: u64 = 20_000;

/// A deploy as Casper compares its play and its replay: the error codes, which are empty for a
/// successful deploy, and the cost.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Outcome {
    codes: Vec<String>,
    used: u64,
}

impl Outcome {
    fn of(result: &EvaluateResult) -> Self {
        Self {
            codes: error_codes(&result.errors),
            used: u64::try_from(result.cost.value).expect("a cost is not negative"),
        }
    }
}

/// A deploy of the sweep: its program, its injected names, and the root that each of its plays
/// and replays starts from.
struct SweepDeploy<'a> {
    program: &'a Program,
    injections: &'a HashMap<String, Par>,
    root: &'a Blake2b256Hash,
}

/// The plays of the sweep by phlo limit: the outcome and the play of each.
type Plays = BTreeMap<u64, (Outcome, Played)>;

/// Plays `deploy` with the phlo limit `limit` from the seeded root. Play
/// checkpoints each deploy, so each play first resets the chain to the seeded root. Casper settles
/// a failed deploy at its pre-state root, so no test reads the root of a failed play.
async fn play_limit(chain: &mut Chain, deploy: &SweepDeploy<'_>, limit: u64) -> (Outcome, Played) {
    chain.reset(deploy.root).await;
    let played = chain
        .play_with(
            &deploy.program.source,
            &deploy.program.label,
            limit,
            deploy.injections.clone(),
        )
        .await;
    (Outcome::of(&played.result), played)
}

/// Certifies `played`, the play of `deploy` with the phlo limit `limit`, by rigged replay from the
/// seeded root against its event log, as validator replay does. Replay must give the error codes
/// and the cost of play and use each COMM event of the log. A deploy that succeeds must also
/// reach the root of play.
async fn replay_limit(deploy: &SweepDeploy<'_>, limit: u64, played: &Played) {
    let certification = certify(played, &deploy.program.source, limit).await;
    let root = played.result.errors.is_empty().then_some(&played.root);
    assert_certified(
        &format!("{} at {limit}", deploy.program.label),
        &played.result,
        root,
        &certification,
    );
}

/// The error codes of the play of `deploy` with the limit `limit`. Each limit plays once, and
/// `plays` keeps its outcome and its play.
async fn played_codes(
    plays: &mut Plays,
    chain: &mut Chain,
    deploy: &SweepDeploy<'_>,
    limit: u64,
) -> Vec<String> {
    if let Some((outcome, _)) = plays.get(&limit) {
        return outcome.codes.clone();
    }
    let played = play_limit(chain, deploy, limit).await;
    let codes = played.0.codes.clone();
    plays.insert(limit, played);
    codes
}

/// A limit in `(low, high]` at which the outcome of play changes: the codes of play at the
/// limit differ from its codes one phlo below the limit. Play has other codes at `low` than at
/// `high`, and the bisection keeps that true of its bounds.
async fn outcome_change(
    plays: &mut Plays,
    chain: &mut Chain,
    deploy: &SweepDeploy<'_>,
    mut low: u64,
    mut high: u64,
) -> u64 {
    let below = played_codes(plays, chain, deploy, low).await;
    while high - low > 1 {
        let middle = low + (high - low) / 2;
        match played_codes(plays, chain, deploy, middle).await == below {
            true => low = middle,
            false => high = middle,
        }
    }
    high
}

mod space_replay_consult {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_queue_replay_equal() {
        // The waiters and the drained records use their own collections, so the persistent
        // receive and the persistent send never meet as a divergent pair.
        let mut parks = String::from("use queue { ");
        for _ in 0..FIRE_ROUND_CAP + 2 {
            parks.push_str(r#"for (@v <- @"capped") { @"rrs-capped"!(v) } | "#);
        }
        parks.push_str("Nil }");
        let programs = vec![
            program("rrs-p4-replay-setup", SETUP.to_owned()),
            program(
                "rrs-p4-replay-enqueue",
                with_space("a!(1) | a!(2) | b!(10)"),
            ),
            program(
                "rrs-p4-replay-dequeue",
                with_space(r#"for (@x <- a) { for (@y <- a) { @"rrs-out"!(x, y) } } | a!(3)"#),
            ),
            program(
                "rrs-p4-replay-persistent",
                with_space(
                    r#"b!!(20) | for (@z <- b) { @"rrs-b"!(z) } | for (@w <- b) { @"rrs-b"!(w) }"#,
                ),
            ),
            program(
                "rrs-p4-replay-drain-fill",
                with_space(r#"use queue { @"drain"!(1) | @"drain"!(2) | @"drain"!(3) }"#),
            ),
            program(
                "rrs-p4-replay-drain",
                with_space(r#"use queue { for (@d <= @"drain") { @"rrs-drained"!(d) } }"#),
            ),
            program("rrs-p4-replay-capped-park", with_space(&parks)),
            program(
                "rrs-p4-replay-capped-send",
                with_space(r#"use queue { @"capped"!!(8) }"#),
            ),
            program(
                "rrs-p4-replay-two-spaces",
                with_space(
                    r#"
new factory(`rho:space:hashmap:queue`) in {
  for (other <- factory!?("default")) {
    for (c <- other!?("gensym")) {
      c!(1) | c!(2) | b!(3) | b!(4) | for (@x <- c) { b!(x) } | for (@y <- b) { c!(y) } |
      use other { @"jobs"!(5) | for (@z <- @"jobs") { b!(z) } }
    }
  }
}
"#,
                ),
            ),
        ];
        let (session, logs) = play_replay_equal(&programs).await;
        // The replay is not vacuous: the play logs hold space COMMs.
        let (space, names) = setup_space(&session.play).await;
        let mut channels: Vec<Par> = names
            .iter()
            .flat_map(|name| [data_channel(space, name), counter_channel(space, name)])
            .collect();
        channels.push(namespace::gprivate(namespace::space_counter(space)));
        for name in [gstring("drain"), gstring("capped")] {
            channels.push(data_channel(space, &name));
            channels.push(counter_channel(space, &name));
        }
        for (program, log) in programs.iter().zip(&logs).skip(1) {
            assert!(
                space_comms(log, &channels) >= 1,
                "{}: the deploy logs space COMMs",
                program.label
            );
        }
        assert_eq!(
            comms_on(&logs[5], &data_channel(space, &gstring("drain"))),
            3,
            "the persistent receive drains the three records in one operation"
        );
        let capped = gstring("capped");
        assert_eq!(
            comms_on(&logs[7], &data_channel(space, &capped)),
            FIRE_ROUND_CAP + 2,
            "the capped send fires every waiter"
        );
        assert_eq!(
            comms_on(&logs[7], &counter_channel(space, &capped)),
            2,
            "the capped send re-issues once"
        );
        // A failed deploy replays to the same failure and the same cost: Casper replays every
        // deploy of a block and rejects the block on a status or cost mismatch
        // (casper/src/rust/rholang/replay_runtime.rs, `run_user_deploy`). The first deploy
        // aborts after space operations. The second is a divergent pair that runs until the phlo
        // is spent, so its last space transaction fails at commit.
        //
        // The session settles a failed deploy at its pre-state root, as Casper does
        // (`process_deploy`), and rigged replay certifies it from that root. Replay must give the
        // error codes and the cost of play.
        let failing = [
            (
                program(
                    "rrs-p4-replay-abort",
                    with_space(
                        r#"for (_ <- queue!?("produce", *a, [1])) { a!(2) | @"rrs-x"!(3; k=1) }"#,
                    ),
                ),
                PHLO,
                "ParamsUnsupported",
            ),
            (
                program(
                    "rrs-p4-replay-divergent",
                    with_space("for (@x <= b) { Nil } | b!!(1)"),
                ),
                DIVERGENT_PHLO,
                "OutOfPhlogistonsError",
            ),
        ];
        for (failing, phlo, code) in failing {
            // The session plays the setup and the enqueue, then plays the failed deploy, reverts
            // it and certifies it by rigged replay.
            let (mut session, _) = play_replay_equal(&programs[..2]).await;
            let deploy = session
                .deploy_full(&failing.source, &failing.label, &Injections::new(), phlo)
                .await;
            assert_eq!(deploy.codes(), vec![code], "{}", failing.label);
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_queue_replay_equal_handle_calls() {
        let calls = with_space(
            r#"
for (n <- queue!?("gensym")) {
  for (@c <- queue!?("config")) {
    for (@k <- queue!?("qualifier")) {
      for (@e <- queue!?("frobnicate")) {
        for (@p <- queue!?("produce", *a, [1, 2])) {
          for (@x, @y <- a) {
            @"rrs-out"!(k, e, p, x, y) | n!(c)
          }
        }
      }
    }
  }
} |
new ret in { queue!(1, "gensym") | queue!(*ret, ["gensym"]) } |
new spaceAgent(`rho:space:getSpaceAgent`), equal(`rho:assert:assertEqual`) in {
  for (@capability <- spaceAgent!?(*queue)) {
    for (@same <- equal!?(capability, capability)) { @"rrs-system"!(same) }
  }
}
"#,
        );
        let programs = vec![
            program("rrs-p4-replay-calls-setup", SETUP.to_owned()),
            program("rrs-p4-replay-calls", calls),
            program(
                "rrs-p4-replay-calls-persistent",
                with_space(
                    r#"for (_ <- queue!?("produce", *b, [3]; persistent=true)) { for (@v <- b) { @"rrs-v"!(v) } }"#,
                ),
            ),
        ];
        let (_, logs) = play_replay_equal(&programs).await;
        let handle_op = namespace::gprivate(namespace::op_channel(namespace::HANDLE_OP));
        assert!(
            comms_on(&logs[1], &handle_op) >= 7,
            "the calls reach HANDLE_OP: {}",
            comms_on(&logs[1], &handle_op)
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_queue_replay_peek_and_parked() {
        // Continuations parked by an earlier deploy fire in a later deploy, peeks keep their
        // records, and a produce on a peek waiter offers its datum again (E4 to E7).
        let programs = vec![
            program("rrs-p4-replay-parked-setup", SETUP.to_owned()),
            program(
                "rrs-p4-replay-parked-park",
                with_space(r#"for (@x <<- a) { @"rrs-peeked"!(x) }"#),
            ),
            program(
                "rrs-p4-replay-parked-park-2",
                with_space(
                    r#"for (@y <- a) { @"rrs-taken"!(y) } | for (@z <= b) { @"rrs-always"!(z) }"#,
                ),
            ),
            program(
                "rrs-p4-replay-parked-wake",
                with_space("a!(1) | b!(2) | b!(3)"),
            ),
            program("rrs-p4-replay-parked-store", with_space("a!(4) | a!(5)")),
            program(
                "rrs-p4-replay-parked-peek",
                with_space(
                    r#"for (@p <<- a) { @"rrs-peek-a"!(p) } | for (@q <<- a) { @"rrs-peek-b"!(q) }"#,
                ),
            ),
        ];
        let (session, _) = play_replay_equal(&programs).await;
        // The play itself delivered every value.
        let play = &session.play;
        assert_eq!(values(play, "rrs-peeked").await, vec![vec![gint(1)]]);
        assert_eq!(values(play, "rrs-taken").await, vec![vec![gint(1)]]);
        let mut always: Vec<Vec<Par>> = values(play, "rrs-always").await;
        always.sort_by_key(|pars| format!("{pars:?}"));
        assert_eq!(always, vec![vec![gint(2)], vec![gint(3)]]);
        assert_eq!(values(play, "rrs-peek-a").await.len(), 1);
        assert_eq!(values(play, "rrs-peek-b").await.len(), 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_queue_replay_divergence_typed() {
        let mut session = Session::new().await;
        session.run(SETUP, "rrs-p4-divergence-setup").await;
        let (space, names) = setup_space(&session.play).await;
        let a = names.first().expect("the setup makes names").clone();
        session
            .run(&with_space("a!(1) | a!(2)"), "rrs-p4-divergence-seed")
            .await;
        // The pre-state of the dequeue, as a validator holds it before replay.
        let pre_root = session.history().root();
        let dequeue = program(
            "rrs-p4-divergence-dequeue",
            with_space(r#"for (@x <- a) { @"rrs-x"!(x) }"#),
        );
        // `Session::run` certifies the unchanged log of the dequeue.
        let played = session.run(&dequeue.source, &dequeue.label).await;
        let root = session.checkpoint().await;
        let log = played.log.clone();
        assert_eq!(comms_on(&log, &data_channel(space, &a)), 1);
        assert_eq!(comms_on(&log, &counter_channel(space, &a)), 1);
        // A log without the COMM of the data channel, or without the COMM of the counter, fails
        // the certification. The replay names the divergence with its own code, or it leaves
        // COMM events of the log unused (base edit E4).
        for tampered in [data_channel(space, &a), counter_channel(space, &a)] {
            let key = hash(&tampered);
            let log: Vec<Event> = log
                .iter()
                .filter(|event| !is_comm_on(event, &key))
                .cloned()
                .collect();
            let certification = session
                .validator()
                .certify(
                    &pre_root,
                    log,
                    &dequeue.source,
                    PHLO,
                    Blake2b512Random::create_from_bytes(dequeue.label.as_bytes()),
                    HashMap::new(),
                )
                .await;
            assert!(
                verdict(&played.result, Some(&root), &certification).is_err(),
                "the certification rejects a log without a space COMM"
            );
            // Changed by the base change to ca-canary (cost mapping C1.5): the search walk of
            // replay can also reject the log. The walk fails with `SearchMismatch` on an event of
            // the log that replay never committed, and Casper rejects the block with
            // `ReplayFailure::SearchMismatch` (`casper/src/rust/rholang/replay_runtime.rs`).
            match certification.evaluation.as_ref() {
                Ok(replayed) => assert!(
                    error_codes(&replayed.errors) == ["ReplayDivergence"]
                        || certification.complete.is_err(),
                    "a missing space COMM is a typed divergence or leaves COMM events unused: \
                     {:?}, {:?}",
                    replayed.errors,
                    certification.complete
                ),
                Err(error) => assert!(
                    matches!(
                        error,
                        InterpreterError::RSpaceError(RSpaceError::SearchMismatch(_))
                    ),
                    "a missing space COMM fails the search walk of replay: {error:?}"
                ),
            }
        }
        // Rigged replay of another program with the log of the dequeue also fails.
        let other = program(
            "rrs-p4-divergence-dequeue",
            with_space(r#"for (@x <- a) { @"rrs-y"!(x) }"#),
        );
        let certification = session
            .validator()
            .certify(
                &pre_root,
                log,
                &other.source,
                PHLO,
                Blake2b512Random::create_from_bytes(other.label.as_bytes()),
                HashMap::new(),
            )
            .await;
        assert!(
            rejected(&certification),
            "the certification rejects another program with the log of the dequeue"
        );
    }

    /// Added by R.10 of the replay design: a log with two space events of one job in swapped
    /// order fails the certification (item C1). The dequeue job logs a COMM on the counter
    /// channel and then a COMM on the data channel. After the swap, the rows of the log come in
    /// another order than the job stages them. So replay names a divergence or leaves events
    /// unused.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_queue_replay_swapped_events_fail() {
        let mut session = Session::new().await;
        session.run(SETUP, "rrs-r10-swap-setup").await;
        let (space, names) = setup_space(&session.play).await;
        let a = names.first().expect("the setup makes names").clone();
        session
            .run(&with_space("a!(1) | a!(2)"), "rrs-r10-swap-seed")
            .await;
        let pre_root = session.history().root();
        let dequeue = program(
            "rrs-r10-swap-dequeue",
            with_space(r#"for (@x <- a) { @"rrs-x"!(x) }"#),
        );
        let played = session.run(&dequeue.source, &dequeue.label).await;
        let root = session.checkpoint().await;
        let position = |channel: &Par| {
            let key = hash(channel);
            played
                .log
                .iter()
                .position(|event| is_comm_on(event, &key))
                .expect("the dequeue logs a COMM on the channel")
        };
        let counter = position(&counter_channel(space, &a));
        let data = position(&data_channel(space, &a));
        assert!(counter < data, "the bump comes before the take");
        let mut swapped = played.log.clone();
        swapped.swap(counter, data);
        let certification = session
            .validator()
            .certify(
                &pre_root,
                swapped,
                &dequeue.source,
                PHLO,
                Blake2b512Random::create_from_bytes(dequeue.label.as_bytes()),
                HashMap::new(),
            )
            .await;
        assert!(
            verdict(&played.result, Some(&root), &certification).is_err(),
            "the certification rejects a log with swapped space events"
        );
        match certification.evaluation.as_ref() {
            Ok(replayed) => {
                let codes = error_codes(&replayed.errors);
                assert!(
                    codes == ["ReplayDivergence"]
                        || codes == ["Substrate"]
                        || certification.complete.is_err(),
                    "a swap is a typed divergence or leaves COMM events unused: {codes:?}, {:?}",
                    certification.complete
                );
            }
            Err(error) => assert!(
                matches!(
                    error,
                    InterpreterError::RSpaceError(RSpaceError::SearchMismatch(_))
                ),
                "a swap fails the search walk of replay: {error:?}"
            ),
        }
    }

    /// The longest time that a replay of a dormant job may take.
    const DORMANT_REPLAY_LIMIT: Duration = Duration::from_secs(120);

    /// Added by R.10 of the replay design (item C4). A replay runtime that a deploy left with a
    /// dormant ticket replays the next deploy with a clean order state. The first replay runs
    /// the first deploy against an empty log, so its job is dormant. The same runtime then resets
    /// to the pre-state of the second deploy and replays it. The second replay must give the
    /// result and the cost of play, use each event of its log and reach the root of play.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_queue_pooled_replay_runtime_starts_clean() {
        let mut chain = Chain::new().await;
        play_certified(&mut chain, &program("rrs-r10-pool-setup", SETUP.to_owned())).await;
        let names = chain
            .values("rrs-names")
            .await
            .into_iter()
            .next()
            .expect("the setup stores the names");
        let [a, b] = <[Par; 2]>::try_from(names).expect("the setup makes two names");
        let injections = HashMap::from([(injected("a"), a), (injected("b"), b)]);
        let first = program(
            "rrs-r10-pool-first",
            format!("new a(`{}`) in {{ a!(1) }}", injected("a")),
        );
        let second = program(
            "rrs-r10-pool-second",
            format!("new b(`{}`) in {{ b!(2) }}", injected("b")),
        );
        let first_play = chain
            .play_with(&first.source, &first.label, PHLO, injections.clone())
            .await;
        assert!(
            first_play.result.errors.is_empty(),
            "{:?}",
            first_play.result.errors
        );
        let second_play = chain
            .play_with(&second.source, &second.label, PHLO, injections.clone())
            .await;
        assert!(
            second_play.result.errors.is_empty(),
            "{:?}",
            second_play.result.errors
        );

        let mut runtime = first_play.validator.runtime(&first_play.pre_root).await;
        tokio::time::timeout(
            DORMANT_REPLAY_LIMIT,
            replay_charged(
                &mut runtime,
                Vec::new(),
                &first.source,
                initial_phlo(PHLO),
                injections.clone(),
                first_play.random.clone(),
            ),
        )
        .await
        .expect("the replay of a dormant job ends")
        .expect("the replay of a dormant job evaluates");
        assert!(
            matches!(
                runtime.check_replay_data().await,
                Err(InterpreterError::RSpaceError(
                    RSpaceError::UnusedCommEvent { .. }
                ))
            ),
            "the first deploy leaves a dormant ticket"
        );
        runtime
            .reset(&second_play.pre_root)
            .await
            .expect("the runtime resets to the pre-state of the second deploy");
        let replayed = replay_charged(
            &mut runtime,
            second_play.log.clone(),
            &second.source,
            initial_phlo(PHLO),
            injections,
            second_play.random.clone(),
        )
        .await
        .expect("the replay of the second deploy evaluates");
        assert!(replayed.errors.is_empty(), "{:?}", replayed.errors);
        assert_eq!(replayed.cost.value, second_play.result.cost.value);
        runtime
            .check_replay_data()
            .await
            .expect("the second deploy uses every event of its log");
        assert_eq!(runtime.create_checkpoint().await.root, second_play.root);
    }

    /// The issue labels of a space row (cost mapping C1.1).
    const ISSUE_LABELS: [&str; 2] = ["consume storage", "produces storage"];

    /// The result labels of a space row (cost mapping C1.1).
    const RESULT_LABELS: [&str; 3] = ["comm copy", "event storage cost", "comm event storage cost"];

    /// The label of a search charge of the legacy path (cost mapping C1.5).
    const SEARCH_LABEL: &str = "search";

    /// The charge classes of items D3 and C5.9.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    enum ChargeClass {
        FirstIssue,
        LaterIssue,
        Search,
        Result,
    }

    /// The index of the first positive charge of each class in the cost log `charges`.
    fn first_of_each_class(charges: &[Cost]) -> BTreeMap<ChargeClass, usize> {
        let mut first = BTreeMap::new();
        let mut issued = false;
        for (at, charge) in charges.iter().enumerate() {
            let label: &str = &charge.operation;
            let class = match (charge.value > 0, issued) {
                (false, _) => None,
                (true, false) if ISSUE_LABELS.contains(&label) => Some(ChargeClass::FirstIssue),
                (true, true) if ISSUE_LABELS.contains(&label) => Some(ChargeClass::LaterIssue),
                (true, _) if label == SEARCH_LABEL => Some(ChargeClass::Search),
                (true, _) if RESULT_LABELS.contains(&label) => Some(ChargeClass::Result),
                (true, _) => None,
            };
            if let Some(class) = class {
                issued |= matches!(class, ChargeClass::FirstIssue);
                first.entry(class).or_insert(at);
            }
        }
        first
    }

    /// Added by R.10 of the replay design and C5 of the cost mapping (items D3 and C5.9). Play runs
    /// out of phlo in four runs. The runs fail at the first charge of a job, at a later issue, at
    /// a search and at a result charge. For each class the limit is the phlo before that charge
    /// plus the charge minus one. Replay gives the error codes and the cost of play each time, and
    /// the play log of charges ends at the charge of the class.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_queue_out_of_phlo_at_each_charge_class_replays_equal() {
        let mut session = Session::new().await;
        session.run(SETUP, "rrs-r10-class-setup").await;
        let (_, names) = setup_space(&session.play).await;
        let [a, b] = <[Par; 2]>::try_from(names).expect("the setup makes two names");
        let injections = HashMap::from([(injected("a"), a), (injected("b"), b)]);
        session
            .run_with(
                &format!(
                    "new b(`{}`) in {{ for (@w <- b) {{ @\"rrs-w\"!(w) }} }}",
                    injected("b")
                ),
                "rrs-r10-class-seed",
                &injections,
            )
            .await;
        let pre_root = session.checkpoint().await;
        let target = format!("new b(`{}`) in {{ b!(1) }}", injected("b"));
        session.play.clear_cost_log();
        let full = session
            .deploy_full(&target, "rrs-r10-class-target", &injections, PHLO)
            .await;
        assert!(full.result.errors.is_empty(), "{:?}", full.result.errors);
        let charges = session.play.get_cost_log();
        let classes = first_of_each_class(&charges);
        assert_eq!(
            classes.keys().copied().collect::<Vec<_>>(),
            vec![
                ChargeClass::FirstIssue,
                ChargeClass::LaterIssue,
                ChargeClass::Search,
                ChargeClass::Result
            ],
            "the play charges each class: {charges:?}"
        );
        for (class, at) in classes {
            let before: i64 = charges[..at].iter().map(|charge| charge.value.max(0)).sum();
            let limit = u64::try_from(before + charges[at].value - 1).expect("a positive limit");
            session.reset(&pre_root).await;
            session.play.clear_cost_log();
            let failed = session
                .deploy_full(&target, "rrs-r10-class-target", &injections, limit)
                .await;
            assert_eq!(failed.codes(), vec!["OutOfPhlogistonsError"], "{class:?}");
            assert_eq!(
                failed.result.cost.value,
                i64::try_from(limit).expect("a limit fits an i64"),
                "{class:?}: out of phlo costs the limit"
            );
            assert_eq!(
                session.play.get_cost_log(),
                charges[..=at].to_vec(),
                "{class:?}: play fails at the charge of its class"
            );
        }
    }

    /// The cost-schedule labels of a send and a receive whose phlo is fixed (`eval_send` and
    /// `eval_receive` of `reduce.rs`, `rholang/src/rust/interpreter/accounting/costs.rs:362-364`).
    const FIXED_LABELS: [&str; 2] = ["send eval", "receive eval"];

    /// The cost-schedule labels of a send and a receive whose phlo depends on the size of the
    /// channel (`rholang/src/rust/interpreter/accounting/costs.rs:358-360`,
    /// `substitute.rs:91-101`). The check compares how often each one is charged.
    const SIZED_LABELS: [&str; 2] = ["var eval", "substitution"];

    /// The cost schedule of `charges`: each fixed entry with its phlo, and the count of each sized
    /// label. The fixed entries are sorted, because parallel branches charge in any order.
    fn schedule_of(charges: &[Cost]) -> (Vec<(String, i64)>, [usize; 2]) {
        let mut fixed: Vec<(String, i64)> = charges
            .iter()
            .filter(|charge| FIXED_LABELS.contains(&charge.operation.as_ref()))
            .map(|charge| (charge.operation.to_string(), charge.value))
            .collect();
        fixed.sort();
        let sized = SIZED_LABELS.map(|label| {
            charges
                .iter()
                .filter(|charge| charge.operation == label)
                .count()
        });
        (fixed, sized)
    }

    /// Added by C5 of the cost mapping (item C5.5). One term charges the cost schedule of the
    /// reducer in the same way on a space name and on a host name. The term sends 1 and receives it
    /// once, and the body sends the value to a string channel. The space name is an injected name
    /// of a queue space, and the host name is a new name. Each fixed charge has the same phlo, and
    /// each sized charge comes the same number of times. The rows of the space operations charge
    /// as host rows, and the host differentials of item C5.1 check them.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_send_and_receive_charge_the_host_schedule() {
        let mut session = Session::new().await;
        session.run(SETUP, "rrs-c5-schedule-setup").await;
        let (_, names) = setup_space(&session.play).await;
        let a = names.first().expect("the setup makes names").clone();
        let injections = HashMap::from([(injected("a"), a)]);
        let body = r#"a!(1) | for (@v <- a) { @"rrs-c55"!(v) }"#;
        let terms = [
            (
                "rrs-c5-schedule-space",
                format!("new a(`{}`) in {{ {body} }}", injected("a")),
            ),
            ("rrs-c5-schedule-host", format!("new a in {{ {body} }}")),
        ];
        let mut schedules = Vec::with_capacity(terms.len());
        for (label, source) in &terms {
            session.play.clear_cost_log();
            let deploy = session.deploy_full(source, label, &injections, PHLO).await;
            assert!(
                deploy.result.errors.is_empty(),
                "{label}: {:?}",
                deploy.result.errors
            );
            schedules.push(schedule_of(&session.play.get_cost_log()));
        }
        assert_eq!(
            schedules[0], schedules[1],
            "the space term charges the host schedule"
        );
        let (fixed, sized) = &schedules[0];
        assert_eq!(
            fixed,
            &vec![
                ("receive eval".to_string(), 11),
                ("send eval".to_string(), 11),
                ("send eval".to_string(), 11),
                ("send eval".to_string(), 12)
            ],
            "the new of one name, one receive, the send of the term and the send of the body \
             that the fire runs"
        );
        assert!(
            sized.iter().all(|count| *count > 0),
            "the term reads and substitutes its names: {sized:?}"
        );
    }

    /// The phlo limit of the deploys of the error check. It is below [`PHLO`], so the cost of a
    /// failed deploy shows the rule of its class.
    const ERROR_LIMIT: u64 = 5_000_000;

    /// The errors of `errors` without their aggregates.
    fn leaf_errors(errors: &[InterpreterError]) -> Vec<&InterpreterError> {
        let mut leaves = Vec::with_capacity(errors.len());
        for error in errors {
            match error {
                InterpreterError::AggregateError { interpreter_errors } => {
                    leaves.extend(leaf_errors(interpreter_errors))
                }
                leaf => leaves.push(leaf),
            }
        }
        leaves
    }

    /// Added by C5 of the cost mapping (item C5.8). Each kind of space error of a deploy has the
    /// class that C1.6 gives it. It also has the cost that ca-canary gives that class. A space
    /// error is a reduce error with the prefix `reified:` and its code. A reduce error is not
    /// charged for the work done, so the deploy costs its limit. Replay gives the same codes and
    /// the same cost.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_errors_have_their_class_and_cost() {
        let none = Injections::new();
        let cases: [(&str, &str, &str, &str); 3] = [
            (
                "rho:space:hashmap:cell",
                "\"default\"",
                "a!(2)",
                "CellOccupied",
            ),
            (
                "rho:space:hashmap:vectordb",
                "\"default\"; capacity=1, dimensions=2",
                "a!([0.0, 1.0])",
                "CapacityExceeded",
            ),
            (
                "rho:space:hashmap:vectordb",
                "\"default\"; capacity=1, dimensions=2",
                "a!([1.0, 2.0, 3.0])",
                "DimensionMismatch",
            ),
        ];
        for (urn, ctor, failing, code) in cases {
            let mut session = Session::new().await;
            session.setup(urn, ctor).await;
            let first = match code {
                "CellOccupied" => Some("a!(1)"),
                "CapacityExceeded" => Some("a!([1.0, 0.0])"),
                _ => None,
            };
            if let Some(first) = first {
                session
                    .run(
                        &support::session::with_space(first),
                        &format!("rrs-c58-first {code}"),
                    )
                    .await;
            }
            let deploy = session
                .deploy_full(
                    &support::session::with_space(failing),
                    &format!("rrs-c58-failing {code}"),
                    &none,
                    ERROR_LIMIT,
                )
                .await;
            assert_eq!(deploy.codes(), vec![code], "{code}: the code");
            assert!(
                leaf_errors(&deploy.result.errors)
                    .iter()
                    .all(|error| match error {
                        InterpreterError::ReduceError(message) => message.starts_with("reified:"),
                        _ => false,
                    }),
                "{code}: a space error is a reduce error: {:?}",
                deploy.result.errors
            );
            assert_eq!(
                deploy.result.cost.value,
                i64::try_from(ERROR_LIMIT).expect("a limit fits an i64"),
                "{code}: a reduce error costs the limit"
            );
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_queue_out_of_phlo_sweep_replays_equal() {
        // Negative control of decision 36. Casper replays each deploy of a block and rejects the
        // block when the failure or the cost of a deploy differs from play
        // (casper/src/rust/rholang/replay_runtime.rs, `run_user_deploy`). The sweep plays the
        // target deploy with each limit from 0 to the charges of its full play before the
        // refunds, in steps of 37. It also plays the limits L-1, L and L+1 at each limit L where
        // the outcome of play changes. The deploy names the space through injected names, so it
        // makes no host COMM: a mismatch can only come from the replay of its space transactions,
        // not from host replay. Rigged replay certifies each case of the sweep from the seeded
        // root, as a validator replays a deploy from its pre-state.
        //
        // Changed by the base change to ca-canary (rulings B5 and B8): ca-canary holds the
        // refunds as credits and settles them after the evaluation. So play succeeds from the
        // charges before the refunds, not from the cost. Before, the sweep ended at the cost.
        out_of_phlo_sweep_replays_equal().await;
    }

    /// The sweep of `space_queue_out_of_phlo_sweep_replays_equal`.
    async fn out_of_phlo_sweep_replays_equal() {
        let mut chain = Chain::new().await;
        let setup = [
            program("rrs-p4-sweep-setup", SETUP.to_owned()),
            program(
                "rrs-p4-sweep-seed",
                with_space(r#"for (@w <- b) { @"rrs-w"!(w) } | a!(0)"#),
            ),
        ];
        let mut seeded = None;
        for program in &setup {
            seeded = Some(play_certified(&mut chain, program).await.root);
        }
        let root = seeded.expect("the seed has a root");
        let names = chain
            .values("rrs-names")
            .await
            .into_iter()
            .next()
            .expect("the setup stores the names");
        let [a, b] = <[Par; 2]>::try_from(names).expect("the setup makes two names");
        let injections = HashMap::from([(injected("a"), a), (injected("b"), b)]);
        let target = program(
            "rrs-p4-sweep-target",
            format!(
                "new a(`{}`), b(`{}`) in {{ b!(1) | a!(2) }}",
                injected("a"),
                injected("b")
            ),
        );
        let deploy = SweepDeploy {
            program: &target,
            injections: &injections,
            root: &root,
        };
        let (full, full_play) = play_limit(&mut chain, &deploy, PHLO).await;
        assert!(
            full.codes.is_empty(),
            "the target deploy succeeds with enough phlo: {:?}",
            full.codes
        );
        let charged = u64::try_from(full_play.charged).expect("a charge is not negative");

        let mut plays = Plays::new();
        let mut limits: Vec<u64> = (0..=charged).step_by(SWEEP_STEP).collect();
        if limits.last() != Some(&charged) {
            limits.push(charged);
        }
        for limit in &limits {
            played_codes(&mut plays, &mut chain, &deploy, *limit).await;
        }
        let mut cases: BTreeSet<u64> = limits.iter().copied().collect();
        let mut changes = Vec::new();
        for pair in limits.windows(2) {
            let [low, high] = [pair[0], pair[1]];
            let changed = played_codes(&mut plays, &mut chain, &deploy, low).await
                != played_codes(&mut plays, &mut chain, &deploy, high).await;
            if changed {
                let change = outcome_change(&mut plays, &mut chain, &deploy, low, high).await;
                for limit in [change - 1, change, change + 1] {
                    played_codes(&mut plays, &mut chain, &deploy, limit).await;
                    cases.insert(limit);
                }
                changes.push(change);
            }
        }
        assert!(
            changes.contains(&charged),
            "play succeeds from the charges before the refunds and fails one phlo below them: \
             changes {changes:?}, charges {charged}"
        );
        assert_eq!(
            plays.get(&charged).map(|(outcome, _)| outcome),
            Some(&full),
            "play from the charges before the refunds gives the outcome of the full play"
        );

        let mut failed = 0usize;
        for limit in &cases {
            let (outcome, played) = plays.remove(limit).expect("every case is played");
            if !outcome.codes.is_empty() {
                failed += 1;
            }
            replay_limit(&deploy, *limit, &played).await;
        }
        assert!(failed > 0, "the sweep plays the target deploy out of phlo");

        // The divergent pair of `space_queue_replay_equal` runs until its phlo is spent.
        let divergent = program(
            "rrs-p4-sweep-divergent",
            format!(
                "new b(`{}`) in {{ for (@x <= b) {{ Nil }} | b!!(1) }}",
                injected("b")
            ),
        );
        let deploy = SweepDeploy {
            program: &divergent,
            injections: &injections,
            root: &root,
        };
        let (outcome, played) = play_limit(&mut chain, &deploy, DIVERGENT_PHLO).await;
        assert_eq!(
            outcome.codes,
            vec!["OutOfPhlogistonsError"],
            "the divergent pair runs until the phlo is spent"
        );
        replay_limit(&deploy, DIVERGENT_PHLO, &played).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_queue_replay_reporting_equal() {
        let mut session = Session::new().await;
        session.run(SETUP, "rrs-p4-reporting-setup").await;
        let (space, names) = setup_space(&session.play).await;
        let a = names.first().expect("the setup makes names").clone();
        // The pre-state of the deploy, as the reporting node holds it before replay.
        let pre_root = session.history().root();
        let ops = program(
            "rrs-p4-reporting-ops",
            with_space(
                r#"a!(1) | for (@x <- a) { @"rrs-x"!(x) } | for (@p <<- b) { Nil } | b!(2) |
for (@k <- queue!?("qualifier")) { @"rrs-k"!(k) }"#,
            ),
        );
        let deploy = session.run(&ops.source, &ops.label).await;
        let root = session.checkpoint().await;
        // A reporting replay runtime replays the deploy from its pre-state, as the reporting node
        // replays each deploy of a block.
        let (certification, report) = session
            .validator()
            .certify_reporting(
                &pre_root,
                deploy.log.clone(),
                &ops.source,
                PHLO,
                Blake2b512Random::create_from_bytes(ops.label.as_bytes()),
                HashMap::new(),
            )
            .await;
        assert_certified(&ops.label, &deploy.result, Some(&root), &certification);
        // The report holds every COMM of the play log, the space COMMs with their routed
        // channels and their records included.
        let comms: Vec<_> = report
            .iter()
            .filter_map(|event| match event {
                ReportingEvent::ReportingComm(comm) => Some(comm),
                ReportingEvent::ReportingProduce(_) | ReportingEvent::ReportingConsume(_) => None,
            })
            .collect();
        let played_comms = deploy
            .log
            .iter()
            .filter(|event| matches!(event, Event::Comm(_)))
            .count();
        assert_eq!(comms.len(), played_comms, "the report lists every COMM");
        let data = data_channel(space, &a);
        let space_comms: Vec<_> = comms
            .iter()
            .filter(|comm| comm.consume.channels == [data.clone()])
            .collect();
        assert_eq!(space_comms.len(), 1, "the dequeue on a is reported");
        let [delivered] = space_comms[0].produces.as_slice() else {
            panic!("the reported space COMM binds one record");
        };
        // As for a host COMM, the report holds the matched data: the payload without the
        // envelope of the record.
        assert_eq!(delivered.channel, data);
        assert_eq!(delivered.data.pars, vec![gint(1)]);
        assert!(
            record::unwrap_datum(&delivered.data).is_err(),
            "no envelope is reported"
        );
        let produce_count = deploy
            .log
            .iter()
            .filter(|event| matches!(event, Event::IoEvent(IOEvent::Produce(_))))
            .count();
        let reported_produces = report
            .iter()
            .filter(|event| matches!(event, ReportingEvent::ReportingProduce(_)))
            .count();
        assert_eq!(
            reported_produces, produce_count,
            "the report lists every produce"
        );
        // The report lists every consume, the parked and the matched space consumes included, as
        // it lists the host consumes.
        let consume_count = deploy
            .log
            .iter()
            .filter(|event| matches!(event, Event::IoEvent(IOEvent::Consume(_))))
            .count();
        let reported_consumes = report
            .iter()
            .filter(|event| matches!(event, ReportingEvent::ReportingConsume(_)))
            .count();
        assert_eq!(
            reported_consumes, consume_count,
            "the report lists every consume"
        );
        // The reporting replay reaches the root of play, so its state holds the value of play on
        // `@"rrs-x"`.
        assert_eq!(values(&session.play, "rrs-x").await, vec![vec![gint(1)]]);
    }
}
