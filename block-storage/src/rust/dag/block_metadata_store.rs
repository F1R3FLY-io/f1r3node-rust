// See block-storage/src/main/scala/coop/rchain/blockstorage/dag/BlockMetadataStore.scala

use std::collections::{HashMap, HashSet};
#[cfg(any(test, feature = "test-internals"))]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use models::rust::block_hash::{BlockHash, BlockHashSerde};
use models::rust::block_metadata::BlockMetadata;
use models::rust::casper::pretty_printer::PrettyPrinter;
// Slashing-critical DagState lock is held inside the
// `BlockDagKeyValueStorage::get_representation_internal` RMW chain;
// migrating to `parking_lot::RwLock` aligns it with the parent
// crate's parking_lot migration (P1-3, slashing audit).
use parking_lot::RwLock;
use shared::rust::store::key_value_store::KvStoreError;
use shared::rust::store::key_value_typed_store::KeyValueTypedStore;
use shared::rust::store::key_value_typed_store_impl::KeyValueTypedStoreImpl;
use shared::rust::store::soak_snapshot::SnapshotError;

use super::dag_persistence::{DagPersistence, DagProgress};

pub(crate) struct DagStateCopy {
    pub(crate) sequence: u64,
    pub(crate) max_height: Option<i64>,
    pub(crate) dag_set: imbl::HashSet<BlockHash>,
    pub(crate) child_map: imbl::HashMap<BlockHash, imbl::HashSet<BlockHash>>,
    pub(crate) height_map: imbl::OrdMap<i64, imbl::HashSet<BlockHash>>,
    pub(crate) block_number_map: imbl::HashMap<BlockHash, i64>,
    pub(crate) main_parent_map: imbl::HashMap<BlockHash, BlockHash>,
    pub(crate) self_justification_map: imbl::HashMap<BlockHash, BlockHash>,
    pub(crate) last_finalized_block: Option<(BlockHash, i64)>,
    pub(crate) finalized_block_set: imbl::HashSet<BlockHash>,
}

pub struct BlockMetadataStore {
    store: KeyValueTypedStoreImpl<BlockHashSerde, BlockMetadata>,
    #[cfg(any(test, feature = "test-internals"))]
    reads: AtomicUsize,
    dag_state: Arc<RwLock<DagState>>,
    persistence: Option<Arc<DagPersistence>>,
    hot_window: i64,
}

/// In-memory DAG state using persistent immutable collections (imbl).
/// Clone is O(1) via structural sharing, enabling race-free snapshots.
#[derive(Clone)]
pub(crate) struct DagState {
    pub(crate) resident_height_map: imbl::OrdMap<i64, imbl::HashSet<BlockHash>>,
    pub(crate) edges: usize,
    pub(crate) sequence: u64,
    pub(crate) max_height: Option<i64>,
    pub(crate) cutoff: i64,
    /// Explicit pruning floor set by block-store GC. Distinguishes "evicted
    /// from in-memory hot window" (recoverable from disk) from "logically
    /// pruned" (lookup must return None). Only advances; monotone with
    /// GC's `effective_anchor`.
    pub(crate) pruning_cutoff: i64,
    pub(crate) total: u64,
    pub(crate) dag_set: imbl::HashSet<BlockHash>,
    pub(crate) child_map: imbl::HashMap<BlockHash, imbl::HashSet<BlockHash>>,
    pub(crate) height_map: imbl::OrdMap<i64, imbl::HashSet<BlockHash>>,
    // Lightweight per-block indices used by propose/finality hot paths to avoid
    // repeated metadata deserialization from LMDB.
    pub(crate) block_number_map: imbl::HashMap<BlockHash, i64>,
    pub(crate) main_parent_map: imbl::HashMap<BlockHash, BlockHash>,
    pub(crate) self_justification_map: imbl::HashMap<BlockHash, BlockHash>,
    // In general - at least genesis should be LFB.
    // But dagstate can be empty, as it is initialized before genesis is inserted.
    // Also lots of tests do not have genesis properly initialised, so fixing all this is pain.
    // So this is Option.
    pub(crate) last_finalized_block: Option<(BlockHash, i64)>,
    pub(crate) finalized_block_set: imbl::HashSet<BlockHash>,
}

// Keep the in-memory finalized set bounded; finalized truth is persisted in block metadata.
const FINALIZED_BLOCK_CACHE_MAX: usize = 50_000;
const FINALIZED_BLOCK_CACHE_RETAIN: usize = 25_000;

impl DagState {
    fn new() -> Self {
        Self {
            resident_height_map: imbl::OrdMap::new(),
            edges: 0,
            sequence: 0,
            max_height: None,
            cutoff: 0,
            pruning_cutoff: 0,
            total: 0,
            dag_set: imbl::HashSet::new(),
            child_map: imbl::HashMap::new(),
            height_map: imbl::OrdMap::new(),
            block_number_map: imbl::HashMap::new(),
            main_parent_map: imbl::HashMap::new(),
            self_justification_map: imbl::HashMap::new(),
            last_finalized_block: Some((BlockHash::new(), 0)),
            finalized_block_set: imbl::HashSet::new(),
        }
    }
}

