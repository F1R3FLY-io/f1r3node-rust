// See casper/src/main/scala/coop/rchain/casper/api/BlockReportAPI.scala

use std::sync::Arc;

use block_storage::rust::dag::block_dag_key_value_storage::KeyValueDagRepresentation;
use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use models::casper::{BlockEventInfo, DeployInfoWithEventData, SystemDeployInfoWithEventData};
use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::BlockMessage;
use prost::bytes::Bytes;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::history::Either;
use shared::rust::store::key_value_store::KvStoreError;
use shared::rust::ByteString;
use tokio::sync::Semaphore;

use crate::rust::api::block_api::BlockAPI;
use crate::rust::engine::engine_cell::EngineCell;
use crate::rust::report_store::{EncodedBlockReport, ReportStore};
use crate::rust::reporting_casper::{self, ReplayResult, ReportCaptureBuffer, ReportingCasper};
use crate::rust::safety_oracle::CliqueOracleImpl;
use crate::rust::util::proto_util;
use crate::rust::validate::Validate;

struct ReportQueueMetricGuard;

impl ReportQueueMetricGuard {
    fn new() -> Self {
        metrics::gauge!("block_report.lock.queue_size", "source" => "casper").increment(1.0);
        Self
    }
}

impl Drop for ReportQueueMetricGuard {
    fn drop(&mut self) {
        metrics::gauge!("block_report.lock.queue_size", "source" => "casper").decrement(1.0);
    }
}

fn report_cache_key(block_hash: &BlockHash) -> ByteString { block_hash.to_vec() }

/// Whether `block` is the shard's genesis, by its hash. A node that has not
/// learned the genesis hash treats no block as genesis.
fn is_genesis(
    casper: &Arc<dyn crate::rust::casper::MultiParentCasper + Send + Sync>,
    block: &BlockMessage,
) -> ApiErr<bool> {
    let genesis = casper
        .genesis_block_hash()
        .map_err(|e| BlockReportError::StoreError(e.to_string()))?;
    Ok(genesis.as_ref() == Some(&block.block_hash))
}

/// Upper bound on the heights holding reports that one prune step deletes,
/// so a step holds only a few reports in memory.
const REPORT_PRUNE_STEP_HEIGHTS: usize = 8;

/// Upper bound on the heights one prune step walks. A height without cached
/// reports costs only lookups, so a step after a restart, when the cursor is
/// back at 0, crosses many already-pruned heights.
const REPORT_PRUNE_STEP_WALK: i64 = 4_096;

/// The height (exclusive) where the prune step that starts at `cursor` stops
/// walking.
fn report_prune_walk_end(cursor: i64, window_start: i64) -> i64 {
    window_start.min(cursor.saturating_add(REPORT_PRUNE_STEP_WALK))
}

/// True when a block at `block_height` is below the report window. A block
/// that is not in the DAG is not below it.
fn below_report_window(block_height: Option<i64>, window_start: i64) -> bool {
    block_height.is_some_and(|height| height < window_start)
}

/// How a caller waits for the single report permit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReportPermit {
    /// Best-effort enrichment of a read. Refuse at once rather than hold the
    /// read behind another replay.
    RejectIfHeld,
    /// Explicit report requests and pre-caching. Queue until the permit frees.
    Wait,
}

/// Domain-specific errors for BlockReportAPI operations
#[derive(Debug, thiserror::Error)]
pub enum BlockReportError {
    #[error("Casper instance not available")]
    CasperNotInitialized,
    #[error("Block report can only be executed on read-only RNode")]
    ReadOnlyRequired,
    #[error("Block {0:?} not found")]
    BlockNotFound(BlockHash),
    #[error("Block report pre-state is unavailable for block {0:?}")]
    StateUnavailable(BlockHash),
    /// The block is below this pruning node's history retention floor.
    /// Its state is outside the window guaranteed for replay.
    #[error(
        "Block report cannot replay block {target_block_hash:?} (height {target_block_height}): \
         state has been swept past retention floor (height {retention_floor})"
    )]
    PrunedState {
        target_block_hash: BlockHash,
        target_block_height: i64,
        retention_floor: i64,
    },
    #[error("Block {block:?} carries a deploy whose phlo limit exceeds the shard cap of {cap}")]
    ExcessivePhloLimit { block: BlockHash, cap: i64 },
    #[error("Block reporter is busy; retry later")]
    Busy,
    #[error("Failed to trace block: {0}")]
    ReplayFailed(String),
    #[error(
        "computed post-state {computed} does not match recorded post-state {recorded} for block {block}"
    )]
    PostStateMismatch {
        block: String,
        computed: String,
        recorded: String,
    },
    #[error("Block info error: {0}")]
    BlockInfoError(String),
    #[error("Report store error: {0}")]
    StoreError(String),
    #[error("Failed to acquire semaphore: {0}")]
    SemaphoreError(String),
}

