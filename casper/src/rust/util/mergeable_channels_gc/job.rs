use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

use block_storage::rust::dag::block_dag_key_value_storage::{
    BlockDagKeyValueStorage, KeyValueDagRepresentation,
};
use block_storage::rust::dag::dag_gc_store::{DagGcStore, GC_PAGE_SIZE};
use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use models::rust::block_hash::BlockHash;
use models::rust::block_metadata::BlockMetadata;
use models::rust::casper::protocol::casper_message::BlockMessage;
use models::rust::validator::Validator;
use shared::rust::store::key_value_store::KvStoreError;

use super::diagnostics::{Report, Source, Witness};
use crate::rust::casper::CasperShardConf;
use crate::rust::finality::floor::{active_latest_messages, Floor};
use crate::rust::util::rholang::runtime_manager::RuntimeManager;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GcProgress {
    Yielded {
        deleted: usize,
        blocks_deleted: usize,
    },
    Complete {
        deleted: usize,
        blocks_deleted: usize,
    },
}

/// A garbage-collection pass, resumed one page per turn. Discovery progress
/// and the queue of candidates not yet deletable are durable; the walk that
/// proves every validator has moved past a candidate is rebuilt in memory for
/// each pass.
#[derive(Default)]
pub struct GcSweep {
    phase: Phase,
    pending_len: usize,
    last_warning: Option<(i64, std::time::Instant)>,
}

impl GcSweep {
    pub fn new() -> Self { Self::default() }
}

struct Pass {
    dag: KeyValueDagRepresentation,
    report: Report,
    floor: Floor,
    conf: CasperShardConf,
    target: i64,
    discovery_start: i64,
    discovery_cursor: Option<Vec<u8>>,
    retry_cursor: Option<Vec<u8>>,
    /// The chain-active latest-message set, computed once at pass start and
    /// reused across the turns this pass takes to complete. Bonded-and-not-
    /// slashed validators only, so a retired validator cannot freeze the walk.
    active_latest: HashMap<Validator, BlockHash>,
    /// A block at or below this height is unreachable from the restored DAG
    /// and GC admits it without the finalized / moved-past gates — see
    /// `below_restore_floor`. `None` if no LFS restore has recorded a floor.
    restore_floor: Option<i64>,
}

impl Pass {
    fn completed(&self, sweep: &mut GcSweep) {
        if !self.conf.enable_block_store_gc {
            return;
        }
        if self.retry_cursor.is_some() {
            metrics::counter!("block_store_gc_partial_passes_total").increment(1);
            return;
        }
        self.report
            .publish(self.floor.block_number, &mut sweep.last_warning);
    }
}

#[derive(Default)]
enum Phase {
    #[default]
    Idle,
    Discover(Pass),
    FindMinimum {
        pass: Pass,
        cursor: Option<Vec<u8>>,
        minimum: Option<i64>,
        /// True once the walk has observed a below-restore-floor candidate
        /// in this pass. Those candidates do not contribute to `minimum` —
        /// they do not need the moved-past guard — but they do require the
        /// Delete phase to run so the retry-queue entries and bodies clear.
        has_below_floor: bool,
    },
    Delete {
        pass: Pass,
        moved_past: Option<HashSet<BlockHash>>,
        cursor: Option<Vec<u8>>,
    },
}

fn cached_floor(dag: &KeyValueDagRepresentation) -> Result<Option<Floor>, KvStoreError> {
    let Some(hash) = dag.get_cached_floor(&dag.last_finalized_block())? else {
        return Ok(None);
    };
    let block_number = dag.block_number_unsafe(&hash)?;
    Ok(Some(Floor { hash, block_number }))
}

/// Floor anchor for a body-GC pass: the lowest floor among the local LFB
/// floor and every block an active validator's next block can cite.
///
/// Validating a block reads bodies down to `floor - deploy_lifespan` for each
/// of its settled floors, and those include every parent's own floor. A
/// parent's floor trails its height by the finality lag when it was proposed,
/// so no height margin bounds it. What bounds it is the justification: an
/// active validator's next block cites, for each sender, a block at or above
/// the one its latest message justifies, because its view only grows and
/// `justification_regressions` rejects a regressed justification. The anchor
/// therefore takes each active latest message, each block it justifies, and
/// every block of a justified sender from the lowest justified one up to
/// that sender's latest.
///
/// A block this node does not hold, or holds without a cached floor, is
/// skipped: a restore discards a floor that names history it did not
/// download, so either way the reads lie below what this node holds and no
/// retention can serve them.
///
/// Placeholder slots (a bonded validator that has never proposed) hold the
/// genesis hash under another sender and are skipped, so they cannot anchor
/// the pass at genesis and freeze body-GC forever.
pub(super) fn lowest_citable_floor(
    dag: &KeyValueDagRepresentation,
    local_floor: Floor,
    active_latest: &HashMap<Validator, BlockHash>,
) -> Result<(Floor, Option<Witness>), KvStoreError> {
    let mut lowest = local_floor;
    let mut witness = None;
    let mut lowest_justified: HashMap<Validator, i32> = HashMap::new();
    for (validator, hash) in active_latest {
        let Some(latest) = dag.own_testimony(validator, hash)? else {
            continue;
        };
        lower_to_floor_of(
            dag,
            hash,
            &mut lowest,
            &mut witness,
            Source::ActiveLatest,
            &latest,
        )?;
        for justification in &latest.justifications {
            let Some(justified) =
                dag.own_testimony(&justification.validator, &justification.latest_block_hash)?
            else {
                continue;
            };
            lower_to_floor_of(
                dag,
                &justification.latest_block_hash,
                &mut lowest,
                &mut witness,
                Source::Justification,
                &justified,
            )?;
            lowest_justified
                .entry(justification.validator.clone())
                .and_modify(|sequence| *sequence = (*sequence).min(justified.sequence_number))
                .or_insert(justified.sequence_number);
        }
    }
    for (sender, from_sequence) in lowest_justified {
        let mut cursor = dag.latest_message_hash(&sender);
        while let Some(hash) = cursor {
            let Some(block) = dag.own_testimony(&sender, &hash)? else {
                break;
            };
            if block.sequence_number < from_sequence {
                break;
            }
            lower_to_floor_of(
                dag,
                &hash,
                &mut lowest,
                &mut witness,
                Source::SenderHistory,
                &block,
            )?;
            cursor = dag.self_justification(&hash)?;
        }
    }
    Ok((lowest, witness))
}

fn lower_to_floor_of(
    dag: &KeyValueDagRepresentation,
    block_hash: &BlockHash,
    lowest: &mut Floor,
    witness: &mut Option<Witness>,
    source: Source,
    block: &BlockMetadata,
) -> Result<(), KvStoreError> {
    let Some(floor_hash) = dag.get_cached_floor(block_hash)? else {
        return Ok(());
    };
    let block_number = dag.block_number_unsafe(&floor_hash)?;
    let candidate = || Witness {
        source,
        sender: block.sender.clone(),
        height: block.block_number,
    };
    if block_number < lowest.block_number {
        *witness = Some(candidate());
        *lowest = Floor {
            hash: floor_hash,
            block_number,
        };
    } else if block_number == lowest.block_number
        && witness.as_ref().is_some_and(|old| candidate() < *old)
    {
        *witness = Some(candidate());
    }
    Ok(())
}

/// A pre-pass peek at the floor to drive the async active-validator filter
/// before `run_turn` enters its state machine. Deliberately loose: a different
/// floor computed by `start_pass` later in the same tick is harmless, because
/// the filter's over-approximation (every validator bonded at either floor)
/// is still a superset of the retention-safe answer.
fn preliminary_floor(storage: &BlockDagKeyValueStorage) -> Result<Option<Floor>, KvStoreError> {
    cached_floor(&storage.get_representation()?)
}

fn start_pass(
    storage: &BlockDagKeyValueStorage,
    store: &DagGcStore,
    conf: &CasperShardConf,
    active_latest: HashMap<Validator, BlockHash>,
) -> Result<Option<Pass>, KvStoreError> {
    let preliminary = storage.get_representation()?;
    let Some(floor) = cached_floor(&preliminary)? else {
        return Ok(None);
    };
    // The deepest block an honest validator can legally be asked to
    // judge sits at `max_parent_depth + depth_buffer + deploy_lifespan`
    // below LFB — see the derivation in
    // `rspace_history_horizon.rs:lfs_min_block_number`:
    // `Validate::block_summary`'s expiry scan starts from
    // `max_block_number(parents) + 1 - deploy_lifespan`, with the
    // parents themselves `max_parent_depth` behind, and the buffer
    // widens the window to tolerate concurrent floor advancement. The
    // mergeable-only GC survived with the narrower `max_parent_depth +
    // depth_buffer` because mergeable channels are a per-block state
    // entry, not read by scan walks. Body pruning is not: the
    // proposer's prior-rejection walk (interpreter_util.rs:1709) and
    // every walk that fetches a block body across the deploy-lifespan
    // window reach this deeper floor. Pruning inside the window stalls
    // the chain ("last state: Pending, rejection_count=0" deploys in
    // CI). Scale the body prune horizon to match the deepest honest
    // walk when body-store GC is enabled; keep the narrower
    // mergeable-only depth when it is off so the mergeable-channel
    // behavior does not regress.
    let depth = super::retention_depth(conf);
    // Body-GC anchors on the lowest floor a block this node may still judge
    // can cite, not on the local LFB. See `lowest_citable_floor` for the
    // derivation. Mergeable-only passes keep the local LFB — merges run
    // against the local view and do not reach into stale validators'
    // deploy-lifespan windows.
    let floor = if conf.enable_block_store_gc {
        lowest_citable_floor(&preliminary, floor, &active_latest)?.0
    } else {
        floor
    };
    let state = store.reserve_discovery(floor.block_number.saturating_sub(depth))?;
    drop(preliminary);
    let dag = storage.get_representation()?;
    let Some(fresh_local_floor) = cached_floor(&dag)? else {
        return Ok(None);
    };
    let local = fresh_local_floor.block_number;
    let (floor, witness) = if conf.enable_block_store_gc {
        lowest_citable_floor(&dag, fresh_local_floor, &active_latest)?
    } else {
        (fresh_local_floor, None)
    };
    // `active_latest` was computed by the caller — bonded in PoS at the floor
    // state, not slashed, not unbonded. A validator the chain has retired
    // would otherwise freeze the walk at the slot they left, and with #1010's
    // shared loop that freeze now wedges block-body deletion too.
    Ok(Some(Pass {
        dag,
        report: Report::new(local, witness, depth),
        floor,
        conf: conf.clone(),
        target: state.claimed_ceiling.unwrap_or(-1),
        discovery_start: state
            .completed_ceiling
            .map_or(0, |height| height.saturating_add(1)),
        discovery_cursor: state.cursor,
        retry_cursor: store.retry_cursor()?,
        active_latest,
        restore_floor: store.restore_floor()?,
    }))
}