struct BlockInfo {
    hash: BlockHash,
    parents: Vec<BlockHash>,
    main_parent: Option<BlockHash>,
    self_justification: Option<BlockHash>,
    block_num: i64,
    is_invalid: bool,
    is_directly_finalized: bool,
    is_finalized: bool,
}

impl BlockMetadataStore {
    fn prune_finalized_cache_if_needed(state: &mut DagState) {
        let len = state.finalized_block_set.len();
        if len <= FINALIZED_BLOCK_CACHE_MAX {
            return;
        }

        let to_remove = len.saturating_sub(FINALIZED_BLOCK_CACHE_RETAIN);
        let evict: Vec<BlockHash> = state
            .finalized_block_set
            .iter()
            .take(to_remove)
            .cloned()
            .collect();
        for hash in evict {
            state.finalized_block_set.remove(&hash);
        }
    }

    pub(crate) fn try_new(
        block_metadata_store: KeyValueTypedStoreImpl<BlockHashSerde, BlockMetadata>,
    ) -> Result<Self, KvStoreError> {
        let blocks_info = block_metadata_store.collect(|(hash, metadata)| {
            Some((
                hash.0.clone(),
                Self::block_metadata_to_info(&hash.0, metadata),
            ))
        })?;
        let blocks_info_map = blocks_info.into_iter().collect::<HashMap<_, _>>();
        let dag_state = Self::recreate_in_memory_state(blocks_info_map);
        Ok(Self {
            store: block_metadata_store,
            #[cfg(any(test, feature = "test-internals"))]
            reads: AtomicUsize::new(0),
            dag_state,
            persistence: None,
            hot_window: i64::MAX,
        })
    }

    pub(crate) fn capture_typed_store(
        &self,
    ) -> &KeyValueTypedStoreImpl<BlockHashSerde, BlockMetadata> {
        &self.store
    }

    pub(crate) fn capture_state(
        &self,
        deadline: Instant,
        wait: Duration,
    ) -> Result<DagStateCopy, SnapshotError> {
        let guard = self
            .dag_state
            .try_read_until(deadline)
            .ok_or(SnapshotError::LockTimeout(wait))?;
        Ok(DagStateCopy {
            sequence: guard.sequence,
            max_height: guard.max_height,
            dag_set: guard.dag_set.clone(),
            child_map: guard.child_map.clone(),
            height_map: guard.height_map.clone(),
            block_number_map: guard.block_number_map.clone(),
            main_parent_map: guard.main_parent_map.clone(),
            self_justification_map: guard.self_justification_map.clone(),
            last_finalized_block: guard.last_finalized_block.clone(),
            finalized_block_set: guard.finalized_block_set.clone(),
        })
    }

    #[cfg(any(test, feature = "test-internals"))]
    pub fn new(
        block_metadata_store: KeyValueTypedStoreImpl<BlockHashSerde, BlockMetadata>,
    ) -> Self {
        Self::try_new(block_metadata_store).expect("failed to restore test DAG metadata")
    }

    pub(crate) fn open_windowed(
        store: KeyValueTypedStoreImpl<BlockHashSerde, BlockMetadata>,
        persistence: Arc<DagPersistence>,
        hot_window: i64,
    ) -> Result<Self, KvStoreError> {
        if hot_window <= 0 {
            return Err(KvStoreError::InvalidArgument(
                "dag-hot-window-depth must be positive".into(),
            ));
        }
        let progress = persistence.recover()?;
        let cutoff = progress
            .lfb
            .as_ref()
            .map_or(0, |(_, height)| height.saturating_sub(hot_window).max(0));
        // Persist-aware pruning anchor; informational only right now since
        // lookup/contains/scan_height_range don't gate on it. Stored on
        // `state.pruning_cutoff` so a future walk-termination change can
        // read it, but it MUST NOT inflate `state.cutoff` — that field is
        // the hot-window residency floor, and widening it drops blocks
        // the proposer still needs from the in-memory set (observed as
        // `MissingBlock` during propose in CI).
        let pruning_cutoff = persistence.gc.effective_anchor()?.unwrap_or(0).max(0);
        let mut state = DagState::new();
        state.last_finalized_block = progress.lfb.clone();
        state.sequence = progress.sequence;
        state.max_height = progress.max_height;
        state.total = progress.total;
        state.cutoff = cutoff;
        state.pruning_cutoff = pruning_cutoff;
        let result = Self {
            store,
            #[cfg(any(test, feature = "test-internals"))]
            reads: AtomicUsize::new(0),
            dag_state: Arc::new(RwLock::new(state)),
            persistence: Some(persistence.clone()),
            hot_window,
        };
        let Some(max_height) = progress.max_height else {
            return Ok(result);
        };
        let mut after = None;
        loop {
            let page = persistence.history.scan_height_range(
                cutoff,
                max_height,
                progress.sequence,
                false,
                after.as_deref(),
                1024,
            )?;
            for hash in page.rows {
                let metadata = result.get_unsafe(&hash)?;
                let member = persistence
                    .history
                    .membership(&hash, progress.sequence)?
                    .ok_or_else(|| {
                        KvStoreError::KeyNotFound("height entry has no DAG membership".into())
                    })?;
                if member.height != metadata.block_number
                    || member.invalid != metadata.is_invalid()
                    || metadata.block_hash != hash
                {
                    return Err(KvStoreError::InvalidArgument(
                        "DAG height entry disagrees with metadata".into(),
                    ));
                }
                Self::add_block_to_dag_state(
                    result.dag_state.clone(),
                    Self::block_metadata_to_info(&hash, &metadata),
                );
                Self::prune_finalized_cache_if_needed(&mut result.dag_state.write());
            }
            after = page.next;
            if after.is_none() {
                break;
            }
        }
        result.dag_state.write().last_finalized_block = progress.lfb;
        Ok(result)
    }

