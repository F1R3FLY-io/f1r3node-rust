// See casper/src/main/scala/coop/rchain/casper/ReportingCasper.scala

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use models::rhoapi::{BindPattern, ListParWithRandom, Par, TaggedContinuation};
// Changed by DR-134 (DR-70): a block report also holds offered deploys.
// use models::rust::casper::protocol::casper_message::{
//     BlockMessage, ProcessedDeploy, ProcessedSystemDeploy, SystemDeployData,
// };
use models::rust::casper::protocol::casper_message::{
    BlockMessage, ProcessedDeploy, ProcessedSystemDeploy, ProcessedUserDeploy, SystemDeployData,
};
// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1): the import of
// `trace_offered`, which retires. Restore:
// git show 14b867d52:casper/src/rust/reporting_casper.rs | sed -n '15,15p'
use rholang::rust::interpreter::rho_runtime::RhoRuntime;
use rholang::rust::interpreter::system_processes::{BlockData, Definition};
use rspace_plus_plus::rspace::errors::RSpaceError;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
// Changed by DR-134 (DR-70): the reporting logger of an offered user run.
// use rspace_plus_plus::rspace::reporting_rspace::{ReportBatch, ReportingRspace};
use rspace_plus_plus::rspace::reporting_rspace::{
    ReportBatch, ReportPhase, ReportingLogger, ReportingRspace,
};
use rspace_plus_plus::rspace::rspace::RSpaceStore;
use shared::rust::ByteString;

// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md sections 3.3 and 10;
// review decision Q4): the branch settlement receipt, which the receipt of the record entry
// replaces, and the adopted policy, which served only the retired offered report. Restore:
// git show 14b867d52:casper/src/rust/reporting_casper.rs | sed -n '28,30p'
use crate::rust::util::rholang::costacc::offered_only::{
    is_legacy_metered_genesis, BODY_ONLY_DEPLOYS_UNSUPPORTED, LEGACY_METERED_GENESIS_UNSUPPORTED,
};
use crate::rust::util::rholang::runtime_manager::RuntimeManager;
// Added by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 10; review decision
// Q4): the receipt of a record entry, as the receipt route reports it.
use crate::rust::v6::receipt::{receipt_of, OfferedReceipt};

/// Reporting events for one phase-segment of a deploy's replay.
type DeployReportEvents = Vec<ReportBatch<Par, BindPattern, ListParWithRandom, TaggedContinuation>>;

/// Added by DR-134 (DR-70): the Casper state that the replay of an offered
/// block needs. The reporter is built before Casper starts, so the block
/// report API passes this state with each request.
#[derive(Clone, Copy)]
pub struct ReportContext<'a> {
    pub runtime_manager: &'a RuntimeManager,
    // Changed by the ca-canary merge of 2026-11-28 (D.1, scope D; d1-reporting-design.md section
    // 3): the v6 engine of a protocol-6 shard, whose records a protocol-6 block reports. The
    // adopted policy served only the retired offered report. It was
    // `pub adopted: Option<&'a AdoptedResourcePolicy>,`.
    pub v6: Option<&'a crate::rust::v6::V6Engine>,
    /// Added by the ca-canary merge of 2026-11-25 (cd1c55ea1): whether the
    /// block is genesis, recognized by its hash.
    pub is_genesis: bool,
}

// Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md sections 3.3 and 10;
// review decision Q4): an offered deploy of a protocol-6 block reports the receipt of its record
// entry, the data of the receipt route. The native cost evidence and the wallet settlement receipt
// retire. It was:
// git show 14b867d52:casper/src/rust/reporting_casper.rs | sed -n '48,97p'
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OfferedDeployReport {
    pub receipt: Option<OfferedReceipt>,
}

impl OfferedDeployReport {
    pub fn to_proto(&self) -> models::casper::OfferedDeployReport {
        models::casper::OfferedDeployReport {
            receipt: self
                .receipt
                .as_ref()
                .map(|receipt| models::casper::OfferedReceiptReport {
                    outcome: format!("{:?}", receipt.outcome),
                    comm_phlo: receipt.comm_phlo,
                    compute_phlo: receipt.compute_phlo,
                    event_count: receipt.event_count as u64,
                    block_hash: receipt.block_hash.clone(),
                }),
        }
    }
}

