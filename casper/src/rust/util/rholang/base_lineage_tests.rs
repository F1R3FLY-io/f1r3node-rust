use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::mem::size_of;
use std::time::{Duration, Instant};

use block_storage::rust::dag::ancestry::{DagAncestryStats, DagAncestryStore};
use models::rust::block_hash::BlockHash;
use prost::bytes::Bytes;
use shared::rust::dag::observation_work::{NoopWork, WorkMeter};
use shared::rust::store::key_value_store::{KvStoreError, MissingBlockContext};

use super::{
    base_lineage_walk, base_lineage_walk_measured, check_merge_floor_distance, BaseLineageDag,
    BASE_LINEAGE_PARENT_CACHE_SLOTS, MAX_FLOOR_DISTANCE_BLOCKS,
};
use crate::rust::errors::CasperError;

fn block(id: u32) -> BlockHash { Bytes::copy_from_slice(&id.to_be_bytes()) }

fn missing(hash: &BlockHash) -> KvStoreError {
    KvStoreError::MissingBlock {
        hash: hash.clone(),
        context: MissingBlockContext::new("base lineage test"),
    }
}

#[derive(Clone, Default)]
struct LineageDag {
    numbers: HashMap<BlockHash, i64>,
    parents: HashMap<BlockHash, Vec<BlockHash>>,
    main_parents: HashMap<BlockHash, Option<BlockHash>>,
    parent_reads: Cell<usize>,
    number_reads: Cell<usize>,
    missing_reads: RefCell<Vec<BlockHash>>,
    oracle_visits: Cell<usize>,
    oracle_parent_reads: Cell<usize>,
    oracle_ancestor_checks: Cell<usize>,
    oracle_max_visited: Cell<usize>,
    oracle_max_queue: Cell<usize>,
}

impl LineageDag {
    fn add(&mut self, id: u32, height: i64, parents: &[u32]) {
        let hash = block(id);
        let parent_hashes: Vec<BlockHash> = parents.iter().copied().map(block).collect();
        let main_parent = parent_hashes.first().cloned();
        self.numbers.insert(hash.clone(), height);
        self.parents.insert(hash.clone(), parent_hashes);
        self.main_parents.insert(hash, main_parent);
    }

    fn parent_reads(&self) -> usize { self.parent_reads.get() }

    fn reset_measured_reads(&self) {
        self.parent_reads.set(0);
        self.number_reads.set(0);
        self.missing_reads.borrow_mut().clear();
    }

    fn reset_oracle_stats(&self) {
        self.oracle_visits.set(0);
        self.oracle_parent_reads.set(0);
        self.oracle_ancestor_checks.set(0);
        self.oracle_max_visited.set(0);
        self.oracle_max_queue.set(0);
    }

    fn missing_reads(&self) -> Vec<BlockHash> { self.missing_reads.borrow().clone() }
}

impl DagAncestryStore for LineageDag {
    fn block_number_unsafe(&self, hash: &BlockHash) -> Result<i64, KvStoreError> {
        self.number_reads.set(self.number_reads.get() + 1);
        match self.numbers.get(hash).copied() {
            Some(number) => Ok(number),
            None => {
                self.missing_reads.borrow_mut().push(hash.clone());
                Err(missing(hash))
            }
        }
    }

    fn parents_metered<W: WorkMeter>(
        &self,
        meter: &W,
        hash: &BlockHash,
    ) -> Result<Vec<BlockHash>, KvStoreError> {
        meter.lookup()?;
        self.parent_reads.set(self.parent_reads.get() + 1);
        match self.parents.get(hash) {
            Some(parents) => Ok(parents.clone()),
            None => {
                self.missing_reads.borrow_mut().push(hash.clone());
                Err(missing(hash))
            }
        }
    }
}

impl BaseLineageDag for LineageDag {
    fn main_parent(&self, hash: &BlockHash) -> Result<Option<BlockHash>, CasperError> {
        Ok(self.main_parents.get(hash).cloned().flatten())
    }
}