    pub(crate) fn publish_committed(
        &mut self,
        metadata: &BlockMetadata,
        progress: &DagProgress,
    ) -> Result<(), KvStoreError> {
        {
            let mut state = self.dag_state.write();
            state.sequence = progress.sequence;
            state.max_height = progress.max_height;
            state.total = progress.total;
            state.last_finalized_block = progress.lfb.clone();
        }
        let resident = {
            let state = self.dag_state.read();
            metadata.block_number >= state.cutoff
                && state
                    .max_height
                    .is_some_and(|height| metadata.block_number <= height)
        };
        if resident {
            Self::add_block_to_dag_state(
                self.dag_state.clone(),
                Self::block_metadata_to_info(&metadata.block_hash, metadata),
            );
            Self::prune_finalized_cache_if_needed(&mut self.dag_state.write());
        }
        self.refresh_window()
    }

    pub(crate) fn refresh_window(&mut self) -> Result<(), KvStoreError> {
        if self.persistence.is_none() {
            return Ok(());
        }
        let cutoff = self
            .dag_state
            .read()
            .last_finalized_block
            .as_ref()
            .map_or(0, |(_, height)| {
                height.saturating_sub(self.hot_window).max(0)
            });
        self.evict_below(cutoff)
    }

    /// Externally supplied floor: evicts the in-memory window up to
    /// `cutoff`, matching `refresh_window`'s eviction shape but driven by
    /// an explicit height rather than `lfb - hot_window`. Used by block-
    /// store GC so walks cannot descend into pruned bodies — the pruning
    /// cutoff is also published so `lookup` returns `None` below it, even
    /// though history records persist on disk.
    pub fn advance_pruning_cutoff(&mut self, cutoff: i64) -> Result<(), KvStoreError> {
        if self.persistence.is_none() {
            return Ok(());
        }
        self.evict_below(cutoff)?;
        let mut state = self.dag_state.write();
        if cutoff > state.pruning_cutoff {
            state.pruning_cutoff = cutoff;
        }
        Ok(())
    }

    fn evict_below(&mut self, cutoff: i64) -> Result<(), KvStoreError> {
        let mut replacement = self.dag_state.read().clone();
        if cutoff <= replacement.cutoff {
            return Ok(());
        }
        let started = Instant::now();
        loop {
            let Some((height, hashes)) = replacement.resident_height_map.get_min() else {
                break;
            };
            let height = *height;
            if height >= cutoff {
                break;
            }
            let batch: Vec<_> = hashes.iter().take(1024).cloned().collect();
            let mut remaining = hashes.clone();
            for hash in batch {
                let metadata = self.get_unsafe(&hash)?;
                if metadata.block_number != height
                    || metadata.block_hash != hash
                    || metadata.is_invalid()
                        == replacement
                            .height_map
                            .get(&height)
                            .is_some_and(|hashes| hashes.contains(&hash))
                {
                    return Err(KvStoreError::InvalidArgument(
                        "resident DAG height disagrees with metadata".into(),
                    ));
                }
                replacement.dag_set.remove(&hash);
                replacement.block_number_map.remove(&hash);
                replacement.main_parent_map.remove(&hash);
                replacement.self_justification_map.remove(&hash);
                replacement.finalized_block_set.remove(&hash);
                remaining.remove(&hash);
                if let Some(mut hashes) = replacement.height_map.get(&height).cloned() {
                    hashes.remove(&hash);
                    if hashes.is_empty() {
                        replacement.height_map.remove(&height);
                    } else {
                        replacement.height_map.insert(height, hashes);
                    }
                }
                for parent in metadata.parents {
                    if let Some(mut children) = replacement.child_map.get(&parent).cloned() {
                        if children.remove(&hash).is_some() {
                            replacement.edges -= 1;
                        }
                        if children.is_empty() && !replacement.dag_set.contains(&parent) {
                            replacement.child_map.remove(&parent);
                        } else {
                            replacement.child_map.insert(parent, children);
                        }
                    }
                }
                if replacement
                    .child_map
                    .get(&hash)
                    .is_some_and(|children| children.is_empty())
                {
                    replacement.child_map.remove(&hash);
                }
            }
            if remaining.is_empty() {
                replacement.resident_height_map.remove(&height);
            } else {
                replacement.resident_height_map.insert(height, remaining);
            }
        }
        replacement.cutoff = cutoff;
        *self.dag_state.write() = replacement;
        metrics::histogram!("dag.eviction.time").record(started.elapsed().as_secs_f64());
        Ok(())
    }

