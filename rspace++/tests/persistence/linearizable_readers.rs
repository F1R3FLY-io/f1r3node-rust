use std::collections::BTreeSet;
use std::fmt::Debug;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, RwLock};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use super::durable_rspace_checkpoint::durable_authority;
use super::support::{PersistenceTrialDir, trial_scratch};
use crate::rspace::errors::RSpaceError;
use crate::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use crate::rspace::hot_store::{HotStore, HotStoreInstances};
use crate::rspace::internal::{ConsumeCandidate, Datum, WaitingContinuation};
use crate::rspace::logging::RSpaceLogger;
use crate::rspace::r#match::Match;
use crate::rspace::replay_rspace::ReplayRSpace;
use crate::rspace::rspace::{RSpace, RSpaceStore};
use crate::rspace::rspace_interface::ISpace;
use crate::rspace::state::rspace_state_authority::{AuthorityRouteV1, RSpaceStateAuthority};
use crate::rspace::trace::Log;
use crate::rspace::trace::event::COMM;

type Space = RSpace<String, String, String, String>;
type Replay = ReplayRSpace<String, String, String, String>;
type StoreSlot = Arc<RwLock<Arc<Box<dyn HotStore<String, String, String, String>>>>>;
type SharedMatcher = Arc<Box<dyn Match<String, String, String>>>;
type BoxedLogger = Box<dyn RSpaceLogger<String, String, String, String>>;

const SENTINEL: &str = "sentinel";
const OPERATION_TIMEOUT: Duration = Duration::from_secs(30);
const TRIAL_TIMEOUT: Duration = Duration::from_secs(300);
const ROUTES: [Route; 2] = [Route::InMemory, Route::Durable];
const TRANSITIONS: [TransitionKind; 2] = [TransitionKind::Reset, TransitionKind::Checkpoint];
const REPLAY_MAP_CHANGES: [ReplayMapChange; 3] =
    [ReplayMapChange::Rig, ReplayMapChange::Check, ReplayMapChange::RigAndReset];
const SPACE_KINDS: usize = 2;
const UNCONTENDED: &str = "an uncontended space operation completes on its first poll";

#[derive(Clone, Copy, Debug)]
enum Route {
    InMemory,
    Durable,
}

#[derive(Clone, Copy, Debug)]
enum TransitionKind {
    Reset,
    Checkpoint,
}

#[derive(Clone, Copy, Debug)]
enum ReplayMapChange {
    Rig,
    Check,
    RigAndReset,
}

enum Transition {
    ResetTo(Blake2b256Hash),
    Checkpoint,
}

