#[allow(dead_code)]
mod reference_tuplespace;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Debug;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use reference_tuplespace::{
    ConformancePlan, ConformanceReport, FiredBody, GuardedContinuation, GuardingMatch, ModeReport,
    Operation, Pattern, PropertyTally, SpacePair, SpaceUnderTest, StagedReport, TestContents,
    TestMatch, TestOperation, TestReference, TraceLabel, contents_of_rows, generate_program,
    run_conformance, run_steps,
};
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::internal::Row;
use rspace_plus_plus::rspace::r#match::Match;
use rspace_plus_plus::rspace::replay_rspace::ReplayRSpace;
use rspace_plus_plus::rspace::rspace::{RSpace, RSpaceStore};
use rspace_plus_plus::rspace::rspace_interface::ISpace;
use rspace_plus_plus::rspace::shared::key_value_store_manager::{
    KeyValueStoreManager, RSpaceBackendSelection,
};
use rspace_plus_plus::rspace::shared::lmdb_dir_store_manager::{
    Db, LmdbDirStoreManager, LmdbEnvConfig,
};
use shared::rust::test_scratch::{self, ProcessScratchDir};

type Space = RSpace<String, Pattern, String, GuardedContinuation>;
type Replay = ReplayRSpace<String, Pattern, String, GuardedContinuation>;
type Manager = Box<dyn KeyValueStoreManager>;
type FiredBodies = BTreeMap<FiredBody<String, GuardedContinuation>, usize>;

const TRACE_SEEDS: Range<u64> = 0..64;
const OPERATIONS_PER_TRACE: usize = 40;
const STAGED_SEEDS: Range<u64> = 1_000..1_064;
const REISSUE_DEPTH_LIMIT: usize = 3;
const LIFECYCLE_SEEDS: Range<u64> = 0..32;
const ROOT_SEEDS: Range<u64> = 0..16;
const ENVIRONMENT_BYTES: usize = 16 * 1024 * 1024;
const DURABLE_STORE_DIRECTORY: &str = "rspace/durable";
const CATALOG_FILE_NAME: &str = "catalog.v1";
const KEPT_VIOLATIONS: usize = 16;
const FRESH_CHANNEL: &str = "z";
const SEED: &str = "seed";

const LC_01_SEGMENTS: [&str; 6] = [
    "LC-01 segment 1 of",
    "LC-01 segment 2 of",
    "LC-01 segment 3 of",
    "LC-01 segment 4 of",
    "LC-01 segment 5 of",
    "LC-01 segment 6 of",
];
const LC_01_SIBLING: &str = "LC-01 sibling segment of";
const LC_02_SEGMENTS: [&str; 5] = [
    "LC-02 segment 1 of",
    "LC-02 segment 2 of",
    "LC-02 segment 3 of",
    "LC-02 segment 4 of",
    "LC-02 segment 5 of",
];
const LC_03_PLAY: &str = "LC-03 play on store X of";
const LC_03_ASCENDING: &str = "LC-03 ascending rebuild on store Y of";
const LC_03_DESCENDING: &str = "LC-03 descending rebuild on store Y of";
const LC_03_DIFFERING: &str = "LC-03 differing rebuild on store Y of";
const LC_03_ROTATED: &str = "LC-03 rotated rebuild on reopened store Y of";
const LC_03_DIFFERING_AFTER_REOPEN: &str = "LC-03 differing rebuild on reopened store Y of";
const LC_04_PLAY_BLOCKS: [&str; 4] = [
    "LC-04 play block 1 of",
    "LC-04 play block 2 of",
    "LC-04 play block 3 of",
    "LC-04 play block 4 of",
];
const LC_04_REPLAY_BLOCKS: [&str; 4] = [
    "LC-04 replay block 1 of",
    "LC-04 replay block 2 of",
    "LC-04 replay block 3 of",
    "LC-04 replay block 4 of",
];

const SOFT_CHECKPOINT: &str = "soft checkpoint";
const REVERT: &str = "revert to the soft checkpoint";
const HARD_CHECKPOINT: &str = "hard checkpoint";
const SPAWN: &str = "spawn at a published state";
const REOPEN: &str = "reopen followed by a reset to the root the view last held";
const REVERT_CHANGING_CONTENTS: &str = "revert that changes the contents";
const REOPEN_AT_ANOTHER_ROOT: &str = "reopen at another root whose contents differ";
const REBASE_OVER_DATA: &str = "re-basing internal step over resting data";
const MIDRUN_RESET: &str = "reset during the run";
const MIDRUN_RESET_CHANGING_CONTENTS: &str = "reset during the run that changes the contents";
const MIDRUN_RESET_TO_GENESIS: &str = "reset during the run to the store genesis";
const SWEEP_RESET: &str = "reset to every returned root";
const CLEAR_OVER_ITEMS: &str = "clear over stored items";
const EQUAL_ASCENDING: &str = "equal contents by an ascending rebuild";
const EQUAL_DESCENDING: &str = "equal contents by a descending rebuild after a clear";
const EQUAL_AFTER_REOPEN: &str = "equal contents by a rotated rebuild after reopen";
const DATUM_FEWER: &str = "different contents by one datum fewer";
const CONTINUATION_FEWER: &str = "different contents by one continuation fewer";
const DATUM_MORE: &str = "different contents by one datum more";
const DIFFERENT_AFTER_REOPEN: &str = "different contents again after reopen";
const REOPENED_AT_LAST_ROOT: &str = "store reopened at its last published root";
const ACROSS_SEEDS: &str = "comparison across seeds";
const BLOCK_COMPARED: &str = "block compared";
const BLOCK_FIRED: &str = "block that fired";
const BLOCK_FROM_PUBLISHED_ROOT: &str = "block replayed from a published non-genesis root";
const REPLAY_SPAWN: &str = "replay space spawned between blocks";
const REPLAY_REOPEN: &str = "replay store reopened between blocks";

fn production_matcher() -> Arc<Box<dyn Match<Pattern, String, GuardedContinuation>>> {
    Arc::new(Box::new(GuardingMatch))
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("current-thread tokio runtime for a durable conformance run")
}

fn scratch_root() -> &'static Path {
    static SCRATCH: OnceLock<ProcessScratchDir> = OnceLock::new();
    SCRATCH
        .get_or_init(|| test_scratch::acquire("durable-reference-conformance-"))
        .path()
}

struct StoreDirectory {
    path: PathBuf,
}

impl StoreDirectory {
    fn create(purpose: &str) -> Self {
        static NEXT_NUMBER: AtomicU64 = AtomicU64::new(0);
        let number = NEXT_NUMBER.fetch_add(1, Ordering::Relaxed);
        let path = scratch_root().join(format!("{purpose}-{number}"));
        std::fs::create_dir_all(&path).expect("create the directory of a durable store");
        Self { path }
    }

    fn durable_only_violation(&self) -> Option<String> {
        let durable = Path::new(DURABLE_STORE_DIRECTORY);
        let outside: Vec<PathBuf> = files_below(&self.path)
            .into_iter()
            .filter(|file| !file.starts_with(durable))
            .collect();
        let catalog = self.path.join(durable).join(CATALOG_FILE_NAME);
        match (outside.as_slice(), catalog.is_file()) {
            ([], true) => None,
            ([], false) => {
                Some(format!("the store {:?} holds no durable catalog {catalog:?}", self.path))
            }
            (files, _) => Some(format!(
                "the store {:?} wrote outside {DURABLE_STORE_DIRECTORY}: {files:?}",
                self.path
            )),
        }
    }

    fn remove(self) {
        std::fs::remove_dir_all(&self.path)
            .expect("remove the directory of a closed durable store");
    }
}