    fn block_metadata_to_info(hash: &BlockHash, block_metadata: &BlockMetadata) -> BlockInfo {
        let main_parent = block_metadata.parents.first().cloned();
        let self_justification = block_metadata
            .justifications
            .iter()
            .find(|justification| justification.validator == block_metadata.sender)
            .map(|justification| justification.latest_block_hash.clone());

        BlockInfo {
            hash: hash.clone(),
            parents: block_metadata.parents.clone(),
            main_parent,
            self_justification,
            block_num: block_metadata.block_number,
            is_invalid: block_metadata.is_invalid(),
            is_directly_finalized: block_metadata.directly_finalized,
            is_finalized: block_metadata.finalized,
        }
    }

    pub fn add(&mut self, block_metadata: BlockMetadata) -> Result<(), KvStoreError> {
        if self.persistence.is_some() {
            return Err(KvStoreError::InvalidArgument(
                "windowed metadata must be added through DAG publication".into(),
            ));
        }
        let block_hash = block_metadata.block_hash.clone();
        let block_info = Self::block_metadata_to_info(&block_hash, &block_metadata);

        self.store
            .put_one(BlockHashSerde(block_hash), block_metadata)?;
        self.dag_state = Self::validate_dag_state(Self::add_block_to_dag_state(
            self.dag_state.clone(),
            block_info,
        ));

        Ok(())
    }

    /** Record new last finalized lock. Directly finalized is the output of finalizer,
     * indirectly finalized are new LFB ancestors. */
    pub fn record_finalized(
        &mut self,
        directly: BlockHash,
        indirectly: HashSet<BlockHash>,
        ft_value: f32,
    ) -> Result<(), KvStoreError> {
        if let Some(persistence) = &self.persistence {
            let progress = persistence.finalize(&directly, &indirectly, ft_value)?;
            let metadata = self.get_unsafe(&directly)?;
            {
                let mut state = self.dag_state.write();
                for hash in &indirectly {
                    if state.dag_set.contains(hash) {
                        state.finalized_block_set.insert(hash.clone());
                    }
                }
            }
            return self.publish_committed(&metadata, &progress);
        }
        let (rows, directly_number) =
            self.prepare_finalized_rows(&directly, &indirectly, ft_value)?;
        self.store.raw_store().put(rows)?;
        self.apply_finalized_in_memory(directly, directly_number, indirectly);
        Ok(())
    }

    pub(crate) fn prepare_finalized_rows(
        &self,
        directly: &BlockHash,
        indirectly: &HashSet<BlockHash>,
        ft_value: f32,
    ) -> Result<(Vec<(Vec<u8>, Vec<u8>)>, i64), KvStoreError> {
        let indirectly_serde: Vec<BlockHashSerde> = indirectly
            .iter()
            .map(|hash| BlockHashSerde(hash.clone()))
            .collect();
        let cur_metas_for_if = self.store.get_batch(&indirectly_serde)?;

        let mut new_meta_for_df = self.store.get_unsafe(&BlockHashSerde(directly.clone()))?;
        new_meta_for_df.finalized = true;
        new_meta_for_df.directly_finalized = true;
        if ft_value > new_meta_for_df.fault_tolerance_value {
            new_meta_for_df.fault_tolerance_value = ft_value;
        }
        let directly_number = new_meta_for_df.block_number;

        let mut rows = Vec::with_capacity(1 + cur_metas_for_if.len());
        rows.push((
            self.store.encode_key(&BlockHashSerde(directly.clone()))?,
            self.store.encode_value(&new_meta_for_df)?,
        ));
        for mut meta in cur_metas_for_if {
            meta.finalized = true;
            if meta.fault_tolerance_value < ft_value {
                meta.fault_tolerance_value = ft_value;
            }
            rows.push((
                self.store
                    .encode_key(&BlockHashSerde(meta.block_hash.clone()))?,
                self.store.encode_value(&meta)?,
            ));
        }
        Ok((rows, directly_number))
    }

