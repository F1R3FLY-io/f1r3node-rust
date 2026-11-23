use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use pathmap::arena_compact::ArenaCompactTree;
use pathmap::zipper::{
    TrieRefBorrowed, Zipper, ZipperForking, ZipperMoving, ZipperReadOnlySubtries, ZipperValues,
};
use proptest::prelude::*;
use proptest::test_runner::{RngAlgorithm, TestRng, TestRunner};

use super::*;

fn assert_mutation_unwind_child(case: &str, expected_diagnostic: &str) {
    let scratch = shared::rust::test_scratch::acquire("rspace-pathmap-mutation-unwind-");
    let marker = scratch.path().join("verified");
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--ignored",
            "--exact",
            "rspace::pathmap_mutation::tests::pathmap_mutation_unwind_child",
            "--nocapture",
        ])
        .env("RSPACE_PATHMAP_MUTATION_UNWIND_CASE", case)
        .env("RSPACE_PATHMAP_MUTATION_UNWIND_MARKER", &marker)
        .env_remove(shared::rust::test_process::ALLOW_EXPECTED_PROBE_CORE);
    let outcome = shared::rust::test_process::run_child_probe(
        &mut command,
        std::time::Duration::from_secs(30),
    )
    .expect("run the PathMap mutation unwind child");
    match outcome {
        shared::rust::test_process::ProbeOutcome::Failed(failure) => {
            assert_eq!(failure.kind, shared::rust::test_process::ProbeFailureKind::Panicked);
            assert!(failure.stderr.contains(expected_diagnostic), "{}", failure.stderr);
        }
        shared::rust::test_process::ProbeOutcome::Passed => {
            panic!("the PathMap mutation unwind child did not fail: {case}")
        }
    }
    assert_eq!(std::fs::read(marker).unwrap(), case.as_bytes());
}

fn mutation_unwind_marker() -> std::path::PathBuf {
    std::env::var_os("RSPACE_PATHMAP_MUTATION_UNWIND_MARKER")
        .expect("PathMap mutation unwind marker")
        .into()
}

#[test]
#[ignore = "isolated PathMap mutation unwind child"]
fn pathmap_mutation_unwind_child() {
    let Some(case) = std::env::var_os("RSPACE_PATHMAP_MUTATION_UNWIND_CASE") else {
        return;
    };
    let case = case
        .to_str()
        .expect("PathMap mutation unwind case is UTF-8");
    let mut parts = case.split(':');
    match parts.next().unwrap() {
        "virtual" => {
            let index = parts.next().unwrap().parse::<usize>().unwrap();
            assert!(parts.next().is_none());
            run_virtual_navigation_unwind_child(index, case);
        }
        "phase" => {
            let phase = match parts.next().unwrap() {
                "Parked" => ExtensionPhase::Parked,
                "Grafted" => ExtensionPhase::Grafted,
                "Restored" => ExtensionPhase::Restored,
                _ => panic!("unknown extension phase"),
            };
            let insert = parts.next().unwrap().parse::<bool>().unwrap();
            assert!(parts.next().is_none());
            run_phase_interruption_child(phase, insert, case);
        }
        "path" => {
            let shared = parts.next().unwrap().parse::<bool>().unwrap();
            assert!(parts.next().is_none());
            run_panicking_path_child(shared, case);
        }
        // Disabled with the move to PathMap 0.3.4: this case reproduced the
        // 0.2.2 empty-sentinel panic (PMU-006), which 0.3.4 fixes. The
        // histories now run in process in
        // raw_four_operation_create_history_creates_the_final_path.
        //
        // "upstream" => {
        //     let index = parts.next().unwrap().parse::<usize>().unwrap();
        //     assert!(parts.next().is_none());
        //     run_upstream_create_history_child(index, case);
        // }
        _ => panic!("unknown PathMap mutation unwind case: {case}"),
    }
}

struct StageObservation {
    interrupt: Option<ExtensionPhase>,
    events: Vec<(ExtensionPhase, Option<usize>)>,
}

thread_local! {
    static EXTENSION_OBSERVER: RefCell<Option<StageObservation>> = const { RefCell::new(None) };
}

pub(super) fn observe_extension_stage(phase: ExtensionPhase, count: Option<usize>) {
    let interrupt = EXTENSION_OBSERVER.with(|slot| {
        let mut observer = slot.borrow_mut();
        let Some(observer) = observer.as_mut() else {
            return false;
        };
        observer.events.push((phase, count));
        observer.interrupt == Some(phase)
    });
    if interrupt {
        panic!("bounded native extension interruption at {phase:?}");
    }
}

struct StageScope;

impl StageScope {
    fn new(interrupt: Option<ExtensionPhase>) -> Self {
        EXTENSION_OBSERVER.with(|slot| {
            assert!(slot.borrow().is_none());
            *slot.borrow_mut() = Some(StageObservation {
                interrupt,
                events: Vec::new(),
            });
        });
        Self
    }

    fn finish(self) -> Vec<(ExtensionPhase, Option<usize>)> {
        EXTENSION_OBSERVER.with(|slot| slot.borrow_mut().take().unwrap().events)
    }
}

impl Drop for StageScope {
    fn drop(&mut self) { EXTENSION_OBSERVER.with(|slot| *slot.borrow_mut() = None); }
}

#[derive(Default)]
struct PayloadCounts {
    clones: AtomicUsize,
    drops: AtomicUsize,
    disposals: AtomicUsize,
}

struct TrackedPayload {
    id: u64,
    identity: Box<u64>,
    counts: Option<Arc<PayloadCounts>>,
}

impl TrackedPayload {
    fn new(id: u64, counts: &Arc<PayloadCounts>) -> Self {
        Self {
            id,
            identity: Box::new(id),
            counts: Some(Arc::clone(counts)),
        }
    }

    fn identity(&self) -> usize { self.identity.as_ref() as *const u64 as usize }
}

impl Clone for TrackedPayload {
    fn clone(&self) -> Self {
        if let Some(counts) = &self.counts {
            counts.clones.fetch_add(1, Ordering::SeqCst);
        }
        Self {
            id: self.id,
            identity: Box::new(self.id),
            counts: self.counts.clone(),
        }
    }
}

impl Drop for TrackedPayload {
    fn drop(&mut self) {
        if let Some(counts) = &self.counts {
            counts.drops.fetch_add(1, Ordering::SeqCst);
        }
    }
}

#[derive(Clone, Copy)]
struct TrackedDispose;

impl DisposeValue<TrackedPayload> for TrackedDispose {
    fn dispose(&self, value: TrackedPayload) {
        value
            .counts
            .as_ref()
            .expect("synthetic barriers never enter the real payload sink")
            .disposals
            .fetch_add(1, Ordering::SeqCst);
        drop(value);
    }
}

struct TrackedBarrier;

impl TeardownBarrier<TrackedPayload> for TrackedBarrier {
    fn make_barrier() -> TrackedPayload {
        TrackedPayload {
            id: 0,
            identity: Box::new(0),
            counts: None,
        }
    }
}

type TrackedCursor<'map, 'path> =
    NativePathCursor<'map, 'path, TrackedPayload, TrackedDispose, TrackedBarrier>;

fn observe_tracked(map: &PathMap<TrackedPayload>) -> Observation {
    let mut observation = Observation::default();
    let mut cursor = map.read_zipper();
    loop {
        observation.prefixes.insert(cursor.path().to_vec());
        if let Some(value) = cursor.val() {
            observation.values.insert(cursor.path().to_vec(), value.id);
        }
        if let Some(byte) = cursor.child_mask().iter().next() {
            cursor.descend_to_byte(byte);
            continue;
        }
        loop {
            if cursor.at_root() {
                return observation;
            }
            let previous = *cursor.path().last().unwrap();
            assert!(cursor.ascend_byte());
            if let Some(byte) = cursor.child_mask().iter().find(|byte| *byte > previous) {
                cursor.descend_to_byte(byte);
                break;
            }
        }
    }
}

fn retire_tracked(mut map: PathMap<TrackedPayload>, mut count: usize) {
    let paths = observe_tracked(&map).values.into_keys().collect::<Vec<_>>();
    {
        let mut cursor = TrackedCursor::new_counted(&mut map, &[], &TrackedDispose, &mut count);
        for path in paths {
            cursor.move_to_path(&path);
            TrackedDispose.dispose(cursor.remove_val().unwrap());
        }
    }
    assert_eq!(count, 0);
    assert!(observe_tracked(&map).values.is_empty());
}

#[derive(Clone, Copy)]
struct TestDispose;

impl DisposeValue<u64> for TestDispose {
    fn dispose(&self, _: u64) {}
}

struct TestBarrier;

impl TeardownBarrier<u64> for TestBarrier {
    fn make_barrier() -> u64 { 0 }
}

type Cursor<'map, 'path> = NativePathCursor<'map, 'path, u64, TestDispose, TestBarrier>;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Observation {
    prefixes: BTreeSet<Vec<u8>>,
    values: BTreeMap<Vec<u8>, u64>,
}

impl Default for Observation {
    fn default() -> Self {
        Self {
            prefixes: BTreeSet::from([Vec::new()]),
            values: BTreeMap::new(),
        }
    }
}

impl Observation {
    fn create(&mut self, path: &[u8]) -> bool {
        let created = !self.prefixes.contains(path);
        for length in 0..=path.len() {
            self.prefixes.insert(path[..length].to_vec());
        }
        created
    }

    fn set(&mut self, path: &[u8], value: u64) -> Option<u64> {
        self.create(path);
        self.values.insert(path.to_vec(), value)
    }
}

fn observe(map: &PathMap<u64>) -> Observation {
    let mut observation = Observation::default();
    let mut cursor = map.read_zipper();
    loop {
        observation.prefixes.insert(cursor.path().to_vec());
        if let Some(value) = cursor.val() {
            observation.values.insert(cursor.path().to_vec(), *value);
        }
        if let Some(byte) = cursor.child_mask().iter().next() {
            cursor.descend_to_byte(byte);
            continue;
        }
        loop {
            if cursor.at_root() {
                return observation;
            }
            let previous = *cursor.path().last().unwrap();
            assert!(cursor.ascend_byte());
            if let Some(byte) = cursor.child_mask().iter().find(|byte| *byte > previous) {
                cursor.descend_to_byte(byte);
                break;
            }
        }
    }
}

fn observe_cursor(cursor: &mut Cursor<'_, '_>) -> Observation {
    let saved = cursor.path().to_vec();
    cursor.move_to_path(&[]);
    let mut observation = Observation::default();
    loop {
        observation.prefixes.insert(cursor.path().to_vec());
        if let Some(value) = cursor.val() {
            observation.values.insert(cursor.path().to_vec(), *value);
        }
        if cursor.descend_first_byte() {
            continue;
        }
        loop {
            if cursor.to_next_sibling_byte() {
                break;
            }
            if cursor.at_root() {
                cursor.move_to_path(&saved);
                return observation;
            }
            assert!(cursor.ascend_byte());
        }
    }
}

fn histories() -> [Vec<Vec<u8>>; 2] {
    [vec![vec![0], vec![178], vec![1], vec![178, 0]], vec![vec![1], vec![2], vec![3], vec![1, 0]]]
}