fn files_below(root: &Path) -> Vec<PathBuf> {
    let mut pending = vec![root.to_path_buf()];
    let mut files = Vec::new();
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory).expect("list a directory of a durable store") {
            let entry = entry.expect("read a directory entry of a durable store");
            let path = entry.path();
            match entry
                .file_type()
                .expect("read the type of a durable store entry")
                .is_dir()
            {
                true => pending.push(path),
                false => files.push(
                    path.strip_prefix(root)
                        .expect("a listed entry lies below its store directory")
                        .to_path_buf(),
                ),
            }
        }
    }
    files
}

fn store_mapping() -> HashMap<Db, LmdbEnvConfig> {
    let roles = [("history", "history"), ("roots", "history"), ("cold", "cold")];
    let mut mapping = HashMap::with_capacity(roles.len());
    for (role, environment) in roles {
        mapping.insert(
            Db::new(format!("rspace-{role}"), None),
            LmdbEnvConfig::new(format!("rspace/{environment}"), ENVIRONMENT_BYTES).with_max_dbs(32),
        );
    }
    mapping
}

async fn open_store(directory: &StoreDirectory, context: &str) -> (Manager, RSpaceStore) {
    let mut manager: Manager =
        Box::new(LmdbDirStoreManager::new(directory.path.clone(), store_mapping()));
    if let Err(error) = manager
        .select_rspace_backend("rspace", RSpaceBackendSelection::Durable)
        .await
    {
        panic!("{context}: the durable backend cannot be selected: {error:?}");
    }
    match manager.r_space_stores().await {
        Ok(store) => (manager, store),
        Err(error) => panic!("{context}: the store manager builds no RSpace store: {error:?}"),
    }
}

async fn open_play(directory: &StoreDirectory, context: &str) -> (Manager, Space) {
    let (manager, store) = open_store(directory, context).await;
    match Space::create(store, production_matcher()) {
        Ok(space) => (manager, space),
        Err(error) => panic!("{context}: no play space opens on the durable store: {error:?}"),
    }
}

async fn open_pair(directory: &StoreDirectory, context: &str) -> (Manager, Space, Replay) {
    let (manager, store) = open_store(directory, context).await;
    match Space::create_with_replay(store, production_matcher()) {
        Ok((play, replay)) => (manager, play, replay),
        Err(error) => panic!("{context}: no space pair opens on the durable store: {error:?}"),
    }
}

async fn close(mut manager: Manager, context: &str) {
    if let Err(error) = manager.shutdown().await {
        panic!("{context}: the store manager does not shut down: {error:?}");
    }
}

async fn reopen_play(
    directory: &StoreDirectory,
    manager: Manager,
    space: Space,
    context: &str,
) -> (Manager, Space) {
    drop(space);
    close(manager, context).await;
    open_play(directory, context).await
}

async fn reopen_replay(
    directory: &StoreDirectory,
    manager: Manager,
    replay: Replay,
    context: &str,
) -> (Manager, Replay) {
    drop(replay);
    close(manager, context).await;
    let (manager, play, replay) = open_pair(directory, context).await;
    drop(play);
    (manager, replay)
}

async fn finish_store(
    directory: StoreDirectory,
    manager: Manager,
    context: &str,
    tally: &mut LifecycleTally,
) {
    close(manager, context).await;
    let violation = directory.durable_only_violation();
    tally.check(violation.is_none(), || format!("{context}: {violation:?}"));
    directory.remove();
}

#[derive(Debug, Default)]
struct LifecycleTally {
    checks: usize,
    violations: usize,
    first_violations: Vec<String>,
    completed_seeds: usize,
    coverage: BTreeMap<&'static str, usize>,
}

impl LifecycleTally {
    fn check(&mut self, holds: bool, describe: impl FnOnce() -> String) -> bool {
        self.checks += 1;
        if !holds {
            self.violations += 1;
            if self.first_violations.len() < KEPT_VIOLATIONS {
                self.first_violations.push(describe());
            }
        }
        holds
    }

    fn cover(&mut self, situation: &'static str) {
        *self.coverage.entry(situation).or_default() += 1;
    }
}

#[derive(Debug, Default)]
struct LifecycleReport {
    drivers: BTreeMap<&'static str, ModeReport>,
    tally: LifecycleTally,
}

fn succeeded<T, E: Debug>(
    tally: &mut LifecycleTally,
    outcome: Result<T, E>,
    describe: impl FnOnce() -> String,
) -> Option<T> {
    match outcome {
        Ok(value) => {
            tally.check(true, String::new);
            Some(value)
        }
        Err(error) => {
            tally.check(false, || format!("{} failed: {error:?}", describe()));
            None
        }
    }
}

struct Universe {
    lists: Vec<Vec<String>>,
}

impl Universe {
    fn of(program: &[TestOperation]) -> Self {
        let mut channels = BTreeSet::new();
        let mut longest = 1;
        for operation in program {
            match operation {
                Operation::Produce { channel, .. } => {
                    channels.insert(channel.clone());
                }
                Operation::Consume { channels: list, .. } |
                Operation::Install { channels: list, .. } => {
                    longest = longest.max(list.len());
                    channels.extend(list.iter().cloned());
                }
            }
        }
        let count: usize = (1..=longest)
            .map(|length| {
                channels
                    .len()
                    .pow(u32::try_from(length).expect("a receive joins fewer than 2^32 channels"))
            })
            .sum();
        let mut lists: Vec<Vec<String>> = Vec::with_capacity(count);
        let mut previous: Vec<Vec<String>> = vec![Vec::new()];
        for _ in 0..longest {
            let mut current = Vec::with_capacity(previous.len() * channels.len());
            for prefix in &previous {
                for channel in &channels {
                    let mut list = Vec::with_capacity(prefix.len() + 1);
                    list.extend_from_slice(prefix);
                    list.push(channel.clone());
                    current.push(list);
                }
            }
            lists.extend_from_slice(&current);
            previous = current;
        }
        Self { lists }
    }
}

async fn observe(space: &dyn SpaceUnderTest, universe: &Universe) -> Result<TestContents, String> {
    let mut rows = HashMap::with_capacity(universe.lists.len());
    for list in &universe.lists {
        let data = match list.as_slice() {
            [channel] => space.get_data(channel).await,
            _ => Vec::new(),
        };
        let wks = space.get_waiting_continuations(list.clone()).await;
        rows.insert(list.clone(), Row { data, wks });
    }
    contents_of_rows(rows)
}

async fn observe_and_check(
    space: &dyn SpaceUnderTest,
    universe: &Universe,
    expected: &TestContents,
    tally: &mut LifecycleTally,
    describe: impl FnOnce() -> String,
) -> bool {
    let observed = observe(space, universe).await;
    tally.check(observed.as_ref() == Ok(expected), || {
        format!("{}: the space holds {observed:?} and the reference holds {expected:?}", describe())
    })
}

async fn reset_and_check(
    space: &Space,
    universe: &Universe,
    root: &Blake2b256Hash,
    contents: &TestContents,
    tally: &mut LifecycleTally,
    at: &str,
) -> bool {
    if succeeded(tally, space.reset(root).await, || format!("{at}: reset to {root}")).is_none() {
        return false;
    }
    let current = space.get_root().await;
    tally.check(current == *root, || format!("{at}: the reset to {root} left the root {current}")) &&
        observe_and_check(space, universe, contents, tally, || {
            format!("{at}: after the reset to {root}")
        })
        .await
}

