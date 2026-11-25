use std::cell::Cell;
use std::collections::BTreeSet;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use proptest::prelude::*;
use proptest::test_runner::{RngAlgorithm, TestRng, TestRunner};

use super::durable_backend_selection::manager_over;
use super::durable_rspace_authority::Profile;
use super::durable_rspace_checkpoint::{
    CHANNELS, Contents, GROUPS, Operation, admit, consume, expected, matcher, observe_root,
    owner_slot, produce, published_root,
};
use super::support::{PersistenceTrialDir, trial_scratch};
use crate::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use crate::rspace::rspace::{RSpace, RSpaceStore};
use crate::rspace::rspace_interface::{ContResult, ISpace};
use crate::rspace::shared::key_value_store_manager::{
    KeyValueStoreManager, RSpaceBackendSelection,
};
use crate::rspace::state::rspace_state_authority::DurableOwnerSlotV1;

type Space = RSpace<String, String, String, String>;
type Slot = Arc<DurableOwnerSlotV1<Profile>>;
type Recipe = Vec<(Step, Option<Operation>)>;

const VALUES: [&str; 2] = ["v0", "v1"];
const BODIES: [&str; 2] = ["k0", "k1"];
const LONGEST_GROUP: usize = 2;
const VIEW_X: usize = 0;
const VIEW_Y: usize = 1;
const CHECKPOINT_ORDERS: [(&str, [usize; 2]); 2] =
    [("first", [VIEW_X, VIEW_Y]), ("second", [VIEW_Y, VIEW_X])];
const MIN_VIEWS: usize = 2;
const MAX_VIEWS: usize = 3;
const MAX_PREPARED_SEGMENTS: usize = 2;
const MAX_PREPARED_STEPS: usize = 3;
const MAX_MOVES: usize = 16;
const RESET_TARGETS: usize = 8;
const GENERATED_INTERLEAVINGS: u32 = 16;
const MAX_SHRINK_ITERATIONS: u32 = 32;
const RUN_LIMIT: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug)]
enum Step {
    Produce {
        channel: usize,
        value: usize,
    },
    Consume {
        group: usize,
        patterns: [usize; LONGEST_GROUP],
        body: usize,
    },
}

impl Step {
    fn produce(channel_name: &str, value_name: &str) -> Self {
        Self::Produce {
            channel: position(&CHANNELS, channel_name),
            value: position(&VALUES, value_name),
        }
    }

    fn consume(channel_names: &[&str], value_names: &[&str], body_name: &str) -> Self {
        let group = GROUPS
            .iter()
            .position(|members| {
                members
                    .iter()
                    .map(|&member| CHANNELS[member])
                    .eq(channel_names.iter().copied())
            })
            .expect("a seeded channel group belongs to the test universe");
        let mut patterns = [0; LONGEST_GROUP];
        for (pattern, name) in patterns.iter_mut().zip(value_names) {
            *pattern = position(&VALUES, name);
        }
        Self::Consume {
            group,
            patterns,
            body: position(&BODIES, body_name),
        }
    }

    fn receive(
        group: usize,
        patterns: [usize; LONGEST_GROUP],
    ) -> (Vec<&'static str>, Vec<&'static str>) {
        GROUPS[group]
            .iter()
            .zip(patterns)
            .map(|(&member, pattern)| (CHANNELS[member], VALUES[pattern]))
            .unzip()
    }

    fn operation(self) -> Operation {
        match self {
            Self::Produce { channel, value } => produce(CHANNELS[channel], VALUES[value]),
            Self::Consume {
                group,
                patterns,
                body,
            } => {
                let (channels, values) = Self::receive(group, patterns);
                consume(&channels, &values, BODIES[body])
            }
        }
    }