pub type ApiErr<T> = Result<T, BlockReportError>;

/// BlockReportAPI provides functionality to replay blocks and generate event reports
#[derive(Clone)]
pub struct BlockReportAPI {
    reporting_casper: Arc<dyn ReportingCasper>,
    report_store: ReportStore,
    engine_cell: EngineCell,
    #[allow(dead_code)] // Kept for API compatibility, but we use casper's block_store instead
    block_store: KeyValueBlockStore,
    #[allow(dead_code)] // Part of constructor signature matching Scala, not directly used
    oracle: CliqueOracleImpl,
    /// One permit for the whole node: report generation replays a block, so
    /// concurrent replays are what this API exists to bound.
    block_report_semaphore: Arc<Semaphore>,
    /// One permit for decoding a whole report. A decoded report takes about
    /// 25 times its encoded size on the heap (#1536), so full reports are
    /// decoded one at a time. Readers that need some deploys stream them
    /// from the encoding instead.
    full_report_decode: Arc<Semaphore>,
    /// When true, allows block reports on validator nodes (bypasses read-only check)
    dev_mode: bool,
    /// Height window of the report cache below the last finalized block; 0
    /// keeps every report.
    report_cache_retention: u32,
    /// First height that may still hold reports below the window.
    report_prune_cursor: Arc<std::sync::Mutex<i64>>,
    report_capture: Option<ReportCaptureBuffer>,
    capture_verify_every: u32,
    capture_verify_seq: Arc<std::sync::atomic::AtomicU64>,
}

impl BlockReportAPI {
    /// Create a new BlockReportAPI
    pub fn new(
        reporting_casper: Arc<dyn ReportingCasper>,
        report_store: ReportStore,
        engine_cell: EngineCell,
        block_store: KeyValueBlockStore,
        oracle: CliqueOracleImpl,
        dev_mode: bool,
    ) -> Self {
        Self {
            reporting_casper,
            report_store,
            engine_cell,
            block_store,
            oracle,
            block_report_semaphore: Arc::new(Semaphore::new(1)),
            full_report_decode: Arc::new(Semaphore::new(1)),
            dev_mode,
            report_cache_retention: 0,
            report_prune_cursor: Arc::new(std::sync::Mutex::new(0)),
            report_capture: None,
            capture_verify_every: 0,
            capture_verify_seq: Arc::new(std::sync::atomic::AtomicU64::new(0)),
        }
    }

    pub fn with_report_capture(mut self, buffer: ReportCaptureBuffer, verify_every: u32) -> Self {
        self.report_capture = Some(buffer);
        self.capture_verify_every = verify_every;
        self
    }

    /// Keep cached reports only for blocks at most `blocks` heights below the
    /// last finalized block. 0 keeps every report.
    pub fn with_report_cache_retention(mut self, blocks: u32) -> Self {
        self.report_cache_retention = blocks;
        self
    }

    /// Replay a block and create BlockEventInfo
    async fn replay_block(
        &self,
        block: &BlockMessage,
        casper: &Arc<dyn crate::rust::casper::MultiParentCasper + Send + Sync>,
    ) -> ApiErr<EncodedBlockReport> {
        let report_result = self.trace_block(block, casper).await?;
        let report = self
            .event_info_from_replay(block, casper, report_result)
            .await?;
        Ok(EncodedBlockReport::encode(&report))
    }

    async fn trace_block(
        &self,
        block: &BlockMessage,
        casper: &Arc<dyn crate::rust::casper::MultiParentCasper + Send + Sync>,
    ) -> ApiErr<ReplayResult> {
        let report_result = self
            .reporting_casper
            .trace(block, is_genesis(casper, block)?)
            .await
            .map_err(|e| BlockReportError::ReplayFailed(e))?;

        Self::check_post_state(block, &report_result)?;
        Ok(report_result)
    }