    pub(crate) fn apply_finalized_in_memory(
        &self,
        directly: BlockHash,
        directly_number: i64,
        indirectly: HashSet<BlockHash>,
    ) {
        let mut dag_state_guard = self.dag_state.write();
        for hash in indirectly {
            if self.persistence.is_none() || dag_state_guard.dag_set.contains(&hash) {
                dag_state_guard.finalized_block_set.insert(hash);
            }
        }
        if self.persistence.is_none() || dag_state_guard.dag_set.contains(&directly) {
            dag_state_guard.finalized_block_set.insert(directly.clone());
        }
        if dag_state_guard
            .last_finalized_block
            .as_ref()
            .is_none_or(|(_, number)| *number <= directly_number)
        {
            dag_state_guard.last_finalized_block = Some((directly, directly_number));
        }
        Self::prune_finalized_cache_if_needed(&mut dag_state_guard);
    }

    pub(crate) fn raw_store(
        &self,
    ) -> &Arc<dyn shared::rust::store::key_value_store::KeyValueStore> {
        self.store.raw_store()
    }

    pub fn update_ft_if_higher(
        &mut self,
        block_hashes: HashSet<BlockHash>,
        ft_value: f32,
    ) -> Result<(), KvStoreError> {
        let serde_keys: Vec<BlockHashSerde> = block_hashes
            .iter()
            .map(|h| BlockHashSerde(h.clone()))
            .collect();
        let metas = self.store.get_batch(&serde_keys)?;

        let updates: Vec<(BlockHashSerde, BlockMetadata)> = metas
            .into_iter()
            .filter(|m| m.fault_tolerance_value < ft_value)
            .map(|mut m| {
                m.fault_tolerance_value = ft_value;
                (BlockHashSerde(m.block_hash.clone()), m)
            })
            .collect();

        if !updates.is_empty() {
            self.store.put(updates)?;
        }
        Ok(())
    }

    pub fn finalized_block_hashes(&self) -> HashSet<BlockHash> {
        self.dag_state
            .read()
            .finalized_block_set
            .iter()
            .cloned()
            .collect()
    }

    pub fn get(&self, hash: &BlockHash) -> Result<Option<BlockMetadata>, KvStoreError> {
        #[cfg(any(test, feature = "test-internals"))]
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.store.get_one(&BlockHashSerde(hash.clone()))
    }

    #[cfg(any(test, feature = "test-internals"))]
    pub fn read_count_for_tests(&self) -> usize { self.reads.load(Ordering::Relaxed) }

    /// Test-only corruption helper: deletes the persisted row while the
    /// in-memory `dag_state` still lists the hash (simulates a DAG set /
    /// metadata inconsistency for fail-closed tests).
    #[doc(hidden)]
    pub fn delete_kv_row_for_tests(&self, hash: &BlockHash) -> Result<(), KvStoreError> {
        self.store.delete(vec![BlockHashSerde(hash.clone())])
    }

    #[cfg(any(test, feature = "test-internals"))]
    pub fn restore_kv_row_for_tests(&self, metadata: BlockMetadata) -> Result<(), KvStoreError> {
        self.store
            .put_one(BlockHashSerde(metadata.block_hash.clone()), metadata)
    }

    pub fn get_unsafe(&self, hash: &BlockHash) -> Result<BlockMetadata, KvStoreError> {
        self.get(hash)?.ok_or_else(|| {
            KvStoreError::KeyNotFound(format!(
                "BlockMetadataStore is missing key {}",
                PrettyPrinter::build_string_bytes(&hash.to_vec())
            ))
        })
    }

    // DAG state operations — all return O(1) clones via imbl structural sharing

    pub(crate) fn dag_state(&self) -> &Arc<RwLock<DagState>> { &self.dag_state }

    pub fn pruning_cutoff(&self) -> i64 { self.dag_state.read().pruning_cutoff }

    pub fn dag_set(&self) -> imbl::HashSet<BlockHash> { self.dag_state.read().dag_set.clone() }

    pub fn contains(&self, hash: &BlockHash) -> bool {
        self.dag_state.read().dag_set.contains(hash)
    }

    pub fn child_map(&self) -> imbl::HashMap<BlockHash, imbl::HashSet<BlockHash>> {
        self.dag_state.read().child_map.clone()
    }

    pub fn height_map(&self) -> imbl::OrdMap<i64, imbl::HashSet<BlockHash>> {
        self.dag_state.read().height_map.clone()
    }

    pub fn block_number_map(&self) -> imbl::HashMap<BlockHash, i64> {
        self.dag_state.read().block_number_map.clone()
    }

    pub fn main_parent_map(&self) -> imbl::HashMap<BlockHash, BlockHash> {
        self.dag_state.read().main_parent_map.clone()
    }

    pub fn self_justification_map(&self) -> imbl::HashMap<BlockHash, BlockHash> {
        self.dag_state.read().self_justification_map.clone()
    }

