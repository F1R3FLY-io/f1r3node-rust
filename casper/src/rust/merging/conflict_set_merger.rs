// See casper/src/main/scala/coop/rchain/casper/merging/ConflictSetMerger.scala

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use models::rhoapi::ListParWithRandom;
use num_bigint::{BigInt, Sign};
use rholang::rust::interpreter::merging::rholang_merging_logic::RholangMergingLogic;
use rspace_plus_plus::rspace::errors::HistoryError;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::hot_store_trie_action::HotStoreTrieAction;
use rspace_plus_plus::rspace::internal::Datum;
use rspace_plus_plus::rspace::merger::merging_logic::{
    apply_mergeable_value, combine_mergeable_value, compute_rejection_options, MergeType,
    NumberChannelsDiff,
};
use rspace_plus_plus::rspace::merger::state_change::StateChange;
use shared::rust::hashable_set::HashableSet;
use tracing::{debug, info};

pub type Branch<R> = Arc<HashableSet<R>>;

// Utility for timing operations
fn measure_time<T, F: FnOnce() -> T>(f: F) -> (T, Duration) {
    let start = Instant::now();
    let result = f();
    let duration = start.elapsed();
    (result, duration)
}

// Utility to time operations that return Result
fn measure_result_time<T, E, F: FnOnce() -> Result<T, E>>(f: F) -> Result<(T, Duration), E> {
    let start = Instant::now();
    let result = f()?;
    let duration = start.elapsed();
    Ok((result, duration))
}

/// Compare two branches for deterministic ordering.
/// Ordering for branches to ensure deterministic comparison.
fn compare_branches<R: Ord>(a: &HashableSet<R>, b: &HashableSet<R>) -> std::cmp::Ordering {
    // Compare by sorted elements
    let mut a_sorted: Vec<_> = a.0.iter().collect();
    let mut b_sorted: Vec<_> = b.0.iter().collect();
    a_sorted.sort();
    b_sorted.sort();

    if tracing::enabled!(target: "f1r3fly.merge.step", tracing::Level::DEBUG) {
        tracing::debug!(target: "f1r3fly.merge.step", step = "compare_branches.ENTER",
            a_len = a_sorted.len(),
            b_len = b_sorted.len());
    }

    let len_cmp = a_sorted.len().cmp(&b_sorted.len());
    if len_cmp != std::cmp::Ordering::Equal {
        if tracing::enabled!(target: "f1r3fly.merge.step", tracing::Level::DEBUG) {
            tracing::debug!(target: "f1r3fly.merge.step", step = "compare_branches.EXIT",
                ordering = ?len_cmp);
        }
        return len_cmp;
    }

    for (a_item, b_item) in a_sorted.iter().zip(b_sorted.iter()) {
        let cmp = a_item.cmp(b_item);
        if cmp != std::cmp::Ordering::Equal {
            if tracing::enabled!(target: "f1r3fly.merge.step", tracing::Level::DEBUG) {
                tracing::debug!(target: "f1r3fly.merge.step", step = "compare_branches.EXIT",
                    ordering = ?cmp);
            }
            return cmp;
        }
    }

    if tracing::enabled!(target: "f1r3fly.merge.step", tracing::Level::DEBUG) {
        tracing::debug!(target: "f1r3fly.merge.step", step = "compare_branches.EXIT",
            ordering = "Equal");
    }
    std::cmp::Ordering::Equal
}

/// Result of conflict resolution. Callers that need to adjust the rejection
/// set before diffs are applied — for example, to add DAG-descendants of
/// rejected blocks whose diffs would be stale — can do so before invoking
/// `compute_merged_state`.
pub struct ResolvedConflicts<R: Clone + Eq + std::hash::Hash> {
    /// Branches surviving conflict resolution; their diffs will be applied.
    pub to_merge: Vec<HashableSet<R>>,
    /// Rejected items (late set + dependents + optimal rejection).
    pub rejected: HashableSet<R>,
    // Diagnostic counters used in the summary log.
    pub late_set_size: usize,
    pub actual_set_size: usize,
    pub branches_count: usize,
    pub rejected_as_dependents_count: usize,
    pub optimal_rejection_count: usize,
    pub conflict_map_conflicts_count: usize,
    pub rejection_options_count: usize,
    // Timings.
    pub branches_time: Duration,
    pub conflicts_map_time: Duration,
    pub rejection_options_time: Duration,
}

pub fn split_late_dependents<R: Clone + Eq + std::hash::Hash>(
    actual_set: &HashSet<R>,
    late_set: &HashSet<R>,
    depends: &impl Fn(&R, &R) -> bool,
) -> (HashableSet<R>, HashableSet<R>) {
    let mut rejected = HashableSet(HashSet::new());
    let mut to_merge = HashableSet(HashSet::new());
    for item in actual_set {
        if late_set.iter().any(|late_item| depends(item, late_item)) {
            rejected.0.insert(item.clone());
        } else {
            to_merge.0.insert(item.clone());
        }
    }
    (rejected, to_merge)
}

/// Conflict detection and optimal rejection selection. Returns the set of
/// chains to merge along with those rejected. Callers can adjust the result
/// before calling `compute_merged_state`.
///
/// `conflicts` is fallible: a `MergeType` mismatch (or any other invariant
/// violation surfaced by event-log combination) is propagated as a hard error
/// so the merge is rejected rather than silently absorbed.
pub fn resolve_conflicts<R: Clone + Eq + std::hash::Hash + PartialOrd + Ord>(
    actual_seq: Vec<R>,
    late_seq: Vec<R>,
    depends: &impl Fn(&R, &R) -> bool,
    cost: &impl Fn(&R) -> u64,
    // Prior on-DAG rejections per item (issue #294). Rejection-option
    // selection minimizes this BEFORE cost: a chain that already lost
    // merges must not keep losing on the same content-deterministic
    // criteria, or it starves to expiry. Zero everywhere reproduces the
    // pure cost-optimal selection.
    prior_losses: &impl Fn(&R) -> u64,
    mergeable_channels: &impl Fn(&R) -> NumberChannelsDiff,
    get_data: &impl Fn(Blake2b256Hash) -> Result<Vec<Datum<ListParWithRandom>>, HistoryError>,
    // Splits a set of items into branches whose elements are mutually
    // dependent. Returned branches must partition the input — every item
    // appears in exactly one branch.
    compute_branches: &impl Fn(&HashableSet<R>) -> HashableSet<Branch<R>>,
    // Builds the conflict map between branches. Must include every branch
    // as a key — branches with no conflicts get an empty value set — so
    // `compute_rejection_options` downstream sees the full key space.
    compute_conflict_map: &impl Fn(
        &HashableSet<Branch<R>>,
    )
        -> Result<HashMap<Branch<R>, HashableSet<Branch<R>>>, HistoryError>,
    // Chains whose effects are ALREADY in the state of the block being built
    // on — its main parent's committed state. A merge may never adjudicate
    // them away: dropping content the main parent already holds makes the
    // block's state fail to contain its own spine ancestor's, which is exactly
    // how a finalized candidate ends up with no live state holding it. Empty
    // means "nothing pinned" and the selection is unconstrained.
    pinned: &HashSet<R>,
    rejection_search: RejectionSearch,
) -> Result<ResolvedConflicts<R>, HistoryError> {
    tracing::debug!(target: "f1r3fly.merge.step", step = "resolve_conflicts.ENTER",
        n_actual = actual_seq.len(), n_late = late_seq.len());
    // Convert to Sets for set operations, but use Vec for ordered iteration
    let actual_set: HashSet<R> = actual_seq.iter().cloned().collect();
    let late_set: HashSet<R> = late_seq.iter().cloned().collect();

    // Split the actual_set into branches without cross dependencies
    let (rejected_as_dependents, merge_set) =
        split_late_dependents(&actual_set, &late_set, depends);

    // Group items in merge_set into branches whose elements are mutually
    // dependent.
    let (branches, branches_time) = measure_time(|| compute_branches(&merge_set));
    metrics::histogram!(
        crate::rust::metrics_constants::DAG_MERGE_BRANCHES_TIME_METRIC,
        "source" => crate::rust::metrics_constants::MERGING_METRICS_SOURCE
    )
    .record(branches_time.as_secs_f64());
    metrics::histogram!(
        crate::rust::metrics_constants::DAG_MERGE_RELATION_ITEMS_METRIC,
        "source" => crate::rust::metrics_constants::MERGING_METRICS_SOURCE
    )
    .record(merge_set.0.len() as f64);
    metrics::histogram!(
        crate::rust::metrics_constants::DAG_MERGE_RELATION_BRANCHES_METRIC,
        "source" => crate::rust::metrics_constants::MERGING_METRICS_SOURCE
    )
    .record(branches.0.len() as f64);

    tracing::debug!(target: "f1r3fly.merge.step", step = "resolve_conflicts.branches",
        n_branches = branches.0.len(),
        branch_sizes = ?branches.0.iter().map(|b| b.0.len()).collect::<Vec<_>>(),
        rejected_as_dependents = rejected_as_dependents.0.len());

    let branches_set = HashableSet(branches.0.iter().cloned().collect());
    let (conflict_map, conflicts_map_time) =
        measure_result_time(|| compute_conflict_map(&branches_set))?;
    let total_edges: usize = conflict_map.values().map(|s| s.0.len()).sum();
    tracing::debug!(target: "f1r3fly.merge.step", step = "resolve_conflicts.conflict_map",
        n_keys = conflict_map.len(), total_edges = total_edges);
    metrics::histogram!(
        crate::rust::metrics_constants::DAG_MERGE_CONFLICTS_MAP_TIME_METRIC,
        "source" => crate::rust::metrics_constants::MERGING_METRICS_SOURCE
    )
    .record(conflicts_map_time.as_secs_f64());
    metrics::histogram!(
        crate::rust::metrics_constants::DAG_MERGE_CONFLICT_EDGES_METRIC,
        "source" => crate::rust::metrics_constants::MERGING_METRICS_SOURCE
    )
    .record(total_edges as f64);

    // Get base mergeable channel results
    let channel_reads_start = Instant::now();
    // Sort keys for deterministic ordering across instances
    let mut all_channel_keys_set: std::collections::HashSet<Blake2b256Hash> =
        std::collections::HashSet::new();
    for branch in &branches {
        for item in &branch.0 {
            let item_channels = mergeable_channels(item);
            for (channel_hash, _) in item_channels.iter() {
                all_channel_keys_set.insert(channel_hash.clone());
            }
        }
    }
    let mut all_channel_keys: Vec<Blake2b256Hash> = all_channel_keys_set.into_iter().collect();
    // Sort channel keys for deterministic processing order
    all_channel_keys.sort();

    let mut base_mergeable_ch_res = HashMap::new();

    // Use RholangMergingLogic to convert the data reader function
    let get_data_ref = |hash: &Blake2b256Hash| get_data(hash.clone());
    let read_number = RholangMergingLogic::convert_to_read_number(get_data_ref);

    // Read channel numbers from storage in sorted order. `read_number` distinguishes
    // three outcomes: Ok(Some(n)) = numeric value present; Ok(None) = channel doesn't
    // exist (legitimate, start from 0); Err(_) = invariant violation or I/O error
    // (propagate to reject the merge rather than silently substituting 0).
    for channel_hash in &all_channel_keys {
        let value = read_number(channel_hash)?.unwrap_or_default();
        base_mergeable_ch_res.insert(channel_hash.clone(), value);
    }

    metrics::histogram!(
        "dag.merge.channel-reads.time",
        "source" => crate::rust::metrics_constants::MERGING_METRICS_SOURCE
    )
    .record(channel_reads_start.elapsed().as_secs_f64());

    if tracing::enabled!(target: "f1r3fly.merge.step", tracing::Level::DEBUG) {
        let channel_reads: Vec<(String, String)> = all_channel_keys
            .iter()
            .map(|h| {
                (
                    hex::encode(h.clone().bytes()),
                    base_mergeable_ch_res
                        .get(h)
                        .map(|v| v.to_string())
                        .unwrap_or_else(|| "0".to_string()),
                )
            })
            .collect();
        tracing::debug!(target: "f1r3fly.merge.step", step = "resolve_conflicts.base_channels",
            n_channels = all_channel_keys.len(),
            channels = ?channel_reads);
    }

    let rejection_selection_start = Instant::now();
    let (optimal_rejection, rejection_options_count, rejection_options_time) = select_rejection(
        &branches_set,
        &conflict_map,
        &base_mergeable_ch_res,
        mergeable_channels,
        cost,
        prior_losses,
        pinned,
        rejection_search,
    );
    metrics::histogram!(
        crate::rust::metrics_constants::DAG_MERGE_REJECTION_OPTIONS_TIME_METRIC,
        "source" => crate::rust::metrics_constants::MERGING_METRICS_SOURCE
    )
    .record(rejection_options_time.as_secs_f64());
    metrics::histogram!(
        crate::rust::metrics_constants::DAG_MERGE_REJECTION_OPTIONS_METRIC,
        "source" => crate::rust::metrics_constants::MERGING_METRICS_SOURCE
    )
    .record(rejection_options_count as f64);
    metrics::histogram!(
        crate::rust::metrics_constants::DAG_MERGE_REJECTION_SELECTION_TIME_METRIC,
        "source" => crate::rust::metrics_constants::MERGING_METRICS_SOURCE
    )
    .record(rejection_selection_start.elapsed().as_secs_f64());

    if tracing::enabled!(target: "f1r3fly.merge.step", tracing::Level::DEBUG) {
        tracing::debug!(target: "f1r3fly.merge.step", step = "resolve_conflicts.optimal_rejection",
            n_rejected_branches = optimal_rejection.0.len(),
            rejected_branch_sizes = ?optimal_rejection.0.iter().map(|b| b.0.len()).collect::<Vec<_>>());
    }

    // Compute branches to merge (difference of branches and optimal_rejection)
    let to_merge: Vec<HashableSet<R>> = branches
        .into_iter()
        .filter(|branch| {
            // Check if branch is not in optimal_rejection
            !optimal_rejection.0.iter().any(|reject_branch| {
                if branch.0.len() != reject_branch.0.len() {
                    return false;
                }
                branch.0.iter().all(|item| reject_branch.0.contains(item))
            })
        })
        .map(|branch| (*branch).clone())
        .collect();

    if tracing::enabled!(target: "f1r3fly.merge.step", tracing::Level::DEBUG) {
        tracing::debug!(target: "f1r3fly.merge.step", step = "resolve_conflicts.to_merge",
            n_to_merge = to_merge.len(),
            to_merge_sizes = ?to_merge.iter().map(|b| b.0.len()).collect::<Vec<_>>());
    }

    // Flatten the optimal rejection set
    let mut optimal_rejection_flattened = HashableSet(HashSet::new());
    for branch in &optimal_rejection {
        for item in &branch.0 {
            optimal_rejection_flattened.0.insert(item.clone());
        }
    }

    // Combine all rejected items
    let mut rejected = HashableSet(HashSet::new());
    for item in &late_set {
        rejected.0.insert(item.clone());
    }
    for item in &rejected_as_dependents {
        rejected.0.insert(item.clone());
    }
    for item in &optimal_rejection_flattened {
        rejected.0.insert(item.clone());
    }

    tracing::debug!(target: "f1r3fly.merge.step", step = "resolve_conflicts.rejected_composition",
        late = late_set.len(),
        rejected_as_dependents = rejected_as_dependents.0.len(),
        optimal_rejection_flattened = optimal_rejection_flattened.0.len(),
        total_rejected = rejected.0.len());

    // Detailed INFO logging for rejection breakdown (always visible)
    let conflict_map_conflicts_count = conflict_map.iter().filter(|(_, v)| !v.0.is_empty()).count();
    info!(
        "ConflictSetMerger rejection breakdown: lateSet={}, rejectedAsDependents={}, \
        optimalRejection={}, total rejected={}, branches={}, toMerge={}, \
        conflictMap entries with conflicts={}, rejectionOptions={}, rejectionOptionsWithOverflow={}",
        late_set.len(),
        rejected_as_dependents.0.len(),
        optimal_rejection_flattened.0.len(),
        rejected.0.len(),
        branches_set.0.len(),
        to_merge.len(),
        conflict_map_conflicts_count,
        rejection_options_count,
        1  // rejectionOptionsWithOverflow.size - approximation
    );

    tracing::debug!(target: "f1r3fly.merge.step", step = "resolve_conflicts.EXIT",
        n_to_merge = to_merge.len(),
        n_rejected = rejected.0.len(),
        n_branches = branches_set.0.len());

    Ok(ResolvedConflicts {
        to_merge,
        rejected,
        late_set_size: late_set.len(),
        actual_set_size: actual_set.len(),
        branches_count: branches_set.0.len(),
        rejected_as_dependents_count: rejected_as_dependents.0.len(),
        optimal_rejection_count: optimal_rejection.0.len(),
        conflict_map_conflicts_count,
        rejection_options_count,
        branches_time,
        conflicts_map_time,
        rejection_options_time,
    })
}

