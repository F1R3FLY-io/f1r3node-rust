use std::cell::{Cell, RefCell};
use std::future::{Future, poll_fn};
use std::rc::Rc;
use std::sync::{Arc, mpsc};
use std::task::Poll;

use proptest::prelude::*;

use super::durable_replay_checkpoint::{DurablePair, recurring_trace};
use super::durable_rspace_authority::Profile;
use super::durable_rspace_checkpoint::{
    Contents, Observed, Operation, OwnerExit, Receive, admit, consume, durable_authority,
    exit_taken, expected, finish_under_the_gate_watchdog, first_poll, generated_traces,
    hard_checkpoint, matcher, observe, observe_root, open_view, owner_slot, perform, produce,
    published_root, seeded_traces,
};
use super::durable_rspace_reset::{
    ABSENT_DIGEST, LEASE_COUNTER_OVERFLOW, Retained, generation_leases, hash_of, is_unknown_root,
};
use super::owner_cross_base_checkpoint::{DIRECTORY_FAILPOINTS, directory_image};
use super::support::trial_scratch;
use crate::rspace::errors::{HistoryError, RSpaceError, RootError};
use crate::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use crate::rspace::history::instances::radix_history::RadixHistory;
use crate::rspace::persistence::durable::journal_owner_hooks::{self, JournalOwnerHookPoint};
use crate::rspace::persistence::durable::{
    DurableIoFailpointV1, arm_durable_io_failpoint, armed_durable_io_failpoint,
};
use crate::rspace::persistence::{CanonicalDagNode, DurableStateRootV1};
use crate::rspace::replay_rspace::ReplayRSpace;
use crate::rspace::reporting_rspace::{ReportingEvent, ReportingRspace};
use crate::rspace::rspace::{RSpace, RSpaceStore};
use crate::rspace::rspace_interface::ISpace;
use crate::rspace::state::rspace_state_authority::DurableOwnerSlotV1;
use crate::rspace::trace::Log;
use crate::rspace::trace::event::Event;

type Space = RSpace<String, String, String, String>;
type Replay = ReplayRSpace<String, String, String, String>;
type Reporting = ReportingRspace<String, String, String, String>;
type Slot = Arc<DurableOwnerSlotV1<Profile>>;
type ReplayImage = (Blake2b256Hash, Observed, bool, Vec<String>);
type ReplayOutcome = (Result<(), RSpaceError>, ReplayImage);

const INSTALLED_CHANNEL: &str = "r";
const INSTALLED_PATTERN: &str = "replay-installed-pattern";
const INSTALLED_BODY: &str = "replay-installed";
const OVERTAKING_CHANNEL: &str = "overtaking";
const OVERTAKING_VALUE: &str = "published after the trace";
const GENERATED_TRACES: u32 = 24;

struct PlayedSegment {
    start: Retained,
    log: Log,
    admitted: Vec<(Operation, Option<Receive>)>,
    left_out: u32,
    end: Retained,
}