/// Deploy details + reporting events
#[derive(Clone, Debug)]
pub struct DeployReportResult {
    // Changed by DR-134 (DR-70): the deploy is legacy or offered.
    // pub processed_deploy: ProcessedDeploy,
    pub processed_deploy: ProcessedUserDeploy,
    pub events: DeployReportEvents,
    // Added by DR-134 (DR-70): set only for an offered deploy.
    pub offered: Option<OfferedDeployReport>,
}

/// System deploy details + reporting events
#[derive(Clone, Debug)]
pub struct SystemDeployReportResult {
    pub processed_system_deploy: SystemDeployData,
    pub events: DeployReportEvents,
}

// Added by the ca-canary merge of 2026-11-28 (D.1, scope D; review decision F2): the reports of the
// system deploys of a protocol-6 close and the replayed close, which the engine checks.
type CloseReport = (
    Vec<SystemDeployReportResult>,
    Result<models::rust::block::state_hash::StateHash, crate::rust::errors::CasperError>,
);

/// Aggregated replay results
#[derive(Clone, Debug)]
pub struct ReplayResult {
    pub deploy_report_result: Vec<DeployReportResult>,
    pub system_deploy_report_result: Vec<SystemDeployReportResult>,
    pub post_state_hash: ByteString,
}

type RhoReportingRspace = ReportingRspace<Par, BindPattern, ListParWithRandom, TaggedContinuation>;

/// Trait for reporting casper functionality
#[async_trait]
pub trait ReportingCasper: Send + Sync {
    /// Replay `block` for a report. `is_genesis` must come from the block's
    /// identity: genesis replays without cost accounting and with the FS native
    /// URNs bound, and any other block can also omit its parents.
    async fn trace(&self, block: &BlockMessage, is_genesis: bool) -> Result<ReplayResult, String>;

    /// Added by DR-134 (DR-70): `trace` with the Casper state that an offered
    /// block needs. A reporter that does not replay offered blocks keeps the
    /// behavior of `trace`.
    async fn trace_in(
        &self,
        block: &BlockMessage,
        context: ReportContext<'_>,
    ) -> Result<ReplayResult, String> {
        self.trace(block, context.is_genesis).await
    }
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
}

#[async_trait]
impl ReportingCasper for RhoReporterCasper {
    async fn trace(&self, block: &BlockMessage, is_genesis: bool) -> Result<ReplayResult, String> {
        // Changed by DR-134 (DR-70): `trace_block` selects the replay by the
        // kind of block. Without Casper state it cannot report an offered block.
        self.trace_block(block, is_genesis, None).await
    }

    // Added by DR-134 (DR-70).
    async fn trace_in(
        &self,
        block: &BlockMessage,
        context: ReportContext<'_>,
    ) -> Result<ReplayResult, String> {
        self.trace_block(block, context.is_genesis, Some(context))
            .await
    }
}

