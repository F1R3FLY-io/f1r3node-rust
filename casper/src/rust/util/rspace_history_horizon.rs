//! Forward-horizon rspace history reachability calculation.
//!
//! Used by joiner-side LFS sync to determine which rspace post-state roots
//! must be in the joiner's local roots store before transitioning to Running.
//! The calculation is the inverse of `mergeable_channels_gc::is_safe_to_delete`:
//! whereas the GC computes "what's safe to forget," this computes "what's
//! still reachable as a parent of an upcoming proposal."
//!
//! A joiner that has just LFS-synced to LFB at height N needs rspace state
//! for every block that an honest proposer could legitimately reference as
//! a parent: the proposer-side `Estimator::filterDeepParents` filter permits
//! any block within `max_parent_depth + depth_buffer` from the highest tip.
//! For a joiner whose highest tip is the LFB (just after sync), that means
//! every block in the DAG with `height ≥ LFB.height − (max_parent_depth +
//! depth_buffer)` — main chain AND side branches.
//!
//! The validator-side parent-depth check in `validate::parents` rejects any
//! block whose parents fall outside this same horizon, so the set of
//! potentially-validatable blocks is exactly bounded by it. There is no
//! out-of-horizon case to handle: horizon-internal blocks have their roots
//! synced by `sync_forward_horizon`, and out-of-horizon blocks are rejected
//! on consensus rules before validation queries the rspace history.
//!
//! For each in-horizon block we emit BOTH `pre_state_hash` and
//! `post_state_hash`. Single-parent blocks have `pre_state_hash =
//! parent.post_state_hash`, so this is mostly a redundant restatement of
//! a hash that's already collected from the parent. For multi-parent
//! blocks, however, `pre_state_hash` is the merge result computed by the
//! proposer's `dag_merger::merge` via `apply_trie_actions_fn` →
//! `do_checkpoint`'s `store_root`. That merge intermediate is recorded in
//! the proposer's roots_store but is NOT any block's post-state, so a
//! joiner that only collects post-states is left without it. When the
//! joiner later attempts to replay a child of one of those merged blocks
//! (or processes a parallel sibling), the spawn/reset path validates the
//! merge-result root against the joiner's roots_store and fires
//! `RootRepositoryDivergence` if absent. Including pre-states closes
//! that gap — peers serve the radix history for these merge results
//! because their `do_checkpoint` already wrote the trie nodes plus the
//! root tag for them.

use std::collections::HashSet;

use block_storage::rust::dag::block_dag_key_value_storage::KeyValueDagRepresentation;
use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::BlockMessage;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use shared::rust::store::key_value_store::KvStoreError;

use crate::rust::casper::CasperShardConf;
use crate::rust::util::bounded_cache::BoundedCache;
use crate::rust::util::proto_util;

pub(crate) type StateRootsCache = BoundedCache<BlockHash, [Blake2b256Hash; 2]>;

fn state_roots(block: &BlockMessage) -> [Blake2b256Hash; 2] {
    [
        Blake2b256Hash::from_bytes_prost(&block.body.state.post_state_hash),
        Blake2b256Hash::from_bytes_prost(&proto_util::pre_state_hash(block)),
    ]
}

fn block_state_roots(
    block_hash: &BlockHash,
    cache: Option<&StateRootsCache>,
    load: impl FnOnce() -> Result<Option<[Blake2b256Hash; 2]>, KvStoreError>,
) -> Result<Option<[Blake2b256Hash; 2]>, KvStoreError> {
    if let Some(roots) = cache.and_then(|cache| cache.get(block_hash)) {
        return Ok(Some((*roots).clone()));
    }
    let Some(roots) = load()? else {
        return Ok(None);
    };
    if let Some(cache) = cache {
        cache.insert(block_hash.clone(), std::sync::Arc::new(roots.clone()));
    }
    Ok(Some(roots))
}