#[derive(Clone, Copy, Debug)]
enum RefusedOperation {
    Reset,
    RigAndReset,
    Clear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OwnerMemo {
    Kept,
    Disabled,
}

#[derive(Clone, Copy, Debug, Default)]
struct SupersededStartCoverage {
    traces: u32,
    segments: u32,
    segments_from_a_superseded_start_root: u32,
    segments_from_a_recurring_start_root: u32,
    segments_replayed_out_of_order: u32,
    replayed_comms: u32,
    memo_answers: u32,
    publications_from_a_superseded_start_root: u32,
    other_exits: u32,
}

impl SupersededStartCoverage {
    fn merge(&mut self, other: Self) {
        self.traces += other.traces;
        self.segments += other.segments;
        self.segments_from_a_superseded_start_root += other.segments_from_a_superseded_start_root;
        self.segments_from_a_recurring_start_root += other.segments_from_a_recurring_start_root;
        self.segments_replayed_out_of_order += other.segments_replayed_out_of_order;
        self.replayed_comms += other.replayed_comms;
        self.memo_answers += other.memo_answers;
        self.publications_from_a_superseded_start_root +=
            other.publications_from_a_superseded_start_root;
        self.other_exits += other.other_exits;
    }
}

#[derive(Debug, PartialEq)]
enum RacedRig {
    WaitedForTheGate,
    RanDuringTheInstallation,
}

fn first_journal() -> [Operation; 3] {
    [produce("a", "v0"), produce("b", "v1"), consume(&["b", "c"], &["v0", "v1"], "k0")]
}

fn second_journal() -> [Operation; 3] {
    [produce("c", "v1"), consume(&["a"], &["v0"], "k1"), produce("b", "v0")]
}

fn third_journal() -> [Operation; 1] { [produce("a", "v1")] }

fn comms_in(log: &Log) -> usize {
    log.iter()
        .filter(|event| matches!(event, Event::Comm(_)))
        .count()
}

fn play_segment(
    play: &Space,
    contents: &mut Contents,
    operations: &[Operation],
) -> Result<PlayedSegment, TestCaseError> {
    let start = Retained {
        root: first_poll(play.get_root()),
        contents: contents.clone(),
    };
    let segment = admit(contents, operations);
    for &(operation, fired) in &segment.admitted {
        prop_assert_eq!(
            perform(play, operation),
            fired,
            "the play of {:?} had another effect than the model",
            operation
        );
    }
    let checkpoint = hard_checkpoint(play);
    Ok(PlayedSegment {
        start,
        log: checkpoint.log,
        admitted: segment.admitted,
        left_out: segment.left_out,
        end: Retained {
            root: checkpoint.root,
            contents: contents.clone(),
        },
    })
}

fn play_fixed_segment(
    play: &Space,
    contents: &mut Contents,
    operations: &[Operation],
) -> PlayedSegment {
    let segment = play_segment(play, contents, operations)
        .expect("the play of a fixed segment has the model's effects");
    assert_eq!(segment.left_out, 0, "the operations of a fixed segment are admissible");
    segment
}

pub(super) fn observe_space<S: ISpace<String, String, String, String>>(space: &S) -> Observed {
    observe(
        |key| first_poll(space.get_data(key)),
        |key| first_poll(space.get_waiting_continuations(key.to_vec())),
        |key| first_poll(space.get_joins(key.clone())),
    )
}

fn install_a_continuation(replay: &Replay) {
    assert_eq!(
        first_poll(replay.install(
            vec![INSTALLED_CHANNEL.to_owned()],
            vec![INSTALLED_PATTERN.to_owned()],
            INSTALLED_BODY.to_owned(),
        )),
        Ok(None),
        "a continuation is installed on a channel without data"
    );
}

fn holds_the_installed_continuation(replay: &Replay) -> bool {
    first_poll(replay.get_waiting_continuations(vec![INSTALLED_CHANNEL.to_owned()]))
        .iter()
        .any(|stored| stored.persist && stored.continuation.as_str() == INSTALLED_BODY)
}

fn replay_data_image(replay: &Replay) -> Vec<String> {
    let replay_data = replay
        .replay_data
        .lock()
        .expect("the replay data lock is not poisoned");
    let mut image = Vec::with_capacity(replay_data.map.len());
    for binding in replay_data.map.iter() {
        let mut comms = binding.value().iter().collect::<Vec<_>>();
        comms.sort_unstable();
        image.push(format!("{:?} -> {comms:?}", binding.key()));
    }
    image.sort_unstable();
    image
}

fn rigged_image(replay: &Replay, log: &Log) -> Vec<String> {
    assert_eq!(
        first_poll(replay.rig(log.clone())),
        Ok(()),
        "a durable replay space takes an event log"
    );
    replay_data_image(replay)
}

fn replay_image(replay: &Replay) -> ReplayImage {
    (
        first_poll(replay.get_root()),
        observe_space(replay),
        holds_the_installed_continuation(replay),
        replay_data_image(replay),
    )
}

fn outcome_of(replay: &Replay, result: Result<(), RSpaceError>) -> ReplayOutcome {
    (result, replay_image(replay))
}

fn reached(target: &Retained, replay_data: &[String]) -> ReplayOutcome {
    (Ok(()), (target.root.clone(), expected(&target.contents), true, replay_data.to_vec()))
}

fn unknown_roots(slot: &Slot, retained: &Blake2b256Hash) -> [(&'static str, Blake2b256Hash); 5] {
    let foreign_root = {
        let foreign = DurablePair::open("durable-replay-reset-foreign-");
        let mut foreign_contents = Contents::default();
        play_fixed_segment(&foreign.play, &mut foreign_contents, &[produce("c", "v1"); 3])
            .end
            .root
    };
    let retained_data_bag = slot
        .published_core()
        .read_handle(Some(
            DurableStateRootV1::try_from(retained)
                .expect("a checkpoint root is a durable state root"),
        ))
        .expect("the store retains the state of a returned root")
        .0
        .roots()
        .data_bag
        .digest();
    [
        ("a digest absent from the store", Blake2b256Hash::from_bytes(ABSENT_DIGEST.to_vec())),
        ("the legacy empty root", RadixHistory::empty_root_node_hash()),
        ("another store's published state root", foreign_root),
        ("the shared empty trie node", hash_of(CanonicalDagNode::empty().object_ref().digest())),
        ("a retained state's data-bag node", hash_of(retained_data_bag)),
    ]
}

fn replay_resets_clears_and_rigs_reach_each_retained_state(
    pair: &DurablePair,
    played: &[PlayedSegment; 3],
    genesis: &Retained,
) {
    let replay = &pair.replay;
    let [first, second, third] = played;
    install_a_continuation(replay);
    let registry = generation_leases(&pair.slot).0;
    let leases = registry.active_lease_count_for_test();
    assert_eq!(
        perform(replay, produce("a", "v1")),
        None,
        "a replay space without replay data stores a datum"
    );
    for target in [&first.end, &second.end, genesis, &third.end, &second.end, &first.end] {
        assert_eq!(
            outcome_of(replay, first_poll(replay.reset(&target.root))),
            reached(target, &[]),
            "after a reset to a retained root the replay space names that root, reads that \
             state's contents and keeps its installed continuation and its replay data"
        );
        assert_eq!(
            observe_root(&pair.slot, &target.root),
            expected(&target.contents),
            "the store retains other contents under a root than its checkpoint published"
        );
    }
    assert_eq!(
        rigged_image(replay, &second.log).len(),
        3,
        "the second segment's log binds the consume of one COMM and the two produces of the other"
    );
    for segment in played {
        let rigged = rigged_image(replay, &segment.log);
        assert_eq!(
            outcome_of(
                replay,
                first_poll(replay.rig_and_reset(segment.start.root.clone(), segment.log.clone())),
            ),
            reached(&segment.start, &rigged),
            "after rig_and_reset to a retained root the replay space names that root, reads that \
             state's contents, keeps its installed continuation and holds the replay data of the \
             log"
        );
    }
    assert_eq!(
        outcome_of(replay, first_poll(replay.rig_and_reset(third.end.root.clone(), Log::new()))),
        reached(&third.end, &[]),
        "after rig_and_reset with an empty log the replay space holds no replay data"
    );
    assert!(!rigged_image(replay, &second.log).is_empty());
    assert_eq!(
        outcome_of(replay, first_poll(replay.clear())),
        reached(genesis, &[]),
        "after a clear the durable replay space names the store genesis, reads no datum, \
         continuation or join, keeps its installed continuation and holds no replay data"
    );
    assert_eq!(
        registry.active_lease_count_for_test(),
        leases,
        "replay resets, rigs and a clear left the replay space with another number of generation \
         leases"
    );
    let files = directory_image(pair.path());
    let current = published_root(&pair.slot);
    let unpublished = first_poll(replay.create_checkpoint())
        .expect("a cleared durable replay space takes a hard checkpoint");
    assert_eq!(
        (
            unpublished.root,
            unpublished.log.len(),
            published_root(&pair.slot),
            directory_image(pair.path()) == files,
        ),
        (genesis.root.clone(), 0, current, true),
        "a replay checkpoint with no operation after a clear returns the store-genesis root, \
         writes nothing and leaves the published state"
    );
}

fn a_replay_reset_clear_or_rig_that_does_not_succeed_changes_nothing(
    pair: &DurablePair,
    played: &[PlayedSegment; 3],
) {
    let replay = &pair.replay;
    let [first, second, third] = played;
    assert_eq!(
        first_poll(replay.rig_and_reset(second.start.root.clone(), second.log.clone())),
        Ok(()),
        "the replay space starts the second segment at its start root"
    );
    let (opening, opening_fired) = second.admitted[0];
    assert_eq!(
        perform(replay, opening),
        opening_fired,
        "the replay of the second segment's first operation had another effect than the play"
    );
    let image = replay_image(replay);
    let files = directory_image(pair.path());
    let current = published_root(&pair.slot);
    let unchanged = |case: &str| {
        assert_eq!(
            replay_image(replay),
            image,
            "{case} changed the replay space's root, reads, installed continuation or replay data"
        );
        assert_eq!(directory_image(pair.path()), files, "{case} changed a file of the store");
        assert_eq!(published_root(&pair.slot), current, "{case} moved the store's current state");
    };
    unchanged("the preparation of the replay space");

    for (label, root) in &unknown_roots(&pair.slot, &first.end.root) {
        let reset = first_poll(replay.reset(root));
        let rigged = first_poll(replay.rig_and_reset(root.clone(), third.log.clone()));
        assert!(
            is_unknown_root(&reset) && is_unknown_root(&rigged),
            "{label} must be refused with UnknownRootError: {reset:?} {rigged:?}"
        );
    }
    let malformed_roots =
        [Vec::new(), vec![0x5A; 31], vec![0x5A; 33]].map(Blake2b256Hash::from_bytes);
    for root in &malformed_roots {
        let reset = first_poll(replay.reset(root));
        let rigged = first_poll(replay.rig_and_reset(root.clone(), third.log.clone()));
        assert!(
            [&reset, &rigged].into_iter().all(|refusal| matches!(
                refusal,
                Err(RSpaceError::HistoryError(HistoryError::RootError(
                    RootError::InvalidRootHash(_)
                )))
            )),
            "a hash of {} bytes must be refused as an invalid root: {reset:?} {rigged:?}",
            root.0.len()
        );
    }
    unchanged("a refused root");

    let registry = generation_leases(&pair.slot).0;
    let leases = registry.active_lease_count_for_test();
    for operation in
        [RefusedOperation::Reset, RefusedOperation::RigAndReset, RefusedOperation::Clear]
    {
        let counter = registry.replace_lease_counter_for_test(u64::MAX - 1);
        let refusal = match operation {
            RefusedOperation::Reset => first_poll(replay.reset(&third.start.root)),
            RefusedOperation::RigAndReset => {
                first_poll(replay.rig_and_reset(third.start.root.clone(), third.log.clone()))
            }
            RefusedOperation::Clear => first_poll(replay.clear()),
        };
        let granted_last = registry.replace_lease_counter_for_test(counter);
        assert_eq!(
            (refusal, granted_last),
            (
                Err(RSpaceError::HistoryError(HistoryError::RootError(RootError::KvStoreError(
                    LEASE_COUNTER_OVERFLOW.to_owned()
                )))),
                u64::MAX,
            ),
            "{operation:?}: the repository's read handle takes the last lease, so the target \
             resolved, and the store's read handle is refused by the lease counter"
        );
    }
    assert_eq!(
        registry.active_lease_count_for_test(),
        leases,
        "a replay reset, rig or clear whose store was not built kept a generation lease"
    );
    unchanged("a replay reset, rig or clear whose store was not built");

    for &(operation, fired) in &second.admitted[1..] {
        assert_eq!(
            perform(replay, operation),
            fired,
            "after refused resets, rigs and clears the replay of {operation:?} had another effect \
             than the play"
        );
    }
    assert_eq!(
        first_poll(replay.check_replay_data()),
        Ok(()),
        "after refused resets, rigs and clears the replay left a COMM of its log unused"
    );
    let checkpoint = first_poll(replay.create_checkpoint())
        .expect("the replay space takes the hard checkpoint of its segment");
    assert_eq!(
        (checkpoint.root, observe_space(replay)),
        (second.end.root.clone(), expected(&second.end.contents)),
        "after refused resets, rigs and clears the replay space did not return the play's root of \
         its segment"
    );
}

fn replay_steps(
    replay: &Replay,
    steps: &[(&Retained, &Log)],
    unknown: &Blake2b256Hash,
) -> Vec<ReplayOutcome> {
    let mut outcomes = Vec::with_capacity(2 * steps.len() + 3);
    for (target, log) in steps {
        outcomes.push(outcome_of(
            replay,
            first_poll(replay.rig_and_reset(target.root.clone(), Log::clone(log))),
        ));
        outcomes.push(outcome_of(replay, first_poll(replay.reset(&target.root))));
    }
    outcomes
        .push(outcome_of(replay, first_poll(replay.rig_and_reset(unknown.clone(), Log::new()))));
    outcomes.push(outcome_of(replay, first_poll(replay.reset(unknown))));
    outcomes.push(outcome_of(replay, first_poll(replay.clear())));
    outcomes
}

fn replay_resets_clears_and_rigs_write_and_sync_nothing(
    pair: &DurablePair,
    played: &[PlayedSegment; 3],
    genesis: &Retained,
) {
    let replay = &pair.replay;
    let [first, second, third] = played;
    let empty_log = Log::new();
    let steps = [
        (genesis, &first.log),
        (&first.end, &second.log),
        (&second.end, &third.log),
        (&third.end, &empty_log),
    ];
    let images = steps.map(|(_, log)| rigged_image(replay, log));
    let unknown = Blake2b256Hash::from_bytes(ABSENT_DIGEST.to_vec());
    let files = directory_image(pair.path());
    let current = published_root(&pair.slot);
    let baseline = replay_steps(replay, &steps, &unknown);
    let refused = &baseline[2 * steps.len()..2 * steps.len() + 2];
    assert!(
        refused.iter().all(|(result, _)| is_unknown_root(result)),
        "the sequence includes refused roots: {refused:?}"
    );
    let mut modelled = Vec::with_capacity(baseline.len());
    for ((target, _), image) in steps.iter().zip(&images) {
        modelled.push(reached(target, image));
        modelled.push(reached(target, image));
    }
    for (result, _) in refused {
        modelled.push((
            result.clone(),
            (third.end.root.clone(), expected(&third.end.contents), true, Vec::new()),
        ));
    }
    modelled.push(reached(genesis, &[]));
    assert_eq!(
        baseline, modelled,
        "each rig_and_reset and reset reads the state of its target with the replay data of its \
         log, a refused one reads the state before it, and a clear reads the empty state"
    );

    let mut observations = Vec::with_capacity(DIRECTORY_FAILPOINTS.len());
    for failpoint in DIRECTORY_FAILPOINTS {
        observations.push(std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    arm_durable_io_failpoint(failpoint);
                    let outcomes = replay_steps(replay, &steps, &unknown);
                    (failpoint, outcomes, armed_durable_io_failpoint())
                })
                .join()
                .expect("the failpoint thread completes")
        }));
    }
    for (failpoint, outcomes, still_armed) in &observations {
        assert_eq!(
            outcomes, &baseline,
            "a replay reset, rig or clear changed its outcome with {failpoint:?} armed"
        );
        assert_eq!(
            *still_armed,
            Some(*failpoint),
            "a replay reset, rig or clear reached the {failpoint:?} failpoint and cleared it"
        );
    }
    assert_eq!(
        (directory_image(pair.path()) == files, published_root(&pair.slot)),
        (true, current.clone()),
        "replay resets, rigs and clears changed the store directory or moved the store's current \
         state"
    );

    first_poll(replay.reset(&current)).expect("the replay space resets to the published state");
    assert_eq!(
        perform(replay, produce("c", "v0")),
        None,
        "a replay space without replay data stores a datum"
    );
    let (refusal, cleared) = std::thread::scope(|scope| {
        scope
            .spawn(|| {
                arm_durable_io_failpoint(DurableIoFailpointV1::PhysicalWrite);
                let refusal = first_poll(replay.create_checkpoint())
                    .err()
                    .map(|error| format!("{error:?}"));
                (refusal, armed_durable_io_failpoint().is_none())
            })
            .join()
            .expect("the liveness control thread completes")
    });
    assert!(
        cleared &&
            refusal.as_deref().is_some_and(
                |text| text.contains("injected durable I/O failure at PhysicalWrite")
            ),
        "a publishing replay checkpoint in a failpoint thread trips and clears PhysicalWrite: \
         {refusal:?} {cleared}"
    );
}

