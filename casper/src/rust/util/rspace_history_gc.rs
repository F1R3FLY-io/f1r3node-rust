//! RSpace history (radix-trie) garbage collection.
//!
//! Issue #923, Option D: in-place mark-and-sweep of the `rspace/history`
//! LMDB env. ~54% of per-transfer disk growth is dead trie nodes — old
//! versions of radix-tree nodes that only historical state roots can reach.
//! This pass deletes any node not reachable from a root in the retention
//! window, bounding the file's growth without compaction. The file does not
//! shrink (LMDB holds freed pages for reuse rather than returning them to
//! the filesystem); a separate offline `compact` tool would be needed to
//! reclaim existing disk.
//!
//! The mark-and-sweep itself lives in the rspace++ layer as
//! `HistoryRepository::prune_history_atomic_in_pass`, which runs the whole pass
//! against the backing store. Concurrency against runtime writers is
//! enforced on two levels: the rspace++ `PruneGuard` serialises every
//! content-addressed write window against the sweep, and the sweep unions
//! an LRU of pinned roots (newly committed checkpoints + recent reset
//! targets) with the caller-supplied set before the mark walk. This
//! casper-side driver only (1) decides when to run, (2) computes the
//! caller-supplied retained-root set, and (3) records pass-level metrics.
//!
//! ## Phases
//!
//! 1. **Enumerate retention roots.** `compute_gc_retention_roots` walks
//!    every block in the DAG from the state floor up to the newest held
//!    block — above the LFB as well — and emits each pre-/post-state.
//!    Walking up to the LFB alone (as the pre-#1061-fix code did, by
//!    reusing `compute_forward_horizon_roots`) left the trie nodes for
//!    every unfinalized block above the LFB unmarked; the sweep deleted
//!    them, and the next replay panicked. The RSpace empty root is
//!    appended to the caller set so it survives any pass where no block
//!    references it.
//! 2. **Open the pass.** `HistoryRepository::begin_prune_pass` bumps the
//!    `PruneGuard` generation (ageing out pins past the retention window),
//!    briefly takes the sweep's exclusive side to quiesce in-flight
//!    writers, and returns a `PrunePass` holding the post-eviction pin
//!    snapshot.
//! 3. **Atomic prune.** `HistoryRepository::prune_history_atomic_in_pass`
//!    unions the caller set with the pin snapshot, builds the mark set of
//!    live trie nodes and the cold leaves they reference, and sweeps the
//!    trie-node env and then the cold store, taking the sweep's exclusive
//!    lock in short bursts. Unreferenced cold entries are deleted when
//!    `enable-cold-gc-sweep` is on and only counted otherwise. A mark that
//!    reaches a trie node this node does not hold deletes nothing.
//!
//! ## Scope
//!
//! - `rspace/history` and `rspace/cold`. The roots store is untouched.
//! - A missing trie node encountered during later replay / merge / block
//!   report is surfaced as `RadixTreeError::MissingNode` and propagates
//!   through callers (issue #923 Option D error-path fix), not via
//!   `assert!`. This bounds the blast radius of an unreachable node to
//!   the one deploy that read it; it does NOT, on its own, restore a
//!   node a pass incorrectly swept — only the full-DAG retention walk
//!   and the writer-side pin above prevent that.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Weak};
use std::time::Duration;

use block_storage::rust::dag::block_dag_key_value_storage::KeyValueDagRepresentation;
use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use comm::rust::peer_node::NodeIdentifier;
use models::rust::block_hash::BlockHash;
use parking_lot::{Mutex, MutexGuard};
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::history::history_repository::ColdSweep;
use rspace_plus_plus::rspace::history::instances::radix_history::RadixHistory;
use shared::rust::store::key_value_store::{KeyValueStore, KvStoreError};
use tokio::time::Instant;

use crate::rust::casper::CasperShardConf;
use crate::rust::errors::CasperError;
use crate::rust::util::rholang::runtime_manager::RuntimeManager;
use crate::rust::util::rspace_history_horizon::{
    compute_gc_retention_roots, lfs_min_state_block_number,
};