    pub fn last_finalized_block(&self) -> BlockHash {
        self.dag_state
            .read()
            .last_finalized_block
            .as_ref()
            .expect("DagState does not contain lastFinalizedBlock. Are you calling this on empty BlockDagStorage? Otherwise there is a bug.")
            .0
            .clone()
    }

    pub fn finalized_block_set(&self) -> imbl::HashSet<BlockHash> {
        self.dag_state.read().finalized_block_set.clone()
    }

    fn add_block_to_dag_state(
        state: Arc<RwLock<DagState>>,
        block_info: BlockInfo,
    ) -> Arc<RwLock<DagState>> {
        let hash = &block_info.hash;
        let mut state_guard = state.write();

        // Update dag set / all blocks in the DAG
        state_guard.dag_set.insert(hash.clone());
        let mut resident_height = state_guard
            .resident_height_map
            .get(&block_info.block_num)
            .cloned()
            .unwrap_or_default();
        resident_height.insert(hash.clone());
        state_guard
            .resident_height_map
            .insert(block_info.block_num, resident_height);

        // Update children relation map
        // Create entry for current block (with empty children set initially)
        if !state_guard.child_map.contains_key(hash) {
            state_guard
                .child_map
                .insert(hash.clone(), imbl::HashSet::new());
        }

        // Add current block as child to all its parents
        for parent in block_info.parents.iter() {
            let mut children = state_guard
                .child_map
                .get(parent)
                .cloned()
                .unwrap_or_else(imbl::HashSet::new);
            if children.insert(hash.clone()).is_none() {
                state_guard.edges += 1;
            }
            state_guard.child_map.insert(parent.clone(), children);
        }

        // Update height map
        if !block_info.is_invalid {
            let mut hashes = state_guard
                .height_map
                .get(&block_info.block_num)
                .cloned()
                .unwrap_or_else(imbl::HashSet::new);
            hashes.insert(hash.clone());
            state_guard.height_map.insert(block_info.block_num, hashes);
        }

        state_guard
            .block_number_map
            .insert(hash.clone(), block_info.block_num);

        if let Some(main_parent) = block_info.main_parent {
            state_guard
                .main_parent_map
                .insert(hash.clone(), main_parent);
        }

        if let Some(self_justification) = block_info.self_justification {
            state_guard
                .self_justification_map
                .insert(hash.clone(), self_justification);
        }

        if block_info.is_directly_finalized
            && state_guard
                .last_finalized_block
                .as_ref()
                .is_none_or(|&(_, height)| height <= block_info.block_num)
        {
            state_guard.last_finalized_block = Some((hash.clone(), block_info.block_num));
        }

        if block_info.is_finalized {
            state_guard.finalized_block_set.insert(block_info.hash);
        }

        state.clone()
    }

    fn validate_dag_state(dag_state: Arc<RwLock<DagState>>) -> Arc<RwLock<DagState>> {
        let dag_state_guard = dag_state.read();
        let height_map = &dag_state_guard.height_map;
        // Validate height map index (block numbers) are in sequence without holes
        let (min, max) = if !height_map.is_empty() {
            (
                height_map.get_min().unwrap().0,
                height_map.get_max().unwrap().0 + 1,
            )
        } else {
            (0, 0)
        };
        // A non-contiguous height map is a sanity-check failure, not a reason to
        // crash the node mid-validation. Log it for investigation and continue;
        // this is a diagnostic invariant, not a correctness gate.
        if max - min != height_map.len() as i64 {
            tracing::warn!(
                target: "f1r3fly.block_storage",
                min,
                max,
                len = height_map.len(),
                keys = ?height_map.keys().cloned().collect::<Vec<i64>>(),
                "DAG store height map has block numbers not in sequence",
            );
        }
        drop(dag_state_guard);
        dag_state.clone()
    }

    fn recreate_in_memory_state(
        blocks_info_map: HashMap<BlockHash, BlockInfo>,
    ) -> Arc<RwLock<DagState>> {
        let empty_state = Arc::new(RwLock::new(DagState::new()));

        // Add blocks to DAG state
        let dag_state = blocks_info_map
            .into_iter()
            .fold(empty_state, |state, (_, block_info)| {
                Self::add_block_to_dag_state(state, block_info)
            });

        Self::validate_dag_state(dag_state)
    }
}

#[cfg(test)]
mod tests {
    //! Unit tests for `BlockMetadataStore` DAG state maintenance: index and
    //! relation accessors, height-map exclusion of invalid blocks, finalized
    //! ancestry marking with LFB advancement, monotone finality-target
    //! updates, and restart recovery of in-memory state from persisted
    //! metadata. Every test builds its store over an `InMemoryKeyValueStore`,
    //! so no filesystem setup or teardown is required.