/// Finding-A runtime guard (docs/casper/theory/merge-algebra/merge-algebra-verification.md §6).
/// The shipped merge operator `ChannelChange::combine` (max-union) is
/// non-associative, yet the merged root is node-identical because survivors are
/// folded in canonical sorted order AND no order-dependent survivor pair reaches
/// apply. This accumulator enforces that second premise at runtime. Survivors are
/// grouped by source: every chain of one block carries that block's whole
/// pre→post diff for each channel it touches, so sibling chains of one block repeat
/// the SAME contribution and the idempotent max-union counts it once, exactly as the
/// block executed it. On a NON-mergeable channel the guard trips iff some datum is
/// contributed to `added` (or `removed`) by >= 2 DISTINCT sources — the precondition
/// under which the max-union fold differs from the order-independent sum-union fold
/// over sources (`ChannelNetting.v` `combine_max_eq_combine_sum_under_no_dup`) — or
/// by >= 2 sibling survivors of one source while another survivor contributes it to
/// the opposite side, where the fold result depends on the association. It reads
/// only the survivor set and changes no post-state; a trip means the invariant the
/// proofs assume was violated (e.g. a conflict-check regression let such a pair
/// through).
struct OrderDependenceGuard<S> {
    added: HashMap<Blake2b256Hash, HashMap<Vec<u8>, Contributors<S>>>,
    removed: HashMap<Blake2b256Hash, HashMap<Vec<u8>, Contributors<S>>>,
}

struct Contributors<S> {
    survivors: u32,
    sources: HashSet<S>,
}

impl<S> Default for OrderDependenceGuard<S> {
    fn default() -> Self {
        Self {
            added: HashMap::new(),
            removed: HashMap::new(),
        }
    }
}

impl<S: Clone + Eq + std::hash::Hash> OrderDependenceGuard<S> {
    /// Record one survivor's per-channel datum contributions. Distinct datums per
    /// channel per survivor are counted once — within-survivor multiplicity is
    /// irrelevant to the CROSS-survivor order dependence this detects.
    fn observe(&mut self, source: &S, changes: &StateChange) {
        for entry in changes.datums_changes.iter() {
            let channel = entry.key();
            let change = entry.value();
            for (side, datums) in [
                (&mut self.added, &change.added),
                (&mut self.removed, &change.removed),
            ] {
                let per_channel = side.entry(channel.clone()).or_default();
                for datum in datums.iter().collect::<HashSet<_>>() {
                    let contributors =
                        per_channel
                            .entry(datum.clone())
                            .or_insert_with(|| Contributors {
                                survivors: 0,
                                sources: HashSet::new(),
                            });
                    contributors.survivors += 1;
                    contributors.sources.insert(source.clone());
                }
            }
        }
    }

    /// The lowest (by hash bytes, so node-identically) NON-mergeable channel on
    /// which the fold is order-dependent, or `None` when it is genuinely
    /// order-independent. Mergeable / number channels are skipped: they merge
    /// through the commutative-group `combine_mergeable_value`, not max-union, so
    /// multiple producers are safe.
    fn first_offender(&self, mergeable_keys: &HashSet<Blake2b256Hash>) -> Option<Blake2b256Hash> {
        let offends =
            |channel: &Blake2b256Hash,
             datums: &HashMap<Vec<u8>, Contributors<S>>,
             opposite: &HashMap<Blake2b256Hash, HashMap<Vec<u8>, Contributors<S>>>| {
                datums.iter().any(|(datum, contributors)| {
                    contributors.sources.len() >= 2
                        || (contributors.survivors >= 2
                            && opposite
                                .get(channel)
                                .is_some_and(|other| other.contains_key(datum)))
                })
            };
        self.added
            .iter()
            .map(|(channel, datums)| (channel, datums, &self.removed))
            .chain(
                self.removed
                    .iter()
                    .map(|(channel, datums)| (channel, datums, &self.added)),
            )
            .filter(|(channel, datums, opposite)| {
                !mergeable_keys.contains(*channel) && offends(channel, datums, opposite)
            })
            .map(|(channel, _, _)| channel.clone())
            .min_by(|a, b| a.0.cmp(&b.0))
    }
}

/// Combine the surviving chains' diffs into trie actions and apply them to
/// the merged base state. Reads `resolved.to_merge` and returns the new state
/// root; `resolved.rejected` is not read or modified. `source_of` names the
/// state transition an item's diff was computed over (items of one source share
/// that transition's diff); it feeds only the Finding-A guard.
pub fn compute_merged_state<R, S, C, P, A, K>(
    resolved: &ResolvedConflicts<R>,
    state_changes: &impl Fn(&R) -> Result<StateChange, HistoryError>,
    source_of: &impl Fn(&R) -> S,
    mergeable_channels: &impl Fn(&R) -> NumberChannelsDiff,
    compute_trie_actions: &impl Fn(
        StateChange,
        NumberChannelsDiff,
    ) -> Result<Vec<HotStoreTrieAction<C, P, A, K>>, HistoryError>,
    apply_trie_actions: &impl Fn(
        Vec<HotStoreTrieAction<C, P, A, K>>,
    ) -> Result<Blake2b256Hash, HistoryError>,
) -> Result<Blake2b256Hash, HistoryError>
where
    R: Clone + Eq + std::hash::Hash + PartialOrd + Ord,
    S: Clone + Eq + std::hash::Hash,
    C: Clone,
    P: Clone,
    A: Clone,
    K: Clone,
{
    tracing::debug!(target: "f1r3fly.merge.step", step = "compute_merged_state.ENTER",
        n_to_merge = resolved.to_merge.len(),
        n_total_items = resolved.to_merge.iter().map(|b| b.0.len()).sum::<usize>());

    // Sort toMerge for deterministic processing order
    let mut to_merge_sorted: Vec<&HashableSet<R>> = resolved.to_merge.iter().collect();
    to_merge_sorted.sort_by(|a, b| compare_branches(a, b));

    // Flatten and sort items within each branch
    let mut to_merge_items: Vec<&R> = Vec::new();
    for branch in to_merge_sorted {
        let mut branch_items: Vec<_> = branch.0.iter().collect();
        branch_items.sort();
        to_merge_items.extend(branch_items);
    }

    tracing::debug!(target: "f1r3fly.merge.step", step = "compute_merged_state.items_sorted",
        n_items = to_merge_items.len());

    // Combine state changes from all items to be merged with timing
    let mut order_guard = OrderDependenceGuard::default();
    let (all_changes, combine_all_changes_time) =
        measure_result_time(|| -> Result<StateChange, HistoryError> {
            let mut combined = StateChange::empty();
            for (idx, item) in to_merge_items.iter().enumerate() {
                let item_changes = state_changes(item)?;
                if tracing::enabled!(target: "f1r3fly.merge.step", tracing::Level::DEBUG) {
                    for entry in item_changes.datums_changes.iter() {
                        let ch = entry.key();
                        let change = entry.value();
                        let removed_bytes: usize = change.removed.iter().map(|d| d.len()).sum();
                        let added_bytes: usize = change.added.iter().map(|d| d.len()).sum();
                        tracing::debug!(target: "f1r3fly.merge.step",
                            step = "compute_merged_state.item_datums",
                            item_idx = idx,
                            channel = %hex::encode(ch.clone().bytes()),
                            removed = change.removed.len(),
                            removed_bytes = removed_bytes,
                            added = change.added.len(),
                            added_bytes = added_bytes);
                    }
                    tracing::debug!(target: "f1r3fly.merge.step",
                        step = "compute_merged_state.item_summary",
                        item_idx = idx,
                        datums = item_changes.datums_changes.len(),
                        conts = item_changes.cont_changes.len(),
                        joins = item_changes.consume_channels_to_join_serialized_map.len());
                }
                // Finding-A guard: record this survivor's datum contributions
                // before `combine` consumes it (detection only, post-state unchanged).
                order_guard.observe(&source_of(item), &item_changes);
                combined = combined.combine(item_changes);
                if tracing::enabled!(target: "f1r3fly.merge.step", tracing::Level::DEBUG) {
                    for entry in combined.datums_changes.iter() {
                        let ch = entry.key();
                        let change = entry.value();
                        let removed_bytes: usize = change.removed.iter().map(|d| d.len()).sum();
                        let added_bytes: usize = change.added.iter().map(|d| d.len()).sum();
                        tracing::debug!(target: "f1r3fly.merge.step",
                            step = "compute_merged_state.combined_running",
                            after_item_idx = idx,
                            channel = %hex::encode(ch.clone().bytes()),
                            removed = change.removed.len(),
                            removed_bytes = removed_bytes,
                            added = change.added.len(),
                            added_bytes = added_bytes);
                    }
                }
            }
            Ok(combined)
        })?;

    metrics::histogram!(
        "dag.merge.combine-changes.time",
        "source" => crate::rust::metrics_constants::MERGING_METRICS_SOURCE
    )
    .record(combine_all_changes_time.as_secs_f64());

    let combined_datums_count = all_changes.datums_changes.len();
    let combined_conts_count = all_changes.cont_changes.len();
    let combined_joins_count = all_changes.consume_channels_to_join_serialized_map.len();

    tracing::debug!(target: "f1r3fly.merge.step", step = "compute_merged_state.combined_total",
        datums = combined_datums_count,
        conts = combined_conts_count,
        joins = combined_joins_count);

    // Combine all mergeable channels (in sorted order). Per-channel `MergeType`
    // determines how diffs combine: integer-add uses exact BigInt addition, and a
    // result outside the INTEGER_ADD_BITS bound is an error rather than a wrap;
    // bitmask-OR uses bitwise OR. Branches must agree on merge_type for a given
    // channel; disagreement yields a tagged error so callers reject the merge
    // rather than crashing the validator.
    let mut all_mergeable_channels = NumberChannelsDiff::new();
    for item in &to_merge_items {
        let item_channels = mergeable_channels(item);
        for (key, value) in item_channels.iter() {
            let (incoming_diff, incoming_mt) = (&value.0, value.1);
            match all_mergeable_channels.get_mut(key) {
                Some(existing) => {
                    if existing.1 != incoming_mt {
                        return Err(HistoryError::MergeError(format!(
                            "MergeType mismatch on channel {:?}: {:?} vs {:?}",
                            key, existing.1, incoming_mt,
                        )));
                    }
                    existing.0 =
                        match combine_mergeable_value(&existing.0, incoming_diff, incoming_mt) {
                            Some(v) => v,
                            // Survivors already passed the per-branch overflow gate, so
                            // this should be unreachable; error rather than write a
                            // wrapped value if it ever is.
                            None => {
                                return Err(HistoryError::MergeError(format!(
                                    "IntegerAdd overflow combining mergeable channel {:?}",
                                    key,
                                )))
                            }
                        };
                }
                None => {
                    all_mergeable_channels
                        .insert(key.clone(), (incoming_diff.clone(), incoming_mt));
                }
            }
        }
    }

    if tracing::enabled!(target: "f1r3fly.merge.step", tracing::Level::DEBUG) {
        let merged_channels: Vec<(String, String)> = all_mergeable_channels
            .iter()
            .map(|(k, v)| (hex::encode(k.clone().bytes()), v.0.to_string()))
            .collect();
        tracing::debug!(target: "f1r3fly.merge.step", step = "compute_merged_state.mergeable_channels",
            n_channels = all_mergeable_channels.len(),
            channels = ?merged_channels);
    }

    // Finding-A guard check (merge-algebra-verification.md §6): trip iff an
    // order-dependent survivor pair reached apply — a datum contributed by >= 2
    // distinct survivors on the same NON-mergeable channel, the precondition under
    // which the non-associative max-union fold differs from the order-independent
    // sum-union fold. Mergeable/number channels merge via the commutative-group
    // operator and are excluded. Detection only: post-state, trie actions, and the
    // merged root are byte-identical whether or not this fires (ChannelNetting.v §5
    // + `combine_max_eq_combine_sum_under_no_dup`).
    let mergeable_keys: HashSet<Blake2b256Hash> = all_mergeable_channels.keys().cloned().collect();
    if let Some(channel) = order_guard.first_offender(&mergeable_keys) {
        tracing::error!(target: "f1r3fly.merge.step",
            step = "apply.order_dependent_survivor_pair",
            channel = %hex::encode(channel.bytes()),
            "order-dependent survivor pair reached apply; merged post-state may be \
             association-dependent (Finding-A guard, non-fatal)");
        metrics::counter!(
            "dag.merge.order-dependent-survivor-pair",
            "source" => crate::rust::metrics_constants::MERGING_METRICS_SOURCE
        )
        .increment(1);
    }

    tracing::debug!(target: "f1r3fly.merge.step", step = "compute_merged_state.compute_trie_actions.ENTER",
        datums = combined_datums_count,
        conts = combined_conts_count,
        joins = combined_joins_count,
        n_mergeable_channels = all_mergeable_channels.len());

    // Compute and apply trie actions with timing
    let (trie_actions, compute_actions_time) =
        measure_result_time(|| compute_trie_actions(all_changes, all_mergeable_channels.clone()))?;
    metrics::histogram!(
        crate::rust::metrics_constants::DAG_MERGE_COMPUTE_TRIE_ACTIONS_TIME_METRIC,
        "source" => crate::rust::metrics_constants::MERGING_METRICS_SOURCE
    )
    .record(compute_actions_time.as_secs_f64());
    metrics::histogram!(
        crate::rust::metrics_constants::DAG_MERGE_STATE_APPLICATION_ACTIONS_METRIC,
        "source" => crate::rust::metrics_constants::MERGING_METRICS_SOURCE
    )
    .record(trie_actions.len() as f64);

    tracing::debug!(target: "f1r3fly.merge.step", step = "compute_merged_state.compute_trie_actions.EXIT",
        n_trie_actions = trie_actions.len(),
        elapsed = ?compute_actions_time);

    let (new_state, apply_actions_time) =
        measure_result_time(|| apply_trie_actions(trie_actions.clone()))?;
    metrics::histogram!(
        crate::rust::metrics_constants::DAG_MERGE_APPLY_TRIE_ACTIONS_TIME_METRIC,
        "source" => crate::rust::metrics_constants::MERGING_METRICS_SOURCE
    )
    .record(apply_actions_time.as_secs_f64());

    tracing::debug!(target: "f1r3fly.merge.step", step = "compute_merged_state.apply_trie_actions.EXIT",
        new_state = %hex::encode(new_state.clone().bytes()),
        elapsed = ?apply_actions_time);

    // Prepare log message
    let log_str = format!(
        "Merging done: late set size {}; actual set size {}; computed branches ({}) in {:?}; \
        conflicts map in {:?}; rejection options ({}) in {:?}; optimal rejection set size {}; \
        rejected as late dependency {}; changes combined (datums={}, conts={}, joins={}) in {:?}; \
        trie actions ({}) in {:?}; actions applied in {:?}",
        resolved.late_set_size,
        resolved.actual_set_size,
        resolved.branches_count,
        resolved.branches_time,
        resolved.conflicts_map_time,
        resolved.rejection_options_count,
        resolved.rejection_options_time,
        resolved.optimal_rejection_count,
        resolved.rejected_as_dependents_count,
        combined_datums_count,
        combined_conts_count,
        combined_joins_count,
        combine_all_changes_time,
        trie_actions.len(),
        compute_actions_time,
        apply_actions_time
    );

    debug!("{}", log_str);

    tracing::debug!(target: "f1r3fly.merge.step", step = "compute_merged_state.EXIT",
        new_state = %hex::encode(new_state.clone().bytes()),
        n_trie_actions = trie_actions.len());

    Ok(new_state)
}

