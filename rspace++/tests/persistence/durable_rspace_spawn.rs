use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::task::{Context, Waker};
use std::time::Duration;

use tokio::sync::RwLock;

use super::durable_replay_checkpoint::{DurablePair, store_without_replay_data};
use super::durable_replay_reset::observe_space;
use super::durable_rspace_authority::Profile;
use super::durable_rspace_checkpoint::{
    Contents, DurableStore, Observed, Operation, admit, consume, durable_authority, expected,
    first_poll, hard_checkpoint, matcher, observe_root, observe_view, open_view, owner_slot,
    perform, produce, published_root, run, single_view_roots,
};
use super::durable_rspace_reset::{LEASE_COUNTER_OVERFLOW, Retained, generation_leases, publish};
use super::owner_cross_base_checkpoint::{DIRECTORY_FAILPOINTS, directory_image};
use super::support::trial_scratch;
use crate::rspace::errors::{HistoryError, HistoryRepositoryError, RSpaceError, RootError};
use crate::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use crate::rspace::hot_store::HotStore;
use crate::rspace::persistence::durable::journal_owner_hooks::{self, JournalOwnerHookPoint};
use crate::rspace::persistence::durable::{
    DurableAdmissionErrorV1, DurableIoError, DurableIoFailpointV1, DurableRSpaceTransactionError,
    DurableStartupErrorV1, ViewAttachmentRefusalV1, arm_durable_io_failpoint,
    armed_durable_io_failpoint,
};
use crate::rspace::replay_rspace::ReplayRSpace;
use crate::rspace::rspace::{RSpace, RSpaceStore};
use crate::rspace::rspace_interface::ISpace;
use crate::rspace::state::rspace_state_authority::{
    DurableBackendErrorV1, DurableOwnerSlotV1, DurableViewOwnerV1, DurableViewV1,
    RSpaceStateAuthority,
};

type Space = RSpace<String, String, String, String>;
type Replay = ReplayRSpace<String, String, String, String>;
type Slot = Arc<DurableOwnerSlotV1<Profile>>;
type Owner = Arc<dyn DurableViewOwnerV1<String, String, String, String>>;
type View = DurableViewV1<String, String, String, String>;
type ParkedCheckpoint = Pin<Box<dyn Future<Output = Result<Blake2b256Hash, RSpaceError>>>>;
type SpawnedImage = (Blake2b256Hash, Observed);

const CLOSED_OWNER: &str = "the durable owner refused the view checkpoint: Closed";
const CHECKPOINT_WATCHDOG: &str =
    "the hard checkpoints of two spawned views did not complete within 30 s";
const SPAWN_WATCHDOG: &str =
    "a durable spawn while another task holds the owner mutex did not complete within 30 s";

fn first_journal() -> [Operation; 2] {
    [produce("a", "v0"), consume(&["b", "c"], &["v0", "v1"], "k0")]
}

fn second_journal() -> [Operation; 2] { [produce("c", "v1"), consume(&["a"], &["v0"], "k1")] }

fn play_view(space: &Space) -> &View {
    space
        .durable_view_for_test()
        .expect("a play space of a durable store, created or spawned, holds a durable view")
}

fn replay_view(space: &Replay) -> &View {
    space
        .durable_view_for_test()
        .expect("a replay space of a durable store, created or spawned, holds a durable view")
}

fn shares_the_owner(view: &View, slot: &Slot) -> bool {
    let owner: Owner = slot.clone();
    Arc::ptr_eq(view.owner_for_test(), &owner)
}

fn closed_owner_refusal() -> Option<RSpaceError> {
    Some(RSpaceError::HistoryError(HistoryError::ActionError(CLOSED_OWNER.to_owned())))
}

fn is_refused_by_the_writer_lease(refusal: &HistoryRepositoryError) -> bool {
    let HistoryRepositoryError::DurableBackend(error) = refusal else {
        return false;
    };
    match error.downcast_ref::<DurableBackendErrorV1>() {
        Some(DurableBackendErrorV1::Recovery(refused)) => matches!(
            **refused,
            DurableAdmissionErrorV1::Startup(DurableStartupErrorV1::Io(
                DurableIoError::WriterLockContended { .. }
            ))
        ),
        _ => false,
    }
}