/// Compute the set of rspace roots a joiner needs in its local roots store
/// before transitioning to Running. Walks every block in the DAG with
/// `height ≥ min_block_number` and emits both its `pre_state_hash` and
/// `post_state_hash`, deduped, ordered by descending block_number (LFB-side
/// first — most likely to be referenced as a parent by an early incoming
/// block). Within a single block the post-state is emitted before the
/// pre-state so the joiner imports the "outer" state before its merge
/// intermediate.
///
/// `min_block_number` MUST be the same bound the caller gives the block
/// requester and the mergeable-channel replay — [`lfs_min_block_number`].
/// Deriving a narrower one here is what broke joiner sync: the replay resets
/// rspace history to the pre-state of every block from that bound upward, so
/// any block it reaches whose roots were not synced fails `validate_root`
/// and the node never reaches Running. The
/// parent-reachability window is only one of the two constraints in that
/// bound, and it is the narrower one whenever `deploy_lifespan` exceeds
/// `max_parent_depth + depth_buffer`.
///
/// Including pre-states is what fixes multi-parent merge intermediates:
/// these hashes only ever exist as the result of the proposer's
/// `dag_merger::merge` (recorded via `do_checkpoint`'s `store_root`), and
/// would otherwise never reach the joiner because they are not any block's
/// `post_state_hash`. See module-level docs for the full rationale.
///
/// Returns an empty vec if the LFB is at depth 0 (genesis) or if the
/// horizon would extend below genesis (clamped to height 0).
pub fn compute_forward_horizon_roots(
    dag: &KeyValueDagRepresentation,
    block_store: &KeyValueBlockStore,
    lfb: &BlockMessage,
    casper_shard_conf: &CasperShardConf,
    min_block_number: i64,
) -> Result<Vec<Blake2b256Hash>, KvStoreError> {
    compute_forward_horizon_roots_cached(
        dag,
        block_store,
        lfb,
        casper_shard_conf,
        min_block_number,
        None,
    )
}

pub(crate) fn compute_forward_horizon_roots_cached(
    dag: &KeyValueDagRepresentation,
    block_store: &KeyValueBlockStore,
    lfb: &BlockMessage,
    casper_shard_conf: &CasperShardConf,
    min_block_number: i64,
    cache: Option<&StateRootsCache>,
) -> Result<Vec<Blake2b256Hash>, KvStoreError> {
    if casper_shard_conf.max_parent_depth == i32::MAX {
        // Depth check disabled — joiner can validate against any historical
        // block. Fall back to no horizon sync; caller can opt into full
        // replay (`disable-lfs = true`) instead.
        return Ok(Vec::new());
    }

    let lfb_height = lfb.body.state.block_number;
    let min_height = std::cmp::max(0, min_block_number);

    if min_height > lfb_height {
        return Ok(Vec::new());
    }

    // topo_sort returns Vec<Vec<BlockHash>> — one inner vec per height,
    // covering all blocks at that height (main chain + side branches).
    // Ordering: ascending by height. Reverse to get LFB-side first.
    let layers = dag.topo_sort(min_height, Some(lfb_height))?;

    let mut roots: Vec<Blake2b256Hash> = Vec::new();
    let mut seen: HashSet<Blake2b256Hash> = HashSet::new();
    let mut visited = 0usize;
    let mut absent = 0usize;
    for layer in layers.iter().rev() {
        for block_hash in layer {
            visited += 1;
            let block_roots = match block_state_roots(block_hash, cache, || {
                if block_hash == &lfb.block_hash {
                    Ok(Some(state_roots(lfb)))
                } else {
                    block_store
                        .get(block_hash)
                        .map(|block| block.as_ref().map(state_roots))
                }
            })? {
                Some(roots) => roots,
                None => {
                    absent += 1;
                    tracing::warn!(
                        "compute_forward_horizon_roots: block {} in DAG but missing from block_store",
                        models::rust::casper::pretty_printer::PrettyPrinter::build_string_bytes(
                            block_hash
                        )
                    );
                    continue;
                }
            };
            for root in block_roots {
                if seen.insert(root.clone()) {
                    roots.push(root);
                }
            }
        }
    }

    // The walk's inputs and yield. A root the joiner later resets to but never
    // requested is invisible without this: `visited` says how much of the
    // window the DAG actually held, which a downloaded-block count cannot.
    tracing::debug!(
        target: "f1r3.trace.lfs",
        min_height,
        lfb_height,
        layers = layers.len(),
        blocks_visited = visited,
        blocks_absent_from_store = absent,
        roots = roots.len(),
        emitted = %roots
            .iter()
            .map(|r| hex::encode(&r.bytes()[..8]))
            .collect::<Vec<_>>()
            .join(","),
        "forward-horizon walk"
    );
    Ok(roots)
}