/// R is a type for minimal rejection unit.
/// IMPORTANT: actual_seq and late_seq must be passed in sorted order to ensure
/// deterministic processing across all validators.
///
/// Convenience wrapper that runs `resolve_conflicts` followed by
/// `compute_merged_state`. Callers that need to inspect or adjust the rejection
/// set between the two steps should call them directly instead.
pub fn merge<
    R: Clone + Eq + std::hash::Hash + PartialOrd + Ord,
    C: Clone,
    P: Clone,
    A: Clone,
    K: Clone,
>(
    actual_seq: Vec<R>,
    late_seq: Vec<R>,
    depends: impl Fn(&R, &R) -> bool,
    cost: impl Fn(&R) -> u64,
    state_changes: impl Fn(&R) -> Result<StateChange, HistoryError>,
    mergeable_channels: impl Fn(&R) -> NumberChannelsDiff,
    compute_trie_actions: impl Fn(
        StateChange,
        NumberChannelsDiff,
    ) -> Result<Vec<HotStoreTrieAction<C, P, A, K>>, HistoryError>,
    apply_trie_actions: impl Fn(
        Vec<HotStoreTrieAction<C, P, A, K>>,
    ) -> Result<Blake2b256Hash, HistoryError>,
    get_data: impl Fn(Blake2b256Hash) -> Result<Vec<Datum<ListParWithRandom>>, HistoryError>,
    compute_branches: impl Fn(&HashableSet<R>) -> HashableSet<Branch<R>>,
    compute_conflict_map: impl Fn(
        &HashableSet<Branch<R>>,
    )
        -> Result<HashMap<Branch<R>, HashableSet<Branch<R>>>, HistoryError>,
) -> Result<(Blake2b256Hash, HashableSet<R>), HistoryError> {
    tracing::debug!(target: "f1r3fly.merge.step", step = "merge.ENTER",
        n_actual = actual_seq.len(),
        n_late = late_seq.len());

    let resolved = resolve_conflicts(
        actual_seq,
        late_seq,
        &depends,
        &cost,
        // This wrapper merges a bare chain set with no block context, so no
        // prior-loss records exist to consult.
        &|_| 0,
        &mergeable_channels,
        &get_data,
        &compute_branches,
        &compute_conflict_map,
        // This wrapper merges a bare chain set with no block context, so
        // nothing is pinned.
        &HashSet::new(),
        RejectionSearch::EXHAUSTIVE,
    )?;
    let new_state = compute_merged_state(
        &resolved,
        &state_changes,
        &|item: &R| item.clone(),
        &mergeable_channels,
        &compute_trie_actions,
        &apply_trie_actions,
    )?;

    tracing::debug!(target: "f1r3fly.merge.step", step = "merge.EXIT",
        new_state = %hex::encode(new_state.clone().bytes()),
        n_rejected = resolved.rejected.0.len());

    Ok((new_state, resolved.rejected))
}

/// Prior-loss profile of a set of rejected items: `(max, sum)`. The max is
/// the chain-level rule ratified for phase 1 (a dependency chain carries its
/// highest member count) lifted to the branch; the sum breaks max ties.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct LossProfile {
    pub max: u64,
    pub sum: u64,
}

impl LossProfile {
    fn fold(self, other: LossProfile) -> LossProfile {
        LossProfile {
            max: self.max.max(other.max),
            sum: self.sum.saturating_add(other.sum),
        }
    }
}

fn branch_losses<R>(branch: &Branch<R>, prior_losses: &impl Fn(&R) -> u64) -> LossProfile {
    branch.0.iter().fold(LossProfile::default(), |acc, item| {
        let losses = prior_losses(item);
        acc.fold(LossProfile {
            max: losses,
            sum: losses,
        })
    })
}

fn prefer_pinned_disjoint<R: Clone + Eq + std::hash::Hash + Ord>(
    rejection_options_with_overflow: HashableSet<HashableSet<Branch<R>>>,
    pinned: &HashSet<R>,
) -> HashableSet<HashableSet<Branch<R>>> {
    let rejection_options_with_overflow = if pinned.is_empty() {
        rejection_options_with_overflow
    } else {
        let admissible: HashSet<HashableSet<Branch<R>>> = rejection_options_with_overflow
            .0
            .iter()
            .filter(|option| {
                !option
                    .0
                    .iter()
                    .any(|branch| branch.0.iter().any(|item| pinned.contains(item)))
            })
            .cloned()
            .collect();
        if admissible.is_empty() && !rejection_options_with_overflow.0.is_empty() {
            tracing::error!(
                target: "f1r3fly.merge.incoherence",
                n_pinned = pinned.len(),
                n_options = rejection_options_with_overflow.0.len(),
                "no rejection option preserves every main-parent chain; falling back \
                 to cost-optimal selection. Re-applying the main parent's chains from \
                 the floor made them conflict with each other"
            );
            rejection_options_with_overflow
        } else {
            HashableSet(admissible)
        }
    };
    rejection_options_with_overflow
}

fn rejection_candidates<R: Clone + Eq + std::hash::Hash + Ord>(
    branches: &HashableSet<Branch<R>>,
    conflict_map: &HashMap<Branch<R>, HashableSet<Branch<R>>>,
    base: &HashMap<Blake2b256Hash, BigInt>,
    mergeable_channels: &impl Fn(&R) -> NumberChannelsDiff,
) -> (HashableSet<HashableSet<Branch<R>>>, usize, Duration) {
    let (options, time) = measure_time(|| compute_rejection_options(conflict_map));
    let n_options = options.0.len();
    let with_overflow =
        get_merged_result_rejection(branches, &options, base.clone(), mergeable_channels);
    (with_overflow, n_options, time)
}

#[cfg(test)]
fn select_rejection_exhaustive<R: Clone + Eq + std::hash::Hash + Ord>(
    branches: &HashableSet<Branch<R>>,
    conflict_map: &HashMap<Branch<R>, HashableSet<Branch<R>>>,
    base: &HashMap<Blake2b256Hash, BigInt>,
    mergeable_channels: &impl Fn(&R) -> NumberChannelsDiff,
    cost: &impl Fn(&R) -> u64,
    prior_losses: &impl Fn(&R) -> u64,
    pinned: &HashSet<R>,
) -> (HashableSet<Branch<R>>, usize, Duration) {
    let (options, n_options, time) =
        rejection_candidates(branches, conflict_map, base, mergeable_channels);
    let optimal = get_optimal_rejection(
        prefer_pinned_disjoint(options, pinned),
        |branch| branch.0.iter().map(|item| cost(item)).sum(),
        |branch| branch_losses(branch, prior_losses),
    );
    (optimal, n_options, time)
}