impl Transition {
    async fn run<S: SlottedSpace>(self, space: &S) -> Result<Blake2b256Hash, RSpaceError> {
        match self {
            Transition::ResetTo(root) => space.reset(&root).await.map(|()| root),
            Transition::Checkpoint => space
                .create_checkpoint()
                .await
                .map(|checkpoint| checkpoint.root),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum FirstPoll {
    Pending,
    Ready(String),
}

impl FirstPoll {
    fn of<T: Debug>(poll: &Poll<T>) -> Self {
        match poll {
            Poll::Pending => Self::Pending,
            Poll::Ready(output) => Self::Ready(format!("{output:?}")),
        }
    }
}

struct PausePoint {
    armed: AtomicBool,
    reached: Mutex<mpsc::Sender<()>>,
    release: Mutex<mpsc::Receiver<()>>,
}

impl PausePoint {
    fn pass(&self) {
        if self.armed.swap(false, Ordering::AcqRel) {
            self.reached
                .lock()
                .expect("the pause point's reached channel is not poisoned")
                .send(())
                .expect("the test thread awaits the pause point");
            match self
                .release
                .lock()
                .expect("the pause point's release channel is not poisoned")
                .recv_timeout(OPERATION_TIMEOUT)
            {
                Ok(()) => {}
                Err(error) => panic!("the test thread never released the pause point: {error}"),
            }
        }
    }
}

struct PauseControl {
    point: Arc<PausePoint>,
    reached: mpsc::Receiver<()>,
    release: mpsc::Sender<()>,
}

impl PauseControl {
    fn new() -> Self {
        let (reached_sender, reached) = mpsc::channel();
        let (release, release_receiver) = mpsc::channel();
        Self {
            point: Arc::new(PausePoint {
                armed: AtomicBool::new(false),
                reached: Mutex::new(reached_sender),
                release: Mutex::new(release_receiver),
            }),
            reached,
            release,
        }
    }

    fn arm(&self) { self.point.armed.store(true, Ordering::Release); }

    fn await_reached(&self) {
        match self.reached.recv_timeout(OPERATION_TIMEOUT) {
            Ok(()) => {}
            Err(error) => panic!("the operation under test never reached its pause point: {error}"),
        }
    }

    fn release(&self) {
        self.release
            .send(())
            .expect("the paused operation waits for its release");
    }
}

struct PausingMatcher {
    pause: Arc<PausePoint>,
}

impl Match<String, String, String> for PausingMatcher {
    fn get(&self, pattern: &String, datum: &String) -> Option<String> {
        if datum == SENTINEL {
            self.pause.pass();
        }
        (pattern == datum).then(|| datum.clone())
    }
}

struct PausingLogger {
    pause: Arc<PausePoint>,
}

impl RSpaceLogger<String, String, String, String> for PausingLogger {
    fn log_comm(
        &self,
        _data_candidates: &Vec<ConsumeCandidate<String, String>>,
        _channels: &Vec<String>,
        _continuation: WaitingContinuation<String, String>,
        comm: COMM,
        _label: &str,
    ) -> COMM {
        self.pause.pass();
        comm
    }
}

trait SlottedSpace: ISpace<String, String, String, String> + Clone + Send + Sync + 'static {
    fn store_slot(&self) -> StoreSlot;

    fn history_root(&self) -> Blake2b256Hash;
}

impl SlottedSpace for Space {
    fn store_slot(&self) -> StoreSlot { Arc::clone(&self.store) }

    fn history_root(&self) -> Blake2b256Hash { self.get_history_repository().root() }
}

impl SlottedSpace for Replay {
    fn store_slot(&self) -> StoreSlot { Arc::clone(&self.store) }

    fn history_root(&self) -> Blake2b256Hash { self.get_history_repository().root() }
}

struct Fixture {
    play: Space,
    replay: Replay,
    matcher_pause: PauseControl,
    logger_pause: PauseControl,
    _authority: Option<Arc<RSpaceStateAuthority>>,
    _scratch: Option<PersistenceTrialDir>,
}

impl Fixture {
    fn open(route: Route, prefix: &str) -> Self {
        let matcher_pause = PauseControl::new();
        let logger_pause = PauseControl::new();
        let matcher: SharedMatcher = Arc::new(Box::new(PausingMatcher {
            pause: Arc::clone(&matcher_pause.point),
        }));
        let logger: BoxedLogger = Box::new(PausingLogger {
            pause: Arc::clone(&logger_pause.point),
        });
        match route {
            Route::InMemory => {
                let (play, replay) = in_memory_pair(matcher, logger);
                Self {
                    play,
                    replay,
                    matcher_pause,
                    logger_pause,
                    _authority: None,
                    _scratch: None,
                }
            }
            Route::Durable => {
                let scratch = trial_scratch(prefix);
                let authority = durable_authority(scratch.path());
                let (play, replay) = durable_pair(&authority, matcher, logger);
                Self {
                    play,
                    replay,
                    matcher_pause,
                    logger_pause,
                    _authority: Some(authority),
                    _scratch: Some(scratch),
                }
            }
        }
    }
}

fn in_memory_pair(matcher: SharedMatcher, logger: BoxedLogger) -> (Space, Replay) {
    let (history, play_store) = Space::create_history_repo(RSpaceStore::in_memory())
        .expect("the in-memory route opens a history repository");
    let history = Arc::new(history);
    let reader = history
        .get_history_reader(&history.root())
        .expect("the in-memory history reads its own root");
    let replay_store = HotStoreInstances::create_from_hr(reader.base());
    let play = Space::apply(Arc::clone(&history), play_store, Arc::clone(&matcher));
    let replay = Replay::apply_with_logger(history, Arc::new(replay_store), matcher, logger);
    (play, replay)
}

fn durable_pair(
    authority: &Arc<RSpaceStateAuthority>,
    matcher: SharedMatcher,
    logger: BoxedLogger,
) -> (Space, Replay) {
    let play = Space::create(RSpaceStore::new(Arc::clone(authority)), Arc::clone(&matcher))
        .expect("the durable route opens a play view");
    let replay = match authority.route() {
        AuthorityRouteV1::Durable(durable) => {
            let (repository, store, view) =
                Space::create_durable_view(durable).expect("the durable route opens a replay view");
            Replay::apply_with_logger(Arc::new(repository), Arc::new(store), matcher, logger)
                .with_durable_view(view)
        }
        AuthorityRouteV1::Legacy => panic!("the trial authority uses the durable backend"),
    };
    (play, replay)
}

struct Running<T> {
    finished: mpsc::Receiver<T>,
    thread: std::thread::JoinHandle<()>,
}

impl<T> Running<T> {
    fn finish(self) -> T {
        match self.finished.recv_timeout(OPERATION_TIMEOUT) {
            Ok(output) => {
                self.thread
                    .join()
                    .expect("the operation thread ends after reporting");
                output
            }
            Err(RecvTimeoutError::Timeout) => {
                panic!("the operation under test did not finish within {OPERATION_TIMEOUT:?}")
            }
            Err(RecvTimeoutError::Disconnected) => match self.thread.join() {
                Err(panic) => std::panic::resume_unwind(panic),
                Ok(()) => panic!("the operation thread ended without its result"),
            },
        }
    }
}

fn run_on_own_thread<T, F, Fut>(operation: F) -> Running<T>
where
    T: Send + 'static,
    F: FnOnce() -> Fut + Send + 'static,
    Fut: Future<Output = T>,
{
    let (sender, finished) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a current-thread runtime runs the operation under test");
        let output = runtime.block_on(operation());
        let _ = sender.send(output);
    });
    Running { finished, thread }
}

