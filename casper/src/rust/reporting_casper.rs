// See casper/src/main/scala/coop/rchain/casper/ReportingCasper.scala

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use models::casper::{
    BlockEventInfo, DeployInfoWithEventData, SingleReport, SystemDeployInfoWithEventData,
};
use models::rhoapi::{BindPattern, ListParWithRandom, Par, TaggedContinuation};
use models::rust::casper::protocol::casper_message::{
    BlockMessage, ProcessedDeploy, ProcessedSystemDeploy, SystemDeployData,
};
use rholang::rust::interpreter::rho_runtime::RhoRuntime;
use rholang::rust::interpreter::system_processes::{BlockData, Definition};
use rspace_plus_plus::rspace::errors::RSpaceError;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::reporting_rspace::{
    ReportBatch, ReportBudget, ReportContinuations, ReportLimit, ReportingRspace,
};
use rspace_plus_plus::rspace::reporting_transformer::ReportingTransformer;
use rspace_plus_plus::rspace::rspace::RSpaceStore;
use shared::rust::ByteString;

use crate::rust::reporting_proto_transformer::{to_proto_phase, ReportingProtoTransformer};

/// Reporting events for one phase-segment of a deploy's replay.
pub type DeployReportEvents =
    Vec<ReportBatch<Par, BindPattern, ListParWithRandom, TaggedContinuation>>;

/// Deploy details + reporting events
#[derive(Clone, Debug)]
pub struct DeployReportResult {
    pub processed_deploy: ProcessedDeploy,
    pub events: DeployReportEvents,
}

/// System deploy details + reporting events
#[derive(Clone, Debug)]
pub struct SystemDeployReportResult {
    pub processed_system_deploy: SystemDeployData,
    pub events: DeployReportEvents,
}

/// Aggregated replay results
#[derive(Clone, Debug)]
pub struct ReplayResult {
    pub deploy_report_result: Vec<DeployReportResult>,
    pub system_deploy_report_result: Vec<SystemDeployReportResult>,
    pub post_state_hash: ByteString,
}

pub type RhoReportingRspace =
    ReportingRspace<Par, BindPattern, ListParWithRandom, TaggedContinuation>;

#[derive(Clone)]
pub struct ReportCaptureBuffer {
    capacity: usize,
    max_bytes: usize,
    trace_budget: Arc<ReportBudget>,
    capture_slots: Arc<tokio::sync::Semaphore>,
    inner: Arc<std::sync::Mutex<ReportCaptureInner>>,
}

/// A capture slot and the trace limit of the capture that holds it. The trace
/// limit charges the buffer's shared trace budget, and its bytes go back to the
/// budget when the permit and the reporting space are both dropped. Keep the
/// permit until the captured events are freed.
pub struct ReportCapturePermit {
    _slot: tokio::sync::OwnedSemaphorePermit,
    trace_limit: Arc<ReportLimit>,
}

impl ReportCapturePermit {
    pub fn trace_limit(&self) -> Arc<ReportLimit> { self.trace_limit.clone() }
}

pub struct CapturedReport {
    pub report: ReplayResult,
    pub(crate) permit: ReportCapturePermit,
}

impl CapturedReport {
    /// The trace bytes this capture charged to the shared budget.
    pub fn charged_trace_bytes(&self) -> usize { self.permit.trace_limit.used() }
}

#[derive(Default)]
struct ReportCaptureInner {
    order: std::collections::VecDeque<(models::rust::block_hash::BlockHash, u64)>,
    reports: HashMap<models::rust::block_hash::BlockHash, (u64, Vec<u8>)>,
    bytes: usize,
    generation: u64,
}

impl ReportCaptureInner {
    fn publish_gauges(&self) {
        metrics::gauge!("block_report.capture_buffered", "source" => "casper")
            .set(self.reports.len() as f64);
        metrics::gauge!("block_report.capture_buffered_bytes", "source" => "casper")
            .set(self.bytes as f64);
    }

    fn remove(&mut self, block_hash: &models::rust::block_hash::BlockHash) -> Option<Vec<u8>> {
        let (_, encoded) = self.reports.remove(block_hash)?;
        self.bytes = self.bytes.saturating_sub(encoded.len());
        Some(encoded)
    }