    fn check_post_state(block: &BlockMessage, report_result: &ReplayResult) -> ApiErr<()> {
        let expected_post_state = proto_util::post_state_hash(block);
        if report_result.post_state_hash.as_slice() != expected_post_state.as_ref() {
            // A replay that succeeded yet produced divergent state is a state-integrity signal, not
            // routine reporting noise. Counted and logged here because callers of this API vary in
            // what they do with the error — one discards it outright and another files it under an
            // expected condition — so neither the metric nor the record can be left to them.
            metrics::counter!("block_report.post_state_mismatch", "source" => "casper")
                .increment(1);
            tracing::error!(
                target: "f1r3fly.casper.reporting",
                block = %hex::encode(&block.block_hash),
                computed = %hex::encode(&report_result.post_state_hash),
                recorded = %hex::encode(&expected_post_state),
                "Replay post-state does not match the block's recorded post-state; refusing to cache the report"
            );
            return Err(BlockReportError::PostStateMismatch {
                block: hex::encode(&block.block_hash),
                computed: hex::encode(&report_result.post_state_hash),
                recorded: hex::encode(&expected_post_state),
            });
        }

        Ok(())
    }

    async fn event_info_from_replay(
        &self,
        block: &BlockMessage,
        casper: &Arc<dyn crate::rust::casper::MultiParentCasper + Send + Sync>,
        report_result: ReplayResult,
    ) -> ApiErr<BlockEventInfo> {
        let light_block = BlockAPI::get_light_block_info(casper.as_ref(), block)
            .await
            .map_err(|e| BlockReportError::BlockInfoError(e.to_string()))?;

        // Move the events into the protobuf; a copy would hold the report
        // twice (#1536).
        let deploys =
            reporting_casper::deploy_reports_into_proto(report_result.deploy_report_result);
        let sys_deploys = reporting_casper::system_deploy_reports_into_proto(
            report_result.system_deploy_report_result,
        );

        let post_state_hash_bytes: Bytes = report_result.post_state_hash.into();
        Ok(BlockEventInfo {
            block_info: Some(light_block).into(),
            deploys,
            system_deploys: sys_deploys,
            post_state_hash: post_state_hash_bytes,
        })
    }

    /// Serialize report generation node-wide.
    async fn block_report_within_lock(
        &self,
        force_replay: bool,
        block: &BlockMessage,
        casper: &Arc<dyn crate::rust::casper::MultiParentCasper + Send + Sync>,
        permit_policy: ReportPermit,
    ) -> ApiErr<EncodedBlockReport> {
        let _permit = match permit_policy {
            ReportPermit::RejectIfHeld => match self.block_report_semaphore.try_acquire() {
                Ok(permit) => permit,
                Err(tokio::sync::TryAcquireError::NoPermits) => {
                    metrics::counter!("block_report.busy", "source" => "casper").increment(1);
                    return Err(BlockReportError::Busy);
                }
                Err(error) => return Err(BlockReportError::SemaphoreError(error.to_string())),
            },
            ReportPermit::Wait => {
                let queue_guard = ReportQueueMetricGuard::new();
                let permit = self
                    .block_report_semaphore
                    .acquire()
                    .await
                    .map_err(|error| BlockReportError::SemaphoreError(error.to_string()))?;
                drop(queue_guard);
                permit
            }
        };

        self.block_report_inner(force_replay, block, casper).await
    }

    /// Inner block report logic, run while holding the permit.
    async fn block_report_inner(
        &self,
        force_replay: bool,
        block: &BlockMessage,
        casper: &Arc<dyn crate::rust::casper::MultiParentCasper + Send + Sync>,
    ) -> ApiErr<EncodedBlockReport> {
        // Re-checked under the permit: a replay that finished while this caller
        // was queueing has already cached the answer.
        if !force_replay {
            if let Some(cached_report) = self.cached_report(&block.block_hash)? {
                return Ok(cached_report);
            }
        }

        if !force_replay {
            if let Some(report) = self.report_from_capture(block, casper).await {
                return self.cache_generated_report(block, casper, report).await;
            }
        }

        if let Err(error) = Self::replay_state_available(block, casper).await {
            match &error {
                BlockReportError::PrunedState { .. } => {
                    metrics::counter!("block_report.pruned_state", "source" => "casper")
                        .increment(1);
                }
                BlockReportError::StateUnavailable(_) => {
                    metrics::counter!("block_report.state_unavailable", "source" => "casper")
                        .increment(1);
                }
                _ => {}
            }
            return Err(error);
        }

        let report = self.replay_block(block, casper).await?;
        self.cache_generated_report(block, casper, report).await
    }