fn oracle_is_dag_ancestor(
    dag: &LineageDag,
    ancestor: &BlockHash,
    descendant: &BlockHash,
) -> Result<bool, CasperError> {
    dag.oracle_ancestor_checks
        .set(dag.oracle_ancestor_checks.get() + 1);
    if ancestor == descendant {
        return Ok(true);
    }
    let stop_height = dag.block_number_unsafe(ancestor)?;
    let mut visited: HashSet<BlockHash> = HashSet::new();
    let mut queue: VecDeque<BlockHash> = VecDeque::new();
    visited.insert(descendant.clone());
    queue.push_back(descendant.clone());
    dag.oracle_max_visited
        .set(dag.oracle_max_visited.get().max(1));
    dag.oracle_max_queue.set(dag.oracle_max_queue.get().max(1));
    while let Some(current) = queue.pop_front() {
        dag.oracle_visits.set(dag.oracle_visits.get() + 1);
        if current == *ancestor {
            return Ok(true);
        }
        let height = dag.block_number_unsafe(&current)?;
        if height <= stop_height {
            continue;
        }
        dag.oracle_parent_reads
            .set(dag.oracle_parent_reads.get() + 1);
        let parents = dag.parents_metered(&NoopWork, &current)?;
        for parent in parents {
            if visited.insert(parent.clone()) {
                queue.push_back(parent.clone());
            }
        }
        let visited_len = visited.len();
        if visited_len > dag.oracle_max_visited.get() {
            dag.oracle_max_visited.set(visited_len);
        }
        let queue_len = queue.len();
        if queue_len > dag.oracle_max_queue.get() {
            dag.oracle_max_queue.set(queue_len);
        }
    }
    Ok(false)
}

fn oracle_base_lineage_walk(
    dag: &LineageDag,
    scope_anchor_hash: &BlockHash,
    floor_block_number: i64,
    parent_hashes: &[BlockHash],
) -> Result<HashSet<BlockHash>, CasperError> {
    let mut base_lineage_blocks: HashSet<BlockHash> = HashSet::new();
    let mut cursor = Some(scope_anchor_hash.clone());
    while let Some(hash) = cursor {
        let number = dag.block_number_unsafe(&hash)?;
        if number <= floor_block_number {
            break;
        }
        let mut seen_by_every_other_parent = true;
        for other in parent_hashes.iter().skip(1) {
            if !oracle_is_dag_ancestor(dag, &hash, other)? {
                seen_by_every_other_parent = false;
                break;
            }
        }
        if seen_by_every_other_parent {
            break;
        }
        base_lineage_blocks.insert(hash.clone());
        cursor = dag.main_parent(&hash)?;
    }
    Ok(base_lineage_blocks)
}

#[test]
fn stops_at_the_floor_and_at_the_first_common_ancestor_above_it() {
    let mut floor_common = LineageDag::default();
    floor_common.add(0, 0, &[]);
    for (id, parent) in [(1, 0), (2, 1), (3, 2)] {
        floor_common.add(id, i64::from(id), &[parent]);
    }
    for (id, parent) in [(10, 0), (11, 10), (12, 11)] {
        floor_common.add(id, i64::from(id - 9), &[parent]);
    }
    let parents = [block(3), block(12)];
    let expected: HashSet<BlockHash> = [block(3), block(2), block(1)].into_iter().collect();
    let actual = base_lineage_walk(&floor_common, &block(3), 0, &parents).expect("walk");
    assert_eq!(actual, expected);
    assert_eq!(
        actual,
        oracle_base_lineage_walk(&floor_common, &block(3), 0, &parents).unwrap()
    );

    let mut common_above_floor = LineageDag::default();
    common_above_floor.add(0, 0, &[]);
    common_above_floor.add(1, 1, &[0]);
    common_above_floor.add(2, 2, &[1]);
    common_above_floor.add(3, 3, &[2]);
    common_above_floor.add(10, 2, &[1]);
    let parents = [block(3), block(10)];
    let expected: HashSet<BlockHash> = [block(3), block(2)].into_iter().collect();
    let actual = base_lineage_walk(&common_above_floor, &block(3), 0, &parents).expect("walk");
    assert_eq!(actual, expected);
    assert_eq!(
        actual,
        oracle_base_lineage_walk(&common_above_floor, &block(3), 0, &parents).unwrap()
    );
}