fn finish_step<S, T, F, Fut>(space: &S, operation: F) -> T
where
    S: SlottedSpace,
    T: Send + 'static,
    F: FnOnce(S) -> Fut + Send + 'static,
    Fut: Future<Output = T>,
{
    let owned = space.clone();
    run_on_own_thread(move || operation(owned)).finish()
}

fn within_watchdog(trial: impl FnOnce() + Send + 'static) {
    let (finished_sender, finished) = mpsc::channel();
    let trial_thread = std::thread::spawn(move || {
        trial();
        let _ = finished_sender.send(());
    });
    match finished.recv_timeout(TRIAL_TIMEOUT) {
        Ok(()) => trial_thread
            .join()
            .expect("the trial thread ends after reporting"),
        Err(RecvTimeoutError::Timeout) => {
            panic!("the trial did not finish within {TRIAL_TIMEOUT:?}: an operation deadlocked")
        }
        Err(RecvTimeoutError::Disconnected) => match trial_thread.join() {
            Err(panic) => std::panic::resume_unwind(panic),
            Ok(()) => panic!("the trial thread ended without reporting"),
        },
    }
}

fn poll_once<F: Future + ?Sized>(operation: Pin<&mut F>) -> Poll<F::Output> {
    operation.poll(&mut Context::from_waker(Waker::noop()))
}

fn completed<F: Future>(operation: F) -> F::Output {
    let mut operation = std::pin::pin!(tokio::task::unconstrained(operation));
    match poll_once(operation.as_mut()) {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("{UNCONTENDED}"),
    }
}

fn ready_after_release<F: Future + ?Sized>(operation: Pin<&mut F>, reader: &str) -> F::Output {
    match poll_once(operation) {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("{reader} stayed pending after the paused operation finished"),
    }
}

fn ready_or_panic<F: Future>(operation: F, parked: impl FnOnce() -> String) -> F::Output {
    let mut operation = std::pin::pin!(tokio::task::unconstrained(operation));
    match poll_once(operation.as_mut()) {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("{}", parked()),
    }
}

fn await_history_root_change<S: SlottedSpace>(space: &S, before: &Blake2b256Hash) {
    let deadline = Instant::now() + OPERATION_TIMEOUT;
    while space.history_root() == *before {
        assert!(Instant::now() < deadline, "the transition never wrote its history slot");
        std::thread::yield_now();
    }
}

fn contents(data: Vec<Datum<String>>) -> Vec<String> {
    data.into_iter()
        .map(|datum| datum.a.as_ref().clone())
        .collect()
}

fn bodies(continuations: Vec<WaitingContinuation<String, String>>) -> Vec<String> {
    continuations
        .into_iter()
        .map(|continuation| continuation.continuation.as_ref().clone())
        .collect()
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| value.to_string()).collect()
}