    fn compact_order(&mut self) {
        let ReportCaptureInner { order, reports, .. } = self;
        order.retain(|(hash, generation)| {
            reports
                .get(hash)
                .is_some_and(|(current, _)| current == generation)
        });
    }
}

impl ReportCaptureBuffer {
    pub const MAX_CONCURRENT_CAPTURES: usize = 4;
    /// The trace bytes that all captures alive at one time may charge
    /// together. For transfer blocks of 1 to 8 deploys, a trace holds about
    /// 3.3 times its charged bytes on the heap (#1536), and
    /// `report_capture_memory_spec` checks that one trace stays under 4 times.
    /// The traces of all captures together are therefore estimated at about
    /// 420 MiB. That is an estimate, not a measured peak of concurrent
    /// captures. It leaves out the encoding, which moves the events into the
    /// protobuf and needs about 7% of the trace's heap on top of it (the test
    /// allows a quarter). A capture that does not fit is dropped, and its
    /// report is replayed on demand.
    pub const MAX_TRACE_BYTES: usize = 128 << 20;

    pub fn new(capacity: usize, max_bytes: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            max_bytes: max_bytes.max(1),
            trace_budget: Arc::new(ReportBudget::new(Self::MAX_TRACE_BYTES)),
            capture_slots: Arc::new(tokio::sync::Semaphore::new(Self::MAX_CONCURRENT_CAPTURES)),
            inner: Arc::new(std::sync::Mutex::new(ReportCaptureInner::default())),
        }
    }

    /// Replaces the shared trace budget with one of `max_trace_bytes`.
    pub fn with_max_trace_bytes(mut self, max_trace_bytes: usize) -> Self {
        self.trace_budget = Arc::new(ReportBudget::new(max_trace_bytes));
        self
    }

    pub fn max_trace_bytes(&self) -> usize { self.trace_budget.max_bytes() }

    /// The trace bytes that the captures alive now have charged.
    pub fn trace_bytes_in_use(&self) -> usize { self.trace_budget.used() }

    pub fn try_reserve_capture(&self) -> Option<ReportCapturePermit> {
        let permit = self
            .capture_slots
            .clone()
            .try_acquire_owned()
            .ok()
            .map(|slot| ReportCapturePermit {
                _slot: slot,
                trace_limit: Arc::new(ReportLimit::from_budget(self.trace_budget.clone())),
            });
        if permit.is_none() {
            metrics::counter!("block_report.capture_skipped", "source" => "casper", "reason" => "capture_backlog")
                .increment(1);
        }
        permit
    }

    pub fn insert(&self, block_hash: models::rust::block_hash::BlockHash, encoded: Vec<u8>) {
        let mut inner = self.inner.lock().expect("report capture buffer lock");
        if encoded.len() > self.max_bytes {
            metrics::counter!("block_report.capture_skipped", "source" => "casper", "reason" => "oversized")
                .increment(1);
            inner.publish_gauges();
            return;
        }
        inner.remove(&block_hash);
        inner.generation += 1;
        let generation = inner.generation;
        inner.bytes += encoded.len();
        inner
            .reports
            .insert(block_hash.clone(), (generation, encoded));
        inner.order.push_back((block_hash, generation));
        while inner.reports.len() > self.capacity || inner.bytes > self.max_bytes {
            let Some((oldest, generation)) = inner.order.pop_front() else {
                break;
            };
            if inner
                .reports
                .get(&oldest)
                .is_some_and(|(current, _)| *current == generation)
            {
                inner.remove(&oldest);
                metrics::counter!("block_report.capture_evicted", "source" => "casper")
                    .increment(1);
            }
        }
        if inner.order.len() > self.capacity.saturating_mul(2) {
            inner.compact_order();
        }
        metrics::counter!("block_report.capture_stored", "source" => "casper").increment(1);
        inner.publish_gauges();
    }

    pub fn take(&self, block_hash: &models::rust::block_hash::BlockHash) -> Option<Vec<u8>> {
        let mut inner = self.inner.lock().expect("report capture buffer lock");
        let taken = inner.remove(block_hash);
        if taken.is_some() && inner.order.len() > self.capacity.saturating_mul(2) {
            inner.compact_order();
        }
        inner.publish_gauges();
        taken
    }

    pub fn len(&self) -> usize {
        self.inner
            .lock()
            .expect("report capture buffer lock")
            .reports
            .len()
    }

    pub fn bytes(&self) -> usize { self.inner.lock().expect("report capture buffer lock").bytes }

    pub fn is_empty(&self) -> bool { self.len() == 0 }
}