fn installed_continuations(program: &[TestOperation]) -> BTreeSet<GuardedContinuation> {
    program
        .iter()
        .filter_map(|operation| match operation {
            Operation::Install { continuation, .. } => Some(continuation.clone()),
            Operation::Produce { .. } | Operation::Consume { .. } => None,
        })
        .collect()
}

fn installs_of(program: &[TestOperation]) -> Vec<TestOperation> {
    program
        .iter()
        .filter(|operation| matches!(operation, Operation::Install { .. }))
        .cloned()
        .collect()
}

fn holding_installs_only(matcher: &TestMatch, installs: &[TestOperation]) -> TestContents {
    let mut reference = TestReference::new(matcher);
    for install in installs {
        reference.rest(install);
    }
    reference.contents().clone()
}

fn operations_holding(
    contents: &TestContents,
    skipped: &BTreeSet<GuardedContinuation>,
) -> Vec<TestOperation> {
    let total = contents
        .data
        .values()
        .flat_map(BTreeMap::values)
        .sum::<usize>() +
        contents
            .continuations
            .values()
            .flat_map(BTreeMap::values)
            .sum::<usize>();
    let mut operations = Vec::with_capacity(total);
    for (channel, entries) in &contents.data {
        for (entry, count) in entries {
            operations.extend(std::iter::repeat_n(
                Operation::Produce {
                    channel: channel.clone(),
                    datum: entry.value.clone(),
                    persistent: entry.persistent,
                },
                *count,
            ));
        }
    }
    for (channels, entries) in &contents.continuations {
        for (entry, count) in entries
            .iter()
            .filter(|(entry, _)| !skipped.contains(&entry.continuation))
        {
            operations.extend(std::iter::repeat_n(
                Operation::Consume {
                    channels: channels.clone(),
                    patterns: entry.patterns.clone(),
                    continuation: entry.continuation.clone(),
                    persistent: entry.persistent,
                    peeks: entry.peeks.clone(),
                },
                *count,
            ));
        }
    }
    operations
}

fn reference_holding<'m>(matcher: &'m TestMatch, contents: &TestContents) -> TestReference<'m> {
    let mut reference = TestReference::new(matcher);
    for operation in operations_holding(contents, &BTreeSet::new()) {
        reference.rest(&operation);
    }
    reference
}

fn without_installs(
    contents: &TestContents,
    installed: &BTreeSet<GuardedContinuation>,
) -> TestContents {
    let mut stored = contents.clone();
    for entries in stored.continuations.values_mut() {
        entries.retain(|entry, _| !installed.contains(&entry.continuation));
    }
    stored
        .continuations
        .retain(|_, entries| !entries.is_empty());
    stored
}

async fn install_again(
    space: &dyn SpaceUnderTest,
    installs: &[TestOperation],
) -> Result<(), String> {
    for install in installs {
        match install {
            Operation::Install {
                channels,
                patterns,
                continuation,
            } => match space
                .install(channels.clone(), patterns.clone(), continuation.clone())
                .await
            {
                Ok(None) => {}
                Ok(Some(fired)) => {
                    return Err(format!("installing {install:?} again fired {fired:?}"));
                }
                Err(error) => return Err(format!("installing {install:?} again failed: {error}")),
            },
            Operation::Produce { .. } | Operation::Consume { .. } => {
                return Err(format!("{install:?} is not an install"));
            }
        }
    }
    Ok(())
}

async fn installed_again(
    space: &dyn SpaceUnderTest,
    installs: &[TestOperation],
    tally: &mut LifecycleTally,
    at: &str,
) -> bool {
    let outcome = install_again(space, installs).await;
    tally.check(outcome.is_ok(), || format!("{at}: {outcome:?}"))
}

fn segments(program: &[TestOperation], count: usize) -> Vec<&[TestOperation]> {
    (0..count)
        .map(|part| &program[program.len() * part / count..program.len() * (part + 1) / count])
        .collect()
}

fn fired_since(report: &ModeReport, before: &FiredBodies) -> FiredBodies {
    report
        .fired
        .iter()
        .filter_map(|(body, count)| {
            let earlier = before.get(body).copied().unwrap_or(0);
            (*count > earlier).then(|| (body.clone(), count - earlier))
        })
        .collect()
}

fn choice(seed: u64, salt: u64, bound: usize) -> usize {
    let mixed = (seed ^ salt.rotate_left(32)).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32;
    let bound = u64::try_from(bound).expect("a choice has fewer than 2^64 options");
    usize::try_from(mixed % bound).expect("a choice below a usize bound fits a usize")
}