fn assert_read_selection(cursor: &Cursor<'_, '_>, model: &Observation, absolute: &[u8]) {
    let boundary_length = (0..=absolute.len())
        .take_while(|length| model.prefixes.contains(&absolute[..*length]))
        .last()
        .unwrap();
    assert_eq!(cursor.inner.path(), &absolute[..boundary_length]);
    assert!(cursor.inner.path_exists());
    assert_eq!(cursor.missing, boundary_length != absolute.len());
    if cursor.missing {
        assert_eq!(cursor.pending, absolute);
        assert!(!model.prefixes.contains(&absolute[..boundary_length + 1]));
    }
}

#[test]
fn native_leaf_extension_four_operation_create_and_set_histories() {
    for history in histories() {
        for valued in [false, true] {
            let mut map = PathMap::new();
            let mut model = Observation::default();
            let mut count = 0;
            for (index, path) in history.iter().enumerate() {
                let snapshot = map.clone();
                let before = model.clone();
                {
                    let mut cursor = Cursor::new_counted(&mut map, &[], &TestDispose, &mut count);
                    cursor.move_to_path(path);
                    assert_read_selection(&cursor, &model, path);
                    assert_eq!(cursor.path_exists(), model.prefixes.contains(path));
                    if valued {
                        assert_eq!(cursor.set_val(index as u64), model.set(path, index as u64));
                    } else {
                        assert_eq!(cursor.create_path(), model.create(path));
                    }
                    assert!(cursor.path_exists());
                    assert_eq!(cursor.path(), path);
                    assert!(!cursor.create_path());
                }
                assert_eq!(count, model.values.len());
                assert_eq!(observe(&map), model);
                assert_eq!(observe(&snapshot), before);
            }
        }
    }
}

#[test]
fn native_leaf_extension_four_operation_single_cursor_histories() {
    for history in histories() {
        for valued in [false, true] {
            let mut map = PathMap::new();
            let mut model = Observation::default();
            let mut count = 0;
            {
                let mut cursor = Cursor::new_counted(&mut map, &[], &TestDispose, &mut count);
                for (index, path) in history.iter().enumerate() {
                    cursor.move_to_path(path);
                    if valued {
                        assert_eq!(cursor.set_val(index as u64), model.set(path, index as u64));
                    } else {
                        assert_eq!(cursor.create_path(), model.create(path));
                    }
                    assert_eq!(observe_cursor(&mut cursor), model);
                    assert_eq!(cursor.path(), path);
                }
            }
            assert_eq!(count, model.values.len());
            assert_eq!(observe(&map), model);
        }
    }
}

#[test]
fn native_leaf_extension_prefix_construction_preserves_valued_and_dangling_roots() {
    for history in histories() {
        for valued in [false, true] {
            for authority in [vec![], vec![91], vec![91, 92, 93]] {
                let mut map = PathMap::new();
                let mut model = Observation::default();
                let mut count = 0;
                for (index, relative) in history.iter().enumerate() {
                    let target = [authority.as_slice(), relative.as_slice()].concat();
                    {
                        let mut cursor =
                            Cursor::new_counted(&mut map, &target, &TestDispose, &mut count);
                        assert!(cursor.at_root());
                        assert!(cursor.path().is_empty());
                        assert_eq!(cursor.path_exists(), model.prefixes.contains(&target));
                        assert_read_selection(&cursor, &model, &target);
                        assert!(!cursor.ascend_byte());
                        if valued {
                            assert_eq!(
                                cursor.set_val(index as u64),
                                model.set(&target, index as u64)
                            );
                        } else {
                            assert_eq!(cursor.create_path(), model.create(&target));
                        }
                    }
                    assert_eq!(count, model.values.len());
                    assert_eq!(observe(&map), model);
                }
            }
        }
    }
}

#[test]
fn native_leaf_extension_root_parent_values_compression_and_dense_siblings() {
    for valued in [false, true] {
        let mut map = PathMap::new();
        let mut model = Observation::default();
        let mut count = 0;
        let mut paths = vec![vec![], vec![17; 24], vec![17; 11]];
        paths.extend((0..=255).map(|byte| vec![17, byte]));
        paths.extend([vec![17; 25], vec![17; 12], vec![17, 178, 0]]);
        for (index, path) in paths.iter().enumerate() {
            {
                let mut cursor = Cursor::new_counted(&mut map, &[], &TestDispose, &mut count);
                cursor.move_to_path(path);
                if valued {
                    assert_eq!(cursor.set_val(index as u64), model.set(path, index as u64));
                } else {
                    assert_eq!(cursor.create_path(), model.create(path));
                }
            }
            assert_eq!(count, model.values.len());
            assert_eq!(observe(&map), model);
        }
    }
}

#[test]
fn native_virtual_navigation_exit_and_unwind_never_materialize_missing_paths() {
    for (index, authority) in [vec![], vec![3], vec![3, 9], vec![255, 254]]
        .into_iter()
        .enumerate()
    {
        let mut map = PathMap::new();
        {
            let mut cursor = Cursor::new(&mut map, &[], &TestDispose);
            cursor.move_to_path(&[3]);
            cursor.set_val(7);
        }
        let before = observe(&map);
        exercise_virtual_navigation(&mut map, &authority);
        assert_eq!(observe(&map), before);
        assert_mutation_unwind_child(&format!("virtual:{index}"), "bounded cursor-exit control");
    }
}

fn exercise_virtual_navigation(map: &mut PathMap<u64>, authority: &[u8]) {
    let mut cursor = Cursor::new(map, authority, &TestDispose);
    cursor.move_to_path(&[8, 7, 6]);
    assert!(!cursor.path_exists());
    assert!(!cursor.is_val());
    assert_eq!(cursor.val(), None);
    assert_eq!(cursor.remove_val(), None);
    assert!(!cursor.descend_first_byte());
    assert!(!cursor.descend_until());
    assert!(!cursor.to_next_sibling_byte());
    assert_eq!(cursor.path(), &[8, 7, 6]);
    assert!(cursor.ascend_byte());
    assert_eq!(cursor.path(), &[8, 7]);
}

fn run_virtual_navigation_unwind_child(index: usize, case: &str) {
    struct VerifyOnDrop {
        map: PathMap<u64>,
        before: Observation,
        case: String,
        marker: std::path::PathBuf,
    }
    impl Drop for VerifyOnDrop {
        fn drop(&mut self) {
            assert_eq!(observe(&self.map), self.before);
            std::fs::write(&self.marker, self.case.as_bytes()).unwrap();
        }
    }
    let authorities = [vec![], vec![3], vec![3, 9], vec![255, 254]];
    let authority = &authorities[index];
    let mut map = PathMap::new();
    {
        let mut cursor = Cursor::new(&mut map, &[], &TestDispose);
        cursor.move_to_path(&[3]);
        cursor.set_val(7);
    }
    let mut verify = VerifyOnDrop {
        before: observe(&map),
        map,
        case: case.to_owned(),
        marker: mutation_unwind_marker(),
    };
    exercise_virtual_navigation(&mut verify.map, authority);
    panic!("bounded cursor-exit control");
}

#[test]
fn native_virtual_authority_bounds_children_siblings_ascent_and_missing_removal() {
    let mut map = PathMap::new();
    {
        let mut cursor = Cursor::new(&mut map, &[], &TestDispose);
        for (path, value) in [
            (vec![4], 40),
            (vec![5], 50),
            (vec![4, 1, 2], 12),
            (vec![4, 3], 43),
            (vec![4, 3, 7], 37),
        ] {
            cursor.move_to_path(&path);
            cursor.set_val(value);
        }
    }
    let before = observe(&map);
    {
        let mut cursor = Cursor::new(&mut map, &[4], &TestDispose);
        assert!(cursor.at_root());
        assert_eq!(cursor.val(), Some(&40));
        assert!(!cursor.ascend_byte());
        assert!(!cursor.to_next_sibling_byte());
        assert!(!cursor.descend_until());
        assert!(cursor.descend_first_byte());
        assert_eq!(cursor.path(), &[1]);
        assert!(cursor.descend_until());
        assert_eq!(cursor.path(), &[1, 2]);
        assert_eq!(cursor.val(), Some(&12));
        assert!(cursor.ascend_byte());
        assert!(cursor.to_next_sibling_byte());
        assert_eq!(cursor.path(), &[3]);
        assert_eq!(cursor.val(), Some(&43));
        assert!(!cursor.to_next_sibling_byte());
        assert!(cursor.descend_until());
        assert_eq!(cursor.path(), &[3, 7]);
        cursor.move_to_path(&[2]);
        assert_eq!(cursor.remove_val(), None);
        assert!(!cursor.path_exists());
        assert!(cursor.to_next_sibling_byte());
        assert_eq!(cursor.path(), &[3]);
        cursor.move_to_path(&[99, 98]);
        assert!(cursor.ascend_byte());
        assert!(cursor.ascend_byte());
        assert!(!cursor.ascend_byte());
        assert!(cursor.at_root());
        assert_eq!(cursor.val(), Some(&40));
    }
    assert_eq!(observe(&map), before);
}

#[test]
fn native_leaf_extension_counted_create_replace_remove_and_reopen_trace() {
    let mut map = PathMap::new();
    let mut model = Observation::default();
    let mut count = 0;
    for (kind, path, value) in [
        (0, vec![], 7),
        (1, vec![1, 2], 0),
        (0, vec![1, 2], 12),
        (0, vec![1, 2, 3], 123),
        (0, vec![1, 2], 99),
        (2, vec![1, 2], 0),
        (2, vec![1, 2], 0),
        (2, vec![9, 9], 0),
        (2, vec![1, 2, 3], 0),
        (2, vec![], 0),
        (1, vec![], 0),
        (0, vec![], 8),
    ] {
        {
            let mut cursor = Cursor::new_counted(&mut map, &[], &TestDispose, &mut count);
            cursor.move_to_path(&path);
            match kind {
                0 => assert_eq!(cursor.set_val(value), model.set(&path, value)),
                1 => assert_eq!(cursor.create_path(), model.create(&path)),
                _ => assert_eq!(cursor.remove_val(), model.values.remove(&path)),
            }
        }
        assert_eq!(count, model.values.len());
        assert_eq!(observe(&map), model);
        assert_ne!(count + 1, model.values.len());
    }
}

#[test]
fn native_leaf_extension_observation_controls_detect_root_and_sibling_loss() {
    let mut map = PathMap::new();
    let mut model = Observation::default();
    {
        let mut cursor = Cursor::new(&mut map, &[], &TestDispose);
        for (path, value) in [(vec![], 7), (vec![1, 2], 12), (vec![1, 3], 13)] {
            cursor.move_to_path(&path);
            assert_eq!(cursor.set_val(value), model.set(&path, value));
        }
        cursor.move_to_path(&[1, 4]);
        assert_eq!(cursor.create_path(), model.create(&[1, 4]));
    }
    assert_eq!(observe(&map), model);
    let mut lost_root = model.clone();
    lost_root.values.remove(&Vec::new());
    assert_ne!(observe(&map), lost_root);
    let mut wrong_boundary = model.clone();
    wrong_boundary.prefixes.remove(&vec![1, 2]);
    wrong_boundary.values.remove(&vec![1, 2]);
    assert_ne!(observe(&map), wrong_boundary);
    let mut lost_dangling = model;
    lost_dangling.prefixes.remove(&vec![1, 4]);
    assert_ne!(observe(&map), lost_dangling);
}