    async fn replay_state_available(
        block: &BlockMessage,
        casper: &Arc<dyn crate::rust::casper::MultiParentCasper + Send + Sync>,
    ) -> ApiErr<()> {
        // History GC retains the floor itself. Archive nodes skip the
        // height check and verify the requested pre-state below.
        if let Some(retention_floor) =
            BlockAPI::current_state_retention_floor(casper.as_ref()).await
        {
            let target_height = block.body.state.block_number;
            if target_height < retention_floor {
                return Err(BlockReportError::PrunedState {
                    target_block_hash: block.block_hash.clone(),
                    target_block_height: target_height,
                    retention_floor,
                });
            }
        }

        let pre_state_hash = Blake2b256Hash::from_bytes_prost(&proto_util::pre_state_hash(block));
        let has_pre_state = casper
            .runtime_manager()
            .has_root(&pre_state_hash)
            .map_err(|error| BlockReportError::ReplayFailed(error.to_string()))?;
        if !has_pre_state {
            return Err(BlockReportError::StateUnavailable(block.block_hash.clone()));
        }
        Ok(())
    }

    async fn cache_generated_report(
        &self,
        block: &BlockMessage,
        casper: &Arc<dyn crate::rust::casper::MultiParentCasper + Send + Sync>,
        report: EncodedBlockReport,
    ) -> ApiErr<EncodedBlockReport> {
        let window = self.report_window(casper).await?;
        if let Some((dag, window_start)) = &window {
            let block_number = dag
                .block_number(&block.block_hash)
                .map_err(|e| BlockReportError::StoreError(e.to_string()))?;
            if below_report_window(block_number, *window_start) {
                metrics::counter!("block_report.cache_skipped_below_window", "source" => "casper")
                    .increment(1);
                return Ok(report);
            }
        }

        self.report_store
            .put_encoded(report_cache_key(&block.block_hash), &report)
            .map_err(|e| BlockReportError::StoreError(e.to_string()))?;

        if let Some((dag, window_start)) = window {
            self.prune_step(&dag, window_start);
        }

        Ok(report)
    }

    async fn report_from_capture(
        &self,
        block: &BlockMessage,
        casper: &Arc<dyn crate::rust::casper::MultiParentCasper + Send + Sync>,
    ) -> Option<EncodedBlockReport> {
        let encoded = self.report_capture.as_ref()?.take(&block.block_hash)?;
        let reject = |reason: String| {
            metrics::counter!("block_report.capture_rejected", "source" => "casper").increment(1);
            tracing::warn!(
                target: "f1r3fly.casper.reporting",
                block = %hex::encode(&block.block_hash),
                reason = %reason,
                "Captured report rejected; replaying the block"
            );
        };
        // The report stays encoded: decoding it would take about 25 times
        // its size on the heap (#1536). Only the post-state hash is read.
        let report = EncodedBlockReport::new(encoded);
        let post_state = match report.post_state_hash() {
            Ok(post_state) => post_state,
            Err(error) => {
                reject(format!("decode failed: {}", error));
                return None;
            }
        };
        let expected_post_state = proto_util::post_state_hash(block);
        if post_state.as_slice() != expected_post_state.as_ref() {
            reject("post-state differs from the block".to_string());
            return None;
        }
        let report = match BlockAPI::get_light_block_info(casper.as_ref(), block).await {
            Ok(light_block) => report.with_block_info(light_block),
            Err(error) => {
                reject(format!("light block info: {}", error));
                return None;
            }
        };
        metrics::counter!("block_report.capture_used", "source" => "casper").increment(1);
        let used = self
            .capture_verify_seq
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            .wrapping_add(1);
        let verify = self.capture_verify_every > 0
            && used.is_multiple_of(u64::from(self.capture_verify_every));
        if verify {
            match report.decode() {
                Ok(captured) => self.verify_captured_report(block, casper, &captured).await,
                Err(error) => {
                    reject(format!("decode failed: {}", error));
                    return None;
                }
            }
        }
        Some(report)
    }