    async fn perform(self, space: &Space) -> Result<Option<Operation>, TestCaseError> {
        let performed = match self {
            Self::Produce { channel, value } => space
                .produce(CHANNELS[channel].to_owned(), VALUES[value].to_owned(), false)
                .await
                .map(|fired| fired.map(|(continuation, _, _)| fired_operation(&continuation))),
            Self::Consume {
                group,
                patterns,
                body,
            } => {
                let (channels, values) = Self::receive(group, patterns);
                space
                    .consume(
                        channels.into_iter().map(str::to_owned).collect(),
                        values.into_iter().map(str::to_owned).collect(),
                        BODIES[body].to_owned(),
                        false,
                        BTreeSet::new(),
                    )
                    .await
                    .map(|fired| fired.map(|(continuation, _)| fired_operation(&continuation)))
            }
        };
        performed.map_err(|refusal| {
            TestCaseError::fail(format!("{self:?} was refused on a durable view: {refusal}"))
        })
    }
}

#[derive(Clone, Copy, Debug)]
enum Move {
    Spawn { view: usize },
    Reset { view: usize, target: usize },
    Operate { view: usize, step: Step },
    Checkpoint { view: usize },
}

#[derive(Clone, Debug)]
struct Interleaving {
    views: usize,
    prepared: Vec<Vec<Step>>,
    moves: Vec<Move>,
}

#[derive(Clone, Copy, Debug, Default)]
struct Coverage {
    interleavings: u32,
    three_view_interleavings: u32,
    operations: u32,
    operations_left_out: u32,
    comms_by_produce: u32,
    comms_by_consume: u32,
    resets: u32,
    spawns: u32,
    checkpoints: u32,
    cross_base_publications: u32,
    same_base_publications: u32,
    empty_journals_at_a_superseded_base: u32,
    empty_journals_at_the_current_state: u32,
    checkpoints_after_a_reset_of_another_view: u32,
    checkpoints_after_a_spawn: u32,
    checkpoints_beside_another_journal: u32,
    successors_already_known: u32,
}

impl Coverage {
    fn merge(&mut self, other: Self) {
        self.interleavings += other.interleavings;
        self.three_view_interleavings += other.three_view_interleavings;
        self.operations += other.operations;
        self.operations_left_out += other.operations_left_out;
        self.comms_by_produce += other.comms_by_produce;
        self.comms_by_consume += other.comms_by_consume;
        self.resets += other.resets;
        self.spawns += other.spawns;
        self.checkpoints += other.checkpoints;
        self.cross_base_publications += other.cross_base_publications;
        self.same_base_publications += other.same_base_publications;
        self.empty_journals_at_a_superseded_base += other.empty_journals_at_a_superseded_base;
        self.empty_journals_at_the_current_state += other.empty_journals_at_the_current_state;
        self.checkpoints_after_a_reset_of_another_view +=
            other.checkpoints_after_a_reset_of_another_view;
        self.checkpoints_after_a_spawn += other.checkpoints_after_a_spawn;
        self.checkpoints_beside_another_journal += other.checkpoints_beside_another_journal;
        self.successors_already_known += other.successors_already_known;
    }

    fn assert_complete(&self) {
        let required = [
            ("an interleaving of three views", self.three_view_interleavings),
            ("a COMM by a produce", self.comms_by_produce),
            ("a COMM by a consume", self.comms_by_consume),
            ("a reset", self.resets),
            ("a spawn", self.spawns),
            ("a cross-base publication", self.cross_base_publications),
            ("a same-base publication", self.same_base_publications),
            ("an empty journal at a superseded base", self.empty_journals_at_a_superseded_base),
            ("an empty journal at the current state", self.empty_journals_at_the_current_state),
            (
                "a checkpoint after another view was reset to another root",
                self.checkpoints_after_a_reset_of_another_view,
            ),
            ("a checkpoint after a spawn beside its journal", self.checkpoints_after_a_spawn),
            (
                "a checkpoint while another view holds a journal",
                self.checkpoints_beside_another_journal,
            ),
            ("a successor that is an earlier root", self.successors_already_known),
        ];
        for (case, count) in required {
            assert!(count > 0, "the seeded interleavings never covered {case}: {self:?}");
        }
    }
}