#[test]
fn a_replay_reset_clear_and_rig_reach_each_retained_state_and_write_nothing() {
    let pair = DurablePair::open("durable-replay-reset-retained-");
    let genesis = Retained {
        root: Blake2b256Hash::from(DurableStateRootV1::store_genesis::<Profile>()),
        contents: Contents::default(),
    };
    assert_eq!(
        (published_root(&pair.slot), first_poll(pair.replay.get_root())),
        (genesis.root.clone(), genesis.root.clone()),
        "a new durable pair starts at the store genesis"
    );
    let mut contents = Contents::default();
    let played = [
        play_fixed_segment(&pair.play, &mut contents, &first_journal()),
        play_fixed_segment(&pair.play, &mut contents, &second_journal()),
        play_fixed_segment(&pair.play, &mut contents, &third_journal()),
    ];
    let roots = [&genesis.root, &played[0].end.root, &played[1].end.root, &played[2].end.root];
    assert!(
        roots
            .iter()
            .enumerate()
            .all(|(position, root)| !roots[position + 1..].contains(root)),
        "the store genesis and the three published states have distinct roots"
    );
    assert_eq!(
        (comms_in(&played[0].log), comms_in(&played[1].log), comms_in(&played[2].log)),
        (0, 2, 0),
        "only the second segment fires COMMs: one by a consume and one by a produce"
    );
    replay_resets_clears_and_rigs_reach_each_retained_state(&pair, &played, &genesis);
    a_replay_reset_clear_or_rig_that_does_not_succeed_changes_nothing(&pair, &played);
    replay_resets_clears_and_rigs_write_and_sync_nothing(&pair, &played, &genesis);
}

