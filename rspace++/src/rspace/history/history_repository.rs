use std::marker::PhantomData;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use shared::rust::store::key_value_store::KeyValueStore;

use super::instances::rspace_history_reader_impl::RSpaceHistoryReaderImpl;
use crate::rspace::errors::{HistoryError, HistoryRepositoryError};
use crate::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use crate::rspace::history::checkpoint_writer::KvCheckpointWriter;
use crate::rspace::history::cold_store_codec::ColdStoreCodec;
use crate::rspace::history::history::{History, HistoryInstances};
use crate::rspace::history::history_reader::HistoryReader;
use crate::rspace::history::history_repository_impl::HistoryRepositoryImpl;
use crate::rspace::history::instances::radix_history::RadixHistory;
use crate::rspace::history::prune_guard::{PassStart, PruneGuard};
use crate::rspace::history::root_repository::RootRepository;
use crate::rspace::history::roots_store::RootsStoreInstances;
use crate::rspace::hot_store_action::HotStoreAction;
use crate::rspace::hot_store_trie_action::HotStoreTrieAction;
use crate::rspace::state::instances::rspace_exporter_store::RSpaceExporterStore;
use crate::rspace::state::instances::rspace_importer_store::RSpaceImporterStore;
use crate::rspace::state::rspace_exporter::RSpaceExporter;
use crate::rspace::state::rspace_importer::RSpaceImporter;

// See rspace/src/main/scala/coop/rchain/rspace/history/HistoryRepository.scala
pub trait HistoryRepository<C: Clone, P: Clone, A: Clone, K: Clone>: Send + Sync {
    fn checkpoint(
        &self,
        actions: Vec<HotStoreAction<C, P, A, K>>,
    ) -> Box<dyn HistoryRepository<C, P, A, K> + Send + Sync + 'static>;

    fn do_checkpoint(
        &self,
        actions: Vec<HotStoreTrieAction<C, P, A, K>>,
    ) -> Box<dyn HistoryRepository<C, P, A, K> + Send + Sync + 'static>;

    fn reset(
        &self,
        root: &Blake2b256Hash,
    ) -> Result<Box<dyn HistoryRepository<C, P, A, K> + Send + Sync + 'static>, HistoryError>;

    fn history(&self) -> Arc<Mutex<Box<dyn History>>>;

    fn exporter(&self) -> Arc<dyn RSpaceExporter>;

    fn importer(&self) -> Arc<dyn RSpaceImporter>;

    fn get_history_reader(
        &self,
        state_hash: &Blake2b256Hash,
    ) -> Result<Box<dyn HistoryReader<Blake2b256Hash, C, P, A, K>>, HistoryError>;

    fn get_history_reader_struct(
        &self,
        state_hash: &Blake2b256Hash,
    ) -> Result<RSpaceHistoryReaderImpl<C, P, A, K>, HistoryError>;

    fn root(&self) -> Blake2b256Hash;

    /// Record a root hash in the roots store so that subsequent `reset` calls
    /// can find it via `validate_root`. This is needed during
    /// LFS bootstrap to register `emptyStateHashFixed` before genesis replay.
    fn record_root(&self, root: &Blake2b256Hash) -> Result<(), HistoryError>;

    /// True when this node holds the state at `root`: the root is recorded and
    /// its trie has not been swept by history pruning. The empty root is
    /// always held.
    fn contains_root(&self, root: &Blake2b256Hash) -> Result<bool, HistoryError>;

    /// True when `root` was recorded here, whether or not its trie is still
    /// held.
    fn root_recorded(&self, root: &Blake2b256Hash) -> Result<bool, HistoryError>;

    /// Raw access to the LMDB-backed trie-node store. Used by rspace-history
    /// pruning (issue #923, Option D) to walk every node hash in the env
    /// via `scan_page` + `delete`, after a mark walk from each retained
    /// root has built the reachable-hash set. Exposes trie nodes only —
    /// cold-store datums/continuations and the roots store are separate
    /// environments and not accessible here.
    fn history_store(&self) -> Arc<dyn KeyValueStore>;