struct KnownState {
    root: Blake2b256Hash,
    contents: Contents,
    recipe: Recipe,
}

struct View {
    space: Space,
    base: usize,
    contents: Contents,
    journal: Recipe,
    reset_elsewhere: bool,
    spawned_beside: bool,
}

impl View {
    fn at(space: Space, base: usize, known: &[KnownState]) -> Self {
        Self {
            space,
            base,
            contents: known[base].contents.clone(),
            journal: Vec::with_capacity(MAX_MOVES),
            reset_elsewhere: false,
            spawned_beside: false,
        }
    }

    fn rebase(&mut self, base: usize, known: &[KnownState]) {
        self.base = base;
        self.contents.clone_from(&known[base].contents);
        self.journal.clear();
        self.reset_elsewhere = false;
        self.spawned_beside = false;
    }
}

struct SelectedStore {
    stores: RSpaceStore,
    slot: Slot,
    _manager: Box<dyn KeyValueStoreManager>,
    _scratch: PersistenceTrialDir,
}

impl SelectedStore {
    async fn open(prefix: &str) -> Self {
        let scratch = trial_scratch(prefix);
        let mut manager: Box<dyn KeyValueStoreManager> = Box::new(manager_over(scratch.path()));
        manager
            .select_rspace_backend("rspace", RSpaceBackendSelection::Durable)
            .await
            .expect("the durable backend is selected before the prefix is used");
        let stores = manager
            .r_space_stores()
            .await
            .expect("the manager builds the RSpace store of the durable prefix");
        let slot = owner_slot(&stores.authority());
        Self {
            stores,
            slot,
            _manager: manager,
            _scratch: scratch,
        }
    }

    fn view(&self) -> Space {
        Space::create(self.stores.clone(), matcher())
            .expect("RSpace::create opens a view of the selected durable store")
    }
}

struct Play {
    views: Vec<View>,
    retired: Vec<Space>,
    source: View,
    known: Vec<KnownState>,
    coverage: Coverage,
    store: SelectedStore,
}

impl Play {
    async fn open(prefix: &str) -> Self {
        let store = SelectedStore::open(prefix).await;
        let mut known = Vec::with_capacity(1 + MAX_PREPARED_SEGMENTS + MAX_MOVES + MAX_VIEWS);
        known.push(KnownState {
            root: published_root(&store.slot),
            contents: Contents::default(),
            recipe: Vec::new(),
        });
        let source = View::at(store.view(), 0, &known);
        Self {
            views: Vec::with_capacity(MAX_VIEWS),
            retired: Vec::with_capacity(MAX_MOVES),
            source,
            known,
            coverage: Coverage::default(),
            store,
        }
    }

    async fn prepare(&mut self, segments: &[Vec<Step>]) -> Result<Vec<usize>, TestCaseError> {
        let mut bases = Vec::with_capacity(segments.len());
        for segment in segments {
            for &step in segment {
                operate(&mut self.source, step, &mut self.coverage).await?;
            }
            checkpoint(&mut self.source, &self.store, &mut self.known).await?;
            bases.push(self.source.base);
        }
        Ok(bases)
    }

    fn spawn(&self) -> Result<View, TestCaseError> {
        match self.source.space.spawn() {
            Ok(space) => Ok(View::at(space, self.source.base, &self.known)),
            Err(refusal) => Err(TestCaseError::fail(format!(
                "a view could not be spawned from the source: {refusal}"
            ))),
        }
    }

    fn spawn_views(&mut self, count: usize) -> Result<(), TestCaseError> {
        for _ in 0..count {
            let spawned = self.spawn()?;
            self.views.push(spawned);
        }
        Ok(())
    }