fn find_root(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

fn union_roots(parent: &mut [usize], a: usize, b: usize) {
    let (ra, rb) = (find_root(parent, a), find_root(parent, b));
    if ra != rb {
        parent[ra] = rb;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RejectionSearch {
    pub group_branch_cap: Option<usize>,
}

impl RejectionSearch {
    pub const EXHAUSTIVE: Self = Self {
        group_branch_cap: None,
    };
    pub const DEFAULT_GROUP_BRANCH_CAP: usize =
        crate::rust::casper::REJECTION_SEARCH_GROUP_BRANCH_CAP_DEFAULT;

    pub fn for_block(
        block_number: i64,
        capped_from_height: Option<i64>,
        group_branch_cap: usize,
    ) -> Self {
        match capped_from_height {
            Some(height) if block_number >= height => Self {
                group_branch_cap: Some(group_branch_cap),
            },
            _ => Self::EXHAUSTIVE,
        }
    }
}

/// Keeps branches in priority order — pinned first, then the highest prior
/// losses, then the highest cost — skipping any that conflicts with one
/// already kept, and rejects the rest.
fn greedy_rejection<R: Clone + Eq + std::hash::Hash + Ord>(
    group_branches: &[&Branch<R>],
    conflict_map: &HashMap<Branch<R>, HashableSet<Branch<R>>>,
    cost: &impl Fn(&R) -> u64,
    prior_losses: &impl Fn(&R) -> u64,
    pinned: &HashSet<R>,
) -> HashableSet<Branch<R>> {
    let mut order: Vec<(bool, LossProfile, u64, &Branch<R>)> = group_branches
        .iter()
        .map(|branch| {
            let holds_pinned = branch.0.iter().any(|item| pinned.contains(item));
            let losses = branch_losses(branch, prior_losses);
            let branch_cost: u64 = branch.0.iter().map(|item| cost(item)).sum();
            (holds_pinned, losses, branch_cost, *branch)
        })
        .collect();
    order.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.max.cmp(&a.1.max))
            .then_with(|| b.1.sum.cmp(&a.1.sum))
            .then_with(|| b.2.cmp(&a.2))
            .then_with(|| compare_branches(a.3, b.3))
    });
    let conflicts = |a: &Branch<R>, b: &Branch<R>| {
        conflict_map.get(a).is_some_and(|set| set.0.contains(b))
            || conflict_map.get(b).is_some_and(|set| set.0.contains(a))
    };
    let mut kept: Vec<&Branch<R>> = Vec::new();
    let mut rejected = HashSet::new();
    for (_, _, _, branch) in order {
        if kept.iter().any(|keeper| conflicts(keeper, branch)) {
            rejected.insert(branch.clone());
        } else {
            kept.push(branch);
        }
    }
    HashableSet(rejected)
}

/// IntegerAdd cells on which the overdraw fold can reject a branch, judged on
/// each branch's net diff: a cell some branch takes value from, and a cell the
/// branches' combined credits could carry past the IntegerAdd bound. Only these
/// couple branches: on any other cell every subset of the branches applies.
fn coupling_cells<R>(
    nodes: &[&Branch<R>],
    mergeable_channels: &impl Fn(&R) -> NumberChannelsDiff,
    base: &HashMap<Blake2b256Hash, BigInt>,
) -> HashSet<Blake2b256Hash> {
    let mut coupling = HashSet::new();
    let mut credits: HashMap<Blake2b256Hash, BigInt> = HashMap::new();
    for branch in nodes {
        let mut net: HashMap<Blake2b256Hash, BigInt> = HashMap::new();
        for item in &branch.0 {
            for (channel, (diff, merge_type)) in mergeable_channels(item) {
                if merge_type == MergeType::IntegerAdd {
                    *net.entry(channel).or_default() += diff;
                }
            }
        }
        for (channel, diff) in net {
            match diff.sign() {
                Sign::Minus => {
                    coupling.insert(channel);
                }
                Sign::Plus => *credits.entry(channel).or_default() += diff,
                Sign::NoSign => {}
            }
        }
    }
    for (channel, total) in credits {
        // A cell the base does not hold starts from 0, as in the fold.
        let start = base.get(&channel).cloned().unwrap_or_default();
        if apply_mergeable_value(&start, &total, MergeType::IntegerAdd).is_none() {
            coupling.insert(channel);
        }
    }
    coupling
}

#[allow(clippy::too_many_arguments)]
fn select_rejection<R: Clone + Eq + std::hash::Hash + Ord>(
    branches: &HashableSet<Branch<R>>,
    conflict_map: &HashMap<Branch<R>, HashableSet<Branch<R>>>,
    base: &HashMap<Blake2b256Hash, BigInt>,
    mergeable_channels: &impl Fn(&R) -> NumberChannelsDiff,
    cost: &impl Fn(&R) -> u64,
    prior_losses: &impl Fn(&R) -> u64,
    pinned: &HashSet<R>,
    rejection_search: RejectionSearch,
) -> (HashableSet<Branch<R>>, usize, Duration) {
    let nodes: Vec<&Branch<R>> = branches.0.iter().collect();
    let index: HashMap<&Branch<R>, usize> = nodes
        .iter()
        .enumerate()
        .map(|(i, branch)| (*branch, i))
        .collect();
    let mut parent: Vec<usize> = (0..nodes.len()).collect();

    for (key, conflicts) in conflict_map {
        for other in &conflicts.0 {
            if let (Some(&a), Some(&b)) = (index.get(key), index.get(other)) {
                union_roots(&mut parent, a, b);
            }
        }
    }
    let coupling = coupling_cells(&nodes, mergeable_channels, base);
    let mut channel_owner: HashMap<Blake2b256Hash, usize> = HashMap::new();
    for (i, branch) in nodes.iter().enumerate() {
        for item in &branch.0 {
            for channel in mergeable_channels(item).into_keys() {
                if !coupling.contains(&channel) {
                    continue;
                }
                match channel_owner.get(&channel) {
                    Some(&j) => union_roots(&mut parent, i, j),
                    None => {
                        channel_owner.insert(channel, i);
                    }
                }
            }
        }
    }

    let mut groups: HashMap<usize, Vec<usize>> = HashMap::new();
    for i in 0..nodes.len() {
        let root = find_root(&mut parent, i);
        groups.entry(root).or_default().push(i);
    }

    let mut n_options = 0;
    let mut enumeration_time = Duration::ZERO;
    let mut group_options = Vec::with_capacity(groups.len());
    for members in groups.values() {
        let group_branches = HashableSet(members.iter().map(|&i| nodes[i].clone()).collect());
        let group_map: HashMap<Branch<R>, HashableSet<Branch<R>>> = members
            .iter()
            .filter_map(|&i| {
                conflict_map
                    .get(nodes[i])
                    .map(|c| (nodes[i].clone(), c.clone()))
            })
            .collect();
        let capped = rejection_search
            .group_branch_cap
            .is_some_and(|cap| members.len() > cap);
        let (options, n, time) = if capped {
            let started = Instant::now();
            let members_branches: Vec<&Branch<R>> = members.iter().map(|&i| nodes[i]).collect();
            let greedy =
                greedy_rejection(&members_branches, &group_map, cost, prior_losses, pinned);
            metrics::counter!(
                crate::rust::metrics_constants::DAG_MERGE_REJECTION_GREEDY_GROUPS_METRIC,
                "source" => crate::rust::metrics_constants::MERGING_METRICS_SOURCE
            )
            .increment(1);
            info!(
                target: "f1r3fly.merge.step",
                step = "select_rejection.greedy_group",
                group_branches = members.len(),
                conflicting_branches = group_map.values().filter(|c| !c.0.is_empty()).count(),
                rejected = greedy.0.len(),
                "conflict group over the exhaustive-search cap resolved greedily"
            );
            let options = get_merged_result_rejection(
                &group_branches,
                &HashableSet(HashSet::from([greedy])),
                base.clone(),
                mergeable_channels,
            );
            (options, 1, started.elapsed())
        } else {
            let (options, n, time) =
                rejection_candidates(&group_branches, &group_map, base, mergeable_channels);
            (prefer_pinned_disjoint(options, pinned), n, time)
        };
        n_options += n;
        enumeration_time += time;
        group_options.push(options);
    }

    let option_max_losses = |option: &HashableSet<Branch<R>>| {
        option
            .0
            .iter()
            .map(|branch| branch_losses(branch, prior_losses).max)
            .max()
            .unwrap_or(0)
    };
    let max_losses = group_options
        .iter()
        .map(|options| options.0.iter().map(option_max_losses).min().unwrap_or(0))
        .max()
        .unwrap_or(0);

    let mut optimal = HashSet::new();
    for options in group_options {
        let within_max = HashableSet(
            options
                .0
                .into_iter()
                .filter(|option| option_max_losses(option) <= max_losses)
                .collect(),
        );
        let best = get_optimal_rejection(
            within_max,
            |branch| branch.0.iter().map(|item| cost(item)).sum(),
            |branch| LossProfile {
                max: 0,
                sum: branch_losses(branch, prior_losses).sum,
            },
        );
        optimal.extend(best.0);
    }
    (HashableSet(optimal), n_options, enumeration_time)
}

/// Compute optimal rejection configuration.
/// Find the optimal rejection set from conflicting branches.
fn get_optimal_rejection<R: Eq + std::hash::Hash + Clone + Ord>(
    options: HashableSet<HashableSet<Branch<R>>>,
    target_f: impl Fn(&Branch<R>) -> u64,
    losses_f: impl Fn(&Branch<R>) -> LossProfile,
) -> HashableSet<Branch<R>> {
    assert!(
        options
            .0
            .iter()
            .map(|b| {
                let mut heads = HashSet::new();
                for branch in &b.0 {
                    if let Some(head) = branch.0.iter().min() {
                        // Use min() for determinism
                        heads.insert(head);
                    }
                }
                heads
            })
            .collect::<Vec<_>>()
            .len()
            == options.0.len(),
        "Same rejection unit is found in two rejection options. Please report this to code maintainer."
    );

    tracing::debug!(target: "f1r3fly.merge.step", step = "get_optimal_rejection.ENTER",
        n_options = options.0.len());

    // Convert to sorted list for deterministic processing. The numeric keys
    // are computed once per option, not once per comparison.
    let mut keyed: Vec<(LossProfile, u64, usize, HashableSet<Branch<R>>)> = options
        .0
        .into_iter()
        .map(|option| {
            // Zeroth criterion (issue #294): prior losses of the rejected set,
            // ascending — reject the set whose HIGHEST-loss member is lowest,
            // then the set with the smaller loss total. A chain that already
            // lost gains priority with every loss, and a coalition of
            // low-loss chains can never outweigh one chain that has lost more
            // than any of them. All-zero counts fall through to the cost
            // criterion unchanged.
            let losses = option.0.iter().fold(LossProfile::default(), |acc, branch| {
                acc.fold(losses_f(branch))
            });
            // First criterion: sum of target function values
            let cost: u64 = option.0.iter().map(|branch| target_f(branch)).sum();
            // Second criterion: total size of branches
            let size: usize = option.0.iter().map(|branch| branch.0.len()).sum();
            (losses, cost, size, option)
        })
        .collect();
    keyed.sort_by(
        |(a_losses, a_cost, a_size, a), (b_losses, b_cost, b_size, b)| {
            let by_keys = (a_losses, a_cost, a_size).cmp(&(b_losses, b_cost, b_size));
            if by_keys != std::cmp::Ordering::Equal {
                return by_keys;
            }

            let mut a_branches: Vec<_> = a.0.iter().collect();
            let mut b_branches: Vec<_> = b.0.iter().collect();
            a_branches.sort_by(|x, y| compare_branches(x, y));
            b_branches.sort_by(|x, y| compare_branches(x, y));

            for (a_branch, b_branch) in a_branches.iter().zip(b_branches.iter()) {
                let ord = compare_branches(a_branch, b_branch);
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
            }
            a_branches.len().cmp(&b_branches.len())
        },
    );

    if tracing::enabled!(target: "f1r3fly.merge.step", tracing::Level::DEBUG) {
        let candidates: Vec<(usize, LossProfile, u64, usize)> = keyed
            .iter()
            .map(|(losses, cost, size, o)| (o.0.len(), *losses, *cost, *size))
            .collect();
        tracing::debug!(target: "f1r3fly.merge.step", step = "get_optimal_rejection.candidates",
            candidates_n_branches_losses_cost_size = ?candidates);
    }

    let chosen = keyed
        .into_iter()
        .next()
        .map(|(_, _, _, option)| option)
        .unwrap_or_else(|| HashableSet(HashSet::new()));

    if tracing::enabled!(target: "f1r3fly.merge.step", tracing::Level::DEBUG) {
        let chosen_cost: u64 = chosen.0.iter().map(|branch| target_f(branch)).sum();
        tracing::debug!(target: "f1r3fly.merge.step", step = "get_optimal_rejection.EXIT",
            n_chosen_branches = chosen.0.len(),
            chosen_cost = chosen_cost,
            chosen_sizes = ?chosen.0.iter().map(|b| b.0.len()).collect::<Vec<_>>());
    }

    chosen
}