/// Compute the LFS lower-bound block number for joiner-side block download.
///
/// `lfs_block_requester::stream` clamps how far back from LFB it will accept
/// blocks during sync. The bound has two contributing constraints:
///
///   1. `deploy_lifespan` — blocks within this window of LFB carry deploys
///      that may still be reproposable (the original Scala-era reason).
///   2. `max_parent_depth + mergeable_channels_gc_depth_buffer` — the
///      forward-horizon: any block within this window of LFB may still be
///      legitimately referenced as a parent by an upcoming proposal, so the
///      joiner needs its DAG metadata even if it's older than
///      `deploy_lifespan` from LFB.
///
/// The two COMPOSE — they are not alternatives, and taking the lower of them
/// (as this did) stops short. The forward-horizon bounds how far below LFB a
/// block's PARENTS may sit and still be legal; the deploy-lifespan window is
/// measured from a block's own parents, not from LFB, because that is where
/// `Validate::block_summary`'s expiry scan starts:
///
/// ```text
/// earliest_block_number = max_block_number(parents) + 1 - deploy_lifespan
/// ```
///
/// So judging the deepest block this node may legally be asked to judge reads
/// `max_parent_depth + depth_buffer + deploy_lifespan` below LFB. A joiner
/// restored at 99 with the test-shard geometry held from 49 and had to scan to
/// 47 to judge a block at 98 — a legal sibling of its own anchor, not stale
/// history — and the walk running off the end became an `InvalidTransaction`
/// record against that block's proposer.
///
/// The `i32::MAX` sentinel disables the parent-depth check, so parents may sit
/// at any depth and the scan below them is unbounded too. No finite window
/// covers that; the honest bound is genesis.
///
/// Negative results clamp to 0 (genesis) so the bound is always a valid
/// block number.
pub fn lfs_min_block_number(
    start_block_number: i64,
    deploy_lifespan: i64,
    max_parent_depth: i32,
    depth_buffer: i32,
) -> i64 {
    if max_parent_depth as i64 >= i32::MAX as i64 {
        return 0;
    }
    let parent_reach = (max_parent_depth as i64) + (depth_buffer as i64);
    std::cmp::max(0, start_block_number - parent_reach - deploy_lifespan)
}

/// Lower the LFS download floor so the responder's floor seed is usable.
///
/// The seed names two blocks by number precisely because the receiver has to
/// size its window before it holds anything to look up. Both must land in the
/// window, and so must the block below the lower of them: resolving the anchor's
/// frontier walks the band between anchor and frontier, and the clique oracle
/// takes each band block's corresponding weight map from that block's own MAIN
/// PARENT. A window stopping exactly at the frontier is one lookup short, and
/// that lookup is the difference between deriving forward and deferring forever.
///
/// Never narrows: `unseeded` also serves the deploy-lifespan and forward-horizon
/// windows, which the seed knows nothing about.
pub fn lfs_seeded_min_block_number(unseeded: i64, floor_number: i64, frontier_number: i64) -> i64 {
    let seed_reach = std::cmp::min(floor_number, frontier_number) - 1;
    std::cmp::max(0, std::cmp::min(unseeded, seed_reach))
}