#[test]
fn early_exit_does_not_touch_missing_metadata_and_errors_follow_parent_order() {
    let mut early_exit = LineageDag::default();
    early_exit.add(0, 0, &[]);
    early_exit.add(1, 1, &[0]);
    early_exit.add(2, 2, &[1, 9]);
    let parents = [block(1), block(2)];
    let actual = base_lineage_walk(&early_exit, &block(1), 0, &parents).expect("walk");
    assert!(actual.is_empty());
    assert!(early_exit.missing_reads().is_empty());
    assert_eq!(
        actual,
        oracle_base_lineage_walk(&early_exit, &block(1), 0, &parents).unwrap()
    );

    for (parents, first_missing) in [([91, 92], 91), ([92, 91], 92)] {
        let mut truncated = LineageDag::default();
        truncated.add(0, 0, &[]);
        truncated.add(1, 1, &[0]);
        truncated.add(2, 2, &parents);
        let parent_hashes = [block(1), block(2)];
        let error = base_lineage_walk(&truncated, &block(1), 0, &parent_hashes)
            .expect_err("missing parent must fail");
        match error {
            CasperError::BlockNotHeld(ref hash, _) => assert_eq!(hash, &block(first_missing)),
            other => panic!("unexpected error: {other:?}"),
        }
        assert_eq!(truncated.missing_reads(), vec![block(first_missing)]);
        let oracle_error = oracle_base_lineage_walk(&truncated, &block(1), 0, &parent_hashes)
            .expect_err("oracle must fail");
        assert_eq!(error.to_string(), oracle_error.to_string());
    }

    let mut missing_parents = LineageDag::default();
    missing_parents.add(0, 0, &[]);
    missing_parents.add(1, 0, &[0]);
    missing_parents.add(2, 2, &[91]);
    missing_parents.numbers.insert(block(91), 1);
    let parents = [block(1), block(2)];
    let error = base_lineage_walk(&missing_parents, &block(1), -1, &parents)
        .expect_err("missing parent list must fail");
    match error {
        CasperError::BlockNotHeld(ref hash, _) => assert_eq!(hash, &block(91)),
        other => panic!("unexpected error: {other:?}"),
    }
    assert_eq!(missing_parents.missing_reads(), vec![block(91)]);
    let oracle_error = oracle_base_lineage_walk(&missing_parents, &block(1), -1, &parents)
        .expect_err("oracle must fail");
    assert_eq!(error.to_string(), oracle_error.to_string());
}

#[test]
fn branch_parent_lists_are_reused_across_candidates() {
    let mut dag = LineageDag::default();
    dag.add(0, 0, &[]);
    for id in 1..=128 {
        let parent = if id == 1 { 0 } else { id - 1 };
        dag.add(id, i64::from(id), &[parent]);
    }
    for depth in 1..=128 {
        let id = 1000 + depth;
        let parent = if depth == 1 { 0 } else { 1000 + depth - 1 };
        dag.add(id, i64::from(depth), &[parent]);
    }
    let parents = [block(128), block(1128)];
    let actual = base_lineage_walk(&dag, &block(128), 0, &parents).expect("walk");
    let expected: HashSet<BlockHash> = (1..=128).map(block).collect();
    assert_eq!(actual, expected);
    assert_eq!(dag.parent_reads(), 127);
    assert!(dag.parent_reads() < (127 * 128) / 2);
    assert_eq!(
        actual,
        oracle_base_lineage_walk(&dag, &block(128), 0, &parents).unwrap()
    );
}

fn next_random(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    *state >> 32
}

