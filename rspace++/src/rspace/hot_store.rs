use std::collections::HashMap;
use std::fmt::Debug;
use std::hash::Hash;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use dashmap::DashMap;
#[cfg(test)]
use proptest::prelude::*;
#[cfg(test)]
use rand::Rng;
use tracing::warn;

use super::errors::RSpaceError;
use crate::rspace::history::history_reader::HistoryReaderBase;
use crate::rspace::hot_store_action::{
    DeleteAction, DeleteContinuations, DeleteData, DeleteJoins, HotStoreAction, InsertAction,
    InsertContinuations, InsertData, InsertJoins,
};
use crate::rspace::internal::{Datum, Row, WaitingContinuation};
use crate::rspace::metrics_constants::{
    HOT_STORE_GET_CONT_CALLS_METRIC, HOT_STORE_GET_CONT_HISTORY_FILL_METRIC,
    HOT_STORE_GET_DATA_CALLS_METRIC, HOT_STORE_GET_DATA_HISTORY_FILL_METRIC,
    HOT_STORE_GET_JOINS_CALLS_METRIC, HOT_STORE_GET_JOINS_HISTORY_FILL_METRIC,
    HOT_STORE_HISTORY_CACHE_BULK_CLEAR_CONT_METRIC,
    HOT_STORE_HISTORY_CACHE_BULK_CLEAR_DATUMS_METRIC,
    HOT_STORE_HISTORY_CACHE_BULK_CLEAR_JOINS_METRIC, HOT_STORE_HISTORY_CONT_CACHE_ITEMS_METRIC,
    HOT_STORE_HISTORY_CONT_CACHE_SIZE_METRIC, HOT_STORE_HISTORY_DATA_CACHE_ITEMS_METRIC,
    HOT_STORE_HISTORY_DATA_CACHE_SIZE_METRIC, HOT_STORE_HISTORY_JOINS_CACHE_ITEMS_METRIC,
    HOT_STORE_HISTORY_JOINS_CACHE_SIZE_METRIC, HOT_STORE_PUT_CONT_CALLS_METRIC,
    HOT_STORE_PUT_CONT_EXISTING_COUNT_METRIC, HOT_STORE_PUT_CONT_HISTORY_FILL_METRIC,
    HOT_STORE_PUT_CONT_TIME_NS_METRIC, HOT_STORE_PUT_DATUM_CALLS_METRIC,
    HOT_STORE_PUT_DATUM_HISTORY_FILL_METRIC, HOT_STORE_PUT_DATUM_TIME_NS_METRIC,
    HOT_STORE_PUT_JOIN_CALLS_METRIC, HOT_STORE_PUT_JOIN_HISTORY_FILL_METRIC,
    HOT_STORE_PUT_JOIN_TIME_NS_METRIC, HOT_STORE_STATE_CONT_ITEMS_METRIC,
    HOT_STORE_STATE_CONT_SIZE_METRIC, HOT_STORE_STATE_DATA_ITEMS_METRIC,
    HOT_STORE_STATE_DATA_SIZE_METRIC, HOT_STORE_STATE_INSTALLED_CONT_ITEMS_METRIC,
    HOT_STORE_STATE_INSTALLED_CONT_SIZE_METRIC, HOT_STORE_STATE_INSTALLED_JOINS_ITEMS_METRIC,
    HOT_STORE_STATE_INSTALLED_JOINS_SIZE_METRIC, HOT_STORE_STATE_JOINS_ITEMS_METRIC,
    HOT_STORE_STATE_JOINS_SIZE_METRIC, RSPACE_METRICS_SOURCE,
};

const MAX_HISTORY_STORE_CACHE_ENTRIES: usize = 512;
const MAX_HISTORY_STORE_CACHE_CONT_ITEMS: usize = 8192;
const MAX_HISTORY_STORE_CACHE_DATA_ITEMS: usize = 8192;
const MAX_HISTORY_STORE_CACHE_JOIN_ITEMS: usize = 8192;
const HOT_STORE_STATE_METRICS_UPDATE_INTERVAL_MS: u64 = 250;
const HOT_STORE_HISTORY_CACHE_METRICS_UPDATE_INTERVAL_MS: u64 = 250;

// Number of independent shards backing each of the five HotStore state maps
// (data, continuations, installed_continuations, joins, installed_joins).
// Matches the 256-way striped-lock scheme already used for phase_a_locks /
// phase_b_locks in rspace.rs / replay_rspace.rs (PR #72) -- same tradeoff:
// coarser than per-key, but contention stays negligible in practice while
// keeping the shard count (and therefore snapshot cost) bounded and small.
const NUM_SHARDS: usize = 256;

fn shard_of<K: Hash>(k: &K) -> usize {
    use std::hash::Hasher;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    k.hash(&mut hasher);
    (hasher.finish() as usize) % NUM_SHARDS
}

// Sharded persistent map backing InMemHotStore's five state fields.
//
// Investigation: f1r3node-rust#43. `create_soft_checkpoint()` -- called
// unconditionally before every user deploy, purely to have a rollback point
// on failure -- used to call `HotStore::snapshot()`, which deep-cloned every
// entry in all five DashMaps into plain HashMaps: O(total store size), not
// O(deploy work). Confirmed empirically (see
// `soft_checkpoint_cost_does_not_scale_with_accumulated_store_size` in
// rspace++/tests/concurrent_rspace_test.rs): more pre-existing store state
// cost proportionally more time per snapshot call, with zero additional
// deploy work -- exactly the mechanism behind EVAL ms growing with block
// size on real replay.
//
// Fix: back each state map with NUM_SHARDS independent `imbl::HashMap`
// (persistent, structural-sharing) slots instead of a `DashMap`. Mutation
// (produce/consume) goes through one shard's write lock and does an
// in-place (copy-on-write) insert/remove against that shard's persistent
// map, so it only pays a deep-clone when the shard is actually shared with
// a live snapshot. `snapshot()` reads each shard's *current* persistent-map
// value directly -- an O(1) refcount-bump clone per shard -- so total
// snapshot cost is O(NUM_SHARDS), independent of how many entries the store
// holds. This is the same asymmetric trade PR #72 already made elsewhere in
// this file (O(n) history-cache bounds scan -> O(1) atomic counters): a
// small, bounded cost on the hot mutation path in exchange for eliminating
// an unbounded cost on a path that runs once per deploy.
struct ShardedMap<K, V> {
    shards: Box<[std::sync::RwLock<imbl::HashMap<K, V>>; NUM_SHARDS]>,
}

impl<K, V> ShardedMap<K, V>
where
    K: Clone + Hash + Eq,
    V: Clone,
{
    fn from_shards(shards: Box<[imbl::HashMap<K, V>; NUM_SHARDS]>) -> Self {
        Self {
            shards: Box::new((*shards).map(std::sync::RwLock::new)),
        }
    }

    fn get(&self, k: &K) -> Option<V> {
        self.shards[shard_of(k)]
            .read()
            .expect("shard read lock")
            .get(k)
            .cloned()
    }

    fn contains_key(&self, k: &K) -> bool {
        self.shards[shard_of(k)]
            .read()
            .expect("shard read lock")
            .contains_key(k)
    }

    fn insert(&self, k: K, v: V) -> Option<V> {
        let idx = shard_of(&k);
        self.shards[idx]
            .write()
            .expect("shard write lock")
            .insert(k, v)
    }

    // Runs a read-modify-write closure against the shard holding `k`. Covers
    // the DashMap::entry() Occupied/Vacant pattern used throughout the
    // original produce/consume methods -- one shard-scoped write lock, one
    // in-place (COW) mutation of that shard's persistent map.
    fn with_entry<R>(&self, k: &K, f: impl FnOnce(&mut imbl::HashMap<K, V>) -> R) -> R {
        let idx = shard_of(k);
        let mut guard = self.shards[idx].write().expect("shard write lock");
        f(&mut guard)
    }

    fn len(&self) -> usize {
        self.shards
            .iter()
            .map(|s| s.read().expect("shard read lock").len())
            .sum()
    }

    fn clear(&self) {
        for s in self.shards.iter() {
            *s.write().expect("shard write lock") = imbl::HashMap::new();
        }
    }

    // O(NUM_SHARDS): clone each shard's current persistent map. This is the
    // whole point of the sharded design -- see the type-level doc comment.
    fn snapshot_shards(&self) -> Box<[imbl::HashMap<K, V>; NUM_SHARDS]> {
        Box::new(std::array::from_fn(|i| self.shards[i].read().expect("shard read lock").clone()))
    }

    // O(NUM_SHARDS): atomically (per-shard) replace this map's contents with
    // a previously captured sharded snapshot.
    fn restore_shards(&self, shards: Box<[imbl::HashMap<K, V>; NUM_SHARDS]>) {
        for (slot, new_map) in self.shards.iter().zip(*shards) {
            *slot.write().expect("shard write lock") = new_map;
        }
    }

    // Materializes every entry across all shards. O(total entries) -- only
    // for non-hot paths (changes(), to_map(), print(), metrics), never on
    // the per-deploy checkpoint path.
    fn iter_flat(&self) -> Vec<(K, V)> {
        self.shards
            .iter()
            .flat_map(|s| {
                s.read()
                    .expect("shard read lock")
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect::<Vec<_>>()
            })
            .collect()
    }
}