fn label(mode: &'static str, seed: u64) -> TraceLabel {
    TraceLabel {
        mode,
        source: SEED,
        number: seed,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Boundary {
    Soft,
    Revert,
    Hard,
    Spawn,
    Reopen,
}

impl Boundary {
    fn situation(self) -> &'static str {
        match self {
            Boundary::Soft => SOFT_CHECKPOINT,
            Boundary::Revert => REVERT,
            Boundary::Hard => HARD_CHECKPOINT,
            Boundary::Spawn => SPAWN,
            Boundary::Reopen => REOPEN,
        }
    }
}

fn arrangement(seed: u64) -> [Boundary; 5] {
    let mut blocks: Vec<&[Boundary]> =
        vec![&[Boundary::Soft, Boundary::Revert], &[Boundary::Hard], &[Boundary::Spawn], &[
            Boundary::Reopen,
        ]];
    let mut index = usize::try_from(seed % 24).expect("a remainder below 24 fits a usize");
    let mut ordered = Vec::with_capacity(5);
    for remaining in (1..=blocks.len()).rev() {
        let arrangements_of_rest: usize = (1..remaining).product();
        ordered.extend_from_slice(blocks.remove(index / arrangements_of_rest));
        index %= arrangements_of_rest;
    }
    <[Boundary; 5]>::try_from(ordered).expect("the four blocks hold five boundaries")
}

async fn internal_steps_seed(
    seed: u64,
    matcher: &TestMatch,
    driver: &mut ModeReport,
    tally: &mut LifecycleTally,
) {
    let context = format!("LC-01 seed {seed}");
    let program = generate_program(seed, OPERATIONS_PER_TRACE);
    let installed = installed_continuations(&program);
    let installs = installs_of(&program);
    let universe = Universe::of(&program);
    let parts = segments(&program, LC_01_SEGMENTS.len());
    let boundaries = arrangement(seed);
    let directory = StoreDirectory::create("internal-steps");
    let (mut manager, mut space) = open_play(&directory, &context).await;
    let mut reference = TestReference::new(matcher);
    let mut soft_checkpoint = None;
    let completed = 'seed: {
        'segments: for (index, part) in parts.iter().enumerate() {
            let segment_label = label(LC_01_SEGMENTS[index], seed);
            if !run_steps(
                &space,
                &mut reference,
                part,
                &installed,
                REISSUE_DEPTH_LIMIT,
                segment_label,
                driver,
            )
            .await
            {
                break 'seed false;
            }
            let Some(boundary) = boundaries.get(index).copied() else {
                break 'segments;
            };
            let at = format!("{context} boundary {} ({boundary:?})", index + 1);
            if matches!(boundary, Boundary::Hard | Boundary::Spawn | Boundary::Reopen) &&
                !reference.contents().data.is_empty()
            {
                tally.cover(REBASE_OVER_DATA);
            }
            match boundary {
                Boundary::Soft => {
                    let checkpoint = space.create_soft_checkpoint().await;
                    if !observe_and_check(&space, &universe, reference.contents(), tally, || {
                        format!("{at}: after the soft checkpoint")
                    })
                    .await
                    {
                        break 'seed false;
                    }
                    soft_checkpoint = Some((checkpoint, reference.contents().clone()));
                }
                Boundary::Revert => {
                    let Some((checkpoint, snapshot)) = soft_checkpoint.take() else {
                        tally.check(false, || format!("{at}: no soft checkpoint precedes it"));
                        break 'seed false;
                    };
                    if snapshot != *reference.contents() {
                        tally.cover(REVERT_CHANGING_CONTENTS);
                    }
                    if succeeded(tally, space.revert_to_soft_checkpoint(checkpoint).await, || {
                        format!("{at}: revert_to_soft_checkpoint")
                    })
                    .is_none()
                    {
                        break 'seed false;
                    }
                    if !observe_and_check(&space, &universe, &snapshot, tally, || {
                        format!("{at}: after the revert")
                    })
                    .await
                    {
                        break 'seed false;
                    }
                    reference = reference_holding(matcher, &snapshot);
                }
                Boundary::Hard => {
                    let Some(checkpoint) =
                        succeeded(tally, space.create_checkpoint().await, || {
                            format!("{at}: create_checkpoint")
                        })
                    else {
                        break 'seed false;
                    };
                    if !observe_and_check(&space, &universe, reference.contents(), tally, || {
                        format!("{at}: after the hard checkpoint at {}", checkpoint.root)
                    })
                    .await
                    {
                        break 'seed false;
                    }
                }
                Boundary::Spawn => {
                    if succeeded(tally, space.create_checkpoint().await, || {
                        format!("{at}: create_checkpoint before the spawn")
                    })
                    .is_none()
                    {
                        break 'seed false;
                    }
                    let Some(spawned) = succeeded(tally, space.spawn(), || format!("{at}: spawn"))
                    else {
                        break 'seed false;
                    };
                    space = spawned;
                    if !installed_again(&space, &installs, tally, &at).await {
                        break 'seed false;
                    }
                    if !observe_and_check(&space, &universe, reference.contents(), tally, || {
                        format!("{at}: the spawned space")
                    })
                    .await
                    {
                        break 'seed false;
                    }
                }
                Boundary::Reopen => {
                    let Some(checkpoint) =
                        succeeded(tally, space.create_checkpoint().await, || {
                            format!("{at}: create_checkpoint before the reopen")
                        })
                    else {
                        break 'seed false;
                    };
                    let view_root = checkpoint.root;
                    let mut published_root = view_root.clone();
                    if seed % 2 == 1 {
                        let Some(sibling) = succeeded(tally, space.spawn(), || {
                            format!("{at}: spawn of the sibling")
                        }) else {
                            break 'seed false;
                        };
                        if !installed_again(&sibling, &installs, tally, &at).await {
                            break 'seed false;
                        }
                        if !observe_and_check(
                            &sibling,
                            &universe,
                            reference.contents(),
                            tally,
                            || format!("{at}: the spawned sibling"),
                        )
                        .await
                        {
                            break 'seed false;
                        }
                        let mut sibling_reference =
                            reference_holding(matcher, reference.contents());
                        if !run_steps(
                            &sibling,
                            &mut sibling_reference,
                            parts[index + 1],
                            &installed,
                            REISSUE_DEPTH_LIMIT,
                            label(LC_01_SIBLING, seed),
                            driver,
                        )
                        .await
                        {
                            break 'seed false;
                        }
                        let Some(sibling_checkpoint) =
                            succeeded(tally, sibling.create_checkpoint().await, || {
                                format!("{at}: create_checkpoint of the sibling")
                            })
                        else {
                            break 'seed false;
                        };
                        if sibling_checkpoint.root != view_root &&
                            sibling_reference.contents() != reference.contents()
                        {
                            tally.cover(REOPEN_AT_ANOTHER_ROOT);
                        }
                        published_root = sibling_checkpoint.root;
                    }
                    (manager, space) = reopen_play(&directory, manager, space, &context).await;
                    let reopened_root = space.get_root().await;
                    if !tally.check(reopened_root == published_root, || {
                        format!(
                            "{at}: the store reopened at {reopened_root} and its last published \
                             root is {published_root}"
                        )
                    }) {
                        break 'seed false;
                    }
                    if succeeded(tally, space.reset(&view_root).await, || {
                        format!("{at}: reset to the root the view last held, {view_root}")
                    })
                    .is_none()
                    {
                        break 'seed false;
                    }
                    if !installed_again(&space, &installs, tally, &at).await {
                        break 'seed false;
                    }
                    if !observe_and_check(&space, &universe, reference.contents(), tally, || {
                        format!("{at}: after the reopen and the reset to {view_root}")
                    })
                    .await
                    {
                        break 'seed false;
                    }
                }
            }
            tally.cover(boundary.situation());
        }
        true
    };
    drop(space);
    finish_store(directory, manager, &context, tally).await;
    if completed {
        tally.completed_seeds += 1;
    }
}

async fn run_internal_steps() -> LifecycleReport {
    let mut driver = ModeReport::default();
    let mut tally = LifecycleTally::default();
    for seed in LIFECYCLE_SEEDS {
        internal_steps_seed(seed, &GuardingMatch, &mut driver, &mut tally).await;
    }
    LifecycleReport {
        drivers: BTreeMap::from([("play", driver)]),
        tally,
    }
}

async fn reset_seed(
    seed: u64,
    matcher: &TestMatch,
    driver: &mut ModeReport,
    tally: &mut LifecycleTally,
) {
    let context = format!("LC-02 seed {seed}");
    let program = generate_program(seed, OPERATIONS_PER_TRACE);
    let installed = installed_continuations(&program);
    let installs_only = holding_installs_only(matcher, &installs_of(&program));
    let universe = Universe::of(&program);
    let parts = segments(&program, LC_02_SEGMENTS.len());
    let directory = StoreDirectory::create("resets");
    let (manager, space) = open_play(&directory, &context).await;
    let genesis_root = space.get_root().await;
    let mut recorded: Vec<(Blake2b256Hash, TestContents)> = Vec::with_capacity(parts.len() + 1);
    recorded.push((genesis_root.clone(), installs_only.clone()));
    let mut reference = TestReference::new(matcher);
    let completed = 'seed: {
        for (index, part) in parts.iter().enumerate() {
            if !run_steps(
                &space,
                &mut reference,
                part,
                &installed,
                REISSUE_DEPTH_LIMIT,
                label(LC_02_SEGMENTS[index], seed),
                driver,
            )
            .await
            {
                break 'seed false;
            }
            let at = format!("{context} boundary {}", index + 1);
            let Some(checkpoint) = succeeded(tally, space.create_checkpoint().await, || {
                format!("{at}: create_checkpoint")
            }) else {
                break 'seed false;
            };
            let root = checkpoint.root;
            if !observe_and_check(&space, &universe, reference.contents(), tally, || {
                format!("{at}: after the checkpoint at {root}")
            })
            .await
            {
                break 'seed false;
            }
            match recorded.iter().find(|(known, _)| *known == root) {
                Some((_, contents)) => {
                    if !tally.check(contents == reference.contents(), || {
                        format!(
                            "{at}: the root {root} was returned for {contents:?} and again for \
                             {:?}",
                            reference.contents()
                        )
                    }) {
                        break 'seed false;
                    }
                }
                None => recorded.push((root, reference.contents().clone())),
            }
            let salt = u64::try_from(index).expect("a segment index fits a u64");
            if index + 1 < parts.len() && choice(seed, salt, 2) == 0 {
                let (target, contents) = recorded[choice(seed, 16 + salt, recorded.len())].clone();
                if contents != *reference.contents() {
                    tally.cover(MIDRUN_RESET_CHANGING_CONTENTS);
                }
                if target == genesis_root {
                    tally.cover(MIDRUN_RESET_TO_GENESIS);
                }
                if !reset_and_check(&space, &universe, &target, &contents, tally, &at).await {
                    break 'seed false;
                }
                reference = reference_holding(matcher, &contents);
                tally.cover(MIDRUN_RESET);
            }
        }
        let offset = choice(seed, 64, recorded.len());
        for step in 0..recorded.len() {
            let (target, contents) = &recorded[(offset + step) % recorded.len()];
            if !reset_and_check(&space, &universe, target, contents, tally, &context).await {
                break 'seed false;
            }
            tally.cover(SWEEP_RESET);
        }
        let (_, last_swept) = &recorded[(offset + recorded.len() - 1) % recorded.len()];
        if without_installs(last_swept, &installed) != TestContents::default() {
            tally.cover(CLEAR_OVER_ITEMS);
        }
        if succeeded(tally, space.clear().await, || format!("{context}: clear")).is_none() {
            break 'seed false;
        }
        if !observe_and_check(&space, &universe, &installs_only, tally, || {
            format!("{context}: after the clear")
        })
        .await
        {
            break 'seed false;
        }
        let cleared_root = space.get_root().await;
        tally.check(cleared_root == genesis_root, || {
            format!(
                "{context}: the clear left the root {cleared_root} and the store genesis is \
                 {genesis_root}"
            )
        })
    };
    drop(space);
    finish_store(directory, manager, &context, tally).await;
    if completed {
        tally.completed_seeds += 1;
    }
}

