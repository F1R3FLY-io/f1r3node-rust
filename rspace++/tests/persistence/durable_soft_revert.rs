use std::cell::Cell;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use proptest::prelude::*;

use super::durable_rspace_authority::Profile;
use super::durable_rspace_checkpoint::{
    Contents, Observed, Operation, admit, consume, durable_authority, expected, first_poll,
    matcher, observe, observe_root, open_view, owner_slot, perform, produce, published_root,
};
use super::owner_cross_base_checkpoint::{DIRECTORY_FAILPOINTS, directory_image};
use super::support::{PersistenceTrialDir, trial_scratch};
use crate::rspace::bag::Multiplicity;
use crate::rspace::checkpoint::Checkpoint;
use crate::rspace::errors::{HistoryError, RSpaceError, RootError};
use crate::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use crate::rspace::history::history_reader::HistoryReaderBase;
use crate::rspace::internal::{Datum, WaitingContinuation};
use crate::rspace::persistence::durable::{arm_durable_io_failpoint, armed_durable_io_failpoint};
use crate::rspace::persistence::{
    DurableStateRootV1, DurableViewReaderV1, GenerationLeaseRegistryV1,
};
use crate::rspace::replay_rspace::ReplayRSpace;
use crate::rspace::rspace::{RSpace, RSpaceStore};
use crate::rspace::rspace_interface::ISpace;
use crate::rspace::state::rspace_state_authority::{DurableOwnerSlotV1, RSpaceStateAuthority};

type Space = RSpace<String, String, String, String>;
type Replay = ReplayRSpace<String, String, String, String>;
type Slot = Arc<DurableOwnerSlotV1<Profile>>;

const LEASE_COUNTER_OVERFLOW: &str =
    "durable generation lease was refused: generation lease counter overflow";
const MALFORMED_DATA_KEY: &[u8] = b"no canonical path";
const MALFORMED_KEY_REFUSAL: &str = "captured data journal holds a malformed key";
const CACHED: &str = "cached";
const CACHED_EMPTY: &str = "cached-empty";
const UNCACHED: &str = "uncached";
const RECEIVE_CACHED: &str = "receive-cached";
const RECEIVE_CACHED_EMPTY: &str = "receive-cached-empty";
const RECEIVE_UNCACHED: &str = "receive-uncached";
const MEMBERS: [&str; 6] =
    [CACHED, CACHED_EMPTY, UNCACHED, RECEIVE_CACHED, RECEIVE_CACHED_EMPTY, RECEIVE_UNCACHED];
const UNMATCHED: &str = "unmatched";
const BEFORE: &str = "before";
const LATER: &str = "later";
const RECEIVING_HISTORY: &str = "receiving-history";
const MUST_BE_HIDDEN: &str = "must-be-hidden";
const OVERTAKING: &str = "overtaking";
const DISCARDED: &str = "discarded";
const GENERATED_CASES: u32 = 24;

struct Store<S> {
    space: S,
    companion: Option<Space>,
    slot: Slot,
    authority: Arc<RSpaceStateAuthority>,
    trial: PersistenceTrialDir,
}

impl<S> Store<S> {
    fn path(&self) -> &Path { self.trial.path() }

    fn reopen(self) -> Store<Space> {
        let Self {
            space,
            companion,
            slot,
            authority,
            trial,
        } = self;
        drop((space, companion, slot, authority));
        let authority = durable_authority(trial.path());
        Store {
            space: open_view(&authority),
            companion: None,
            slot: owner_slot(&authority),
            authority,
            trial,
        }
    }
}

fn play_store(prefix: &str) -> Store<Space> {
    let trial = trial_scratch(prefix);
    let authority = durable_authority(trial.path());
    Store {
        space: open_view(&authority),
        companion: None,
        slot: owner_slot(&authority),
        authority,
        trial,
    }
}

fn replay_store(prefix: &str) -> Store<Replay> {
    let trial = trial_scratch(prefix);
    let authority = durable_authority(trial.path());
    let (play, replay) =
        Space::create_with_replay(RSpaceStore::new(Arc::clone(&authority)), matcher())
            .expect("RSpace::create_with_replay opens a play and a replay view of the store");
    Store {
        space: replay,
        companion: Some(play),
        slot: owner_slot(&authority),
        authority,
        trial,
    }
}