fn run_turn<F>(
    sweep: &mut GcSweep,
    storage: &BlockDagKeyValueStorage,
    blocks: &KeyValueBlockStore,
    conf: &CasperShardConf,
    effective_anchor: &AtomicI64,
    active_latest: &HashMap<Validator, BlockHash>,
    delete: &mut F,
    page: usize,
) -> Result<GcProgress, KvStoreError>
where
    F: FnMut(&BlockMessage) -> Result<bool, KvStoreError>,
{
    let store = storage.gc_store();
    let mut deleted = 0;
    let mut blocks_deleted = 0;
    loop {
        match std::mem::take(&mut sweep.phase) {
            // `active_latest` is cloned on the Idle→Discover transition only.
            // Subsequent turns read it from the Pass struct, ignoring the
            // argument. This keeps callers from having to peek at the phase
            // to decide whether to compute it; they always pass, we only
            // clone when starting.
            Phase::Idle => match start_pass(storage, &store, conf, active_latest.clone())? {
                Some(pass) => sweep.phase = Phase::Discover(pass),
                None => {
                    metrics::counter!("mergeable_channels_gc_floor_deferred").increment(1);
                    if conf.enable_block_store_gc {
                        metrics::counter!("block_store_gc_deferred_total", "reason" => "missing_floor").increment(1);
                    }
                    tracing::warn!("mergeable-channel GC deferred: last finalized block has no persisted floor");
                    sweep.pending_len = 0;
                    return Ok(GcProgress::Complete {
                        deleted: 0,
                        blocks_deleted: 0,
                    });
                }
            },
            Phase::Discover(mut pass) => {
                if pass.discovery_start <= pass.target {
                    let rows = pass.dag.scan_height_range(
                        pass.discovery_start,
                        pass.target,
                        true,
                        pass.discovery_cursor.as_deref(),
                        page,
                    )?;
                    let discovered = rows
                        .rows
                        .iter()
                        .map(|hash| Ok((hash.clone(), pass.dag.block_number_unsafe(hash)?)))
                        .collect::<Result<Vec<_>, KvStoreError>>()?;
                    let completed = rows.next.is_none().then_some(pass.target);
                    store.commit_discovery_page(&discovered, rows.next.clone(), completed)?;
                    if let Some(next) = rows.next {
                        pass.discovery_cursor = Some(next);
                        sweep.phase = Phase::Discover(pass);
                        return Ok(GcProgress::Yielded {
                            deleted,
                            blocks_deleted,
                        });
                    }
                }
                let cursor = pass.retry_cursor.clone();
                sweep.phase = Phase::FindMinimum {
                    pass,
                    cursor,
                    minimum: None,
                    has_below_floor: false,
                };
            }
            Phase::FindMinimum {
                mut pass,
                cursor,
                mut minimum,
                mut has_below_floor,
            } => {
                let rows = store.retry_page(cursor.as_deref(), page)?;
                for (hash, height) in rows.rows {
                    pass.report.observe(height);
                    if !pass.dag.contains(&hash)? {
                        if store.drop_unfinalized(&hash)? {
                            metrics::counter!("mergeable_channels_gc_dropped_unfinalized")
                                .increment(1);
                        }
                        continue;
                    }
                    // A below-floor candidate is deletable without consulting
                    // the finalized or moved-past gates (see `below_restore_floor`).
                    // It also must not drag `minimum` down: the moved-past walk
                    // cannot reach it, and lowering the walk here would freeze
                    // the pass on the same gap that stranded it originally.
                    if super::below_restore_floor(&pass.dag, &hash, pass.restore_floor)? {
                        has_below_floor = true;
                        continue;
                    }
                    if !pass.dag.is_finalized(&hash)? {
                        if store.drop_unfinalized(&hash)? {
                            metrics::counter!("mergeable_channels_gc_dropped_unfinalized")
                                .increment(1);
                        }
                        continue;
                    }
                    if let Some(reason) = super::retention_before_ancestry(
                        &pass.dag,
                        &hash,
                        &pass.floor,
                        &pass.conf,
                        pass.restore_floor,
                    )? {
                        pass.report.retain(reason, height);
                    } else {
                        let height = pass.dag.block_number_unsafe(&hash)?;
                        minimum = Some(minimum.map_or(height, |lowest| lowest.min(height)));
                    }
                }
                if let Some(next) = rows.next {
                    sweep.phase = Phase::FindMinimum {
                        pass,
                        cursor: Some(next),
                        minimum,
                        has_below_floor,
                    };
                    return Ok(GcProgress::Yielded {
                        deleted,
                        blocks_deleted,
                    });
                }
                let moved_past = match minimum {
                    Some(min) => {
                        super::moved_past_by_every_validator(&pass.dag, &pass.active_latest, min)?
                    }
                    None if has_below_floor => None,
                    None => {
                        store.finish_retry_page(None)?;
                        sweep.pending_len = 0;
                        pass.completed(sweep);
                        return Ok(GcProgress::Complete {
                            deleted,
                            blocks_deleted,
                        });
                    }
                };
                let cursor = pass.retry_cursor.clone();
                // Advance the effective-anchor atomic before any body
                // deletion in the pass. If the atomic advances AFTER the
                // first body is deleted, a walker that lands on the
                // missing body during the window reads anchor=0 and
                // `guard_deferral` promotes to BlockException — the
                // failure PR #1010's integration tests surfaced.
                // `fetch_max` is monotone; a crash mid-pass leaves the
                // atomic at `pass.target` without the matching metadata
                // eviction (the latter runs at Complete), which is the
                // valid state "anchor advanced, pruning not yet
                // finished".
                if pass.conf.enable_block_store_gc && pass.target >= 0 {
                    effective_anchor.fetch_max(pass.target, Ordering::Release);
                }
                pass.report.retained = Default::default();
                sweep.phase = Phase::Delete {
                    pass,
                    moved_past,
                    cursor,
                };
            }
            Phase::Delete {
                mut pass,
                moved_past,
                cursor,
            } => {
                let rows = store.retry_page(cursor.as_deref(), page)?;
                let mut collected = 0;
                for (hash, height) in rows.rows {
                    if !pass.dag.contains(&hash)? {
                        continue;
                    }
                    if let Some(reason) = super::retention_reason(
                        &pass.dag,
                        &hash,
                        &pass.floor,
                        &pass.conf,
                        moved_past.as_ref(),
                        pass.restore_floor,
                    )? {
                        pass.report.retain(reason, height);
                        continue;
                    }
                    // Label collections that arrived via the restore-floor
                    // short-circuit so operators chasing #1134 symptoms can
                    // confirm the new path is firing. The extra lookup is
                    // one block_number_unsafe per accepted candidate — cheap
                    // against the delete work it tags.
                    if super::below_restore_floor(&pass.dag, &hash, pass.restore_floor)? {
                        metrics::counter!("mergeable_channels_gc_below_floor_collected")
                            .increment(1);
                    }
                    collected += 1;
                    if let Some(block) = blocks.get(&hash)? {
                        if delete(&block)? {
                            deleted += 1;
                        }
                        // At this horizon no honest validator can still cite
                        // the block (every active validator has moved past it,
                        // and it sits more than `max_parent_depth +
                        // mergeable_channels_gc_depth_buffer` below the
                        // finalized floor), so the stored body is unreachable
                        // too. Equivocation-detector and other missing-body
                        // read sites already treat `None` as "skip", so
                        // dropping it here does not change any honest-path
                        // verdict — only a byzantine block that cites across
                        // this horizon can observe the deletion.
                        let is_genesis = block.header.parents_hash_list.is_empty();
                        if pass.conf.enable_block_store_gc
                            && !is_genesis
                            && blocks.discard_stored(&hash)?
                        {
                            blocks_deleted += 1;
                        }
                    }
                    store.remove_retry(&hash)?;
                }
                sweep.pending_len = collected;
                pass.report.deleted += blocks_deleted;
                store.finish_retry_page(rows.next.as_deref())?;
                match rows.next {
                    Some(next) => {
                        sweep.phase = Phase::Delete {
                            pass,
                            moved_past,
                            cursor: Some(next),
                        };
                        return Ok(GcProgress::Yielded {
                            deleted,
                            blocks_deleted,
                        });
                    }
                    None => {
                        sweep.pending_len = 0;
                        // All bodies in this pass are deleted. Persist the
                        // advanced anchor so a restart resumes with
                        // `guard_deferral` already permissive. Metadata is
                        // left in the in-memory window (refresh_window
                        // handles that on its own timing); evicting it here
                        // would force downstream walks into disk fallback
                        // for every reference to below-cutoff state, which
                        // surfaced as test-patience timeouts in CI.
                        if pass.conf.enable_block_store_gc && pass.target >= 0 {
                            storage.gc_store().advance_effective_anchor(pass.target)?;
                        }
                        pass.completed(sweep);
                        return Ok(GcProgress::Complete {
                            deleted,
                            blocks_deleted,
                        });
                    }
                }
            }
        }
    }
}