async fn run_resets() -> LifecycleReport {
    let mut driver = ModeReport::default();
    let mut tally = LifecycleTally::default();
    for seed in LIFECYCLE_SEEDS {
        reset_seed(seed, &GuardingMatch, &mut driver, &mut tally).await;
    }
    LifecycleReport {
        drivers: BTreeMap::from([("play", driver)]),
        tally,
    }
}

struct Rebuild<'r> {
    start: &'r TestContents,
    operations: &'r [TestOperation],
    label: TraceLabel,
}

async fn rebuild_and_checkpoint(
    space: &Space,
    matcher: &TestMatch,
    rebuild: Rebuild<'_>,
    installed: &BTreeSet<GuardedContinuation>,
    driver: &mut ModeReport,
    tally: &mut LifecycleTally,
) -> Option<(Blake2b256Hash, TestContents)> {
    let at = rebuild.label.to_string();
    let mut reference = reference_holding(matcher, rebuild.start);
    let completed = run_steps(
        space,
        &mut reference,
        rebuild.operations,
        installed,
        REISSUE_DEPTH_LIMIT,
        rebuild.label,
        driver,
    )
    .await;
    if !tally.check(completed, || format!("{at}: the lockstep rebuild stopped")) {
        return None;
    }
    let checkpoint =
        succeeded(tally, space.create_checkpoint().await, || format!("{at}: create_checkpoint"))?;
    Some((checkpoint.root, reference.contents().clone()))
}

fn equal_pair(
    tally: &mut LifecycleTally,
    at: &str,
    contents: (&TestContents, &TestContents),
    roots: (&Blake2b256Hash, &Blake2b256Hash),
) -> bool {
    tally.check(contents.0 == contents.1, || {
        format!("{at}: the rebuild reached {:?} and not {:?}", contents.0, contents.1)
    }) && tally.check(roots.0 == roots.1, || {
        format!("{at}: equal contents gave the roots {} and {}", roots.0, roots.1)
    })
}

fn different_pair(
    tally: &mut LifecycleTally,
    at: &str,
    contents: (&TestContents, &TestContents),
    roots: (&Blake2b256Hash, &Blake2b256Hash),
) -> bool {
    tally.check(contents.0 != contents.1, || {
        format!("{at}: the differing rebuild reached the contents {:?}", contents.1)
    }) && tally.check(roots.0 != roots.1, || {
        format!(
            "{at}: the different contents {:?} and {:?} gave the same root {}",
            contents.0, contents.1, roots.0
        )
    })
}

fn differing_operations(stored: &[TestOperation], seed: u64) -> (Vec<TestOperation>, &'static str) {
    let data: Vec<usize> = stored
        .iter()
        .enumerate()
        .filter(|(_, operation)| matches!(operation, Operation::Produce { .. }))
        .map(|(position, _)| position)
        .collect();
    let receives: Vec<usize> = stored
        .iter()
        .enumerate()
        .filter(|(_, operation)| matches!(operation, Operation::Consume { .. }))
        .map(|(position, _)| position)
        .collect();
    let preferred = match seed % 2 {
        0 => [&data, &receives],
        _ => [&receives, &data],
    };
    let mut differing = stored.to_vec();
    let difference = match preferred
        .into_iter()
        .find(|positions| !positions.is_empty())
    {
        Some(positions) => match differing.remove(positions[choice(seed, 5, positions.len())]) {
            Operation::Produce { .. } => DATUM_FEWER,
            Operation::Consume { .. } | Operation::Install { .. } => CONTINUATION_FEWER,
        },
        None => {
            differing.push(Operation::Produce {
                channel: FRESH_CHANNEL.to_string(),
                datum: "1".to_string(),
                persistent: false,
            });
            DATUM_MORE
        }
    };
    (differing, difference)
}

struct RootRecord {
    seed: u64,
    installs: TestContents,
    stored: TestContents,
    root: Blake2b256Hash,
}

struct RootDrivers<'d> {
    store_x: &'d mut ModeReport,
    store_y: &'d mut ModeReport,
}

