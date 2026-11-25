use std::cell::RefCell;
use std::future::Future;
use std::pin::pin;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use super::*;
use crate::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use crate::rspace::history::history_repository::HistoryRepository;
use crate::rspace::r#match::Match;
use crate::rspace::replay_rspace::ReplayRSpace;
use crate::rspace::rspace::{RSpace, RSpaceStore};
use crate::rspace::rspace_interface::ISpace;

type Store = dyn HotStore<String, String, String, String>;
type SharedSpace = Arc<Box<dyn ISpace<String, String, String, String>>>;
type Space = RSpace<String, String, String, String>;
type Replay = ReplayRSpace<String, String, String, String>;
type History = Box<dyn HistoryRepository<String, String, String, String> + Send + Sync + 'static>;
type Continuation = WaitingContinuation<String, String>;
type Cache = HotStoreState<String, String, String, String>;

const OPERATION_TIMEOUT: Duration = Duration::from_secs(30);
const UNCONTENDED: &str = "an uncontended space operation completes on its first poll";
const SPACE_KINDS: [SpaceKind; 2] = [SpaceKind::Play, SpaceKind::Replay];
const JOINED: [&str; 2] = ["x", "y"];
const RESTED_DATA: [&str; 3] = ["d0", "d1", "d2"];
const RESTED_BODIES: [&str; 3] = ["k0", "k1", "k2"];
const ORDER_CANDIDATES: [&str; 4] = ["w0", "w1", "w2", "w3"];
const DIFFERENTIAL_CASES: u32 = 256;
const CHANNELS: [&str; 3] = ["a", "b", "c"];
const VALUES: [&str; 2] = ["v0", "v1"];
const BODIES: [&str; 3] = ["k0", "k1", "k2"];
const SOURCES: [u8; 2] = [1, 9];
const GROUPS: [&[&str]; 4] = [&["a"], &["a", "b"], &["b", "c"], &["c"]];
const SHAPES: [&str; 15] = [
    "put inserted",
    "put duplicate",
    "put into an unloaded group",
    "put with an unloaded join channel",
    "install fresh",
    "install over an installed continuation",
    "remove data from an unloaded channel",
    "remove history-backed data",
    "remove a repeated datum",
    "remove data from an empty channel",
    "remove continuations from an unloaded group",
    "remove history-backed continuations",
    "remove continuations beside an installed one",
    "remove continuations from an empty group",
    "remove data then read it back empty",
];

struct StorePause {
    armed: AtomicBool,
    reached: Mutex<mpsc::Sender<&'static str>>,
    release: Mutex<mpsc::Receiver<()>>,
}

impl StorePause {
    fn after(&self, mutation: &'static str) {
        if self.armed.swap(false, AtomicOrdering::AcqRel) {
            self.reached
                .lock()
                .expect("the pause's reached channel is not poisoned")
                .send(mutation)
                .expect("the test thread awaits the paused store mutation");
            match self
                .release
                .lock()
                .expect("the pause's release channel is not poisoned")
                .recv_timeout(OPERATION_TIMEOUT)
            {
                Ok(()) => {}
                Err(RecvTimeoutError::Timeout) => {
                    panic!("the test never released the paused store mutation")
                }
                Err(RecvTimeoutError::Disconnected) => {
                    panic!("the test dropped the paused store mutation")
                }
            }
        }
    }
}

struct PauseControl {
    pause: Arc<StorePause>,
    reached: mpsc::Receiver<&'static str>,
    release: mpsc::Sender<()>,
}

impl PauseControl {
    fn new() -> Self {
        let (reached_sender, reached) = mpsc::channel();
        let (release, release_receiver) = mpsc::channel();
        Self {
            pause: Arc::new(StorePause {
                armed: AtomicBool::new(false),
                reached: Mutex::new(reached_sender),
                release: Mutex::new(release_receiver),
            }),
            reached,
            release,
        }
    }

    fn arm(&self) { self.pause.armed.store(true, AtomicOrdering::Release); }

    fn await_reached(&self) -> &'static str {
        self.reached
            .recv_timeout(OPERATION_TIMEOUT)
            .expect("the operation under test reached a designated store mutation")
    }

    fn release(&self) {
        self.release
            .send(())
            .expect("the paused store mutation waits for its release");
    }
}

struct PausingStore {
    inner: Box<Store>,
    pause: Arc<StorePause>,
}

impl HotStore<String, String, String, String> for PausingStore {
    fn get_continuations(&self, channels: &[String]) -> Vec<Continuation> {
        self.inner.get_continuations(channels)
    }

    fn get_continuations_versioned(
        &self,
        channels: &[String],
    ) -> (Option<ContinuationVersion>, Vec<Continuation>) {
        self.inner.get_continuations_versioned(channels)
    }

    fn put_continuation(&self, channels: &[String], wc: Continuation) -> Option<bool> {
        let inserted = self.inner.put_continuation(channels, wc);
        self.pause.after("put_continuation");
        inserted
    }

    fn install_continuation(&self, channels: &[String], wc: Continuation) -> Option<()> {
        let installed = self.inner.install_continuation(channels, wc);
        self.pause.after("install_continuation");
        installed
    }

    fn remove_continuation(&self, channels: &[String], index: i32) -> Option<()> {
        let removed = self.inner.remove_continuation(channels, index);
        self.pause.after("remove_continuation");
        removed
    }