fn run_on<S: ISpace<String, String, String, String>>(
    space: &S,
    contents: &mut Contents,
    operations: &[Operation],
) -> usize {
    let segment = admit(contents, operations);
    assert_eq!(
        segment.left_out, 0,
        "an operation of the scenario holds a choice or stores a continuation twice"
    );
    for &(operation, fired) in &segment.admitted {
        assert_eq!(
            perform(space, operation),
            fired,
            "the space's effect of {operation:?} differs from the model"
        );
    }
    segment
        .admitted
        .iter()
        .filter(|(_, fired)| fired.is_some())
        .count()
}

fn observe_space<S: ISpace<String, String, String, String>>(space: &S) -> Observed {
    observe(
        |key| first_poll(space.get_data(key)),
        |key| first_poll(space.get_waiting_continuations(key.to_vec())),
        |key| first_poll(space.get_joins(key.clone())),
    )
}

fn publish_on<S: ISpace<String, String, String, String>>(space: &S) -> Checkpoint {
    first_poll(space.create_checkpoint()).expect("a durable hard checkpoint publishes")
}

fn lease_registry(slot: &Slot) -> GenerationLeaseRegistryV1 {
    slot.owner()
        .try_lock()
        .expect("the owner mutex is free between two operations")
        .generation_leases()
}

fn published_journal() -> [Operation; 2] {
    [produce("a", "v0"), consume(&["b", "c"], &["v0", "v1"], "k0")]
}

fn captured_journal() -> [Operation; 3] {
    [
        produce("b", "v0"),
        consume(&["a", "b"], &["v1", "v1"], "k1"),
        consume(&["b", "a"], &["v1", "v0"], "k0"),
    ]
}

fn played_journal() -> [Operation; 2] { [produce("c", "v1"), produce("b", "v1")] }

fn replayed_journal() -> [Operation; 2] { [produce("c", "v0"), consume(&["c"], &["v1"], "k1")] }

fn abandoned_journal() -> [Operation; 1] { [produce("a", "v1")] }

fn pending_journal() -> [Operation; 1] { [produce("c", "v0")] }

struct Reverted {
    root: Blake2b256Hash,
    later_root: Blake2b256Hash,
    contents: Contents,
    comms_on_captured_records: usize,
}