#[cfg(any(test, feature = "test-utils"))]
pub fn collect_garbage_with<F>(
    sweep: &mut GcSweep,
    storage: &BlockDagKeyValueStorage,
    blocks: &KeyValueBlockStore,
    conf: &CasperShardConf,
    effective_anchor: &AtomicI64,
    active_latest: &HashMap<Validator, BlockHash>,
    delete: &mut F,
) -> Result<GcProgress, KvStoreError>
where
    F: FnMut(&BlockMessage) -> Result<bool, KvStoreError>,
{
    let result = run_turn(
        sweep,
        storage,
        blocks,
        conf,
        effective_anchor,
        active_latest,
        delete,
        GC_PAGE_SIZE,
    );
    if result.is_err() {
        sweep.phase = Phase::Idle;
        sweep.pending_len = 0;
    }
    result
}

pub async fn collect_garbage(
    sweep: &mut GcSweep,
    storage: &BlockDagKeyValueStorage,
    blocks: &KeyValueBlockStore,
    runtime: &Arc<RuntimeManager>,
    conf: &CasperShardConf,
    effective_anchor: &AtomicI64,
) -> Result<GcProgress, KvStoreError> {
    let started = std::time::Instant::now();
    // Compute the chain-active latest-message set once per tick. Cost: one PoS
    // `compute_bonds` + one `get_active_validators` (microseconds against a
    // warm cache), vs. the alternative of threading async-ness through the
    // entire state machine so start_pass can run it internally. Only Idle→
    // Discover transitions actually consume it; later turns read the stored
    // copy in `Pass`.
    let count_error = |_: &KvStoreError| {
        if conf.enable_block_store_gc {
            metrics::counter!("block_store_gc_errors_total").increment(1);
        }
    };
    let active_latest = match preliminary_floor(storage).inspect_err(count_error)? {
        Some(floor) => {
            match active_latest_messages(
                &storage.get_representation().inspect_err(count_error)?,
                blocks,
                runtime,
                &floor,
            )
            .await
            {
                Ok(active) => active,
                Err(e) => {
                    if conf.enable_block_store_gc {
                        metrics::counter!("block_store_gc_deferred_total", "reason" => "active_set").increment(1);
                    }
                    tracing::warn!(
                        "mergeable-channel GC: active-validator filter failed ({}); skipping tick",
                        e
                    );
                    return Ok(GcProgress::Complete {
                        deleted: 0,
                        blocks_deleted: 0,
                    });
                }
            }
        }
        None => HashMap::new(),
    };
    let result = run_turn(
        sweep,
        storage,
        blocks,
        conf,
        effective_anchor,
        &active_latest,
        &mut |block| {
            runtime
                .delete_mergeable_channels(
                    &block.body.state.post_state_hash,
                    block.sender.clone(),
                    block.seq_num,
                )
                .map_err(|error| KvStoreError::IoError(error.to_string()))
        },
        GC_PAGE_SIZE,
    );
    if let Err(error) = &result {
        count_error(error);
        sweep.phase = Phase::Idle;
        sweep.pending_len = 0;
    }
    if let Ok(progress) = result.as_ref() {
        let (deleted, blocks_deleted) = match progress {
            GcProgress::Yielded {
                deleted,
                blocks_deleted,
            }
            | GcProgress::Complete {
                deleted,
                blocks_deleted,
            } => (*deleted, *blocks_deleted),
        };
        metrics::counter!("mergeable_channels_gc_deleted").increment(deleted as u64);
        metrics::counter!("block_store_gc_deleted").increment(blocks_deleted as u64);
        if matches!(progress, GcProgress::Yielded { .. }) {
            metrics::counter!("mergeable_channels_gc_yields").increment(1);
        }
    }
    metrics::gauge!("mergeable_channels_gc_active_candidates").set(sweep.pending_len as f64);
    metrics::histogram!("mergeable_channels_gc.turn.time").record(started.elapsed().as_secs_f64());
    result
}

#[cfg(test)]
mod tests {
    use block_storage::rust::dag::block_dag_key_value_storage::InsertMode;
    use models::rust::block_implicits::get_random_block;
    use models::rust::casper::protocol::casper_message::Justification;
    use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;

    use super::*;

    fn hash(n: u8) -> BlockHash { vec![n; 32].into() }