    async fn verify_captured_report(
        &self,
        block: &BlockMessage,
        casper: &Arc<dyn crate::rust::casper::MultiParentCasper + Send + Sync>,
        captured: &BlockEventInfo,
    ) {
        if let Err(error) = Self::replay_state_available(block, casper).await {
            metrics::counter!("block_report.capture_verify_skipped", "source" => "casper")
                .increment(1);
            tracing::info!(
                target: "f1r3fly.casper.reporting",
                block = %hex::encode(&block.block_hash),
                reason = %error,
                "Captured report verification skipped; the pre-state is not available"
            );
            return;
        }
        let replayed = match self.trace_block(block, casper).await {
            Ok(replayed) => replayed,
            Err(error) => {
                metrics::counter!("block_report.capture_verify_failed", "source" => "casper")
                    .increment(1);
                tracing::warn!(
                    target: "f1r3fly.casper.reporting",
                    block = %hex::encode(&block.block_hash),
                    error = %error,
                    "Captured report verification replay failed"
                );
                return;
            }
        };
        let replayed_deploys = self.create_deploy_report(&replayed.deploy_report_result);
        let replayed_system =
            self.create_system_deploy_report(&replayed.system_deploy_report_result);
        let deploy_diff = if replayed_deploys.len() == captured.deploys.len() {
            replayed_deploys
                .iter()
                .zip(captured.deploys.iter())
                .position(|(left, right)| {
                    left.deploy_info != right.deploy_info
                        || !reporting_casper::equivalent_single_reports(&left.report, &right.report)
                })
        } else {
            Some(usize::MAX)
        };
        let system_diff = if replayed_system.len() == captured.system_deploys.len() {
            replayed_system
                .iter()
                .zip(captured.system_deploys.iter())
                .position(|(left, right)| {
                    left.system_deploy != right.system_deploy
                        || !reporting_casper::equivalent_single_reports(&left.report, &right.report)
                })
        } else {
            Some(usize::MAX)
        };
        let post_state_match =
            replayed.post_state_hash.as_slice() == captured.post_state_hash.as_ref();
        if deploy_diff.is_none() && system_diff.is_none() && post_state_match {
            metrics::counter!("block_report.capture_verify_match", "source" => "casper")
                .increment(1);
            let strict_same =
                replayed_deploys
                    .iter()
                    .zip(captured.deploys.iter())
                    .all(|(left, right)| {
                        reporting_casper::same_single_reports(&left.report, &right.report)
                    })
                    && replayed_system
                        .iter()
                        .zip(captured.system_deploys.iter())
                        .all(|(left, right)| {
                            reporting_casper::same_single_reports(&left.report, &right.report)
                        });
            if strict_same {
                tracing::info!(
                    target: "f1r3fly.casper.reporting",
                    block = %hex::encode(&block.block_hash),
                    deploys = captured.deploys.len(),
                    "Captured report matches the replayed report"
                );
            } else {
                metrics::counter!(
                    "block_report.capture_verify_repeated_install",
                    "source" => "casper"
                )
                .increment(1);
                tracing::info!(
                    target: "f1r3fly.casper.reporting",
                    block = %hex::encode(&block.block_hash),
                    deploys = captured.deploys.len(),
                    "Captured report matches the replayed report except for repeated consume or produce events"
                );
            }
        } else {
            metrics::counter!("block_report.capture_verify_mismatch", "source" => "casper")
                .increment(1);
            let mut details = Vec::new();
            if let Some(index) = system_diff.filter(|index| *index != usize::MAX) {
                let (left, right) = (&replayed_system[index], &captured.system_deploys[index]);
                details.push(format!(
                    "system[{}] data_equal={} replayed_vs_captured: {}",
                    index,
                    left.system_deploy == right.system_deploy,
                    reporting_casper::describe_single_reports_diff(&left.report, &right.report)
                ));
            }
            if let Some(index) = deploy_diff.filter(|index| *index != usize::MAX) {
                let (left, right) = (&replayed_deploys[index], &captured.deploys[index]);
                details.push(format!(
                    "deploy[{}] info_equal={} replayed_vs_captured: {}",
                    index,
                    left.deploy_info == right.deploy_info,
                    reporting_casper::describe_single_reports_diff(&left.report, &right.report)
                ));
            }
            let legacy_self = match self.trace_block(block, casper).await {
                Ok(again) => {
                    let again_deploys = self.create_deploy_report(&again.deploy_report_result);
                    let again_system =
                        self.create_system_deploy_report(&again.system_deploy_report_result);
                    let deploys_same = again_deploys.len() == replayed_deploys.len()
                        && again_deploys
                            .iter()
                            .zip(replayed_deploys.iter())
                            .all(|(a, b)| {
                                a.deploy_info == b.deploy_info
                                    && reporting_casper::same_single_reports(&a.report, &b.report)
                            });
                    let system_same = again_system.len() == replayed_system.len()
                        && again_system
                            .iter()
                            .zip(replayed_system.iter())
                            .all(|(a, b)| {
                                a.system_deploy == b.system_deploy
                                    && reporting_casper::same_single_reports(&a.report, &b.report)
                            });
                    if let Some(index) = system_diff.filter(|index| *index != usize::MAX) {
                        if let (Some(again_one), Some(right)) =
                            (again_system.get(index), captured.system_deploys.get(index))
                        {
                            details.push(format!(
                                "system[{}] replayed_again_vs_captured: {}",
                                index,
                                reporting_casper::describe_single_reports_diff(
                                    &again_one.report,
                                    &right.report
                                )
                            ));
                        }
                    }
                    format!("deploys_same={} system_same={}", deploys_same, system_same)
                }
                Err(error) => format!("second replay failed: {}", error),
            };
            tracing::error!(
                target: "f1r3fly.casper.reporting",
                block = %hex::encode(&block.block_hash),
                deploy_diff = ?deploy_diff,
                system_diff = ?system_diff,
                post_state_match,
                replayed_deploys = replayed_deploys.len(),
                captured_deploys = captured.deploys.len(),
                replayed_system = replayed_system.len(),
                captured_system = captured.system_deploys.len(),
                legacy_vs_legacy = %legacy_self,
                details = %details.join(" | "),
                "Captured report differs from the replayed report"
            );
        }
    }