impl RhoReporterCasper {
    /// Added by DR-134 (DR-66 item 5, DR-70): the kind of block selects the
    /// replay before any permit, runtime or reset, as validation does. A
    /// genesis and a block without user deploys keep the replay of dev. A
    /// body-only user deploy after genesis and a genesis that the legacy meter
    /// produced return the compatibility error. An offered block replays
    /// through the offered replay path.
    async fn trace_block(
        &self,
        block: &BlockMessage,
        is_genesis: bool,
        context: Option<ReportContext<'_>>,
    ) -> Result<ReplayResult, String> {
        // Changed by the ca-canary merge of 2026-11-25 (cd1c55ea1): the caller
        // recognizes genesis by its hash, so a parentless block that is not
        // genesis replays with cost accounting. It was:
        // let is_genesis = block.header.parents_hash_list.is_empty();
        // Added by the ca-canary merge of 2026-11-28 (D.1, scope D; d1-reporting-design.md section
        // 3): a protocol-6 block reports through the record replay of the v6 engine. Genesis keeps
        // dev's replay.
        match (
            is_genesis,
            block.body.v6.is_some(),
            context.and_then(|context| context.v6),
        ) {
            (false, true, Some(engine)) => return self.trace_v6(block, engine).await,
            (false, true, None) => {
                return Err("a protocol-6 block report needs the v6 engine".to_string())
            }
            (true, _, _) | (false, false, _) => {}
        }
        let mut legacy_deploys = Vec::with_capacity(block.body.deploys.len());
        let mut offered_deploys = Vec::with_capacity(block.body.deploys.len());
        for deploy in &block.body.deploys {
            match deploy {
                ProcessedUserDeploy::Legacy(legacy) => legacy_deploys.push(legacy.clone()),
                ProcessedUserDeploy::Offered(offered) => offered_deploys.push(offered),
            }
        }
        let legacy_metered_genesis = is_genesis && is_legacy_metered_genesis(&legacy_deploys);
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, P2-03): a replay of a
        // protocol-6 shard registers `rho:rev:wallet`.
        let protocol_v6 = context.is_some_and(|context| context.runtime_manager.protocol_v6());
        match (
            is_genesis,
            legacy_deploys.is_empty(),
            offered_deploys.as_slice(),
            context,
        ) {
            (true, _, [], _) if legacy_metered_genesis => {
                Err(LEGACY_METERED_GENESIS_UNSUPPORTED.to_string())
            }
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, P2-03): the replay
            // takes the shard's protocol. The two calls were
            // `self.trace_legacy(block, legacy_deploys, is_genesis).await`.
            (true, _, [], _) => {
                self.trace_legacy(block, legacy_deploys, is_genesis, protocol_v6)
                    .await
            }
            (true, _, _, _) => Err("offered-funded replay is not active for this block".to_string()),
            (false, false, _, _) => Err(BODY_ONLY_DEPLOYS_UNSUPPORTED.to_string()),
            (false, true, [], _) => {
                self.trace_legacy(block, legacy_deploys, is_genesis, protocol_v6)
                    .await
            }
            // Retired by the ca-canary merge of 2026-11-28 (D.4, approval A1, deletion-manifest.md
            // section 1): the commented isolation arms of DR-134 (`trace_offered` for one offered
            // member, and the errors for a missing context and for more than one member), which
            // retire with `trace_offered`; the arm below refuses offered entries outside a
            // protocol-6 block. Restore:
            // sed -n '251,262p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__src__rust__reporting_casper.rs
            // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1;
            // review decision F3 (b)): offered entries outside a protocol-6 block have no replay,
            // as in validation (replay_runtime.rs). The arms were:
            // git show 14b867d52:casper/src/rust/reporting_casper.rs | sed -n '230,236p'
            (false, true, offered @ [_, ..], _) => Err(format!(
                "offered-funded replay of {} candidates requires complete independent native settlement validation",
                offered.len()
            )),
        }
    }

    // Retired by the ca-canary merge of 2026-11-28 (D.4, approval A1, deletion-manifest.md section
    // 1): the commented single-member `trace_offered` of DR-134, which retires with the batch
    // `trace_offered` (the Retired note below); `trace_v6` reports a protocol-6 block. Restore:
    // sed -n '274,430p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__src__rust__reporting_casper.rs

    // Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1;
    // d1-reporting-design.md section 3): `trace_offered`, which reported through the batch certify
    // of offered_batch.rs. `trace_v6` replaces it. Restore:
    // sed -n '424,584p' ~/.claude/plans/ca-merge-d123-pre-apply/casper__src__rust__reporting_casper.rs

    // Added by the ca-canary merge of 2026-11-28 (D.1, scope D; d1-reporting-design.md section 4;
    // review decision F2): the report of a protocol-6 block replays its record. The engine replays
    // the runs, each with the reporting logger of its body entry, and compares them with the
    // record. The system deploys of the close then replay on the reporting runtime with the gate of
    // the close, and the engine checks the close as consensus replay does. A record that is void
    // before its runs reports entries without events. The report takes no consensus permit and
    // saves no mergeable channels.
    async fn trace_v6(
        &self,
        block: &BlockMessage,
        engine: &crate::rust::v6::V6Engine,
    ) -> Result<ReplayResult, String> {
        use crate::rust::genesis::genesis::Genesis;
        use crate::rust::v6::record::ExecutionRecord;

        let _replay_permit = self
            .replay_lock
            .acquire_reporting()
            .await
            .map_err(|error| format!("Replay semaphore closed: {}", error))?;
        let entry_count = block.body.deploys.len();
        let mut user_run_events = Vec::with_capacity(entry_count);
        let mut loggers: Vec<Option<rholang::rust::interpreter::rho_runtime::RhoSpaceLogger>> =
            Vec::with_capacity(entry_count);
        for _ in &block.body.deploys {
            let events = Arc::new(std::sync::Mutex::new(Vec::new()));
            loggers.push(Some(Box::new(ReportingLogger {
                report: Arc::new(std::sync::Mutex::new(Vec::new())),
                soft_report: events.clone(),
            })));
            user_run_events.push(events);
        }
        let (record, runs) = engine.report_runs(block, loggers).await.map_err(|error| {
            tracing::warn!(
                target: "f1r3fly.casper.reporting",
                error = %error,
                "Protocol-6 record replay failed; aborting block report"
            );
            format!("Protocol-6 record replay failed: {}", error)
        })?;
        let (mut bootstrap, system_deploy_report_result, post_root) = match runs {
            None => (Vec::new(), Vec::new(), record.post_root().clone()),
            Some(runs) => {
                let reporting_rspace =
                    ReportingRuntime::create_reporting_rspace(self.rspace_store.clone())
                        .map_err(|e| format!("Failed to create reporting rspace: {}", e))?;
                let mut system_processes =
                    vec![rholang::rust::interpreter::accounting::rev_stack::native::rev_wallet_definition()];
                let mut reporting_runtime = ReportingRuntime::create_reporting_runtime(
                    reporting_rspace,
                    Genesis::default_mergeable_tags_arc(),
                    &mut system_processes,
                    self.external_services.clone(),
                )
                .await
                .map_err(|e| format!("Failed to create reporting runtime: {}", e))?;
                let bootstrap = match entry_count {
                    0 => Vec::new(),
                    _ => reporting_runtime.get_report().map_err(|error| {
                        format!("Failed to collect the bootstrap report: {}", error)
                    })?,
                };
                let (reports, replayed_close) = reporting_runtime
                    .replay_close_gated(
                        &runs.settled_root,
                        &BlockData::from_block(block),
                        record.system_deploys(),
                        &runs.gate,
                    )
                    .await
                    .map_err(|error| {
                        format!("Failed to collect the system deploy report: {}", error)
                    })?;
                let post_root = engine
                    .report_close(&record, runs, replayed_close)
                    .await
                    .map_err(|error| {
                        tracing::warn!(
                            target: "f1r3fly.casper.reporting",
                            error = %error,
                            "Protocol-6 close replay failed; aborting block report"
                        );
                        format!("Protocol-6 close replay failed: {}", error)
                    })?;
                (bootstrap, reports, post_root)
            }
        };
        let mut deploy_report_result = Vec::with_capacity(entry_count);
        for ((deploy, events), entry) in block
            .body
            .deploys
            .iter()
            .zip(&user_run_events)
            .zip(record.entries())
        {
            let mut entry_events = std::mem::take(&mut bootstrap);
            entry_events.push(ReportBatch {
                phase: ReportPhase::User,
                events: std::mem::take(
                    &mut *events
                        .lock()
                        .map_err(|_| "the user-run report lock is poisoned".to_string())?,
                ),
            });
            deploy_report_result.push(DeployReportResult {
                processed_deploy: deploy.clone(),
                events: entry_events,
                offered: Some(OfferedDeployReport {
                    receipt: receipt_of(
                        &record,
                        &block.block_hash,
                        entry.executed.envelope_id.as_ref(),
                    ),
                }),
            });
        }
        Ok(ReplayResult {
            deploy_report_result,
            system_deploy_report_result,
            post_state_hash: post_root.to_vec(),
        })
    }

    /// Changed by DR-134 (DR-70): the replay of dev, for a genesis and for a
    /// block without user deploys. `trace_block` splits the deploys.
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, P2-03): `protocol_v6` is new.
    async fn trace_legacy(
        &self,
        block: &BlockMessage,
        legacy_deploys: Vec<ProcessedDeploy>,
        is_genesis: bool,
        protocol_v6: bool,
    ) -> Result<ReplayResult, String> {
        use crate::rust::genesis::genesis::Genesis;
        use crate::rust::util::proto_util;

        // Changed by DR-134 (DR-70): `trace_block` splits the deploys.
        // let legacy_deploys = block
        //     .body
        //     .deploys
        //     .iter()
        //     .map(|deploy| {
        //         deploy.as_legacy().cloned().ok_or_else(|| {
        //             "offered-funded reporting requires independent native replay".to_string()
        //         })
        //     })
        //     .collect::<Result<Vec<_>, _>>()?;

        let _replay_permit = self
            .replay_lock
            .acquire_reporting()
            .await
            .map_err(|error| format!("Replay semaphore closed: {}", error))?;
        let reporting_rspace = ReportingRuntime::create_reporting_rspace(self.rspace_store.clone())
            .map_err(|e| format!("Failed to create reporting rspace: {}", e))?;

        let mergeable_tags = Genesis::default_mergeable_tags_arc();
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, P2-03): a replay of a
        // protocol-6 shard registers `rho:rev:wallet`. The line was
        // `let mut extra_system_processes = Vec::new();`.
        let mut extra_system_processes = match protocol_v6 {
            true => vec![
                rholang::rust::interpreter::accounting::rev_stack::native::rev_wallet_definition(),
            ],
            false => Vec::new(),
        };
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
            &legacy_deploys,
            &block.body.system_deploys,
            !is_genesis,
            is_genesis,
            &block_data,
            proto_util::slash_evidence_senders(proto_util::slash_evidence(block)),
        )
        .await
    }
}