fn revert_across_a_hard_checkpoint<S: ISpace<String, String, String, String>>(
    store: &Store<S>,
    superseding: &[Operation],
    events_per_operation: usize,
) -> Reverted {
    let space = &store.space;
    let mut contents = Contents::default();
    run_on(space, &mut contents, &published_journal());
    let first = publish_on(space);
    run_on(space, &mut contents, &captured_journal());
    assert_eq!(
        observe_space(space),
        expected(&contents),
        "the view reads the modelled contents before its soft checkpoint"
    );
    let soft = first_poll(space.create_soft_checkpoint());
    assert_eq!(
        soft.log.len(),
        captured_journal().len() * events_per_operation,
        "the soft checkpoint holds one event per captured operation of a play space and none of a \
         replay space"
    );
    let captured = contents.clone();
    let comms_on_captured_records = run_on(space, &mut contents, superseding);
    let superseded = publish_on(space);
    assert_ne!(superseded.root, first.root, "the superseding journal changed no contents");
    run_on(space, &mut contents, &abandoned_journal());
    let registry = lease_registry(&store.slot);
    let leases = registry.active_lease_count_for_test();
    let files = directory_image(store.path());
    let owner = store
        .slot
        .owner()
        .try_lock()
        .expect("the owner mutex is free between two operations");
    let outcome = first_poll(space.revert_to_soft_checkpoint(soft.clone()));
    drop(owner);
    assert_eq!(
        (outcome, first_poll(space.get_root()), published_root(&store.slot)),
        (Ok(()), superseded.root.clone(), superseded.root.clone()),
        "a durable revert while another holder has the owner mutex completes on its first poll \
         and keeps the view's repository and the published state"
    );
    assert_eq!(
        (observe_space(space), registry.active_lease_count_for_test()),
        (expected(&captured), leases),
        "a durable revert across a hard checkpoint reads the soft checkpoint's contents and keeps \
         one store lease"
    );
    assert_eq!(directory_image(store.path()), files, "a durable revert wrote to the store");

    let reverted = publish_on(space);
    assert_eq!(
        reverted.log, soft.log,
        "the hard checkpoint after a revert returns the soft checkpoint's event log"
    );
    assert_eq!(
        (
            observe_root(&store.slot, &reverted.root),
            published_root(&store.slot),
            first_poll(space.get_root()),
            observe_space(space),
        ),
        (expected(&captured), reverted.root.clone(), reverted.root.clone(), expected(&captured)),
        "the hard checkpoint after a durable revert publishes the soft checkpoint's contents"
    );

    let mut pending = captured.clone();
    run_on(space, &mut pending, &pending_journal());
    let leases = registry.active_lease_count_for_test();
    let files = directory_image(store.path());
    let unchanged = |case: &str| {
        assert_eq!(
            (
                first_poll(space.get_root()),
                published_root(&store.slot),
                observe_space(space),
                registry.active_lease_count_for_test(),
            ),
            (reverted.root.clone(), reverted.root.clone(), expected(&pending), leases),
            "{case} changed the view's repository, the published state, the view's reads or its \
             store lease"
        );
        assert_eq!(directory_image(store.path()), files, "{case} wrote to the store");
    };
    let mut malformed = soft.clone();
    malformed
        .pending_data_delta
        .record_addition(MALFORMED_DATA_KEY, Multiplicity::ONE)
        .expect("one addition fits the captured data journal");
    let refusal = first_poll(space.revert_to_soft_checkpoint(malformed));
    assert!(
        matches!(
            &refusal,
            Err(RSpaceError::JournalConflict(text)) if text.starts_with(MALFORMED_KEY_REFUSAL)
        ),
        "the rebase of a revert refuses a captured data journal with a malformed key: {refusal:?}"
    );
    unchanged("a revert whose rebase refused a malformed captured key");
    let counter = registry.replace_lease_counter_for_test(u64::MAX);
    let refusal = first_poll(space.revert_to_soft_checkpoint(soft.clone()));
    let left = registry.replace_lease_counter_for_test(counter);
    assert_eq!(
        (refusal, left),
        (
            Err(RSpaceError::HistoryError(HistoryError::RootError(RootError::KvStoreError(
                LEASE_COUNTER_OVERFLOW.to_owned()
            )))),
            u64::MAX,
        ),
        "a revert whose store's read handle is refused by the lease counter returns that refusal"
    );
    unchanged("a revert whose store's read handle was refused");

    let later_soft = first_poll(space.create_soft_checkpoint());
    assert_eq!(
        (
            later_soft.log.len(),
            later_soft
                .produce_counter
                .values()
                .copied()
                .collect::<Vec<_>>(),
        ),
        (pending_journal().len() * events_per_operation, vec![1]),
        "a refused revert changed the view's event log or produce counter"
    );
    assert_eq!(
        first_poll(space.revert_to_soft_checkpoint(later_soft.clone())),
        Ok(()),
        "a revert to a soft checkpoint of the view's current base is refused"
    );
    unchanged("a revert to a soft checkpoint of the view's current base");
    let later = publish_on(space);
    assert_eq!(
        (later.log, observe_root(&store.slot, &later.root), published_root(&store.slot)),
        (later_soft.log, expected(&pending), later.root.clone()),
        "the hard checkpoint after a revert on the current base publishes the pending contents"
    );
    assert_ne!(later.root, reverted.root, "the pending journal changed no contents");
    Reverted {
        root: reverted.root,
        later_root: later.root,
        contents: captured,
        comms_on_captured_records,
    }
}