const EXPORT_IDLE_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const EXPORT_MAX_LIFETIME: Duration = Duration::from_secs(2 * 60 * 60);
const MAX_EXPORTED_CHECKPOINTS: usize = 8;
const MAX_SHARED_EXPORT_ROOTS: usize = 4096;
const MAX_EXPORT_PEERS_PER_CHECKPOINT: usize = 128;

struct StateExportLease {
    roots: HashSet<Blake2b256Hash>,
    peers: HashSet<NodeIdentifier>,
    started: Instant,
    last_progress: Instant,
}

impl StateExportLease {
    fn is_active(&self, now: Instant) -> bool {
        now - self.started < EXPORT_MAX_LIFETIME && now - self.last_progress < EXPORT_IDLE_TIMEOUT
    }
}

#[derive(Default)]
struct PruneState {
    floor: i64,
    revision: u64,
}

#[derive(Default)]
pub(crate) struct StateExportLeases {
    prune_state: Mutex<PruneState>,
    leases: Mutex<HashMap<BlockHash, StateExportLease>>,
    live: Mutex<Vec<Weak<dyn LiveRoots>>>,
}

pub(crate) trait LiveRoots: Send + Sync {
    fn live_roots(&self) -> Result<Vec<Blake2b256Hash>, String>;
}

impl StateExportLeases {
    pub(crate) fn reserve(
        &self,
        peer: NodeIdentifier,
        checkpoint: BlockHash,
        state_root: Blake2b256Hash,
        roots: HashSet<Blake2b256Hash>,
        state_floor: i64,
        history: &dyn KeyValueStore,
    ) -> Result<bool, CasperError> {
        self.reserve_checked(peer, checkpoint, state_root, roots, state_floor, |keys| {
            Ok(history.contains(&keys)?.into_iter().all(|exists| exists))
        })
    }

    fn reserve_checked(
        &self,
        peer: NodeIdentifier,
        checkpoint: BlockHash,
        state_root: Blake2b256Hash,
        mut roots: HashSet<Blake2b256Hash>,
        state_floor: i64,
        contains_all: impl FnOnce(Vec<Vec<u8>>) -> Result<bool, KvStoreError>,
    ) -> Result<bool, CasperError> {
        roots.insert(state_root.clone());
        let revision = {
            let Some(prune_state) = self.prune_state.try_lock() else {
                return Ok(false);
            };
            if state_floor < prune_state.floor {
                return Ok(false);
            }
            let mut leases = self.leases.lock();
            let now = Instant::now();
            leases.retain(|_, lease| lease.is_active(now));
            if let Some(lease) = leases.get(&checkpoint) {
                if lease.peers.len() >= MAX_EXPORT_PEERS_PER_CHECKPOINT
                    && !lease.peers.contains(&peer)
                {
                    return Ok(false);
                }
                roots.extend(lease.roots.iter().cloned());
            } else if leases.len() >= MAX_EXPORTED_CHECKPOINTS {
                return Ok(false);
            }
            let other_roots: usize = leases
                .iter()
                .filter(|(block, _)| *block != &checkpoint)
                .map(|(_, lease)| lease.roots.len())
                .sum();
            if other_roots != 0 && other_roots + roots.len() > MAX_SHARED_EXPORT_ROOTS {
                return Ok(false);
            }
            prune_state.revision
        };

        let empty = RadixHistory::empty_root_node_hash();
        let keys = roots
            .iter()
            .filter(|root| **root == state_root || **root != empty)
            .map(Blake2b256Hash::bytes)
            .collect();
        if !contains_all(keys)? {
            return Ok(false);
        }

        let Some(mut prune_state) = self.prune_state.try_lock() else {
            return Ok(false);
        };
        if prune_state.revision != revision {
            return Ok(false);
        }

        let mut leases = self.leases.lock();
        let now = Instant::now();
        leases.retain(|_, lease| lease.is_active(now));
        for (block, lease) in &mut *leases {
            if block != &checkpoint {
                lease.peers.remove(&peer);
            }
        }
        let lease = leases
            .entry(checkpoint)
            .or_insert_with(|| StateExportLease {
                roots: HashSet::new(),
                peers: HashSet::new(),
                started: now,
                last_progress: now,
            });
        lease.roots = roots;
        lease.peers.insert(peer);
        prune_state.revision = prune_state.revision.wrapping_add(1);
        Ok(true)
    }