    /// Open a new GC pass and lock in the pin view it will use.
    ///
    /// Bumps the `PruneGuard` generation (ageing out pins past
    /// `PIN_RETENTION_PASSES`), briefly takes the exclusive side to force
    /// in-flight writers to finish their stage+pin+write window, and takes a
    /// pin snapshot for
    /// [`prune_history_atomic_in_pass`][Self::prune_history_atomic_in_pass].
    fn begin_prune_pass(&self) -> PrunePass;

    /// Atomic mark-and-sweep of the trie-node store against `retained_roots`.
    ///
    /// One-shot form of [`begin_prune_pass`][Self::begin_prune_pass] and
    /// [`prune_history_atomic_in_pass`][Self::prune_history_atomic_in_pass]
    /// that counts unreferenced cold entries without deleting them.
    ///
    /// Issue #1061: the implementation holds the rspace-level `PruneGuard`
    /// exclusive side in short bursts so no runtime `do_checkpoint` or
    /// `reset` can run its content-addressed `contains` + `put` window
    /// while the sweep is deleting. Pre-#1061 the helper leaned on LMDB
    /// per-write serialisation alone and lost nodes to the race between
    /// the writer's `contains` check (which skips keys already in the
    /// store) and its subsequent `put`.
    ///
    /// `retained_roots` is the caller-supplied set of roots whose subtrees
    /// MUST survive. The implementation unions this with its `PruneGuard`
    /// pinned-roots snapshot (recently-committed checkpoints + recent
    /// reset targets) before the mark walk, so roots a writer committed
    /// before the DAG caught up also survive. The casper-side caller
    /// (`prune_history_once`) builds the caller set from
    /// `compute_gc_retention_roots` plus the empty root.
    ///
    /// Returns a pair of counters so operators can see the pass's work.
    fn prune_history_atomic(
        &self,
        retained_roots: &[Blake2b256Hash],
    ) -> Result<HistoryPruneResult, HistoryError>;

    /// Atomic mark-and-sweep against `retained_roots` using the pin view
    /// captured by [`begin_prune_pass`][Self::begin_prune_pass].
    ///
    /// Same mark + sweep contract as
    /// [`prune_history_atomic`][Self::prune_history_atomic]. After the
    /// trie-node sweep, the cold leaf store is swept against the leaves
    /// the same mark reached: `cold` decides whether unreferenced cold
    /// entries are deleted or only counted.
    fn prune_history_atomic_in_pass(
        &self,
        retained_roots: &[Blake2b256Hash],
        pass: &PrunePass,
        cold: ColdSweep,
    ) -> Result<HistoryPruneResult, HistoryError>;
}

/// What a GC pass does with cold entries no live trie node references.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColdSweep {
    Delete,
    Count,
}

/// Shared handle for one GC pass: the [`PassStart`] bookkeeping the
/// `PruneGuard` returned when the pass opened, plus the pin snapshot
/// (after age-based eviction) the pass marks from.
#[derive(Debug, Clone)]
pub struct PrunePass {
    /// Counters `PruneGuard::begin_pass` returned.
    pub pass: PassStart,
    /// Pins after age-based eviction and a brief writer quiesce.
    pub pinned: Vec<Blake2b256Hash>,
}

/// Counters for one atomic prune pass.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HistoryPruneResult {
    /// Trie nodes reachable from the retained roots at pass time.
    pub marked: usize,
    /// Trie nodes deleted (keys present in the env, not in the mark set).
    pub swept: usize,
    /// Issue #1098 observability. Pinned roots in the initial snapshot,
    /// after age-based eviction at `begin_pass`.
    pub pins_initial: usize,
    /// Pinned roots evicted by age at the start of this pass.
    pub pins_evicted: usize,
    /// Pinned roots that appeared between delete batches during the pass
    /// (writer committed a checkpoint mid-sweep). Each such root triggers
    /// an under-exclusive DFS into the mark set.
    pub pins_mid_pass_added: usize,
    /// Trie nodes reached by walking from the initial-snapshot pins alone.
    /// Compare with `marked` to see how much of the mark set the pins
    /// contribute vs. the caller's DAG walk.
    pub marked_from_pins: usize,
    /// Number of delete batches (brief exclusive-lock windows) the pass
    /// executed. A high count with low per-batch stalls is the shape the
    /// #1098 fix aims for; the pre-fix code held one long batch instead.
    pub batches: usize,
    /// Trie nodes the mark walk reached but the store does not hold. The
    /// cold entries only their subtrees reference count as unreferenced.
    pub missing_nodes: usize,
    /// Cold entries scanned.
    pub cold_scanned: usize,
    /// Cold entries no live trie node references.
    pub cold_unreferenced: usize,
    /// Unreferenced cold entries deleted; zero under [`ColdSweep::Count`].
    pub cold_deleted: usize,
    /// Cold sweep batches (brief exclusive-lock windows).
    pub cold_batches: usize,
}