fn finish_within_30_seconds(expired: &'static str, trial: impl FnOnce() + Send + 'static) {
    let (finished_sender, finished_receiver) = mpsc::channel();
    let runtime_thread = std::thread::spawn(move || {
        trial();
        finished_sender
            .send(())
            .expect("the test thread awaits the trial");
    });
    match finished_receiver.recv_timeout(Duration::from_secs(30)) {
        Ok(()) => runtime_thread.join().expect("the runtime thread finishes"),
        Err(RecvTimeoutError::Timeout) => panic!("{expired}"),
        Err(RecvTimeoutError::Disconnected) => match runtime_thread.join() {
            Err(panic) => std::panic::resume_unwind(panic),
            Ok(()) => panic!("the runtime thread ended without reporting the trial"),
        },
    }
}

fn spawned_play_spaces_share_the_owner_and_read_their_base() {
    let store = DurableStore::open("durable-rspace-spawn-shared-");
    let mut published = Contents::default();
    let first = publish(&store.view, &mut published, &first_journal());
    let older = store
        .view
        .spawn()
        .expect("a play space of a durable store spawns");
    assert_eq!(
        play_view(&older).base_for_test(),
        play_view(&store.view).base_for_test(),
        "a spawned play space records another incarnation or base than its source"
    );
    let second = publish(&store.view, &mut published, &second_journal());
    let mut pending = second.contents.clone();
    run(&store.view, &mut pending, &[produce("b", "v1")]);
    let newer = store
        .view
        .spawn()
        .expect("a play space with unpublished operations spawns");
    assert_eq!(
        play_view(&newer).base_for_test(),
        play_view(&store.view).base_for_test(),
        "a play space spawned from a source with unpublished operations records another \
         incarnation or base than its source"
    );
    assert!(
        [&store.view, &older, &newer]
            .into_iter()
            .all(|space| shares_the_owner(play_view(space), &store.slot)),
        "a spawned play space holds another owner than the store's owner slot"
    );
    assert_eq!(
        [&older, &newer].map(|space| (first_poll(space.get_root()), observe_view(space))),
        [
            (first.root.clone(), expected(&first.contents)),
            (second.root.clone(), expected(&second.contents))
        ],
        "a spawned play space names the base of its source and reads that state, without the \
         unpublished operations of its source"
    );
    assert_eq!(
        (first_poll(store.view.get_root()), observe_view(&store.view)),
        (second.root, expected(&pending)),
        "a spawn changed the repository or the reads of its source"
    );
}