/// Calculate merged result for a branch with the origin result map.
/// Calculate the merged result from base and branches.
///
/// Note: the non-negative-result check applies only to `IntegerAdd` channels
/// (vault balances). `BitmaskOr` channels are bitmaps, where any value is
/// representable; we OR the diff into the existing value without overflow
/// concerns.
fn cal_merged_result<R: Clone + Eq + std::hash::Hash>(
    branch: &Branch<R>,
    origin_result: HashMap<Blake2b256Hash, BigInt>,
    mergeable_channels: impl Fn(&R) -> NumberChannelsDiff,
) -> Option<HashMap<Blake2b256Hash, BigInt>> {
    tracing::debug!(target: "f1r3fly.merge.step", step = "cal_merged_result.ENTER",
        n_branch_items = branch.0.len(),
        n_origin_channels = origin_result.len());

    // Combine all channel diffs from the branch using per-channel merge strategy.
    // IntegerAdd overflow HERE means the branch's per-channel diffs sum out of
    // the INTEGER_ADD_BITS range: reject the branch (fail loudly, return None)
    // rather than carry an out-of-range value to the apply-time gate below (the
    // overflow-launder; see IntegerAdd.v). BitmaskOr never overflows.
    let mut diff = NumberChannelsDiff::new();
    for r in branch.0.iter() {
        for (k, v) in mergeable_channels(r) {
            let (incoming_diff, incoming_mt) = v;
            match diff.get_mut(&k) {
                Some(existing) => {
                    match combine_mergeable_value(&existing.0, &incoming_diff, incoming_mt) {
                        Some(combined) => existing.0 = combined,
                        None => {
                            tracing::debug!(target: "f1r3fly.merge.step",
                                step = "cal_merged_result.COMBINE_OVERFLOW",
                                channel = %hex::encode(k.clone().bytes()),
                                existing = %existing.0,
                                incoming = %incoming_diff);
                            return None;
                        }
                    }
                }
                None => {
                    diff.insert(k, (incoming_diff, incoming_mt));
                }
            }
        }
    }

    if tracing::enabled!(target: "f1r3fly.merge.step", tracing::Level::DEBUG) {
        let diff_channels: Vec<(String, String)> = diff
            .iter()
            .map(|(k, v)| (hex::encode(k.clone().bytes()), v.0.to_string()))
            .collect();
        tracing::debug!(target: "f1r3fly.merge.step", step = "cal_merged_result.diff",
            n_channels = diff.len(),
            channels = ?diff_channels);
    }

    // Start with Some(origin_result) and fold over the diffs
    let out = diff
        .iter()
        .fold(Some(origin_result), |ba_opt, (channel, value)| {
            ba_opt.and_then(|mut ba| {
                let (diff_val, merge_type) = value;
                let current = ba.get(channel).cloned().unwrap_or_default();
                // Vault balance: an overflow of the channel range or a negative result
                // rejects the branch. Bitmaps OR the new bits in and never reject.
                match apply_mergeable_value(&current, diff_val, *merge_type) {
                    Some(result) => {
                        ba.insert(channel.clone(), result);
                        Some(ba)
                    }
                    None => {
                        tracing::debug!(target: "f1r3fly.merge.step",
                            step = "cal_merged_result.REJECT",
                            channel = %hex::encode(channel.clone().bytes()),
                            current = %current,
                            diff = %diff_val,
                            merge_type = ?merge_type);
                        None
                    }
                }
            })
        });

    if tracing::enabled!(target: "f1r3fly.merge.step", tracing::Level::DEBUG) {
        tracing::debug!(target: "f1r3fly.merge.step", step = "cal_merged_result.EXIT",
            accepted = out.is_some(),
            n_result_channels = out.as_ref().map(|m| m.len()).unwrap_or(0));
    }

    out
}

/// Evaluate branches and return the set of branches that should be rejected.
/// Fold over branches and compute rejections.
fn fold_rejection<R: Clone + Eq + std::hash::Hash + Ord>(
    base_balance: HashMap<Blake2b256Hash, BigInt>,
    branches: &HashableSet<Branch<R>>,
    mergeable_channels: impl Fn(&R) -> NumberChannelsDiff,
) -> HashableSet<Branch<R>> {
    tracing::debug!(target: "f1r3fly.merge.step", step = "fold_rejection.ENTER",
        n_branches = branches.0.len(),
        n_base_channels = base_balance.len());

    // Sort branches to ensure deterministic processing order
    let mut sorted_branches: Vec<&Branch<R>> = branches.0.iter().collect();
    sorted_branches.sort_by(|a, b| compare_branches(a, b));

    // Fold branches to find which ones would result in negative or overflow balances
    let (_, rejected) = sorted_branches.iter().fold(
        (base_balance, HashableSet(HashSet::new())),
        |(balances, mut rejected), branch| {
            // Check if the branch can be merged without overflow or negative results
            match cal_merged_result(branch, balances.clone(), &mergeable_channels) {
                Some(new_balances) => {
                    if tracing::enabled!(target: "f1r3fly.merge.step", tracing::Level::DEBUG) {
                        tracing::debug!(target: "f1r3fly.merge.step", step = "fold_rejection.accept",
                            branch_size = branch.0.len());
                    }
                    (new_balances, rejected)
                }
                None => {
                    if tracing::enabled!(target: "f1r3fly.merge.step", tracing::Level::DEBUG) {
                        tracing::debug!(target: "f1r3fly.merge.step", step = "fold_rejection.reject",
                            branch_size = branch.0.len());
                    }
                    // If merge calculation returns None, reject this branch
                    rejected.0.insert((*branch).clone());
                    (balances, rejected)
                }
            }
        },
    );

    tracing::debug!(target: "f1r3fly.merge.step", step = "fold_rejection.EXIT",
        n_rejected = rejected.0.len());

    rejected
}