pub struct HistoryRepositoryInstances<C, P, A, K> {
    _marker: PhantomData<(C, P, A, K)>,
}

pub const PREFIX_DATUM: u8 = 0x00;
pub const PREFIX_KONT: u8 = 0x01;
pub const PREFIX_JOINS: u8 = 0x02;

impl<C, P, A, K> HistoryRepositoryInstances<C, P, A, K>
where
    C: Clone + Send + Sync + Serialize + for<'a> Deserialize<'a> + 'static,
    P: Clone + Send + Sync + Serialize + for<'a> Deserialize<'a> + 'static,
    A: Clone + Send + Sync + Serialize + for<'a> Deserialize<'a> + 'static,
    K: Clone + Send + Sync + Serialize + for<'a> Deserialize<'a> + 'static,
{
    pub fn lmdb_repository(
        history_key_value_store: Arc<dyn KeyValueStore>,
        roots_key_value_store: Arc<dyn KeyValueStore>,
        cold_key_value_store: Arc<dyn KeyValueStore>,
    ) -> Result<
        Box<dyn HistoryRepository<C, P, A, K> + Send + Sync + 'static>,
        HistoryRepositoryError,
    > {
        Self::lmdb_repository_with_strict_missing_leaf(
            history_key_value_store,
            roots_key_value_store,
            cold_key_value_store,
            false,
        )
    }

    /// `strict_missing_leaf` (issue #1225): when true, readers
    /// constructed from this repository error on a missing cold-store
    /// leaf instead of silently returning empty data. Wired from
    /// `casper.enable-strict-missing-leaf`.
    pub fn lmdb_repository_with_strict_missing_leaf(
        history_key_value_store: Arc<dyn KeyValueStore>,
        roots_key_value_store: Arc<dyn KeyValueStore>,
        cold_key_value_store: Arc<dyn KeyValueStore>,
        strict_missing_leaf: bool,
    ) -> Result<
        Box<dyn HistoryRepository<C, P, A, K> + Send + Sync + 'static>,
        HistoryRepositoryError,
    > {
        let cold_key_value_store = ColdStoreCodec::ensure(cold_key_value_store);

        // Roots store
        let roots_repository = RootRepository {
            roots_store: Box::new(RootsStoreInstances::roots_store(roots_key_value_store.clone())),
        };

        // Every space spawned from this repository resets to the root it
        // works on, so the repository itself starts at the empty root.
        let history = HistoryInstances::create(
            RadixHistory::empty_root_node_hash(),
            history_key_value_store.clone(),
        )?;

        // Cold store
        // let cold_store =
        // ColdStoreInstances::cold_store(cold_key_value_store.clone());

        // RSpace importer/exporter / directly operates on Store (lmdb)
        let exporter = RSpaceExporterStore::create(
            history_key_value_store.clone(),
            cold_key_value_store.clone(),
        );
        let importer = RSpaceImporterStore::create(
            history_key_value_store.clone(),
            cold_key_value_store.clone(),
            roots_key_value_store.clone(),
        );

        Ok(Box::new(HistoryRepositoryImpl {
            current_history: Arc::new(Mutex::new(Box::new(history))),
            roots_repository: Arc::new(Mutex::new(roots_repository)),
            checkpoint_writer: Arc::new(KvCheckpointWriter {
                history: history_key_value_store.clone(),
                roots: roots_key_value_store,
            }),
            leaf_store: cold_key_value_store,
            history_kv_store: history_key_value_store,
            rspace_exporter: Arc::new(exporter),
            rspace_importer: Arc::new(importer),
            prune_guard: Arc::new(PruneGuard::new()),
            strict_missing_leaf,
            _marker: PhantomData,
        }))
    }
}