fn replay_bindings(replay: &Replay) -> usize {
    replay
        .replay_data
        .lock()
        .expect("the replay data lock is not poisoned")
        .map
        .len()
}

#[derive(Debug, PartialEq, Eq)]
struct PausedRootObservation {
    cell: String,
    root_while_paused: FirstPoll,
    installed_contents_while_paused: Vec<String>,
    root_after_release: Blake2b256Hash,
    contents_after_release: Vec<String>,
}

fn paused_root_cell<S: SlottedSpace>(
    cell: String,
    space: &S,
    transition: TransitionKind,
) -> (PausedRootObservation, PausedRootObservation) {
    let channel = "x".to_string();
    completed(space.produce(channel.clone(), "a".to_string(), false))
        .expect("the first datum is stored");
    let first_root = completed(space.create_checkpoint())
        .expect("the first checkpoint publishes")
        .root;
    completed(space.produce(channel.clone(), "b".to_string(), false))
        .expect("the second datum is stored");
    let (scheduled, target_contents) = match transition {
        TransitionKind::Reset => {
            completed(space.create_checkpoint()).expect("the second checkpoint publishes");
            (Transition::ResetTo(first_root), strings(&["a"]))
        }
        TransitionKind::Checkpoint => (Transition::Checkpoint, strings(&["a", "b"])),
    };
    let contents_before = contents(completed(space.get_data(&channel)));
    let store_slot = space.store_slot();
    let held_store = store_slot
        .read()
        .expect("the store slot admits the test thread's read");
    let installed_store = Arc::clone(&*held_store);
    let root_before = space.history_root();
    let transition_space = space.clone();
    let running = run_on_own_thread(move || async move { scheduled.run(&transition_space).await });
    await_history_root_change(space, &root_before);
    let mut root_read = Box::pin(tokio::task::unconstrained(space.get_root()));
    let root_while_paused = poll_once(root_read.as_mut());
    let installed_contents_while_paused = contents(installed_store.get_data(&channel));
    drop(held_store);
    let target_root = running.finish().expect("the paused transition completes");
    let first_poll = FirstPoll::of(&root_while_paused);
    let root_after_release = match root_while_paused {
        Poll::Pending => ready_after_release(root_read.as_mut(), "get_root"),
        Poll::Ready(_) => completed(space.get_root()),
    };
    drop(root_read);
    let contents_after_release = contents(completed(space.get_data(&channel)));
    (
        PausedRootObservation {
            cell: cell.clone(),
            root_while_paused: first_poll,
            installed_contents_while_paused,
            root_after_release,
            contents_after_release,
        },
        PausedRootObservation {
            cell,
            root_while_paused: FirstPoll::Pending,
            installed_contents_while_paused: contents_before,
            root_after_release: target_root,
            contents_after_release: target_contents,
        },
    )
}

#[test]
fn a_reader_never_combines_two_states_of_a_paused_transition() {
    within_watchdog(|| {
        let cells = ROUTES.len() * TRANSITIONS.len() * SPACE_KINDS;
        let mut observed = Vec::with_capacity(cells);
        let mut expected = Vec::with_capacity(cells);
        for route in ROUTES {
            for transition in TRANSITIONS {
                let play_fixture = Fixture::open(route, "linearizable-readers-root-");
                let (play_observed, play_expected) = paused_root_cell(
                    format!("RSpace {route:?} {transition:?}"),
                    &play_fixture.play,
                    transition,
                );
                observed.push(play_observed);
                expected.push(play_expected);
                let replay_fixture = Fixture::open(route, "linearizable-readers-root-");
                let (replay_observed, replay_expected) = paused_root_cell(
                    format!("ReplayRSpace {route:?} {transition:?}"),
                    &replay_fixture.replay,
                    transition,
                );
                observed.push(replay_observed);
                expected.push(replay_expected);
            }
        }
        assert_eq!(
            observed, expected,
            "get_root returned a root while the store of another state was installed"
        );
    });
}

#[derive(Debug, PartialEq, Eq)]
struct PausedInstallObservation {
    cell: String,
    continuations_while_paused: FirstPoll,
    continuations_after_release: Vec<String>,
}