fn batches_to_proto(
    transformer: &ReportingProtoTransformer,
    batches: &DeployReportEvents,
) -> Vec<SingleReport> {
    batches
        .iter()
        .map(|batch| SingleReport {
            events: batch
                .events
                .iter()
                .map(|event| ReportingTransformer::transform_event(transformer, event))
                .collect(),
            phase: to_proto_phase(batch.phase),
        })
        .collect()
}

pub fn deploy_reports_to_proto(result: &[DeployReportResult]) -> Vec<DeployInfoWithEventData> {
    let transformer = ReportingProtoTransformer::new();
    result
        .iter()
        .map(|p| DeployInfoWithEventData {
            deploy_info: Some(p.processed_deploy.clone().to_deploy_info()).into(),
            report: batches_to_proto(&transformer, &p.events),
        })
        .collect()
}

pub fn system_deploy_reports_to_proto(
    result: &[SystemDeployReportResult],
) -> Vec<SystemDeployInfoWithEventData> {
    let transformer = ReportingProtoTransformer::new();
    result
        .iter()
        .map(|sd| SystemDeployInfoWithEventData {
            system_deploy: Some(SystemDeployData::to_proto(
                sd.processed_system_deploy.clone(),
            ))
            .into(),
            report: batches_to_proto(&transformer, &sd.events),
        })
        .collect()
}

fn batches_into_proto(
    transformer: &ReportingProtoTransformer,
    batches: DeployReportEvents,
) -> Vec<SingleReport> {
    batches
        .into_iter()
        .map(|batch| SingleReport {
            phase: to_proto_phase(batch.phase),
            events: batch
                .events
                .into_iter()
                .map(|event| transformer.into_proto(event))
                .collect(),
        })
        .collect()
}

/// Like [`deploy_reports_to_proto`], but moves the events into the protobuf
/// instead of copying them, so the report is not held twice.
pub fn deploy_reports_into_proto(result: Vec<DeployReportResult>) -> Vec<DeployInfoWithEventData> {
    let transformer = ReportingProtoTransformer::new();
    result
        .into_iter()
        .map(|p| DeployInfoWithEventData {
            deploy_info: Some(p.processed_deploy.to_deploy_info()).into(),
            report: batches_into_proto(&transformer, p.events),
        })
        .collect()
}

/// Like [`system_deploy_reports_to_proto`], but moves the events into the
/// protobuf instead of copying them.
pub fn system_deploy_reports_into_proto(
    result: Vec<SystemDeployReportResult>,
) -> Vec<SystemDeployInfoWithEventData> {
    let transformer = ReportingProtoTransformer::new();
    result
        .into_iter()
        .map(|sd| SystemDeployInfoWithEventData {
            system_deploy: Some(SystemDeployData::to_proto(sd.processed_system_deploy)).into(),
            report: batches_into_proto(&transformer, sd.events),
        })
        .collect()
}

/// Encodes a report as `BlockEventInfo`. It takes the report by value and
/// moves its events into the protobuf, because a copy would double the
/// memory of a large report while it is encoded (#1536).
pub fn encode_captured_report(report: ReplayResult) -> Vec<u8> {
    let info = BlockEventInfo {
        block_info: None.into(),
        deploys: deploy_reports_into_proto(report.deploy_report_result),
        system_deploys: system_deploy_reports_into_proto(report.system_deploy_report_result),
        post_state_hash: report.post_state_hash.into(),
    };
    prost::Message::encode_to_vec(&info)
}