    /// The DAG and the first height of the report window, or `None` when
    /// every report is kept.
    async fn report_window(
        &self,
        casper: &Arc<dyn crate::rust::casper::MultiParentCasper + Send + Sync>,
    ) -> ApiErr<Option<(KeyValueDagRepresentation, i64)>> {
        if self.report_cache_retention == 0 {
            return Ok(None);
        }
        let dag = casper
            .block_dag()
            .await
            .map_err(|e| BlockReportError::StoreError(e.to_string()))?;
        let Some(lfb_height) = dag
            .block_number(&dag.last_finalized_block())
            .map_err(|e| BlockReportError::StoreError(e.to_string()))?
        else {
            return Ok(None);
        };
        let window_start = lfb_height - i64::from(self.report_cache_retention);
        Ok(Some((dag, window_start)))
    }

    /// Delete the reports of the next few heights below `window_start` that
    /// hold any, one height at a time, so a step holds only a few reports in
    /// memory.
    fn prune_step(&self, dag: &KeyValueDagRepresentation, window_start: i64) {
        let mut cursor = self
            .report_prune_cursor
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let walk_end = report_prune_walk_end(*cursor, window_start);
        let mut pruned_heights = 0;
        while *cursor < walk_end && pruned_heights < REPORT_PRUNE_STEP_HEIGHTS {
            let height = *cursor;
            match self.prune_height(dag, height) {
                Ok((reports, bytes)) => {
                    if reports > 0 {
                        pruned_heights += 1;
                        metrics::counter!("block_report.cache_pruned_reports", "source" => "casper")
                            .increment(reports as u64);
                        metrics::counter!("block_report.cache_pruned_bytes", "source" => "casper")
                            .increment(bytes);
                    }
                    *cursor = height + 1;
                }
                Err(e) => {
                    tracing::warn!(
                        height,
                        error = %e,
                        "Block report cache prune failed; retrying after the next cached report"
                    );
                    return;
                }
            }
        }
    }