fn paused_install_cell<S: SlottedSpace>(
    cell: String,
    space: &S,
    pause: &PauseControl,
    transition: TransitionKind,
) -> (PausedInstallObservation, PausedInstallObservation) {
    let installed_channels = strings(&["i"]);
    completed(space.install(installed_channels.clone(), strings(&["p"]), "k".to_string()))
        .expect("the continuation installs");
    completed(space.produce("i".to_string(), SENTINEL.to_string(), false))
        .expect("the sentinel datum is stored");
    let first_root = completed(space.create_checkpoint())
        .expect("the first checkpoint publishes")
        .root;
    completed(space.produce("x".to_string(), "b".to_string(), false))
        .expect("the second datum is stored");
    let scheduled = match transition {
        TransitionKind::Reset => {
            completed(space.create_checkpoint()).expect("the second checkpoint publishes");
            Transition::ResetTo(first_root)
        }
        TransitionKind::Checkpoint => Transition::Checkpoint,
    };
    pause.arm();
    let transition_space = space.clone();
    let running = run_on_own_thread(move || async move { scheduled.run(&transition_space).await });
    pause.await_reached();
    let mut continuations_read = Box::pin(tokio::task::unconstrained(
        space.get_waiting_continuations(installed_channels.clone()),
    ));
    let while_paused = poll_once(continuations_read.as_mut()).map(bodies);
    pause.release();
    running.finish().expect("the paused transition completes");
    let continuations_while_paused = FirstPoll::of(&while_paused);
    let continuations_after_release = match while_paused {
        Poll::Pending => {
            bodies(ready_after_release(continuations_read.as_mut(), "get_waiting_continuations"))
        }
        Poll::Ready(_) => {
            bodies(completed(space.get_waiting_continuations(installed_channels.clone())))
        }
    };
    (
        PausedInstallObservation {
            cell: cell.clone(),
            continuations_while_paused,
            continuations_after_release,
        },
        PausedInstallObservation {
            cell,
            continuations_while_paused: FirstPoll::Pending,
            continuations_after_release: strings(&["k"]),
        },
    )
}

#[test]
fn a_reader_never_misses_an_installed_continuation_during_a_transition() {
    within_watchdog(|| {
        let cells = ROUTES.len() * TRANSITIONS.len() * SPACE_KINDS;
        let mut observed = Vec::with_capacity(cells);
        let mut expected = Vec::with_capacity(cells);
        for route in ROUTES {
            for transition in TRANSITIONS {
                let play_fixture = Fixture::open(route, "linearizable-readers-installs-");
                let (play_observed, play_expected) = paused_install_cell(
                    format!("RSpace {route:?} {transition:?}"),
                    &play_fixture.play,
                    &play_fixture.matcher_pause,
                    transition,
                );
                observed.push(play_observed);
                expected.push(play_expected);
                let replay_fixture = Fixture::open(route, "linearizable-readers-installs-");
                let (replay_observed, replay_expected) = paused_install_cell(
                    format!("ReplayRSpace {route:?} {transition:?}"),
                    &replay_fixture.replay,
                    &replay_fixture.matcher_pause,
                    transition,
                );
                observed.push(replay_observed);
                expected.push(replay_expected);
            }
        }
        assert_eq!(
            observed, expected,
            "get_waiting_continuations missed an installed continuation during a transition"
        );
    });
}

#[derive(Debug, PartialEq, Eq)]
struct ReplayMapObservation {
    cell: String,
    data_while_paused: Vec<String>,
    change_while_paused: FirstPoll,
    bindings_while_paused: usize,
    change_after_release: String,
    paused_consume_fired: bool,
    bindings_after_release: usize,
    root_after_release: Blake2b256Hash,
    replay_of_first_log_reaches_its_root: Option<bool>,
}

fn replay_of_first_log_reaches(
    replay: &Replay,
    start: &Blake2b256Hash,
    expected_root: &Blake2b256Hash,
) -> bool {
    completed(replay.reset(start)).expect("the replay space resets to the start root");
    completed(replay.produce("x".to_string(), "a".to_string(), false))
        .expect("the replayed produce completes");
    completed(replay.consume(
        strings(&["x"]),
        strings(&["a"]),
        "kx".to_string(),
        false,
        BTreeSet::new(),
    ))
    .expect("the replayed consume completes");
    completed(replay.produce("w".to_string(), "b".to_string(), false))
        .expect("the replayed produce completes");
    let checkpoint =
        completed(replay.create_checkpoint()).expect("the replayed checkpoint publishes");
    checkpoint.root == *expected_root
}