async fn two_spawned_views_checkpoint_one_after_the_other(authority: Arc<RSpaceStateAuthority>) {
    let source = open_view(&authority);
    let slot = owner_slot(&authority);
    let shared = first_journal();
    let advance = second_journal();
    let older_journal = [produce("b", "v0"), consume(&["a", "b"], &["v1", "v1"], "k1")];
    let newer_journal = [produce("b", "v0"), produce("a", "v1")];
    let older_successor = single_view_roots(&[&shared, &older_journal])[1].clone();
    let newer_successor = single_view_roots(&[&shared, &advance, &newer_journal])[2].clone();

    let mut contents = Contents::default();
    run(&source, &mut contents, &shared);
    let shared_root = hard_checkpoint(&source).root;
    let older = source
        .spawn()
        .expect("a play space of a durable store spawns");
    let mut older_contents = contents.clone();
    run(&source, &mut contents, &advance);
    let advanced_root = hard_checkpoint(&source).root;
    let newer = source
        .spawn()
        .expect("a play space of a durable store spawns again");
    let mut newer_contents = contents.clone();
    run(&older, &mut older_contents, &older_journal);
    run(&newer, &mut newer_contents, &newer_journal);
    assert_eq!(
        (first_poll(older.get_root()), first_poll(newer.get_root())),
        (shared_root, advanced_root.clone()),
        "the two spawned views do not stand on the two bases of their source"
    );

    let held_at_capture = Rc::new(Cell::new(None));
    let parked: Rc<RefCell<Option<ParkedCheckpoint>>> = Rc::new(RefCell::new(None));
    let hook = journal_owner_hooks::arm(JournalOwnerHookPoint::AfterCapture, {
        let waiting_view = newer.clone();
        let slot = Arc::clone(&slot);
        let held_at_capture = Rc::clone(&held_at_capture);
        let parked = Rc::clone(&parked);
        move || {
            let mut waiting: ParkedCheckpoint = Box::pin(tokio::task::unconstrained(async move {
                waiting_view
                    .create_checkpoint()
                    .await
                    .map(|checkpoint| checkpoint.root)
            }));
            let other_checkpoint_waits = waiting
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending();
            let owner_is_locked = slot.owner().try_lock().is_err();
            held_at_capture.set(Some((other_checkpoint_waits, owner_is_locked)));
            *parked.borrow_mut() = Some(waiting);
        }
    });
    let older_root = older
        .create_checkpoint()
        .await
        .expect("the spawned view at the superseded base publishes")
        .root;
    drop(hook);
    assert_eq!(
        held_at_capture.get(),
        Some((true, true)),
        "while one spawned view publishes, the owner mutex is locked and the hard checkpoint of \
         the other spawned view waits"
    );
    assert_eq!(
        (older_root.clone(), published_root(&slot)),
        (older_successor.clone(), older_successor),
        "the spawned view at the superseded base did not publish the successor of its own base"
    );
    let waiting = parked
        .borrow_mut()
        .take()
        .expect("the capture hook parked the hard checkpoint of the other spawned view");
    let newer_root = waiting
        .await
        .expect("the spawned view that waited for the owner mutex publishes");
    assert_eq!(
        (newer_root.clone(), published_root(&slot)),
        (newer_successor.clone(), newer_successor),
        "the spawned view that waited did not publish the successor of its own base"
    );
    assert!(
        slot.owner().try_lock().is_ok(),
        "a hard checkpoint of a spawned view kept the owner mutex"
    );
    assert_eq!(
        (
            observe_root(&slot, &older_root),
            observe_view(&older),
            observe_root(&slot, &newer_root),
            observe_view(&newer),
        ),
        (
            expected(&older_contents),
            expected(&older_contents),
            expected(&newer_contents),
            expected(&newer_contents),
        ),
        "a spawned view or the state that it published holds other contents than its base and its \
         journal"
    );
    assert_eq!(
        (first_poll(source.get_root()), observe_view(&source)),
        (advanced_root, expected(&contents)),
        "the hard checkpoints of the spawned views changed their source"
    );
}

fn a_spawned_space_alone_keeps_the_owner_slot() {
    let scratch = trial_scratch("durable-rspace-spawn-slot-");
    let authority = durable_authority(scratch.path());
    let source = open_view(&authority);
    let mut contents = Contents::default();
    run(&source, &mut contents, &[produce("a", "v0")]);
    let first_root = hard_checkpoint(&source).root;
    let spawned = source
        .spawn()
        .expect("a play space of a durable store spawns");
    drop(source);
    drop(authority);

    let successor = durable_authority(scratch.path());
    let refused = Space::create(RSpaceStore::new(Arc::clone(&successor)), matcher())
        .err()
        .expect("a second owner is refused while a spawned space of the first owner lives");
    assert!(
        is_refused_by_the_writer_lease(&refused),
        "a second owner beside a spawned space was not refused by the writer lease: {refused:?}"
    );

    run(&spawned, &mut contents, &[produce("b", "v1")]);
    let last_root = hard_checkpoint(&spawned).root;
    assert_ne!(last_root, first_root, "the spawned space published no successor");
    drop(spawned);
    let reopened = open_view(&successor);
    assert_eq!(
        (first_poll(reopened.get_root()), observe_view(&reopened)),
        (last_root, expected(&contents)),
        "the store did not reopen at the last state that the dropped spawned space published"
    );
}