    async fn make(&mut self, movement: Move) -> Result<(), TestCaseError> {
        match movement {
            Move::Spawn { view } => {
                let spawned = self.spawn()?;
                let replaced = std::mem::replace(&mut self.views[view], spawned);
                self.retired.push(replaced.space);
                for other in &mut self.views {
                    other.spawned_beside |= !other.journal.is_empty();
                }
                self.coverage.spawns += 1;
            }
            Move::Reset { view, target } => {
                let target = target % self.known.len();
                let root = &self.known[target].root;
                self.views[view]
                    .space
                    .reset(root)
                    .await
                    .map_err(|refusal| {
                        TestCaseError::fail(format!(
                            "a view reset to a known root was refused: {refusal}"
                        ))
                    })?;
                for (index, other) in self.views.iter_mut().enumerate() {
                    other.reset_elsewhere |= index != view && self.known[other.base].root != *root;
                }
                self.views[view].rebase(target, &self.known);
                self.coverage.resets += 1;
            }
            Move::Operate { view, step } => {
                operate(&mut self.views[view], step, &mut self.coverage).await?;
            }
            Move::Checkpoint { view } => self.checkpoint_view(view).await?,
        }
        Ok(())
    }

    async fn checkpoint_view(&mut self, view: usize) -> Result<(), TestCaseError> {
        let current = published_root(&self.store.slot);
        let beside_another_journal = self
            .views
            .iter()
            .enumerate()
            .any(|(other, held)| other != view && !held.journal.is_empty());
        let checkpointing = &mut self.views[view];
        let journalled = !checkpointing.journal.is_empty();
        let superseded = self.known[checkpointing.base].root != current;
        let reset_elsewhere = checkpointing.reset_elsewhere;
        let spawned_beside = checkpointing.spawned_beside;
        let successor_already_known =
            checkpoint(checkpointing, &self.store, &mut self.known).await?;
        let coverage = &mut self.coverage;
        coverage.checkpoints += 1;
        match (journalled, superseded) {
            (true, true) => coverage.cross_base_publications += 1,
            (true, false) => coverage.same_base_publications += 1,
            (false, true) => coverage.empty_journals_at_a_superseded_base += 1,
            (false, false) => coverage.empty_journals_at_the_current_state += 1,
        }
        if journalled {
            coverage.checkpoints_after_a_reset_of_another_view += u32::from(reset_elsewhere);
            coverage.checkpoints_after_a_spawn += u32::from(spawned_beside);
            coverage.checkpoints_beside_another_journal += u32::from(beside_another_journal);
            coverage.successors_already_known += u32::from(successor_already_known);
        }
        Ok(())
    }
}

fn position(names: &[&str], name: &str) -> usize {
    names
        .iter()
        .position(|known| *known == name)
        .expect("a seeded name belongs to the test universe")
}

fn fired_operation(continuation: &ContResult<String, String, String>) -> Operation {
    let channels: Vec<&str> = continuation.channels.iter().map(String::as_str).collect();
    let patterns: Vec<&str> = continuation.patterns.iter().map(String::as_str).collect();
    consume(&channels, &patterns, &continuation.continuation)
}

async fn within_the_run_limit<T>(
    run: impl Future<Output = Result<T, TestCaseError>>,
) -> Result<T, TestCaseError> {
    match tokio::time::timeout(RUN_LIMIT, run).await {
        Ok(outcome) => outcome,
        Err(_) => Err(TestCaseError::fail(format!(
            "blocked: the run did not finish within {RUN_LIMIT:?}, so an awaited operation of a \
             view stayed pending; one task drives every view, and a lock held from one operation \
             to a later one blocks that task"
        ))),
    }
}

async fn operate(
    view: &mut View,
    step: Step,
    coverage: &mut Coverage,
) -> Result<(), TestCaseError> {
    let segment = admit(&mut view.contents, &[step.operation()]);
    coverage.operations_left_out += segment.left_out;
    coverage.comms_by_produce += segment.comms_by_produce;
    coverage.comms_by_consume += segment.comms_by_consume;
    let &[(_, fired)] = segment.admitted.as_slice() else {
        return Ok(());
    };
    let modelled = fired.map(Operation::Consume);
    prop_assert_eq!(
        step.perform(&view.space).await?,
        modelled,
        "the effect of {:?} on a durable view differs from the model",
        step
    );
    view.journal.push((step, modelled));
    coverage.operations += 1;
    Ok(())
}