fn replay_map_cell(
    route: Route,
    change: ReplayMapChange,
) -> (ReplayMapObservation, ReplayMapObservation) {
    let fixture = Fixture::open(route, "linearizable-readers-replay-map-");
    let play = &fixture.play;
    let replay = &fixture.replay;
    let start_root = completed(replay.get_root());
    completed(play.produce("x".to_string(), "a".to_string(), false))
        .expect("the play stores its datum");
    completed(play.consume(
        strings(&["x"]),
        strings(&["a"]),
        "kx".to_string(),
        false,
        BTreeSet::new(),
    ))
    .expect("the play's consume completes")
    .expect("the play's consume fires");
    completed(play.produce("w".to_string(), "b".to_string(), false))
        .expect("the play stores its unmatched datum");
    let first_segment = completed(play.create_checkpoint()).expect("the play's first checkpoint");
    completed(play.produce("y".to_string(), "b".to_string(), false))
        .expect("the play stores its second datum");
    completed(play.consume(
        strings(&["y"]),
        strings(&["b"]),
        "ky".to_string(),
        false,
        BTreeSet::new(),
    ))
    .expect("the play's second consume completes")
    .expect("the play's second consume fires");
    let second_segment = completed(play.create_checkpoint()).expect("the play's second checkpoint");
    let first_log: Log = first_segment.log.clone();
    let mut both_logs: Log = Vec::with_capacity(first_segment.log.len() + second_segment.log.len());
    both_logs.extend(first_segment.log.iter().cloned());
    both_logs.extend(second_segment.log.iter().cloned());

    completed(replay.rig_and_reset(start_root.clone(), first_log.clone()))
        .expect("the replay space is rigged with the first log");
    completed(replay.produce("x".to_string(), "a".to_string(), false))
        .expect("the replayed produce completes");
    fixture.logger_pause.arm();
    let consuming_replay = replay.clone();
    let running = run_on_own_thread(move || async move {
        consuming_replay
            .consume(strings(&["x"]), strings(&["a"]), "kx".to_string(), false, BTreeSet::new())
            .await
            .map(|outcome| outcome.is_some())
    });
    fixture.logger_pause.await_reached();
    let data_while_paused = contents(completed(replay.get_data(&"x".to_string())));
    let mut pending_change: Pin<Box<dyn Future<Output = Result<(), RSpaceError>> + '_>> =
        match change {
            ReplayMapChange::Rig => Box::pin(tokio::task::unconstrained(replay.rig(first_log))),
            ReplayMapChange::Check => {
                Box::pin(tokio::task::unconstrained(replay.check_replay_data()))
            }
            ReplayMapChange::RigAndReset => Box::pin(tokio::task::unconstrained(
                replay.rig_and_reset(start_root.clone(), both_logs),
            )),
        };
    let while_paused = poll_once(pending_change.as_mut());
    let change_while_paused = FirstPoll::of(&while_paused);
    let bindings_while_paused = replay_bindings(replay);
    fixture.logger_pause.release();
    let paused_consume_fired = running
        .finish()
        .expect("the paused replay consume completes");
    let change_after_release = match while_paused {
        Poll::Ready(outcome) => outcome,
        Poll::Pending => ready_after_release(pending_change.as_mut(), "the replay map change"),
    };
    drop(pending_change);
    let bindings_after_release = replay_bindings(replay);
    let root_after_release = completed(replay.get_root());
    let replay_of_first_log_reaches_its_root = match change {
        ReplayMapChange::Rig => {
            Some(replay_of_first_log_reaches(replay, &start_root, &first_segment.root))
        }
        ReplayMapChange::Check | ReplayMapChange::RigAndReset => None,
    };
    let cell = format!("ReplayRSpace {route:?} {change:?}");
    let expected_bindings_after_release = match change {
        ReplayMapChange::Rig => 2,
        ReplayMapChange::Check => 0,
        ReplayMapChange::RigAndReset => 4,
    };
    (
        ReplayMapObservation {
            cell: cell.clone(),
            data_while_paused,
            change_while_paused,
            bindings_while_paused,
            change_after_release: format!("{change_after_release:?}"),
            paused_consume_fired,
            bindings_after_release,
            root_after_release,
            replay_of_first_log_reaches_its_root,
        },
        ReplayMapObservation {
            cell,
            data_while_paused: Vec::new(),
            change_while_paused: FirstPoll::Pending,
            bindings_while_paused: 2,
            change_after_release: "Ok(())".to_string(),
            paused_consume_fired: true,
            bindings_after_release: expected_bindings_after_release,
            root_after_release: start_root,
            replay_of_first_log_reaches_its_root: match change {
                ReplayMapChange::Rig => Some(true),
                ReplayMapChange::Check | ReplayMapChange::RigAndReset => None,
            },
        },
    )
}