pub fn same_single_reports(left: &[SingleReport], right: &[SingleReport]) -> bool {
    left.len() == right.len()
        && left.iter().zip(right.iter()).all(|(l, r)| {
            if l.phase != r.phase || l.events.len() != r.events.len() {
                return false;
            }
            if l.events == r.events {
                return true;
            }
            let sorted = |report: &SingleReport| {
                let mut keys: Vec<Vec<u8>> = report
                    .events
                    .iter()
                    .map(prost::Message::encode_to_vec)
                    .collect();
                keys.sort_unstable();
                keys
            };
            sorted(l) == sorted(r)
        })
}

pub fn equivalent_single_reports(left: &[SingleReport], right: &[SingleReport]) -> bool {
    left.len() == right.len()
        && left.iter().zip(right.iter()).all(|(l, r)| {
            if l.phase != r.phase {
                return false;
            }
            if l.events == r.events {
                return true;
            }
            let mut counts: HashMap<Vec<u8>, (usize, usize, bool)> = HashMap::new();
            for (events, left_side) in [(&l.events, true), (&r.events, false)] {
                for event in events.iter() {
                    let is_comm = matches!(
                        event.report,
                        Some(models::casper::report_proto::Report::Comm(_))
                    );
                    let entry = counts
                        .entry(prost::Message::encode_to_vec(event))
                        .or_insert((0, 0, is_comm));
                    if left_side {
                        entry.0 += 1;
                    } else {
                        entry.1 += 1;
                    }
                }
            }
            counts.values().all(|(left_count, right_count, is_comm)| {
                left_count == right_count || (!is_comm && *left_count > 0 && *right_count > 0)
            })
        })
}

pub fn describe_single_reports_diff(left: &[SingleReport], right: &[SingleReport]) -> String {
    let shape = |reports: &[SingleReport]| {
        reports
            .iter()
            .map(|report| format!("{}:{}", report.phase, report.events.len()))
            .collect::<Vec<_>>()
            .join(",")
    };
    let mut out = format!(
        "batches left={} right={}; shape left=[{}] right=[{}]",
        left.len(),
        right.len(),
        shape(left),
        shape(right)
    );
    let truncate = |text: String| {
        if text.len() > 800 {
            let mut end = 800;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            format!("{}...", &text[..end])
        } else {
            text
        }
    };
    let empty = SingleReport::default();
    for index in 0..left.len().max(right.len()) {
        let l = left.get(index).unwrap_or(&empty);
        let r = right.get(index).unwrap_or(&empty);
        if same_single_reports(std::slice::from_ref(l), std::slice::from_ref(r)) {
            continue;
        }
        let mut left_keys: Vec<(Vec<u8>, usize)> = l
            .events
            .iter()
            .enumerate()
            .map(|(i, event)| (prost::Message::encode_to_vec(event), i))
            .collect();
        let mut right_keys: Vec<(Vec<u8>, usize)> = r
            .events
            .iter()
            .enumerate()
            .map(|(i, event)| (prost::Message::encode_to_vec(event), i))
            .collect();
        left_keys.sort_unstable();
        right_keys.sort_unstable();
        let (mut only_left, mut only_right) = (Vec::new(), Vec::new());
        let (mut i, mut j) = (0, 0);
        while i < left_keys.len() || j < right_keys.len() {
            match (left_keys.get(i), right_keys.get(j)) {
                (Some(a), Some(b)) if a.0 == b.0 => {
                    i += 1;
                    j += 1;
                }
                (Some(a), Some(b)) if a.0 < b.0 => {
                    only_left.push(a.1);
                    i += 1;
                }
                (Some(_), Some(b)) => {
                    only_right.push(b.1);
                    j += 1;
                }
                (Some(a), None) => {
                    only_left.push(a.1);
                    i += 1;
                }
                (None, Some(b)) => {
                    only_right.push(b.1);
                    j += 1;
                }
                (None, None) => break,
            }
        }
        out.push_str(&format!(
            "; first differing batch {} phase left={} right={}; only_left={} only_right={}",
            index,
            l.phase,
            r.phase,
            only_left.len(),
            only_right.len()
        ));
        let window = |text: &str, at: usize| {
            let mut start = at.saturating_sub(300);
            while !text.is_char_boundary(start) {
                start -= 1;
            }
            let mut end = (at + 500).min(text.len());
            while !text.is_char_boundary(end) {
                end += 1;
            }
            text[start..end].to_string()
        };
        for (left_position, right_position) in only_left.iter().zip(only_right.iter()).take(4) {
            let left_text = format!("{:?}", l.events[*left_position]);
            let right_text = format!("{:?}", r.events[*right_position]);
            let first_diff = left_text
                .bytes()
                .zip(right_text.bytes())
                .position(|(a, b)| a != b)
                .unwrap_or(left_text.len().min(right_text.len()));
            out.push_str(&format!(
                "; pair L[{}]/R[{}] debug_equal={} len={}/{} first_diff_at={} L~[{}] R~[{}]",
                left_position,
                right_position,
                left_text == right_text,
                left_text.len(),
                right_text.len(),
                first_diff,
                window(&left_text, first_diff),
                window(&right_text, first_diff)
            ));
        }
        for position in only_left.iter().skip(only_right.len()).take(3) {
            out.push_str(&format!(
                "; L[{}]={}",
                position,
                truncate(format!("{:?}", l.events[*position]))
            ));
        }
        for position in only_right.iter().skip(only_left.len()).take(3) {
            out.push_str(&format!(
                "; R[{}]={}",
                position,
                truncate(format!("{:?}", r.events[*position]))
            ));
        }
        break;
    }
    out
}