async fn replay(space: &Space, steps: &[(Step, Option<Operation>)]) -> Result<(), TestCaseError> {
    for &(step, fired) in steps {
        prop_assert_eq!(
            step.perform(space).await?,
            fired,
            "the effect of {:?} on the second store differs from the first store",
            step
        );
    }
    Ok(())
}

async fn single_view_checkpoint(space: &Space) -> Result<Blake2b256Hash, TestCaseError> {
    space
        .create_checkpoint()
        .await
        .map(|checkpoint| checkpoint.root)
        .map_err(|refusal| {
            TestCaseError::fail(format!("a checkpoint of the second store was refused: {refusal}"))
        })
}

async fn single_view_roots(
    base: &[(Step, Option<Operation>)],
    journal: &[(Step, Option<Operation>)],
) -> Result<(Blake2b256Hash, Blake2b256Hash), TestCaseError> {
    let twin = SelectedStore::open("concurrent-views-twin-").await;
    let space = twin.view();
    replay(&space, base).await?;
    let base_root = single_view_checkpoint(&space).await?;
    replay(&space, journal).await?;
    let successor = single_view_checkpoint(&space).await?;
    Ok((base_root, successor))
}

fn record(
    known: &mut Vec<KnownState>,
    root: Blake2b256Hash,
    contents: &Contents,
    recipe: Recipe,
) -> Result<(usize, bool), TestCaseError> {
    let by_root = known.iter().position(|state| state.root == root);
    let by_contents = known.iter().position(|state| state.contents == *contents);
    prop_assert_eq!(
        by_root,
        by_contents,
        "a durable state root must name exactly one modelled content"
    );
    match by_root {
        Some(index) => Ok((index, true)),
        None => {
            known.push(KnownState {
                root,
                contents: contents.clone(),
                recipe,
            });
            Ok((known.len() - 1, false))
        }
    }
}

async fn checkpoint(
    view: &mut View,
    store: &SelectedStore,
    known: &mut Vec<KnownState>,
) -> Result<bool, TestCaseError> {
    let root = view
        .space
        .create_checkpoint()
        .await
        .map_err(|refusal| {
            TestCaseError::fail(format!("a view checkpoint was refused: {refusal}"))
        })?
        .root;
    let base = &known[view.base];
    let (twin_base, twin_successor) = single_view_roots(&base.recipe, &view.journal).await?;
    prop_assert_eq!(&twin_base, &base.root, "the second store did not reach the base of the view");
    prop_assert_eq!(
        (&root, observe_root(&store.slot, &root)),
        (&twin_successor, expected(&view.contents)),
        "a view checkpoint did not return the root of its own operations run alone from its base"
    );
    let recipe = base.recipe.iter().chain(&view.journal).copied().collect();
    let (successor, already_known) = record(known, root, &view.contents, recipe)?;
    view.rebase(successor, known.as_slice());
    Ok(already_known)
}

async fn two_prepared_roots(play: &mut Play) -> Result<[usize; 2], TestCaseError> {
    let bases = play
        .prepare(&[vec![Step::produce("a", "v0")], vec![Step::produce("b", "v1")]])
        .await?;
    Ok(<[usize; 2]>::try_from(bases).expect("two prepared segments reach two bases"))
}

async fn views_at_two_roots_checkpoint(order: [usize; 2]) -> Result<(), TestCaseError> {
    let mut play = Play::open("concurrent-views-two-roots-").await;
    let [first_root, second_root] = two_prepared_roots(&mut play).await?;
    play.spawn_views(2)?;
    play.make(Move::Reset {
        view: VIEW_X,
        target: first_root,
    })
    .await?;
    play.make(Move::Reset {
        view: VIEW_Y,
        target: second_root,
    })
    .await?;
    play.make(Move::Operate {
        view: VIEW_X,
        step: Step::produce("c", "v0"),
    })
    .await?;
    play.make(Move::Operate {
        view: VIEW_Y,
        step: Step::produce("c", "v1"),
    })
    .await?;
    for view in order {
        play.make(Move::Checkpoint { view }).await?;
    }
    Ok(())
}