fn a_spawned_view_of_a_closed_incarnation_is_refused() {
    let store = DurableStore::open("durable-rspace-spawn-closed-");
    let mut contents = Contents::default();
    run(&store.view, &mut contents, &[produce("a", "v0")]);
    let base_root = hard_checkpoint(&store.view).root;
    let spawned = store
        .view
        .spawn()
        .expect("a play space of a durable store spawns");
    let mut unpublished = contents.clone();
    run(&spawned, &mut unpublished, &[produce("b", "v1")]);

    let mut owner = store
        .slot
        .owner()
        .try_lock()
        .expect("the owner mutex is free");
    owner
        .close()
        .expect("an owner without a pending publication closes");
    drop(owner);
    assert_eq!(
        first_poll(spawned.create_checkpoint()).err(),
        closed_owner_refusal(),
        "the closed owner did not refuse the hard checkpoint of a view spawned before the close"
    );
    let late = spawned
        .spawn()
        .expect("a spawn reads nothing of the owner, so it succeeds after the owner has closed");
    let stale = play_view(&late).base_for_test();
    assert_eq!(
        (stale, first_poll(late.get_root()), observe_view(&late)),
        (play_view(&store.view).base_for_test(), base_root.clone(), expected(&contents)),
        "a view spawned after the close does not record the closed incarnation and the base of \
         its source, or does not read that base"
    );
    let mut late_unpublished = contents.clone();
    run(&late, &mut late_unpublished, &[produce("c", "v0")]);
    assert_eq!(
        first_poll(late.create_checkpoint()).err(),
        closed_owner_refusal(),
        "the closed owner did not refuse the hard checkpoint of a view spawned after the close"
    );

    let reopened_authority = durable_authority(store.path());
    let reopened = open_view(&reopened_authority);
    let reopened_slot = owner_slot(&reopened_authority);
    let current = play_view(&reopened).base_for_test().incarnation();
    let gate = Arc::new(RwLock::new(()));
    let observer: Arc<Box<dyn HotStore<String, String, String, String>>> = Arc::new(
        reopened_slot
            .view_store(&base_root)
            .expect("the reopened store retains the published state"),
    );
    let reopened_owner: Owner = reopened_slot.clone();
    let refusal = first_poll(
        reopened_owner.checkpoint_from_base(
            Arc::clone(&gate)
                .try_write_owned()
                .expect("the view gate is free"),
            stale,
            &gate,
            &observer,
        ),
    )
    .map(|(root, _)| root);
    assert!(
        matches!(
            &refusal,
            Err(DurableBackendErrorV1::Checkpoint(refused))
                if matches!(
                    **refused,
                    DurableRSpaceTransactionError::Attachment(
                        ViewAttachmentRefusalV1::StaleIncarnation { attached, current: named }
                    ) if attached == stale.incarnation() && named == current
                )
        ),
        "the reopened owner must refuse the base of a view of the closed incarnation as a stale \
         incarnation that names both incarnations: {refusal:?}"
    );
    assert!(
        stale.incarnation() < current,
        "the reopened owner did not take a later incarnation than the closed one"
    );
}

fn a_spawned_replay_space_shares_the_owner_and_replays_from_its_base() {
    let pair = DurablePair::open("durable-rspace-spawn-replay-");
    let spawned = pair
        .replay
        .spawn()
        .expect("a replay space of a durable store spawns");
    assert!(
        shares_the_owner(replay_view(&spawned), &pair.slot) &&
            shares_the_owner(replay_view(&pair.replay), &pair.slot) &&
            shares_the_owner(play_view(&pair.play), &pair.slot),
        "a spawned replay space holds another owner than the store's owner slot"
    );
    assert_eq!(
        replay_view(&spawned).base_for_test(),
        replay_view(&pair.replay).base_for_test(),
        "a spawned replay space records another incarnation or base than its source"
    );

    let mut contents = Contents::default();
    let journal = [first_journal(), second_journal()].concat();
    let segment = admit(&mut contents, &journal);
    assert_eq!(segment.left_out, 0, "the journal of the play is admissible");
    for &(operation, fired) in &segment.admitted {
        assert_eq!(
            perform(&pair.play, operation),
            fired,
            "the play of {operation:?} had another effect than the model"
        );
    }
    let played = hard_checkpoint(&pair.play);
    first_poll(spawned.rig(played.log.clone()))
        .expect("a spawned replay space takes the event log of a play");
    for &(operation, fired) in &segment.admitted {
        assert_eq!(
            perform(&spawned, operation),
            fired,
            "the replay of {operation:?} on the spawned space had another effect than the play"
        );
    }
    assert_eq!(
        first_poll(spawned.check_replay_data()),
        Ok(()),
        "the replay on the spawned space left a COMM of the event log unused"
    );
    let replayed = first_poll(spawned.create_checkpoint())
        .expect("a spawned replay space takes its hard checkpoint");
    assert_eq!(
        (replayed.root, observe_space(&spawned), published_root(&pair.slot)),
        (played.root.clone(), expected(&contents), played.root),
        "a spawned replay space did not reach the state that the play published from the same base"
    );
}