fn overtake(pair: &DurablePair, played: &[PlayedSegment]) -> Result<(), TestCaseError> {
    let fired = first_poll(pair.play.produce(
        OVERTAKING_CHANNEL.to_owned(),
        OVERTAKING_VALUE.to_owned(),
        false,
    ))
    .expect("a produce on a durable store succeeds");
    prop_assert!(fired.is_none(), "the datum of the overtaking play space fired a COMM");
    let overtaking = hard_checkpoint(&pair.play).root;
    prop_assert!(
        played
            .iter()
            .all(|segment| segment.start.root != overtaking && segment.end.root != overtaking),
        "the overtaking publication returned a root of the trace"
    );
    prop_assert_eq!(
        published_root(&pair.slot),
        overtaking,
        "the overtaking publication is not the store's current state"
    );
    Ok(())
}

fn replay_from_superseded_start_roots(
    trace: &[Vec<Operation>],
    memo: OwnerMemo,
) -> Result<SupersededStartCoverage, TestCaseError> {
    let pair = DurablePair::open("durable-replay-reset-superseded-");
    match memo {
        OwnerMemo::Kept => {}
        OwnerMemo::Disabled => pair
            .slot
            .owner()
            .try_lock()
            .expect("the owner mutex is free before the play")
            .disable_transition_memo_for_test(),
    }
    let mut contents = Contents::default();
    let mut played = Vec::with_capacity(trace.len());
    for operations in trace {
        played.push(play_segment(&pair.play, &mut contents, operations)?);
    }
    overtake(&pair, &played)?;
    let mut coverage = SupersededStartCoverage {
        traces: 1,
        ..SupersededStartCoverage::default()
    };
    let mut previous_root = first_poll(pair.replay.get_root());
    for segment in played.iter().rev() {
        let current = published_root(&pair.slot);
        prop_assert_eq!(
            first_poll(
                pair.replay
                    .rig_and_reset(segment.start.root.clone(), segment.log.clone())
            ),
            Ok(()),
            "a durable replay space did not rig the log and reset to a retained start root"
        );
        prop_assert_eq!(
            (first_poll(pair.replay.get_root()), observe_space(&pair.replay)),
            (segment.start.root.clone(), expected(&segment.start.contents)),
            "after rig_and_reset the replay space does not read the state of its start root"
        );
        for &(operation, fired) in &segment.admitted {
            prop_assert_eq!(
                perform(&pair.replay, operation),
                fired,
                "the replay of {:?} from a superseded start root had another effect than the play",
                operation
            );
        }
        prop_assert_eq!(
            first_poll(pair.replay.check_replay_data()),
            Ok(()),
            "the replay left a COMM of the event log unused"
        );
        let checkpoint = first_poll(pair.replay.create_checkpoint())
            .expect("a replay that used every COMM of its log takes its hard checkpoint");
        let published = published_root(&pair.slot);
        prop_assert_eq!(
            &checkpoint.root,
            &segment.end.root,
            "a replay rigged and reset to a superseded start root returned another root than the \
             play"
        );
        prop_assert_eq!(
            observe_root(&pair.slot, &checkpoint.root),
            expected(&segment.end.contents),
            "the contents at the root that the replay returned differ from the model"
        );
        prop_assert_eq!(
            observe_space(&pair.replay),
            expected(&segment.end.contents),
            "the contents of the replay space after its hard checkpoint differ from the model"
        );
        coverage.segments += 1;
        coverage.segments_from_a_superseded_start_root += u32::from(segment.start.root != current);
        coverage.segments_from_a_recurring_start_root += u32::from(
            played
                .iter()
                .filter(|other| other.start.root == segment.start.root)
                .count() >
                1,
        );
        coverage.segments_replayed_out_of_order += u32::from(segment.start.root != previous_root);
        coverage.replayed_comms +=
            u32::try_from(comms_in(&segment.log)).expect("the COMMs of a segment fit u32");
        match exit_taken(&segment.start.root, &current, &checkpoint.root, &published) {
            Some(OwnerExit::CrossBaseMemoHit) => coverage.memo_answers += 1,
            Some(OwnerExit::CrossBasePublication) => {
                coverage.publications_from_a_superseded_start_root += 1
            }
            _ => coverage.other_exits += 1,
        }
        previous_root = checkpoint.root;
    }
    Ok(coverage)
}