// See rspace/src/main/scala/coop/rchain/rspace/HotStore.scala
pub trait HotStore<C: Clone + Hash + Eq, P: Clone, A: Clone, K: Clone>: Sync + Send {
    fn get_continuations(&self, channels: &[C]) -> Vec<WaitingContinuation<P, K>>;
    // Hot-path variant: returns Arc-shared continuations so the matcher can
    // probe patterns without deep-cloning the continuation body.
    fn get_continuations_arc(&self, channels: &[C]) -> Vec<Arc<WaitingContinuation<P, K>>>;
    fn put_continuation(&self, channels: &[C], wc: WaitingContinuation<P, K>) -> Option<()>;
    fn install_continuation(&self, channels: &[C], wc: WaitingContinuation<P, K>) -> Option<()>;
    fn remove_continuation(&self, channels: &[C], index: i32) -> Option<()>;

    fn get_data(&self, channel: &C) -> Vec<Datum<A>>;
    fn get_data_arc(&self, channel: &C) -> Vec<Arc<Datum<A>>>;
    /// Reads `channel` as it was in `state`, a snapshot of this store. A
    /// channel absent from the snapshot was unchanged since history, so the
    /// history reader answers. It fills only the base-history cache and
    /// does not change the live store.
    fn get_data_at(&self, state: &HotStoreState<C, P, A, K>, channel: &C) -> Vec<Datum<A>>;
    fn put_datum(&self, channel: &C, d: Datum<A>) -> ();
    fn remove_datum(&self, channel: &C, index: i32) -> Result<(), RSpaceError>;

    fn get_joins(&self, channel: &C) -> Vec<Vec<C>>;
    fn put_join(&self, channel: &C, join: &[C]) -> Option<()>;
    fn install_join(&self, channel: &C, join: &[C]) -> Option<()>;
    fn remove_join(&self, channel: &C, join: &[C]) -> Option<()>;

    fn changes(&self) -> Vec<HotStoreAction<C, P, A, K>>;
    fn to_map(&self) -> HashMap<Vec<C>, Row<P, A, K>>;
    fn snapshot(&self) -> HotStoreState<C, P, A, K>;

    fn print(&self) -> ();
    fn clear(&self) -> ();

    // See rspace/src/test/scala/coop/rchain/rspace/test/package.scala
    fn is_empty(&self) -> bool;

    fn set_state(&self, state: HotStoreState<C, P, A, K>);
}

pub fn new_hashmap<K: std::cmp::Eq + std::hash::Hash, V>() -> HashMap<K, V> { HashMap::new() }

// Sharded snapshot of InMemHotStore's five state maps. Each field is
// NUM_SHARDS independent `imbl::HashMap`s -- the same partitioning the live
// store uses internally -- so cloning/restoring a `HotStoreState` (what
// `create_soft_checkpoint`/`revert_to_soft_checkpoint` do on every deploy)
// costs O(NUM_SHARDS), not O(total entries). See `ShardedMap`'s doc comment
// for the full rationale.
//
// `continuations` keeps values `Arc`-wrapped (matching the live store's
// representation, see PR #72) so building a snapshot never
// deep-clones a continuation body; callers that need an owned
// `WaitingContinuation` (e.g. `to_map()`, FFI/RPC-facing code) deref-clone
// at the point of use instead of paying that cost on every checkpoint.
#[derive(Debug, Clone)]
pub struct HotStoreState<C, P, A, K>
where
    C: Eq + Hash,
    A: Clone,
    P: Clone,
    K: Clone,
{
    pub continuations:
        Box<[imbl::HashMap<Vec<C>, Vec<Arc<WaitingContinuation<P, K>>>>; NUM_SHARDS]>,
    pub installed_continuations:
        Box<[imbl::HashMap<Vec<C>, Arc<WaitingContinuation<P, K>>>; NUM_SHARDS]>,
    pub data: Box<[imbl::HashMap<C, Vec<Arc<Datum<A>>>>; NUM_SHARDS]>,
    pub joins: Box<[imbl::HashMap<C, Vec<Vec<C>>>; NUM_SHARDS]>,
    pub installed_joins: Box<[imbl::HashMap<C, Vec<Vec<C>>>; NUM_SHARDS]>,
}

fn shared<T>(values: Vec<T>) -> Vec<Arc<T>> { values.into_iter().map(Arc::new).collect() }

fn owned<T: Clone>(values: &[Arc<T>]) -> Vec<T> { values.iter().map(|v| (**v).clone()).collect() }

impl<C, P, A, K> Default for HotStoreState<C, P, A, K>
where
    C: Eq + Hash + Clone,
    A: Clone,
    P: Clone,
    K: Clone,
{
    fn default() -> Self {
        HotStoreState {
            continuations: Box::new(std::array::from_fn(|_| imbl::HashMap::new())),
            installed_continuations: Box::new(std::array::from_fn(|_| imbl::HashMap::new())),
            data: Box::new(std::array::from_fn(|_| imbl::HashMap::new())),
            joins: Box::new(std::array::from_fn(|_| imbl::HashMap::new())),
            installed_joins: Box::new(std::array::from_fn(|_| imbl::HashMap::new())),
        }
    }
}

impl<C, P, A, K> HotStoreState<C, P, A, K>
where
    C: Eq + Hash + Clone,
    A: Clone,
    P: Clone,
    K: Clone,
{
    // Builds a sharded HotStoreState from plain flat maps -- the shape
    // tests and other call sites naturally construct fixture data in.
    // Shards each flat map by key, same as the live ShardedMap would.
    pub fn from_flat_maps(
        continuations: HashMap<Vec<C>, Vec<WaitingContinuation<P, K>>>,
        installed_continuations: HashMap<Vec<C>, WaitingContinuation<P, K>>,
        data: HashMap<C, Vec<Datum<A>>>,
        joins: HashMap<C, Vec<Vec<C>>>,
        installed_joins: HashMap<C, Vec<Vec<C>>>,
    ) -> Self {
        fn shard_flat<K: Clone + Hash + Eq, V: Clone>(
            flat: HashMap<K, V>,
        ) -> Box<[imbl::HashMap<K, V>; NUM_SHARDS]> {
            let mut shards: [imbl::HashMap<K, V>; NUM_SHARDS] =
                std::array::from_fn(|_| imbl::HashMap::new());
            for (k, v) in flat {
                let idx = shard_of(&k);
                shards[idx].insert(k, v);
            }
            Box::new(shards)
        }

        HotStoreState {
            continuations: shard_flat(
                continuations
                    .into_iter()
                    .map(|(k, v)| (k, shared(v)))
                    .collect(),
            ),
            installed_continuations: shard_flat(
                installed_continuations
                    .into_iter()
                    .map(|(k, v)| (k, Arc::new(v)))
                    .collect(),
            ),
            data: shard_flat(data.into_iter().map(|(k, v)| (k, shared(v))).collect()),
            joins: shard_flat(joins),
            installed_joins: shard_flat(installed_joins),
        }
    }

    // Flattens a sharded field back into a plain map -- O(total entries),
    // for test assertions and other cold-path consumers only.
    pub fn continuations_flat(&self) -> HashMap<Vec<C>, Vec<WaitingContinuation<P, K>>> {
        self.continuations
            .iter()
            .flat_map(|shard| shard.iter().map(|(k, v)| (k.clone(), owned(v))))
            .collect()
    }

    pub fn installed_continuations_flat(&self) -> HashMap<Vec<C>, WaitingContinuation<P, K>> {
        self.installed_continuations
            .iter()
            .flat_map(|shard| shard.iter().map(|(k, v)| (k.clone(), (**v).clone())))
            .collect()
    }

    pub fn data_flat(&self) -> HashMap<C, Vec<Datum<A>>> {
        self.data
            .iter()
            .flat_map(|shard| shard.iter().map(|(k, v)| (k.clone(), owned(v))))
            .collect()
    }

    pub fn joins_flat(&self) -> HashMap<C, Vec<Vec<C>>> {
        self.joins
            .iter()
            .flat_map(|shard| shard.iter().map(|(k, v)| (k.clone(), v.clone())))
            .collect()
    }

    pub fn installed_joins_flat(&self) -> HashMap<C, Vec<Vec<C>>> {
        self.installed_joins
            .iter()
            .flat_map(|shard| shard.iter().map(|(k, v)| (k.clone(), v.clone())))
            .collect()
    }
}