async fn root_seed(
    seed: u64,
    matcher: &TestMatch,
    drivers: RootDrivers<'_>,
    tally: &mut LifecycleTally,
    records: &mut Vec<RootRecord>,
) {
    let context = format!("LC-03 seed {seed}");
    let program = generate_program(seed, OPERATIONS_PER_TRACE);
    let installed = installed_continuations(&program);
    let installs = installs_of(&program);
    let installs_only = holding_installs_only(matcher, &installs);
    let empty = TestContents::default();
    let x_directory = StoreDirectory::create("roots-x");
    let y_directory = StoreDirectory::create("roots-y");
    let (mut x_manager, mut x_space) = open_play(&x_directory, &context).await;
    let (mut y_manager, mut y_space) = open_play(&y_directory, &context).await;
    let completed = 'seed: {
        let mut x_reference = TestReference::new(matcher);
        if !run_steps(
            &x_space,
            &mut x_reference,
            &program,
            &installed,
            REISSUE_DEPTH_LIMIT,
            label(LC_03_PLAY, seed),
            drivers.store_x,
        )
        .await
        {
            break 'seed false;
        }
        let Some(x_checkpoint) = succeeded(tally, x_space.create_checkpoint().await, || {
            format!("{context}: create_checkpoint on store X")
        }) else {
            break 'seed false;
        };
        let reached = x_reference.contents().clone();
        let reached_root = x_checkpoint.root;
        let stored = operations_holding(&reached, &installed);
        let (differing, difference) = differing_operations(&stored, seed);
        let ascending: Vec<TestOperation> = installs.iter().chain(&stored).cloned().collect();
        let descending: Vec<TestOperation> = stored.iter().rev().cloned().collect();
        let mut rotated_stored = stored.clone();
        if !rotated_stored.is_empty() {
            let shift = choice(seed, 3, rotated_stored.len());
            rotated_stored.rotate_left(shift);
        }
        let rotated: Vec<TestOperation> = installs.iter().chain(&rotated_stored).cloned().collect();

        let Some((ascending_root, ascending_contents)) = rebuild_and_checkpoint(
            &y_space,
            matcher,
            Rebuild {
                start: &empty,
                operations: &ascending,
                label: label(LC_03_ASCENDING, seed),
            },
            &installed,
            drivers.store_y,
            tally,
        )
        .await
        else {
            break 'seed false;
        };
        if !equal_pair(
            tally,
            &format!("{context} ascending rebuild"),
            (&ascending_contents, &reached),
            (&ascending_root, &reached_root),
        ) {
            break 'seed false;
        }
        tally.cover(EQUAL_ASCENDING);

        if succeeded(tally, y_space.clear().await, || format!("{context}: clear of store Y"))
            .is_none()
        {
            break 'seed false;
        }
        let Some((descending_root, descending_contents)) = rebuild_and_checkpoint(
            &y_space,
            matcher,
            Rebuild {
                start: &installs_only,
                operations: &descending,
                label: label(LC_03_DESCENDING, seed),
            },
            &installed,
            drivers.store_y,
            tally,
        )
        .await
        else {
            break 'seed false;
        };
        if !equal_pair(
            tally,
            &format!("{context} descending rebuild"),
            (&descending_contents, &reached),
            (&descending_root, &reached_root),
        ) {
            break 'seed false;
        }
        tally.cover(EQUAL_DESCENDING);

        if succeeded(tally, y_space.clear().await, || format!("{context}: clear of store Y"))
            .is_none()
        {
            break 'seed false;
        }
        let Some((differing_root, differing_contents)) = rebuild_and_checkpoint(
            &y_space,
            matcher,
            Rebuild {
                start: &installs_only,
                operations: &differing,
                label: label(LC_03_DIFFERING, seed),
            },
            &installed,
            drivers.store_y,
            tally,
        )
        .await
        else {
            break 'seed false;
        };
        if !different_pair(
            tally,
            &format!("{context} differing rebuild"),
            (&reached, &differing_contents),
            (&reached_root, &differing_root),
        ) {
            break 'seed false;
        }
        tally.cover(difference);

        (x_manager, x_space) = reopen_play(&x_directory, x_manager, x_space, &context).await;
        (y_manager, y_space) = reopen_play(&y_directory, y_manager, y_space, &context).await;
        let x_root = x_space.get_root().await;
        let y_root = y_space.get_root().await;
        if !(tally.check(x_root == reached_root, || {
            format!("{context}: store X reopened at {x_root} and published {reached_root} last")
        }) && tally.check(y_root == differing_root, || {
            format!("{context}: store Y reopened at {y_root} and published {differing_root} last")
        })) {
            break 'seed false;
        }
        tally.cover(REOPENED_AT_LAST_ROOT);

        if succeeded(tally, y_space.clear().await, || {
            format!("{context}: clear of the reopened store Y")
        })
        .is_none()
        {
            break 'seed false;
        }
        let Some((rotated_root, rotated_contents)) = rebuild_and_checkpoint(
            &y_space,
            matcher,
            Rebuild {
                start: &empty,
                operations: &rotated,
                label: label(LC_03_ROTATED, seed),
            },
            &installed,
            drivers.store_y,
            tally,
        )
        .await
        else {
            break 'seed false;
        };
        if !equal_pair(
            tally,
            &format!("{context} rotated rebuild after reopen"),
            (&rotated_contents, &reached),
            (&rotated_root, &reached_root),
        ) {
            break 'seed false;
        }
        tally.cover(EQUAL_AFTER_REOPEN);

        if succeeded(tally, y_space.clear().await, || {
            format!("{context}: second clear of the reopened store Y")
        })
        .is_none()
        {
            break 'seed false;
        }
        let Some((again_root, again_contents)) = rebuild_and_checkpoint(
            &y_space,
            matcher,
            Rebuild {
                start: &installs_only,
                operations: &differing,
                label: label(LC_03_DIFFERING_AFTER_REOPEN, seed),
            },
            &installed,
            drivers.store_y,
            tally,
        )
        .await
        else {
            break 'seed false;
        };
        if !(equal_pair(
            tally,
            &format!("{context} differing rebuild after reopen"),
            (&again_contents, &differing_contents),
            (&again_root, &differing_root),
        ) && different_pair(
            tally,
            &format!("{context} differing rebuild after reopen"),
            (&reached, &again_contents),
            (&reached_root, &again_root),
        )) {
            break 'seed false;
        }
        tally.cover(DIFFERENT_AFTER_REOPEN);

        records.push(RootRecord {
            seed,
            installs: installs_only.clone(),
            stored: without_installs(&reached, &installed),
            root: reached_root,
        });
        records.push(RootRecord {
            seed,
            installs: installs_only,
            stored: without_installs(&differing_contents, &installed),
            root: differing_root,
        });
        true
    };
    drop(x_space);
    drop(y_space);
    finish_store(x_directory, x_manager, &context, tally).await;
    finish_store(y_directory, y_manager, &context, tally).await;
    if completed {
        tally.completed_seeds += 1;
    }
}

fn compare_across_seeds(records: &[RootRecord], tally: &mut LifecycleTally) {
    for (position, first) in records.iter().enumerate() {
        for second in records[position + 1..]
            .iter()
            .filter(|second| second.seed != first.seed && second.installs == first.installs)
        {
            tally.check((first.stored == second.stored) == (first.root == second.root), || {
                format!(
                    "LC-03 seeds {} and {}: the stored contents {:?} and {:?} gave the roots {} \
                     and {}",
                    first.seed, second.seed, first.stored, second.stored, first.root, second.root
                )
            });
            tally.cover(ACROSS_SEEDS);
        }
    }
}

async fn run_roots() -> LifecycleReport {
    let mut store_x = ModeReport::default();
    let mut store_y = ModeReport::default();
    let mut tally = LifecycleTally::default();
    let mut records = Vec::with_capacity(2 * ROOT_SEEDS.count());
    for seed in ROOT_SEEDS {
        let drivers = RootDrivers {
            store_x: &mut store_x,
            store_y: &mut store_y,
        };
        root_seed(seed, &GuardingMatch, drivers, &mut tally, &mut records).await;
    }
    compare_across_seeds(&records, &mut tally);
    LifecycleReport {
        drivers: BTreeMap::from([("store X", store_x), ("store Y", store_y)]),
        tally,
    }
}

struct ReplayDrivers<'d> {
    play: &'d mut ModeReport,
    replay: &'d mut ModeReport,
}