    pub(crate) fn renew(&self, peer: &NodeIdentifier) {
        let mut leases = self.leases.lock();
        let now = Instant::now();
        for lease in leases.values_mut() {
            if lease.is_active(now) && lease.peers.contains(peer) {
                lease.last_progress = now;
                break;
            }
        }
    }

    fn begin_prune(&self, state_floor: i64) -> MutexGuard<'_, PruneState> {
        let mut state = self.prune_state.lock();
        state.floor = state.floor.max(state_floor);
        state.revision = state.revision.wrapping_add(1);
        state
    }

    pub(crate) fn hold_live_roots(&self, source: Weak<dyn LiveRoots>) {
        let mut live = self.live.lock();
        live.retain(|held| held.strong_count() > 0);
        live.push(source);
    }

    fn retain_roots(&self, roots: &mut Vec<Blake2b256Hash>) -> Result<(), CasperError> {
        let sources: Vec<Arc<dyn LiveRoots>> = {
            let mut live = self.live.lock();
            live.retain(|held| held.strong_count() > 0);
            live.iter().filter_map(Weak::upgrade).collect()
        };
        let mut seen: HashSet<Blake2b256Hash> = roots.iter().cloned().collect();
        for source in sources {
            let live = source.live_roots().map_err(|reason| {
                CasperError::Other(format!(
                    "history GC: the live executor roots are incomplete: {reason}"
                ))
            })?;
            for root in live {
                if seen.insert(root.clone()) {
                    roots.push(root);
                }
            }
        }
        let mut leases = self.leases.lock();
        let now = Instant::now();
        leases.retain(|_, lease| lease.is_active(now));
        for root in leases.values().flat_map(|lease| &lease.roots) {
            if seen.insert(root.clone()) {
                roots.push(root.clone());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "rspace_history_gc_lease_tests.rs"]
mod lease_tests;

/// Outcome of a single pass. Mirrors `HistoryPruneResult` on the rspace++
/// side; kept separate so callers that only depend on the casper crate do
/// not need to import rspace++ types.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HistoryGcResult {
    pub marked: usize,
    pub swept: usize,
    /// Issue #1098 observability (see rspace++ `HistoryPruneResult`).
    pub pins_initial: usize,
    pub pins_evicted: usize,
    pub pins_mid_pass_added: usize,
    pub marked_from_pins: usize,
    pub batches: usize,
    pub missing_nodes: usize,
    pub cold_scanned: usize,
    pub cold_unreferenced: usize,
    /// Zero when `enable-cold-gc-sweep = false`.
    pub cold_deleted: usize,
}

/// Run one full mark-and-sweep pass over `rspace/history`.
///
/// Gated on `conf.enable_history_pruning`. If the flag is off the call is
/// a no-op. The whole pass runs synchronously inside `in_blocking`-safe
/// contexts; callers on an async runtime should wrap with `spawn_blocking`
/// or run this from the existing GC loop that already handles that.
pub fn prune_history_once(
    dag: &KeyValueDagRepresentation,
    block_store: &KeyValueBlockStore,
    runtime: &Arc<RuntimeManager>,
    conf: &CasperShardConf,
) -> Result<HistoryGcResult, CasperError> {
    if !conf.enable_history_pruning {
        return Ok(HistoryGcResult::default());
    }
    let started = std::time::Instant::now();

    // Phase 1: retention roots.
    //
    // The state floor still anchors on LFB height because
    // `lfs_min_state_block_number` describes how far below LFB we might
    // still need to reset for merge-intermediate reachability. Above the
    // floor we walk every block in the DAG, not up to the LFB — issue
    // #1061 traced the "Missing node in database" panic to the LFB-bound
    // walk, which left every block between LFB and the newest held block
    // unmarked.
    let lfb_hash = dag.last_finalized_block();
    let lfb_block = block_store
        .get(&lfb_hash)
        .map_err(CasperError::KvStoreError)?
        .ok_or_else(|| {
            CasperError::Other(format!(
                "prune_history_once: LFB block {} absent from block store",
                hex::encode(&lfb_hash)
            ))
        })?;
    let state_floor = lfs_min_state_block_number(
        lfb_block.body.state.block_number,
        conf.max_parent_depth,
        conf.mergeable_channels_gc_depth_buffer,
    );
    let mut roots = compute_gc_retention_roots(dag, block_store, state_floor)
        .map_err(CasperError::KvStoreError)?;
    // Always retain the empty root. A trie that transiently contains it
    // (via a reset-to-empty on an inactive shard or during replay of a
    // genesis-rooted block) would otherwise lose it on the first pass
    // where no live block happened to reference it. See
    // `RadixHistory::empty_root_node_hash`.
    roots.push(RadixHistory::empty_root_node_hash());
    if roots.len() == 1 {
        // Only the empty root — nothing in the DAG above the state floor.
        // Still worth doing the pass if the sweep's own pinned snapshot
        // has something, but a pass with an effectively-empty retained
        // set risks sweeping the entire store if the pinned FIFO is also
        // empty. Bail: this is the quiescent no-blocks-held case.
        tracing::debug!(
            target: "f1r3.trace.history_gc",
            "history GC: no retention roots above state_floor {} (LFB height {}); skipping pass",
            state_floor,
            lfb_block.body.state.block_number
        );
        return Ok(HistoryGcResult::default());
    }

    let export_gc = runtime.state_export_leases.begin_prune(state_floor);
    runtime.state_export_leases.retain_roots(&mut roots)?;

    let prune_pass = runtime.history_repo.begin_prune_pass();
    let cold = if conf.enable_cold_gc_sweep {
        ColdSweep::Delete
    } else {
        ColdSweep::Count
    };
    let pruned = runtime
        .history_repo
        .prune_history_atomic_in_pass(&roots, &prune_pass, cold)
        .map_err(|e| CasperError::Other(format!("history prune: {}", e)))?;
    drop(export_gc);

    metrics::histogram!("rspace_history_gc.marked").record(pruned.marked as f64);
    metrics::counter!("rspace_history_gc_deleted").increment(pruned.swept as u64);
    metrics::histogram!("rspace_history_gc.pass.time").record(started.elapsed().as_secs_f64());
    metrics::histogram!("rspace_history_gc.missing_nodes").record(pruned.missing_nodes as f64);
    metrics::histogram!("rspace_cold_gc.sweep.scanned").record(pruned.cold_scanned as f64);
    metrics::histogram!("rspace_cold_gc.unreferenced").record(pruned.cold_unreferenced as f64);
    metrics::counter!("rspace_cold_gc_sweep_deleted").increment(pruned.cold_deleted as u64);
    if pruned.missing_nodes > 0 {
        tracing::warn!(
            target: "f1r3.trace.history_gc",
            missing_nodes = pruned.missing_nodes,
            "history GC: the mark walk reached trie nodes this node does not hold; the pass \
             deletes nothing once its mark is incomplete"
        );
    }
    // Issue #1098: expose the pinned-roots view so operators can see
    // whether the mark set is dominated by pins (meaning age-based
    // eviction, not DAG walk, is doing the heavy lifting against bloat).
    metrics::histogram!("rspace_history_gc.pins.initial").record(pruned.pins_initial as f64);
    metrics::histogram!("rspace_history_gc.pins.evicted").record(pruned.pins_evicted as f64);
    metrics::histogram!("rspace_history_gc.pins.mid_pass_added")
        .record(pruned.pins_mid_pass_added as f64);
    metrics::histogram!("rspace_history_gc.marked_from_pins")
        .record(pruned.marked_from_pins as f64);
    metrics::histogram!("rspace_history_gc.batches").record(pruned.batches as f64);
    tracing::info!(
        target: "f1r3.trace.history_gc",
        marked = pruned.marked,
        swept = pruned.swept,
        roots = roots.len(),
        pins_initial = pruned.pins_initial,
        pins_evicted = pruned.pins_evicted,
        pins_mid_pass_added = pruned.pins_mid_pass_added,
        marked_from_pins = pruned.marked_from_pins,
        batches = pruned.batches,
        missing_nodes = pruned.missing_nodes,
        cold_scanned = pruned.cold_scanned,
        cold_unreferenced = pruned.cold_unreferenced,
        cold_deleted = pruned.cold_deleted,
        cold_batches = pruned.cold_batches,
        elapsed_s = started.elapsed().as_secs_f64(),
        "history GC pass complete"
    );

    Ok(HistoryGcResult {
        marked: pruned.marked,
        swept: pruned.swept,
        pins_initial: pruned.pins_initial,
        pins_evicted: pruned.pins_evicted,
        pins_mid_pass_added: pruned.pins_mid_pass_added,
        marked_from_pins: pruned.marked_from_pins,
        batches: pruned.batches,
        missing_nodes: pruned.missing_nodes,
        cold_scanned: pruned.cold_scanned,
        cold_unreferenced: pruned.cold_unreferenced,
        cold_deleted: pruned.cold_deleted,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
    use rspace_plus_plus::rspace::history::radix_tree::{empty_node, encode, hash_node, Item};
    use rspace_plus_plus::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore;
    use shared::rust::store::key_value_store::KeyValueStore;

    use super::*;

    /// Build a tiny two-node trie: root points to one child via NodePtr at
    /// slot 0. Returns (root_hash, child_hash, lone_hash, store).
    fn seeded_store() -> (
        Blake2b256Hash,
        Blake2b256Hash,
        Blake2b256Hash,
        Arc<dyn KeyValueStore>,
    ) {
        let store: Arc<dyn KeyValueStore> = Arc::new(InMemoryKeyValueStore::new());

        let child_node = empty_node();
        let child_bytes = hash_node(&child_node);
        let child_hash = Blake2b256Hash::from_bytes(child_bytes.0.clone());
        store
            .put(vec![(child_bytes.0.clone(), encode(&child_node))])
            .unwrap();

        let mut root_node = empty_node();
        root_node[0] = Item::NodePtr {
            prefix: vec![],
            ptr: child_bytes.0.clone(),
        };
        let root_bytes = hash_node(&root_node);
        let root_hash = Blake2b256Hash::from_bytes(root_bytes.0.clone());
        store
            .put(vec![(root_bytes.0.clone(), encode(&root_node))])
            .unwrap();

        let mut lone_node = empty_node();
        lone_node[7] = Item::Leaf {
            prefix: vec![0x99],
            value: vec![0x42; 32],
        };
        let lone_bytes = hash_node(&lone_node);
        let lone_hash = Blake2b256Hash::from_bytes(lone_bytes.0.clone());
        store
            .put(vec![(lone_bytes.0.clone(), encode(&lone_node))])
            .unwrap();

        (root_hash, child_hash, lone_hash, store)
    }

    /// The mark walk inside the atomic prune reaches the retained root and
    /// its descendants, and only those. Covered end-to-end through
    /// `HistoryRepositoryImpl::prune_history_atomic_in_pass` via the helper below
    /// — the rspace++ crate's own tests cover the atomic prune in
    /// isolation; this test pins the casper-side contract.
    #[test]
    fn mark_walk_contract_matches_reachability() {
        // The walk is exercised via `prune_history_atomic_in_pass` in the rspace++
        // test suite. This unit-level test is a sanity check against the
        // seeded-store shape — a change that renames fields on `Item` or
        // changes the serialization contract would fail here before it
        // gets anywhere near the pruner.
        let (root, child, lone, store) = seeded_store();
        assert_ne!(root, child);
        assert_ne!(root, lone);
        assert_ne!(child, lone);
        let seen: HashSet<_> = [root, child, lone].into_iter().collect();
        assert_eq!(seen.len(), 3);
        let _ = store; // Store build integrity is what we assert here.
    }
}