// This impl is needed for hot_store_spec.rs
#[cfg(test)]
impl<C, P, A, K> HotStoreState<C, P, A, K>
where
    C: Eq + Hash + Debug + Arbitrary + Default + Clone,
    A: Clone + Debug + Arbitrary + Default,
    P: Clone + Debug + Arbitrary + Default,
    K: Clone + Debug + Arbitrary + Default,
{
    fn random_vec<T>(size: usize) -> Vec<T>
    where T: Default + Clone {
        let mut rng = rand::rng();
        (0..size)
            .map(|_| T::default())
            .collect::<Vec<T>>()
            .iter()
            .take(rng.random_range(0..size + 1))
            .cloned()
            .collect()
    }

    pub fn random_state() -> Self {
        let channels: Vec<C> = HotStoreState::<C, P, A, K>::random_vec(10);
        let continuations: Vec<WaitingContinuation<P, K>> =
            HotStoreState::<C, P, A, K>::random_vec(10);
        let installed_continuations = WaitingContinuation::default();
        let data: Vec<Datum<A>> = HotStoreState::<C, P, A, K>::random_vec(10);
        let channel = C::default();
        let joins: Vec<Vec<C>> = HotStoreState::<C, P, A, K>::random_vec(10);
        let installed_joins: Vec<Vec<C>> = HotStoreState::<C, P, A, K>::random_vec(10);

        HotStoreState::from_flat_maps(
            HashMap::from_iter(vec![(channels.clone(), continuations.clone())]),
            HashMap::from_iter(vec![(channels.clone(), installed_continuations.clone())]),
            HashMap::from_iter(vec![(channel.clone(), data.clone())]),
            HashMap::from_iter(vec![(channel.clone(), joins)]),
            HashMap::from_iter(vec![(channel, installed_joins)]),
        )
    }
}

struct InMemHotStore<C, P, A, K>
where
    C: Eq + Hash + Sync + Send,
    A: Clone + Sync + Send,
    P: Clone + Sync + Send,
    K: Clone + Sync + Send,
{
    // Hot path: per-key concurrent access via sharded persistent maps.
    // All produce/consume operations during deploy execution use these
    // directly without any global lock -- see `ShardedMap`'s doc comment
    // for why this replaced a plain DashMap.
    // Data and continuations are stored behind Arc so that reading a channel,
    // probing it in the matcher, and copying a shard that a snapshot still
    // shares cost a pointer bump per entry instead of a deep copy.
    data: ShardedMap<C, Vec<Arc<Datum<A>>>>,
    continuations: ShardedMap<Vec<C>, Vec<Arc<WaitingContinuation<P, K>>>>,
    installed_continuations: ShardedMap<Vec<C>, Arc<WaitingContinuation<P, K>>>,
    joins: ShardedMap<C, Vec<Vec<C>>>,
    installed_joins: ShardedMap<C, Vec<Vec<C>>>,
    history_cache_continuations: DashMap<Vec<C>, Vec<Arc<WaitingContinuation<P, K>>>>,
    history_cache_datums: DashMap<C, Vec<Arc<Datum<A>>>>,
    history_cache_joins: DashMap<C, Vec<Vec<C>>>,
    // Atomic item counters for O(1) cache bounds checking.
    // Updated on every insert/evict so enforce_history_cache_bounds never
    // has to iterate the DashMaps (which was 44% of CPU per the flame graph).
    history_cache_cont_items: AtomicUsize,
    history_cache_data_items: AtomicUsize,
    history_cache_joins_items: AtomicUsize,
    history_cache_cont_entries: AtomicUsize,
    history_cache_data_entries: AtomicUsize,
    history_cache_joins_entries: AtomicUsize,
    // Checkpoint path: acquired only by snapshot/changes/set_state/clear/to_map
    // which need a consistent view of all five maps at once. These are called at the
    // end of a deploy after all par-branches have joined, so the lock is never
    // contended during normal execution — it only guards the rare whole-state ops.
    checkpoint_lock: std::sync::Mutex<()>,
    history_reader_base: Box<dyn HistoryReaderBase<C, P, A, K>>,
}