#[test]
fn native_leaf_extension_fresh_donor_exact_suffix_and_borrowed_retirement() {
    std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(|| {
            for suffix in [vec![], vec![0], vec![178, 0], vec![37; 16_384]] {
                let donor =
                    GuardedPathMap::<u64, ValueFreeDisposer, TestBarrier>::value_free_suffix(
                        &suffix,
                    );
                donor.with_read_cursor(|mut cursor| {
                    assert!(cursor.path().is_empty());
                    assert_eq!(cursor.val(), None);
                    for (index, byte) in suffix.iter().enumerate() {
                        assert!(cursor.path_exists());
                        assert_eq!(cursor.path(), &suffix[..index]);
                        assert_eq!(cursor.val(), None);
                        assert_eq!(cursor.child_mask().iter().collect::<Vec<_>>(), vec![*byte]);
                        assert_eq!(cursor.descend_to_existing([*byte]), 1);
                    }
                    assert_eq!(cursor.path(), suffix);
                    assert!(cursor.path_exists());
                    assert_eq!(cursor.val(), None);
                    assert_eq!(cursor.child_mask().iter().count(), 0);
                });
                if suffix.len() < 32 {
                    let mut destination = PathMap::new();
                    {
                        let mut writer = destination.write_zipper();
                        donor.graft_value_free_suffix(&mut writer);
                    }
                    let mut expected = Observation::default();
                    expected.create(&suffix);
                    assert_eq!(observe(&destination), expected);
                    drop(donor);
                    assert_eq!(observe(&destination), expected);
                } else {
                    drop(donor);
                }
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn native_leaf_extension_actual_naive_graft_and_stale_count_controls() {
    let mut map = PathMap::new();
    let mut count = 0;
    {
        let mut cursor = Cursor::new_counted(&mut map, &[], &TestDispose, &mut count);
        assert_eq!(cursor.set_val(7), None);
        cursor.move_to_path(&[1, 2]);
        assert_eq!(cursor.set_val(12), None);
        cursor.move_to_path(&[1, 3]);
        assert!(cursor.create_path());
    }
    let original = observe(&map);
    assert_eq!(count, original.values.len());
    let donor = GuardedPathMap::<u64, ValueFreeDisposer, TestBarrier>::value_free_suffix(&[4]);
    let mut root_mutant = map.clone();
    {
        let mut writer = root_mutant.write_zipper();
        donor.graft_value_free_suffix(&mut writer);
    }
    assert_eq!(root_mutant.get_val_at([]), None);
    assert_ne!(observe(&root_mutant), original);
    let mut branch_mutant = map.clone();
    {
        let mut writer = branch_mutant.write_zipper();
        writer.descend_to(&[1]);
        assert_eq!(writer.child_count(), 2);
        donor.graft_value_free_suffix(&mut writer);
    }
    assert!(!branch_mutant.path_exists_at([1, 2]));
    assert!(!branch_mutant.path_exists_at([1, 3]));
    assert_ne!(observe(&branch_mutant), original);
    let mut stale_count_mutant = map.clone();
    {
        let mut writer = stale_count_mutant.write_zipper();
        assert_eq!(writer.remove_val(false), Some(7));
    }
    assert_ne!(count, observe(&stale_count_mutant).values.len());
    assert_eq!(observe(&map), original);
}

struct TrackedFixture {
    map: PathMap<TrackedPayload>,
    count: usize,
    model: Observation,
    counts: Vec<Arc<PayloadCounts>>,
    identities: BTreeMap<Vec<u8>, usize>,
}

impl TrackedFixture {
    fn new() -> Self {
        let mut fixture = Self {
            map: PathMap::new(),
            count: 0,
            model: Observation::default(),
            counts: Vec::new(),
            identities: BTreeMap::new(),
        };
        {
            let mut cursor = TrackedCursor::new_counted(
                &mut fixture.map,
                &[],
                &TrackedDispose,
                &mut fixture.count,
            );
            for (index, byte) in [0, 1, 2, 178].into_iter().enumerate() {
                let counts = Arc::new(PayloadCounts::default());
                let payload = TrackedPayload::new(index as u64 + 1, &counts);
                fixture.identities.insert(vec![byte], payload.identity());
                fixture.model.set(&[byte], payload.id);
                fixture.counts.push(counts);
                cursor.move_to_path(&[byte]);
                assert!(cursor.set_val(payload).is_none());
            }
        }
        assert_eq!(observe_tracked(&fixture.map), fixture.model);
        assert_eq!(fixture.count, 4);
        fixture
    }
}

#[test]
fn native_leaf_extension_unique_payload_identity_and_no_clone_restore() {
    for insert in [false, true] {
        let mut fixture = TrackedFixture::new();
        let incoming_counts = Arc::new(PayloadCounts::default());
        let scope = StageScope::new(None);
        {
            let mut cursor = TrackedCursor::new_counted(
                &mut fixture.map,
                &[],
                &TrackedDispose,
                &mut fixture.count,
            );
            cursor.move_to_path(&[178, 0]);
            if insert {
                let payload = TrackedPayload::new(5, &incoming_counts);
                let identity = payload.identity();
                assert!(cursor.set_val(payload).is_none());
                assert_eq!(cursor.val().unwrap().identity(), identity);
                fixture.model.set(&[178, 0], 5);
            } else {
                assert!(cursor.create_path());
                fixture.model.create(&[178, 0]);
            }
        }
        assert_eq!(scope.finish(), vec![
            (ExtensionPhase::Parked, Some(3)),
            (ExtensionPhase::Grafted, Some(3)),
            (ExtensionPhase::Restored, Some(4)),
        ]);
        assert_eq!(observe_tracked(&fixture.map), fixture.model);
        assert_eq!(fixture.count, fixture.model.values.len());
        for (path, identity) in &fixture.identities {
            assert_eq!(fixture.map.get_val_at(path).unwrap().identity(), *identity);
        }
        for counts in fixture
            .counts
            .iter()
            .chain(std::iter::once(&incoming_counts))
        {
            assert_eq!(counts.clones.load(Ordering::SeqCst), 0);
            assert_eq!(counts.disposals.load(Ordering::SeqCst), 0);
            assert_eq!(counts.drops.load(Ordering::SeqCst), 0);
        }
        retire_tracked(fixture.map, fixture.count);
        for counts in &fixture.counts {
            assert_eq!(counts.clones.load(Ordering::SeqCst), 0);
            assert_eq!(counts.disposals.load(Ordering::SeqCst), 1);
            assert_eq!(counts.drops.load(Ordering::SeqCst), 1);
        }
        assert_eq!(incoming_counts.disposals.load(Ordering::SeqCst), usize::from(insert));
        assert_eq!(incoming_counts.drops.load(Ordering::SeqCst), usize::from(insert));
    }
}

#[test]
fn native_leaf_extension_phase_interruptions_preserve_exact_resident_authority() {
    for phase in [ExtensionPhase::Parked, ExtensionPhase::Grafted, ExtensionPhase::Restored] {
        for insert in [false, true] {
            assert_mutation_unwind_child(
                &format!("phase:{phase:?}:{insert}"),
                "bounded native extension interruption",
            );
        }
    }
}

fn run_phase_interruption_child(phase: ExtensionPhase, insert: bool, case: &str) {
    struct VerifyOnDrop {
        fixture: Option<TrackedFixture>,
        incoming_counts: Arc<PayloadCounts>,
        scope: Option<StageScope>,
        phase: ExtensionPhase,
        insert: bool,
        case: String,
        marker: std::path::PathBuf,
    }
    impl Drop for VerifyOnDrop {
        fn drop(&mut self) {
            let mut fixture = self.fixture.take().unwrap();
            let mut expected_events = vec![(ExtensionPhase::Parked, Some(3))];
            if self.phase != ExtensionPhase::Parked {
                expected_events.push((ExtensionPhase::Grafted, Some(3)));
                fixture.model.create(&[178, 0]);
            }
            if self.phase == ExtensionPhase::Restored {
                expected_events.push((ExtensionPhase::Restored, Some(4)));
            } else {
                fixture.model.values.remove(&vec![178]);
            }
            assert_eq!(self.scope.take().unwrap().finish(), expected_events);
            assert_eq!(observe_tracked(&fixture.map), fixture.model);
            assert_eq!(fixture.count, fixture.model.values.len());
            for (path, identity) in &fixture.identities {
                if fixture.model.values.contains_key(path) {
                    assert_eq!(fixture.map.get_val_at(path).unwrap().identity(), *identity);
                }
            }
            for (index, counts) in fixture.counts.iter().enumerate() {
                let retired = usize::from(index == 3 && self.phase != ExtensionPhase::Restored);
                assert_eq!(counts.clones.load(Ordering::SeqCst), 0);
                assert_eq!(counts.disposals.load(Ordering::SeqCst), retired);
                assert_eq!(counts.drops.load(Ordering::SeqCst), retired);
            }
            assert_eq!(self.incoming_counts.clones.load(Ordering::SeqCst), 0);
            assert_eq!(
                self.incoming_counts.disposals.load(Ordering::SeqCst),
                usize::from(self.insert)
            );
            assert_eq!(self.incoming_counts.drops.load(Ordering::SeqCst), usize::from(self.insert));
            retire_tracked(fixture.map, fixture.count);
            for counts in &fixture.counts {
                assert_eq!(counts.disposals.load(Ordering::SeqCst), 1);
                assert_eq!(counts.drops.load(Ordering::SeqCst), 1);
            }
            std::fs::write(&self.marker, self.case.as_bytes()).unwrap();
        }
    }
    let fixture = TrackedFixture::new();
    let incoming_counts = Arc::new(PayloadCounts::default());
    let incoming = insert.then(|| TrackedPayload::new(5, &incoming_counts));
    let scope = StageScope::new(Some(phase));
    let mut verify = VerifyOnDrop {
        fixture: Some(fixture),
        incoming_counts,
        scope: Some(scope),
        phase,
        insert,
        case: case.to_owned(),
        marker: mutation_unwind_marker(),
    };
    let fixture = verify.fixture.as_mut().unwrap();
    let mut cursor =
        TrackedCursor::new_counted(&mut fixture.map, &[], &TrackedDispose, &mut fixture.count);
    cursor.move_to_path(&[178, 0]);
    if let Some(value) = incoming {
        assert!(cursor.set_val(value).is_none());
    } else {
        cursor.create_path();
    }
}

struct PanickingPath;

impl AsRef<[u8]> for PanickingPath {
    fn as_ref(&self) -> &[u8] { panic!("bounded AsRef path conversion interruption") }
}

#[test]
fn native_leaf_extension_guarded_incoming_value_survives_panicking_path_conversion() {
    for shared in [false, true] {
        assert_mutation_unwind_child(
            &format!("path:{shared}"),
            "bounded AsRef path conversion interruption",
        );
    }
}

fn run_panicking_path_child(shared: bool, case: &str) {
    struct VerifyOnDrop {
        map: Option<GuardedPathMap<TrackedPayload, TrackedDispose, TrackedBarrier>>,
        snapshot: Option<GuardedPathMap<TrackedPayload, TrackedDispose, TrackedBarrier>>,
        before: Vec<u8>,
        resident_counts: Arc<PayloadCounts>,
        incoming_counts: Arc<PayloadCounts>,
        case: String,
        marker: std::path::PathBuf,
    }
    impl Drop for VerifyOnDrop {
        fn drop(&mut self) {
            assert_eq!(self.incoming_counts.clones.load(Ordering::SeqCst), 0);
            assert_eq!(self.incoming_counts.disposals.load(Ordering::SeqCst), 1);
            assert_eq!(self.incoming_counts.drops.load(Ordering::SeqCst), 1);
            let map = self.map.take().unwrap();
            assert_eq!(map.compact_u64_bytes(|value| value.id), self.before);
            if let Some(snapshot) = &self.snapshot {
                assert_eq!(snapshot.compact_u64_bytes(|value| value.id), self.before);
            }
            drop(map);
            drop(self.snapshot.take());
            let resident_instances = self.resident_counts.clones.load(Ordering::SeqCst) + 1;
            assert_eq!(self.resident_counts.disposals.load(Ordering::SeqCst), resident_instances);
            assert_eq!(self.resident_counts.drops.load(Ordering::SeqCst), resident_instances);
            std::fs::write(&self.marker, self.case.as_bytes()).unwrap();
        }
    }
    let resident_counts = Arc::new(PayloadCounts::default());
    let incoming_counts = Arc::new(PayloadCounts::default());
    let mut map =
        GuardedPathMap::<TrackedPayload, TrackedDispose, TrackedBarrier>::new_with_barrier(
            TrackedDispose,
        );
    assert!(!map.set_val_at([1], TrackedPayload::new(1, &resident_counts)));
    assert!(map.create_path([1, 2]));
    let before = map.compact_u64_bytes(|value| value.id);
    let snapshot = shared.then(|| map.clone());
    let mut verify = VerifyOnDrop {
        map: Some(map),
        snapshot,
        before,
        resident_counts,
        incoming_counts,
        case: case.to_owned(),
        marker: mutation_unwind_marker(),
    };
    verify
        .map
        .as_mut()
        .unwrap()
        .set_val_at(PanickingPath, TrackedPayload::new(2, &verify.incoming_counts));
}

/// PathMap 0.2.2 panicked on these histories at an empty sentinel node
/// (PMU-006). Upstream 06d10991a3, released in 0.3.4, makes `get_child_mut`
/// skip empty children.
#[test]
fn raw_four_operation_create_history_creates_the_final_path() {
    for mut history in histories() {
        let final_path = history.pop().expect("each history ends in its final path");
        let mut map = PathMap::<u64>::new();
        for path in history {
            map.create_path(path);
        }
        assert!(map.create_path(&final_path));
        assert!(map.path_exists_at(&final_path));
    }
}

#[test]
fn raw_write_zipper_descent_past_dangling_leaves_keeps_the_trie_and_its_snapshots() {
    let cases: [(&[&[u8]], &[&[u8]]); 5] = [
        (&[&[0x10]], &[&[0x20]]),
        (&[&[0x30]], &[&[0x20]]),
        (&[&[0], &[178], &[1]], &[&[0x40, 0x41]]),
        (&[&[1], &[2], &[3]], &[&[9, 9]]),
        (&[&[7, 7, 1], &[7, 7, 2], &[7, 7, 3]], &[&[7, 9]]),
    ];
    let beyond: &[u8] = &[0x55, 0x66];
    for (dangling, valued) in cases {
        for (leaf, written) in dangling
            .iter()
            .flat_map(|leaf| [(leaf, false), (leaf, true)])
        {
            let mut map = PathMap::<u64>::new();
            for path in dangling {
                assert!(map.create_path(path));
            }
            for (ordinal, path) in valued.iter().enumerate() {
                assert_eq!(map.set_val_at(path, ordinal as u64 + 100), None);
            }
            let snapshot = map.clone();
            let target = [*leaf, beyond].concat();
            {
                let mut zipper = map.write_zipper();
                zipper.descend_to(&target);
                assert!(!zipper.path_exists(), "past the dangling leaf {leaf:?}");
                assert!(zipper.ascend_byte());
                assert!(!zipper.path_exists(), "one byte past the dangling leaf {leaf:?}");
                assert!(zipper.ascend_byte());
                assert_eq!(zipper.path(), *leaf);
                assert!(zipper.path_exists());
                assert_eq!(zipper.child_count(), 0);
                assert!(!zipper.is_val());
                zipper.descend_to(beyond);
                assert!(!zipper.path_exists());
                if written {
                    assert_eq!(zipper.set_val(7), None);
                } else {
                    assert!(zipper.create_path());
                }
                assert!(zipper.path_exists());
            }
            assert!(map.path_exists_at(&target));
            assert_eq!(map.get_val_at(&target), written.then_some(&7));
            assert!(!snapshot.path_exists_at(&target));
            for path in dangling {
                assert!(map.path_exists_at(path));
                assert!(snapshot.path_exists_at(path));
                assert_eq!(snapshot.get_val_at(path), None);
            }
            for (ordinal, path) in valued.iter().enumerate() {
                assert_eq!(map.get_val_at(path), Some(&(ordinal as u64 + 100)));
                assert_eq!(snapshot.get_val_at(path), Some(&(ordinal as u64 + 100)));
            }
            assert_eq!(map.val_count(), valued.len() + usize::from(written));
            assert_eq!(snapshot.val_count(), valued.len());
        }
    }
}

// Disabled with the move to PathMap 0.3.4: this child reproduced the 0.2.2
// empty-sentinel panic (PMU-006), which 0.3.4 fixes.
// raw_four_operation_create_history_creates_the_final_path now checks the same
// histories in process.
//
// fn run_upstream_create_history_child(index: usize, case: &str) {
//     let mut map = PathMap::<u64>::new();
//     let mut history = histories().into_iter().nth(index).unwrap();
//     let final_path = history.pop().unwrap();
//     for path in history {
//         map.create_path(path);
//     }
//     std::fs::write(mutation_unwind_marker(), case.as_bytes()).unwrap();
//     map.create_path(final_path);
// }

#[derive(Clone, Debug)]
enum MinimalMutation {
    Set(Vec<u8>, u64),
    Create(Vec<u8>),
    Remove(Vec<u8>),
}

impl MinimalMutation {
    fn path(&self) -> &[u8] {
        match self {
            Self::Set(path, _) | Self::Create(path) | Self::Remove(path) => path,
        }
    }
}

fn raw_minimal_history_trace(operations: &[MinimalMutation], probes: &[Vec<u8>]) -> Vec<String> {
    let mut map = PathMap::<u64>::new();
    let mut trace = Vec::new();
    for (index, operation) in operations.iter().enumerate() {
        let before = observe(&map);
        let expected_boundary = (0..=operation.path().len())
            .take_while(|length| before.prefixes.contains(&operation.path()[..*length]))
            .last()
            .unwrap();
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut direct = map.read_zipper();
            let direct_count = direct.descend_to_existing(operation.path());
            assert_eq!(direct_count, expected_boundary);
            assert_eq!(direct.path(), &operation.path()[..expected_boundary]);
            drop(direct);
            let mut writer = map.write_zipper();
            {
                let origin = writer.fork_read_zipper();
                let focus: TrieRefBorrowed<'_, u64> = origin.trie_ref_at_path([]);
                let mut borrowed = focus.fork_read_zipper();
                let borrowed_count = borrowed.descend_to_existing(operation.path());
                assert_eq!(borrowed_count, expected_boundary);
                assert_eq!(borrowed.path(), &operation.path()[..expected_boundary]);
            }
            writer.move_to_path(operation.path());
            match operation {
                MinimalMutation::Set(_, value) => {
                    assert_eq!(
                        writer.set_val(*value),
                        before.values.get(operation.path()).copied()
                    );
                }
                MinimalMutation::Create(_) => {
                    assert_eq!(writer.create_path(), !before.prefixes.contains(operation.path()));
                }
                MinimalMutation::Remove(_) => {
                    assert_eq!(
                        writer.remove_val(false),
                        before.values.get(operation.path()).copied()
                    );
                }
            }
        }));
        if let Err(failure) = outcome {
            let message = failure
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| failure.downcast_ref::<&str>().copied())
                .unwrap_or("non-string panic");
            trace.push(format!("raw operation {index} {operation:?}: panic {message}"));
            break;
        }
        let points = probes
            .iter()
            .map(|path| (path, map.path_exists_at(path), map.get_val_at(path).copied()))
            .collect::<Vec<_>>();
        let mut leaf_descent = Vec::new();
        for path in probes.iter().filter(|path| map.path_exists_at(path)) {
            let mut read = map.read_zipper();
            read.descend_to(path);
            if read.child_mask().iter().next().is_none() {
                let descended = read.descend_first_byte();
                leaf_descent.push((path, descended, read.path().to_vec()));
            }
        }
        trace.push(format!(
            "raw operation {index} {operation:?}: mask walk {:?}; point reads {points:?}; \
             optimized leaf descent {leaf_descent:?}",
            observe(&map),
        ));
    }
    trace
}