#[test]
fn replay_map_changes_wait_for_replay_operations_in_flight() {
    within_watchdog(|| {
        let cells = ROUTES.len() * REPLAY_MAP_CHANGES.len();
        let mut observed = Vec::with_capacity(cells);
        let mut expected = Vec::with_capacity(cells);
        for route in ROUTES {
            for change in REPLAY_MAP_CHANGES {
                let (cell_observed, cell_expected) = replay_map_cell(route, change);
                observed.push(cell_observed);
                expected.push(cell_expected);
            }
        }
        assert_eq!(
            observed, expected,
            "a replay map change took effect inside a replay operation that had already committed"
        );
    });
}

#[derive(Debug, PartialEq, Eq)]
struct InstallRaceObservation {
    cell: String,
    produce_while_install_paused: FirstPoll,
    install_outcome: String,
    produce_fired: bool,
    data_after: Vec<String>,
    continuations_after: Vec<String>,
    replay_data_after: Option<String>,
}

fn install_race_cell<S: SlottedSpace>(
    cell: &str,
    space: &S,
    pause: &PauseControl,
    replayed: bool,
) -> (InstallRaceObservation, InstallRaceObservation) {
    let channel = "c".to_string();
    completed(space.produce(channel.clone(), SENTINEL.to_string(), false))
        .expect("the sentinel datum is stored");
    pause.arm();
    let installing_space = space.clone();
    let installed_channels = vec![channel.clone()];
    let running = run_on_own_thread(move || async move {
        installing_space
            .install(installed_channels, strings(&["d"]), "k".to_string())
            .await
    });
    pause.await_reached();
    let mut produce_read = Box::pin(tokio::task::unconstrained(space.produce(
        channel.clone(),
        "d".to_string(),
        false,
    )));
    let while_paused = poll_once(produce_read.as_mut());
    let produce_while_install_paused = FirstPoll::of(&while_paused);
    pause.release();
    let install_outcome = format!("{:?}", running.finish());
    let produced = match while_paused {
        Poll::Ready(outcome) => outcome,
        Poll::Pending => ready_after_release(produce_read.as_mut(), "produce"),
    }
    .expect("the racing produce completes");
    drop(produce_read);
    let observed = InstallRaceObservation {
        cell: cell.to_string(),
        produce_while_install_paused,
        install_outcome,
        produce_fired: produced.is_some(),
        data_after: contents(completed(space.get_data(&channel))),
        continuations_after: bodies(completed(space.get_waiting_continuations(vec![channel]))),
        replay_data_after: replayed.then(|| format!("{:?}", completed(space.check_replay_data()))),
    };
    let expected = InstallRaceObservation {
        cell: cell.to_string(),
        produce_while_install_paused: FirstPoll::Pending,
        install_outcome: "Ok(None)".to_string(),
        produce_fired: true,
        data_after: strings(&[SENTINEL]),
        continuations_after: strings(&["k"]),
        replay_data_after: replayed.then(|| "Ok(())".to_string()),
    };
    (observed, expected)
}

#[test]
fn install_and_produce_on_one_channel_never_strand_a_datum() {
    within_watchdog(|| {
        let mut observed = Vec::with_capacity(SPACE_KINDS);
        let mut expected = Vec::with_capacity(SPACE_KINDS);
        let play_fixture = Fixture::open(Route::InMemory, "linearizable-readers-install-");
        let (play_observed, play_expected) =
            install_race_cell("RSpace", &play_fixture.play, &play_fixture.matcher_pause, false);
        observed.push(play_observed);
        expected.push(play_expected);

        let replay_fixture = Fixture::open(Route::InMemory, "linearizable-readers-install-");
        let play = &replay_fixture.play;
        completed(play.install(strings(&["c"]), strings(&["d"]), "k".to_string()))
            .expect("the play installs its continuation");
        completed(play.produce("c".to_string(), SENTINEL.to_string(), false))
            .expect("the play stores the sentinel datum");
        completed(play.produce("c".to_string(), "d".to_string(), false))
            .expect("the play's produce completes")
            .expect("the play's produce fires the installed continuation");
        let log = completed(play.create_checkpoint())
            .expect("the play's checkpoint")
            .log;
        completed(replay_fixture.replay.rig(log)).expect("the replay space is rigged");
        let (replay_observed, replay_expected) = install_race_cell(
            "ReplayRSpace",
            &replay_fixture.replay,
            &replay_fixture.matcher_pause,
            true,
        );
        observed.push(replay_observed);
        expected.push(replay_expected);
        assert_eq!(
            observed, expected,
            "a produce stored its datum beside a continuation that an install was adding"
        );
    });
}