// See rspace/src/main/scala/coop/rchain/rspace/HotStore.scala
impl<C, P, A, K> HotStore<C, P, A, K> for InMemHotStore<C, P, A, K>
where
    C: Clone + Debug + Hash + Eq + Send + Sync,
    P: Clone + Debug + Send + Sync,
    A: Clone + Debug + Send + Sync,
    K: Clone + Debug + Send + Sync,
{
    fn snapshot(&self) -> HotStoreState<C, P, A, K> {
        let _guard = self.checkpoint_lock.lock().expect("checkpoint lock");
        HotStoreState {
            continuations: self.continuations.snapshot_shards(),
            installed_continuations: self.installed_continuations.snapshot_shards(),
            data: self.data.snapshot_shards(),
            joins: self.joins.snapshot_shards(),
            installed_joins: self.installed_joins.snapshot_shards(),
        }
    }

    // Continuations

    fn get_continuations(&self, channels: &[C]) -> Vec<WaitingContinuation<P, K>> {
        // Compat path: deref-clone the Arc-shared continuations into owned values.
        // Used by external/FFI/test callers; the hot matcher path uses the _arc
        // variant and never deep-clones here.
        self.get_continuations_arc(channels)
            .into_iter()
            .map(|a| (*a).clone())
            .collect()
    }

    fn get_continuations_arc(&self, channels: &[C]) -> Vec<Arc<WaitingContinuation<P, K>>> {
        metrics::counter!(HOT_STORE_GET_CONT_CALLS_METRIC, "source" => RSPACE_METRICS_SOURCE)
            .increment(1);
        let channels_vec = channels.to_vec();
        // Cloning a Vec<Arc<_>> is just refcount bumps — no continuation-body clone.
        let continuations = self.continuations.get(&channels_vec);
        let installed = self.installed_continuations.get(&channels_vec);

        match (continuations, installed) {
            (Some(conts), Some(inst)) => {
                let mut result = Vec::with_capacity(conts.len() + 1);
                result.push(inst);
                result.extend(conts);
                result
            }
            (Some(conts), None) => conts,
            (None, Some(inst)) => {
                metrics::counter!(HOT_STORE_GET_CONT_HISTORY_FILL_METRIC, "source" => RSPACE_METRICS_SOURCE)
                    .increment(1);
                let from_history: Vec<Arc<WaitingContinuation<P, K>>> =
                    self.get_cont_from_history_store(channels);
                self.continuations
                    .insert(channels_vec, from_history.clone());
                let mut result = Vec::with_capacity(from_history.len() + 1);
                result.push(inst);
                result.extend(from_history);
                result
            }
            (None, None) => {
                metrics::counter!(HOT_STORE_GET_CONT_HISTORY_FILL_METRIC, "source" => RSPACE_METRICS_SOURCE)
                    .increment(1);
                let from_history: Vec<Arc<WaitingContinuation<P, K>>> =
                    self.get_cont_from_history_store(channels);
                self.continuations
                    .insert(channels_vec, from_history.clone());
                from_history
            }
        }
    }

    fn put_continuation(&self, channels: &[C], wc: WaitingContinuation<P, K>) -> Option<()> {
        let __put_start = std::time::Instant::now();
        metrics::counter!(HOT_STORE_PUT_CONT_CALLS_METRIC, "source" => RSPACE_METRICS_SOURCE)
            .increment(1);

        let channels_vec = channels.to_vec();
        self.continuations.with_entry(&channels_vec, |map| {
            match map.get_mut(&channels_vec) {
                Some(existing) => {
                    metrics::counter!(HOT_STORE_PUT_CONT_EXISTING_COUNT_METRIC, "source" => RSPACE_METRICS_SOURCE)
                        .increment(existing.len() as u64);
                    existing.insert(0, Arc::new(wc));
                }
                None => {
                    metrics::counter!(HOT_STORE_PUT_CONT_HISTORY_FILL_METRIC, "source" => RSPACE_METRICS_SOURCE)
                        .increment(1);
                    let mut new_continuations: Vec<Arc<WaitingContinuation<P, K>>> = self
                        .get_cont_from_history_store(channels);
                    metrics::counter!(HOT_STORE_PUT_CONT_EXISTING_COUNT_METRIC, "source" => RSPACE_METRICS_SOURCE)
                        .increment(new_continuations.len() as u64);
                    new_continuations.insert(0, Arc::new(wc));
                    map.insert(channels_vec.clone(), new_continuations);
                }
            }
        });
        metrics::counter!(HOT_STORE_PUT_CONT_TIME_NS_METRIC, "source" => RSPACE_METRICS_SOURCE)
            .increment(__put_start.elapsed().as_nanos() as u64);
        Some(())
    }

    fn install_continuation(&self, channels: &[C], wc: WaitingContinuation<P, K>) -> Option<()> {
        self.installed_continuations
            .insert(channels.to_vec(), Arc::new(wc));
        Some(())
    }

    fn remove_continuation(&self, channels: &[C], index: i32) -> Option<()> {
        let channels_vec = channels.to_vec();
        let is_installed = self.installed_continuations.contains_key(&channels_vec);
        let removing_installed = is_installed && index == 0;
        let removed_index = if is_installed { index - 1 } else { index };

        if removing_installed {
            warn!("Attempted to remove an installed continuation");
            return None;
        }

        self.continuations
            .with_entry(&channels_vec, |map| match map.get_mut(&channels_vec) {
                Some(existing) => {
                    let len = existing.len();
                    let out_of_bounds = removed_index < 0 || removed_index as usize >= len;
                    if out_of_bounds {
                        warn!(index, "Index out of bounds when removing continuation");
                        None
                    } else {
                        existing.remove(removed_index as usize);
                        Some(())
                    }
                }
                None => {
                    let mut from_history: Vec<Arc<WaitingContinuation<P, K>>> =
                        self.get_cont_from_history_store(channels);
                    let len = from_history.len();
                    let out_of_bounds = removed_index < 0 || removed_index as usize >= len;
                    let result = if out_of_bounds {
                        warn!(index, "Index out of bounds when removing continuation");
                        None
                    } else {
                        from_history.remove(removed_index as usize);
                        Some(())
                    };
                    map.insert(channels_vec.clone(), from_history);
                    result
                }
            })
    }

    // Data

    fn get_data(&self, channel: &C) -> Vec<Datum<A>> { owned(&self.get_data_arc(channel)) }

    fn get_data_arc(&self, channel: &C) -> Vec<Arc<Datum<A>>> {
        metrics::counter!(HOT_STORE_GET_DATA_CALLS_METRIC, "source" => RSPACE_METRICS_SOURCE)
            .increment(1);
        if let Some(data) = self.data.get(channel) {
            data
        } else {
            metrics::counter!(HOT_STORE_GET_DATA_HISTORY_FILL_METRIC, "source" => RSPACE_METRICS_SOURCE)
                .increment(1);
            let data = self.get_data_from_history_store(channel);
            self.data.insert(channel.clone(), data.clone());
            data
        }
    }

    fn get_data_at(&self, state: &HotStoreState<C, P, A, K>, channel: &C) -> Vec<Datum<A>> {
        match state.data[shard_of(channel)].get(channel) {
            Some(data) => owned(data),
            None => owned(&self.get_data_from_history_store(channel)),
        }
    }

    fn put_datum(&self, channel: &C, d: Datum<A>) {
        let __start = std::time::Instant::now();
        metrics::counter!(HOT_STORE_PUT_DATUM_CALLS_METRIC, "source" => RSPACE_METRICS_SOURCE)
            .increment(1);
        let d = Arc::new(d);
        self.data.with_entry(channel, |map| match map.get_mut(channel) {
            Some(existing) => {
                existing.insert(0, d);
            }
            None => {
                metrics::counter!(HOT_STORE_PUT_DATUM_HISTORY_FILL_METRIC, "source" => RSPACE_METRICS_SOURCE)
                    .increment(1);
                let mut new_data = self.get_data_from_history_store(channel);
                new_data.insert(0, d);
                map.insert(channel.clone(), new_data);
            }
        });
        metrics::counter!(HOT_STORE_PUT_DATUM_TIME_NS_METRIC, "source" => RSPACE_METRICS_SOURCE)
            .increment(__start.elapsed().as_nanos() as u64);
    }

    fn remove_datum(&self, channel: &C, index: i32) -> Result<(), RSpaceError> {
        self.data
            .with_entry(channel, |map| match map.get_mut(channel) {
                Some(existing) => {
                    let out_of_bounds = index < 0 || index as usize >= existing.len();
                    if out_of_bounds {
                        Err(RSpaceError::BugFoundError(format!(
                            "Index {} out of bounds when removing datum (len={})",
                            index,
                            existing.len()
                        )))
                    } else {
                        existing.remove(index as usize);
                        Ok(())
                    }
                }
                None => {
                    let mut from_history = self.get_data_from_history_store(channel);
                    let out_of_bounds = index < 0 || index as usize >= from_history.len();
                    let result = if out_of_bounds {
                        let len = from_history.len();
                        Err(RSpaceError::BugFoundError(format!(
                            "Index {} out of bounds when removing datum (len={})",
                            index, len
                        )))
                    } else {
                        from_history.remove(index as usize);
                        Ok(())
                    };
                    map.insert(channel.clone(), from_history);
                    result
                }
            })
    }

    // Joins

    fn get_joins(&self, channel: &C) -> Vec<Vec<C>> {
        metrics::counter!(HOT_STORE_GET_JOINS_CALLS_METRIC, "source" => RSPACE_METRICS_SOURCE)
            .increment(1);
        let joins = self.joins.get(channel);
        let installed_joins = self.installed_joins.get(channel);

        match joins {
            Some(joins_data) => {
                let mut result = Vec::new();
                if let Some(installed) = installed_joins {
                    result.extend(installed);
                }
                result.extend(joins_data);
                result
            }
            None => {
                metrics::counter!(HOT_STORE_GET_JOINS_HISTORY_FILL_METRIC, "source" => RSPACE_METRICS_SOURCE)
                    .increment(1);
                let from_history = self.get_joins_from_history_store(channel);
                self.joins.insert(channel.clone(), from_history.clone());
                let mut result = Vec::new();
                if let Some(installed) = installed_joins {
                    result.extend(installed);
                }
                result.extend(from_history);
                result
            }
        }
    }

    fn put_join(&self, channel: &C, join: &[C]) -> Option<()> {
        let __start = std::time::Instant::now();
        metrics::counter!(HOT_STORE_PUT_JOIN_CALLS_METRIC, "source" => RSPACE_METRICS_SOURCE)
            .increment(1);
        self.joins.with_entry(channel, |map| match map.get_mut(channel) {
            Some(existing) => {
                if !existing.iter().any(|j| j.as_slice() == join) {
                    existing.insert(0, join.to_vec());
                }
            }
            None => {
                metrics::counter!(HOT_STORE_PUT_JOIN_HISTORY_FILL_METRIC, "source" => RSPACE_METRICS_SOURCE)
                    .increment(1);
                let mut joins = self.get_joins_from_history_store(channel);
                if !joins.iter().any(|j| j.as_slice() == join) {
                    joins.insert(0, join.to_vec());
                }
                map.insert(channel.clone(), joins);
            }
        });
        metrics::counter!(HOT_STORE_PUT_JOIN_TIME_NS_METRIC, "source" => RSPACE_METRICS_SOURCE)
            .increment(__start.elapsed().as_nanos() as u64);
        Some(())
    }

    fn install_join(&self, channel: &C, join: &[C]) -> Option<()> {
        self.installed_joins
            .with_entry(channel, |map| match map.get_mut(channel) {
                Some(existing) => {
                    if !existing.iter().any(|j| j.as_slice() == join) {
                        existing.insert(0, join.to_vec());
                    }
                }
                None => {
                    map.insert(channel.clone(), vec![join.to_vec()]);
                }
            });
        Some(())
    }

    fn remove_join(&self, channel: &C, join: &[C]) -> Option<()> {
        let has_join_in_state = self.joins.contains_key(channel);
        let join_vec = join.to_vec();
        // Only emptiness matters here — avoid deep-cloning continuations.
        let do_remove = if self.installed_continuations.contains_key(&join_vec) {
            false
        } else {
            match self.continuations.get(&join_vec).map(|v| v.len()) {
                Some(len) => len == 0,
                None => self.get_cont_from_history_store(join).is_empty(),
            }
        };

        if !do_remove {
            if !has_join_in_state {
                let joins_in_history = self.get_joins_from_history_store(channel);
                self.joins.insert(channel.clone(), joins_in_history);
            }
            Some(())
        } else {
            self.joins
                .with_entry(channel, |map| match map.get_mut(channel) {
                    Some(existing) => {
                        if let Some(idx) = existing.iter().position(|x| x.as_slice() == join) {
                            existing.remove(idx);
                        } else {
                            warn!("Join not found when removing join");
                        }
                        Some(())
                    }
                    None => {
                        let mut joins_in_history = self.get_joins_from_history_store(channel);
                        if let Some(idx) =
                            joins_in_history.iter().position(|x| x.as_slice() == join)
                        {
                            joins_in_history.remove(idx);
                        } else {
                            warn!("Join not found when removing join");
                        }
                        map.insert(channel.clone(), joins_in_history);
                        Some(())
                    }
                })
        }
    }

    fn changes(&self) -> Vec<HotStoreAction<C, P, A, K>> {
        let _guard = self.checkpoint_lock.lock().expect("checkpoint lock");
        let continuations: Vec<HotStoreAction<C, P, A, K>> = self
            .continuations
            .iter_flat()
            .into_iter()
            .map(|(k, v)| {
                if v.is_empty() {
                    HotStoreAction::Delete(DeleteAction::DeleteContinuations(DeleteContinuations {
                        channels: k,
                    }))
                } else {
                    HotStoreAction::Insert(InsertAction::InsertContinuations(InsertContinuations {
                        channels: k,
                        continuations: owned(&v),
                    }))
                }
            })
            .collect();

        let data: Vec<HotStoreAction<C, P, A, K>> = self
            .data
            .iter_flat()
            .into_iter()
            .map(|(k, v)| {
                if v.is_empty() {
                    HotStoreAction::Delete(DeleteAction::DeleteData(DeleteData { channel: k }))
                } else {
                    HotStoreAction::Insert(InsertAction::InsertData(InsertData {
                        channel: k,
                        data: owned(&v),
                    }))
                }
            })
            .collect();

        let joins: Vec<HotStoreAction<C, P, A, K>> = self
            .joins
            .iter_flat()
            .into_iter()
            .map(|(k, v)| {
                if v.is_empty() {
                    HotStoreAction::Delete(DeleteAction::DeleteJoins(DeleteJoins { channel: k }))
                } else {
                    HotStoreAction::Insert(InsertAction::InsertJoins(InsertJoins {
                        channel: k,
                        joins: v,
                    }))
                }
            })
            .collect();

        [continuations, data, joins].concat()
    }

    // Acquires `checkpoint_lock` for a consistent view of all five maps (see
    // the field comment). `std::sync::Mutex` is not reentrant, so `to_map` must
    // not be called while already holding this lock — no current caller does:
    // the other holders (snapshot/changes/set_state/clear) never call `to_map`,
    // and every external caller (rspace/replay_rspace/reporting_rspace) delegates
    // from outside any checkpoint-lock scope.
    fn to_map(&self) -> HashMap<Vec<C>, Row<P, A, K>> {
        let _guard = self.checkpoint_lock.lock().expect("checkpoint lock");
        let data: HashMap<Vec<C>, Vec<Datum<A>>> = self
            .data
            .iter_flat()
            .into_iter()
            .map(|(k, v)| (vec![k], owned(&v)))
            .collect();

        let mut all_continuations: HashMap<Vec<C>, Vec<WaitingContinuation<P, K>>> = self
            .continuations
            .iter_flat()
            .into_iter()
            .map(|(k, v)| (k, owned(&v)))
            .collect();
        for (k, v) in self.installed_continuations.iter_flat() {
            all_continuations.entry(k).or_default().push((*v).clone());
        }

        let mut map = HashMap::new();
        for (k, v) in data {
            let row = Row {
                data: v,
                wks: all_continuations.get(&k).cloned().unwrap_or_default(),
            };
            if !(row.data.is_empty() && row.wks.is_empty()) {
                map.insert(k, row);
            }
        }
        map
    }

    fn print(&self) {
        println!("\nHot Store");
        println!("Continuations:");
        for (k, v) in self.continuations.iter_flat() {
            println!("Key: {:?}, Value: {:?}", k, v);
        }
        println!("\nInstalled Continuations:");
        for (k, v) in self.installed_continuations.iter_flat() {
            println!("Key: {:?}, Value: {:?}", k, v);
        }
        println!("\nData:");
        for (k, v) in self.data.iter_flat() {
            println!("Key: {:?}, Value: {:?}", k, v);
        }
        println!("\nJoins:");
        for (k, v) in self.joins.iter_flat() {
            println!("Key: {:?}, Value: {:?}", k, v);
        }
        println!("\nInstalled Joins:");
        for (k, v) in self.installed_joins.iter_flat() {
            println!("Key: {:?}, Value: {:?}", k, v);
        }
        println!("\nHistory Cache Continuations:");
        for e in self.history_cache_continuations.iter() {
            println!("Key: {:?}, Value: {:?}", e.key(), e.value());
        }
        println!("\nHistory Cache Data:");
        for e in self.history_cache_datums.iter() {
            println!("Key: {:?}, Value: {:?}", e.key(), e.value());
        }
        println!("\nHistory Cache Joins:");
        for e in self.history_cache_joins.iter() {
            println!("Key: {:?}, Value: {:?}", e.key(), e.value());
        }
    }

    fn clear(&self) {
        let _guard = self.checkpoint_lock.lock().expect("checkpoint lock");
        self.continuations.clear();
        self.installed_continuations.clear();
        self.data.clear();
        self.joins.clear();
        self.installed_joins.clear();
        self.clear_history_cache_continuations();
        self.clear_history_cache_datums();
        self.clear_history_cache_joins();
        for g in [
            HOT_STORE_HISTORY_CONT_CACHE_SIZE_METRIC,
            HOT_STORE_HISTORY_DATA_CACHE_SIZE_METRIC,
            HOT_STORE_HISTORY_JOINS_CACHE_SIZE_METRIC,
            HOT_STORE_HISTORY_CONT_CACHE_ITEMS_METRIC,
            HOT_STORE_HISTORY_DATA_CACHE_ITEMS_METRIC,
            HOT_STORE_HISTORY_JOINS_CACHE_ITEMS_METRIC,
            HOT_STORE_STATE_INSTALLED_CONT_SIZE_METRIC,
            HOT_STORE_STATE_INSTALLED_JOINS_SIZE_METRIC,
            HOT_STORE_STATE_INSTALLED_CONT_ITEMS_METRIC,
            HOT_STORE_STATE_INSTALLED_JOINS_ITEMS_METRIC,
        ] {
            metrics::gauge!(g, "source" => RSPACE_METRICS_SOURCE).set(0.0);
        }
        Self::update_hot_store_state_metrics(self);
    }

    fn is_empty(&self) -> bool {
        !self
            .changes()
            .iter()
            .any(|a| matches!(a, HotStoreAction::Insert(_)))
    }

    fn set_state(&self, new_state: HotStoreState<C, P, A, K>) {
        let _guard = self.checkpoint_lock.lock().expect("checkpoint lock");
        self.data.restore_shards(new_state.data);
        self.continuations.restore_shards(new_state.continuations);
        self.installed_continuations
            .restore_shards(new_state.installed_continuations);
        self.joins.restore_shards(new_state.joins);
        self.installed_joins
            .restore_shards(new_state.installed_joins);
    }
}