fn assert_minimal_native_history(operations: &[MinimalMutation], probes: &[Vec<u8>]) {
    let raw_trace = raw_minimal_history_trace(operations, probes);
    eprintln!("pinned upstream counterpart: {raw_trace:#?}");
    let mut map = PathMap::new();
    let mut model = Observation::default();
    let mut count = 0;
    for (index, operation) in operations.iter().enumerate() {
        {
            let mut cursor = Cursor::new_counted(&mut map, &[], &TestDispose, &mut count);
            cursor.move_to_path(operation.path());
            assert_read_selection(&cursor, &model, operation.path());
            match operation {
                MinimalMutation::Set(path, value) => {
                    assert_eq!(cursor.set_val(*value), model.set(path, *value));
                }
                MinimalMutation::Create(path) => {
                    assert_eq!(cursor.create_path(), model.create(path));
                }
                MinimalMutation::Remove(path) => {
                    assert_eq!(cursor.remove_val(), model.values.remove(path));
                }
            }
        }
        for path in model.prefixes.iter().chain(probes) {
            assert_eq!(
                map.path_exists_at(path),
                model.prefixes.contains(path),
                "native operation {index} {operation:?}, point topology {path:?}; {raw_trace:#?}",
            );
            assert_eq!(
                map.get_val_at(path).copied(),
                model.values.get(path).copied(),
                "native operation {index} {operation:?}, point value {path:?}; {raw_trace:#?}",
            );
        }
        assert_eq!(count, model.values.len());
        assert_eq!(
            observe(&map),
            model,
            "native operation {index} {operation:?}, explicit-mask oracle; {raw_trace:#?}",
        );
    }
}

#[test]
fn native_leaf_extension_minimal_valued_leaf_and_missing_sibling_branch() {
    assert_minimal_native_history(
        &[MinimalMutation::Set(vec![0], 0), MinimalMutation::Create(vec![1, 0])],
        &[vec![], vec![0], vec![1], vec![1, 0], vec![0, 0]],
    );
}

#[test]
fn native_leaf_extension_minimal_parent_removal_retains_valued_descendant() {
    assert_minimal_native_history(
        &[
            MinimalMutation::Set(vec![], 7),
            MinimalMutation::Create(vec![1, 2]),
            MinimalMutation::Set(vec![1, 2], 12),
            MinimalMutation::Set(vec![1, 2, 3], 123),
            MinimalMutation::Set(vec![1, 2], 99),
            MinimalMutation::Remove(vec![1, 2]),
        ],
        &[vec![], vec![1], vec![1, 2], vec![1, 2, 3], vec![1, 3]],
    );
}