async fn a_view_checkpoints_beside_a_later_spawn() -> Result<(), TestCaseError> {
    let mut play = Play::open("concurrent-views-later-spawn-").await;
    let [first_root, second_root] = two_prepared_roots(&mut play).await?;
    play.spawn_views(1)?;
    play.make(Move::Reset {
        view: VIEW_X,
        target: first_root,
    })
    .await?;
    play.make(Move::Operate {
        view: VIEW_X,
        step: Step::produce("c", "v0"),
    })
    .await?;
    play.spawn_views(1)?;
    play.make(Move::Checkpoint { view: VIEW_X }).await?;
    prop_assert_eq!(
        play.views[VIEW_Y].space.get_root().await,
        play.known[second_root].root.clone(),
        "the view spawned beside X left the base of its source"
    );
    Ok(())
}

async fn check_interleaving(interleaving: &Interleaving) -> Result<Coverage, TestCaseError> {
    let mut play = Play::open("concurrent-views-play-").await;
    play.prepare(&interleaving.prepared).await?;
    play.spawn_views(interleaving.views)?;
    for &movement in &interleaving.moves {
        play.make(movement).await?;
    }
    for view in 0..interleaving.views {
        play.checkpoint_view(view).await?;
    }
    Ok(Coverage {
        interleavings: 1,
        three_view_interleavings: u32::from(interleaving.views == MAX_VIEWS),
        ..play.coverage
    })
}

fn seeded_interleavings() -> [Interleaving; 3] {
    [
        Interleaving {
            views: 2,
            prepared: vec![vec![Step::produce("a", "v0")], vec![Step::produce("b", "v1")]],
            moves: vec![
                Move::Reset { view: 0, target: 1 },
                Move::Reset { view: 1, target: 2 },
                Move::Operate {
                    view: 0,
                    step: Step::produce("c", "v0"),
                },
                Move::Operate {
                    view: 1,
                    step: Step::produce("c", "v1"),
                },
                Move::Checkpoint { view: 0 },
                Move::Checkpoint { view: 1 },
            ],
        },
        Interleaving {
            views: 2,
            prepared: vec![vec![Step::consume(&["a", "b"], &["v0", "v1"], "k0")], vec![
                Step::produce("a", "v0"),
            ]],
            moves: vec![
                Move::Reset { view: 0, target: 1 },
                Move::Operate {
                    view: 0,
                    step: Step::produce("b", "v1"),
                },
                Move::Spawn { view: 1 },
                Move::Checkpoint { view: 0 },
                Move::Operate {
                    view: 1,
                    step: Step::produce("b", "v1"),
                },
                Move::Checkpoint { view: 1 },
                Move::Operate {
                    view: 1,
                    step: Step::produce("c", "v0"),
                },
                Move::Checkpoint { view: 1 },
            ],
        },
        Interleaving {
            views: 3,
            prepared: vec![vec![Step::produce("a", "v0"), Step::produce("b", "v0")]],
            moves: vec![
                Move::Operate {
                    view: 0,
                    step: Step::consume(&["b", "a"], &["v0", "v0"], "k1"),
                },
                Move::Operate {
                    view: 1,
                    step: Step::produce("c", "v1"),
                },
                Move::Reset { view: 2, target: 0 },
                Move::Operate {
                    view: 2,
                    step: Step::consume(&["b", "c"], &["v0", "v1"], "k0"),
                },
                Move::Checkpoint { view: 1 },
                Move::Checkpoint { view: 0 },
                Move::Checkpoint { view: 2 },
            ],
        },
    ]
}