impl<C, P, A, K> InMemHotStore<C, P, A, K>
where
    C: Clone + Debug + Hash + Eq + Sync + Send,
    P: Clone + Debug + Sync + Send,
    A: Clone + Debug + Sync + Send,
    K: Clone + Debug + Sync + Send,
{
    fn now_millis() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64
    }

    fn state_metrics_update_interval_ms() -> u64 { HOT_STORE_STATE_METRICS_UPDATE_INTERVAL_MS }

    fn history_cache_metrics_update_interval_ms() -> u64 {
        HOT_STORE_HISTORY_CACHE_METRICS_UPDATE_INTERVAL_MS
    }

    fn should_emit_metrics(last_emit_at_ms: &AtomicU64, update_interval_ms: u64) -> bool {
        if update_interval_ms == 0 {
            return true;
        }

        let now = Self::now_millis();
        loop {
            let last = last_emit_at_ms.load(Ordering::Relaxed);
            if now.saturating_sub(last) < update_interval_ms {
                return false;
            }
            if last_emit_at_ms
                .compare_exchange_weak(last, now, Ordering::Relaxed, Ordering::Relaxed)
                .is_ok()
            {
                return true;
            }
        }
    }

    fn update_hot_store_state_metrics(store: &InMemHotStore<C, P, A, K>) {
        static LAST_EMIT_AT_MS: AtomicU64 = AtomicU64::new(0);
        if !Self::should_emit_metrics(&LAST_EMIT_AT_MS, Self::state_metrics_update_interval_ms()) {
            return;
        }
        let cont_flat = store.continuations.iter_flat();
        let cont_items: usize = cont_flat.iter().map(|(_, v)| v.len()).sum();
        let cont_size = cont_flat.len();
        let data_flat = store.data.iter_flat();
        let data_items: usize = data_flat.iter().map(|(_, v)| v.len()).sum();
        let data_size = data_flat.len();
        let joins_flat = store.joins.iter_flat();
        let joins_items: usize = joins_flat.iter().map(|(_, v)| v.len()).sum();
        let joins_size = joins_flat.len();
        let installed_cont_items = store.installed_continuations.len();
        let installed_joins_flat = store.installed_joins.iter_flat();
        let installed_joins_items: usize = installed_joins_flat.iter().map(|(_, v)| v.len()).sum();
        metrics::gauge!(HOT_STORE_STATE_CONT_SIZE_METRIC, "source" => RSPACE_METRICS_SOURCE)
            .set(cont_size as f64);
        metrics::gauge!(HOT_STORE_STATE_DATA_SIZE_METRIC, "source" => RSPACE_METRICS_SOURCE)
            .set(data_size as f64);
        metrics::gauge!(HOT_STORE_STATE_JOINS_SIZE_METRIC, "source" => RSPACE_METRICS_SOURCE)
            .set(joins_size as f64);
        metrics::gauge!(HOT_STORE_STATE_INSTALLED_CONT_SIZE_METRIC, "source" => RSPACE_METRICS_SOURCE).set(store.installed_continuations.len() as f64);
        metrics::gauge!(HOT_STORE_STATE_INSTALLED_JOINS_SIZE_METRIC, "source" => RSPACE_METRICS_SOURCE).set(store.installed_joins.len() as f64);
        metrics::gauge!(HOT_STORE_STATE_CONT_ITEMS_METRIC, "source" => RSPACE_METRICS_SOURCE)
            .set(cont_items as f64);
        metrics::gauge!(HOT_STORE_STATE_DATA_ITEMS_METRIC, "source" => RSPACE_METRICS_SOURCE)
            .set(data_items as f64);
        metrics::gauge!(HOT_STORE_STATE_JOINS_ITEMS_METRIC, "source" => RSPACE_METRICS_SOURCE)
            .set(joins_items as f64);
        metrics::gauge!(HOT_STORE_STATE_INSTALLED_CONT_ITEMS_METRIC, "source" => RSPACE_METRICS_SOURCE).set(installed_cont_items as f64);
        metrics::gauge!(HOT_STORE_STATE_INSTALLED_JOINS_ITEMS_METRIC, "source" => RSPACE_METRICS_SOURCE).set(installed_joins_items as f64);
    }

    fn update_history_cache_metrics(store: &InMemHotStore<C, P, A, K>) {
        static LAST_EMIT_AT_MS: AtomicU64 = AtomicU64::new(0);
        if !Self::should_emit_metrics(
            &LAST_EMIT_AT_MS,
            Self::history_cache_metrics_update_interval_ms(),
        ) {
            return;
        }
        let cont_items = store.history_cache_cont_items.load(Ordering::Relaxed);
        let data_items = store.history_cache_data_items.load(Ordering::Relaxed);
        let joins_items = store.history_cache_joins_items.load(Ordering::Relaxed);
        let cont_entries = store.history_cache_cont_entries.load(Ordering::SeqCst);
        let data_entries = store.history_cache_data_entries.load(Ordering::SeqCst);
        let joins_entries = store.history_cache_joins_entries.load(Ordering::SeqCst);
        metrics::gauge!(HOT_STORE_HISTORY_CONT_CACHE_SIZE_METRIC, "source" => RSPACE_METRICS_SOURCE).set(cont_entries as f64);
        metrics::gauge!(HOT_STORE_HISTORY_DATA_CACHE_SIZE_METRIC, "source" => RSPACE_METRICS_SOURCE).set(data_entries as f64);
        metrics::gauge!(HOT_STORE_HISTORY_JOINS_CACHE_SIZE_METRIC, "source" => RSPACE_METRICS_SOURCE).set(joins_entries as f64);
        metrics::gauge!(HOT_STORE_HISTORY_CONT_CACHE_ITEMS_METRIC, "source" => RSPACE_METRICS_SOURCE).set(cont_items as f64);
        metrics::gauge!(HOT_STORE_HISTORY_DATA_CACHE_ITEMS_METRIC, "source" => RSPACE_METRICS_SOURCE).set(data_items as f64);
        metrics::gauge!(HOT_STORE_HISTORY_JOINS_CACHE_ITEMS_METRIC, "source" => RSPACE_METRICS_SOURCE).set(joins_items as f64);
    }

    fn clear_history_cache_continuations(&self) {
        self.history_cache_continuations.retain(|_, ks| {
            self.history_cache_cont_entries
                .fetch_sub(1, Ordering::SeqCst);
            self.history_cache_cont_items
                .fetch_sub(ks.len(), Ordering::SeqCst);
            false
        });
    }

    fn clear_history_cache_datums(&self) {
        self.history_cache_datums.retain(|_, datums| {
            self.history_cache_data_entries
                .fetch_sub(1, Ordering::SeqCst);
            self.history_cache_data_items
                .fetch_sub(datums.len(), Ordering::SeqCst);
            false
        });
    }

    fn clear_history_cache_joins(&self) {
        self.history_cache_joins.retain(|_, joins| {
            self.history_cache_joins_entries
                .fetch_sub(1, Ordering::SeqCst);
            self.history_cache_joins_items
                .fetch_sub(joins.len(), Ordering::SeqCst);
            false
        });
    }

    fn enforce_history_cache_bounds(&self) {
        if self.history_cache_cont_entries.load(Ordering::SeqCst) >= MAX_HISTORY_STORE_CACHE_ENTRIES
            || self.history_cache_cont_items.load(Ordering::SeqCst)
                >= MAX_HISTORY_STORE_CACHE_CONT_ITEMS
        {
            metrics::counter!(HOT_STORE_HISTORY_CACHE_BULK_CLEAR_CONT_METRIC, "source" => RSPACE_METRICS_SOURCE).increment(1);
            self.clear_history_cache_continuations();
        }
        if self.history_cache_data_entries.load(Ordering::SeqCst) >= MAX_HISTORY_STORE_CACHE_ENTRIES
            || self.history_cache_data_items.load(Ordering::SeqCst)
                >= MAX_HISTORY_STORE_CACHE_DATA_ITEMS
        {
            metrics::counter!(HOT_STORE_HISTORY_CACHE_BULK_CLEAR_DATUMS_METRIC, "source" => RSPACE_METRICS_SOURCE).increment(1);
            self.clear_history_cache_datums();
        }
        if self.history_cache_joins_entries.load(Ordering::SeqCst)
            >= MAX_HISTORY_STORE_CACHE_ENTRIES
            || self.history_cache_joins_items.load(Ordering::SeqCst)
                >= MAX_HISTORY_STORE_CACHE_JOIN_ITEMS
        {
            metrics::counter!(HOT_STORE_HISTORY_CACHE_BULK_CLEAR_JOINS_METRIC, "source" => RSPACE_METRICS_SOURCE).increment(1);
            self.clear_history_cache_joins();
        }
    }

    fn get_cont_from_history_store(&self, channels: &[C]) -> Vec<Arc<WaitingContinuation<P, K>>> {
        self.enforce_history_cache_bounds();
        let channels_vec = channels.to_vec();
        let cached = self
            .history_cache_continuations
            .get(&channels_vec)
            .map(|hit| hit.value().clone());
        let result = match cached {
            Some(ks) => ks,
            None => {
                let ks = shared(self.history_reader_base.get_continuations(&channels_vec));
                match self.history_cache_continuations.entry(channels_vec) {
                    dashmap::Entry::Occupied(o) => o.get().clone(),
                    dashmap::Entry::Vacant(v) => {
                        self.history_cache_cont_entries
                            .fetch_add(1, Ordering::SeqCst);
                        self.history_cache_cont_items
                            .fetch_add(ks.len(), Ordering::SeqCst);
                        v.insert(ks.clone());
                        ks
                    }
                }
            }
        };
        Self::update_history_cache_metrics(self);
        result
    }

    fn get_data_from_history_store(&self, channel: &C) -> Vec<Arc<Datum<A>>> {
        self.enforce_history_cache_bounds();
        let cached = self
            .history_cache_datums
            .get(channel)
            .map(|hit| hit.value().clone());
        let result = match cached {
            Some(datums) => datums,
            None => {
                let datums = shared(self.history_reader_base.get_data(channel));
                match self.history_cache_datums.entry(channel.clone()) {
                    dashmap::Entry::Occupied(o) => o.get().clone(),
                    dashmap::Entry::Vacant(v) => {
                        self.history_cache_data_entries
                            .fetch_add(1, Ordering::SeqCst);
                        self.history_cache_data_items
                            .fetch_add(datums.len(), Ordering::SeqCst);
                        v.insert(datums.clone());
                        datums
                    }
                }
            }
        };
        Self::update_history_cache_metrics(self);
        result
    }

    fn get_joins_from_history_store(&self, channel: &C) -> Vec<Vec<C>> {
        self.enforce_history_cache_bounds();
        let cached = self
            .history_cache_joins
            .get(channel)
            .map(|hit| hit.value().clone());
        let result = match cached {
            Some(joins) => joins,
            None => {
                let joins = self.history_reader_base.get_joins(channel);
                match self.history_cache_joins.entry(channel.clone()) {
                    dashmap::Entry::Occupied(o) => o.get().clone(),
                    dashmap::Entry::Vacant(v) => {
                        self.history_cache_joins_entries
                            .fetch_add(1, Ordering::SeqCst);
                        self.history_cache_joins_items
                            .fetch_add(joins.len(), Ordering::SeqCst);
                        v.insert(joins.clone());
                        joins
                    }
                }
            }
        };
        Self::update_history_cache_metrics(self);
        result
    }
}