fn readers_are_ready<S: SlottedSpace>(space: &S, cell: &str, transition: &str) {
    let parked = |reader: &str| format!("{cell}: {reader} parked after {transition} returned");
    ready_or_panic(space.get_data(&"x".to_string()), || parked("get_data"));
    ready_or_panic(space.get_waiting_continuations(strings(&["i"])), || {
        parked("get_waiting_continuations")
    });
    ready_or_panic(space.get_joins("i".to_string()), || parked("get_joins"));
    ready_or_panic(space.get_root(), || parked("get_root"));
    ready_or_panic(space.to_map(), || parked("to_map"));
}

fn run_every_transition<S: SlottedSpace>(space: &S, cell: &str) {
    finish_step(space, |space| async move {
        space
            .install(strings(&["i"]), strings(&["p"]), "k".to_string())
            .await
    })
    .expect("install completes");
    readers_are_ready(space, cell, "install");
    finish_step(space, |space| async move {
        space
            .produce("i".to_string(), SENTINEL.to_string(), false)
            .await
    })
    .expect("produce completes");
    readers_are_ready(space, cell, "produce");
    let first_root = finish_step(space, |space| async move { space.create_checkpoint().await })
        .expect("create_checkpoint completes")
        .root;
    readers_are_ready(space, cell, "create_checkpoint");
    finish_step(space, |space| async move {
        space.produce("x".to_string(), "b".to_string(), false).await
    })
    .expect("produce completes");
    finish_step(space, |space| async move {
        let soft_checkpoint = space.create_soft_checkpoint().await;
        space
            .produce("x".to_string(), "c".to_string(), false)
            .await?;
        space.revert_to_soft_checkpoint(soft_checkpoint).await
    })
    .expect("a soft checkpoint and its revert complete");
    readers_are_ready(space, cell, "revert_to_soft_checkpoint");
    finish_step(space, |space| async move { space.create_checkpoint().await })
        .expect("the second create_checkpoint completes");
    readers_are_ready(space, cell, "the second create_checkpoint");
    finish_step(space, move |space| async move { space.reset(&first_root).await })
        .expect("reset completes");
    readers_are_ready(space, cell, "reset");
    finish_step(space, |space| async move { space.take_event_log().await });
    readers_are_ready(space, cell, "take_event_log");
    finish_step(space, |space| async move { space.clear().await }).expect("clear completes");
    readers_are_ready(space, cell, "clear");
}

fn run_replay_map_transitions(replay: &Replay) {
    finish_step(replay, |replay| async move { replay.rig(Vec::new()).await })
        .expect("rig completes");
    readers_are_ready(replay, "ReplayRSpace", "rig");
    let root = completed(replay.get_root());
    finish_step(replay, move |replay| async move { replay.rig_and_reset(root, Vec::new()).await })
        .expect("rig_and_reset completes");
    readers_are_ready(replay, "ReplayRSpace", "rig_and_reset");
    finish_step(replay, |replay| async move { replay.check_replay_data().await })
        .expect("check_replay_data completes");
    readers_are_ready(replay, "ReplayRSpace", "check_replay_data");
}

#[test]
fn every_window_opening_transition_completes_and_leaves_readers_ready() {
    within_watchdog(|| {
        for route in ROUTES {
            let play_fixture = Fixture::open(route, "linearizable-readers-transitions-");
            run_every_transition(&play_fixture.play, &format!("RSpace {route:?}"));
            let replay_fixture = Fixture::open(route, "linearizable-readers-transitions-");
            run_every_transition(&replay_fixture.replay, &format!("ReplayRSpace {route:?}"));
            run_replay_map_transitions(&replay_fixture.replay);
        }
    });
}