async fn replay_seed(
    seed: u64,
    matcher: &TestMatch,
    drivers: ReplayDrivers<'_>,
    tally: &mut LifecycleTally,
) {
    let context = format!("LC-04 seed {seed}");
    let program = generate_program(seed, OPERATIONS_PER_TRACE);
    let installed = installed_continuations(&program);
    let installs = installs_of(&program);
    let universe = Universe::of(&program);
    let blocks = segments(&program, LC_04_PLAY_BLOCKS.len());
    let spawn_after = choice(seed, 7, blocks.len() - 1);
    let reopen_after = (spawn_after + 1 + choice(seed, 8, blocks.len() - 2)) % (blocks.len() - 1);
    let play_directory = StoreDirectory::create("replay-source");
    let replay_directory = StoreDirectory::create("replay-target");
    let (play_manager, play) = open_play(&play_directory, &context).await;
    let (mut replay_manager, mut replay) = {
        let (manager, unused_play, replay) = open_pair(&replay_directory, &context).await;
        drop(unused_play);
        (manager, replay)
    };
    let mut play_reference = TestReference::new(matcher);
    let mut replay_reference = TestReference::new(matcher);
    let completed = 'seed: {
        let mut start_root = play.get_root().await;
        let replay_root = replay.get_root().await;
        if !tally.check(replay_root == start_root, || {
            format!("{context}: the two stores start at {start_root} and {replay_root}")
        }) {
            break 'seed false;
        }
        'blocks: for (index, block) in blocks.iter().enumerate() {
            let at = format!("{context} block {}", index + 1);
            let play_before = drivers.play.fired.clone();
            if !run_steps(
                &play,
                &mut play_reference,
                block,
                &installed,
                REISSUE_DEPTH_LIMIT,
                label(LC_04_PLAY_BLOCKS[index], seed),
                drivers.play,
            )
            .await
            {
                break 'seed false;
            }
            let play_fired = fired_since(drivers.play, &play_before);
            let Some(checkpoint) = succeeded(tally, play.create_checkpoint().await, || {
                format!("{at}: create_checkpoint of the play")
            }) else {
                break 'seed false;
            };
            if !observe_and_check(&play, &universe, play_reference.contents(), tally, || {
                format!("{at}: the play store after its checkpoint")
            })
            .await
            {
                break 'seed false;
            }
            if succeeded(
                tally,
                replay
                    .rig_and_reset(start_root.clone(), checkpoint.log)
                    .await,
                || format!("{at}: rig_and_reset to {start_root}"),
            )
            .is_none()
            {
                break 'seed false;
            }
            if !observe_and_check(&replay, &universe, replay_reference.contents(), tally, || {
                format!("{at}: the replay store after rig_and_reset to {start_root}")
            })
            .await
            {
                break 'seed false;
            }
            let replay_before = drivers.replay.fired.clone();
            if !run_steps(
                &replay,
                &mut replay_reference,
                block,
                &installed,
                REISSUE_DEPTH_LIMIT,
                label(LC_04_REPLAY_BLOCKS[index], seed),
                drivers.replay,
            )
            .await
            {
                break 'seed false;
            }
            let replay_fired = fired_since(drivers.replay, &replay_before);
            if succeeded(tally, replay.check_replay_data().await, || {
                format!("{at}: check_replay_data")
            })
            .is_none()
            {
                break 'seed false;
            }
            let Some(replay_checkpoint) =
                succeeded(tally, replay.create_checkpoint().await, || {
                    format!("{at}: create_checkpoint of the replay")
                })
            else {
                break 'seed false;
            };
            let roots_agree = tally.check(replay_checkpoint.root == checkpoint.root, || {
                format!(
                    "{at}: the play checkpoint is {} and the replay checkpoint is {}",
                    checkpoint.root, replay_checkpoint.root
                )
            });
            let results_agree = tally.check(replay_fired == play_fired, || {
                format!("{at}: the play fired {play_fired:?} and the replay fired {replay_fired:?}")
            });
            let contents_agree =
                tally.check(replay_reference.contents() == play_reference.contents(), || {
                    format!(
                        "{at}: the play reached {:?} and the replay reached {:?}",
                        play_reference.contents(),
                        replay_reference.contents()
                    )
                });
            if !(roots_agree && results_agree && contents_agree) {
                break 'seed false;
            }
            if !observe_and_check(&replay, &universe, replay_reference.contents(), tally, || {
                format!("{at}: the replay store after its checkpoint")
            })
            .await
            {
                break 'seed false;
            }
            tally.cover(BLOCK_COMPARED);
            if !play_fired.is_empty() {
                tally.cover(BLOCK_FIRED);
            }
            if index > 0 {
                tally.cover(BLOCK_FROM_PUBLISHED_ROOT);
            }
            start_root = checkpoint.root;
            if index + 1 == blocks.len() {
                break 'blocks;
            }
            if index == spawn_after {
                let Some(spawned) =
                    succeeded(tally, replay.spawn(), || format!("{at}: spawn of the replay space"))
                else {
                    break 'seed false;
                };
                replay = spawned;
                if !installed_again(&replay, &installs, tally, &at).await {
                    break 'seed false;
                }
                if !observe_and_check(
                    &replay,
                    &universe,
                    replay_reference.contents(),
                    tally,
                    || format!("{at}: the spawned replay space"),
                )
                .await
                {
                    break 'seed false;
                }
                tally.cover(REPLAY_SPAWN);
            }
            if index == reopen_after {
                (replay_manager, replay) =
                    reopen_replay(&replay_directory, replay_manager, replay, &context).await;
                let reopened_root = replay.get_root().await;
                if !tally.check(reopened_root == start_root, || {
                    format!(
                        "{at}: the replay store reopened at {reopened_root} and published \
                         {start_root} last"
                    )
                }) {
                    break 'seed false;
                }
                if !installed_again(&replay, &installs, tally, &at).await {
                    break 'seed false;
                }
                if !observe_and_check(
                    &replay,
                    &universe,
                    replay_reference.contents(),
                    tally,
                    || format!("{at}: the reopened replay store"),
                )
                .await
                {
                    break 'seed false;
                }
                tally.cover(REPLAY_REOPEN);
            }
        }
        true
    };
    drop(play);
    drop(replay);
    finish_store(play_directory, play_manager, &context, tally).await;
    finish_store(replay_directory, replay_manager, &context, tally).await;
    if completed {
        tally.completed_seeds += 1;
    }
}

async fn run_replays() -> LifecycleReport {
    let mut play = ModeReport::default();
    let mut replay = ModeReport::default();
    let mut tally = LifecycleTally::default();
    for seed in LIFECYCLE_SEEDS {
        let drivers = ReplayDrivers {
            play: &mut play,
            replay: &mut replay,
        };
        replay_seed(seed, &GuardingMatch, drivers, &mut tally).await;
    }
    LifecycleReport {
        drivers: BTreeMap::from([("play", play), ("replay", replay)]),
        tally,
    }
}

#[derive(Default)]
struct PairStores {
    open: Option<(StoreDirectory, Manager)>,
    closed: usize,
    violations: Vec<String>,
}

async fn retire(stores: &RefCell<PairStores>) {
    let open = stores.borrow_mut().open.take();
    if let Some((directory, manager)) = open {
        close(manager, "RC").await;
        let violation = directory.durable_only_violation();
        directory.remove();
        let mut ledger = stores.borrow_mut();
        ledger.closed += 1;
        ledger.violations.extend(violation);
    }
}

struct DurableConformance {
    report: ConformanceReport,
    stores: usize,
    store_violations: Vec<String>,
}

async fn run_durable_conformance() -> DurableConformance {
    let plan = ConformancePlan {
        trace_seeds: TRACE_SEEDS,
        operations_per_trace: OPERATIONS_PER_TRACE,
        staged_seeds: STAGED_SEEDS,
        reissue_depth_limit: REISSUE_DEPTH_LIMIT,
    };
    let stores = RefCell::new(PairStores::default());
    let factory = async || {
        retire(&stores).await;
        let directory = StoreDirectory::create("reference-conformance");
        let (manager, play, replay) = open_pair(&directory, "RC").await;
        stores.borrow_mut().open = Some((directory, manager));
        SpacePair {
            play: Box::new(play),
            replay: Box::new(replay),
        }
    };
    let report = run_conformance(factory, &GuardingMatch, &plan).await;
    retire(&stores).await;
    let ledger = stores.into_inner();
    DurableConformance {
        report,
        stores: ledger.closed,
        store_violations: ledger.violations,
    }
}

fn durable_conformance() -> &'static DurableConformance {
    static RUN: OnceLock<DurableConformance> = OnceLock::new();
    RUN.get_or_init(|| runtime().block_on(run_durable_conformance()))
}