pub struct HotStoreInstances;

impl HotStoreInstances {
    pub fn create_from_hs_and_hr<C, P, A, K>(
        cache: HotStoreState<C, P, A, K>,
        history_reader: Box<dyn HistoryReaderBase<C, P, A, K>>,
    ) -> Box<dyn HotStore<C, P, A, K>>
    where
        C: Default + Clone + Debug + Eq + Hash + Send + Sync + 'static,
        P: Default + Clone + Debug + Send + Sync + 'static,
        A: Default + Clone + Debug + Send + Sync + 'static,
        K: Default + Clone + Debug + Send + Sync + 'static,
    {
        Box::new(Self::in_memory(cache, history_reader))
    }

    fn in_memory<C, P, A, K>(
        cache: HotStoreState<C, P, A, K>,
        history_reader: Box<dyn HistoryReaderBase<C, P, A, K>>,
    ) -> InMemHotStore<C, P, A, K>
    where
        C: Default + Clone + Debug + Eq + Hash + Send + Sync + 'static,
        P: Default + Clone + Debug + Send + Sync + 'static,
        A: Default + Clone + Debug + Send + Sync + 'static,
        K: Default + Clone + Debug + Send + Sync + 'static,
    {
        InMemHotStore {
            data: ShardedMap::from_shards(cache.data),
            continuations: ShardedMap::from_shards(cache.continuations),
            installed_continuations: ShardedMap::from_shards(cache.installed_continuations),
            joins: ShardedMap::from_shards(cache.joins),
            installed_joins: ShardedMap::from_shards(cache.installed_joins),
            history_cache_continuations: DashMap::new(),
            history_cache_datums: DashMap::new(),
            history_cache_joins: DashMap::new(),
            history_cache_cont_items: AtomicUsize::new(0),
            history_cache_data_items: AtomicUsize::new(0),
            history_cache_joins_items: AtomicUsize::new(0),
            history_cache_cont_entries: AtomicUsize::new(0),
            history_cache_data_entries: AtomicUsize::new(0),
            history_cache_joins_entries: AtomicUsize::new(0),
            checkpoint_lock: std::sync::Mutex::new(()),
            history_reader_base: history_reader,
        }
    }