/// Mark-set root enumeration for history GC passes.
///
/// Unlike [`compute_forward_horizon_roots`], which bounds the upper end of the
/// walk at the LFB (an LFS joiner never needs state newer than LFB), a GC pass
/// must retain the pre- and post-state roots of every block currently in the
/// DAG — including blocks above the LFB. The pre-#1061-fix code reused
/// [`compute_forward_horizon_roots`] here; its LFB cap deleted the trie nodes
/// for every unfinalized block above the LFB, and the next replay panicked
/// with `Missing node in database` within milliseconds of the first pass.
///
/// Walks every block with `block_number ≥ min_block_number`, up to
/// `dag.latest_block_number()`. Emits each block's post-state and pre-state
/// (post first within a layer so joiners / readers see the outer root before
/// its merge intermediate). Deduped and ordered by descending height.
///
/// Blocks a sweep must retain are strictly a superset of what a joiner would
/// sync, so the GC-side enumeration folds in the LFS case naturally; the two
/// still live apart because the joiner case walks nothing above LFB.
pub fn compute_gc_retention_roots(
    dag: &KeyValueDagRepresentation,
    block_store: &KeyValueBlockStore,
    min_block_number: i64,
) -> Result<Vec<Blake2b256Hash>, KvStoreError> {
    let max_height = dag.latest_block_number();
    let min_height = std::cmp::max(0, min_block_number);
    if min_height > max_height {
        return Ok(Vec::new());
    }

    // `latest_block_number()` returns the highest held block's number + 1, so
    // passing `None` here uses that as the inclusive upper bound. The
    // internal `..=end_number` range tolerates the extra value (no block
    // lives at the `+1` height).
    let layers = dag.topo_sort(min_height, None)?;

    let mut roots: Vec<Blake2b256Hash> = Vec::new();
    let mut seen: HashSet<Blake2b256Hash> = HashSet::new();
    let mut visited = 0usize;
    let mut absent = 0usize;
    for layer in layers.iter().rev() {
        for block_hash in layer {
            visited += 1;
            let block = match block_store.get(block_hash)? {
                Some(b) => b,
                None => {
                    absent += 1;
                    tracing::warn!(
                        "compute_gc_retention_roots: block {} in DAG but missing from block_store",
                        models::rust::casper::pretty_printer::PrettyPrinter::build_string_bytes(
                            block_hash
                        )
                    );
                    continue;
                }
            };
            let post = Blake2b256Hash::from_bytes_prost(&block.body.state.post_state_hash);
            if seen.insert(post.clone()) {
                roots.push(post);
            }
            let pre = Blake2b256Hash::from_bytes_prost(&proto_util::pre_state_hash(&block));
            if seen.insert(pre.clone()) {
                roots.push(pre);
            }
        }
    }

    tracing::debug!(
        target: "f1r3.trace.history_gc",
        min_height,
        max_height,
        layers = layers.len(),
        blocks_visited = visited,
        blocks_absent_from_store = absent,
        roots = roots.len(),
        "gc retention walk"
    );
    Ok(roots)
}

/// The LFS floor for rspace STATE — the forward-horizon roots to import and the
/// mergeable-channel replay range.
///
/// Shallower than [`lfs_min_block_number`] on purpose, and the difference is not
/// an optimization. State is only ever needed for blocks that can be EXECUTED,
/// and a block below the parent reach can never be a parent of anything this
/// node validates — `validate::parents` rejects it on the depth check. Blocks
/// below this floor are held for their deploy history alone: the expiry scan
/// reads their signatures, never their state.
///
/// Taking the deeper block floor here has two costs, both observed: it asks
/// peers for trie history far below what they still serve, and it hands the
/// mergeable replay a range several times larger than the reachable one.
///
/// The `i32::MAX` sentinel disables the depth check, so parents may sit at any
/// depth and no finite state window is sound; the honest bound is genesis.
///
/// Prefer [`state_retention_floor`] for reader-side use: same math, naming
/// that matches the retention-window vocabulary the API callers see.
pub fn lfs_min_state_block_number(
    start_block_number: i64,
    max_parent_depth: i32,
    depth_buffer: i32,
) -> i64 {
    if max_parent_depth as i64 >= i32::MAX as i64 {
        return 0;
    }
    let parent_reach = (max_parent_depth as i64) + (depth_buffer as i64);
    std::cmp::max(0, start_block_number - parent_reach)
}