/// Get merged result rejection options.
/// Get the merged result along with rejected deploys.
fn get_merged_result_rejection<R: Clone + Eq + std::hash::Hash + Ord>(
    branches: &HashableSet<Branch<R>>,
    reject_options: &HashableSet<HashableSet<Branch<R>>>,
    base: HashMap<Blake2b256Hash, BigInt>,
    mergeable_channels: impl Fn(&R) -> NumberChannelsDiff,
) -> HashableSet<HashableSet<Branch<R>>> {
    tracing::debug!(target: "f1r3fly.merge.step", step = "get_merged_result_rejection.ENTER",
        n_branches = branches.0.len(),
        n_reject_options = reject_options.0.len(),
        n_base_channels = base.len());

    let out = if reject_options.0.is_empty() {
        tracing::debug!(target: "f1r3fly.merge.step", step = "get_merged_result_rejection.no_options",
            n_branches = branches.0.len());
        // If no rejection options, fold the branches and return as single option
        let rejected = fold_rejection(base, branches, &mergeable_channels);
        let mut result = HashSet::new();
        result.insert(rejected);
        HashableSet(result)
    } else {
        // For each reject option, compute the difference and fold
        let result: HashSet<HashableSet<Branch<R>>> = reject_options
            .0
            .iter()
            .map(|normal_reject_options| {
                // Find branches that aren't in normal_reject_options
                let diff = HashableSet(
                    branches
                        .0
                        .iter()
                        .filter(|branch| {
                            // Check if branch is not in normal_reject_options
                            !normal_reject_options.0.iter().any(|reject_branch| {
                                if branch.0.len() != reject_branch.0.len() {
                                    return false;
                                }
                                branch.0.iter().all(|item| reject_branch.0.contains(item))
                            })
                        })
                        .cloned()
                        .collect(),
                );

                // Get branches that should be rejected from the diff
                let rejected = fold_rejection(base.clone(), &diff, &mergeable_channels);

                if tracing::enabled!(target: "f1r3fly.merge.step", tracing::Level::DEBUG) {
                    tracing::debug!(target: "f1r3fly.merge.step", step = "get_merged_result_rejection.option",
                        n_in_diff = diff.0.len(),
                        n_extra_rejected = rejected.0.len(),
                        n_normal_reject = normal_reject_options.0.len());
                }

                // Combine rejected with normal_reject_options
                let mut result = HashableSet(normal_reject_options.0.clone());
                for reject in &rejected.0 {
                    result.0.insert(reject.clone());
                }

                result
            })
            .collect();

        HashableSet(result)
    };

    if tracing::enabled!(target: "f1r3fly.merge.step", tracing::Level::DEBUG) {
        tracing::debug!(target: "f1r3fly.merge.step", step = "get_merged_result_rejection.EXIT",
            n_options = out.0.len(),
            option_sizes = ?out.0.iter().map(|o| o.0.len()).collect::<Vec<_>>());
    }

    out
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, HashSet};

    use metrics_util::debugging::{DebugValue, DebuggingRecorder, Snapshotter};
    use rspace_plus_plus::rspace::merger::merging_logic::{MergeType, INTEGER_ADD_BITS};

    use super::*;
    use crate::rust::metrics_constants::{
        DAG_MERGE_APPLY_TRIE_ACTIONS_TIME_METRIC, DAG_MERGE_COMPUTE_TRIE_ACTIONS_TIME_METRIC,
        DAG_MERGE_CONFLICT_EDGES_METRIC, DAG_MERGE_REJECTION_OPTIONS_METRIC,
        DAG_MERGE_REJECTION_SELECTION_TIME_METRIC, DAG_MERGE_RELATION_BRANCHES_METRIC,
        DAG_MERGE_RELATION_ITEMS_METRIC, DAG_MERGE_STATE_APPLICATION_ACTIONS_METRIC,
    };

    #[allow(clippy::mutable_key_type)]
    fn histogram_values(snapshotter: &Snapshotter) -> HashMap<String, Vec<f64>> {
        let mut result: HashMap<String, Vec<f64>> = HashMap::new();
        for (key, (_, _, value)) in snapshotter.snapshot().into_hashmap() {
            if let DebugValue::Histogram(values) = value {
                result
                    .entry(key.key().name().to_string())
                    .or_default()
                    .extend(values.into_iter().map(|value| value.into_inner()));
            }
        }
        result
    }

    fn integer_add_max() -> BigInt { (BigInt::from(1) << INTEGER_ADD_BITS) - 1 }

    fn branch(items: &[i32]) -> Branch<i32> {
        Arc::new(HashableSet(items.iter().copied().collect::<HashSet<i32>>()))
    }

    fn rejection_option(branches: &[Branch<i32>]) -> HashableSet<Branch<i32>> {
        HashableSet(branches.iter().cloned().collect::<HashSet<Branch<i32>>>())
    }

    fn losses(count: u64) -> LossProfile {
        LossProfile {
            max: count,
            sum: count,
        }
    }

    #[test]
    fn compare_branches_is_deterministic() {
        let a = branch(&[1, 2]);
        let b = branch(&[2, 1]);
        let c = branch(&[1, 3]);
        let d = branch(&[1, 4]);
        let short = branch(&[1]);

        assert_eq!(compare_branches(&a, &b), std::cmp::Ordering::Equal);
        assert_eq!(compare_branches(&short, &a), std::cmp::Ordering::Less);
        assert_eq!(compare_branches(&c, &d), std::cmp::Ordering::Less);
    }

    #[test]
    fn optimal_rejection_tie_break_is_stable() {
        // Both options have equal target sum (5) and equal branch count.
        // Deterministic tie-break should pick option_a because its first branch
        // starts with lower element (1 < 2).
        let option_a = rejection_option(&[branch(&[1]), branch(&[4])]);
        let option_b = rejection_option(&[branch(&[2]), branch(&[3])]);
        let options = HashableSet(HashSet::from([option_b.clone(), option_a.clone()]));

        let chosen = get_optimal_rejection(
            options,
            |branch| branch.0.iter().map(|value| *value as u64).sum(),
            |_branch| losses(0),
        );

        assert_eq!(chosen, option_a);
    }

    #[test]
    fn optimal_rejection_is_total_order_when_options_share_first_branch() {
        let shared = branch(&[1, 2]);
        let option_a = rejection_option(&[shared.clone(), branch(&[3, 4])]);
        let option_b = rejection_option(&[shared, branch(&[3, 5])]);

        for options in [
            HashableSet(HashSet::from([option_a.clone(), option_b.clone()])),
            HashableSet(HashSet::from([option_b.clone(), option_a.clone()])),
        ] {
            let chosen = get_optimal_rejection(options, |_branch| 0u64, |_branch| losses(0));
            assert_eq!(chosen, option_a);
        }
    }

    #[test]
    fn optimal_rejection_keeps_higher_loss_branch_despite_cost() {
        let high_loss = branch(&[1]);
        let low_loss = branch(&[2]);
        let reject_high_loss = rejection_option(std::slice::from_ref(&high_loss));
        let reject_low_loss = rejection_option(std::slice::from_ref(&low_loss));
        let options = HashableSet(HashSet::from([reject_high_loss, reject_low_loss.clone()]));

        let chosen = get_optimal_rejection(
            options,
            |branch| if branch == &high_loss { 1 } else { 100 },
            |branch| losses(if branch == &high_loss { 3 } else { 0 }),
        );

        assert_eq!(chosen, reject_low_loss);
    }

    #[test]
    fn optimal_rejection_equal_nonzero_losses_fall_back_to_cost_and_order() {
        let lower = branch(&[1]);
        let higher = branch(&[2]);
        let reject_lower = rejection_option(std::slice::from_ref(&lower));
        let reject_higher = rejection_option(std::slice::from_ref(&higher));

        let cost_choice = get_optimal_rejection(
            HashableSet(HashSet::from([reject_lower.clone(), reject_higher.clone()])),
            |branch| if branch == &lower { 10 } else { 1 },
            |_branch| losses(4),
        );
        assert_eq!(cost_choice, reject_higher);

        let order_choice = get_optimal_rejection(
            HashableSet(HashSet::from([reject_lower.clone(), reject_higher])),
            |_branch| 1,
            |_branch| losses(4),
        );
        assert_eq!(order_choice, reject_lower);
    }

    #[test]
    fn optimal_rejection_keeps_highest_loss_chain_over_low_loss_coalition() {
        // Rejecting {first, second} sums to 4 losses; rejecting {third} sums
        // to 3. A sum-only rule would reject third, the chain that has lost
        // more than either rival. Max-first keeps it.
        let first = branch(&[1]);
        let second = branch(&[2]);
        let third = branch(&[3]);
        let reject_pair = rejection_option(&[first.clone(), second.clone()]);
        let reject_single = rejection_option(std::slice::from_ref(&third));
        let options = HashableSet(HashSet::from([reject_pair.clone(), reject_single]));

        let chosen = get_optimal_rejection(
            options,
            |branch| if branch == &third { 100 } else { 1 },
            |branch| losses(if branch == &third { 3 } else { 2 }),
        );

        assert_eq!(chosen, reject_pair);
    }

    #[test]
    fn optimal_rejection_equal_max_losses_fall_back_to_loss_sum() {
        let first = branch(&[1]);
        let second = branch(&[2]);
        let third = branch(&[3]);
        let reject_pair = rejection_option(&[first.clone(), second.clone()]);
        let reject_single = rejection_option(std::slice::from_ref(&third));
        let options = HashableSet(HashSet::from([reject_pair, reject_single.clone()]));

        let chosen = get_optimal_rejection(
            options,
            |branch| if branch == &third { 100 } else { 1 },
            |_branch| losses(2),
        );

        assert_eq!(chosen, reject_single);
    }

    #[test]
    fn branch_losses_takes_max_and_sum_over_members() {
        let profile = branch_losses(&branch(&[1, 2, 3]), &|item: &i32| *item as u64);
        assert_eq!(profile, LossProfile { max: 3, sum: 6 });
    }

    #[test]
    fn merge_rejects_negative_channel_balance() {
        let actual_seq = vec![1, 2];
        let late_seq = Vec::<i32>::new();
        let base_channel = Blake2b256Hash::from_bytes(vec![7u8; 32]);

        let recorder = DebuggingRecorder::new();
        let snapshotter = recorder.snapshotter();
        let guard = metrics::set_default_local_recorder(&recorder);
        let result = merge(
            actual_seq,
            late_seq,
            |_a, _b| false, // depends
            |_r| 1,         // cost
            |_r| Ok(StateChange::empty()),
            |r| {
                let mut diff = BTreeMap::new();
                // item 1 decrements channel, item 2 increments channel
                let delta = if *r == 1 { -1 } else { 1 };
                diff.insert(
                    base_channel.clone(),
                    (BigInt::from(delta), MergeType::IntegerAdd),
                );
                diff
            },
            |_state_change, _channels| Ok(Vec::<HotStoreTrieAction<i32, i32, i32, i32>>::new()),
            |_actions: Vec<HotStoreTrieAction<i32, i32, i32, i32>>| {
                Ok(Blake2b256Hash::from_bytes(vec![9u8; 32]))
            },
            |_hash| Ok(Vec::new()),
            // Each item is its own singleton branch.
            |merge_set: &HashableSet<i32>| {
                HashableSet(
                    merge_set
                        .0
                        .iter()
                        .map(|i| {
                            let mut s = HashSet::new();
                            s.insert(*i);
                            Arc::new(HashableSet(s))
                        })
                        .collect(),
                )
            },
            // Empty conflict map — every branch as a key with no conflicts.
            // This test exercises only the rejection-via-mergeable-overflow
            // path; the conflict-detection path is covered elsewhere.
            |branches: &HashableSet<Arc<HashableSet<i32>>>| {
                Ok(branches
                    .0
                    .iter()
                    .map(|b| (b.clone(), HashableSet(HashSet::new())))
                    .collect())
            },
        );
        drop(guard);

        assert!(result.is_ok());
        let (_new_state, rejected) = result.unwrap();
        assert!(!rejected.0.is_empty());
        let samples = histogram_values(&snapshotter);
        assert_eq!(
            samples.get(DAG_MERGE_RELATION_ITEMS_METRIC),
            Some(&vec![2.0])
        );
        assert_eq!(
            samples.get(DAG_MERGE_RELATION_BRANCHES_METRIC),
            Some(&vec![2.0])
        );
        assert_eq!(
            samples.get(DAG_MERGE_CONFLICT_EDGES_METRIC),
            Some(&vec![0.0])
        );
        assert_eq!(
            samples.get(DAG_MERGE_STATE_APPLICATION_ACTIONS_METRIC),
            Some(&vec![0.0])
        );
        for metric_name in [
            DAG_MERGE_REJECTION_OPTIONS_METRIC,
            DAG_MERGE_REJECTION_SELECTION_TIME_METRIC,
            DAG_MERGE_COMPUTE_TRIE_ACTIONS_TIME_METRIC,
            DAG_MERGE_APPLY_TRIE_ACTIONS_TIME_METRIC,
        ] {
            assert_eq!(samples.get(metric_name).map(Vec::len), Some(1));
        }
    }

    // ---- IntegerAdd overflow-launder regression (Phase 6 W3/W4) --------------
    // Two chains in the SAME branch contribute IntegerAdd diffs to one channel
    // whose sum leaves the INTEGER_ADD_BITS bound. The intra-branch combine must
    // REJECT the branch (return None) — "fail loudly" — rather than carry the
    // out-of-range value to the apply-time gate.

    #[test]
    fn cal_merged_result_rejects_integer_add_overflow_launder() {
        let ch = Blake2b256Hash::from_bytes(vec![7u8; 32]);
        let br = branch(&[1, 2]); // both items in ONE branch
        let mergeable = |r: &i32| {
            let mut d = NumberChannelsDiff::new();
            let v = if *r == 1 {
                integer_add_max()
            } else {
                BigInt::from(1)
            }; // MAX + 1 overflows
            d.insert(ch.clone(), (v, MergeType::IntegerAdd));
            d
        };
        assert_eq!(
            cal_merged_result(&br, HashMap::new(), mergeable),
            None,
            "combine overflow must reject the branch"
        );
    }

    #[test]
    fn cal_merged_result_rejects_integer_add_sum_above_bound() {
        let ch = Blake2b256Hash::from_bytes(vec![7u8; 32]);
        let br = branch(&[1, 2, 3]); // three chains in ONE branch
        let mergeable = |r: &i32| {
            let mut d = NumberChannelsDiff::new();
            let v = match *r {
                1 | 2 => integer_add_max(),
                _ => BigInt::from(2), // MAX + MAX + 2 == 2^257
            };
            d.insert(ch.clone(), (v, MergeType::IntegerAdd));
            d
        };
        assert_eq!(
            cal_merged_result(&br, HashMap::new(), mergeable),
            None,
            "a sum above the IntegerAdd bound must be rejected in the combine"
        );
    }

    #[test]
    fn cal_merged_result_accepts_non_overflowing_integer_add() {
        let ch = Blake2b256Hash::from_bytes(vec![7u8; 32]);
        let br = branch(&[1, 2]);
        let mergeable = |r: &i32| {
            let mut d = NumberChannelsDiff::new();
            let v = if *r == 1 { 100 } else { 23 };
            d.insert(ch.clone(), (BigInt::from(v), MergeType::IntegerAdd));
            d
        };
        // 100 + 23 = 123, applied to base 0, >= 0 -> accepted with the TRUE sum.
        assert_eq!(
            cal_merged_result(&br, HashMap::new(), mergeable),
            Some(HashMap::from([(ch, BigInt::from(123))]))
        );
    }

    #[test]
    fn cal_merged_result_bitmask_or_never_rejects() {
        let ch = Blake2b256Hash::from_bytes(vec![7u8; 32]);
        let br = branch(&[1, 2]);
        let mergeable = |r: &i32| {
            let mut d = NumberChannelsDiff::new();
            let v = if *r == 1 { i64::MAX } else { 1 };
            d.insert(ch.clone(), (BigInt::from(v), MergeType::BitmaskOr)); // OR never overflows
            d
        };
        let out = cal_merged_result(&br, HashMap::new(), mergeable);
        assert_eq!(out, Some(HashMap::from([(ch, BigInt::from(i64::MAX))])));
    }

    #[test]
    fn cal_merged_result_integer_add_accepts_sum_past_i64() {
        let ch = Blake2b256Hash::from_bytes(vec![7u8; 32]);
        let br = branch(&[1, 2]);
        let mergeable = |_r: &i32| {
            let mut d = NumberChannelsDiff::new();
            d.insert(ch.clone(), (BigInt::from(i64::MAX), MergeType::IntegerAdd));
            d
        };
        assert_eq!(
            cal_merged_result(&br, HashMap::new(), mergeable),
            Some(HashMap::from([(ch, BigInt::from(i64::MAX) * 2)]))
        );
    }

    #[test]
    fn cal_merged_result_integer_add_rejects_negative_balance() {
        let ch = Blake2b256Hash::from_bytes(vec![7u8; 32]);
        let br = branch(&[1]);
        let base = BigInt::parse_bytes(b"1000000000000000000000000000000", 10).unwrap();
        let spend: BigInt = -(&base + BigInt::from(1));
        let mergeable = |_r: &i32| {
            let mut d = NumberChannelsDiff::new();
            d.insert(ch.clone(), (spend.clone(), MergeType::IntegerAdd));
            d
        };
        assert_eq!(
            cal_merged_result(&br, HashMap::from([(ch.clone(), base.clone())]), mergeable),
            None
        );
    }

    // ---- Finding-A order-dependence guard (merge-algebra-verification.md §6) ----

    fn datum_state_change(channel: &[u8], added: &[&[u8]], removed: &[&[u8]]) -> StateChange {
        use rspace_plus_plus::rspace::merger::channel_change::ChannelChange;
        let sc = StateChange::empty();
        sc.datums_changes
            .insert(Blake2b256Hash(channel.to_vec()), ChannelChange {
                added: added.iter().map(|d| d.to_vec()).collect(),
                removed: removed.iter().map(|d| d.to_vec()).collect(),
            });
        sc
    }

    #[test]
    fn order_guard_silent_when_survivors_add_distinct_datums() {
        // Two survivors add DIFFERENT datums to one channel: max-fold == sum-fold.
        let mut guard = OrderDependenceGuard::default();
        guard.observe(&1, &datum_state_change(b"chan", &[b"x"], &[]));
        guard.observe(&2, &datum_state_change(b"chan", &[b"y"], &[]));
        assert_eq!(guard.first_offender(&HashSet::new()), None);
    }

    #[test]
    fn order_guard_silent_on_single_add_single_remove_netting() {
        // One survivor produces x, another consumes the base x on the same channel.
        // `cancel_common` nets them symmetrically — associative-safe, must NOT trip
        // (the guard checks distinct-survivor duplication, not "did cancel fire").
        let mut guard = OrderDependenceGuard::default();
        guard.observe(&1, &datum_state_change(b"chan", &[b"x"], &[]));
        guard.observe(&2, &datum_state_change(b"chan", &[], &[b"x"]));
        assert_eq!(guard.first_offender(&HashSet::new()), None);
    }

    #[test]
    fn order_guard_trips_when_two_survivors_add_same_datum() {
        // The same datum contributed to `added` by survivors of two distinct
        // sources — the precondition under which the max-union fold != the
        // sum-union fold.
        let mut guard = OrderDependenceGuard::default();
        guard.observe(&1, &datum_state_change(b"chan", &[b"x"], &[]));
        guard.observe(&2, &datum_state_change(b"chan", &[b"x"], &[]));
        assert_eq!(
            guard.first_offender(&HashSet::new()),
            Some(Blake2b256Hash(b"chan".to_vec()))
        );
    }

    #[test]
    fn order_guard_silent_for_sibling_chains_of_one_block() {
        // Issue #746: two independent deploys of one block each produce onto the
        // same channel, so the block splits them into two chains, and both chains
        // carry the block's whole diff {x, y} on that channel. Max-union counts
        // that one diff once, as the block executed it: no order dependence.
        let mut guard = OrderDependenceGuard::default();
        guard.observe(&1, &datum_state_change(b"chan", &[b"x", b"y"], &[]));
        guard.observe(&1, &datum_state_change(b"chan", &[b"x", b"y"], &[]));
        guard.observe(&2, &datum_state_change(b"chan", &[b"z"], &[]));
        assert_eq!(guard.first_offender(&HashSet::new()), None);
    }

    #[test]
    fn order_guard_trips_for_sibling_duplicates_meeting_opposite_side() {
        // Sibling copies of one block's add(x) plus another block's remove(x): the
        // fold result depends on where remove(x) sorts relative to the copies.
        let add_x = datum_state_change(b"chan", &[b"x"], &[]);
        let rem_x = datum_state_change(b"chan", &[], &[b"x"]);
        let fold = |items: [&StateChange; 3]| {
            items
                .into_iter()
                .fold(StateChange::empty(), |acc, sc| acc.combine(sc.clone()))
                .datums_changes
                .get(&Blake2b256Hash(b"chan".to_vec()))
                .map(|c| (c.added.clone(), c.removed.clone()))
        };
        assert_ne!(
            fold([&add_x, &add_x, &rem_x]),
            fold([&add_x, &rem_x, &add_x])
        );
        let mut guard = OrderDependenceGuard::default();
        guard.observe(&1, &add_x);
        guard.observe(&1, &add_x);
        guard.observe(&2, &rem_x);
        assert_eq!(
            guard.first_offender(&HashSet::new()),
            Some(Blake2b256Hash(b"chan".to_vec()))
        );
    }

    #[test]
    fn order_guard_skips_mergeable_channels() {
        // Two producers on a NUMBER channel are safe: mergeable channels merge via
        // the commutative-group operator, not max-union. Must be excluded.
        let channel = Blake2b256Hash(b"num".to_vec());
        let mut guard = OrderDependenceGuard::default();
        guard.observe(&1, &datum_state_change(b"num", &[b"x"], &[]));
        guard.observe(&2, &datum_state_change(b"num", &[b"x"], &[]));
        let mergeable: HashSet<Blake2b256Hash> = HashSet::from([channel]);
        assert_eq!(guard.first_offender(&mergeable), None);
    }

    #[test]
    fn order_guard_is_permutation_invariant() {
        // The trip decision is a pure function of the survivor SET, independent of
        // observation order (locks guard (c): canonical fold order).
        let a = datum_state_change(b"chan", &[b"x"], &[]);
        let b = datum_state_change(b"chan", &[b"x"], &[]);
        let c = datum_state_change(b"other", &[b"z"], &[]);
        let mut forward = OrderDependenceGuard::default();
        forward.observe(&1, &a);
        forward.observe(&2, &b);
        forward.observe(&3, &c);
        let mut reverse = OrderDependenceGuard::default();
        reverse.observe(&3, &c);
        reverse.observe(&2, &b);
        reverse.observe(&1, &a);
        assert_eq!(
            forward.first_offender(&HashSet::new()),
            reverse.first_offender(&HashSet::new())
        );
        assert_eq!(
            forward.first_offender(&HashSet::new()),
            Some(Blake2b256Hash(b"chan".to_vec()))
        );
    }

    fn fold_channel(
        items: &[(usize, StateChange)],
        order: &[usize],
    ) -> (Vec<Vec<u8>>, Vec<Vec<u8>>) {
        let combined = order.iter().fold(StateChange::empty(), |acc, &i| {
            acc.combine(items[i].1.clone())
        });
        let (mut added, mut removed) = combined
            .datums_changes
            .get(&Blake2b256Hash(b"chan".to_vec()))
            .map(|c| (c.added.clone(), c.removed.clone()))
            .unwrap_or_default();
        added.sort();
        removed.sort();
        (added, removed)
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(500))]

        // A silent guard certifies the shipped fold: every survivor order gives the
        // same result, and it equals the fold over one copy of each source's diff.
        // Each source is a block diff (one sign per datum) repeated by 1..=3
        // sibling chains.
        #[test]
        fn silent_order_guard_implies_order_independent_fold(
            sources in proptest::collection::vec(
                (proptest::collection::vec(-1i8..=1, 4), 1usize..=3),
                1..=4),
            rot in 0usize..12,
        ) {
            let mut survivors: Vec<(usize, StateChange)> = Vec::new();
            let mut unique: Vec<(usize, StateChange)> = Vec::new();
            for (source, (signs, copies)) in sources.iter().enumerate() {
                let added: Vec<Vec<u8>> =
                    (0..4u8).filter(|d| signs[*d as usize] > 0).map(|d| vec![d]).collect();
                let removed: Vec<Vec<u8>> =
                    (0..4u8).filter(|d| signs[*d as usize] < 0).map(|d| vec![d]).collect();
                let added: Vec<&[u8]> = added.iter().map(|d| d.as_slice()).collect();
                let removed: Vec<&[u8]> = removed.iter().map(|d| d.as_slice()).collect();
                let change = datum_state_change(b"chan", &added, &removed);
                unique.push((source, change.clone()));
                for _ in 0..*copies {
                    survivors.push((source, change.clone()));
                }
            }
            let mut guard = OrderDependenceGuard::default();
            for (source, change) in &survivors {
                guard.observe(source, change);
            }
            if guard.first_offender(&HashSet::new()).is_none() {
                let ident: Vec<usize> = (0..survivors.len()).collect();
                let mut rotated = ident.clone();
                rotated.rotate_left(rot % survivors.len());
                let reversed: Vec<usize> = ident.iter().rev().copied().collect();
                let reference = fold_channel(&unique, &(0..unique.len()).collect::<Vec<_>>());
                proptest::prop_assert_eq!(fold_channel(&survivors, &ident), reference.clone());
                proptest::prop_assert_eq!(fold_channel(&survivors, &rotated), reference.clone());
                proptest::prop_assert_eq!(fold_channel(&survivors, &reversed), reference);
            }
        }
    }
}