/// Trait for reporting casper functionality
#[async_trait]
pub trait ReportingCasper: Send + Sync {
    /// Replay `block` for a report. `is_genesis` must come from the block's
    /// identity: genesis replays without cost accounting and with the FS native
    /// URNs bound, and any other block can also omit its parents.
    async fn trace(&self, block: &BlockMessage, is_genesis: bool) -> Result<ReplayResult, String>;
}

/// No-op implementation that returns empty results
pub struct NoopReportingCasper;

#[async_trait]
impl ReportingCasper for NoopReportingCasper {
    async fn trace(
        &self,
        _block: &BlockMessage,
        _is_genesis: bool,
    ) -> Result<ReplayResult, String> {
        Ok(ReplayResult {
            deploy_report_result: Vec::new(),
            system_deploy_report_result: Vec::new(),
            post_state_hash: ByteString::from("empty".as_bytes()),
        })
    }
}

/// Real implementation using RhoReporter
pub struct RhoReporterCasper {
    rspace_store: RSpaceStore,
    replay_lock: Arc<crate::rust::util::rholang::runtime_manager::ReplayLock>,
    external_services: rholang::rust::interpreter::external_services::ExternalServices,
    max_trace_bytes: usize,
}

impl RhoReporterCasper {
    /// The trace bytes that one on-demand replay may charge. A trace holds
    /// about 3.3 times its charged bytes on the heap (#1536), so a replay at
    /// the limit holds about 850 MiB of events. That fits a block of about
    /// 110 transfers. The report API runs one replay at a time. A replay
    /// beyond the limit fails, and no report is returned or cached.
    pub const MAX_TRACE_BYTES: usize = 256 << 20;
}

#[async_trait]
impl ReportingCasper for RhoReporterCasper {
    async fn trace(&self, block: &BlockMessage, is_genesis: bool) -> Result<ReplayResult, String> {
        use crate::rust::genesis::genesis::Genesis;
        use crate::rust::util::proto_util;

        let _replay_permit = self
            .replay_lock
            .acquire_reporting()
            .await
            .map_err(|error| format!("Replay semaphore closed: {}", error))?;
        let reporting_rspace = ReportingRuntime::create_reporting_rspace(
            self.rspace_store.clone(),
            Arc::new(ReportLimit::new(self.max_trace_bytes)),
        )
        .map_err(|e| format!("Failed to create reporting rspace: {}", e))?;

        let mergeable_tags = Genesis::default_mergeable_tags_arc();
        let mut extra_system_processes = Vec::new();
        let mut reporting_runtime = ReportingRuntime::create_reporting_runtime(
            reporting_rspace,
            mergeable_tags,
            &mut extra_system_processes,
            self.external_services.clone(),
        )
        .await
        .map_err(|e| format!("Failed to create reporting runtime: {}", e))?;

        let pre_state_hash_bytes = proto_util::pre_state_hash(block);
        let pre_state_hash = Blake2b256Hash::from_bytes_prost(&pre_state_hash_bytes);

        let block_data = BlockData::from_block(block);

        Self::replay_deploys(
            &mut reporting_runtime,
            &pre_state_hash,
            &block.body.deploys,
            &block.body.system_deploys,
            !is_genesis,
            &block_data,
            proto_util::slash_evidence_senders(proto_util::slash_evidence(block)),
        )
        .await
    }
}