/// Canonical rspace-history retention floor every reader consults.
///
/// Issue #1157: APIs that read state by root (exploratory_deploy,
/// get_data_at_par, block reports, state-sync peer serving) must give an
/// explicit "pruned below height N" answer for a root below the window,
/// mirroring PR #1097's `BlockPrunedError` for block bodies. "The window"
/// here is the floor computed by this function.
///
/// The formula is identical to [`lfs_min_state_block_number`] — one
/// implementation, two names — because the retention window a READER
/// enforces must match the window the SWEEPER uses. The
/// `enable-history-pruning` sweep calls [`lfs_min_state_block_number`]
/// with `(LFB_height, max_parent_depth, depth_buffer)`; any reader that
/// derived a different floor would surface `MissingNode` for roots that
/// legitimately survived the sweep (or declare "pruned" above the actual
/// swept range). Two names, one source: callers whose vocabulary is "LFS
/// state window" keep [`lfs_min_state_block_number`]; callers whose
/// vocabulary is "retention window" reach for this one.
///
/// Determinism: the window is a pure function of the shard-governed
/// parameters `max_parent_depth` and `mergeable_channels_gc_depth_buffer`
/// plus a per-block anchor — so two honest validators with the same
/// `CasperShardConf` and the same anchor derive the same floor. For
/// readers the anchor is the local LFB (node-local, but identical across
/// honest nodes once both have finalized it); for validation on an
/// incoming block the anchor is the block's parent-frontier max (see
/// `validate::parents`).
///
/// The `i32::MAX` sentinel disables the parent-depth check — no finite
/// window is sound, so the honest floor is genesis.
pub fn state_retention_floor(
    anchor_block_number: i64,
    max_parent_depth: i32,
    depth_buffer: i32,
) -> i64 {
    lfs_min_state_block_number(anchor_block_number, max_parent_depth, depth_buffer)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn cached_block_roots_skip_repeat_body_reads_and_retry_missing_bodies() {
        let cache = StateRootsCache::new(4);
        let reads = Cell::new(0);
        let hash = BlockHash::from_static(b"anchor");
        let absent = BlockHash::from_static(b"later");
        let load = |block| {
            reads.set(reads.get() + 1);
            Ok(block)
        };
        let expected = [Blake2b256Hash::new(b"post"), Blake2b256Hash::new(b"pre")];

        assert_eq!(
            block_state_roots(&hash, Some(&cache), || load(Some(expected.clone()))).unwrap(),
            Some(expected.clone())
        );
        assert_eq!(
            block_state_roots(&hash, Some(&cache), || load(None)).unwrap(),
            Some(expected.clone())
        );
        assert_eq!(reads.get(), 1);
        assert!(block_state_roots(&absent, Some(&cache), || load(None))
            .unwrap()
            .is_none());
        assert_eq!(
            block_state_roots(&absent, Some(&cache), || load(Some(expected.clone()))).unwrap(),
            Some(expected)
        );
        assert_eq!(reads.get(), 3);
    }

    /// The seed only helps if the blocks it names are downloaded, and one block
    /// deeper than that: resolving the frontier reads each band block's own MAIN
    /// PARENT for its corresponding weight map, so a window that stops exactly
    /// at the frontier leaves the oracle one lookup short.
    #[test]
    fn a_seed_widens_the_window_to_one_below_the_blocks_it_names() {
        // A floor/frontier at 30 must pull the window down to 29, not 30.
        assert_eq!(lfs_seeded_min_block_number(37, 30, 33), 29);
        // The LOWER of the two names the bound.
        assert_eq!(lfs_seeded_min_block_number(37, 33, 30), 29);
    }

    /// A seed inside the window the node was going to download anyway must not
    /// shrink it. The unseeded bound serves the deploy-lifespan and
    /// forward-horizon windows, which the seed knows nothing about.
    #[test]
    fn a_seed_above_the_bound_never_narrows_the_window() {
        assert_eq!(lfs_seeded_min_block_number(37, 80, 82), 37);
        assert_eq!(lfs_seeded_min_block_number(0, 80, 82), 0);
    }

    /// Genesis is a valid floor, and block -1 is not a valid bound.
    #[test]
    fn a_seed_at_genesis_clamps_to_zero() {
        assert_eq!(lfs_seeded_min_block_number(37, 0, 0), 0);
    }

    /// The two windows COMPOSE; they are not alternatives.
    ///
    /// The forward horizon says how far below the anchor a block's PARENTS may
    /// sit and still be legal. The deploy-lifespan window says how far below a
    /// block's own parents its expiry scan reads. So judging the deepest block
    /// this node may legally be asked to judge reaches the SUM of the two below
    /// the anchor. Taking their minimum stops short, and stops short silently:
    /// the walk runs off the end of the held history and the block's proposer
    /// collects the blame for it.
    #[test]
    fn the_window_covers_a_deep_block_s_own_expiry_scan() {
        // The geometry that failed live (anchor 99, test shard): the old rule
        // gave 49, and block #98's expiry scan read down to #47.
        assert_eq!(lfs_min_block_number(99, 50, 15, 10), 24);
        // Node defaults: 100 + 10 of parent reach, then 50 of expiry below it.
        assert_eq!(lfs_min_block_number(200, 50, 100, 10), 40);
        // No buffer -> pure max_parent_depth plus the lifespan.
        assert_eq!(lfs_min_block_number(300, 50, 200, 0), 50);
    }

    /// The state window and the block window are not the same window.
    ///
    /// BLOCKS are needed as deep as a legal block's own expiry scan reads. STATE
    /// is needed only as deep as a block's PARENTS may legally sit: nothing
    /// below that is ever executed, because the parent-depth check rejects any
    /// block naming it. Syncing state to the block depth asks peers for history
    /// they may no longer serve, and makes the joiner replay hundreds of blocks
    /// it will never merge on — a restore that took 271 blocks where 90 were
    /// reachable, and stalled on the first root the peers had dropped.
    #[test]
    fn the_state_window_stops_at_the_parent_reach() {
        // Anchor 109 on the test-shard geometry: blocks to 34, state to 84.
        assert_eq!(lfs_min_block_number(109, 50, 15, 10), 34);
        assert_eq!(lfs_min_state_block_number(109, 15, 10), 84);
        // Node defaults.
        assert_eq!(lfs_min_state_block_number(200, 100, 10), 90);
        // Genesis clamp.
        assert_eq!(lfs_min_state_block_number(10, 100, 10), 0);
        // No parent-depth check means no finite parent reach, so no finite
        // state window either.
        assert_eq!(lfs_min_state_block_number(200, i32::MAX, 10), 0);
    }

    #[test]
    fn min_block_number_clamps_to_zero_at_genesis() {
        assert_eq!(lfs_min_block_number(10, 50, 100, 10), 0);
        assert_eq!(lfs_min_block_number(10, 5, 100, 10), 0);
    }

    /// The sentinel disables the parent-depth check, so a legal block's parents
    /// can sit at ANY depth and its expiry scan can read below them. No finite
    /// window covers that, and quietly picking one would recreate the bug this
    /// rule exists to close, so the honest bound is genesis.
    #[test]
    fn min_block_number_with_the_depth_check_disabled_reaches_genesis() {
        assert_eq!(lfs_min_block_number(200, 50, i32::MAX, 10), 0);
        assert_eq!(lfs_min_block_number(200, 50, i32::MAX, 0), 0);
    }

    /// Issue #1157: the retention window a reader enforces must be the same
    /// window the sweeper uses. One implementation; the two names are
    /// vocabulary-only.
    #[test]
    fn state_retention_floor_agrees_with_lfs_min_state_block_number() {
        // Representative shard geometries.
        for &(anchor, depth, buffer) in &[
            (109_i64, 15_i32, 10_i32),
            (200, 100, 10),
            (300, 200, 0),
            (10, 100, 10),       // genesis clamp
            (200, i32::MAX, 10), // sentinel: no finite window
            (0, 15, 10),         // genesis anchor
        ] {
            assert_eq!(
                state_retention_floor(anchor, depth, buffer),
                lfs_min_state_block_number(anchor, depth, buffer),
                "state_retention_floor must equal lfs_min_state_block_number at \
                 ({}, {}, {})",
                anchor,
                depth,
                buffer
            );
        }
    }
}

// Integration coverage for the full `compute_forward_horizon_roots`
// reachability calc lives in `casper/tests/util/rspace_history_horizon_test.rs`
// (alongside the rest of the casper-test mod tree) where the test fixtures
// `with_storage` and `create_chain` are available.