#[cfg(test)]
mod component_selection_tests {
    use std::collections::{HashMap, HashSet};
    use std::sync::Arc;

    use proptest::prelude::*;
    use rspace_plus_plus::rspace::merger::merging_logic::MergeType;

    use super::*;

    fn channel(k: u8) -> Blake2b256Hash { Blake2b256Hash::from_bytes(vec![k; 32]) }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(3000))]
        #[test]
        fn component_selection_matches_exhaustive(
            n in 1usize..9,
            wide in prop::collection::vec(any::<bool>(), 8),
            edges in prop::collection::vec((0usize..8, 0usize..8), 0..12),
            touches in prop::collection::vec((0usize..8, 0u8..3, -3i64..4), 0..12),
            base_values in prop::collection::vec(0i64..4, 3),
            costs in prop::collection::vec(0u64..3, 8),
            losses in prop::collection::vec(0u64..3, 8),
        ) {
            let branches: Vec<Branch<i32>> = (0..n)
                .map(|i| {
                    let first = (i * 10) as i32;
                    let mut items = HashSet::from([first]);
                    if wide[i] {
                        items.insert(first + 1);
                    }
                    Arc::new(HashableSet(items))
                })
                .collect();
            let mut conflict_map: HashMap<Branch<i32>, HashableSet<Branch<i32>>> = branches
                .iter()
                .map(|b| (b.clone(), HashableSet(HashSet::new())))
                .collect();
            for (a, b) in edges {
                if a < n && b < n && a != b {
                    conflict_map.get_mut(&branches[a]).unwrap().0.insert(branches[b].clone());
                }
            }
            let mut diffs: HashMap<i32, NumberChannelsDiff> = HashMap::new();
            for (b, ch, delta) in touches {
                if b < n {
                    diffs
                        .entry((b * 10) as i32)
                        .or_default()
                        .insert(channel(ch), (BigInt::from(delta), MergeType::IntegerAdd));
                }
            }
            let base: HashMap<Blake2b256Hash, BigInt> = (0..3u8)
                .map(|k| (channel(k), BigInt::from(base_values[k as usize])))
                .collect();
            let mergeable_channels = |item: &i32| diffs.get(item).cloned().unwrap_or_default();
            let cost = |item: &i32| costs[(*item / 10) as usize];
            let prior_losses = |item: &i32| losses[(*item / 10) as usize];
            let pinned = HashSet::new();
            let all = HashableSet(branches.iter().cloned().collect());

            let expected = select_rejection_exhaustive(
                &all, &conflict_map, &base, &mergeable_channels, &cost, &prior_losses, &pinned,
            )
            .0;
            let actual = select_rejection(
                &all, &conflict_map, &base, &mergeable_channels, &cost, &prior_losses, &pinned,
                RejectionSearch::EXHAUSTIVE,
            )
            .0;
            prop_assert_eq!(actual, expected);
        }
    }

    #[test]
    fn independent_pairs_are_resolved_per_group() {
        let branches: Vec<Branch<i32>> = (0..42)
            .map(|i| Arc::new(HashableSet(HashSet::from([i]))))
            .collect();
        let mut conflict_map: HashMap<Branch<i32>, HashableSet<Branch<i32>>> = branches
            .iter()
            .map(|b| (b.clone(), HashableSet(HashSet::new())))
            .collect();
        for pair in 0..21 {
            let (a, b) = (&branches[2 * pair], &branches[2 * pair + 1]);
            conflict_map.get_mut(a).unwrap().0.insert(b.clone());
            conflict_map.get_mut(b).unwrap().0.insert(a.clone());
        }
        let all = HashableSet(branches.iter().cloned().collect());

        let (rejected, n_options, _) = select_rejection(
            &all,
            &conflict_map,
            &HashMap::new(),
            &|_: &i32| NumberChannelsDiff::new(),
            &|_: &i32| 1,
            &|_: &i32| 0,
            &HashSet::new(),
            RejectionSearch::EXHAUSTIVE,
        );

        assert_eq!(rejected.0.len(), 21);
        assert_eq!(n_options, 42);
    }

    fn random_conflicts(
        n: i32,
        edges_per_branch: u32,
        seed: u64,
    ) -> (
        HashableSet<Branch<i32>>,
        HashMap<Branch<i32>, HashableSet<Branch<i32>>>,
    ) {
        let mut lcg = seed;
        let mut rand = move |modulo: u32| -> u32 {
            lcg = lcg
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((lcg >> 33) as u32) % modulo
        };
        let branches: Vec<Branch<i32>> = (0..n)
            .map(|i| Arc::new(HashableSet(HashSet::from([i]))))
            .collect();
        let mut conflict_map: HashMap<Branch<i32>, HashableSet<Branch<i32>>> = branches
            .iter()
            .map(|b| (b.clone(), HashableSet(HashSet::new())))
            .collect();
        for (i, a) in branches.iter().enumerate() {
            for _ in 0..edges_per_branch {
                let j = rand(n as u32) as usize;
                if j != i {
                    let b = &branches[j];
                    conflict_map.get_mut(a).unwrap().0.insert(b.clone());
                    conflict_map.get_mut(b).unwrap().0.insert(a.clone());
                }
            }
        }
        (HashableSet(branches.into_iter().collect()), conflict_map)
    }

    fn no_conflicting_survivors(
        all: &HashableSet<Branch<i32>>,
        rejected: &HashableSet<Branch<i32>>,
        conflict_map: &HashMap<Branch<i32>, HashableSet<Branch<i32>>>,
    ) -> bool {
        let survivors: Vec<&Branch<i32>> =
            all.0.iter().filter(|b| !rejected.0.contains(*b)).collect();
        survivors.iter().all(|a| {
            survivors
                .iter()
                .all(|b| !conflict_map.get(*a).is_some_and(|set| set.0.contains(*b)))
        })
    }

    #[test]
    fn the_capped_search_activates_only_from_its_height() {
        assert_eq!(
            RejectionSearch::for_block(10, None, RejectionSearch::DEFAULT_GROUP_BRANCH_CAP),
            RejectionSearch::EXHAUSTIVE
        );
        assert_eq!(
            RejectionSearch::for_block(9, Some(10), RejectionSearch::DEFAULT_GROUP_BRANCH_CAP),
            RejectionSearch::EXHAUSTIVE
        );
        assert_eq!(
            RejectionSearch::for_block(10, Some(10), RejectionSearch::DEFAULT_GROUP_BRANCH_CAP)
                .group_branch_cap,
            Some(RejectionSearch::DEFAULT_GROUP_BRANCH_CAP)
        );
        assert_eq!(
            RejectionSearch::for_block(10, Some(10), 4).group_branch_cap,
            Some(4)
        );
    }

    #[test]
    fn below_the_cap_the_capped_search_equals_the_exhaustive_search() {
        for seed in 0..40u64 {
            let (all, conflict_map) = random_conflicts(12, 2, 0xabc0 + seed);
            let run = |search| {
                select_rejection(
                    &all,
                    &conflict_map,
                    &HashMap::new(),
                    &|_: &i32| NumberChannelsDiff::new(),
                    &|item: &i32| (*item as u64 * 7) % 5,
                    &|item: &i32| (*item as u64) % 3,
                    &HashSet::new(),
                    search,
                )
            };
            let capped = run(RejectionSearch {
                group_branch_cap: Some(12),
            });
            assert_eq!(capped.0, run(RejectionSearch::EXHAUSTIVE).0, "seed {seed}");
        }
    }

    #[test]
    fn a_dense_large_group_resolves_greedily_without_conflicting_survivors() {
        for seed in 0..10u64 {
            let (all, conflict_map) = random_conflicts(200, 6, 0x5eed + seed);
            let started = std::time::Instant::now();
            let (rejected, n_options, _) = select_rejection(
                &all,
                &conflict_map,
                &HashMap::new(),
                &|_: &i32| NumberChannelsDiff::new(),
                &|item: &i32| *item as u64,
                &|_: &i32| 0,
                &HashSet::new(),
                RejectionSearch::for_block(1, Some(0), RejectionSearch::DEFAULT_GROUP_BRANCH_CAP),
            );
            assert!(started.elapsed() < std::time::Duration::from_secs(5));
            assert_eq!(n_options, 1, "one greedy option for the one large group");
            assert!(!rejected.0.is_empty());
            assert!(no_conflicting_survivors(&all, &rejected, &conflict_map));

            let shuffled: HashMap<Branch<i32>, HashableSet<Branch<i32>>> = {
                let mut entries: Vec<_> = conflict_map.clone().into_iter().collect();
                entries.reverse();
                entries.into_iter().collect()
            };
            let (again, _, _) = select_rejection(
                &HashableSet({
                    let mut reversed: Vec<Branch<i32>> = all.0.iter().cloned().collect();
                    reversed.reverse();
                    reversed.into_iter().collect()
                }),
                &shuffled,
                &HashMap::new(),
                &|_: &i32| NumberChannelsDiff::new(),
                &|item: &i32| *item as u64,
                &|_: &i32| 0,
                &HashSet::new(),
                RejectionSearch::for_block(1, Some(0), RejectionSearch::DEFAULT_GROUP_BRANCH_CAP),
            );
            assert_eq!(
                again, rejected,
                "the greedy selection must be deterministic"
            );
        }
    }

    #[test]
    fn the_greedy_fallback_still_refuses_an_overdrawn_channel() {
        let ch = Blake2b256Hash::from_bytes(vec![7u8; 32]);
        let branches: Vec<Branch<i32>> = (0..20)
            .map(|i| Arc::new(HashableSet(HashSet::from([i]))))
            .collect();
        let conflict_map: HashMap<Branch<i32>, HashableSet<Branch<i32>>> = branches
            .iter()
            .map(|b| (b.clone(), HashableSet(HashSet::new())))
            .collect();
        let all = HashableSet(branches.iter().cloned().collect());
        let withdraw = |_: &i32| {
            let mut d = NumberChannelsDiff::new();
            d.insert(ch.clone(), (BigInt::from(-6), MergeType::IntegerAdd));
            d
        };
        let base = HashMap::from([(ch.clone(), BigInt::from(30))]);
        let (rejected, _, _) = select_rejection(
            &all,
            &conflict_map,
            &base,
            &withdraw,
            &|_: &i32| 1,
            &|_: &i32| 0,
            &HashSet::new(),
            RejectionSearch::for_block(1, Some(0), RejectionSearch::DEFAULT_GROUP_BRANCH_CAP),
        );
        assert_eq!(
            rejected.0.len(),
            15,
            "only five withdrawals of six fit in thirty"
        );
    }

    #[test]
    fn max_losses_are_fixed_across_groups() {
        let branch = |i: i32| -> Branch<i32> { Arc::new(HashableSet(HashSet::from([i]))) };
        let (k, a1, a2, a3, b1, b2) = (
            branch(0),
            branch(1),
            branch(2),
            branch(3),
            branch(4),
            branch(5),
        );
        let mut conflict_map: HashMap<Branch<i32>, HashableSet<Branch<i32>>> =
            [&k, &a1, &a2, &a3, &b1, &b2]
                .iter()
                .map(|b| ((*b).clone(), HashableSet(HashSet::new())))
                .collect();
        for (x, y) in [(&k, &a1), (&k, &a2), (&k, &a3), (&b1, &b2)] {
            conflict_map.get_mut(x).unwrap().0.insert(y.clone());
            conflict_map.get_mut(y).unwrap().0.insert(x.clone());
        }
        let losses = |item: &i32| if matches!(*item, 1..=3) { 1 } else { 2 };
        let no_channels = |_: &i32| NumberChannelsDiff::new();
        let no_cost = |_: &i32| 0;
        let pinned = HashSet::new();
        let all = HashableSet(conflict_map.keys().cloned().collect());

        let expected = select_rejection_exhaustive(
            &all,
            &conflict_map,
            &HashMap::new(),
            &no_channels,
            &no_cost,
            &losses,
            &pinned,
        )
        .0;
        let actual = select_rejection(
            &all,
            &conflict_map,
            &HashMap::new(),
            &no_channels,
            &no_cost,
            &losses,
            &pinned,
            RejectionSearch::EXHAUSTIVE,
        )
        .0;

        assert!(expected.0.contains(&k));
        assert_eq!(actual, expected);
    }

    fn pair_conflicts(
        n_pairs: i32,
    ) -> (
        Vec<Branch<i32>>,
        HashMap<Branch<i32>, HashableSet<Branch<i32>>>,
    ) {
        let branches: Vec<Branch<i32>> = (0..2 * n_pairs)
            .map(|i| Arc::new(HashableSet(HashSet::from([i]))))
            .collect();
        let mut conflict_map: HashMap<Branch<i32>, HashableSet<Branch<i32>>> = branches
            .iter()
            .map(|b| (b.clone(), HashableSet(HashSet::new())))
            .collect();
        for pair in 0..n_pairs as usize {
            let (a, b) = (&branches[2 * pair], &branches[2 * pair + 1]);
            conflict_map.get_mut(a).unwrap().0.insert(b.clone());
            conflict_map.get_mut(b).unwrap().0.insert(a.clone());
        }
        (branches, conflict_map)
    }

    fn one_cell(delta: i64) -> NumberChannelsDiff {
        NumberChannelsDiff::from([(channel(9), (BigInt::from(delta), MergeType::IntegerAdd))])
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(2000))]
        #[test]
        fn pinned_component_selection_matches_exhaustive(
            n in 1usize..9,
            edges in prop::collection::vec((0usize..8, 0usize..8), 0..12),
            touches in prop::collection::vec((0usize..8, 0u8..3, -3i64..4), 0..12),
            base_values in prop::collection::vec(0i64..4, 3),
            costs in prop::collection::vec(0u64..3, 8),
            pinned_mask in prop::collection::vec(any::<bool>(), 8),
        ) {
            let branches: Vec<Branch<i32>> = (0..n)
                .map(|i| Arc::new(HashableSet(HashSet::from([(i * 10) as i32]))))
                .collect();
            let mut conflict_map: HashMap<Branch<i32>, HashableSet<Branch<i32>>> = branches
                .iter()
                .map(|b| (b.clone(), HashableSet(HashSet::new())))
                .collect();
            for (a, b) in edges {
                if a < n && b < n && a != b {
                    conflict_map.get_mut(&branches[a]).unwrap().0.insert(branches[b].clone());
                }
            }
            let mut diffs: HashMap<i32, NumberChannelsDiff> = HashMap::new();
            for (b, ch, delta) in touches {
                if b < n {
                    diffs
                        .entry((b * 10) as i32)
                        .or_default()
                        .insert(channel(ch), (BigInt::from(delta), MergeType::IntegerAdd));
                }
            }
            let base: HashMap<Blake2b256Hash, BigInt> = (0..3u8)
                .map(|k| (channel(k), BigInt::from(base_values[k as usize])))
                .collect();
            let mergeable_channels = |item: &i32| diffs.get(item).cloned().unwrap_or_default();
            let cost = |item: &i32| costs[(*item / 10) as usize];
            let no_losses = |_: &i32| 0;
            let pinned: HashSet<i32> =
                (0..n).filter(|i| pinned_mask[*i]).map(|i| (i * 10) as i32).collect();
            let all = HashableSet(branches.iter().cloned().collect());

            let expected = select_rejection_exhaustive(
                &all, &conflict_map, &base, &mergeable_channels, &cost, &no_losses, &pinned,
            )
            .0;
            let actual = select_rejection(
                &all, &conflict_map, &base, &mergeable_channels, &cost, &no_losses, &pinned,
                RejectionSearch { group_branch_cap: Some(RejectionSearch::DEFAULT_GROUP_BRANCH_CAP) },
            )
            .0;
            let keeps_pinned = |rejected: &HashableSet<Branch<i32>>| {
                rejected.0.iter().all(|b| b.0.iter().all(|item| !pinned.contains(item)))
            };
            if keeps_pinned(&expected) {
                prop_assert_eq!(actual, expected);
            } else {
                prop_assert!(no_conflicting_survivors(&all, &actual, &conflict_map));
            }
        }
    }

    #[test]
    fn disjoint_pairs_past_the_cap_resolve_in_one_greedy_pass() {
        let (branches, conflict_map) = pair_conflicts(40);
        let all = HashableSet(branches.iter().cloned().collect());
        let started = std::time::Instant::now();
        let (rejected, n_options, _) = select_rejection(
            &all,
            &conflict_map,
            &HashMap::from([(channel(9), BigInt::from(1_000))]),
            &|_: &i32| one_cell(-1),
            &|item: &i32| (*item % 2) as u64,
            &|_: &i32| 0,
            &HashSet::new(),
            RejectionSearch {
                group_branch_cap: Some(RejectionSearch::DEFAULT_GROUP_BRANCH_CAP),
            },
        );
        assert!(started.elapsed() < std::time::Duration::from_secs(1));
        assert_eq!(
            n_options, 1,
            "the eighty branches debit one cell: one greedy group"
        );
        assert_eq!(rejected.0.len(), 40);
        assert!(
            rejected
                .0
                .iter()
                .all(|b| b.0.iter().all(|item| item % 2 == 0)),
            "each pair keeps its costlier branch"
        );
        assert!(no_conflicting_survivors(&all, &rejected, &conflict_map));
    }

    #[test]
    fn the_greedy_pass_keeps_pinned_branches() {
        let (branches, conflict_map) = pair_conflicts(12);
        let all = HashableSet(branches.iter().cloned().collect());
        let pinned: HashSet<i32> = (0..24).filter(|i| i % 2 == 0).collect();
        let (rejected, n_options, _) = select_rejection(
            &all,
            &conflict_map,
            &HashMap::from([(channel(9), BigInt::from(1_000))]),
            &|_: &i32| one_cell(-1),
            &|item: &i32| (*item % 2) as u64 * 100,
            &|item: &i32| (*item % 2) as u64,
            &pinned,
            RejectionSearch {
                group_branch_cap: Some(RejectionSearch::DEFAULT_GROUP_BRANCH_CAP),
            },
        );
        assert_eq!(
            n_options, 1,
            "twenty-four branches on one debited cell: one greedy group"
        );
        assert_eq!(rejected.0.len(), 12);
        assert!(
            rejected
                .0
                .iter()
                .all(|b| b.0.iter().all(|item| !pinned.contains(item))),
            "a pinned branch outranks a costlier, more often rejected rival"
        );
    }

    #[test]
    fn cells_every_branch_only_credits_do_not_join_groups() {
        let (branches, conflict_map) = pair_conflicts(12);
        let all = HashableSet(branches.iter().cloned().collect());
        let (rejected, n_options, _) = select_rejection(
            &all,
            &conflict_map,
            &HashMap::new(),
            &|_: &i32| one_cell(3),
            &|_: &i32| 1,
            &|_: &i32| 0,
            &HashSet::new(),
            RejectionSearch {
                group_branch_cap: Some(RejectionSearch::DEFAULT_GROUP_BRANCH_CAP),
            },
        );
        assert_eq!(
            n_options, 24,
            "twelve pairs searched apart, two options each"
        );
        assert_eq!(rejected.0.len(), 12);
    }

    #[test]
    fn credits_that_could_pass_the_bound_join_one_group() {
        let branches: Vec<Branch<i32>> = (0..2)
            .map(|i| Arc::new(HashableSet(HashSet::from([i]))))
            .collect();
        let conflict_map: HashMap<Branch<i32>, HashableSet<Branch<i32>>> = branches
            .iter()
            .map(|b| (b.clone(), HashableSet(HashSet::new())))
            .collect();
        let all = HashableSet(branches.iter().cloned().collect());
        let half: BigInt = BigInt::from(1) << 255usize;
        let credit_half = |_: &i32| {
            NumberChannelsDiff::from([(channel(9), (half.clone(), MergeType::IntegerAdd))])
        };
        let (rejected, n_options, _) = select_rejection(
            &all,
            &conflict_map,
            &HashMap::from([(channel(9), BigInt::from(0))]),
            &credit_half,
            &|_: &i32| 1,
            &|_: &i32| 0,
            &HashSet::new(),
            RejectionSearch {
                group_branch_cap: Some(RejectionSearch::DEFAULT_GROUP_BRANCH_CAP),
            },
        );
        assert_eq!(n_options, 1, "the two credits fold as one group");
        assert_eq!(
            rejected.0.len(),
            1,
            "2^255 + 2^255 is one past the IntegerAdd bound"
        );
    }

    #[test]
    fn the_greedy_pass_still_refuses_an_overdrawn_cell() {
        let branches: Vec<Branch<i32>> = (0..20)
            .map(|i| Arc::new(HashableSet(HashSet::from([i]))))
            .collect();
        let conflict_map: HashMap<Branch<i32>, HashableSet<Branch<i32>>> = branches
            .iter()
            .map(|b| (b.clone(), HashableSet(HashSet::new())))
            .collect();
        let all = HashableSet(branches.iter().cloned().collect());
        let (rejected, n_options, _) = select_rejection(
            &all,
            &conflict_map,
            &HashMap::from([(channel(9), BigInt::from(30))]),
            &|_: &i32| one_cell(-6),
            &|_: &i32| 1,
            &|_: &i32| 0,
            &HashSet::new(),
            RejectionSearch {
                group_branch_cap: Some(RejectionSearch::DEFAULT_GROUP_BRANCH_CAP),
            },
        );
        assert_eq!(n_options, 1);
        assert_eq!(
            rejected.0.len(),
            15,
            "only five withdrawals of six fit in thirty"
        );
    }

    #[test]
    fn large_dense_groups_resolve_greedily_and_deterministically() {
        for seed in 0..20u64 {
            let mut lcg = seed;
            let mut rand = move |modulo: u32| -> u32 {
                lcg = lcg
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                ((lcg >> 33) as u32) % modulo
            };
            let branches: Vec<Branch<i32>> = (0..60)
                .map(|i| Arc::new(HashableSet(HashSet::from([i]))))
                .collect();
            let mut conflict_map: HashMap<Branch<i32>, HashableSet<Branch<i32>>> = branches
                .iter()
                .map(|b| (b.clone(), HashableSet(HashSet::new())))
                .collect();
            for (i, a) in branches.iter().enumerate() {
                for _ in 0..3 {
                    let j = rand(60) as usize;
                    if j != i {
                        let b = &branches[j];
                        conflict_map.get_mut(a).unwrap().0.insert(b.clone());
                        conflict_map.get_mut(b).unwrap().0.insert(a.clone());
                    }
                }
            }
            let all = HashableSet(branches.iter().cloned().collect());
            let run = || {
                select_rejection(
                    &all,
                    &conflict_map,
                    &HashMap::new(),
                    &|_: &i32| NumberChannelsDiff::new(),
                    &|item: &i32| (*item % 7) as u64,
                    &|item: &i32| (*item % 3) as u64,
                    &HashSet::new(),
                    RejectionSearch {
                        group_branch_cap: Some(RejectionSearch::DEFAULT_GROUP_BRANCH_CAP),
                    },
                )
            };
            let started = std::time::Instant::now();
            let (rejected, _, _) = run();
            assert!(
                started.elapsed() < std::time::Duration::from_secs(1),
                "seed {seed}"
            );
            assert!(!rejected.0.is_empty(), "seed {seed}");
            assert!(
                no_conflicting_survivors(&all, &rejected, &conflict_map),
                "seed {seed}"
            );
            assert_eq!(
                run().0,
                rejected,
                "seed {seed}: the selection must be deterministic"
            );
        }
    }
}