impl RhoReporterCasper {
    /// Counts a replay whose events did not fit its trace limit. The limit is
    /// the only source of `ReportingError`.
    fn note_trace_oversized(error: &RSpaceError) {
        if matches!(error, RSpaceError::ReportingError(_)) {
            metrics::counter!("block_report.replay_trace_oversized", "source" => "casper")
                .increment(1);
            tracing::warn!(
                target: "f1r3fly.casper.reporting",
                error = %error,
                "Block report replay stopped at its trace limit; no report is returned"
            );
        }
    }

    /// Replay deploys and collect reporting events
    async fn replay_deploys(
        runtime: &mut ReportingRuntime,
        start_hash: &Blake2b256Hash,
        terms: &[ProcessedDeploy],
        system_deploys: &[ProcessedSystemDeploy],
        with_cost_accounting: bool,
        block_data: &BlockData,
        invalid_blocks: HashMap<
            models::rust::block_hash::BlockHash,
            models::rust::validator::Validator,
        >,
    ) -> Result<ReplayResult, String> {
        runtime
            .reset(start_hash)
            .await
            .map_err(|error| format!("Failed to reset reporting runtime: {}", error))?;

        runtime.set_block_data(block_data.clone()).await;
        runtime.set_invalid_blocks(invalid_blocks).await;

        // Reporting replay of the genesis block re-executes blessed
        // deploys that bind FS native URNs (fs_generator composes the
        // FsGenesis bundle via `new fsRead(`rho:io:fs:native:1.0.0/
        // read`), ...`).  Those URNs are gated behind the reducer's
        // `filter_fs_native_urns` flag (slice 5.32) which defaults to
        // TRUE in every freshly-created reducer — including this
        // reporting runtime.  Mirrors the play-side (slice 5.33) and
        // state-replay (slice 5.35) toggles.  Non-genesis reporting
        // keeps the default so user deploys that would reject under
        // regular replay also reject here.
        let _fs_filter_guard = if !with_cost_accounting {
            Some(crate::rust::rholang::runtime::FsNativeFilterGuard::disable(
                &runtime.runtime.reducer,
            ))
        } else {
            None
        };

        let mut deploy_results = Vec::new();
        for (idx, term) in terms.iter().enumerate() {
            tracing::debug!(
                target: "f1r3fly.casper.reporting",
                deploy_index = idx,
                total_deploys = terms.len(),
                "Replaying deploy for report"
            );

            runtime
                .replay_deploy_e(with_cost_accounting, term)
                .await
                .map_err(|error| {
                    // Logged where it is raised: the failure now aborts the whole report, and
                    // several callers of the block-report API discard the error, so this is the
                    // only record that survives regardless of which one asked.
                    tracing::warn!(
                        target: "f1r3fly.casper.reporting",
                        deploy_index = idx,
                        deploy_sig = %hex::encode(&term.deploy.sig),
                        error = %error,
                        "Deploy replay failed; aborting block report"
                    );
                    format!(
                        "Deploy replay failed at index {} for {}: {}",
                        idx,
                        hex::encode(&term.deploy.sig),
                        error
                    )
                })?;
            let events = runtime.get_report().map_err(|error| {
                Self::note_trace_oversized(&error);
                format!(
                    "Failed to collect deploy report at index {}: {}",
                    idx, error
                )
            })?;

            deploy_results.push(DeployReportResult {
                processed_deploy: term.clone(),
                events,
            });
        }

        let mut system_deploy_results = Vec::new();
        for (idx, system_deploy) in system_deploys.iter().enumerate() {
            tracing::debug!(
                target: "f1r3fly.casper.reporting",
                system_deploy_index = idx,
                total_system_deploys = system_deploys.len(),
                "Replaying system deploy for report"
            );

            runtime
                .replay_block_system_deploy(block_data, system_deploy)
                .await
                .map_err(|error| {
                    tracing::warn!(
                        target: "f1r3fly.casper.reporting",
                        system_deploy_index = idx,
                        error = %error,
                        "System deploy replay failed; aborting block report"
                    );
                    format!("System deploy replay failed at index {}: {}", idx, error)
                })?;
            let events = runtime.get_report().map_err(|error| {
                Self::note_trace_oversized(&error);
                format!(
                    "Failed to collect system deploy report at index {}: {}",
                    idx, error
                )
            })?;

            let system_deploy_data = match system_deploy {
                ProcessedSystemDeploy::Succeeded { system_deploy, .. } => system_deploy.clone(),
                ProcessedSystemDeploy::Failed { .. } => SystemDeployData::Empty,
            };

            system_deploy_results.push(SystemDeployReportResult {
                processed_system_deploy: system_deploy_data,
                events,
            });
        }

        let checkpoint = runtime.create_checkpoint().await;
        let post_state_hash = ByteString::from(checkpoint.root.to_bytes_prost());

        Ok(ReplayResult {
            deploy_report_result: deploy_results,
            system_deploy_report_result: system_deploy_results,
            post_state_hash,
        })
    }
}