fn generated_dag(seed: u64, truncate: bool) -> (LineageDag, Vec<BlockHash>, BlockHash, i64) {
    let mut state = seed.wrapping_add(1);
    let mut dag = LineageDag::default();
    let node_count = 24u32;
    dag.add(0, 0, &[]);
    let mut heights: HashMap<u32, i64> = HashMap::from([(0, 0)]);
    for id in 1..node_count {
        let parent_count = (next_random(&mut state) % 4) as usize;
        let mut parents: Vec<u32> = Vec::new();
        for _ in 0..parent_count {
            let candidate = (next_random(&mut state) % u64::from(id)) as u32;
            if !parents.contains(&candidate) {
                parents.push(candidate);
            }
        }
        if parents.is_empty() {
            parents.push((next_random(&mut state) % u64::from(id)) as u32);
        }
        let height = parents
            .iter()
            .map(|parent| heights[parent])
            .max()
            .unwrap_or(0)
            + 1;
        dag.add(id, height, &parents);
        heights.insert(id, height);
    }
    let parent_count = 1 + (next_random(&mut state) % 4) as usize;
    let mut parents = Vec::new();
    while parents.len() < parent_count {
        let id = 1 + (next_random(&mut state) % u64::from(node_count - 1)) as u32;
        let hash = block(id);
        if !parents.contains(&hash) {
            parents.push(hash);
        }
    }
    let anchor = parents[0].clone();
    let mut ancestors = Vec::new();
    let mut cursor = dag.main_parents[&anchor].clone();
    while let Some(hash) = cursor {
        ancestors.push(dag.numbers[&hash]);
        cursor = dag.main_parents[&hash].clone();
    }
    let floor = ancestors[(next_random(&mut state) % ancestors.len() as u64) as usize];
    if truncate {
        let removed = 1 + (next_random(&mut state) % u64::from(node_count - 1)) as u32;
        dag.numbers.remove(&block(removed));
        dag.parents.remove(&block(removed));
        dag.main_parents.remove(&block(removed));
    }
    (dag, parents, anchor, floor)
}

#[test]
fn missing_metadata_and_cache_do_not_carry_to_the_next_walk() {
    let mut dag = LineageDag::default();
    dag.add(0, 0, &[]);
    dag.add(1, 1, &[0]);
    dag.add(2, 2, &[91]);
    let parents = [block(1), block(2)];
    let first = base_lineage_walk(&dag, &block(1), 0, &parents);
    match first {
        Err(CasperError::BlockNotHeld(hash, _)) => assert_eq!(hash, block(91)),
        other => panic!("expected missing block, got {other:?}"),
    }
    dag.add(91, 1, &[0]);
    let second = base_lineage_walk(&dag, &block(1), 0, &parents).expect("second walk");
    let expected: HashSet<BlockHash> = [block(1)].into_iter().collect();
    assert_eq!(second, expected);
    assert_eq!(
        second,
        oracle_base_lineage_walk(&dag, &block(1), 0, &parents).expect("oracle")
    );
}

#[test]
fn generated_dags_match_the_oracle_including_truncation() {
    let mut parent_counts = HashSet::new();
    let mut floor_heights = HashSet::new();
    let mut failures = 0;
    for seed in 0..200u64 {
        for truncate in [false, true] {
            let (dag, parents, anchor, floor) = generated_dag(seed, truncate);
            assert_eq!(anchor, parents[0]);
            parent_counts.insert(parents.len());
            floor_heights.insert(floor);
            let actual = base_lineage_walk(&dag, &anchor, floor, &parents);
            let oracle = oracle_base_lineage_walk(&dag, &anchor, floor, &parents);
            match (actual, oracle) {
                (Ok(actual), Ok(oracle)) => assert_eq!(actual, oracle, "seed={seed}"),
                (Err(actual), Err(oracle)) => {
                    failures += 1;
                    assert_eq!(actual.to_string(), oracle.to_string(), "seed={seed}");
                }
                (actual, oracle) => {
                    panic!("seed={seed} truncate={truncate}: actual={actual:?}, oracle={oracle:?}")
                }
            }
        }
    }
    assert_eq!(parent_counts, HashSet::from([1, 2, 3, 4]));
    assert!(floor_heights.len() >= 3);
    assert!(failures > 0);
}

#[test]
fn fallback_anchor_at_the_floor_does_not_read_parent_lists() {
    let mut dag = LineageDag::default();
    dag.add(1, 1, &[]);
    let floor = block(1);
    let parents = [block(2), block(3)];

    let actual = base_lineage_walk(&dag, &floor, 1, &parents).unwrap();
    let original = oracle_base_lineage_walk(&dag, &floor, 1, &parents).unwrap();

    assert_ne!(floor, parents[0]);
    assert!(actual.is_empty());
    assert_eq!(actual, original);
    assert_eq!(dag.parent_reads(), 0);
    assert!(dag.missing_reads().is_empty());
}