fn reset_after_a_cold_reopen<S>(store: Store<S>, reverted: &Reverted) {
    let reopened = store.reopen();
    assert_eq!(
        (first_poll(reopened.space.get_root()), published_root(&reopened.slot)),
        (reverted.later_root.clone(), reverted.later_root.clone()),
        "a reopened durable store opens at its last publication"
    );
    assert_eq!(
        first_poll(reopened.space.reset(&reverted.root)),
        Ok(()),
        "a reopened view does not reset to the root of the hard checkpoint after a revert"
    );
    assert_eq!(
        (
            first_poll(reopened.space.get_root()),
            observe_space(&reopened.space),
            observe_root(&reopened.slot, &reverted.root),
        ),
        (reverted.root.clone(), expected(&reverted.contents), expected(&reverted.contents)),
        "after a cold reopen and a reset to the returned root the view reads other contents than \
         the soft checkpoint's"
    );
}

#[test]
fn a_durable_revert_across_a_hard_checkpoint_publishes_the_soft_checkpoints_contents() {
    let play = play_store("durable-soft-revert-play-");
    let played = revert_across_a_hard_checkpoint(&play, &played_journal(), 1);
    assert_eq!(
        played.comms_on_captured_records, 2,
        "the superseding play journal consumes captured records in two COMMs"
    );
    reset_after_a_cold_reopen(play, &played);

    let replay = replay_store("durable-soft-revert-replay-");
    let replayed = revert_across_a_hard_checkpoint(&replay, &replayed_journal(), 0);
    reset_after_a_cold_reopen(replay, &replayed);

    let independent = play_store("durable-soft-revert-independent-");
    let mut contents = Contents::default();
    run_on(
        &independent.space,
        &mut contents,
        &[published_journal().as_slice(), captured_journal().as_slice()].concat(),
    );
    let built = publish_on(&independent.space);
    assert_eq!(
        observe_root(&independent.slot, &built.root),
        expected(&contents),
        "the independent run published other contents than its model"
    );
    assert_eq!(
        (&played.contents, &replayed.contents, &played.root, &replayed.root),
        (&contents, &contents, &built.root, &built.root),
        "the hard checkpoint after a durable revert across a hard checkpoint returns another root \
         than an independent run that builds the soft checkpoint's contents directly"
    );
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Reading {
    data: [Vec<String>; 6],
    waiting: [Vec<String>; 6],
    joins: [Vec<Vec<String>>; 6],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Receiver {
    Same,
    Transfer,
    Behind,
}

#[derive(Clone, Copy, Debug)]
struct RevertCase {
    captured: usize,
    later: usize,
    receiver: Receiver,
    failpoints: bool,
}

fn values(data: Vec<Datum<String>>) -> Vec<String> {
    let mut values = data
        .into_iter()
        .map(|datum| {
            assert!(!datum.persist, "a stored datum became persistent: {datum:?}");
            datum.a.as_str().to_owned()
        })
        .collect::<Vec<_>>();
    values.sort_unstable();
    values
}

fn bodies(waiting: Vec<WaitingContinuation<String, String>>) -> Vec<String> {
    let mut bodies = waiting
        .into_iter()
        .map(|stored| {
            assert!(
                !stored.persist && stored.peeks.is_empty() && *stored.patterns == [UNMATCHED],
                "a stored continuation changed its patterns, persistence or peeks: {stored:?}"
            );
            stored.continuation.as_str().to_owned()
        })
        .collect::<Vec<_>>();
    bodies.sort_unstable();
    bodies
}

fn sorted(mut joins: Vec<Vec<String>>) -> Vec<Vec<String>> {
    joins.sort_unstable();
    joins
}

fn reading(
    data_on: impl Fn(&String) -> Vec<Datum<String>>,
    waiting_on: impl Fn(&[String]) -> Vec<WaitingContinuation<String, String>>,
    joins_of: impl Fn(&String) -> Vec<Vec<String>>,
) -> Reading {
    let names = MEMBERS.map(str::to_owned);
    Reading {
        data: names.each_ref().map(|name| values(data_on(name))),
        waiting: names
            .each_ref()
            .map(|name| bodies(waiting_on(std::slice::from_ref(name)))),
        joins: names.each_ref().map(|name| sorted(joins_of(name))),
    }
}

fn read_space<S: ISpace<String, String, String, String>>(space: &S) -> Reading {
    reading(
        |key| first_poll(space.get_data(key)),
        |key| first_poll(space.get_waiting_continuations(key.to_vec())),
        |key| first_poll(space.get_joins(key.clone())),
    )
}

fn read_root(slot: &Slot, root: &Blake2b256Hash) -> Reading {
    let target =
        DurableStateRootV1::try_from(root).expect("a checkpoint root is a durable state root");
    let (resolved, handle) = slot
        .published_core()
        .read_handle(Some(target))
        .expect("the store retains the state of a returned root");
    let reader = DurableViewReaderV1::new(handle, resolved.roots());
    reading(
        |key| reader.get_data_canonical(key),
        |key| reader.get_continuations_canonical(key),
        |key| reader.get_joins_canonical(key),
    )
}

fn repeated(value: &str, count: usize) -> Vec<String> { vec![value.to_owned(); count] }

fn indexed(body: &str, index: usize) -> String { format!("{body}-{index}") }

fn numbered(body: &str, count: usize) -> Vec<String> {
    (0..count).map(|index| indexed(body, index)).collect()
}

fn joined(channel: &str, count: usize) -> Vec<Vec<String>> {
    match count {
        0 => Vec::new(),
        _ => vec![vec![channel.to_owned()]],
    }
}

fn overlay(captured: usize, later: usize) -> Reading {
    Reading {
        data: [
            repeated(BEFORE, captured),
            Vec::new(),
            repeated(RECEIVING_HISTORY, later),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        ],
        waiting: [
            Vec::new(),
            Vec::new(),
            Vec::new(),
            numbered(BEFORE, captured),
            Vec::new(),
            numbered(RECEIVING_HISTORY, later),
        ],
        joins: [
            Vec::new(),
            Vec::new(),
            Vec::new(),
            joined(RECEIVE_CACHED, captured),
            Vec::new(),
            joined(RECEIVE_UNCACHED, later),
        ],
    }
}

fn put<S: ISpace<String, String, String, String>>(space: &S, channel: &str, value: &str) {
    let fired = first_poll(space.produce(channel.to_owned(), value.to_owned(), false))
        .expect("a produce on a durable store succeeds");
    assert!(fired.is_none(), "a datum of the revert scenario fired a COMM on {channel}");
}

fn wait<S: ISpace<String, String, String, String>>(space: &S, channel: &str, body: &str) {
    let fired = first_poll(space.consume(
        vec![channel.to_owned()],
        vec![UNMATCHED.to_owned()],
        body.to_owned(),
        false,
        BTreeSet::new(),
    ))
    .expect("a consume on a durable store succeeds");
    assert!(fired.is_none(), "a receive of the revert scenario fired a COMM on {channel}");
}

fn independent_root(captured: usize, later: usize) -> Result<Blake2b256Hash, TestCaseError> {
    let store = play_store("durable-soft-revert-overlay-");
    for index in 0..captured {
        put(&store.space, CACHED, BEFORE);
        wait(&store.space, RECEIVE_CACHED, &indexed(BEFORE, index));
    }
    for index in 0..later {
        put(&store.space, UNCACHED, RECEIVING_HISTORY);
        wait(&store.space, RECEIVE_UNCACHED, &indexed(RECEIVING_HISTORY, index));
    }
    let built = publish_on(&store.space);
    prop_assert_eq!(
        read_root(&store.slot, &built.root),
        overlay(captured, later),
        "an independent run that builds the overlay directly published other contents"
    );
    Ok(built.root)
}

fn check_revert<S: ISpace<String, String, String, String> + Sync>(
    case: RevertCase,
    open: fn(&str) -> Store<S>,
) -> Result<(), TestCaseError> {
    let source = open("durable-soft-revert-source-");
    for index in 0..case.captured {
        put(&source.space, CACHED, BEFORE);
        wait(&source.space, RECEIVE_CACHED, &indexed(BEFORE, index));
    }
    let loaded = (
        [CACHED, CACHED_EMPTY]
            .map(|name| values(first_poll(source.space.get_data(&name.to_owned())))),
        [RECEIVE_CACHED, RECEIVE_CACHED_EMPTY].map(|name| {
            (
                bodies(first_poll(
                    source
                        .space
                        .get_waiting_continuations(vec![name.to_owned()]),
                )),
                sorted(first_poll(source.space.get_joins(name.to_owned()))),
            )
        }),
    );
    prop_assert_eq!(
        loaded,
        ([repeated(BEFORE, case.captured), Vec::new()], [
            (numbered(BEFORE, case.captured), joined(RECEIVE_CACHED, case.captured)),
            (Vec::new(), Vec::new()),
        ],),
        "the source reads other captured records than it stored"
    );
    let soft = first_poll(source.space.create_soft_checkpoint());
    let source_image = (
        published_root(&source.slot),
        first_poll(source.space.get_root()),
        directory_image(source.path()),
    );
    let transferred =
        (case.receiver == Receiver::Transfer).then(|| open("durable-soft-revert-receiver-"));
    let receiver = transferred.as_ref().unwrap_or(&source);
    for index in 0..case.later {
        put(&receiver.space, CACHED, LATER);
        put(&receiver.space, UNCACHED, RECEIVING_HISTORY);
        wait(&receiver.space, RECEIVE_CACHED, &indexed(LATER, index));
        wait(&receiver.space, RECEIVE_UNCACHED, &indexed(RECEIVING_HISTORY, index));
    }
    put(&receiver.space, CACHED_EMPTY, MUST_BE_HIDDEN);
    wait(&receiver.space, RECEIVE_CACHED_EMPTY, MUST_BE_HIDDEN);
    let hard = publish_on(&receiver.space);
    if case.receiver == Receiver::Behind {
        let overtaking = open_view(&receiver.authority);
        put(&overtaking, UNCACHED, OVERTAKING);
        wait(&overtaking, RECEIVE_UNCACHED, OVERTAKING);
        publish_on(&overtaking);
    }
    put(&receiver.space, UNCACHED, DISCARDED);
    wait(&receiver.space, RECEIVE_UNCACHED, DISCARDED);
    let published = published_root(&receiver.slot);
    prop_assert_eq!(
        published == hard.root,
        case.receiver != Receiver::Behind,
        "another view superseded the receiver's base exactly in the behind case"
    );
    let files = directory_image(receiver.path());
    let overlaid = overlay(case.captured, case.later);

    let outcome = first_poll(receiver.space.revert_to_soft_checkpoint(soft.clone()));
    prop_assert_eq!(
        (outcome, first_poll(receiver.space.get_root()), published_root(&receiver.slot)),
        (Ok(()), hard.root.clone(), published.clone()),
        "CA-24: a durable revert moved the receiver's repository or the published state"
    );
    prop_assert_eq!(
        &directory_image(receiver.path()),
        &files,
        "CA-24: a durable revert wrote to the store"
    );
    prop_assert_eq!(
        read_space(&receiver.space),
        overlaid.clone(),
        "CA-26 and CA-27: a durable revert reads other records than the captured records over the \
         receiver's own base"
    );
    let restored = first_poll(receiver.space.create_soft_checkpoint());
    prop_assert_eq!(
        (restored.log, restored.produce_counter),
        (soft.log.clone(), soft.produce_counter.clone()),
        "CA-24: a durable revert did not restore the soft checkpoint's event log and produce \
         counter"
    );
    prop_assert_eq!(
        first_poll(receiver.space.revert_to_soft_checkpoint(soft.clone())),
        Ok(()),
        "a second revert to the same soft checkpoint was refused"
    );
    prop_assert_eq!(
        (
            first_poll(receiver.space.get_root()),
            published_root(&receiver.slot),
            read_space(&receiver.space),
        ),
        (hard.root.clone(), published.clone(), overlaid.clone()),
        "a second revert to the same soft checkpoint reads other records or moved a root"
    );
    if case.failpoints {
        for failpoint in DIRECTORY_FAILPOINTS {
            let observed = std::thread::scope(|scope| {
                scope
                    .spawn(|| {
                        arm_durable_io_failpoint(failpoint);
                        let outcome =
                            first_poll(receiver.space.revert_to_soft_checkpoint(soft.clone()));
                        (outcome, read_space(&receiver.space), armed_durable_io_failpoint())
                    })
                    .join()
                    .expect("the failpoint thread completes")
            });
            prop_assert_eq!(
                observed,
                (Ok(()), overlaid.clone(), Some(failpoint)),
                "CA-24: a durable revert changed its outcome with {:?} armed or reached it",
                failpoint
            );
        }
        prop_assert_eq!(
            &directory_image(receiver.path()),
            &files,
            "CA-24: durable reverts under armed failpoints wrote to the store"
        );
    }

    let reached = publish_on(&receiver.space);
    prop_assert_eq!(
        reached.log,
        soft.log.clone(),
        "the hard checkpoint after a durable revert returned another event log than the soft \
         checkpoint's"
    );
    prop_assert_eq!(
        (read_root(&receiver.slot, &reached.root), published_root(&receiver.slot)),
        (overlaid.clone(), reached.root.clone()),
        "CA-25: the hard checkpoint after a durable revert published other contents than the \
         overlay"
    );
    prop_assert_eq!(
        reached.root.clone(),
        independent_root(case.captured, case.later)?,
        "CA-23 and CA-25: the hard checkpoint after a durable revert returned another root than \
         an independent run that builds the overlay directly"
    );
    let receiving = match transferred {
        Some(receiving) => {
            prop_assert_eq!(
                (
                    published_root(&source.slot),
                    first_poll(source.space.get_root()),
                    directory_image(source.path()),
                ),
                source_image,
                "CA-28: a revert of a transferred soft checkpoint changed the source store"
            );
            let own = publish_on(&source.space);
            prop_assert_eq!(
                (read_root(&source.slot, &own.root), published_root(&source.slot)),
                (overlay(case.captured, 0), own.root.clone()),
                "CA-28: the source did not publish its own journal after the transfer"
            );
            receiving
        }
        None => source,
    };
    let reopened = receiving.reopen();
    prop_assert_eq!(
        (
            first_poll(reopened.space.get_root()),
            published_root(&reopened.slot),
            read_space(&reopened.space),
            read_root(&reopened.slot, &reached.root),
        ),
        (reached.root.clone(), reached.root.clone(), overlaid.clone(), overlaid),
        "CA-25: after a cold reopen the store reads other contents than the hard checkpoint after \
         the revert published"
    );
    Ok(())
}

fn seeded_cases() -> Vec<RevertCase> {
    let receivers = [Receiver::Same, Receiver::Transfer, Receiver::Behind];
    let mut cases = Vec::with_capacity(receivers.len() * 2);
    for receiver in receivers {
        for (captured, later) in [(2, 3), (0, 1)] {
            cases.push(RevertCase {
                captured,
                later,
                receiver,
                failpoints: true,
            });
        }
    }
    cases
}

fn generated_cases() -> impl Strategy<Value = (RevertCase, bool)> {
    (
        0_usize..7,
        1_usize..7,
        prop_oneof![Just(Receiver::Same), Just(Receiver::Transfer), Just(Receiver::Behind)],
        any::<bool>(),
    )
        .prop_map(|(captured, later, receiver, replays)| {
            (
                RevertCase {
                    captured,
                    later,
                    receiver,
                    failpoints: false,
                },
                replays,
            )
        })
}

#[test]
fn durable_reverts_restore_captured_records_over_the_receiving_history() {
    for case in seeded_cases() {
        check_revert(case, play_store).expect("a seeded revert of a play space satisfies OG-38");
        check_revert(case, replay_store)
            .expect("a seeded revert of a replay space satisfies OG-38");
    }
    let generated = Cell::new(0_u32);
    prop::test_runner::TestRunner::new(ProptestConfig {
        cases: GENERATED_CASES,
        failure_persistence: None,
        ..ProptestConfig::default()
    })
    .run(&generated_cases(), |(case, replays)| {
        match replays {
            false => check_revert(case, play_store)?,
            true => check_revert(case, replay_store)?,
        }
        generated.set(generated.get() + 1);
        Ok(())
    })
    .expect("generated durable reverts satisfy OG-38");
    assert!(generated.get() >= GENERATED_CASES, "the generated cases did not all run");
}