    pub fn create_from_hr<C, P, A, K>(
        history_reader: Box<dyn HistoryReaderBase<C, P, A, K>>,
    ) -> Box<dyn HotStore<C, P, A, K>>
    where
        C: Default + Clone + Debug + Eq + Hash + 'static + Send + Sync,
        P: Default + Clone + Debug + 'static + Send + Sync,
        A: Default + Clone + Debug + 'static + Send + Sync,
        K: Default + Clone + Debug + 'static + Send + Sync,
    {
        HotStoreInstances::create_from_hs_and_hr(HotStoreState::default(), history_reader)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // `HotStoreState`'s hand-written `Default` is load-bearing: a derived
    // impl would yield empty `Vec`s (pre-Box<[..; NUM_SHARDS]>) or fail to
    // compile, and any impl that doesn't produce exactly NUM_SHARDS shards
    // panics on first lookup (`shard_of` can index out of bounds). Pin the
    // invariant so a future change can't silently drop it.
    #[test]
    fn default_hot_store_state_has_num_shards_shards() {
        let state = HotStoreState::<String, String, String, String>::default();
        assert_eq!(state.continuations.len(), NUM_SHARDS);
        assert_eq!(state.installed_continuations.len(), NUM_SHARDS);
        assert_eq!(state.data.len(), NUM_SHARDS);
        assert_eq!(state.joins.len(), NUM_SHARDS);
        assert_eq!(state.installed_joins.len(), NUM_SHARDS);
    }

    // Guards the snapshot-cost invariant `ShardedMap` exists for: an
    // unmutated shard's persistent map is returned by reference-counted
    // clone, not rebuilt, so back-to-back snapshots with no writes in
    // between share the same underlying tree per shard.
    #[test]
    fn snapshot_shards_share_structure_when_unchanged() {
        let map: ShardedMap<String, String> =
            ShardedMap::from_shards(Box::new(std::array::from_fn(|_| imbl::HashMap::new())));
        for i in 0..1000 {
            map.insert(format!("key_{i}"), format!("value_{i}"));
        }

        let snap1 = map.snapshot_shards();
        let snap2 = map.snapshot_shards();

        for i in 0..NUM_SHARDS {
            assert!(
                snap1[i].ptr_eq(&snap2[i]),
                "shard {i} was rebuilt instead of refcount-cloned between two unmutated snapshots"
            );
        }
    }
}

#[cfg(test)]
mod behavior_tests {
    use super::*;

    struct StubHistoryReaderBase {
        data: Vec<Datum<String>>,
        conts: Vec<WaitingContinuation<String, String>>,
        joins: Vec<Vec<String>>,
    }

    impl HistoryReaderBase<String, String, String, String> for StubHistoryReaderBase {
        fn get_data_proj(&self, _key: &String) -> Vec<Datum<String>> { self.data.clone() }

        fn get_continuations_proj(
            &self,
            _key: &Vec<String>,
        ) -> Vec<WaitingContinuation<String, String>> {
            self.conts.clone()
        }

        fn get_joins_proj(&self, _key: &String) -> Vec<Vec<String>> { self.joins.clone() }
    }

    fn store_with_history(
        data: Vec<Datum<String>>,
        conts: Vec<WaitingContinuation<String, String>>,
        joins: Vec<Vec<String>>,
    ) -> Box<dyn HotStore<String, String, String, String>> {
        HotStoreInstances::create_from_hr(Box::new(StubHistoryReaderBase { data, conts, joins }))
    }

    fn mk_datum(value: &str) -> Datum<String> {
        Datum {
            a: value.to_string(),
            persist: false,
            source: Default::default(),
            size: value.len(),
        }
    }

    fn mk_continuation(pattern: &str) -> WaitingContinuation<String, String> {
        WaitingContinuation {
            patterns: vec![pattern.to_string()],
            ..Default::default()
        }
    }

    #[test]
    fn get_continuations_prepends_installed_before_history_fill() {
        let history_cont = mk_continuation("from-history");
        let store = store_with_history(vec![], vec![history_cont.clone()], vec![]);
        let channels = vec!["ch".to_string()];

        store
            .install_continuation(&channels, mk_continuation("installed"))
            .unwrap();

        let result = store.get_continuations(&channels);
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].patterns, vec!["installed".to_string()]);
        assert_eq!(result[1], history_cont);