    fn put_continuation_with_joins(
        &self,
        channels: &[String],
        continuation: Continuation,
    ) -> Option<bool> {
        let inserted = self
            .inner
            .put_continuation_with_joins(channels, continuation);
        self.pause.after("put_continuation_with_joins");
        inserted
    }

    fn install_continuation_with_joins(
        &self,
        channels: &[String],
        continuation: Continuation,
    ) -> Option<()> {
        let installed = self
            .inner
            .install_continuation_with_joins(channels, continuation);
        self.pause.after("install_continuation_with_joins");
        installed
    }

    fn remove_all_data(&self, channel: &String) -> Result<(), RSpaceError> {
        let removed = self.inner.remove_all_data(channel);
        self.pause.after("remove_all_data");
        removed
    }

    fn remove_all_continuations(&self, channels: &[String]) -> Option<()> {
        let removed = self.inner.remove_all_continuations(channels);
        self.pause.after("remove_all_continuations");
        removed
    }

    fn try_visit_resting_receive_views(
        &self,
        channels: &[String],
        visitor: &mut dyn FnMut(&[u64], Result<OrderedReceiveView<'_>, OrderedReceiveError>),
    ) -> RestingReceiveVisit {
        self.inner
            .try_visit_resting_receive_views(channels, visitor)
    }

    fn receive_revision(&self) -> Option<ReceiveRevision> { self.inner.receive_revision() }

    fn rebuild_receive_accelerator(&self) -> ReceiveAcceleratorClass {
        self.inner.rebuild_receive_accelerator()
    }

    fn receive_accelerator(&self) -> Option<ReceiveAcceleratorHandle<String, String, String>> {
        self.inner.receive_accelerator()
    }

    fn detached_receive_accelerator(
        &self,
    ) -> Option<ReceiveAcceleratorHandle<String, String, String>> {
        self.inner.detached_receive_accelerator()
    }

    fn receive_occurrences(
        &self,
        held: Option<&ReceiveAcceleratorHandle<String, String, String>>,
        channel: &String,
    ) -> ReceiveAnswer<String, String, String> {
        self.inner.receive_occurrences(held, channel)
    }

    fn current_receive_occurrences(
        &self,
        channel: &String,
    ) -> ReceiveAnswer<String, String, String> {
        self.inner.current_receive_occurrences(channel)
    }

    fn resolve_receive(
        &self,
        id: &ReceiveId<String, String, String>,
    ) -> Option<ReceiveTarget<String, String, String>> {
        self.inner.resolve_receive(id)
    }

    fn hydrate_receive_scope(&self, channel: &String) { self.inner.hydrate_receive_scope(channel) }

    fn get_data(&self, channel: &String) -> Vec<Datum<String>> { self.inner.get_data(channel) }

    fn get_candidate_pool(&self, channel: &String) -> CandidatePool<String> {
        self.inner.get_candidate_pool(channel)
    }

    fn put_datum(&self, channel: &String, datum: Datum<String>) {
        self.inner.put_datum(channel, datum)
    }

    fn remove_datum(&self, channel: &String, index: i32) -> Result<(), RSpaceError> {
        let removed = self.inner.remove_datum(channel, index);
        self.pause.after("remove_datum");
        removed
    }

    fn remove_datum_path(&self, path: &[u8]) -> Result<(), RSpaceError> {
        self.inner.remove_datum_path(path)
    }

    fn apply_datum_delta(&self, delta: &BagDelta) -> Result<(), RSpaceError> {
        self.inner.apply_datum_delta(delta)
    }

    fn pending_data_delta(&self) -> Result<Option<BagDelta>, RSpaceError> {
        self.inner.pending_data_delta()
    }

    fn data_count_at_path(&self, path: &[u8]) -> Result<u64, RSpaceError> {
        self.inner.data_count_at_path(path)
    }

    fn pending_join_delta(&self) -> Result<Option<BagDelta>, RSpaceError> {
        self.inner.pending_join_delta()
    }

    fn join_count_at_path(&self, path: &[u8]) -> Result<u64, RSpaceError> {
        self.inner.join_count_at_path(path)
    }

    fn pending_continuation_delta(&self) -> Result<Option<BagDelta>, RSpaceError> {
        self.inner.pending_continuation_delta()
    }

    fn pending_continuation_content(
        &self,
    ) -> Result<Option<PathMap<ContentTransition>>, RSpaceError> {
        self.inner.pending_continuation_content()
    }

    fn pending_continuation_source_bytes(&self) -> Result<Option<PathMap<Arc<[u8]>>>, RSpaceError> {
        self.inner.pending_continuation_source_bytes()
    }

    fn pending_deltas(&self) -> Result<PendingDeltas, RSpaceError> { self.inner.pending_deltas() }

    fn pending_mutation_observation(&self) -> Result<PendingMutationObservation, RSpaceError> {
        self.inner.pending_mutation_observation()
    }

    fn capture_pending_journal(
        &self,
        base: CatalogSlotV1,
    ) -> Result<CapturedHotJournalV1, RSpaceError> {
        self.inner.capture_pending_journal(base)
    }

    fn capture_cross_base_journal(
        &self,
        origin: ObjectRefV1,
        publication_base: CatalogSlotV1,
        registry: &GenerationLeaseRegistryV1,
    ) -> Result<CapturedHotJournalV1, RSpaceError> {
        self.inner
            .capture_cross_base_journal(origin, publication_base, registry)
    }

    fn validate_pending_journal(&self, captured: &CapturedHotJournalV1) -> Result<(), RSpaceError> {
        self.inner.validate_pending_journal(captured)
    }

    fn validate_journal_authority(
        &self,
        base: CatalogSlotV1,
        registry: &GenerationLeaseRegistryV1,
    ) -> Result<(), RSpaceError> {
        self.inner.validate_journal_authority(base, registry)
    }

    fn bind_journal_authority(&self, slot: CatalogSlotV1) -> Result<(), RSpaceError> {
        self.inner.bind_journal_authority(slot)
    }

    fn validate_journal_acknowledgement(
        &self,
        captured: &CapturedHotJournalV1,
        terminal: CatalogSlotV1,
        registry: &GenerationLeaseRegistryV1,
    ) -> Result<(), RSpaceError> {
        self.inner
            .validate_journal_acknowledgement(captured, terminal, registry)
    }

    fn acknowledge_pending_journal(
        &self,
        captured: &CapturedHotJournalV1,
        expected: CatalogSlotV1,
        admitted: CatalogSlotV1,
    ) -> Result<HotJournalAcknowledgementV1, RSpaceError> {
        self.inner
            .acknowledge_pending_journal(captured, expected, admitted)
    }

    fn commit_pending_deltas(&self, expected: &PendingDeltas) -> Result<(), RSpaceError> {
        self.inner.commit_pending_deltas(expected)
    }

    fn restore_pending_deltas(
        &self,
        data: BagDelta,
        continuations: BagDelta,
        continuation_content: PathMap<ContentTransition>,
        continuation_source_bytes: PathMap<Arc<[u8]>>,
        joins: BagDelta,
    ) -> Result<(), RSpaceError> {
        self.inner.restore_pending_deltas(
            data,
            continuations,
            continuation_content,
            continuation_source_bytes,
            joins,
        )
    }

    fn rebase_pending_deltas(
        &self,
        data: &BagDelta,
        continuations: &BagDelta,
        continuation_content: &PathMap<ContentTransition>,
        continuation_source_bytes: &PathMap<Arc<[u8]>>,
        joins: &BagDelta,
    ) -> Result<(), RSpaceError> {
        self.inner.rebase_pending_deltas(
            data,
            continuations,
            continuation_content,
            continuation_source_bytes,
            joins,
        )
    }

    fn apply_accepted_match(
        &self,
        transition: AcceptedMatch<String>,
    ) -> Result<AcceptedMatchOutcome<String, String>, RSpaceError> {
        self.inner.apply_accepted_match(transition)
    }

    fn get_joins(&self, channel: &String) -> Vec<Vec<String>> { self.inner.get_joins(channel) }

    fn put_join(&self, channel: &String, join: &[String]) -> Option<()> {
        self.inner.put_join(channel, join)
    }

    fn install_join(&self, channel: &String, join: &[String]) -> Option<()> {
        self.inner.install_join(channel, join)
    }

    fn remove_join(&self, channel: &String, join: &[String]) -> Option<()> {
        self.inner.remove_join(channel, join)
    }

    fn changes(&self) -> Vec<HotStoreAction<String, String, String, String>> {
        self.inner.changes()
    }

    fn checkpoint_changes(
        &self,
    ) -> Result<Vec<HotStoreAction<String, String, String, String>>, RSpaceError> {
        self.inner.checkpoint_changes()
    }

    fn to_map(&self) -> HashMap<Vec<String>, Row<String, String, String>> { self.inner.to_map() }

    fn snapshot(&self) -> Cache { self.inner.snapshot() }

    fn print(&self) { self.inner.print() }

    fn clear(&self) { self.inner.clear() }

    fn is_empty(&self) -> bool { self.inner.is_empty() }

    fn set_state(&self, state: Cache) { self.inner.set_state(state) }
}

struct EqualityMatch;

impl Match<String, String, String> for EqualityMatch {
    fn get(&self, pattern: &String, datum: &String) -> Option<String> {
        (pattern == datum).then(|| datum.clone())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SpaceKind {
    Play,
    Replay,
}

fn space_with_pausing_store(kind: SpaceKind) -> (SharedSpace, PauseControl) {
    let control = PauseControl::new();
    let (history, store) = Space::create_history_repo(RSpaceStore::in_memory())
        .expect("the in-memory route opens a history repository");
    let double: Box<Store> = Box::new(PausingStore {
        inner: store,
        pause: Arc::clone(&control.pause),
    });
    let matcher: Arc<Box<dyn Match<String, String, String>>> = Arc::new(Box::new(EqualityMatch));
    let history = Arc::new(history);
    let space: Box<dyn ISpace<String, String, String, String>> = match kind {
        SpaceKind::Play => Box::new(Space::apply(history, double, matcher)),
        SpaceKind::Replay => Box::new(Replay::apply(history, Arc::new(double), matcher)),
    };
    (Arc::new(space), control)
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
                Ok(()) => panic!("the operation thread ended without reporting"),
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

fn completed<F: Future>(operation: F) -> F::Output {
    let mut operation = pin!(tokio::task::unconstrained(operation));
    match operation
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("{UNCONTENDED}"),
    }
}

fn channel(name: &str) -> String { name.to_owned() }

fn group(names: &[&str]) -> Vec<String> { names.iter().copied().map(channel).collect() }

fn pattern_of(body: &str) -> String { format!("pattern-{body}") }

fn data_values(space: &SharedSpace, name: &str) -> Vec<String> {
    completed(space.get_data(&channel(name)))
        .into_iter()
        .map(|datum| datum.a.as_ref().clone())
        .collect()
}

fn continuation_bodies(space: &SharedSpace, names: &[&str]) -> Vec<String> {
    completed(space.get_waiting_continuations(group(names)))
        .into_iter()
        .map(|waiting| waiting.continuation.as_ref().clone())
        .collect()
}

fn joins_of(space: &SharedSpace, name: &str) -> Vec<Vec<String>> {
    completed(space.get_joins(channel(name)))
}

fn produce(space: &SharedSpace, name: &str, value: &str) {
    completed(space.produce(channel(name), value.to_owned(), false))
        .expect("an unmatched produce stores its datum");
}

fn rest_continuation(space: &SharedSpace, names: &[&str], body: &str) {
    let patterns = names.iter().map(|_| pattern_of(body)).collect();
    completed(space.consume(group(names), patterns, body.to_owned(), false, BTreeSet::new()))
        .expect("an unmatched consume stores its continuation");
}

fn described<T>(outcome: Result<T, RSpaceError>) -> Result<(), String> {
    outcome.map(|_| ()).map_err(|error| format!("{error:?}"))
}

fn data_in_store_order(kind: SpaceKind) -> Vec<String> {
    let (space, _control) = space_with_pausing_store(kind);
    for value in ORDER_CANDIDATES {
        produce(&space, "x", value);
    }
    data_values(&space, "x")
}

fn bodies_in_store_order(kind: SpaceKind) -> Vec<String> {
    let (space, _control) = space_with_pausing_store(kind);
    for body in ORDER_CANDIDATES {
        rest_continuation(&space, &["x"], body);
    }
    continuation_bodies(&space, &["x"])
}

#[derive(Clone, Copy, Debug)]
enum Storing {
    UnmatchedConsume,
    Install,
}

#[test]
fn a_resting_continuation_is_never_visible_without_its_joins() {
    for kind in SPACE_KINDS {
        for storing in [Storing::UnmatchedConsume, Storing::Install] {
            let cell = format!("{kind:?} {storing:?}");
            let (space, control) = space_with_pausing_store(kind);
            control.arm();
            let operating = Arc::clone(&space);
            let running = run_on_own_thread(move || async move {
                let patterns = JOINED.iter().map(|_| pattern_of("k")).collect();
                match storing {
                    Storing::UnmatchedConsume => described(
                        operating
                            .consume(
                                group(&JOINED),
                                patterns,
                                "k".to_owned(),
                                false,
                                BTreeSet::new(),
                            )
                            .await,
                    ),
                    Storing::Install => described(
                        operating
                            .install(group(&JOINED), patterns, "k".to_owned())
                            .await,
                    ),
                }
            });
            let mutation = control.await_reached();
            let visible = continuation_bodies(&space, &JOINED);
            let joins: Vec<Vec<Vec<String>>> =
                JOINED.iter().map(|name| joins_of(&space, name)).collect();
            control.release();
            let outcome = running.finish();

            let joined = group(&JOINED);
            assert!(
                visible.contains(&"k".to_owned()),
                "{cell}: the first store mutation ({mutation}) made k visible: {visible:?}"
            );
            assert!(
                joins
                    .iter()
                    .all(|channel_joins| channel_joins.contains(&joined)),
                "{cell}: k was visible after {mutation} while the joins were {joins:?}"
            );
            assert_eq!(outcome, Ok(()), "{cell}: the operation succeeds");
            assert_eq!(continuation_bodies(&space, &JOINED), vec!["k".to_owned()], "{cell}");
            for name in JOINED {
                assert!(joins_of(&space, name).contains(&joined), "{cell}: joins of {name}");
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Removal {
    Data,
    Continuations,
}

fn resting_count(space: &SharedSpace, removal: Removal) -> usize {
    match removal {
        Removal::Data => data_values(space, "x").len(),
        Removal::Continuations => continuation_bodies(space, &["x"]).len(),
    }
}

fn remove_all_in_background(space: &SharedSpace, removal: Removal) -> Running<Result<(), String>> {
    let operating = Arc::clone(space);
    run_on_own_thread(move || async move {
        match removal {
            Removal::Data => described(operating.remove_all_data(&channel("x")).await),
            Removal::Continuations => {
                described(operating.remove_all_continuations(group(&["x"])).await)
            }
        }
    })
}

#[test]
fn remove_all_is_never_observed_half_done() {
    for kind in SPACE_KINDS {
        for removal in [Removal::Data, Removal::Continuations] {
            let cell = format!("{kind:?} {removal:?}");
            let (space, control) = space_with_pausing_store(kind);
            match removal {
                Removal::Data => RESTED_DATA
                    .iter()
                    .for_each(|value| produce(&space, "x", value)),
                Removal::Continuations => RESTED_BODIES
                    .iter()
                    .for_each(|body| rest_continuation(&space, &["x"], body)),
            }
            assert_eq!(resting_count(&space, removal), RESTED_DATA.len(), "{cell}: setup");
            control.arm();
            let running = remove_all_in_background(&space, removal);
            let mutation = control.await_reached();
            let observed = resting_count(&space, removal);
            control.release();
            let outcome = running.finish();

            assert!(
                observed == RESTED_DATA.len() || observed == 0,
                "{cell}: a reader saw {observed} of {} items after {mutation}",
                RESTED_DATA.len()
            );
            assert_eq!(outcome, Ok(()), "{cell}: remove_all succeeds");
            assert_eq!(resting_count(&space, removal), 0, "{cell}: remove_all removed everything");
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Concurrent {
    MatchingConsume,
    FirstOrderedProduce,
    FirstOrderedUnmatchedConsume,
}

#[test]
fn remove_all_linearizes_against_concurrent_operations() {
    let cells = [
        (SpaceKind::Play, Concurrent::MatchingConsume),
        (SpaceKind::Play, Concurrent::FirstOrderedProduce),
        (SpaceKind::Replay, Concurrent::FirstOrderedProduce),
        (SpaceKind::Play, Concurrent::FirstOrderedUnmatchedConsume),
        (SpaceKind::Replay, Concurrent::FirstOrderedUnmatchedConsume),
    ];
    for (kind, concurrent) in cells {
        let cell = format!("{kind:?} {concurrent:?}");
        let (space, control) = space_with_pausing_store(kind);
        let (removal, first, resting) = match concurrent {
            Concurrent::MatchingConsume => (
                Removal::Data,
                String::new(),
                RESTED_DATA.iter().copied().map(channel).collect::<Vec<_>>(),
            ),
            Concurrent::FirstOrderedProduce => {
                let ordered = data_in_store_order(kind);
                (Removal::Data, ordered[0].clone(), ordered[1..].to_vec())
            }
            Concurrent::FirstOrderedUnmatchedConsume => {
                let ordered = bodies_in_store_order(kind);
                (Removal::Continuations, ordered[0].clone(), ordered[1..].to_vec())
            }
        };
        match removal {
            Removal::Data => resting.iter().for_each(|value| produce(&space, "x", value)),
            Removal::Continuations => resting
                .iter()
                .for_each(|body| rest_continuation(&space, &["x"], body)),
        }
        control.arm();
        let running = remove_all_in_background(&space, removal);
        let mutation = control.await_reached();
        let concurrent_outcome = match concurrent {
            Concurrent::MatchingConsume => described(completed(space.consume(
                group(&["x"]),
                vec![RESTED_DATA[0].to_owned()],
                "matcher".to_owned(),
                false,
                BTreeSet::new(),
            ))),
            Concurrent::FirstOrderedProduce => {
                described(completed(space.produce(channel("x"), first.clone(), false)))
            }
            Concurrent::FirstOrderedUnmatchedConsume => described(completed(space.consume(
                group(&["x"]),
                vec![pattern_of(&first)],
                first.clone(),
                false,
                BTreeSet::new(),
            ))),
        };
        control.release();
        let outcome = running.finish();

        assert_eq!(concurrent_outcome, Ok(()), "{cell}: the concurrent operation succeeds");
        assert_eq!(outcome, Ok(()), "{cell}: remove_all succeeds after pausing at {mutation}");
        match concurrent {
            Concurrent::MatchingConsume => {
                assert_eq!(
                    data_values(&space, "x"),
                    Vec::<String>::new(),
                    "{cell}: the channel ends empty"
                )
            }
            Concurrent::FirstOrderedProduce => {
                let remaining = data_values(&space, "x");
                assert!(
                    remaining.is_empty() || remaining == vec![first.clone()],
                    "{cell}: {remaining:?} is no sequential outcome of remove_all and \
                     produce({first})"
                );
            }
            Concurrent::FirstOrderedUnmatchedConsume => {
                let remaining = continuation_bodies(&space, &["x"]);
                assert!(
                    remaining.is_empty() || remaining == vec![first.clone()],
                    "{cell}: {remaining:?} is no sequential outcome of remove_all and \
                     consume({first})"
                );
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Step {
    PutDatum(usize, usize),
    PutContinuation(usize, usize, usize),
    InstallContinuation(usize, usize, usize),
    RemoveAllData(usize),
    RemoveAllContinuations(usize),
    ReadChannel(usize),
    ReadGroup(usize),
}

#[derive(Clone, Debug)]
struct DifferentialCase {
    base: Cache,
    steps: Vec<Step>,
}

fn datum(name: &str, value: &str) -> Datum<String> {
    Datum::create(&channel(name), value.to_owned(), false)
}

fn continuation(body: &str, source: u8) -> Continuation {
    WaitingContinuation {
        patterns: Arc::new(vec![pattern_of(body)]),
        continuation: Arc::new(body.to_owned()),
        persist: false,
        peeks: BTreeSet::new(),
        source: Consume {
            channel_hashes: Vec::new(),
            hash: Blake2b256Hash::from_bytes(vec![source; 32]),
            persistent: false,
        },
    }
}

fn store_over_history(base: &Cache) -> (History, Box<Store>) {
    let (empty, loader) = Space::create_history_repo(RSpaceStore::in_memory())
        .expect("the in-memory route opens a history repository");
    for (name, data) in &base.data {
        for stored in data {
            loader.put_datum(name, stored.clone());
        }
    }
    for (names, continuations) in &base.continuations {
        for stored in continuations {
            loader.put_continuation(names, stored.clone());
        }
    }
    for (name, joins) in &base.joins {
        for join in joins {
            loader.put_join(name, join);
        }
    }
    let history = empty
        .checkpoint(
            loader
                .checkpoint_changes()
                .expect("the loader exposes its base records"),
        )
        .expect("the base records check in");
    let reader = history
        .get_history_reader(&history.root())
        .expect("the history reads its own root");
    let store = HotStoreInstances::create_from_hr(reader.base());
    (history, store)
}

fn index_of(index: usize) -> i32 { i32::try_from(index).expect("a store index fits i32") }

fn apply_composite(store: &Store, step: Step) -> String {
    match step {
        Step::PutDatum(channel_index, value_index) => {
            let name = CHANNELS[channel_index];
            store.put_datum(&channel(name), datum(name, VALUES[value_index]));
            String::new()
        }
        Step::PutContinuation(group_index, body_index, source_index) => format!(
            "{:?}",
            store.put_continuation_with_joins(
                &group(GROUPS[group_index]),
                continuation(BODIES[body_index], SOURCES[source_index])
            )
        ),
        Step::InstallContinuation(group_index, body_index, source_index) => format!(
            "{:?}",
            store.install_continuation_with_joins(
                &group(GROUPS[group_index]),
                continuation(BODIES[body_index], SOURCES[source_index])
            )
        ),
        Step::RemoveAllData(channel_index) => {
            format!("{:?}", store.remove_all_data(&channel(CHANNELS[channel_index])))
        }
        Step::RemoveAllContinuations(group_index) => {
            format!("{:?}", store.remove_all_continuations(&group(GROUPS[group_index])))
        }
        Step::ReadChannel(channel_index) => read_channel(store, channel_index),
        Step::ReadGroup(group_index) => read_group(store, group_index),
    }
}

fn apply_primitive(store: &Store, step: Step) -> String {
    match step {
        Step::PutContinuation(group_index, body_index, source_index) => {
            let channels = group(GROUPS[group_index]);
            let inserted = store.put_continuation(
                &channels,
                continuation(BODIES[body_index], SOURCES[source_index]),
            );
            for joined in &channels {
                store.put_join(joined, &channels);
            }
            format!("{inserted:?}")
        }
        Step::InstallContinuation(group_index, body_index, source_index) => {
            let channels = group(GROUPS[group_index]);
            let installed = store.install_continuation(
                &channels,
                continuation(BODIES[body_index], SOURCES[source_index]),
            );
            for joined in &channels {
                store.install_join(joined, &channels);
            }
            format!("{installed:?}")
        }
        Step::RemoveAllData(channel_index) => {
            let name = channel(CHANNELS[channel_index]);
            let length = store.get_data(&name).len();
            let removed = (0..length)
                .rev()
                .try_for_each(|index| store.remove_datum(&name, index_of(index)));
            format!("{removed:?}")
        }
        Step::RemoveAllContinuations(group_index) => {
            let channels = group(GROUPS[group_index]);
            let length = store.get_continuations(&channels).len();
            for index in (0..length).rev() {
                let _ = store.remove_continuation(&channels, index_of(index));
            }
            format!("{:?}", Some(()))
        }
        Step::PutDatum(..) | Step::ReadChannel(_) | Step::ReadGroup(_) => {
            apply_composite(store, step)
        }
    }
}

fn read_channel(store: &Store, channel_index: usize) -> String {
    let name = channel(CHANNELS[channel_index]);
    format!("{:?} {:?}", store.get_data(&name), store.get_joins(&name))
}

fn read_group(store: &Store, group_index: usize) -> String {
    format!("{:?}", store.get_continuations(&group(GROUPS[group_index])))
}

fn records_equal(left: &Cache, right: &Cache) -> bool {
    left.data == right.data &&
        left.continuations == right.continuations &&
        left.installed_continuations == right.installed_continuations &&
        left.joins == right.joins &&
        left.installed_joins == right.installed_joins
}

fn entries<V: Clone + Send + Sync + Unpin>(journal: &PathMap<V>) -> BTreeMap<Vec<u8>, V> {
    journal
        .iter()
        .map(|(path, value)| (path, value.clone()))
        .collect()
}

fn journals_equal(left: &PendingDeltas, right: &PendingDeltas) -> bool {
    left.data == right.data &&
        left.continuations == right.continuations &&
        left.joins == right.joins &&
        left.continuation_content.as_ref().map(entries) ==
            right.continuation_content.as_ref().map(entries) &&
        left.continuation_source_bytes.as_ref().map(entries) ==
            right.continuation_source_bytes.as_ref().map(entries)
}

fn sorted_changes(store: &Store) -> Result<Vec<String>, TestCaseError> {
    let mut changes: Vec<String> = store
        .checkpoint_changes()
        .map_err(|error| TestCaseError::fail(format!("checkpoint changes: {error:?}")))?
        .iter()
        .map(|change| format!("{change:?}"))
        .collect();
    changes.sort();
    Ok(changes)
}

fn checkpoint_root(history: &History, store: &Store) -> Result<Blake2b256Hash, TestCaseError> {
    let changes = store
        .checkpoint_changes()
        .map_err(|error| TestCaseError::fail(format!("checkpoint changes: {error:?}")))?;
    let attempted = format!("{changes:?}");
    history
        .checkpoint(changes)
        .map(|next| next.root())
        .map_err(|error| TestCaseError::fail(format!("checkpoint of {attempted}: {error:?}")))
}

fn present_data(before: &Cache, base: &Cache, name: &String) -> Vec<Datum<String>> {
    before
        .data
        .get(name)
        .or_else(|| base.data.get(name))
        .cloned()
        .unwrap_or_default()
}

fn present_continuations(before: &Cache, base: &Cache, channels: &Vec<String>) -> usize {
    before
        .continuations
        .get(channels)
        .or_else(|| base.continuations.get(channels))
        .map_or(0, Vec::len)
}

fn shapes_of(step: Step, before: &Cache, base: &Cache, outcome: &str) -> Vec<&'static str> {
    let mut shapes = Vec::with_capacity(SHAPES.len());
    match step {
        Step::PutContinuation(group_index, ..) => {
            let channels = group(GROUPS[group_index]);
            shapes.push(match outcome {
                "Some(true)" => "put inserted",
                _ => "put duplicate",
            });
            if !before.continuations.contains_key(&channels) {
                shapes.push("put into an unloaded group");
            }
            if channels
                .iter()
                .any(|joined| !before.joins.contains_key(joined))
            {
                shapes.push("put with an unloaded join channel");
            }
        }
        Step::InstallContinuation(group_index, ..) => {
            shapes.push(
                match before
                    .installed_continuations
                    .contains_key(&group(GROUPS[group_index]))
                {
                    true => "install over an installed continuation",
                    false => "install fresh",
                },
            );
        }
        Step::RemoveAllData(channel_index) => {
            let name = channel(CHANNELS[channel_index]);
            let present = present_data(before, base, &name);
            if !before.data.contains_key(&name) {
                shapes.push("remove data from an unloaded channel");
                if !present.is_empty() {
                    shapes.push("remove history-backed data");
                }
            }
            if present.is_empty() {
                shapes.push("remove data from an empty channel");
            }
            if present
                .iter()
                .enumerate()
                .any(|(index, stored)| present[index + 1..].contains(stored))
            {
                shapes.push("remove a repeated datum");
            }
        }
        Step::RemoveAllContinuations(group_index) => {
            let channels = group(GROUPS[group_index]);
            let present = present_continuations(before, base, &channels);
            if !before.continuations.contains_key(&channels) {
                shapes.push("remove continuations from an unloaded group");
                if present > 0 {
                    shapes.push("remove history-backed continuations");
                }
            }
            if before.installed_continuations.contains_key(&channels) {
                shapes.push("remove continuations beside an installed one");
            }
            if present == 0 {
                shapes.push("remove continuations from an empty group");
            }
        }
        Step::ReadChannel(channel_index) => {
            let name = channel(CHANNELS[channel_index]);
            if before.data.get(&name).is_some_and(Vec::is_empty) &&
                base.data.get(&name).is_some_and(|data| !data.is_empty())
            {
                shapes.push("remove data then read it back empty");
            }
        }
        Step::PutDatum(..) | Step::ReadGroup(_) => {}
    }
    shapes
}

#[derive(Debug)]
struct Coverage {
    cases: u32,
    shapes: BTreeMap<&'static str, u32>,
}

impl Coverage {
    fn new() -> Self {
        Self {
            cases: 0,
            shapes: SHAPES.iter().map(|shape| (*shape, 0)).collect(),
        }
    }

    fn assert_complete(&self) {
        let missing: Vec<&str> = self
            .shapes
            .iter()
            .filter(|(_, count)| **count == 0)
            .map(|(shape, _)| *shape)
            .collect();
        assert!(
            self.cases > 0 && missing.is_empty(),
            "a composite-mutation shape never occurred: {missing:?} in {self:?}"
        );
    }
}

fn check_case(case: &DifferentialCase, coverage: &mut Coverage) -> Result<(), TestCaseError> {
    let (composite_history, composite) = store_over_history(&case.base);
    let (primitive_history, primitive) = store_over_history(&case.base);
    for &step in &case.steps {
        let before = composite.snapshot();
        let composite_revision = composite.receive_revision();
        let primitive_revision = primitive.receive_revision();
        let composite_outcome = apply_composite(composite.as_ref(), step);
        let primitive_outcome = apply_primitive(primitive.as_ref(), step);
        prop_assert_eq!(&composite_outcome, &primitive_outcome, "{:?}: the results differ", step);
        prop_assert_eq!(
            composite.receive_revision() != composite_revision,
            primitive.receive_revision() != primitive_revision,
            "{:?}: one store changed its receive revision and the other did not",
            step
        );
        prop_assert!(
            records_equal(&composite.snapshot(), &primitive.snapshot()),
            "{:?}: the resident records differ",
            step
        );
        let composite_journals = composite
            .pending_deltas()
            .map_err(|error| TestCaseError::fail(format!("journals: {error:?}")))?;
        let primitive_journals = primitive
            .pending_deltas()
            .map_err(|error| TestCaseError::fail(format!("journals: {error:?}")))?;
        prop_assert!(
            journals_equal(&composite_journals, &primitive_journals),
            "{:?}: the pending journals differ",
            step
        );
        for shape in shapes_of(step, &before, &case.base, &composite_outcome) {
            *coverage.shapes.entry(shape).or_default() += 1;
        }
    }
    for name in CHANNELS.map(channel) {
        prop_assert_eq!(composite.get_data(&name), primitive.get_data(&name));
        prop_assert_eq!(composite.get_joins(&name), primitive.get_joins(&name));
    }
    for names in GROUPS.map(group) {
        prop_assert_eq!(composite.get_continuations(&names), primitive.get_continuations(&names));
    }
    prop_assert_eq!(composite.to_map(), primitive.to_map());
    prop_assert_eq!(sorted_changes(composite.as_ref())?, sorted_changes(primitive.as_ref())?);
    prop_assert_eq!(
        checkpoint_root(&composite_history, composite.as_ref())?,
        checkpoint_root(&primitive_history, primitive.as_ref())?
    );
    coverage.cases += 1;
    Ok(())
}

fn seeded_case() -> DifferentialCase {
    let mut base = Cache::default();
    base.data
        .insert(channel("a"), vec![datum("a", "v0"), datum("a", "v0"), datum("a", "v1")]);
    base.continuations
        .insert(group(&["a"]), vec![continuation("k0", 1)]);
    base.continuations
        .insert(group(&["c"]), vec![continuation("k1", 9)]);
    base.joins.insert(channel("a"), vec![group(&["a"])]);
    DifferentialCase {
        base,
        steps: vec![
            Step::RemoveAllData(0),
            Step::ReadChannel(0),
            Step::RemoveAllData(0),
            Step::PutContinuation(1, 0, 0),
            Step::PutContinuation(1, 0, 0),
            Step::InstallContinuation(3, 2, 1),
            Step::InstallContinuation(3, 1, 0),
            Step::RemoveAllContinuations(0),
            Step::RemoveAllContinuations(3),
            Step::RemoveAllContinuations(0),
            Step::PutDatum(1, 1),
            Step::PutDatum(1, 1),
            Step::RemoveAllData(1),
        ],
    }
}

fn base_records() -> impl Strategy<Value = Cache> {
    (
        prop::collection::vec((0..CHANNELS.len(), 0..VALUES.len()), 0..6),
        prop::collection::btree_map((0..GROUPS.len(), 0..BODIES.len()), 0..SOURCES.len(), 0..5),
        prop::collection::vec((0..CHANNELS.len(), 0..GROUPS.len()), 0..4),
    )
        .prop_map(|(data, continuations, joins)| {
            let mut base = Cache::default();
            for (channel_index, value_index) in data {
                let name = CHANNELS[channel_index];
                base.data
                    .entry(channel(name))
                    .or_default()
                    .push(datum(name, VALUES[value_index]));
            }
            for ((group_index, body_index), source_index) in continuations {
                base.continuations
                    .entry(group(GROUPS[group_index]))
                    .or_default()
                    .push(continuation(BODIES[body_index], SOURCES[source_index]));
            }
            for (channel_index, group_index) in joins {
                base.joins
                    .entry(channel(CHANNELS[channel_index]))
                    .or_default()
                    .push(group(GROUPS[group_index]));
            }
            base
        })
}

fn any_step() -> impl Strategy<Value = Step> {
    prop_oneof![
        (0..CHANNELS.len(), 0..VALUES.len())
            .prop_map(|(channel_index, value_index)| Step::PutDatum(channel_index, value_index)),
        (0..GROUPS.len(), 0..BODIES.len(), 0..SOURCES.len()).prop_map(
            |(group_index, body_index, source_index)| {
                Step::PutContinuation(group_index, body_index, source_index)
            }
        ),
        (0..GROUPS.len(), 0..BODIES.len(), 0..SOURCES.len()).prop_map(
            |(group_index, body_index, source_index)| {
                Step::InstallContinuation(group_index, body_index, source_index)
            }
        ),
        (0..CHANNELS.len()).prop_map(Step::RemoveAllData),
        (0..GROUPS.len()).prop_map(Step::RemoveAllContinuations),
        (0..CHANNELS.len()).prop_map(Step::ReadChannel),
        (0..GROUPS.len()).prop_map(Step::ReadGroup),
    ]
}

fn differential_cases() -> impl Strategy<Value = DifferentialCase> {
    (base_records(), prop::collection::vec(any_step(), 1..12))
        .prop_map(|(base, steps)| DifferentialCase { base, steps })
}

#[test]
fn composite_store_mutations_equal_their_primitive_sequences() {
    let mut seeded = Coverage::new();
    check_case(&seeded_case(), &mut seeded)
        .expect("the seeded case reaches every shape with equal stores");
    println!("composite store mutation seed: {seeded:?}");
    seeded.assert_complete();
    let coverage = RefCell::new(seeded);
    prop::test_runner::TestRunner::new(ProptestConfig {
        cases: DIFFERENTIAL_CASES,
        source_file: Some(file!()),
        ..ProptestConfig::default()
    })
    .run(&differential_cases(), |case| check_case(&case, &mut coverage.borrow_mut()))
    .expect("every composite store mutation equals its primitive sequence");
    let coverage = coverage.into_inner();
    println!("composite store mutations: {coverage:?}");
    assert!(coverage.cases > DIFFERENTIAL_CASES);
    coverage.assert_complete();
}