#[test]
fn a_spawned_space_shares_its_sources_owner_and_publishes_the_successor_of_its_own_base() {
    spawned_play_spaces_share_the_owner_and_read_their_base();
    let scratch = trial_scratch("durable-rspace-spawn-serialised-");
    let authority = durable_authority(scratch.path());
    finish_within_30_seconds(CHECKPOINT_WATCHDOG, move || {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("build a current-thread runtime")
            .block_on(two_spawned_views_checkpoint_one_after_the_other(authority));
    });
    a_spawned_space_alone_keeps_the_owner_slot();
    a_spawned_view_of_a_closed_incarnation_is_refused();
    a_spawned_replay_space_shares_the_owner_and_replays_from_its_base();
}

fn spawned_images(play_sources: [&Space; 2], replay: &Replay) -> Vec<SpawnedImage> {
    let mut images = Vec::with_capacity(play_sources.len() + 1);
    for source in play_sources {
        let spawned = source
            .spawn()
            .expect("a play space of a durable store spawns");
        images.push((first_poll(spawned.get_root()), observe_view(&spawned)));
    }
    let spawned = replay
        .spawn()
        .expect("a replay space of a durable store spawns");
    images.push((first_poll(spawned.get_root()), observe_space(&spawned)));
    images
}

async fn spawn_while_another_task_holds_the_owner_mutex(
    authority: Arc<RSpaceStateAuthority>,
    current: Retained,
) {
    let view = open_view(&authority);
    let slot = owner_slot(&authority);
    let (held_sender, held_receiver) = tokio::sync::oneshot::channel::<()>();
    let (release_sender, release_receiver) = tokio::sync::oneshot::channel::<()>();
    let holder = tokio::task::spawn_local({
        let slot = Arc::clone(&slot);
        async move {
            let owner = slot.owner().lock().await;
            held_sender
                .send(())
                .expect("the test awaits the held owner mutex");
            release_receiver
                .await
                .expect("the test releases the held owner mutex");
            drop(owner);
        }
    });
    held_receiver
        .await
        .expect("another task takes the owner mutex");
    assert!(
        slot.owner().try_lock().is_err(),
        "another task holds the owner mutex before the spawn"
    );
    let spawned = view
        .spawn()
        .expect("a spawn is refused while another task holds the owner mutex");
    assert!(
        slot.owner().try_lock().is_err(),
        "the owner mutex was released before the spawn returned"
    );
    assert_eq!(
        (first_poll(spawned.get_root()), observe_view(&spawned)),
        (current.root.clone(), expected(&current.contents)),
        "a space spawned under a held owner mutex reads other contents than the base of its source"
    );
    release_sender
        .send(())
        .expect("the holder awaits its release");
    holder.await.expect("the holder completes");
}