    fn prune_height(
        &self,
        dag: &KeyValueDagRepresentation,
        height: i64,
    ) -> Result<(usize, u64), KvStoreError> {
        let keys = dag
            .topo_sort(height, Some(height))?
            .into_iter()
            .flatten()
            .map(|hash| report_cache_key(&hash))
            .collect();
        self.report_store.delete_measured(keys)
    }

    /// Get the whole block report for a given block hash. The report is
    /// decoded while no other caller decodes a whole report.
    pub async fn block_report(
        &self,
        hash: BlockHash,
        force_replay: bool,
    ) -> ApiErr<BlockEventInfo> {
        let report = self
            .block_report_with_permit(hash, force_replay, ReportPermit::Wait)
            .await?;
        let _decode = self
            .full_report_decode
            .acquire()
            .await
            .map_err(|error| BlockReportError::SemaphoreError(error.to_string()))?;
        report
            .decode()
            .map_err(|error| BlockReportError::StoreError(error.to_string()))
    }

    /// Get the whole block report, encoded. A caller that sends the report
    /// on, such as the HTTP trace endpoint, converts it one deploy at a time
    /// instead of decoding it whole.
    pub async fn block_report_encoded(
        &self,
        hash: BlockHash,
        force_replay: bool,
    ) -> ApiErr<EncodedBlockReport> {
        self.block_report_with_permit(hash, force_replay, ReportPermit::Wait)
            .await
    }

    /// Get the encoded block report for enriching a read: the cached report,
    /// else a replay only when no other replay holds the permit, else `Busy`
    /// at once. Read the deploys with `EncodedBlockReport::for_each_deploy` or
    /// `find_deploy` rather than decoding the whole report.
    pub async fn block_report_if_idle(&self, hash: BlockHash) -> ApiErr<EncodedBlockReport> {
        self.block_report_with_permit(hash, false, ReportPermit::RejectIfHeld)
            .await
    }

    /// Generate and cache a report for background pre-caching.
    pub async fn prewarm_block_report(&self, hash: BlockHash) -> ApiErr<EncodedBlockReport> {
        self.block_report_with_permit(hash, false, ReportPermit::Wait)
            .await
    }