    use models::rust::block_implicits::get_random_block;
    use models::rust::casper::protocol::casper_message::{BlockMessage, Justification};
    use rspace_plus_plus::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore;
    use shared::rust::store::key_value_store::KeyValueStore;

    use super::*;

    fn block(number: i64, parents: Vec<BlockHash>) -> BlockMessage {
        get_random_block(
            Some(number),
            None,
            None,
            None,
            None,
            None,
            None,
            Some(parents),
            Some(vec![]),
            None,
            None,
            Some(vec![]),
            None,
            None,
        )
    }

    fn meta(block: &BlockMessage) -> BlockMetadata {
        BlockMetadata::from_block(block, None, None, None)
    }

    fn store_over(kv: Arc<InMemoryKeyValueStore>) -> BlockMetadataStore {
        BlockMetadataStore::new(KeyValueTypedStoreImpl::new(kv))
    }

    /// An in-memory store whose writes fail.
    #[derive(Clone)]
    struct RefusingWrites(Arc<InMemoryKeyValueStore>);

    impl KeyValueStore for RefusingWrites {
        fn as_any(&self) -> &dyn std::any::Any { self }

        fn get(&self, keys: &Vec<Vec<u8>>) -> Result<Vec<Option<Vec<u8>>>, KvStoreError> {
            self.0.get(keys)
        }

        fn put(&self, _kv_pairs: Vec<(Vec<u8>, Vec<u8>)>) -> Result<(), KvStoreError> {
            Err(KvStoreError::IoError("write refused".to_string()))
        }

        fn put_one_if_absent(&self, _key: Vec<u8>, _value: Vec<u8>) -> Result<bool, KvStoreError> {
            Err(KvStoreError::IoError("write refused".to_string()))
        }

        fn delete(&self, keys: Vec<Vec<u8>>) -> Result<usize, KvStoreError> { self.0.delete(keys) }

        fn delete_if_value(&self, key: &Vec<u8>, expected: &Vec<u8>) -> Result<bool, KvStoreError> {
            self.0.delete_if_value(key, expected)
        }

        fn iterate(&self, f: fn(Vec<u8>, Vec<u8>)) -> Result<(), KvStoreError> { self.0.iterate(f) }

        fn iterate_while(
            &self,
            f: &mut dyn FnMut(Vec<u8>, Vec<u8>) -> Result<bool, KvStoreError>,
        ) -> Result<(), KvStoreError> {
            self.0.iterate_while(f)
        }

        fn clone_box(&self) -> Box<dyn KeyValueStore> { Box::new(self.clone()) }

        fn to_map(&self) -> Result<std::collections::BTreeMap<Vec<u8>, Vec<u8>>, KvStoreError> {
            self.0.to_map()
        }

        fn print_store(&self) -> Result<(), KvStoreError> { self.0.print_store() }

        fn non_empty(&self) -> Result<bool, KvStoreError> { self.0.non_empty() }

        fn size_bytes(&self) -> usize { self.0.size_bytes() }
    }

    #[test]
    fn a_failed_write_leaves_the_dag_state_unchanged() {
        let mut store = BlockMetadataStore::new(KeyValueTypedStoreImpl::new(Arc::new(
            RefusingWrites(Arc::new(InMemoryKeyValueStore::new())),
        )));
        let genesis = block(0, vec![]);
        assert!(store.add(meta(&genesis)).is_err());
        assert!(!store.contains(&genesis.block_hash));
        assert!(store.dag_set().is_empty());
        assert!(store.block_number_map().is_empty());
    }

    #[test]
    fn add_indexes_relations_and_accessors_expose_them() {
        let mut store = store_over(Arc::new(InMemoryKeyValueStore::new()));
        let genesis = block(0, vec![]);
        let mut child = block(1, vec![genesis.block_hash.clone()]);
        child.justifications = vec![Justification {
            validator: child.sender.clone(),
            latest_block_hash: genesis.block_hash.clone(),
        }];

        store.add(meta(&genesis)).unwrap();
        store.add(meta(&child)).unwrap();

        assert!(store.contains(&genesis.block_hash));
        assert!(store.contains(&child.block_hash));
        assert!(!store.contains(&BlockHash::from(vec![0u8; 32])));
        assert_eq!(store.dag_set().len(), 2);

        let children = store.child_map().get(&genesis.block_hash).cloned().unwrap();
        assert!(children.contains(&child.block_hash));
        assert!(store.child_map().get(&child.block_hash).unwrap().is_empty());

        assert!(store
            .height_map()
            .get(&0)
            .unwrap()
            .contains(&genesis.block_hash));
        assert!(store
            .height_map()
            .get(&1)
            .unwrap()
            .contains(&child.block_hash));
        assert_eq!(store.block_number_map().get(&child.block_hash), Some(&1));
        assert_eq!(
            store.main_parent_map().get(&child.block_hash),
            Some(&genesis.block_hash)
        );
        assert_eq!(
            store.self_justification_map().get(&child.block_hash),
            Some(&genesis.block_hash)
        );

        assert_eq!(store.get(&child.block_hash).unwrap(), Some(meta(&child)));
        assert_eq!(store.get_unsafe(&child.block_hash).unwrap(), meta(&child));
        assert!(matches!(
            store.get_unsafe(&BlockHash::from(vec![0u8; 32])),
            Err(KvStoreError::KeyNotFound(_))
        ));
    }