impl RhoReporterCasper {
    /// Replay deploys and collect reporting events
    async fn replay_deploys(
        runtime: &mut ReportingRuntime,
        start_hash: &Blake2b256Hash,
        terms: &[ProcessedDeploy],
        system_deploys: &[ProcessedSystemDeploy],
        with_cost_accounting: bool,
        is_genesis: bool,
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
        let _genesis = is_genesis.then(|| runtime.runtime.enter_genesis_phase());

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
                format!(
                    "Failed to collect deploy report at index {}: {}",
                    idx, error
                )
            })?;

            deploy_results.push(DeployReportResult {
                // Changed by DR-134 (DR-70): the deploy is legacy or offered.
                // processed_deploy: term.clone(),
                processed_deploy: ProcessedUserDeploy::Legacy(term.clone()),
                events,
                // Added by DR-134 (DR-70).
                offered: None,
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
    Arc::new(RhoReporterCasper {
        rspace_store: rspace_store.clone(),
        replay_lock,
        external_services,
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

    // Added by the ca-canary merge of 2026-11-28 (D.1, scope D; review decision F2): the close of a
    // protocol-6 block for its report. It replays as `RuntimeManager::replay_compute_state_gated`
    // does: the system deploys from the settled root in one replay with the gate of the close, no
    // invalid blocks, and a checkpoint. It takes no consensus permit and saves no mergeable
    // channels. Each system deploy reports the events it logged, a failed close too. The engine
    // checks the replayed close; an error that collects a report fails the report.
    pub async fn replay_close_gated(
        &mut self,
        settled_root: &models::rust::block::state_hash::StateHash,
        block_data: &BlockData,
        system_deploys: &[ProcessedSystemDeploy],
        gate: &crate::rust::util::rholang::runtime_manager::SystemGate,
    ) -> Result<CloseReport, RSpaceError> {
        use crate::rust::rholang::replay_runtime::ReplayRuntimeOps;

        let mut reports = Vec::with_capacity(system_deploys.len());
        if let Err(error) = self
            .runtime
            .reset(&Blake2b256Hash::from_bytes_prost(settled_root))
            .await
        {
            return Ok((reports, Err(error.into())));
        }
        self.set_block_data(block_data.clone()).await;
        self.set_invalid_blocks(HashMap::new()).await;
        let mut replay_ops = ReplayRuntimeOps::new_from_runtime(self.runtime.clone());
        gate.apply(&mut replay_ops.runtime_ops);
        let mut replayed = Ok(());
        for system_deploy in system_deploys {
            let result = replay_ops
                .replay_block_system_deploy(block_data, system_deploy)
                .await;
            reports.push(SystemDeployReportResult {
                processed_system_deploy: match system_deploy {
                    ProcessedSystemDeploy::Succeeded { system_deploy, .. } => system_deploy.clone(),
                    ProcessedSystemDeploy::Failed { .. } => SystemDeployData::Empty,
                },
                events: self.get_report()?,
            });
            if let Err(error) = result {
                replayed = Err(error);
                break;
            }
        }
        let replayed_close = match replayed {
            Ok(()) => Ok(replay_ops
                .runtime_ops
                .runtime
                .create_checkpoint()
                .await
                .root
                .to_bytes_prost()),
            Err(error) => Err(error),
        };
        self.runtime = replay_ops.runtime_ops.runtime;
        Ok((reports, replayed_close))
    }
}

/// Factory functions for creating ReportingRuntime
impl ReportingRuntime {
    /// Create a ReportingRspace from RSpaceStore
    pub fn create_reporting_rspace(store: RSpaceStore) -> Result<RhoReportingRspace, RSpaceError> {
        use rholang::rust::interpreter::matcher::r#match::Matcher;
        use rspace_plus_plus::rspace::r#match::Match;

        let matcher: Arc<Box<dyn Match<BindPattern, ListParWithRandom, TaggedContinuation>>> =
            Arc::new(Box::new(Matcher));

        RhoReportingRspace::create(store, matcher)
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

        Ok(ReportingRuntime {
            runtime,
            space: reporting_space,
        })
    }
}