/// Factory function to create noop reporting casper
pub fn noop() -> Arc<dyn ReportingCasper> { Arc::new(NoopReportingCasper) }

/// Factory function to create rho reporter with real reporting capability
pub fn rho_reporter(
    rspace_store: &RSpaceStore,
    replay_lock: Arc<crate::rust::util::rholang::runtime_manager::ReplayLock>,
    external_services: rholang::rust::interpreter::external_services::ExternalServices,
) -> Arc<dyn ReportingCasper> {
    rho_reporter_with_max_trace_bytes(
        rspace_store,
        replay_lock,
        external_services,
        RhoReporterCasper::MAX_TRACE_BYTES,
    )
}

/// Like [`rho_reporter`], with a trace limit of `max_trace_bytes` for each
/// replay instead of [`RhoReporterCasper::MAX_TRACE_BYTES`].
pub fn rho_reporter_with_max_trace_bytes(
    rspace_store: &RSpaceStore,
    replay_lock: Arc<crate::rust::util::rholang::runtime_manager::ReplayLock>,
    external_services: rholang::rust::interpreter::external_services::ExternalServices,
    max_trace_bytes: usize,
) -> Arc<dyn ReportingCasper> {
    Arc::new(RhoReporterCasper {
        rspace_store: rspace_store.clone(),
        replay_lock,
        external_services,
        max_trace_bytes,
    })
}

/// ReportingRuntime wraps RhoRuntimeImpl with ReportingRspace to enable event collection
pub struct ReportingRuntime {
    runtime: rholang::rust::interpreter::rho_runtime::RhoRuntimeImpl,
    space: RhoReportingRspace,
}

impl ReportingRuntime {
    /// Get reporting events from the space, segmented and tagged with
    /// the phase that was in force when each segment was flushed.
    pub fn get_report(&self) -> Result<DeployReportEvents, RSpaceError> { self.space.get_report() }

    /// Reset the runtime to a specific state hash
    pub async fn reset(
        &mut self,
        root: &Blake2b256Hash,
    ) -> Result<(), rholang::rust::interpreter::errors::InterpreterError> {
        self.runtime.reset(root).await
    }

    /// Set block data for the runtime
    pub async fn set_block_data(&self, block_data: BlockData) {
        RhoRuntime::set_block_data(&self.runtime, block_data).await;
    }