fn modes(report: &ConformanceReport) -> [(&'static str, &ModeReport); 2] {
    [("play", &report.play), ("replay", &report.replay)]
}

fn staged_modes(report: &ConformanceReport) -> [(&'static str, &StagedReport); 2] {
    [("staged play", &report.staged_play), ("staged replay", &report.staged_replay)]
}

fn assert_property(name: &str, tally: &PropertyTally) {
    assert!(tally.checks > 0, "{name}: no check ran");
    assert_eq!(
        tally.violations, 0,
        "{name}: {} of {} checks failed; the first failures are {:#?}",
        tally.violations, tally.checks, tally.first_violations
    );
}

fn assert_durable_run(run: &DurableConformance) {
    assert_eq!(
        run.stores,
        TRACE_SEEDS.count() + STAGED_SEEDS.count(),
        "every space pair runs on a durable store of its own"
    );
    assert!(
        run.store_violations.is_empty(),
        "a durable store wrote outside its durable directory or holds no catalog: {:#?}",
        run.store_violations
    );
    for (mode, mode_report) in modes(&run.report) {
        assert!(
            mode_report.failures.is_empty(),
            "{mode}: the driver could not complete: {:#?}",
            mode_report.failures
        );
        assert_eq!(
            mode_report.completed_traces,
            TRACE_SEEDS.count(),
            "{mode}: every seed runs to the end of its program"
        );
        assert_eq!(mode_report.traces, mode_report.completed_traces);
    }
}

fn print_lifecycle(row: &str, report: &LifecycleReport) {
    for (role, driver) in &report.drivers {
        println!(
            "{row} {role}: {} steps, {} reissued, {} comms, {} rests",
            driver.steps, driver.reissued_steps, driver.comms, driver.rests
        );
    }
    println!(
        "{row}: {} lifecycle checks, {} violations, {} seeds completed, coverage {:?}",
        report.tally.checks,
        report.tally.violations,
        report.tally.completed_seeds,
        report.tally.coverage
    );
}

fn assert_lifecycle(row: &str, report: &LifecycleReport, seeds: usize, situations: &[&str]) {
    for (role, driver) in &report.drivers {
        assert!(
            driver.failures.is_empty(),
            "{row} {role}: the driver could not complete: {:#?}",
            driver.failures
        );
        assert_property(&format!("{row} {role} membership"), &driver.membership);
        assert_property(&format!("{row} {role} enabled sets"), &driver.enabled_sets);
        assert_property(&format!("{row} {role} contents"), &driver.contents);
    }
    let tally = &report.tally;
    assert!(tally.checks > 0, "{row}: no lifecycle check ran");
    assert_eq!(
        tally.violations, 0,
        "{row}: {} of {} lifecycle checks failed; the first failures are {:#?}",
        tally.violations, tally.checks, tally.first_violations
    );
    assert_eq!(tally.completed_seeds, seeds, "{row}: every seed runs to its end");
    let missing: Vec<&&str> = situations
        .iter()
        .filter(|situation| !tally.coverage.contains_key(**situation))
        .collect();
    assert!(
        missing.is_empty(),
        "{row}: no seed produced {missing:?}; the coverage is {:#?}",
        tally.coverage
    );
}

#[test]
fn rc_01_durable_comms_are_reference_members_and_rest_only_on_an_empty_set() {
    let run = durable_conformance();
    assert_durable_run(run);
    for (mode, mode_report) in modes(&run.report) {
        println!(
            "RC durable {mode}: {} steps, {} comms, {} rests, {} reissued",
            mode_report.steps, mode_report.comms, mode_report.rests, mode_report.reissued_steps
        );
        assert_property(&format!("RC-01 durable {mode}"), &mode_report.membership);
        assert!(
            mode_report.comms > 0 && mode_report.rests > 0,
            "{mode}: {} comms and {} rests",
            mode_report.comms,
            mode_report.rests
        );
        let choices: usize = mode_report
            .enabled_set_sizes
            .range(2..)
            .map(|(_, steps)| steps)
            .sum();
        assert!(choices > 0, "{mode}: no operation met an enabled set with two or more members");
    }
}

#[test]
fn rc_02_durable_enabled_rendezvous_equals_the_reference_set_and_is_empty_after_every_operation() {
    let run = durable_conformance();
    assert_durable_run(run);
    for (mode, mode_report) in modes(&run.report) {
        assert_property(&format!("RC-02 durable {mode}"), &mode_report.enabled_sets);
    }
    for (mode, staged) in staged_modes(&run.report) {
        assert_property(&format!("RC-02 durable {mode}"), &staged.enabled_sets);
        assert!(
            staged.non_empty_states > 0 && staged.members > staged.non_empty_states,
            "{mode}: the staged states enable too few rendezvous: {staged:#?}"
        );
        assert!(
            staged.repeated_occurrence_states > 0,
            "{mode}: no staged state enables rendezvous over repeated identical occurrences"
        );
    }
}

#[test]
fn rc_03_durable_contents_agree_per_channel_and_ordered_list_after_every_step() {
    let run = durable_conformance();
    assert_durable_run(run);
    for (mode, mode_report) in modes(&run.report) {
        assert_property(&format!("RC-03 durable {mode}"), &mode_report.contents);
    }
    for (mode, staged) in staged_modes(&run.report) {
        assert_property(&format!("RC-03 durable {mode}"), &staged.contents);
    }
}

#[test]
fn lc_01_internal_steps_keep_the_contents_and_a_revert_restores_the_soft_checkpoint() {
    let report = runtime().block_on(run_internal_steps());
    print_lifecycle("LC-01", &report);
    assert_lifecycle("LC-01", &report, LIFECYCLE_SEEDS.count(), &[
        SOFT_CHECKPOINT,
        REVERT,
        HARD_CHECKPOINT,
        SPAWN,
        REOPEN,
        REVERT_CHANGING_CONTENTS,
        REOPEN_AT_ANOTHER_ROOT,
        REBASE_OVER_DATA,
    ]);
}

#[test]
fn lc_02_a_reset_gives_the_contents_recorded_at_its_root_and_a_clear_gives_none() {
    let report = runtime().block_on(run_resets());
    print_lifecycle("LC-02", &report);
    assert_lifecycle("LC-02", &report, LIFECYCLE_SEEDS.count(), &[
        MIDRUN_RESET,
        MIDRUN_RESET_CHANGING_CONTENTS,
        MIDRUN_RESET_TO_GENESIS,
        SWEEP_RESET,
        CLEAR_OVER_ITEMS,
    ]);
}

#[test]
fn lc_03_equal_contents_give_equal_roots_and_different_contents_different_roots_across_reopen() {
    let report = runtime().block_on(run_roots());
    print_lifecycle("LC-03", &report);
    assert_lifecycle("LC-03", &report, ROOT_SEEDS.count(), &[
        EQUAL_ASCENDING,
        EQUAL_DESCENDING,
        EQUAL_AFTER_REOPEN,
        DATUM_FEWER,
        CONTINUATION_FEWER,
        DIFFERENT_AFTER_REOPEN,
        REOPENED_AT_LAST_ROOT,
        ACROSS_SEEDS,
    ]);
}

#[test]
fn lc_04_replaying_the_play_log_on_a_second_store_gives_the_same_results_contents_and_roots() {
    let report = runtime().block_on(run_replays());
    print_lifecycle("LC-04", &report);
    assert_lifecycle("LC-04", &report, LIFECYCLE_SEEDS.count(), &[
        BLOCK_COMPARED,
        BLOCK_FIRED,
        BLOCK_FROM_PUBLISHED_ROOT,
        REPLAY_SPAWN,
        REPLAY_REOPEN,
    ]);
}