    #[test]
    fn invalid_blocks_stay_out_of_the_height_map() {
        let mut store = store_over(Arc::new(InMemoryKeyValueStore::new()));
        let invalid = block(5, vec![]);
        store
            .add(BlockMetadata::from_block(
                &invalid,
                Some(BlockHash::from(vec![6; 32])),
                None,
                None,
            ))
            .unwrap();

        assert!(store.contains(&invalid.block_hash));
        assert!(store.height_map().get(&5).is_none());
    }

    #[test]
    fn record_finalized_marks_blocks_and_advances_the_lfb() {
        let mut store = store_over(Arc::new(InMemoryKeyValueStore::new()));
        let genesis = block(0, vec![]);
        let b1 = block(1, vec![genesis.block_hash.clone()]);
        let b2 = block(2, vec![b1.block_hash.clone()]);
        for b in [&genesis, &b1, &b2] {
            store.add(meta(b)).unwrap();
        }

        store
            .record_finalized(
                b2.block_hash.clone(),
                HashSet::from([genesis.block_hash.clone(), b1.block_hash.clone()]),
                0.5,
            )
            .unwrap();

        assert_eq!(store.last_finalized_block(), b2.block_hash);
        let finalized = store.finalized_block_hashes();
        for b in [&genesis, &b1, &b2] {
            assert!(finalized.contains(&b.block_hash));
            assert!(store.finalized_block_set().contains(&b.block_hash));
        }

        let b2_meta = store.get_unsafe(&b2.block_hash).unwrap();
        assert!(b2_meta.finalized);
        assert!(b2_meta.directly_finalized);
        assert_eq!(b2_meta.fault_tolerance_value, 0.5);

        let b1_meta = store.get_unsafe(&b1.block_hash).unwrap();
        assert!(b1_meta.finalized);
        assert!(!b1_meta.directly_finalized);
        assert_eq!(b1_meta.fault_tolerance_value, 0.5);

        store
            .record_finalized(genesis.block_hash.clone(), HashSet::new(), 0.7)
            .unwrap();
        assert_eq!(
            store.last_finalized_block(),
            b2.block_hash,
            "a lower-height finalization must not regress the LFB"
        );
        assert_eq!(
            store
                .get_unsafe(&genesis.block_hash)
                .unwrap()
                .fault_tolerance_value,
            0.7
        );
    }

    #[test]
    fn update_ft_if_higher_only_raises() {
        let mut store = store_over(Arc::new(InMemoryKeyValueStore::new()));
        let genesis = block(0, vec![]);
        store.add(meta(&genesis)).unwrap();
        store
            .record_finalized(genesis.block_hash.clone(), HashSet::new(), 0.5)
            .unwrap();

        store
            .update_ft_if_higher(HashSet::from([genesis.block_hash.clone()]), 0.9)
            .unwrap();
        assert_eq!(
            store
                .get_unsafe(&genesis.block_hash)
                .unwrap()
                .fault_tolerance_value,
            0.9
        );

        store
            .update_ft_if_higher(HashSet::from([genesis.block_hash.clone()]), 0.1)
            .unwrap();
        assert_eq!(
            store
                .get_unsafe(&genesis.block_hash)
                .unwrap()
                .fault_tolerance_value,
            0.9
        );
    }

    #[test]
    fn restart_recreates_dag_state_from_persisted_metadata() {
        let kv = Arc::new(InMemoryKeyValueStore::new());
        let genesis = block(0, vec![]);
        let b1 = block(1, vec![genesis.block_hash.clone()]);
        {
            let mut store = store_over(kv.clone());
            store.add(meta(&genesis)).unwrap();
            store.add(meta(&b1)).unwrap();
            store
                .record_finalized(
                    b1.block_hash.clone(),
                    HashSet::from([genesis.block_hash.clone()]),
                    0.8,
                )
                .unwrap();
        }

        let restored = store_over(kv);
        assert!(restored.contains(&genesis.block_hash));
        assert!(restored.contains(&b1.block_hash));
        assert_eq!(restored.last_finalized_block(), b1.block_hash);
        assert!(restored.finalized_block_set().contains(&genesis.block_hash));
        assert!(restored.finalized_block_set().contains(&b1.block_hash));
        assert!(restored
            .child_map()
            .get(&genesis.block_hash)
            .unwrap()
            .contains(&b1.block_hash));
        assert!(restored
            .height_map()
            .get(&1)
            .unwrap()
            .contains(&b1.block_hash));
    }
}