fn raw_grafted_parent_removal(prune: bool) -> (Observation, bool, Vec<u8>, usize) {
    let mut map = PathMap::<u64>::new();
    assert_eq!(map.set_val_at([1], 7), None);
    let mut donor = PathMap::<u64>::new();
    assert!(donor.create_path([2]));
    {
        let mut writer = map.write_zipper();
        writer.move_to_path(&[1]);
        assert_eq!(writer.child_count(), 0);
        let parked = writer.remove_val(false).unwrap();
        writer.graft(&donor.read_zipper());
        assert_eq!(writer.set_val(parked), None);
        assert_eq!(writer.child_count(), 1);
    }
    assert_eq!(map.get_val_at([1]), Some(&7));
    assert_eq!(map.get_val_at([1, 2]), None);
    assert!(map.path_exists_at([1, 2]));
    let mut expected_before = Observation::default();
    expected_before.set(&[1], 7);
    expected_before.create(&[1, 2]);
    assert_eq!(observe(&map), expected_before);
    {
        let mut writer = map.write_zipper();
        writer.move_to_path(&[1]);
        assert_eq!(writer.child_count(), 1);
        assert_eq!(writer.remove_val(prune), Some(7));
    }
    assert_eq!(map.get_val_at([1]), None);
    let observation = observe(&map);
    let point_exists = map.path_exists_at([1, 2]);
    let last_path = {
        let mut read = map.read_zipper();
        assert!(pathmap::zipper::ZipperIteration::descend_last_path(&mut read));
        read.path().to_vec()
    };
    let writer_children = {
        let mut writer = map.write_zipper();
        writer.move_to_path(&last_path);
        writer.child_count()
    };
    (observation, point_exists, last_path, writer_children)
}

/// PathMap 0.2.2 left a duplicate empty child at `[1]` here, so the last path
/// stopped at `[1]` with one child (PMU-008). Upstream 02afb73523, released in
/// 0.3.4, removes it.
#[test]
fn raw_nonpruning_parent_removal_keeps_the_same_key_child_consistent() {
    let actual = raw_grafted_parent_removal(false);
    let mut expected = Observation::default();
    expected.create(&[1, 2]);
    assert_eq!(actual, (expected, true, vec![1, 2], 0));
}

#[test]
fn raw_pruning_parent_removal_preserves_same_key_real_child() {
    let actual = raw_grafted_parent_removal(true);
    let mut expected = Observation::default();
    expected.create(&[1, 2]);
    assert_eq!(actual, (expected, true, vec![1, 2], 0));
}

#[test]
fn native_terminal_dangling_value_cycles_preserve_exact_topology() {
    for path in [vec![1], vec![17; 24], vec![178, 0]] {
        let mut map = PathMap::new();
        let mut count = 0;
        let mut expected = Observation::default();
        expected.create(&path);
        for value in 0..16 {
            {
                let mut cursor = Cursor::new_counted(&mut map, &[], &TestDispose, &mut count);
                cursor.move_to_path(&path);
                cursor.create_path();
                assert_eq!(cursor.set_val(value), None);
                assert_eq!(cursor.remove_val(), Some(value));
                assert!(cursor.path_exists());
                assert_eq!(cursor.inner.child_count(), 0);
            }
            assert_eq!(count, 0);
            assert_eq!(observe(&map), expected);
            let mut read = map.read_zipper();
            assert!(pathmap::zipper::ZipperIteration::descend_last_path(&mut read));
            assert_eq!(read.path(), path);
        }
    }
}

#[test]
fn native_unique_mutations_never_clone_the_real_value_disposer() {
    struct UniquePolicy;

    impl Clone for UniquePolicy {
        fn clone(&self) -> Self { panic!("unique mutation must not clone its disposal policy") }
    }

    impl DisposeValue<u64> for UniquePolicy {
        fn dispose(&self, _value: u64) {}
    }

    let mut map = GuardedPathMap::<u64, UniquePolicy, TestBarrier>::new_with_barrier(UniquePolicy);
    assert!(!map.set_val_at([1], 7));
    assert!(map.create_path([1, 2]));
    assert!(!map.set_val_at([1, 2, 3], 123));
    assert!(map.set_val_at([1], 8));
    assert_eq!(map.get([1]), Some(&8));
    assert_eq!(map.get([1, 2, 3]), Some(&123));
    assert!(map.create_path([2, 3]));
    drop(map);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn native_leaf_extension_original_order_exact_prefix_and_value_snapshot_property(
        authority in prop::collection::vec(any::<u8>(), 0..5),
        operations in prop::collection::vec(
            (0u8..5, prop::collection::vec(any::<u8>(), 0..17), any::<u64>()),
            0..65,
        ),
        reverse_drop in any::<bool>(),
    ) {
        let mut map = PathMap::new();
        let mut model = Observation::default();
        let mut count = 0;
        let mut snapshots = Vec::new();
        for (index, (kind, relative, value)) in operations.into_iter().enumerate() {
            if index % 4 == 0 {
                snapshots.push((map.clone(), model.clone()));
            }
            let target = [authority.as_slice(), relative.as_slice()].concat();
            {
                let mut cursor = Cursor::new_counted(
                    &mut map, &authority, &TestDispose, &mut count,
                );
                cursor.move_to_path(&relative);
                assert_read_selection(&cursor, &model, &target);
                prop_assert_eq!(cursor.path(), relative.as_slice());
                prop_assert_eq!(cursor.path_exists(), model.prefixes.contains(&target));
                prop_assert_eq!(cursor.val().copied(), model.values.get(&target).copied());
                match kind {
                    0 => prop_assert_eq!(cursor.create_path(), model.create(&target)),
                    1 | 2 => prop_assert_eq!(cursor.set_val(value), model.set(&target, value)),
                    3 => prop_assert_eq!(cursor.remove_val(), model.values.remove(&target)),
                    _ => {
                        prop_assert_eq!(cursor.is_val(), model.values.contains_key(&target));
                    }
                }
                prop_assert_eq!(cursor.path_exists(), model.prefixes.contains(&target));
                prop_assert_eq!(cursor.val().copied(), model.values.get(&target).copied());
            }
            prop_assert_eq!(count, model.values.len());
            prop_assert_eq!(observe(&map), model.clone());
            for (snapshot, expected) in &snapshots {
                prop_assert_eq!(observe(snapshot), expected.clone());
            }
            if snapshots.len() > 4 {
                let dropped = if reverse_drop { snapshots.pop().unwrap() } else { snapshots.remove(0) };
                drop(dropped);
                prop_assert_eq!(observe(&map), model.clone());
            }
        }
        drop(map);
        if reverse_drop {
            snapshots.reverse();
        }
        while let Some((snapshot, expected)) = snapshots.pop() {
            prop_assert_eq!(observe(&snapshot), expected);
            drop(snapshot);
            for (remaining, expected) in &snapshots {
                prop_assert_eq!(observe(remaining), expected.clone());
            }
        }
    }
}

fn read_zipper_fork_move_to_path<V, D, B>(
    cursor: &mut NativePathCursor<'_, '_, V, D, B>,
    relative: &[u8],
) where
    V: Clone + Send + Sync + Unpin + 'static,
    D: DisposeValue<V>,
    B: TeardownBarrier<V> + 'static,
{
    let prefix = cursor.prefix;
    let overlap = cursor
        .inner
        .path()
        .iter()
        .copied()
        .zip(prefix.iter().chain(relative).copied())
        .take_while(|(old, new)| old == new)
        .count();
    cursor.inner.ascend(cursor.inner.path().len() - overlap);
    let (first, second) = if overlap < prefix.len() {
        (&prefix[overlap..], relative)
    } else {
        (&relative[overlap - prefix.len()..], &[][..])
    };
    let (first_count, second_count) = {
        let origin = cursor.inner.fork_read_zipper();
        let focus: TrieRefBorrowed<'_, V> = origin.trie_ref_at_path([]);
        let mut read = focus.fork_read_zipper();
        let first_count = read.descend_to_existing(first);
        let second_count = if first_count == first.len() {
            read.descend_to_existing(second)
        } else {
            0
        };
        (first_count, second_count)
    };
    cursor.inner.descend_to(&first[..first_count]);
    cursor.inner.descend_to(&second[..second_count]);
    cursor.missing = first_count != first.len() || second_count != second.len();
    cursor.pending.clear();
    if cursor.missing {
        cursor.pending.extend_from_slice(prefix);
        cursor.pending.extend_from_slice(relative);
    }
}

#[derive(Clone, Copy, Debug)]
enum Probe {
    ReadZipperFork,
    WriteZipper,
}

fn assemble_cursor<'map, 'path>(
    map: &'map mut PathMap<u64>,
    prefix: &'path [u8],
    value_count: &'map mut usize,
) -> Cursor<'map, 'path> {
    if map.is_empty() {
        *map = PathMap::new();
    }
    Cursor {
        inner: map.write_zipper(),
        prefix,
        pending: Vec::new(),
        missing: false,
        dispose: &TestDispose,
        endpoints: EndpointAuthority::Counted(value_count),
        barrier: PhantomData,
    }
}

impl Probe {
    fn open<'map, 'path>(
        self,
        map: &'map mut PathMap<u64>,
        prefix: &'path [u8],
        value_count: &'map mut usize,
        positioned: bool,
    ) -> Cursor<'map, 'path> {
        match (self, positioned) {
            (Self::WriteZipper, true) => {
                Cursor::new_counted(map, prefix, &TestDispose, value_count)
            }
            (Self::ReadZipperFork, true) => {
                let mut cursor = assemble_cursor(map, prefix, value_count);
                read_zipper_fork_move_to_path(&mut cursor, &[]);
                cursor
            }
            (_, false) => assemble_cursor(map, prefix, value_count),
        }
    }