    fn two_row_turn<'a>(
        storage: &'a BlockDagKeyValueStorage,
        blocks: &'a KeyValueBlockStore,
        conf: &'a CasperShardConf,
        active: &'a HashMap<Validator, BlockHash>,
    ) -> impl Fn(&mut GcSweep) -> GcProgress + 'a {
        let anchor = AtomicI64::new(0);
        move |sweep| {
            run_turn(
                sweep,
                storage,
                blocks,
                conf,
                &anchor,
                active,
                &mut |_| Ok(true),
                2,
            )
            .unwrap()
        }
    }

    fn finish(turn: impl Fn(&mut GcSweep) -> GcProgress, sweep: &mut GcSweep) {
        for _ in 0..100 {
            if matches!(turn(sweep), GcProgress::Complete { .. }) {
                return;
            }
        }
        panic!("GC did not complete");
    }

    fn gc_metrics(recorder: &metrics_util::debugging::DebuggingRecorder) -> HashMap<String, f64> {
        use metrics_util::debugging::DebugValue;
        recorder
            .snapshotter()
            .snapshot()
            .into_vec()
            .into_iter()
            .filter(|(key, ..)| key.key().name().starts_with("block_store_gc_"))
            .map(|(key, _, _, value)| {
                let mut name = key.key().name().to_owned();
                for label in key.key().labels() {
                    assert_eq!(label.key(), "reason");
                    name.push('/');
                    name.push_str(label.value());
                }
                let value = match value {
                    DebugValue::Counter(n) => n as f64,
                    DebugValue::Gauge(n) => n.into_inner(),
                    DebugValue::Histogram(_) => panic!("unexpected histogram"),
                };
                (name, value)
            })
            .collect()
    }

    #[tokio::test]
    async fn an_empty_scan_and_the_strict_body_window_have_distinct_samples() {
        let (storage, blocks, mut conf, _) = linear_chain_with_block_store(true).await;
        conf.max_parent_depth = 15;
        conf.mergeable_channels_gc_depth_buffer = 10;
        conf.deploy_lifespan = 300;
        let recorder = metrics_util::debugging::DebuggingRecorder::new();
        let _guard = metrics::set_default_local_recorder(&recorder);
        let mut sweep = GcSweep::new();
        let collect = |sweep: &mut GcSweep| {
            run_turn(
                sweep,
                &storage,
                &blocks,
                &conf,
                &AtomicI64::new(0),
                &all_as_active_latest(&storage),
                &mut |_| Ok(true),
                GC_PAGE_SIZE,
            )
            .unwrap()
        };
        assert!(matches!(collect(&mut sweep), GcProgress::Complete {
            blocks_deleted: 0,
            ..
        }));
        let empty = gc_metrics(&recorder);
        assert_eq!(empty["block_store_gc_retry_entries"], 0.0);
        assert_eq!(empty["block_store_gc_oldest_retry_height"], -1.0);
        assert!(sweep.last_warning.is_none());

        put(&storage, &blocks, hash(21), 329, vec![hash(20)]);
        finalize_with_floor(&storage, 21).await;
        assert!(matches!(collect(&mut sweep), GcProgress::Complete {
            blocks_deleted: 3,
            ..
        }));
        let sample = gc_metrics(&recorder);
        assert_eq!(sample["block_store_gc_retention_depth"], 325.0);
        assert_eq!(
            sample["block_store_gc_retained_total/retention_window"],
            1.0
        );
        assert!(blocks.get(&hash(3)).unwrap().is_none());
        assert!(blocks.get(&hash(4)).unwrap().is_some());
        assert_eq!(queued(&storage), HashSet::from([hash(4)]));
    }

    #[tokio::test]
    async fn the_next_old_view_limits_collection_after_the_first_signer_leaves() {
        let (storage, blocks, _, _) = linear_chain_with_block_store(true).await;
        for n in [8u8, 14] {
            let mut signer = template();
            signer.sender = vec![n; 65].into();
            signer.block_hash = side(n);
            signer.body.state.block_number = i64::from(n);
            signer.header.parents_hash_list = vec![hash(n - 1)];
            blocks.put(side(n), &signer).unwrap();
            drop(storage.insert(&signer, InsertMode::Normal).unwrap());
            storage
                .get_representation()
                .unwrap()
                .put_cached_floor(side(n), hash(n - 2))
                .unwrap();
        }
        let dag = storage.get_representation().unwrap();
        let mut active = all_as_active_latest(&storage);
        for n in [8u8, 14] {
            let (floor, limiting) =
                lowest_citable_floor(&dag, cached_floor(&dag).unwrap().unwrap(), &active).unwrap();
            assert_eq!(floor.hash, hash(n - 2));
            let signer = limiting.unwrap();
            assert!(matches!(signer.source, Source::ActiveLatest));
            assert_eq!(signer.height, i64::from(n));
            assert_eq!(active.remove(&signer.sender), Some(side(n)));
        }
        let (floor, limiting) =
            lowest_citable_floor(&dag, cached_floor(&dag).unwrap().unwrap(), &active).unwrap();
        assert_eq!(floor.hash, hash(20));
        assert!(limiting.is_none());
    }

    #[tokio::test]
    async fn a_pinned_pass_reports_all_pages_even_when_no_candidate_reaches_ancestry() {
        let (storage, blocks, mut conf, _) = linear_chain_with_block_store(true).await;
        conf.deploy_lifespan = 4;
        storage.gc_store().reserve_discovery(12).unwrap();
        let mut silent = template();
        silent.sender = vec![2; 65].into();
        silent.block_hash = side(14);
        silent.body.state.block_number = 14;
        silent.header.parents_hash_list = vec![hash(13)];
        blocks.put(silent.block_hash.clone(), &silent).unwrap();
        drop(storage.insert(&silent, InsertMode::Normal).unwrap());
        storage
            .get_representation()
            .unwrap()
            .put_cached_floor(side(14), hash(12))
            .unwrap();
        let active = all_as_active_latest(&storage);
        let mut sweep = GcSweep::new();
        let turn = two_row_turn(&storage, &blocks, &conf, &active);
        finish(&turn, &mut sweep);
        assert!(blocks.get(&hash(3)).unwrap().is_none());
        assert!(blocks.get(&hash(4)).unwrap().is_some());
        let before = queued(&storage);
        assert_eq!(before, (4..=12).map(hash).collect());

        let recorder = metrics_util::debugging::DebuggingRecorder::new();
        let _guard = metrics::set_default_local_recorder(&recorder);
        assert!(matches!(turn(&mut sweep), GcProgress::Yielded { .. }));
        assert!(gc_metrics(&recorder).is_empty());
        finish(&turn, &mut sweep);
        assert_eq!(queued(&storage), before);
        let values = gc_metrics(&recorder);
        assert_eq!(values["block_store_gc_passes_total"], 1.0);
        assert_eq!(values["block_store_gc_local_floor"], 20.0);
        assert_eq!(values["block_store_gc_effective_floor"], 12.0);
        assert_eq!(values["block_store_gc_floor_lag"], 8.0);
        assert_eq!(values["block_store_gc_retention_depth"], 8.0);
        assert_eq!(values["block_store_gc_retry_entries"], 9.0);
        assert_eq!(values["block_store_gc_oldest_retry_height"], 4.0);
        assert_eq!(values["block_store_gc_retained_total/stale_view"], 8.0);
        assert_eq!(
            values["block_store_gc_retained_total/retention_window"],
            1.0
        );
        assert!(values["block_store_gc_last_completed_timestamp_seconds"] > 0.0);
        let warning = sweep.last_warning.expect("stale view warning");
        finish(&turn, &mut sweep);
        assert_eq!(sweep.last_warning, Some(warning));
    }

    #[tokio::test]
    async fn a_retry_suffix_does_not_replace_a_complete_pass_sample() {
        let (storage, blocks, mut conf, _) = linear_chain_with_block_store(true).await;
        conf.deploy_lifespan = 4;
        let active = all_as_active_latest(&storage);
        let mut sweep = GcSweep::new();
        let recorder = metrics_util::debugging::DebuggingRecorder::new();
        let _guard = metrics::set_default_local_recorder(&recorder);
        let turn = two_row_turn(&storage, &blocks, &conf, &active);
        assert!(
            (0..100).any(|_| matches!(turn(&mut sweep), GcProgress::Yielded { .. })
                && matches!(sweep.phase, Phase::Delete { .. }))
        );
        assert!(storage.gc_store().retry_cursor().unwrap().is_some());
        sweep = GcSweep::new();
        finish(&turn, &mut sweep);
        let partial = gc_metrics(&recorder);
        assert_eq!(partial["block_store_gc_partial_passes_total"], 1.0);
        assert!(!partial.contains_key("block_store_gc_retry_entries"));
        finish(&turn, &mut sweep);
        let complete = gc_metrics(&recorder);
        assert_eq!(complete["block_store_gc_retry_entries"], 1.0);
        assert_eq!(complete["block_store_gc_oldest_retry_height"], 12.0);
        assert_eq!(
            complete["block_store_gc_retained_total/retention_window"],
            1.0
        );
    }

    fn template() -> BlockMessage {
        get_random_block(
            Some(0),
            Some(0),
            None,
            None,
            Some(vec![1; 65].into()),
            None,
            Some(0),
            Some(vec![]),
            Some(vec![]),
            Some(vec![]),
            Some(vec![]),
            Some(vec![]),
            None,
            None,
        )
    }

    async fn open() -> (BlockDagKeyValueStorage, KeyValueBlockStore) {
        let mut manager = InMemoryStoreManager::new();
        let storage = BlockDagKeyValueStorage::new_with_hot_window(&mut manager, 2)
            .await
            .unwrap();
        let blocks = KeyValueBlockStore::create_from_kvm(&mut manager)
            .await
            .unwrap();
        (storage, blocks)
    }

    /// All latest-messages-as-active. Pre-filter view used by tests that
    /// exercise the state machine in isolation from PoS. Production threads
    /// `active_latest_messages` through the `collect_garbage` entry.
    fn all_as_active_latest(storage: &BlockDagKeyValueStorage) -> HashMap<Validator, BlockHash> {
        let dag = storage.get_representation().unwrap();
        dag.latest_message_hashes()
            .iter()
            .map(|(v, h)| (v.clone(), h.clone()))
            .collect()
    }

    /// Runs turns until the pass completes, replacing the sweep once mid-way
    /// through deletion, and returns the hashes `delete` saw.
    fn run_to_completion(
        storage: &BlockDagKeyValueStorage,
        blocks: &KeyValueBlockStore,
        conf: &CasperShardConf,
        page: usize,
    ) -> HashSet<BlockHash> {
        let mut sweep = GcSweep::new();
        let mut deleted = HashSet::new();
        let mut restarted = false;
        let effective_anchor = AtomicI64::new(0);
        let active_latest = all_as_active_latest(storage);
        for _ in 0..1_000 {
            let progress = run_turn(
                &mut sweep,
                storage,
                blocks,
                conf,
                &effective_anchor,
                &active_latest,
                &mut |block| {
                    assert!(
                        deleted.insert(block.block_hash.clone()),
                        "candidate must not be deleted twice"
                    );
                    Ok(true)
                },
                page,
            )
            .unwrap();
            if !restarted && matches!(sweep.phase, Phase::Delete { .. }) {
                sweep = GcSweep::new();
                restarted = true;
            }
            if matches!(progress, GcProgress::Complete { .. }) {
                assert!(
                    restarted,
                    "the pass must have been interrupted mid-deletion"
                );
                assert!(matches!(sweep.phase, Phase::Idle));
                return deleted;
            }
        }
        panic!("GC did not complete");
    }

    fn reference(
        storage: &BlockDagKeyValueStorage,
        candidates: &[BlockHash],
        floor: &Floor,
        conf: &CasperShardConf,
    ) -> HashSet<BlockHash> {
        let dag = storage.get_representation().unwrap();
        let active = all_as_active_latest(storage);
        let moved = super::super::moved_past_by_every_validator(&dag, &active, 0).unwrap();
        candidates
            .iter()
            .filter(|hash| {
                super::super::is_safe_to_delete(&dag, hash, floor, conf, moved.as_ref(), None)
                    .unwrap()
            })
            .cloned()
            .collect()
    }

    #[tokio::test]
    async fn gc_resumes_after_restart_and_matches_reference_on_cold_history() {
        let (storage, blocks) = open().await;
        let mut block = template();
        for n in 0..=20 {
            block.block_hash = hash(n);
            block.body.state.block_number = i64::from(n);
            block.seq_num = i32::from(n);
            block.header.parents_hash_list = if n == 0 { vec![] } else { vec![hash(n - 1)] };
            blocks.put(block.block_hash.clone(), &block).unwrap();
            let mode = if n == 0 {
                InsertMode::Approved
            } else {
                InsertMode::Normal
            };
            drop(storage.insert(&block, mode).unwrap());
        }
        storage
            .record_directly_finalized(hash(20), 1.0, |_| async { Ok(()) })
            .await
            .unwrap();
        let dag = storage.get_representation().unwrap();
        dag.put_cached_floor(hash(20), hash(20)).unwrap();
        assert!(dag.resident_counts().blocks < 21);
        drop(dag);
        let conf = super::super::tests::conf();
        let all: Vec<_> = (0..=20).map(hash).collect();
        let expected = reference(&storage, &all, &super::super::tests::floor_at(20), &conf);
        assert!(!expected.is_empty());

        assert_eq!(run_to_completion(&storage, &blocks, &conf, 3), expected);
    }

    #[tokio::test]
    async fn gc_matches_reference_on_a_three_validator_dag_with_an_orphan() {
        let (storage, blocks) = open().await;
        let id = |height: u8, v: u8| -> BlockHash {
            let mut bytes = vec![7u8; 32];
            bytes[0] = height;
            bytes[1] = v;
            bytes.into()
        };
        let mut block = template();
        let mut put = |hash: BlockHash,
                       height: u8,
                       seq: i32,
                       sender: u8,
                       parents: Vec<BlockHash>,
                       mode: InsertMode| {
            block.block_hash = hash;
            block.body.state.block_number = i64::from(height);
            block.seq_num = seq;
            block.sender = vec![sender; 65].into();
            block.header.parents_hash_list = parents;
            blocks.put(block.block_hash.clone(), &block).unwrap();
            drop(storage.insert(&block, mode).unwrap());
        };
        put(hash(0), 0, 0, 10, vec![], InsertMode::Approved);
        let mut all = vec![hash(0)];
        for height in 1..=30u8 {
            for v in 0..3u8 {
                let parents = if height == 1 {
                    vec![hash(0)]
                } else {
                    (0..3).map(|o| id(height - 1, o)).collect()
                };
                put(
                    id(height, v),
                    height,
                    i32::from(height),
                    10 + v,
                    parents,
                    InsertMode::Normal,
                );
                all.push(id(height, v));
            }
            if height == 10 {
                put(id(10, 9), 10, 10, 10, vec![id(9, 0)], InsertMode::Normal);
                all.push(id(10, 9));
            }
        }
        storage
            .record_directly_finalized(id(28, 0), 1.0, |_| async { Ok(()) })
            .await
            .unwrap();
        let dag = storage.get_representation().unwrap();
        dag.put_cached_floor(id(28, 0), id(25, 0)).unwrap();
        assert!(dag.resident_counts().blocks < 20);
        drop(dag);
        let conf = super::super::tests::conf();
        let floor = Floor {
            hash: id(25, 0),
            block_number: 25,
        };
        let expected = reference(&storage, &all, &floor, &conf);
        assert_eq!(
            expected.len(),
            61,
            "genesis plus heights 1..=20, three each"
        );
        assert!(!expected.contains(&id(10, 9)), "the orphan never finalizes");

        assert_eq!(run_to_completion(&storage, &blocks, &conf, 3), expected);
    }

    fn queued(storage: &BlockDagKeyValueStorage) -> HashSet<BlockHash> {
        storage
            .gc_store()
            .retry_page(None, GC_PAGE_SIZE)
            .unwrap()
            .rows
            .into_iter()
            .map(|(hash, _)| hash)
            .collect()
    }

    fn side(n: u8) -> BlockHash { vec![100 + n; 32].into() }

    fn put(
        storage: &BlockDagKeyValueStorage,
        blocks: &KeyValueBlockStore,
        hash: BlockHash,
        height: i64,
        parents: Vec<BlockHash>,
    ) {
        let mut block = template();
        block.block_hash = hash;
        block.body.state.block_number = height;
        block.seq_num = height as i32;
        block.header.parents_hash_list = parents;
        blocks.put(block.block_hash.clone(), &block).unwrap();
        let mode = if height == 0 {
            InsertMode::Approved
        } else {
            InsertMode::Normal
        };
        drop(storage.insert(&block, mode).unwrap());
    }

    async fn finalize_with_floor(storage: &BlockDagKeyValueStorage, tip: u8) {
        storage
            .record_directly_finalized(hash(tip), 1.0, |_| async { Ok(()) })
            .await
            .unwrap();
        storage
            .get_representation()
            .unwrap()
            .put_cached_floor(hash(tip), hash(tip))
            .unwrap();
    }

    #[tokio::test]
    async fn gc_drops_never_finalized_orphans_from_the_retry_queue() {
        let (storage, blocks) = open().await;
        for n in 0..=20u8 {
            let parents = if n == 0 { vec![] } else { vec![hash(n - 1)] };
            put(&storage, &blocks, hash(n), i64::from(n), parents);
            if (1..=15).contains(&n) {
                put(&storage, &blocks, side(n), i64::from(n), vec![hash(n - 1)]);
            }
        }
        finalize_with_floor(&storage, 20).await;
        let conf = super::super::tests::conf();

        let deleted = run_to_completion(&storage, &blocks, &conf, 3);

        let orphans: HashSet<_> = (1..=15).map(side).collect();
        assert!(deleted.is_disjoint(&orphans), "an orphan's data is kept");
        assert!(deleted.contains(&hash(10)));
        let queued = queued(&storage);
        assert!(
            queued.is_disjoint(&orphans),
            "a never-finalized orphan leaves the retry queue"
        );
        let dag = storage.get_representation().unwrap();
        for hash in &queued {
            assert!(
                dag.is_finalized(hash).unwrap(),
                "only finalized candidates stay"
            );
        }
    }

    /// Issue #1134, interrupted-LFS case. A prior restore left orphans in
    /// the DAG that never became finalized. A later restore with a higher
    /// lower bound advanced the GC's restore floor over them. Without the
    /// floor, `FindMinimum` drops each from the retry queue via
    /// `drop_unfinalized`, keeping the body (the observed 594 MiB on the
    /// testbed observer). With the floor, the orphans are admitted to
    /// Delete regardless of finalization, their mergeable data is released,
    /// and when body-store GC is on the stored body is dropped too. Orphans
    /// ABOVE the floor keep the pre-fix behaviour: they still require
    /// finalization and leave only the retry-queue entry.
    ///
    /// Orphans here use a distinct sender so they do not read as
    /// equivocations of the main chain (same-sender same-seq-num blocks are
    /// marked invalid, and `scan_height_range` with `valid_only=true` would
    /// skip them before they could reach the retry queue).
    #[tokio::test]
    async fn orphans_below_the_restore_floor_are_collected_and_their_bodies_released() {
        let orphan_sender: models::rust::block_hash::BlockHash = vec![0x77; 65].into();
        let put_orphan = |storage: &BlockDagKeyValueStorage,
                          blocks: &KeyValueBlockStore,
                          hash: BlockHash,
                          height: i64,
                          parents: Vec<BlockHash>| {
            let mut block = template();
            block.block_hash = hash;
            block.sender = orphan_sender.clone();
            block.body.state.block_number = height;
            block.seq_num = height as i32;
            block.header.parents_hash_list = parents;
            blocks.put(block.block_hash.clone(), &block).unwrap();
            drop(storage.insert(&block, InsertMode::Normal).unwrap());
        };

        let (storage, blocks) = open().await;
        for n in 0..=20u8 {
            let parents = if n == 0 { vec![] } else { vec![hash(n - 1)] };
            put(&storage, &blocks, hash(n), i64::from(n), parents);
            if (1..=15).contains(&n) {
                put_orphan(&storage, &blocks, side(n), i64::from(n), vec![hash(n - 1)]);
            }
        }
        finalize_with_floor(&storage, 20).await;
        storage.gc_store().advance_restore_floor(10).unwrap();
        let mut conf = super::super::tests::conf();
        conf.enable_block_store_gc = true;

        let collected = run_to_completion(&storage, &blocks, &conf, 3);

        let below: HashSet<_> = (1..=10).map(side).collect();
        let above: HashSet<_> = (11..=15).map(side).collect();
        for hash in &below {
            assert!(
                collected.contains(hash),
                "a below-floor orphan's mergeable data must be released: {hash:?}",
            );
            assert!(
                blocks.get(hash).unwrap().is_none(),
                "a below-floor orphan's body must be released: {hash:?}",
            );
        }
        for hash in &above {
            assert!(
                !collected.contains(hash),
                "an above-floor orphan still requires finalization: {hash:?}",
            );
            assert!(
                blocks.get(hash).unwrap().is_some(),
                "an above-floor orphan's body is kept: {hash:?}",
            );
        }
        let queued = queued(&storage);
        for hash in below.iter().chain(above.iter()) {
            assert!(
                !queued.contains(hash),
                "neither path leaves an orphan in the retry queue: {hash:?}",
            );
        }
    }

    #[tokio::test]
    async fn an_orphan_finalized_after_it_left_the_queue_is_queued_again_and_collected() {
        let (storage, blocks) = open().await;
        for n in 0..=20u8 {
            let parents = if n == 0 { vec![] } else { vec![hash(n - 1)] };
            put(&storage, &blocks, hash(n), i64::from(n), parents);
            if n == 5 {
                put(&storage, &blocks, side(5), 5, vec![hash(4)]);
                put(&storage, &blocks, side(6), 6, vec![side(5)]);
            }
        }
        finalize_with_floor(&storage, 20).await;
        let conf = super::super::tests::conf();

        let first = run_to_completion(&storage, &blocks, &conf, 3);
        assert!(!first.contains(&side(5)) && !first.contains(&side(6)));
        assert!(!queued(&storage).contains(&side(5)));
        assert!(!queued(&storage).contains(&side(6)));

        put(&storage, &blocks, hash(21), 21, vec![hash(20), side(6)]);
        for n in 22..=30u8 {
            put(&storage, &blocks, hash(n), i64::from(n), vec![hash(n - 1)]);
        }
        finalize_with_floor(&storage, 30).await;
        let queued = queued(&storage);
        assert!(
            queued.contains(&side(5)) && queued.contains(&side(6)),
            "finalization queues a dropped candidate again"
        );
        assert!(
            !storage.gc_store().drop_unfinalized(&side(5)).unwrap(),
            "a finalized candidate is never dropped"
        );

        let second = run_to_completion(&storage, &blocks, &conf, 3);
        assert!(second.contains(&side(5)) && second.contains(&side(6)));
    }

    #[tokio::test]
    async fn a_candidate_whose_body_is_missing_leaves_the_retry_queue() {
        let (storage, blocks) = open().await;
        let mut block = template();
        for n in 0..=20 {
            block.block_hash = hash(n);
            block.body.state.block_number = i64::from(n);
            block.seq_num = i32::from(n);
            block.header.parents_hash_list = if n == 0 { vec![] } else { vec![hash(n - 1)] };
            if n != 5 {
                blocks.put(block.block_hash.clone(), &block).unwrap();
            }
            let mode = if n == 0 {
                InsertMode::Approved
            } else {
                InsertMode::Normal
            };
            drop(storage.insert(&block, mode).unwrap());
        }
        storage
            .record_directly_finalized(hash(20), 1.0, |_| async { Ok(()) })
            .await
            .unwrap();
        storage
            .get_representation()
            .unwrap()
            .put_cached_floor(hash(20), hash(20))
            .unwrap();
        let conf = super::super::tests::conf();

        let deleted = run_to_completion(&storage, &blocks, &conf, 3);

        assert!(!deleted.contains(&hash(5)), "there is no body to delete");
        assert!(deleted.contains(&hash(4)) && deleted.contains(&hash(6)));
        let queued: HashSet<_> = storage
            .gc_store()
            .retry_page(None, GC_PAGE_SIZE)
            .unwrap()
            .rows
            .into_iter()
            .map(|(hash, _)| hash)
            .collect();
        assert!(
            !queued.contains(&hash(5)),
            "a collectable candidate leaves the queue even without a body"
        );
    }

    /// A linear chain where every block past the floor's allowance is safe to
    /// delete. Populated once, then collected under two configurations — flag
    /// off and flag on — to assert that only the flag changes whether the
    /// block body is retained. The mergeable-data delete runs in both cases
    /// (same horizon, same predicate); the flag gates ONLY the block-body
    /// deletion.
    async fn linear_chain_with_block_store(
        enable_block_store_gc: bool,
    ) -> (
        BlockDagKeyValueStorage,
        KeyValueBlockStore,
        CasperShardConf,
        Vec<BlockHash>,
    ) {
        let (storage, blocks) = open().await;
        let mut block = template();
        let all: Vec<_> = (0..=20u8).map(hash).collect();
        for (n, hash) in all.iter().enumerate() {
            let n = n as u8;
            block.block_hash = hash.clone();
            block.body.state.block_number = i64::from(n);
            block.seq_num = i32::from(n);
            block.header.parents_hash_list = if n == 0 {
                vec![]
            } else {
                vec![all[(n - 1) as usize].clone()]
            };
            blocks.put(block.block_hash.clone(), &block).unwrap();
            let mode = if n == 0 {
                InsertMode::Approved
            } else {
                InsertMode::Normal
            };
            drop(storage.insert(&block, mode).unwrap());
        }
        storage
            .record_directly_finalized(all[20].clone(), 1.0, |_| async { Ok(()) })
            .await
            .unwrap();
        let dag = storage.get_representation().unwrap();
        dag.put_cached_floor(all[20].clone(), all[20].clone())
            .unwrap();
        drop(dag);

        let mut conf = super::super::tests::conf();
        conf.enable_block_store_gc = enable_block_store_gc;
        (storage, blocks, conf, all)
    }

    /// The block body stays on disk when the flag is off, even though the
    /// block is past the horizon and its mergeable data is collected. Pins
    /// the opt-in: operators who have mergeable GC enabled do not suddenly
    /// lose block bodies because of an unrelated upgrade.
    #[tokio::test]
    async fn block_bodies_are_retained_when_the_flag_is_off() {
        let recorder = metrics_util::debugging::DebuggingRecorder::new();
        let _guard = metrics::set_default_local_recorder(&recorder);
        let (storage, blocks, conf, all) = linear_chain_with_block_store(false).await;
        let expected = reference(&storage, &all, &super::super::tests::floor_at(20), &conf);
        assert!(
            !expected.is_empty(),
            "the fixture must contain at least one collectable block"
        );

        let collected = run_to_completion(&storage, &blocks, &conf, 3);
        assert_eq!(collected, expected, "mergeable GC still runs");
        assert!(gc_metrics(&recorder).is_empty());

        for hash in &expected {
            assert!(
                blocks.get(hash).unwrap().is_some(),
                "flag-off leaves the body at {hash:?} on disk",
            );
        }
    }

    /// With the flag on, every block whose mergeable data the pass collected
    /// also has its stored body released. Blocks the pass did NOT collect
    /// (above the horizon, or not yet moved-past by every validator) must
    /// keep their bodies.
    #[tokio::test]
    async fn block_bodies_are_deleted_when_the_flag_is_on() {
        let (storage, blocks, conf, all) = linear_chain_with_block_store(true).await;
        let expected = reference(&storage, &all, &super::super::tests::floor_at(20), &conf);
        assert!(
            !expected.is_empty(),
            "the fixture must contain at least one collectable block"
        );

        let collected = run_to_completion(&storage, &blocks, &conf, 3);
        assert_eq!(collected, expected);

        for hash in &all {
            let body_present = blocks.get(hash).unwrap().is_some();
            if *hash == all[0] {
                assert!(expected.contains(hash), "the pass must reach genesis");
                assert!(body_present, "the genesis body must survive the pass");
            } else if expected.contains(hash) {
                assert!(!body_present, "flag-on must drop the body at {hash:?}",);
            } else {
                assert!(
                    body_present,
                    "a block the pass did not collect must keep its body: {hash:?}",
                );
            }
        }
    }

    /// The last block of a validator that left the committee keeps its body,
    /// at any depth and below a restore floor alike: its peers name it when
    /// the validator returns. A later block of the validator releases it.
    #[tokio::test]
    async fn a_departed_validator_s_last_block_keeps_its_body_until_it_signs_again() {
        for restore_floor in [None, Some(10)] {
            let (storage, blocks) = open().await;
            let departed: Validator = vec![2; 65].into();
            let put = |n: u8, sender: &Validator| {
                let mut block = template();
                block.block_hash = hash(n);
                block.sender = sender.clone();
                block.body.state.block_number = i64::from(n);
                block.seq_num = i32::from(n);
                block.header.parents_hash_list = if n == 0 { vec![] } else { vec![hash(n - 1)] };
                blocks.put(block.block_hash.clone(), &block).unwrap();
                let mode = if n == 0 {
                    InsertMode::Approved
                } else {
                    InsertMode::Normal
                };
                drop(storage.insert(&block, mode).unwrap());
            };
            let member: Validator = template().sender;
            let mut conf = super::super::tests::conf();
            conf.enable_block_store_gc = true;
            let collect = || {
                let mut active = all_as_active_latest(&storage);
                active.remove(&departed);
                let mut sweep = GcSweep::new();
                while !matches!(
                    run_turn(
                        &mut sweep,
                        &storage,
                        &blocks,
                        &conf,
                        &AtomicI64::new(0),
                        &active,
                        &mut |_| Ok(true),
                        3,
                    )
                    .unwrap(),
                    GcProgress::Complete { .. }
                ) {}
            };
            let held = |n: u8| blocks.get(&hash(n)).unwrap().is_some();

            for n in 0..=20 {
                put(n, if n == 5 { &departed } else { &member });
            }
            finalize_with_floor(&storage, 20).await;
            if let Some(floor) = restore_floor {
                storage.gc_store().advance_restore_floor(floor).unwrap();
            }
            collect();
            assert!(!held(4) && !held(6), "the blocks around it are collected");
            assert!(held(5), "restore floor {restore_floor:?}");

            put(21, &departed);
            for n in 22..=30 {
                put(n, &member);
            }
            finalize_with_floor(&storage, 30).await;
            collect();
            assert!(!held(5), "it is no longer the validator's last block");
        }
    }

    /// Progress carries the block-store count alongside the mergeable count.
    /// Exercised via the public `run_turn` so the two counters cannot drift
    /// (e.g. deleting the body without counting it).
    #[tokio::test]
    async fn run_turn_reports_block_store_deletions() {
        let (storage, blocks, conf, _all) = linear_chain_with_block_store(true).await;

        let mut sweep = GcSweep::new();
        let mut total_blocks_deleted = 0usize;
        let mut total_mergeable_deleted = 0usize;
        let effective_anchor = AtomicI64::new(0);
        for _ in 0..1_000 {
            let active_latest = all_as_active_latest(&storage);
            let progress = run_turn(
                &mut sweep,
                &storage,
                &blocks,
                &conf,
                &effective_anchor,
                &active_latest,
                &mut |_block| Ok(true),
                GC_PAGE_SIZE,
            )
            .unwrap();
            match progress {
                GcProgress::Yielded {
                    deleted,
                    blocks_deleted,
                } => {
                    total_blocks_deleted += blocks_deleted;
                    total_mergeable_deleted += deleted;
                }
                GcProgress::Complete {
                    deleted,
                    blocks_deleted,
                } => {
                    total_blocks_deleted += blocks_deleted;
                    total_mergeable_deleted += deleted;
                    assert_eq!(
                        total_blocks_deleted + 1,
                        total_mergeable_deleted,
                        "every collected block except genesis is also counted as a \
                         block-store deletion",
                    );
                    assert!(total_blocks_deleted > 0);
                    return;
                }
            }
        }
        panic!("GC did not complete");
    }

    /// After a Delete-phase completion with `enable_block_store_gc = true`,
    /// the shared effective anchor advances to the pass target and the
    /// DAG store persists the same height. This is the write that tells
    /// validation "below this height is settled history" and that
    /// `open_windowed` reads on restart to refuse re-loading evicted
    /// metadata.
    #[tokio::test]
    async fn effective_anchor_advances_after_delete_phase() {
        let (storage, blocks, conf, _all) = linear_chain_with_block_store(true).await;

        let effective_anchor = AtomicI64::new(0);
        let mut sweep = GcSweep::new();
        for _ in 0..1_000 {
            let active_latest = all_as_active_latest(&storage);
            let progress = run_turn(
                &mut sweep,
                &storage,
                &blocks,
                &conf,
                &effective_anchor,
                &active_latest,
                &mut |_block| Ok(true),
                GC_PAGE_SIZE,
            )
            .unwrap();
            if matches!(progress, GcProgress::Complete { .. }) {
                break;
            }
        }
        let anchor = effective_anchor.load(Ordering::Acquire);
        assert!(
            anchor > 0,
            "block-store GC must advance the effective anchor past zero"
        );
        assert_eq!(
            storage.gc_store().effective_anchor().unwrap(),
            Some(anchor),
            "the advanced anchor is persisted to the GC store",
        );
    }

    /// Metadata eviction follows anchor advancement: once a Delete-phase
    /// completion advances the pruning cutoff, below-cutoff blocks drop out
    /// of the in-memory resident set. Disk entries remain (for history
    /// recovery), so `lookup` still answers from them — the eviction is a
    /// RAM-residency change, not a logical pruning.
    #[tokio::test]
    async fn advance_pruning_cutoff_evicts_metadata() {
        let (storage, blocks, conf, _all) = linear_chain_with_block_store(true).await;

        let effective_anchor = AtomicI64::new(0);
        let mut sweep = GcSweep::new();
        for _ in 0..1_000 {
            let active_latest = all_as_active_latest(&storage);
            let progress = run_turn(
                &mut sweep,
                &storage,
                &blocks,
                &conf,
                &effective_anchor,
                &active_latest,
                &mut |_block| Ok(true),
                GC_PAGE_SIZE,
            )
            .unwrap();
            if matches!(progress, GcProgress::Complete { .. }) {
                break;
            }
        }
        let cutoff = effective_anchor.load(Ordering::Acquire);
        assert!(
            cutoff > 0,
            "pass must advance the anchor to a positive height"
        );
        assert_eq!(
            storage.gc_store().effective_anchor().unwrap(),
            Some(cutoff),
            "the advanced anchor is persisted"
        );
    }

    /// With the flag off the mergeable-only GC leaves bodies in place, so
    /// there is nothing to advance past — the effective anchor stays at
    /// zero. Pinning this avoids an operator who runs mergeable-only GC
    /// from silently flipping other nodes into "treat below-anchor as
    /// settled history" mode.
    #[tokio::test]
    async fn effective_anchor_does_not_advance_when_body_pruning_is_off() {
        let (storage, blocks, conf, _all) = linear_chain_with_block_store(false).await;

        let effective_anchor = AtomicI64::new(0);
        let mut sweep = GcSweep::new();
        for _ in 0..1_000 {
            let active_latest = all_as_active_latest(&storage);
            let progress = run_turn(
                &mut sweep,
                &storage,
                &blocks,
                &conf,
                &effective_anchor,
                &active_latest,
                &mut |_block| Ok(true),
                GC_PAGE_SIZE,
            )
            .unwrap();
            if matches!(progress, GcProgress::Complete { .. }) {
                break;
            }
        }
        assert_eq!(effective_anchor.load(Ordering::Acquire), 0);
        assert_eq!(storage.gc_store().effective_anchor().unwrap(), None);
    }

    /// Issue #1057 regression. A stopped validator D sits at a block whose
    /// main parent belongs to another validator. On restart, D's next block
    /// (built from the stale view) cites that main parent as a parent of its
    /// own, so GC must retain it; anchoring the moved-past walk at the main
    /// parent alone drops that block from every other node and D is never
    /// accepted back into the network.
    #[tokio::test]
    async fn a_block_a_stopped_validator_still_cites_is_kept() {
        let (storage, blocks) = open().await;
        let id = |height: u8, v: u8| -> BlockHash {
            let mut bytes = vec![7u8; 32];
            bytes[0] = height;
            bytes[1] = v;
            bytes.into()
        };
        let mut block = template();
        let mut put = |hash: BlockHash, height: u8, sender: u8, parents: Vec<BlockHash>| {
            block.block_hash = hash;
            block.body.state.block_number = i64::from(height);
            block.seq_num = i32::from(height);
            block.sender = vec![sender; 65].into();
            block.header.parents_hash_list = parents;
            blocks.put(block.block_hash.clone(), &block).unwrap();
            let mode = if height == 0 {
                InsertMode::Approved
            } else {
                InsertMode::Normal
            };
            drop(storage.insert(&block, mode).unwrap());
        };
        put(hash(0), 0, 10, vec![]);
        for height in 1..=5u8 {
            let parents: Vec<BlockHash> = if height == 1 {
                vec![hash(0)]
            } else {
                (0..4).map(|v| id(height - 1, v)).collect()
            };
            for v in 0..4u8 {
                put(id(height, v), height, 10 + v, parents.clone());
            }
        }
        let a5 = id(5, 0);
        let d6 = id(6, 3);
        put(d6.clone(), 6, 13, vec![
            a5.clone(),
            id(5, 1),
            id(5, 2),
            id(5, 3),
        ]);
        for height in 6..=30u8 {
            let parents: Vec<BlockHash> = (0..3).map(|v| id(height - 1, v)).collect();
            for v in 0..3u8 {
                put(id(height, v), height, 10 + v, parents.clone());
            }
        }
        storage
            .record_directly_finalized(id(30, 0), 1.0, |_| async { Ok(()) })
            .await
            .unwrap();
        storage
            .get_representation()
            .unwrap()
            .put_cached_floor(id(30, 0), id(30, 0))
            .unwrap();
        let conf = super::super::tests::conf();
        let active: HashMap<Validator, BlockHash> = [
            (vec![10u8; 65].into(), id(30, 0)),
            (vec![11u8; 65].into(), id(30, 1)),
            (vec![12u8; 65].into(), id(30, 2)),
            (vec![13u8; 65].into(), d6.clone()),
        ]
        .into_iter()
        .collect();
        let effective_anchor = AtomicI64::new(0);
        let mut sweep = GcSweep::new();
        let mut deleted = HashSet::new();
        for _ in 0..1_000 {
            let progress = run_turn(
                &mut sweep,
                &storage,
                &blocks,
                &conf,
                &effective_anchor,
                &active,
                &mut |block| {
                    deleted.insert(block.block_hash.clone());
                    Ok(true)
                },
                3,
            )
            .unwrap();
            if matches!(progress, GcProgress::Complete { .. }) {
                break;
            }
        }
        assert!(
            !deleted.contains(&a5),
            "a5 is A's latest block in D's view; D's next block cites it"
        );
    }

    /// Issue #1057 variant. A validator's justifications record its view of
    /// each other validator's latest, which its next block carries forward
    /// unchanged while its view is stale. A block cited only through such a
    /// justification — never as a direct parent — must still be retained,
    /// because the next block will name it in exactly the same way.
    ///
    /// This isolates the justifications path: D's self-chain hits A's main
    /// chain at a5 (via D@6's merge), so the parent walk alone would still
    /// anchor at a5. Only pulling a5 in through D@30's justifications moves
    /// the anchor below it.
    #[tokio::test]
    async fn a_block_cited_only_through_a_justification_is_kept() {
        let (storage, blocks) = open().await;
        let a = vec![10u8; 65];
        let d = vec![13u8; 65];
        let d_block = |height: u8| -> BlockHash {
            let mut bytes = vec![3u8; 32];
            bytes[0] = height;
            bytes.into()
        };
        let a_block = |height: u8| -> BlockHash {
            let mut bytes = vec![7u8; 32];
            bytes[0] = height;
            bytes.into()
        };
        let mut block = template();
        let mut put = |hash: BlockHash,
                       height: u8,
                       sender: Vec<u8>,
                       parents: Vec<BlockHash>,
                       justifications: Vec<Justification>| {
            block.block_hash = hash;
            block.body.state.block_number = i64::from(height);
            block.seq_num = i32::from(height);
            block.sender = sender.into();
            block.header.parents_hash_list = parents;
            block.justifications = justifications;
            blocks.put(block.block_hash.clone(), &block).unwrap();
            let mode = if height == 0 {
                InsertMode::Approved
            } else {
                InsertMode::Normal
            };
            drop(storage.insert(&block, mode).unwrap());
        };
        put(hash(0), 0, vec![0u8; 65], vec![], vec![]);
        // A: height 1..=5 on A's own self-chain.
        for height in 1..=5u8 {
            let parents = if height == 1 {
                vec![hash(0)]
            } else {
                vec![a_block(height - 1)]
            };
            put(a_block(height), height, a.clone(), parents, vec![]);
        }
        let a5 = a_block(5);
        // D's chain merges with A at height 6 (D@6.parents = [a5]) then runs
        // on self-chain through height 30. D@30 carries a stale view of A:
        // its justification for A still points at a5. The parent walk alone
        // cannot refuse a5 — D's main chain from D@30 hits a5 via D@6's
        // merge, so the deepest common strict main-chain ancestor is a5.
        // Only the justifications branch can admit a5 to the frontier and
        // push the anchor below it.
        put(d_block(6), 6, d.clone(), vec![a5.clone()], vec![]);
        for height in 7..=29u8 {
            put(
                d_block(height),
                height,
                d.clone(),
                vec![d_block(height - 1)],
                vec![],
            );
        }
        put(d_block(30), 30, d.clone(), vec![d_block(29)], vec![
            Justification {
                validator: a.clone().into(),
                latest_block_hash: a5.clone(),
            },
            Justification {
                validator: d.clone().into(),
                latest_block_hash: d_block(29),
            },
        ]);
        // A continues to height 30 on its own self-chain.
        for height in 6..=30u8 {
            put(
                a_block(height),
                height,
                a.clone(),
                vec![a_block(height - 1)],
                vec![],
            );
        }

        storage
            .record_directly_finalized(a_block(30), 1.0, |_| async { Ok(()) })
            .await
            .unwrap();
        storage
            .get_representation()
            .unwrap()
            .put_cached_floor(a_block(30), a_block(30))
            .unwrap();
        let conf = super::super::tests::conf();
        let active: HashMap<Validator, BlockHash> = [
            (a.clone().into(), a_block(30)),
            (d.clone().into(), d_block(30)),
        ]
        .into_iter()
        .collect();
        let effective_anchor = AtomicI64::new(0);
        let mut sweep = GcSweep::new();
        let mut deleted = HashSet::new();
        for _ in 0..1_000 {
            let progress = run_turn(
                &mut sweep,
                &storage,
                &blocks,
                &conf,
                &effective_anchor,
                &active,
                &mut |block| {
                    deleted.insert(block.block_hash.clone());
                    Ok(true)
                },
                3,
            )
            .unwrap();
            if matches!(progress, GcProgress::Complete { .. }) {
                break;
            }
        }
        assert!(
            !deleted.contains(&a5),
            "a5 is A's latest in D's view (D's justification for A still \
             names it); the next block D proposes will cite a5 as its \
             justification for A, so a5 must survive this pass"
        );
    }

    #[tokio::test]
    async fn a_sender_held_only_as_a_placeholder_gets_no_retention() {
        let (storage, blocks) = open().await;
        let a = vec![10u8; 65];
        let s = vec![77u8; 65];
        let mut block = template();
        let mut put = |hash: BlockHash,
                       height: u8,
                       sender: Vec<u8>,
                       parents: Vec<BlockHash>,
                       justifications: Vec<Justification>| {
            block.block_hash = hash;
            block.body.state.block_number = i64::from(height);
            block.seq_num = i32::from(height);
            block.sender = sender.into();
            block.header.parents_hash_list = parents;
            block.justifications = justifications;
            blocks.put(block.block_hash.clone(), &block).unwrap();
            let mode = if height == 0 {
                InsertMode::Approved
            } else {
                InsertMode::Normal
            };
            drop(storage.insert(&block, mode).unwrap());
        };
        put(hash(0), 0, vec![0u8; 65], vec![], vec![]);
        let s3 = hash(103);
        for height in 1..=19u8 {
            let parents = match height {
                1 => vec![hash(0)],
                4 => vec![hash(3), s3.clone()],
                19 => vec![hash(18), hash(118)],
                _ => vec![hash(height - 1)],
            };
            if height == 4 {
                put(s3.clone(), 3, s.clone(), vec![hash(2)], vec![]);
            }
            if height == 19 {
                put(hash(118), 18, s.clone(), vec![hash(17)], vec![]);
            }
            put(hash(height), height, a.clone(), parents, vec![]);
        }
        let a_latest = hash(20);
        put(a_latest.clone(), 20, a.clone(), vec![hash(19)], vec![
            Justification {
                validator: a.clone().into(),
                latest_block_hash: hash(19),
            },
            Justification {
                validator: s.clone().into(),
                latest_block_hash: hash(0),
            },
        ]);
        storage
            .record_directly_finalized(a_latest.clone(), 1.0, |_| async { Ok(()) })
            .await
            .unwrap();
        storage
            .get_representation()
            .unwrap()
            .put_cached_floor(a_latest.clone(), a_latest.clone())
            .unwrap();
        let conf = super::super::tests::conf();
        let active: HashMap<Validator, BlockHash> =
            [(a.clone().into(), a_latest.clone())].into_iter().collect();
        let effective_anchor = AtomicI64::new(0);
        let mut sweep = GcSweep::new();
        let mut deleted = HashSet::new();
        for _ in 0..1_000 {
            let progress = run_turn(
                &mut sweep,
                &storage,
                &blocks,
                &conf,
                &effective_anchor,
                &active,
                &mut |block| {
                    deleted.insert(block.block_hash.clone());
                    Ok(true)
                },
                3,
            )
            .unwrap();
            if matches!(progress, GcProgress::Complete { .. }) {
                break;
            }
        }
        assert!(
            deleted.contains(&s3),
            "a sender held only as a placeholder keeps no block below its last"
        );
    }

    /// A newly-bonded validator that has not yet proposed sits in every
    /// other validator's justifications as a genesis placeholder. Reading
    /// that slot into the citation frontier would feed `main_parent` a
    /// height-0 block, collapse the anchor search, and freeze GC until the
    /// slot fills. Filtering through `own_testimony` drops placeholders so
    /// the pass completes.
    #[tokio::test]
    async fn a_silent_bonded_validator_does_not_freeze_gc() {
        let (storage, blocks) = open().await;
        let a = vec![10u8; 65];
        // W is bonded but has never proposed. Nobody signed any slot in
        // its name, so every justification that names W can only point at
        // the genesis placeholder.
        let w = vec![99u8; 65];
        let mut block = template();
        let mut put = |hash: BlockHash,
                       height: u8,
                       sender: Vec<u8>,
                       parents: Vec<BlockHash>,
                       justifications: Vec<Justification>| {
            block.block_hash = hash;
            block.body.state.block_number = i64::from(height);
            block.seq_num = i32::from(height);
            block.sender = sender.into();
            block.header.parents_hash_list = parents;
            block.justifications = justifications;
            blocks.put(block.block_hash.clone(), &block).unwrap();
            let mode = if height == 0 {
                InsertMode::Approved
            } else {
                InsertMode::Normal
            };
            drop(storage.insert(&block, mode).unwrap());
        };
        put(hash(0), 0, vec![0u8; 65], vec![], vec![]);
        for height in 1..=19u8 {
            let parents = if height == 1 {
                vec![hash(0)]
            } else {
                vec![hash(height - 1)]
            };
            put(hash(height), height, a.clone(), parents, vec![]);
        }
        // A's latest block carries a justification for W whose
        // `latest_block_hash` is genesis — exactly the placeholder shape.
        let a_latest = hash(20);
        let a20_justifications = vec![
            Justification {
                validator: a.clone().into(),
                latest_block_hash: hash(19),
            },
            Justification {
                validator: w.clone().into(),
                latest_block_hash: hash(0),
            },
        ];
        put(
            a_latest.clone(),
            20,
            a.clone(),
            vec![hash(19)],
            a20_justifications,
        );
        storage
            .record_directly_finalized(a_latest.clone(), 1.0, |_| async { Ok(()) })
            .await
            .unwrap();
        storage
            .get_representation()
            .unwrap()
            .put_cached_floor(a_latest.clone(), a_latest.clone())
            .unwrap();
        let conf = super::super::tests::conf();
        // Active set carries both the live validator and the silent one.
        // W's slot resolves to genesis — the placeholder — which the
        // filter in `active_latest` will eject by the same `own_testimony`
        // rule the new fix applies to justifications.
        let active: HashMap<Validator, BlockHash> = [
            (a.clone().into(), a_latest.clone()),
            (w.clone().into(), hash(0)),
        ]
        .into_iter()
        .collect();
        let effective_anchor = AtomicI64::new(0);
        let mut sweep = GcSweep::new();
        let mut deleted = HashSet::new();
        let mut completed = false;
        for _ in 0..1_000 {
            let progress = run_turn(
                &mut sweep,
                &storage,
                &blocks,
                &conf,
                &effective_anchor,
                &active,
                &mut |block| {
                    deleted.insert(block.block_hash.clone());
                    Ok(true)
                },
                3,
            )
            .unwrap();
            if matches!(progress, GcProgress::Complete { .. }) {
                completed = true;
                break;
            }
        }
        assert!(completed, "GC must complete even when a silent bonded validator leaves a genesis placeholder in justifications");
        assert!(
            deleted.contains(&hash(5)),
            "a block well below the floor should be collected once the \
             placeholder is filtered out; otherwise the pass stayed frozen"
        );
    }

    /// Soak follow-up to #1057: a restarted-but-stale validator carries its
    /// old view floor into the block it proposes next, and validation of
    /// that block walks state-lineage bodies down to `block_floor -
    /// deploy_lifespan`. Body-GC must anchor on that stale floor — not on
    /// the local LFB — otherwise peers prune blocks the restart's first
    /// block still reads during validation and loop in quarantine.
    ///
    /// Fixture: A has advanced to height 30 with a near-tip cached floor,
    /// D proposed exactly one block at height 10 and has sat there with
    /// its cached floor far below. A block inside D's walk window (its
    /// floor minus `deploy_lifespan` and up) must be retained.
    #[tokio::test]
    async fn body_gc_respects_a_stale_validators_view_floor() {
        let (storage, blocks) = open().await;
        let a = vec![10u8; 65];
        let d = vec![13u8; 65];
        let a_block = |height: u8| -> BlockHash {
            let mut bytes = vec![7u8; 32];
            bytes[0] = height;
            bytes.into()
        };
        let d_block = |height: u8| -> BlockHash {
            let mut bytes = vec![3u8; 32];
            bytes[0] = height;
            bytes.into()
        };
        let mut block = template();
        let mut put = |hash: BlockHash, height: u8, sender: Vec<u8>, parents: Vec<BlockHash>| {
            block.block_hash = hash;
            block.body.state.block_number = i64::from(height);
            block.seq_num = i32::from(height);
            block.sender = sender.into();
            block.header.parents_hash_list = parents;
            block.justifications = vec![];
            blocks.put(block.block_hash.clone(), &block).unwrap();
            let mode = if height == 0 {
                InsertMode::Approved
            } else {
                InsertMode::Normal
            };
            drop(storage.insert(&block, mode).unwrap());
        };
        put(hash(0), 0, vec![0u8; 65], vec![]);
        for height in 1..=30u8 {
            let parents = if height == 1 {
                vec![hash(0)]
            } else {
                vec![a_block(height - 1)]
            };
            put(a_block(height), height, a.clone(), parents);
        }
        // D proposed once at height 10 then went silent.
        put(d_block(10), 10, d.clone(), vec![a_block(9)]);
        let a30 = a_block(30);
        storage
            .record_directly_finalized(a30.clone(), 1.0, |_| async { Ok(()) })
            .await
            .unwrap();
        // The local LFB's cached floor sits near the tip — the healthy case.
        storage
            .get_representation()
            .unwrap()
            .put_cached_floor(a30.clone(), a_block(25))
            .unwrap();
        // A's own latest records its near-tip view floor.
        storage
            .get_representation()
            .unwrap()
            .put_cached_floor(a30.clone(), a_block(25))
            .unwrap();
        // D's single block carries a stale view floor far below its own
        // height. This is what a validation walk from D's next proposal
        // (if D restarts without catching up) will anchor on.
        storage
            .get_representation()
            .unwrap()
            .put_cached_floor(d_block(10), a_block(5))
            .unwrap();
        let mut conf = super::super::tests::conf();
        conf.enable_block_store_gc = true;
        conf.deploy_lifespan = 4;
        let active: HashMap<Validator, BlockHash> = [
            (a.clone().into(), a30.clone()),
            (d.clone().into(), d_block(10)),
        ]
        .into_iter()
        .collect();
        let effective_anchor = AtomicI64::new(0);
        let mut sweep = GcSweep::new();
        let mut deleted = HashSet::new();
        for _ in 0..1_000 {
            let progress = run_turn(
                &mut sweep,
                &storage,
                &blocks,
                &conf,
                &effective_anchor,
                &active,
                &mut |block| {
                    deleted.insert(block.block_hash.clone());
                    Ok(true)
                },
                3,
            )
            .unwrap();
            if matches!(progress, GcProgress::Complete { .. }) {
                break;
            }
        }
        // D's view floor is at a_block(5); validation of D's next block
        // walks state-lineage down to a_block(5) - deploy_lifespan = 1,
        // and the lowest body D's walk could still read is a_block(1).
        // Anchoring body-GC on the local LFB at height 30 would admit
        // a_block(8) (depth 22, well past the narrow max_allowed_depth of
        // 4), and that is exactly the block the walk needs.
        assert!(
            !deleted.contains(&a_block(8)),
            "a_block(8) sits inside D's view walk window (D's cached floor \
             = a_block(5), deploy_lifespan = 4); validation of D's return \
             block reads its body"
        );
        // Also guard the edge of the walk's lowest reach.
        assert!(
            !deleted.contains(&a_block(1)),
            "a_block(1) is at the lower edge of D's walk window and must \
             also be retained"
        );
    }
}