fn steps() -> impl Strategy<Value = Step> {
    prop_oneof![
        (0..CHANNELS.len(), 0..VALUES.len())
            .prop_map(|(channel, value)| Step::Produce { channel, value }),
        (0..GROUPS.len(), prop::array::uniform2(0..VALUES.len()), 0..BODIES.len()).prop_map(
            |(group, patterns, body)| Step::Consume {
                group,
                patterns,
                body
            }
        ),
    ]
}

fn moves(views: usize) -> impl Strategy<Value = Move> {
    prop_oneof![
        1 => (0..views).prop_map(|view| Move::Spawn { view }),
        2 => (0..views, 0..RESET_TARGETS).prop_map(|(view, target)| Move::Reset { view, target }),
        6 => (0..views, steps()).prop_map(|(view, step)| Move::Operate { view, step }),
        3 => (0..views).prop_map(|view| Move::Checkpoint { view }),
    ]
}

fn interleavings() -> impl Strategy<Value = Interleaving> {
    (MIN_VIEWS..=MAX_VIEWS).prop_flat_map(|views| {
        (
            prop::collection::vec(
                prop::collection::vec(steps(), 0..=MAX_PREPARED_STEPS),
                1..=MAX_PREPARED_SEGMENTS,
            ),
            prop::collection::vec(moves(views), 0..=MAX_MOVES),
        )
            .prop_map(move |(prepared, moves)| Interleaving {
                views,
                prepared,
                moves,
            })
    })
}

#[tokio::test]
async fn two_views_reset_to_different_roots_both_checkpoint_in_either_order() {
    for (place_of_x, order) in CHECKPOINT_ORDERS {
        within_the_run_limit(views_at_two_roots_checkpoint(order))
            .await
            .unwrap_or_else(|failure| {
                panic!("X checkpointing {place_of_x} violates CV-01: {failure}")
            });
    }
}

#[tokio::test]
async fn a_reset_and_changed_view_checkpoints_after_its_source_spawns_another() {
    within_the_run_limit(a_view_checkpoints_beside_a_later_spawn())
        .await
        .unwrap_or_else(|failure| {
            panic!("a view checkpointing beside a later spawn violates CV-02: {failure}")
        });
}

#[test]
fn interleaved_views_on_one_task_return_the_roots_of_their_own_operations() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a current-thread runtime drives every view of a run from one task");
    let mut seeded = Coverage::default();
    for (position, interleaving) in seeded_interleavings().iter().enumerate() {
        seeded.merge(
            runtime
                .block_on(within_the_run_limit(check_interleaving(interleaving)))
                .unwrap_or_else(|failure| {
                    panic!("seeded interleaving {position} violates CV-03: {failure}")
                }),
        );
    }
    assert_eq!(
        seeded.operations_left_out, 0,
        "a seeded interleaving holds a choice or stores a continuation twice"
    );
    seeded.assert_complete();
    let generated = Cell::new(Coverage::default());
    TestRunner::new_with_rng(
        ProptestConfig {
            cases: GENERATED_INTERLEAVINGS,
            failure_persistence: None,
            max_shrink_iters: MAX_SHRINK_ITERATIONS,
            ..ProptestConfig::default()
        },
        TestRng::deterministic_rng(RngAlgorithm::ChaCha),
    )
    .run(&interleavings(), |interleaving| {
        let mut total = generated.get();
        total.merge(runtime.block_on(within_the_run_limit(check_interleaving(&interleaving)))?);
        generated.set(total);
        Ok(())
    })
    .unwrap_or_else(|failure| panic!("generated interleavings violate CV-03: {failure}"));
    let generated = generated.get();
    assert!(
        generated.interleavings >= GENERATED_INTERLEAVINGS && generated.cross_base_publications > 0,
        "the generated interleavings never published a journal across bases: {generated:?}"
    );
    println!("concurrent views: seeded {seeded:?}, generated {generated:?}");
}