        let arcs = store.get_continuations_arc(&channels);
        assert_eq!(arcs.len(), 2);
        assert_eq!(arcs[0].patterns, vec!["installed".to_string()]);
    }

    #[test]
    fn get_joins_merges_installed_with_history_fill_and_cache() {
        let history_join = vec!["other".to_string()];
        let store = store_with_history(vec![], vec![], vec![history_join.clone()]);
        let channel = "ch".to_string();
        let installed_join = vec!["installed".to_string()];

        store.install_join(&channel, &installed_join).unwrap();

        let first = store.get_joins(&channel);
        assert_eq!(first, vec![installed_join.clone(), history_join.clone()]);

        let second = store.get_joins(&channel);
        assert_eq!(second, vec![installed_join, history_join]);
    }

    #[test]
    fn to_map_combines_data_with_continuations_and_skips_empty_rows() {
        let store = store_with_history(vec![], vec![], vec![]);
        let channel = "ch".to_string();
        let datum = mk_datum("value");
        let continuation = mk_continuation("pattern");

        store.put_datum(&channel, datum.clone());
        store
            .put_continuation(&[channel.clone()], continuation.clone())
            .unwrap();
        let _ = store.get_data(&"empty-channel".to_string());

        let map = store.to_map();
        let row = map
            .get(&vec![channel])
            .expect("populated row must be present");
        assert_eq!(row.data, vec![datum]);
        assert_eq!(row.wks, vec![continuation]);
        assert!(!map.contains_key(&vec!["empty-channel".to_string()]));
    }

    #[test]
    fn is_empty_ignores_cached_empty_reads_and_changes_reports_deletes() {
        let store = store_with_history(vec![], vec![], vec![]);
        assert!(store.is_empty());

        let _ = store.get_data(&"d".to_string());
        let _ = store.get_continuations(&["k".to_string()]);
        let _ = store.get_joins(&"j".to_string());
        assert!(store.is_empty());

        let changes = store.changes();
        assert_eq!(changes.len(), 3);
        assert!(
            changes
                .iter()
                .all(|action| matches!(action, HotStoreAction::Delete(_)))
        );

        store.put_datum(&"d".to_string(), mk_datum("value"));
        assert!(!store.is_empty());
    }

    #[test]
    fn clear_resets_state_and_refills_from_history() {
        let history_datum = mk_datum("from-history");
        let store = store_with_history(vec![history_datum.clone()], vec![], vec![]);
        let channel = "ch".to_string();

        store.put_datum(&channel, mk_datum("hot"));
        assert_eq!(store.get_data(&channel).len(), 2);

        store.clear();
        assert!(store.is_empty());
        assert_eq!(store.get_data(&channel), vec![history_datum]);
    }

    #[test]
    fn history_cache_eviction_is_transparent_to_reads() {
        let history_datum = mk_datum("stable");
        let history_cont = mk_continuation("stable");
        let history_join = vec!["stable".to_string()];
        let store =
            store_with_history(vec![history_datum.clone()], vec![history_cont.clone()], vec![
                history_join.clone(),
            ]);

        for i in 0..(MAX_HISTORY_STORE_CACHE_ENTRIES + 8) {
            let key = format!("chan-{i}");
            assert_eq!(store.get_data(&key), vec![history_datum.clone()]);
            assert_eq!(store.get_continuations(&[key.clone()]), vec![history_cont.clone()]);
            assert_eq!(store.get_joins(&key), vec![history_join.clone()]);
        }
    }

    struct CountedHistory {
        reads: Arc<AtomicUsize>,
    }

    impl HistoryReaderBase<String, String, String, String> for CountedHistory {
        fn get_data_proj(&self, key: &String) -> Vec<Datum<String>> {
            self.reads.fetch_add(1, Ordering::SeqCst);
            vec![mk_datum(key)]
        }

        fn get_continuations_proj(
            &self,
            key: &Vec<String>,
        ) -> Vec<WaitingContinuation<String, String>> {
            self.reads.fetch_add(1, Ordering::SeqCst);
            vec![mk_continuation(&key[0])]
        }

        fn get_joins_proj(&self, key: &String) -> Vec<Vec<String>> {
            self.reads.fetch_add(1, Ordering::SeqCst);
            vec![vec![key.clone()]]
        }
    }

    type Counted = InMemHotStore<String, String, String, String>;

    fn counted_store() -> (Arc<Counted>, Arc<AtomicUsize>) {
        let reads = Arc::new(AtomicUsize::new(0));
        let store = HotStoreInstances::in_memory(
            HotStoreState::default(),
            Box::new(CountedHistory {
                reads: reads.clone(),
            }),
        );
        (Arc::new(store), reads)
    }

    fn entries(store: &Counted) -> [(usize, usize); 3] {
        [
            (
                store.history_cache_continuations.len(),
                store.history_cache_cont_entries.load(Ordering::SeqCst),
            ),
            (
                store.history_cache_datums.len(),
                store.history_cache_data_entries.load(Ordering::SeqCst),
            ),
            (
                store.history_cache_joins.len(),
                store.history_cache_joins_entries.load(Ordering::SeqCst),
            ),
        ]
    }

    fn items(store: &Counted) -> [(usize, usize); 3] {
        [
            (
                store
                    .history_cache_continuations
                    .iter()
                    .map(|e| e.value().len())
                    .sum(),
                store.history_cache_cont_items.load(Ordering::SeqCst),
            ),
            (
                store
                    .history_cache_datums
                    .iter()
                    .map(|e| e.value().len())
                    .sum(),
                store.history_cache_data_items.load(Ordering::SeqCst),
            ),
            (
                store
                    .history_cache_joins
                    .iter()
                    .map(|e| e.value().len())
                    .sum(),
                store.history_cache_joins_items.load(Ordering::SeqCst),
            ),
        ]
    }

    fn filled(store: &Counted, key: &String) {
        assert_eq!(store.get_data_from_history_store(key).len(), 1);
        assert_eq!(store.get_data_from_history_store(key)[0].a, *key);
        let conts = store.get_cont_from_history_store(std::slice::from_ref(key));
        assert_eq!(conts[0].patterns, vec![key.clone()]);
        assert_eq!(store.get_joins_from_history_store(key), vec![vec![key.clone()]]);
    }

    #[test]
    fn the_entry_counters_are_the_numbers_of_entries_and_the_bound_holds() {
        let (store, reads) = counted_store();
        for i in 0..(3 * MAX_HISTORY_STORE_CACHE_ENTRIES + 7) {
            filled(&store, &format!("chan-{i}"));
            for (held, counted) in entries(&store) {
                assert_eq!(held, counted, "after key {i}");
                assert!(held <= MAX_HISTORY_STORE_CACHE_ENTRIES, "after key {i}");
            }
            for (held, counted) in items(&store) {
                assert_eq!(held, counted, "after key {i}");
            }
        }
        assert!(reads.load(Ordering::SeqCst) >= 3 * (3 * MAX_HISTORY_STORE_CACHE_ENTRIES + 7));
    }

    #[test]
    fn a_key_that_is_cached_is_not_read_from_the_history_store_again() {
        let (store, reads) = counted_store();
        for _ in 0..5 {
            filled(&store, &"chan".to_string());
        }
        assert_eq!(reads.load(Ordering::SeqCst), 3);
        assert_eq!(entries(&store), [(1, 1); 3]);
    }

    #[test]
    fn a_second_fill_of_a_key_from_another_thread_counts_the_entry_once() {
        let (store, reads) = counted_store();
        let keys = MAX_HISTORY_STORE_CACHE_ENTRIES - 12;
        let workers: Vec<_> = (0..8)
            .map(|worker| {
                let store = store.clone();
                std::thread::spawn(move || {
                    for round in 0..3 {
                        for i in 0..keys {
                            let key = (i * 7 + worker * 31 + round) % keys;
                            filled(&store, &format!("chan-{key}"));
                        }
                    }
                })
            })
            .collect();
        for worker in workers {
            worker.join().expect("a worker");
        }
        assert_eq!(entries(&store), [(keys, keys); 3]);
        assert_eq!(items(&store), [(keys, keys); 3]);
        let reads = reads.load(Ordering::SeqCst);
        assert!((3 * keys..=3 * keys * 8).contains(&reads), "{reads} reads");
    }

    #[test]
    fn the_bound_holds_while_many_threads_fill_and_the_caches_clear() {
        let (store, _) = counted_store();
        let threads = 8;
        let workers: Vec<_> = (0..threads)
            .map(|worker| {
                let store = store.clone();
                std::thread::spawn(move || {
                    let mut most = 0;
                    for i in 0..6_000 {
                        filled(&store, &format!("chan-{worker}-{i}"));
                        for counter in [
                            &store.history_cache_cont_entries,
                            &store.history_cache_data_entries,
                            &store.history_cache_joins_entries,
                        ] {
                            most = most.max(counter.load(Ordering::SeqCst));
                        }
                    }
                    most
                })
            })
            .collect();
        let most = workers
            .into_iter()
            .map(|worker| worker.join().expect("a worker"))
            .max()
            .unwrap();
        assert!(
            most < MAX_HISTORY_STORE_CACHE_ENTRIES + 2 * threads,
            "a counter of entries reached {most}"
        );
        assert_eq!(
            entries(&store).map(|(held, counted)| held == counted),
            [true; 3]
        );
        assert_eq!(
            items(&store).map(|(held, counted)| held == counted),
            [true; 3]
        );
    }
}