#[test]
fn a_rig_and_reset_to_a_superseded_start_root_replays_to_the_plays_root() {
    let mut memoised = SupersededStartCoverage::default();
    let mut walked = SupersededStartCoverage::default();
    for trace in seeded_traces() {
        memoised.merge(
            replay_from_superseded_start_roots(&trace, OwnerMemo::Kept)
                .expect("a seeded trace satisfies OG-45 with the owner's memo"),
        );
        walked.merge(
            replay_from_superseded_start_roots(&trace, OwnerMemo::Disabled)
                .expect("a seeded trace satisfies OG-45 without the owner's memo"),
        );
    }
    println!("durable replay from superseded start roots, seeded traces, memo kept: {memoised:?}");
    println!(
        "durable replay from superseded start roots, seeded traces, memo disabled: {walked:?}"
    );
    for seeded in [memoised, walked] {
        assert_eq!(
            seeded.segments_from_a_superseded_start_root, seeded.segments,
            "a seeded segment was replayed from the store's current state: {seeded:?}"
        );
        assert!(
            seeded.segments_replayed_out_of_order > 0 && seeded.replayed_comms > 0,
            "the seeded traces replayed no segment out of order or no COMM: {seeded:?}"
        );
    }
    assert!(
        memoised.memo_answers > 0,
        "with the owner's memo no seeded replay checkpoint was answered from the memo: \
         {memoised:?}"
    );
    assert!(
        walked.memo_answers == 0 && walked.publications_from_a_superseded_start_root > 0,
        "without the owner's memo no seeded replay checkpoint published from its superseded start \
         root: {walked:?}"
    );

    let mut recurring = SupersededStartCoverage::default();
    for memo in [OwnerMemo::Kept, OwnerMemo::Disabled] {
        recurring.merge(
            replay_from_superseded_start_roots(&recurring_trace(), memo)
                .expect("the recurring trace satisfies OG-45"),
        );
    }
    println!("durable replay from superseded start roots, recurring trace: {recurring:?}");
    assert!(
        recurring.segments_from_a_recurring_start_root > 0,
        "the recurring trace never replayed a segment from a start root that recurs: {recurring:?}"
    );

    let generated = Cell::new(SupersededStartCoverage::default());
    prop::test_runner::TestRunner::new(ProptestConfig {
        cases: GENERATED_TRACES,
        source_file: Some(file!()),
        ..ProptestConfig::default()
    })
    .run(&generated_traces(), |trace| {
        let mut total = generated.get();
        for memo in [OwnerMemo::Kept, OwnerMemo::Disabled] {
            total.merge(replay_from_superseded_start_roots(&trace, memo)?);
        }
        generated.set(total);
        Ok(())
    })
    .expect("generated traces satisfy OG-45");
    assert!(generated.get().traces >= 2 * GENERATED_TRACES);
    println!("durable replay from superseded start roots, generated traces: {:?}", generated.get());
}