    fn move_to_path(self, cursor: &mut Cursor<'_, '_>, relative: &[u8]) {
        match self {
            Self::ReadZipperFork => read_zipper_fork_move_to_path(cursor, relative),
            Self::WriteZipper => cursor.move_to_path(relative),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct FocusView {
    exists: bool,
    value: Option<u64>,
    child_mask: [u64; 4],
    child_bytes: Vec<u8>,
    child_count: usize,
    cursor_value: Option<u64>,
    cursor_at_root: bool,
}

#[derive(Debug, PartialEq, Eq)]
struct ProbeView {
    existing_prefix_length: usize,
    focus: Vec<u8>,
    missing: bool,
    pending: Vec<u8>,
    path: Vec<u8>,
    path_exists: bool,
    focus_view: Option<FocusView>,
}

fn probe_view(cursor: &Cursor<'_, '_>, inspect: bool) -> ProbeView {
    let focus_view = inspect.then(|| {
        let child_mask = cursor.inner.child_mask();
        FocusView {
            exists: cursor.inner.path_exists(),
            value: cursor.inner.val().copied(),
            child_mask: child_mask.0,
            child_bytes: child_mask.iter().collect(),
            child_count: cursor.inner.child_count(),
            cursor_value: cursor.val().copied(),
            cursor_at_root: cursor.at_root(),
        }
    });
    ProbeView {
        existing_prefix_length: cursor.inner.path().len(),
        focus: cursor.inner.path().to_vec(),
        missing: cursor.missing,
        pending: cursor.pending.clone(),
        path: cursor.path().to_vec(),
        path_exists: cursor.path_exists(),
        focus_view,
    }
}

fn compact_image(map: &PathMap<u64>) -> Vec<u8> {
    ArenaCompactTree::from_zipper(map.read_zipper(), |value| *value)
        .get_data()
        .to_vec()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CursorAction {
    Nothing,
    CreatePath,
    SetValue(u64),
    RemoveValue,
    RemoveValueAndPrune,
    DescendFirstByte,
    DescendUntil,
    ToNextSiblingByte,
    AscendByte,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActionOutcome {
    Idle,
    Created(bool),
    Replaced(Option<u64>),
    Removed(Option<u64>),
    Pruned(bool),
    Moved(bool),
}

impl CursorAction {
    fn apply(self, cursor: &mut Cursor<'_, '_>) -> ActionOutcome {
        match self {
            Self::Nothing => ActionOutcome::Idle,
            Self::CreatePath => ActionOutcome::Created(cursor.create_path()),
            Self::SetValue(value) => ActionOutcome::Replaced(cursor.set_val(value)),
            Self::RemoveValue => ActionOutcome::Removed(cursor.remove_val()),
            Self::RemoveValueAndPrune => ActionOutcome::Pruned(cursor.remove_val_and_prune()),
            Self::DescendFirstByte => ActionOutcome::Moved(cursor.descend_first_byte()),
            Self::DescendUntil => ActionOutcome::Moved(cursor.descend_until()),
            Self::ToNextSiblingByte => ActionOutcome::Moved(cursor.to_next_sibling_byte()),
            Self::AscendByte => ActionOutcome::Moved(cursor.ascend_byte()),
        }
    }
}

impl Observation {
    fn existing_prefix_length(&self, path: &[u8]) -> usize {
        (0..=path.len())
            .take_while(|length| self.prefixes.contains(&path[..*length]))
            .last()
            .expect("the model always holds the root")
    }

    fn child_bytes(&self, path: &[u8]) -> Vec<u8> {
        let mut children = Vec::new();
        let mut lower = Vec::with_capacity(path.len() + 1);
        lower.extend_from_slice(path);
        lower.push(0);
        while let Some(descendant) = self
            .prefixes
            .range::<[u8], _>((Bound::Included(lower.as_slice()), Bound::Unbounded))
            .next()
            .filter(|descendant| descendant.starts_with(path))
        {
            let byte = descendant[path.len()];
            children.push(byte);
            match byte.checked_add(1) {
                Some(successor) => lower[path.len()] = successor,
                None => break,
            }
        }
        children
    }

    fn holds_dangling_leaf(&self) -> bool {
        self.prefixes.iter().any(|prefix| {
            !prefix.is_empty() &&
                !self.values.contains_key(prefix) &&
                self.child_bytes(prefix).is_empty()
        })
    }

    fn holds_key_that_prefixes_another_key(&self) -> bool {
        self.values
            .keys()
            .zip(self.values.keys().skip(1))
            .any(|(key, successor)| successor.starts_with(key))
    }

    fn predict(
        &mut self,
        target: &[u8],
        floor: usize,
        action: CursorAction,
    ) -> Option<ActionOutcome> {
        match action {
            CursorAction::Nothing => Some(ActionOutcome::Idle),
            CursorAction::CreatePath => Some(ActionOutcome::Created(self.create(target))),
            CursorAction::SetValue(value) => Some(ActionOutcome::Replaced(self.set(target, value))),
            CursorAction::RemoveValue => Some(ActionOutcome::Removed(self.values.remove(target))),
            CursorAction::RemoveValueAndPrune => {
                let removed = self.values.remove(target).is_some();
                if removed && target.len() > floor && self.child_bytes(target).is_empty() {
                    let mut leaf = target.to_vec();
                    loop {
                        self.prefixes.remove(&leaf);
                        leaf.pop();
                        if leaf.len() == floor ||
                            self.values.contains_key(&leaf) ||
                            !self.child_bytes(&leaf).is_empty()
                        {
                            break;
                        }
                    }
                }
                Some(ActionOutcome::Pruned(removed))
            }
            CursorAction::DescendFirstByte |
            CursorAction::DescendUntil |
            CursorAction::ToNextSiblingByte |
            CursorAction::AscendByte => None,
        }
    }
}

#[derive(Clone, Debug)]
enum TrieSeed {
    Value(Vec<u8>, u64),
    DanglingPath(Vec<u8>),
    Fan {
        stem: Vec<u8>,
        width: u8,
        valued: bool,
    },
}

impl TrieSeed {
    fn endpoints(&self) -> Vec<(Vec<u8>, Option<u64>)> {
        match self {
            Self::Value(path, value) => vec![(path.clone(), Some(*value))],
            Self::DanglingPath(path) => vec![(path.clone(), None)],
            Self::Fan {
                stem,
                width,
                valued,
            } => (0..*width)
                .map(|ordinal| {
                    let child = [stem.as_slice(), &[ordinal * 4 + 1][..]].concat();
                    (child, valued.then_some(u64::from(ordinal)))
                })
                .collect(),
        }
    }

    fn plant(
        &self,
        oracle_map: &mut PathMap<u64>,
        subject_map: &mut PathMap<u64>,
        model: &mut Observation,
    ) {
        for (path, value) in self.endpoints() {
            match value {
                Some(value) => {
                    oracle_map.set_val_at(&path, value);
                    subject_map.set_val_at(&path, value);
                    model.set(&path, value);
                }
                None => {
                    oracle_map.create_path(&path);
                    subject_map.create_path(&path);
                    model.create(&path);
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
struct ProbeStep {
    relative: Vec<u8>,
    inspect: bool,
    action: CursorAction,
}

#[derive(Clone, Debug)]
struct ProbeSession {
    authority: Vec<u8>,
    shared: bool,
    positioned: bool,
    steps: Vec<ProbeStep>,
}

#[derive(Clone, Debug)]
struct ProbeCase {
    seeds: Vec<TrieSeed>,
    sessions: Vec<ProbeSession>,
}

struct ProbeSnapshot {
    oracle: PathMap<u64>,
    subject: PathMap<u64>,
    model: Observation,
    image: Vec<u8>,
}

macro_rules! probe_shapes {
    ($($shape:ident),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        enum ProbeShape {
            $($shape),+
        }

        const PROBE_SHAPES: &[ProbeShape] = &[$(ProbeShape::$shape),+];
    };
}

probe_shapes! {
    EmptyTrie,
    RootValue,
    DanglingLeaf,
    KeyThatPrefixesAnotherKey,
    TargetIsTheRoot,
    TargetEndsInsideAnEdge,
    TargetEndsAtAValuedLeaf,
    TargetEndsAtADanglingLeaf,
    TargetEndsAtABranch,
    TargetEndsAtAKeyThatPrefixesAnotherKey,
    TargetLeavesTheTrieAtTheRoot,
    TargetRunsBeyondAValuedLeaf,
    TargetRunsBeyondADanglingLeaf,
    TargetLeavesInsideAnEdge,
    TargetLeavesAtABranch,
    TargetLeavesAtAKeyThatPrefixesAnotherKey,
    WideRootProbed,
    WideInteriorNodeProbed,
    NarrowNodeProbed,
    TwoChildNodeProbed,
    ExistingStretchLongerThanANode,
    NothingLeftToProbe,
    MissingSuffixOfOneByte,
    MissingSuffixOfTwoBytes,
    MissingSuffixOfThreeOrMoreBytesBelowAnExistingStretch,
    RemainingTargetMissingEntirely,
    MissingSuffixLongerThanANode,
    SecondPartProbed,
    RootSharedWithASnapshot,
    NoSnapshotOfTheTrie,
    EmptyAuthority,
    ExistingAuthority,
    MissingAuthority,
    UnpositionedCursor,
    MoveSplitsTheAuthority,
    MoveFromAMissingPosition,
    MoveAscendsFirst,
    MoveFromTheZipperRoot,
    InspectedMove,
    UninspectedMove,
    SharedRootProbedWithoutInspectionThenWritten,
    SharedRootProbedWithoutInspectionThenLeft,
    PathCreated,
    ValueSetOnAMissingPath,
    ValueSetOnAnExistingPath,
    ValueReplaced,
    ValueRemoved,
    ValuedLeafPruned,
    ValueRemovedWithoutPruning,
    DescendedToTheFirstByte,
    DescendedUntilABranchOrValue,
    MovedToTheNextSibling,
    AscendedOneByte,
}

const LONGEST_NODE_KEY_BYTES: usize = 48;

struct ProbeCensus {
    classifies: bool,
    cases: usize,
    sessions: usize,
    compared_moves: usize,
    shapes: Vec<usize>,
}

impl ProbeCensus {
    fn new(classifies: bool) -> Self {
        Self {
            classifies,
            cases: 0,
            sessions: 0,
            compared_moves: 0,
            shapes: vec![0; PROBE_SHAPES.len()],
        }
    }

    fn count(&self, shape: ProbeShape) -> usize { self.shapes[shape as usize] }

    fn record_all(&mut self, observed: &[(bool, ProbeShape)]) {
        for (occurred, shape) in observed {
            if *occurred {
                self.shapes[*shape as usize] += 1;
            }
        }
    }

    fn record_move(
        &mut self,
        model: &Observation,
        session: &ProbeSession,
        step_index: usize,
        snapshots: usize,
        start: &[u8],
        start_missing: bool,
    ) {
        self.compared_moves += 1;
        if !self.classifies {
            return;
        }
        let step = &session.steps[step_index];
        let authority = session.authority.as_slice();
        let target = [authority, step.relative.as_slice()].concat();
        let overlap = start
            .iter()
            .zip(&target)
            .take_while(|(old, new)| old == new)
            .count();
        let boundary = model.existing_prefix_length(&target);
        let exists = boundary == target.len();
        let interior = boundary > 0;
        let children = model.child_bytes(&target[..boundary]).len();
        let valued = model.values.contains_key(&target[..boundary]);
        let remaining = target.len() - overlap;
        let existing_stretch = boundary.saturating_sub(overlap);
        let root: &[u8] = &[];
        let split = overlap < authority.len();
        let first_end = if split { authority.len() } else { target.len() };
        let first_exists = boundary >= first_end;
        let missing_suffix = target.len() - boundary;
        let probed = (overlap..=boundary)
            .map(|length| {
                let position = &target[..length];
                (length, model.child_bytes(position).len(), model.values.contains_key(position))
            })
            .collect::<Vec<_>>();
        let first_step = step_index == 0;
        let corner = first_step &&
            session.shared &&
            start.is_empty() &&
            remaining > 0 &&
            existing_stretch <= 1 &&
            !step.inspect;
        self.record_all(&[
            (
                first_step && model.prefixes.len() == 1 && model.values.is_empty(),
                ProbeShape::EmptyTrie,
            ),
            (first_step && model.values.contains_key(root), ProbeShape::RootValue),
            (first_step && model.holds_dangling_leaf(), ProbeShape::DanglingLeaf),
            (
                first_step && model.holds_key_that_prefixes_another_key(),
                ProbeShape::KeyThatPrefixesAnotherKey,
            ),
            (target.is_empty(), ProbeShape::TargetIsTheRoot),
            (exists && interior && children == 1 && !valued, ProbeShape::TargetEndsInsideAnEdge),
            (exists && interior && children == 0 && valued, ProbeShape::TargetEndsAtAValuedLeaf),
            (exists && interior && children == 0 && !valued, ProbeShape::TargetEndsAtADanglingLeaf),
            (exists && interior && children >= 2, ProbeShape::TargetEndsAtABranch),
            (
                exists && interior && valued && children >= 1,
                ProbeShape::TargetEndsAtAKeyThatPrefixesAnotherKey,
            ),
            (!exists && !interior, ProbeShape::TargetLeavesTheTrieAtTheRoot),
            (
                !exists && interior && children == 0 && valued,
                ProbeShape::TargetRunsBeyondAValuedLeaf,
            ),
            (
                !exists && interior && children == 0 && !valued,
                ProbeShape::TargetRunsBeyondADanglingLeaf,
            ),
            (!exists && interior && children == 1 && !valued, ProbeShape::TargetLeavesInsideAnEdge),
            (!exists && interior && children >= 2, ProbeShape::TargetLeavesAtABranch),
            (
                !exists && interior && children == 1 && valued,
                ProbeShape::TargetLeavesAtAKeyThatPrefixesAnotherKey,
            ),
            (
                remaining > 0 && overlap == 0 && model.child_bytes(root).len() >= 3,
                ProbeShape::WideRootProbed,
            ),
            (
                remaining > 0 &&
                    probed
                        .iter()
                        .any(|(length, width, _)| *length > 0 && *width >= 3),
                ProbeShape::WideInteriorNodeProbed,
            ),
            (
                remaining > 0 &&
                    probed
                        .iter()
                        .any(|(_, width, holds_value)| *width == 1 && !holds_value),
                ProbeShape::NarrowNodeProbed,
            ),
            (
                remaining > 0 && probed.iter().any(|(_, width, _)| *width == 2),
                ProbeShape::TwoChildNodeProbed,
            ),
            (existing_stretch > LONGEST_NODE_KEY_BYTES, ProbeShape::ExistingStretchLongerThanANode),
            (remaining == 0, ProbeShape::NothingLeftToProbe),
            (!exists && missing_suffix == 1, ProbeShape::MissingSuffixOfOneByte),
            (!exists && missing_suffix == 2, ProbeShape::MissingSuffixOfTwoBytes),
            (
                !exists && missing_suffix >= 3 && boundary > overlap,
                ProbeShape::MissingSuffixOfThreeOrMoreBytesBelowAnExistingStretch,
            ),
            (
                !exists && boundary == overlap && remaining >= 2,
                ProbeShape::RemainingTargetMissingEntirely,
            ),
            (
                !exists && missing_suffix > LONGEST_NODE_KEY_BYTES,
                ProbeShape::MissingSuffixLongerThanANode,
            ),
            (split && first_exists && !step.relative.is_empty(), ProbeShape::SecondPartProbed),
            (first_step && session.shared, ProbeShape::RootSharedWithASnapshot),
            (first_step && snapshots == 0, ProbeShape::NoSnapshotOfTheTrie),
            (first_step && authority.is_empty(), ProbeShape::EmptyAuthority),
            (
                first_step && !authority.is_empty() && model.prefixes.contains(authority),
                ProbeShape::ExistingAuthority,
            ),
            (
                first_step && !authority.is_empty() && !model.prefixes.contains(authority),
                ProbeShape::MissingAuthority,
            ),
            (first_step && !session.positioned, ProbeShape::UnpositionedCursor),
            (split, ProbeShape::MoveSplitsTheAuthority),
            (start_missing, ProbeShape::MoveFromAMissingPosition),
            (overlap < start.len(), ProbeShape::MoveAscendsFirst),
            (start.is_empty() && remaining > 0, ProbeShape::MoveFromTheZipperRoot),
            (step.inspect, ProbeShape::InspectedMove),
            (!step.inspect, ProbeShape::UninspectedMove),
            (
                corner &&
                    matches!(step.action, CursorAction::SetValue(_) | CursorAction::CreatePath),
                ProbeShape::SharedRootProbedWithoutInspectionThenWritten,
            ),
            (
                corner && step.action == CursorAction::Nothing,
                ProbeShape::SharedRootProbedWithoutInspectionThenLeft,
            ),
        ]);
    }

    fn record_outcome(
        &mut self,
        action: CursorAction,
        outcome: ActionOutcome,
        missing_before: bool,
        pruned: bool,
    ) {
        if !self.classifies {
            return;
        }
        let inserted =
            matches!((action, outcome), (CursorAction::SetValue(_), ActionOutcome::Replaced(None)));
        let removed_by_prune = outcome == ActionOutcome::Pruned(true);
        self.record_all(&[
            (outcome == ActionOutcome::Created(true), ProbeShape::PathCreated),
            (inserted && missing_before, ProbeShape::ValueSetOnAMissingPath),
            (inserted && !missing_before, ProbeShape::ValueSetOnAnExistingPath),
            (matches!(outcome, ActionOutcome::Replaced(Some(_))), ProbeShape::ValueReplaced),
            (matches!(outcome, ActionOutcome::Removed(Some(_))), ProbeShape::ValueRemoved),
            (removed_by_prune && pruned, ProbeShape::ValuedLeafPruned),
            (removed_by_prune && !pruned, ProbeShape::ValueRemovedWithoutPruning),
            (
                action == CursorAction::DescendFirstByte && outcome == ActionOutcome::Moved(true),
                ProbeShape::DescendedToTheFirstByte,
            ),
            (
                action == CursorAction::DescendUntil && outcome == ActionOutcome::Moved(true),
                ProbeShape::DescendedUntilABranchOrValue,
            ),
            (
                action == CursorAction::ToNextSiblingByte && outcome == ActionOutcome::Moved(true),
                ProbeShape::MovedToTheNextSibling,
            ),
            (
                action == CursorAction::AscendByte && outcome == ActionOutcome::Moved(true),
                ProbeShape::AscendedOneByte,
            ),
        ]);
    }

    fn report(&self) {
        println!("PROBECENSUS\tcases\t{}", self.cases);
        println!("PROBECENSUS\tsessions\t{}", self.sessions);
        println!("PROBECENSUS\tcompared moves\t{}", self.compared_moves);
        for shape in PROBE_SHAPES {
            println!("PROBESHAPE\t{shape:?}\t{}", self.count(*shape));
        }
    }

    fn require_every_shape(&self) {
        for shape in PROBE_SHAPES {
            assert!(self.count(*shape) > 0, "the generator never produced {shape:?}");
        }
    }
}

fn compare_probes_in_session(
    session: &ProbeSession,
    snapshots: usize,
    oracle_map: &mut PathMap<u64>,
    subject_map: &mut PathMap<u64>,
    model: &mut Observation,
    census: &RefCell<ProbeCensus>,
) -> Result<(), TestCaseError> {
    let authority = session.authority.as_slice();
    let mut oracle_count = model.values.len();
    let mut subject_count = model.values.len();
    {
        let mut oracle = Probe::ReadZipperFork.open(
            oracle_map,
            authority,
            &mut oracle_count,
            session.positioned,
        );
        let mut subject =
            Probe::WriteZipper.open(subject_map, authority, &mut subject_count, session.positioned);
        for (step_index, step) in session.steps.iter().enumerate() {
            let target = [authority, step.relative.as_slice()].concat();
            census.borrow_mut().record_move(
                model,
                session,
                step_index,
                snapshots,
                oracle.inner.path(),
                oracle.missing,
            );
            Probe::ReadZipperFork.move_to_path(&mut oracle, &step.relative);
            Probe::WriteZipper.move_to_path(&mut subject, &step.relative);
            let oracle_view = probe_view(&oracle, step.inspect);
            let subject_view = probe_view(&subject, step.inspect);
            prop_assert_eq!(
                &subject_view,
                &oracle_view,
                "the write-zipper probe (left) and the read-zipper fork probe (right) disagree \
                 after the move of step {} to {:?}",
                step_index,
                target
            );
            let boundary = model.existing_prefix_length(&target);
            prop_assert_eq!(
                oracle_view.focus.as_slice(),
                &target[..boundary],
                "the focus after the move of step {} is not the longest existing prefix of {:?}",
                step_index,
                target
            );
            prop_assert_eq!(oracle_view.existing_prefix_length, boundary);
            prop_assert_eq!(oracle_view.missing, boundary != target.len());
            prop_assert_eq!(oracle_view.path_exists, boundary == target.len());
            prop_assert_eq!(oracle_view.path.as_slice(), step.relative.as_slice());
            if oracle_view.missing {
                prop_assert_eq!(oracle_view.pending.as_slice(), target.as_slice());
            } else {
                prop_assert!(oracle_view.pending.is_empty());
            }
            if let Some(focus_view) = &oracle_view.focus_view {
                prop_assert!(focus_view.exists);
                prop_assert_eq!(focus_view.value, model.values.get(&target[..boundary]).copied());
                prop_assert_eq!(&focus_view.child_bytes, &model.child_bytes(&target[..boundary]));
                prop_assert_eq!(focus_view.child_count, focus_view.child_bytes.len());
            }
            let prefixes_before = model.prefixes.len();
            let expected = model.predict(&target, authority.len(), step.action);
            let oracle_outcome = step.action.apply(&mut oracle);
            let subject_outcome = step.action.apply(&mut subject);
            prop_assert_eq!(
                subject_outcome,
                oracle_outcome,
                "{:?} after the move of step {} to {:?} gave different results with the \
                 write-zipper probe (left) and the read-zipper fork probe (right)",
                step.action,
                step_index,
                target
            );
            if let Some(expected) = expected {
                prop_assert_eq!(
                    oracle_outcome,
                    expected,
                    "{:?} after the move of step {} to {:?} against the model",
                    step.action,
                    step_index,
                    target
                );
            }
            census.borrow_mut().record_outcome(
                step.action,
                oracle_outcome,
                oracle_view.missing,
                model.prefixes.len() < prefixes_before,
            );
            prop_assert_eq!(
                probe_view(&subject, step.inspect),
                probe_view(&oracle, step.inspect),
                "the cursors disagree after {:?} at step {} on {:?}: write-zipper probe (left), \
                 read-zipper fork probe (right)",
                step.action,
                step_index,
                target
            );
        }
    }
    prop_assert_eq!(oracle_count, model.values.len());
    prop_assert_eq!(subject_count, model.values.len());
    census.borrow_mut().sessions += 1;
    Ok(())
}

fn compare_probes_on_case(
    case: &ProbeCase,
    census: &RefCell<ProbeCensus>,
) -> Result<(), TestCaseError> {
    let mut model = Observation::default();
    let mut oracle_map = PathMap::<u64>::new();
    let mut subject_map = PathMap::<u64>::new();
    for seed in &case.seeds {
        seed.plant(&mut oracle_map, &mut subject_map, &mut model);
    }
    prop_assert_eq!(&observe(&oracle_map), &model, "the planted trie against its model");
    prop_assert_eq!(compact_image(&subject_map), compact_image(&oracle_map));
    let mut snapshots = Vec::with_capacity(case.sessions.len());
    for (session_index, session) in case.sessions.iter().enumerate() {
        if session.shared {
            snapshots.push(ProbeSnapshot {
                oracle: oracle_map.clone(),
                subject: subject_map.clone(),
                model: model.clone(),
                image: compact_image(&oracle_map),
            });
        }
        compare_probes_in_session(
            session,
            snapshots.len(),
            &mut oracle_map,
            &mut subject_map,
            &mut model,
            census,
        )?;
        let oracle_observation = observe(&oracle_map);
        prop_assert_eq!(
            &observe(&subject_map),
            &oracle_observation,
            "the maps differ after session {}: write-zipper probe (left), read-zipper fork probe \
             (right)",
            session_index
        );
        prop_assert_eq!(
            &oracle_observation,
            &model,
            "the map after session {} against the model",
            session_index
        );
        prop_assert_eq!(subject_map.val_count(), oracle_map.val_count());
        prop_assert_eq!(
            compact_image(&subject_map),
            compact_image(&oracle_map),
            "the compact images differ after session {}: write-zipper probe (left), read-zipper \
             fork probe (right)",
            session_index
        );
    }
    for snapshot in &snapshots {
        prop_assert_eq!(&observe(&snapshot.oracle), &snapshot.model);
        prop_assert_eq!(&observe(&snapshot.subject), &snapshot.model);
        prop_assert_eq!(&compact_image(&snapshot.oracle), &snapshot.image);
        prop_assert_eq!(&compact_image(&snapshot.subject), &snapshot.image);
    }
    census.borrow_mut().cases += 1;
    Ok(())
}

fn probe_key_segment() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        3 => (prop::sample::select(vec![0x11_u8, 0x22]), 1_usize..=6)
            .prop_map(|(byte, length)| vec![byte; length]),
        2 => (50_usize..=70).prop_map(|length| vec![0x33; length]),
        2 => any::<u8>().prop_map(|byte| vec![byte]),
        2 => any::<u8>().prop_map(|byte| vec![0x44, byte]),
        3 => prop::collection::vec(0_u8..4, 1..=3),
    ]
}

fn probe_key() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(probe_key_segment(), 0..=4).prop_map(|segments| segments.concat())
}

fn probe_tail() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        5 => Just(Vec::new()),
        2 => prop::collection::vec(any::<u8>(), 1..=3),
        2 => prop::collection::vec(0_u8..4, 1..=6),
        1 => (1_usize..=60).prop_map(|length| vec![0x33; length]),
    ]
}

#[derive(Clone, Debug)]
struct PathRecipe {
    key: prop::sample::Index,
    cut: Option<prop::sample::Index>,
    tail: Vec<u8>,
}

impl PathRecipe {
    fn resolve(&self, pool: &[Vec<u8>]) -> Vec<u8> {
        let key = &pool[self.key.index(pool.len())];
        let kept = self.cut.map_or(key.len(), |cut| cut.index(key.len() + 1));
        [&key[..kept], self.tail.as_slice()].concat()
    }
}

fn path_recipe() -> impl Strategy<Value = PathRecipe> {
    (
        any::<prop::sample::Index>(),
        prop::option::weighted(0.6, any::<prop::sample::Index>()),
        probe_tail(),
    )
        .prop_map(|(key, cut, tail)| PathRecipe { key, cut, tail })
}

fn authority_recipe() -> impl Strategy<Value = Option<PathRecipe>> {
    prop_oneof![
        5 => Just(None),
        3 => path_recipe().prop_map(|recipe| Some(PathRecipe { tail: Vec::new(), ..recipe })),
        2 => path_recipe().prop_map(Some),
    ]
}

#[derive(Clone, Debug)]
enum SeedRecipe {
    Value(PathRecipe, u64),
    DanglingPath(PathRecipe),
    Fan(PathRecipe, u8, bool),
}

impl SeedRecipe {
    fn resolve(&self, pool: &[Vec<u8>]) -> TrieSeed {
        match self {
            Self::Value(path, value) => TrieSeed::Value(path.resolve(pool), *value),
            Self::DanglingPath(path) => TrieSeed::DanglingPath(path.resolve(pool)),
            Self::Fan(stem, width, valued) => TrieSeed::Fan {
                stem: stem.resolve(pool),
                width: *width,
                valued: *valued,
            },
        }
    }
}

fn seed_recipe() -> impl Strategy<Value = SeedRecipe> {
    prop_oneof![
        6 => (path_recipe(), any::<u64>()).prop_map(|(path, value)| SeedRecipe::Value(path, value)),
        2 => path_recipe().prop_map(SeedRecipe::DanglingPath),
        2 => (path_recipe(), 3_u8..=64, any::<bool>())
            .prop_map(|(stem, width, valued)| SeedRecipe::Fan(stem, width, valued)),
    ]
}

fn cursor_action() -> impl Strategy<Value = CursorAction> {
    prop_oneof![
        4 => Just(CursorAction::Nothing),
        4 => any::<u64>().prop_map(CursorAction::SetValue),
        2 => Just(CursorAction::CreatePath),
        2 => Just(CursorAction::RemoveValue),
        2 => Just(CursorAction::RemoveValueAndPrune),
        1 => Just(CursorAction::DescendFirstByte),
        1 => Just(CursorAction::DescendUntil),
        1 => Just(CursorAction::ToNextSiblingByte),
        1 => Just(CursorAction::AscendByte),
    ]
}

fn probe_case() -> impl Strategy<Value = ProbeCase> {
    let step = (path_recipe(), any::<bool>(), cursor_action());
    let session = (
        authority_recipe(),
        any::<bool>(),
        prop::bool::weighted(0.8),
        prop::collection::vec(step, 1..=6),
    );
    (
        prop::collection::vec(probe_key(), 1..=6),
        prop::collection::vec(seed_recipe(), 0..=10),
        prop::collection::vec(session, 1..=3),
    )
        .prop_map(|(pool, seeds, sessions)| ProbeCase {
            seeds: seeds.iter().map(|seed| seed.resolve(&pool)).collect(),
            sessions: sessions
                .into_iter()
                .map(|(authority, shared, positioned, steps)| {
                    let authority = authority.map_or_else(Vec::new, |recipe| recipe.resolve(&pool));
                    let steps = steps
                        .into_iter()
                        .map(|(target, inspect, action)| {
                            let absolute = target.resolve(&pool);
                            let relative = absolute
                                .strip_prefix(authority.as_slice())
                                .map_or_else(|| absolute.clone(), <[u8]>::to_vec);
                            ProbeStep {
                                relative,
                                inspect,
                                action,
                            }
                        })
                        .collect();
                    ProbeSession {
                        authority,
                        shared,
                        positioned,
                        steps,
                    }
                })
                .collect(),
        })
}

fn run_probe_equivalence(cases: u32) {
    let census = RefCell::new(ProbeCensus::new(true));
    let config = ProptestConfig {
        cases,
        failure_persistence: None,
        max_shrink_iters: 4096,
        rng_algorithm: RngAlgorithm::ChaCha,
        ..ProptestConfig::default()
    };
    let mut runner =
        TestRunner::new_with_rng(config, TestRng::deterministic_rng(RngAlgorithm::ChaCha));
    if let Err(failure) = runner.run(&probe_case(), |case| compare_probes_on_case(&case, &census)) {
        panic!("{failure}");
    }
    let census = census.into_inner();
    census.report();
    assert_eq!(census.cases, usize::try_from(cases).expect("the case count fits usize"));
    census.require_every_shape();
}

#[test]
fn write_zipper_probe_matches_the_read_zipper_fork_probe_on_generated_tries() {
    run_probe_equivalence(1024);
}

#[test]
#[ignore = "long soak of the probe equivalence property; run on demand"]
fn write_zipper_probe_matches_the_read_zipper_fork_probe_soak() { run_probe_equivalence(65_536); }

#[test]
fn write_zipper_probe_matches_the_read_zipper_fork_probe_on_every_cut_of_long_edges() {
    const LONG_EDGE_BYTES: usize = 150;
    let long_edge = vec![0x33_u8; LONG_EDGE_BYTES];
    let branch = [&long_edge[..100], &[0x77][..]].concat();
    let tries = [
        vec![TrieSeed::Value(long_edge.clone(), 1)],
        vec![TrieSeed::DanglingPath(long_edge.clone())],
        vec![TrieSeed::Value(long_edge[..60].to_vec(), 1), TrieSeed::Value(long_edge.clone(), 2)],
        vec![TrieSeed::Value(long_edge.clone(), 1), TrieSeed::Value(branch, 2)],
        vec![
            TrieSeed::Fan {
                stem: Vec::new(),
                width: 8,
                valued: true,
            },
            TrieSeed::Value(long_edge.clone(), 1),
        ],
    ];
    let tails: [&[u8]; 3] = [&[], &[0x99], &[0x99; 6]];
    let starts: [&[u8]; 2] = [&[], &long_edge[..LONG_EDGE_BYTES / 2]];
    let census = RefCell::new(ProbeCensus::new(false));
    let mut expected_cases = 0;
    let mut expected_moves = 0;
    let check = |case: ProbeCase| {
        if let Err(failure) = compare_probes_on_case(&case, &census) {
            let sessions = case
                .sessions
                .iter()
                .map(|session| (session.shared, session.steps.len()))
                .collect::<Vec<_>>();
            panic!(
                "{failure}\nthe trie was planted from {:?}; (shared, steps) of each session: \
                 {sessions:?}",
                case.seeds
            );
        }
    };
    for seeds in &tries {
        let mut steps = Vec::with_capacity(2 * starts.len() * tails.len() * (LONG_EDGE_BYTES + 1));
        for cut in 0..=LONG_EDGE_BYTES {
            for tail in tails {
                for start in starts {
                    steps.push(ProbeStep {
                        relative: start.to_vec(),
                        inspect: true,
                        action: CursorAction::Nothing,
                    });
                    steps.push(ProbeStep {
                        relative: [&long_edge[..cut], tail].concat(),
                        inspect: true,
                        action: CursorAction::Nothing,
                    });
                }
            }
        }
        expected_cases += 1;
        expected_moves += steps.len();
        check(ProbeCase {
            seeds: seeds.clone(),
            sessions: vec![ProbeSession {
                authority: Vec::new(),
                shared: false,
                positioned: true,
                steps,
            }],
        });
        for cut in 0..=LONG_EDGE_BYTES {
            for tail in &tails[..2] {
                expected_cases += 1;
                expected_moves += 2;
                check(ProbeCase {
                    seeds: seeds.clone(),
                    sessions: vec![ProbeSession {
                        authority: Vec::new(),
                        shared: true,
                        positioned: true,
                        steps: vec![
                            ProbeStep {
                                relative: [&long_edge[..cut], *tail].concat(),
                                inspect: false,
                                action: CursorAction::SetValue(7),
                            },
                            ProbeStep {
                                relative: Vec::new(),
                                inspect: true,
                                action: CursorAction::Nothing,
                            },
                        ],
                    }],
                });
            }
        }
    }
    let census = census.into_inner();
    assert_eq!(census.cases, expected_cases);
    assert_eq!(census.compared_moves, expected_moves);
    assert_eq!(expected_moves, tries.len() * (LONG_EDGE_BYTES + 1) * (12 + 4));
}