    /// Set invalid blocks for the runtime
    pub async fn set_invalid_blocks(
        &self,
        invalid_blocks: std::collections::HashMap<
            models::rust::block_hash::BlockHash,
            models::rust::validator::Validator,
        >,
    ) {
        RhoRuntime::set_invalid_blocks(&self.runtime, invalid_blocks).await;
    }

    /// Create a checkpoint and return the root hash
    pub async fn create_checkpoint(&mut self) -> rspace_plus_plus::rspace::checkpoint::Checkpoint {
        RhoRuntime::create_checkpoint(&mut self.runtime).await
    }

    /// Replay a deploy and collect reporting events
    pub async fn replay_deploy_e(
        &mut self,
        with_cost_accounting: bool,
        processed_deploy: &ProcessedDeploy,
    ) -> Result<(), crate::rust::errors::CasperError> {
        use crate::rust::rholang::replay_runtime::ReplayRuntimeOps;

        let mut replay_ops = ReplayRuntimeOps::new_from_runtime(self.runtime.clone());

        replay_ops
            .replay_deploy_e(with_cost_accounting, processed_deploy)
            .await?;

        self.runtime = replay_ops.runtime_ops.runtime;

        Ok(())
    }

    /// Replay a system deploy and collect reporting events
    pub async fn replay_block_system_deploy(
        &mut self,
        block_data: &BlockData,
        processed_system_deploy: &models::rust::casper::protocol::casper_message::ProcessedSystemDeploy,
    ) -> Result<(), crate::rust::errors::CasperError> {
        use crate::rust::rholang::replay_runtime::ReplayRuntimeOps;

        // Create ReplayRuntimeOps from the runtime
        let mut replay_ops = ReplayRuntimeOps::new_from_runtime(self.runtime.clone());

        // Replay the system deploy
        replay_ops
            .replay_block_system_deploy(block_data, processed_system_deploy)
            .await?;

        // Update the runtime from replay_ops
        self.runtime = replay_ops.runtime_ops.runtime;

        Ok(())
    }
}

/// Factory functions for creating ReportingRuntime
impl ReportingRuntime {
    /// Create a ReportingRspace from RSpaceStore that charges its events to
    /// `limit`.
    pub fn create_reporting_rspace(
        store: RSpaceStore,
        limit: Arc<ReportLimit>,
    ) -> Result<RhoReportingRspace, RSpaceError> {
        use rholang::rust::interpreter::matcher::r#match::Matcher;
        use rspace_plus_plus::rspace::r#match::Match;

        let matcher: Arc<Box<dyn Match<BindPattern, ListParWithRandom, TaggedContinuation>>> =
            Arc::new(Box::new(Matcher));

        // Reports are written as `BlockEventInfo`, which has no continuation.
        // Omitting it keeps a replayed report the same as a captured one.
        RhoReportingRspace::create_with_limit(store, matcher, limit, ReportContinuations::Omit)
    }

    /// Create a ReportingRuntime from a ReportingRspace
    ///
    /// Bootstraps registry without checkpoint
    /// `createCheckpoint` is called at the end of `replayDeploys`, not here.
    /// The reporting space is ephemeral and reset to `preStateHash` before replay.
    pub async fn create_reporting_runtime(
        reporting_space: RhoReportingRspace,
        mergeable_tags: std::sync::Arc<
            std::collections::HashMap<
                Par,
                rspace_plus_plus::rspace::merger::merging_logic::MergeType,
            >,
        >,
        extra_system_processes: &mut Vec<Definition>,
        external_services: rholang::rust::interpreter::external_services::ExternalServices,
    ) -> Result<Self, String> {
        use rholang::rust::interpreter::rho_runtime::create_replay_rho_runtime;

        let runtime = create_replay_rho_runtime(
            reporting_space.clone(),
            mergeable_tags,
            false,
            extra_system_processes,
            external_services,
        )
        .await
        .map_err(|e| e.to_string())?;

        rholang::rust::interpreter::rho_runtime::bootstrap_registry(&runtime).await;
        reporting_space
            .get_report()
            .map_err(|e| format!("Failed to clear registry bootstrap report: {}", e))?;

        Ok(ReportingRuntime {
            runtime,
            space: reporting_space,
        })
    }
}