#[test]
fn a_spawn_writes_and_syncs_nothing_and_leaves_the_published_state_unchanged() {
    let store = DurableStore::open("durable-rspace-spawn-no-write-");
    let mut published = Contents::default();
    let before_publication = directory_image(store.path());
    let first = publish(&store.view, &mut published, &first_journal());
    assert_ne!(
        directory_image(store.path()),
        before_publication,
        "a publication changes the directory image, so the image shows a write"
    );
    let follower = open_view(&store.authority);
    let second = publish(&store.view, &mut published, &second_journal());
    let (_, replay) =
        Space::create_with_replay(RSpaceStore::new(Arc::clone(&store.authority)), matcher())
            .expect("RSpace::create_with_replay opens a replay view of the store");
    let mut pending = second.contents.clone();
    run(&store.view, &mut pending, &[produce("b", "v1")]);
    let mut follower_pending = first.contents.clone();
    run(&follower, &mut follower_pending, &[produce("b", "v0")]);
    let mut replay_pending = second.contents.clone();
    store_without_replay_data(&replay, &mut replay_pending, &[produce("a", "v1")]);

    let sources = [&store.view, &follower];
    let source_images = [
        (second.root.clone(), expected(&pending)),
        (first.root.clone(), expected(&follower_pending)),
    ];
    let files = directory_image(store.path());
    let (registry, generation) = generation_leases(&store.slot);
    let leases = registry.active_lease_count_for_test();
    let unchanged = |case: &str| {
        assert_eq!(directory_image(store.path()), files, "{case} changed a file of the store");
        assert_eq!(
            (published_root(&store.slot), generation_leases(&store.slot).1),
            (second.root.clone(), generation),
            "{case} moved the store's current state or its generation"
        );
        assert_eq!(
            sources.map(|view| (first_poll(view.get_root()), observe_view(view))),
            source_images,
            "{case} changed the repository or the reads of a source"
        );
        assert_eq!(
            (first_poll(replay.get_root()), observe_space(&replay)),
            (second.root.clone(), expected(&replay_pending)),
            "{case} changed the repository or the reads of the replay source"
        );
        assert_eq!(
            registry.active_lease_count_for_test(),
            leases,
            "{case} kept a generation lease of a dropped space"
        );
    };
    unchanged("the preparation of the sources");

    let baseline = spawned_images(sources, &replay);
    unchanged("a spawn");
    assert_eq!(
        baseline,
        [
            (second.root.clone(), expected(&second.contents)),
            (first.root.clone(), expected(&first.contents)),
            (second.root.clone(), expected(&second.contents)),
        ],
        "a spawned space names the base of its source and reads that state, without the \
         unpublished operations of its source"
    );

    let kept = store
        .view
        .spawn()
        .expect("a play space of a durable store spawns");
    let kept_replay = replay
        .spawn()
        .expect("a replay space of a durable store spawns");
    assert_eq!(
        registry.active_lease_count_for_test(),
        leases + 4,
        "a spawned space holds one generation lease for its repository's read handle and one for \
         its store's"
    );
    drop((kept, kept_replay));
    unchanged("a dropped spawned space");

    let mut observations = Vec::with_capacity(DIRECTORY_FAILPOINTS.len());
    for failpoint in DIRECTORY_FAILPOINTS {
        observations.push(std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    arm_durable_io_failpoint(failpoint);
                    let images = spawned_images(sources, &replay);
                    (failpoint, images, armed_durable_io_failpoint())
                })
                .join()
                .expect("the failpoint thread completes")
        }));
    }
    for (failpoint, images, still_armed) in &observations {
        assert_eq!(images, &baseline, "a spawn changed its outcome with {failpoint:?} armed");
        assert_eq!(
            *still_armed,
            Some(*failpoint),
            "a spawn reached the {failpoint:?} failpoint and cleared it"
        );
    }
    unchanged("a spawn under an armed failpoint");

    let counter = registry.replace_lease_counter_for_test(u64::MAX - 1);
    let refusal = store.view.spawn().err();
    let granted_last = registry.replace_lease_counter_for_test(counter);
    assert_eq!(
        (refusal, granted_last),
        (
            Some(RSpaceError::HistoryError(HistoryError::RootError(RootError::KvStoreError(
                LEASE_COUNTER_OVERFLOW.to_owned()
            )))),
            u64::MAX,
        ),
        "the spawned repository's read handle takes the last lease, and the spawned store's read \
         handle is refused by the lease counter"
    );
    unchanged("a spawn whose store was not built");

    let authority = Arc::clone(&store.authority);
    let current = second.clone();
    finish_within_30_seconds(SPAWN_WATCHDOG, move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("build a current-thread runtime");
        tokio::task::LocalSet::new()
            .block_on(&runtime, spawn_while_another_task_holds_the_owner_mutex(authority, current));
    });
    unchanged("a spawn under a held owner mutex");

    let (refusal, cleared) = std::thread::scope(|scope| {
        scope
            .spawn(|| {
                arm_durable_io_failpoint(DurableIoFailpointV1::PhysicalWrite);
                let refusal = first_poll(store.view.create_checkpoint())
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
        "a publishing hard checkpoint in a failpoint thread trips and clears PhysicalWrite: \
         {refusal:?} {cleared}"
    );
}