#[test]
fn reporting_rspace_create_gives_a_durable_replay_that_rigs_resets_and_reports() {
    let scratch = trial_scratch("durable-replay-reset-reporting-");
    let authority = durable_authority(scratch.path());
    let play = open_view(&authority);
    let slot = owner_slot(&authority);
    let mut contents = Contents::default();
    play_fixed_segment(&play, &mut contents, &first_journal());
    let second = play_fixed_segment(&play, &mut contents, &second_journal());
    play_fixed_segment(&play, &mut contents, &third_journal());
    let reporting = Reporting::create(RSpaceStore::new(Arc::clone(&authority)), matcher())
        .expect("ReportingRspace::create opens a reporting space of the durable store");
    assert_ne!(
        second.start.root,
        published_root(&slot),
        "the start root of the replayed segment is superseded"
    );
    first_poll(reporting.rig_and_reset(second.start.root.clone(), second.log.clone())).expect(
        "a durable reporting space of ReportingRspace::create rigs the log and resets to its \
         start root",
    );
    assert_eq!(
        (first_poll(reporting.get_root()), observe_space(&reporting)),
        (second.start.root.clone(), expected(&second.start.contents)),
        "after rig_and_reset the durable reporting space does not read the state of its start root"
    );
    for &(operation, fired) in &second.admitted {
        assert_eq!(
            perform(&reporting, operation),
            fired,
            "the reporting replay of {operation:?} had another effect than the play"
        );
    }
    assert_eq!(
        first_poll(reporting.check_replay_data()),
        Ok(()),
        "the reporting replay left a COMM of the play's log unused"
    );
    let report = reporting
        .get_report()
        .expect("a reporting space returns its report");
    let reported_comms = report
        .iter()
        .flatten()
        .filter(|event| matches!(event, ReportingEvent::ReportingComm(_)))
        .count();
    assert_eq!(
        (reported_comms, report.len()),
        (comms_in(&second.log), 1),
        "the report of the replayed segment holds one soft report with one COMM event per COMM of \
         the play's log"
    );
    let checkpoint = first_poll(reporting.create_checkpoint())
        .expect("the durable reporting space takes its hard checkpoint");
    assert_eq!(
        (checkpoint.root.clone(), observe_root(&slot, &checkpoint.root)),
        (second.end.root.clone(), expected(&second.end.contents)),
        "the hard checkpoint of a durable reporting space did not return the play's root"
    );
}