#[test]
fn dense_dag_caps_retained_parent_slots_and_preserves_results_and_errors() {
    let width = 100;
    let depth = 8;
    let mut dag = LineageDag::default();
    dag.add(0, 0, &[]);
    for height in 1..=depth {
        dag.add(height, i64::from(height), &[height - 1]);
    }
    let mut previous_layer = vec![0];
    for height in 1..=depth {
        let layer: Vec<u32> = (0..width).map(|i| height * width + i).collect();
        for id in &layer {
            dag.add(*id, i64::from(height), &previous_layer);
        }
        previous_layer = layer;
    }
    let anchor = block(depth);
    let parents = [anchor.clone(), block(previous_layer[0])];

    let (actual, stats) = base_lineage_walk_measured(&dag, &anchor, 0, &parents).unwrap();
    assert_eq!(
        actual,
        oracle_base_lineage_walk(&dag, &anchor, 0, &parents).unwrap()
    );
    assert!(
        stats.parent_cache_entries + stats.parent_cache_edges <= BASE_LINEAGE_PARENT_CACHE_SLOTS
    );
    assert!(dag.parent_reads() > stats.parent_cache_entries);
    assert!(
        stats.parent_cache_entries + stats.parent_cache_edges + width as usize + 1
            > BASE_LINEAGE_PARENT_CACHE_SLOTS
    );

    let missing_parent_list = block(2 * width);
    dag.parents.remove(&missing_parent_list);
    dag.reset_measured_reads();
    let actual = base_lineage_walk(&dag, &anchor, 0, &parents).unwrap_err();
    assert_eq!(dag.missing_reads(), vec![missing_parent_list.clone()]);
    dag.reset_measured_reads();
    let original = oracle_base_lineage_walk(&dag, &anchor, 0, &parents).unwrap_err();
    assert_eq!(actual.to_string(), original.to_string());
    assert_eq!(dag.missing_reads(), vec![missing_parent_list]);
}

#[test]
fn floor_distance_at_limit_allows_the_walk() {
    let depth = MAX_FLOOR_DISTANCE_BLOCKS;
    let (dag, parents) = clustered_dag(2, depth as usize);
    check_merge_floor_distance(depth, 0, parents.len()).unwrap();

    let actual = base_lineage_walk(&dag, &parents[0], 0, &parents).unwrap();
    assert_eq!(actual.len(), depth as usize);
    assert_eq!(
        actual,
        oracle_base_lineage_walk(&dag, &parents[0], 0, &parents).unwrap()
    );
}

#[test]
fn floor_distance_above_limit_refuses_before_walking() {
    let floor = 10;
    let distance = 257;
    let parents = 2;
    let actual = check_merge_floor_distance(distance, floor, parents)
        .expect_err("must reject above the floor-distance cap");
    let original = CasperError::FloorDistanceExceeded {
        distance,
        cap: 256,
        floor_block: floor,
        parents,
    };
    assert_eq!(actual.to_string(), original.to_string());
}

fn clustered_dag(parent_count: usize, depth: usize) -> (LineageDag, Vec<BlockHash>) {
    let mut dag = LineageDag::default();
    dag.add(0, 0, &[]);
    for id in 1..=depth as u32 {
        dag.add(id, i64::from(id), &[id - 1]);
    }
    let mut parents = vec![block(depth as u32)];
    for index in 0..parent_count.saturating_sub(2) {
        let id = 100_000 + index as u32;
        dag.add(id, depth as i64, &[(depth - 1) as u32]);
        parents.push(block(id));
    }
    let mut spoiler = 0u32;
    for height in 1..=depth as u32 {
        let id = 200_000 + height;
        dag.add(id, i64::from(height), &[spoiler]);
        spoiler = id;
    }
    parents.push(block(spoiler));
    (dag, parents)
}

fn disjoint_dag(parent_count: usize, depth: usize) -> (LineageDag, Vec<BlockHash>) {
    let mut dag = LineageDag::default();
    dag.add(0, 0, &[]);
    for id in 1..=depth as u32 {
        dag.add(id, i64::from(id), &[id - 1]);
    }
    let mut parents = vec![block(depth as u32)];
    for branch in 0..parent_count.saturating_sub(1) {
        let mut previous = 0u32;
        let base = 10_000 * (branch as u32 + 1);
        for height in 1..=depth as u32 {
            let id = base + height;
            dag.add(id, i64::from(height), &[previous]);
            previous = id;
        }
        parents.push(block(previous));
    }
    (dag, parents)
}