    pub fn finalized_report_pages<'a>(
        &self,
        dag: &'a KeyValueDagRepresentation,
    ) -> ApiErr<impl Iterator<Item = ApiErr<Vec<(BlockHash, i64)>>> + 'a> {
        const PAGE_SIZE: usize = 32;
        let store_error = |error: KvStoreError| BlockReportError::StoreError(error.to_string());
        let end = dag
            .block_number_unsafe(&dag.last_finalized_block())
            .map_err(store_error)?;
        let start = self.recovery_window_start(end);
        let mut next = (start <= end).then_some(None);
        Ok(std::iter::from_fn(move || {
            let after: Option<Vec<u8>> = next.take()?;
            Some((|| {
                let page = dag
                    .scan_height_range(start, end, false, after.as_deref(), PAGE_SIZE)
                    .map_err(store_error)?;
                let mut finalized = Vec::new();
                for hash in page.rows {
                    if dag.is_finalized(&hash).map_err(store_error)? {
                        let height = dag.block_number_unsafe(&hash).map_err(store_error)?;
                        finalized.push((hash, height));
                    }
                }
                next = page.next.map(Some);
                Ok(finalized)
            })())
        }))
    }

    pub async fn recover_finalized_reports(
        &self,
        dag: &KeyValueDagRepresentation,
        mut should_report: impl FnMut(&BlockHash) -> bool,
        mut on_report: impl FnMut(BlockHash, i64, EncodedBlockReport),
    ) -> ApiErr<()> {
        let mut retry_error = None;
        for page in self.finalized_report_pages(dag)? {
            for (hash, height) in page? {
                if !should_report(&hash) {
                    continue;
                }
                let report = match self.cached_report(&hash) {
                    Ok(Some(report)) => Ok(report),
                    Ok(None) => self.prewarm_block_report(hash.clone()).await,
                    Err(error) => Err(error),
                };
                match report {
                    Ok(report) => on_report(hash, height, report),
                    Err(error) => {
                        tracing::debug!(block_hash = %hex::encode(&hash), %error, "Could not recover block report");
                        if matches!(
                            error,
                            BlockReportError::StoreError(_)
                                | BlockReportError::CasperNotInitialized
                        ) {
                            retry_error = Some(error);
                        }
                    }
                }
            }
            tokio::task::yield_now().await;
        }
        retry_error.map_or(Ok(()), Err)
    }

    pub fn recovery_window_start(&self, height: i64) -> i64 {
        const RECOVERY_WINDOW_WITHOUT_RETENTION: i64 = 1_000;
        let depth = if self.report_cache_retention == 0 {
            RECOVERY_WINDOW_WITHOUT_RETENTION
        } else {
            i64::from(self.report_cache_retention)
        };
        height.saturating_sub(depth).max(1)
    }

    async fn block_report_with_permit(
        &self,
        hash: BlockHash,
        force_replay: bool,
        permit_policy: ReportPermit,
    ) -> ApiErr<EncodedBlockReport> {
        let eng = self.engine_cell.get().await;
        let casper = eng
            .with_casper()
            .ok_or(BlockReportError::CasperNotInitialized)?;

        let validator_opt = casper.get_validator();
        if validator_opt.is_some() && !self.dev_mode {
            return Err(BlockReportError::ReadOnlyRequired);
        }

        let casper_block_store = casper.block_store();
        let block_opt = casper_block_store
            .get(&hash)
            .map_err(|e| BlockReportError::StoreError(e.to_string()))?;

        let block = block_opt.ok_or_else(|| BlockReportError::BlockNotFound(hash))?;

        // A block can be stored before validation judges it, so the cap is
        // checked here before anything replays it. Genesis is exempt: its
        // blessed deploys run without cost accounting.
        if !is_genesis(&casper, &block)? {
            let cap = casper.casper_shard_conf().max_phlo_limit;
            if let Either::Left(_) = Validate::phlo_limit(&block, cap) {
                return Err(BlockReportError::ExcessivePhloLimit {
                    block: block.block_hash.clone(),
                    cap,
                });
            }
        }

        // Answered before the permit is involved: serving a report that already
        // exists costs a store read, so a cached block stays readable while a
        // replay holds the permit. Only generating one has to queue.
        if !force_replay {
            if let Some(cached) = self.cached_report(&block.block_hash)? {
                return Ok(cached);
            }
        }

        self.block_report_within_lock(force_replay, &block, &casper, permit_policy)
            .await
    }

    fn cached_report(&self, hash: &BlockHash) -> ApiErr<Option<EncodedBlockReport>> {
        self.report_store
            .get_encoded(&report_cache_key(hash))
            .map_err(|e| BlockReportError::StoreError(e.to_string()))
    }

    /// Create system deploy report from replay results
    fn create_system_deploy_report(
        &self,
        result: &[crate::rust::reporting_casper::SystemDeployReportResult],
    ) -> Vec<SystemDeployInfoWithEventData> {
        reporting_casper::system_deploy_reports_to_proto(result)
    }

    fn create_deploy_report(
        &self,
        result: &[crate::rust::reporting_casper::DeployReportResult],
    ) -> Vec<DeployInfoWithEventData> {
        reporting_casper::deploy_reports_to_proto(result)
    }
}

#[cfg(test)]
mod tests {
    use super::{below_report_window, report_prune_walk_end, REPORT_PRUNE_STEP_WALK};

    #[test]
    fn a_prune_step_stops_walking_at_the_window() {
        assert_eq!(report_prune_walk_end(0, 3), 3);
        assert_eq!(report_prune_walk_end(5, 5), 5);
        assert_eq!(report_prune_walk_end(5, -3), -3);
    }

    #[test]
    fn a_prune_step_walks_a_bounded_number_of_heights() {
        assert_eq!(report_prune_walk_end(0, 1_000_000), REPORT_PRUNE_STEP_WALK);
        assert_eq!(
            report_prune_walk_end(REPORT_PRUNE_STEP_WALK, 1_000_000),
            2 * REPORT_PRUNE_STEP_WALK
        );
    }

    #[test]
    fn only_blocks_below_the_window_start_are_below_the_window() {
        assert!(below_report_window(Some(9), 10));
        assert!(!below_report_window(Some(10), 10));
        assert!(!below_report_window(Some(11), 10));
        assert!(!below_report_window(None, 10));
        assert!(!below_report_window(Some(0), -50));
    }
}