async fn a_rig_races_the_installation_of_a_replay_checkpoint() {
    let pair = DurablePair::open("durable-replay-reset-raced-rig-");
    let mut contents = Contents::default();
    play_fixed_segment(&pair.play, &mut contents, &first_journal());
    let second = play_fixed_segment(&pair.play, &mut contents, &second_journal());
    let base = first_poll(pair.replay.get_root());
    let race = Rc::new(RefCell::new(None));
    let hook = journal_owner_hooks::arm(JournalOwnerHookPoint::BeforeViewInstallation, {
        let racing_replay = pair.replay.clone();
        let log = second.log.clone();
        let race = Rc::clone(&race);
        move || {
            let (first_poll_sender, first_poll_receiver) = mpsc::channel();
            let finished = tokio::spawn(async move {
                let mut operation =
                    Box::pin(tokio::task::unconstrained(
                        async move { racing_replay.rig(log).await },
                    ));
                let first = poll_fn(|context| Poll::Ready(operation.as_mut().poll(context))).await;
                first_poll_sender
                    .send(first.is_pending())
                    .expect("the checkpoint thread awaits the first poll of the raced rig");
                match first {
                    Poll::Ready(rigged) => rigged,
                    Poll::Pending => operation.await,
                }
            });
            let raced = match first_poll_receiver
                .recv()
                .expect("a worker polls the raced rig once")
            {
                true => RacedRig::WaitedForTheGate,
                false => RacedRig::RanDuringTheInstallation,
            };
            race.replace(Some((raced, finished)));
        }
    });
    let checkpoint = pair
        .replay
        .create_checkpoint()
        .await
        .expect("the raced replay checkpoint returns the answer of the owner");
    drop(hook);
    let (raced, finished) = race
        .borrow_mut()
        .take()
        .expect("the replay checkpoint passes the installation hook");
    let rigged = finished.await.expect("the worker finishes the raced rig");
    let raced_replay_data = replay_data_image(&pair.replay);
    let rigged_again = rigged_image(&pair.replay, &second.log);
    assert_eq!(
        (raced, rigged, checkpoint.root, raced_replay_data == rigged_again, rigged_again.len()),
        (RacedRig::WaitedForTheGate, Ok(()), base, true, 3),
        "a durable rig that arrives while a replay checkpoint installs the owner's answer must \
         wait for the view gate and then load the whole log"
    );
}

#[test]
fn a_durable_rig_waits_for_a_replay_checkpoint_installation() {
    finish_under_the_gate_watchdog(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .build()
            .expect("build a two-worker runtime")
            .block_on(a_rig_races_the_installation_of_a_replay_checkpoint());
    });
}