fn cache_bytes(stats: &DagAncestryStats) -> usize {
    let hash_size = size_of::<BlockHash>();
    let vec_size = size_of::<Vec<BlockHash>>();
    let map_overhead = 24usize;
    stats.parent_cache_entries * (hash_size + vec_size + map_overhead)
        + stats.parent_cache_edges * hash_size
        + stats.height_cache_entries * (hash_size + size_of::<i64>() + map_overhead)
}

fn working_bytes(max_visited: usize, max_queue: usize) -> usize {
    let hash_size = size_of::<BlockHash>();
    max_visited * (hash_size + 16) + max_queue * hash_size
}

fn measure_case(
    name: &str,
    dag: &LineageDag,
    anchor: &BlockHash,
    floor: i64,
    parents: &[BlockHash],
    iterations: usize,
) {
    dag.reset_measured_reads();
    let (new_blocks, stats) =
        base_lineage_walk_measured(dag, anchor, floor, parents).expect("measured walk");
    let new_reads = dag.parent_reads.get();

    dag.reset_oracle_stats();
    let old_blocks = oracle_base_lineage_walk(dag, anchor, floor, parents).expect("oracle walk");
    assert_eq!(new_blocks, old_blocks, "lineage mismatch in {name}");
    let old_reads = dag.oracle_parent_reads.get();
    let old_visits = dag.oracle_visits.get();
    let old_checks = dag.oracle_ancestor_checks.get();

    let mut new_elapsed = Duration::ZERO;
    let mut old_elapsed = Duration::ZERO;
    for _ in 0..iterations {
        let started = Instant::now();
        let _ = base_lineage_walk(dag, anchor, floor, parents).expect("new timing walk");
        new_elapsed += started.elapsed();
        let started = Instant::now();
        let _ = oracle_base_lineage_walk(dag, anchor, floor, parents).expect("old timing walk");
        old_elapsed += started.elapsed();
    }
    let new_ms = new_elapsed.as_secs_f64() * 1000.0 / iterations as f64;
    let old_ms = old_elapsed.as_secs_f64() * 1000.0 / iterations as f64;
    let old_peak = working_bytes(dag.oracle_max_visited.get(), dag.oracle_max_queue.get());
    let new_cache = cache_bytes(&stats);
    let new_peak = old_peak.saturating_add(new_cache);
    let speedup = old_ms / new_ms.max(f64::EPSILON);
    println!(
        "{name}\told_reads={old_reads}\tnew_reads={new_reads}\tvisits={old_visits}/{}\tchecks={old_checks}/{}\told_peak_mem_est={old_peak}\tnew_peak_mem_est={new_peak}\tcache_bytes={new_cache}\told_ms={old_ms:.3}\tnew_ms={new_ms:.3}\tspeedup={speedup:.2}x",
        stats.visits, stats.ancestor_checks
    );
}

#[test]
#[ignore]
fn base_lineage_measurements() {
    println!("case\tmetrics");
    for depth in [8usize, 64, 128, 256] {
        for parent_count in [2usize, 4, 16, 100] {
            let (dag, parents) = clustered_dag(parent_count, depth);
            let iterations = if parent_count == 100 && depth >= 128 {
                1
            } else if depth >= 128 {
                2
            } else {
                5
            };
            measure_case(
                &format!("clustered-p{parent_count}-d{depth}"),
                &dag,
                &block(depth as u32),
                0,
                &parents,
                iterations,
            );
        }
    }
    for depth in [8usize, 64, 128, 256] {
        for parent_count in [2usize, 4, 16, 100] {
            let (dag, parents) = disjoint_dag(parent_count, depth);
            let iterations = if depth >= 128 { 2 } else { 5 };
            measure_case(
                &format!("disjoint-p{parent_count}-d{depth}"),
                &dag,
                &block(depth as u32),
                0,
                &parents,
                iterations,
            );
        }
    }
    let (shallow, shallow_parents) = clustered_dag(4, 8);
    measure_case(
        "shallow-floor4-p4-d8",
        &shallow,
        &block(8),
        4,
        &shallow_parents,
        5,
    );
}
