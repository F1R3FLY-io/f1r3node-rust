// See casper/src/main/scala/coop/rchain/casper/rholang/RuntimeReplaySyntax.scala

use std::collections::HashMap;
use std::future::Future;
use std::time::Instant;

use models::rhoapi::Par;
use models::rust::block::state_hash::StateHash;
use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::{
    Event, ProcessedDeploy, ProcessedSystemDeploy, SystemDeployData,
};
use models::rust::validator::Validator;
use rholang::rust::interpreter::accounting::costs::searches_cost;
use rholang::rust::interpreter::accounting::has_cost::HasCost;
use rholang::rust::interpreter::errors::InterpreterError;
use rholang::rust::interpreter::interpreter::EvaluateResult;
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::system_processes::{
    BlockData, DeployData as SystemProcessDeployData,
};
use rspace_plus_plus::rspace::errors::RSpaceError;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::history::Either;
use rspace_plus_plus::rspace::merger::merging_logic::{MergeType, NumberChannelsEndVal};
use rspace_plus_plus::rspace::reporting_rspace::ReportPhase;

use super::runtime::{system_deploy_kind, RuntimeOps, SysEvalResult};
use crate::rust::errors::CasperError;
use crate::rust::metrics_constants::{
    BLOCK_REPLAY_DEPLOY_CHECK_REPLAY_DATA_TIME_METRIC,
    BLOCK_REPLAY_DEPLOY_DISCARD_EVENT_LOG_TIME_METRIC, BLOCK_REPLAY_DEPLOY_EVALUATE_TIME_METRIC,
    BLOCK_REPLAY_DEPLOY_PRECHARGE_TIME_METRIC, BLOCK_REPLAY_DEPLOY_REFUND_TIME_METRIC,
    BLOCK_REPLAY_DEPLOY_RIG_TIME_METRIC, BLOCK_REPLAY_PHASE_CREATE_CHECKPOINT_CALLS_METRIC,
    BLOCK_REPLAY_PHASE_CREATE_CHECKPOINT_TIME_METRIC, BLOCK_REPLAY_PHASE_RESET_CALLS_METRIC,
    BLOCK_REPLAY_PHASE_RESET_TIME_METRIC, BLOCK_REPLAY_PHASE_SYSTEM_DEPLOYS_TIME_METRIC,
    BLOCK_REPLAY_PHASE_SYSTEM_DEPLOYS_WORK_METRIC, BLOCK_REPLAY_PHASE_USER_DEPLOYS_TIME_METRIC,
    BLOCK_REPLAY_PHASE_USER_DEPLOYS_WORK_METRIC,
    BLOCK_REPLAY_SYSDEPLOY_CHECKPOINT_MERGEABLE_TIME_METRIC,
    BLOCK_REPLAY_SYSDEPLOY_CHECK_TIME_METRIC, BLOCK_REPLAY_SYSDEPLOY_EVAL_TIME_METRIC,
    BLOCK_REPLAY_SYSDEPLOY_RIG_TIME_METRIC, CASPER_METRICS_SOURCE,
};
use crate::rust::reporting_casper::{
    CapturedReport, DeployReportResult, ReplayResult, ReportCapturePermit, RhoReportingRspace,
    SystemDeployReportResult,
};
use crate::rust::util::event_converter;
use crate::rust::util::rholang::costacc::close_block_deploy::CloseBlockDeploy;
use crate::rust::util::rholang::costacc::pre_charge_deploy::PreChargeDeploy;
use crate::rust::util::rholang::costacc::refund_deploy::RefundDeploy;
use crate::rust::util::rholang::costacc::slash_deploy::SlashDeploy;
use crate::rust::util::rholang::replay_failure::ReplayFailure;
use crate::rust::util::rholang::system_deploy::SystemDeployTrait;
use crate::rust::util::rholang::system_deploy_user_error::SystemDeployPlatformFailure;
use crate::rust::util::rholang::{interpreter_util, system_deploy_util};

pub struct ReplayRuntimeOps {
    pub runtime_ops: RuntimeOps,
    report_capture: Option<ReportCapture>,
}

struct ReportCapture {
    space: RhoReportingRspace,
    deploys: Vec<DeployReportResult>,
    system_deploys: Vec<SystemDeployReportResult>,
    permit: ReportCapturePermit,
}

impl ReplayRuntimeOps {
    pub fn new(runtime_ops: RuntimeOps) -> Self {
        Self {
            runtime_ops,
            report_capture: None,
        }
    }

    pub fn new_from_runtime(runtime: RhoRuntimeImpl) -> Self {
        Self {
            runtime_ops: RuntimeOps::new(runtime),
            report_capture: None,
        }
    }

    pub fn with_report_capture(
        mut self,
        space: RhoReportingRspace,
        permit: ReportCapturePermit,
    ) -> Self {
        self.report_capture = Some(ReportCapture {
            space,
            deploys: Vec::new(),
            system_deploys: Vec::new(),
            permit,
        });
        self
    }

    pub fn take_captured_report(&mut self, post_state: &StateHash) -> Option<CapturedReport> {
        self.report_capture.take().map(|capture| CapturedReport {
            report: ReplayResult {
                deploy_report_result: capture.deploys,
                system_deploy_report_result: capture.system_deploys,
                post_state_hash: post_state.to_vec(),
            },
            permit: capture.permit,
        })
    }

    fn stop_report_capture(&mut self, error: RSpaceError) {
        metrics::counter!("block_report.capture_skipped", "source" => "casper", "reason" => "trace_oversized")
            .increment(1);
        tracing::warn!(
            target: "f1r3fly.casper.reporting",
            error = %error,
            "Report capture during validation stopped; the report will be replayed on demand"
        );
        self.report_capture = None;
    }

    fn capture_deploy_report(&mut self, term: &ProcessedDeploy) {
        let Some(capture) = self.report_capture.as_mut() else {
            return;
        };
        match capture.space.get_report() {
            Ok(events) => capture.deploys.push(DeployReportResult {
                processed_deploy: term.clone(),
                events,
            }),
            Err(error) => self.stop_report_capture(error),
        }
    }

    fn capture_system_deploy_report(&mut self, system_deploy: &ProcessedSystemDeploy) {
        let Some(capture) = self.report_capture.as_mut() else {
            return;
        };
        match capture.space.get_report() {
            Ok(events) => capture.system_deploys.push(SystemDeployReportResult {
                processed_system_deploy: match system_deploy {
                    ProcessedSystemDeploy::Succeeded { system_deploy, .. } => system_deploy.clone(),
                    ProcessedSystemDeploy::Failed { .. } => SystemDeployData::Empty,
                },
                events,
            }),
            Err(error) => self.stop_report_capture(error),
        }
    }

    pub async fn discard_event_log(&mut self, phase: &str, error_path: bool) {
        let drained = self.runtime_ops.runtime.take_event_log().await;
        if error_path {
            tracing::warn!(
                target: "f1r3fly.casper.replay_rho_runtime",
                "Discarded {} replay events during {} error path",
                drained.len(),
                phase
            );
        }
    }

    /* REPLAY Compute state with deploys (genesis block) and System deploys (regular block) */

    /**
     * Evaluates (and validates) deploys and System deploys with checkpoint to valiate final state hash
     */
    #[tracing::instrument(
        name = "replay-compute-state",
        target = "f1r3fly.casper.replay-rho-runtime",
        skip_all
    )]
    pub async fn replay_compute_state(
        &mut self,
        start_hash: &StateHash,
        terms: Vec<ProcessedDeploy>,
        system_deploys: Vec<ProcessedSystemDeploy>,
        block_data: &BlockData,
        invalid_blocks: Option<HashMap<BlockHash, Validator>>,
        is_genesis: bool, //FIXME have a better way of knowing this. Pass the replayDeploy function maybe? - OLD
    ) -> Result<(Blake2b256Hash, Vec<NumberChannelsEndVal>, Vec<[u8; 32]>), CasperError> {
        let invalid_blocks = invalid_blocks.unwrap_or_default();
        if tracing::enabled!(target: "f1r3fly.casper.invalid_blocks", tracing::Level::DEBUG) {
            let entries: Vec<String> = invalid_blocks
                .iter()
                .map(|(bh, v)| {
                    format!(
                        "{}=>{}",
                        hex::encode(&bh[..8.min(bh.len())]),
                        hex::encode(&v[..8.min(v.len())])
                    )
                })
                .collect();
            tracing::debug!(target: "f1r3fly.casper.invalid_blocks", n = invalid_blocks.len(), seq = block_data.seq_num, "REPLAY compute_state invalid_blocks: [{}]", entries.join(", "));
        }

        self.runtime_ops
            .runtime
            .set_block_data(block_data.clone())
            .await;
        self.runtime_ops
            .runtime
            .set_invalid_blocks(invalid_blocks)
            .await;

        // Slice 31: toggle the replay reducer's fs-native URN filter
        // off for genesis replay (is_genesis = true) so joining /
        // replaying validators can bind the raw fs_* primitives into
        // FsGenesis's new-scope.  Non-genesis replay leaves the
        // default-true filter in force.  See
        // `casper::rholang::runtime::FsNativeFilterGuard` for the
        // RAII shape — Drop restores on every return path.
        let _guard = if is_genesis {
            Some(super::runtime::FsNativeFilterGuard::disable(
                &self.runtime_ops.runtime.reducer,
            ))
        } else {
            None
        };
        let _genesis = is_genesis.then(|| self.runtime_ops.runtime.enter_genesis_phase());

        self.replay_deploys(start_hash, terms, system_deploys, !is_genesis, block_data)
            .await
    }

    /* REPLAY Deploy evaluators */

    /**
     * Evaluates (and validates) deploys on root hash with checkpoint to validate final state hash
     */
    pub async fn replay_deploys(
        &mut self,
        start_hash: &StateHash,
        terms: Vec<ProcessedDeploy>,
        system_deploys: Vec<ProcessedSystemDeploy>,
        with_cost_accounting: bool,
        block_data: &BlockData,
    ) -> Result<(Blake2b256Hash, Vec<NumberChannelsEndVal>, Vec<[u8; 32]>), CasperError> {
        tracing::debug!(target: "f1r3fly.casper.replay_rho_runtime", start_hash = %hex::encode(&start_hash[..8.min(start_hash.len())]), n_user = terms.len(), n_system = system_deploys.len(), "replay.replay_deploys ENTER (reset to pre-state, then replay deploys vs recorded COMMs)");
        metrics::histogram!(BLOCK_REPLAY_PHASE_USER_DEPLOYS_WORK_METRIC, "source" => CASPER_METRICS_SOURCE)
            .record(terms.len() as f64);
        metrics::histogram!(BLOCK_REPLAY_PHASE_SYSTEM_DEPLOYS_WORK_METRIC, "source" => CASPER_METRICS_SOURCE)
            .record(system_deploys.len() as f64);
        // Time reset phase - Span[F].traceI("reset") from Scala
        let reset_start = Instant::now();
        self.runtime_ops
            .runtime
            .reset(&Blake2b256Hash::from_bytes_prost(start_hash))
            .await?;
        metrics::counter!(BLOCK_REPLAY_PHASE_RESET_CALLS_METRIC, "source" => CASPER_METRICS_SOURCE)
            .increment(1);
        metrics::histogram!(BLOCK_REPLAY_PHASE_RESET_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
            .record(reset_start.elapsed().as_secs_f64());

        // Per-deploy Merkle leaves accumulated as each deploy finishes.
        // Order: all user-deploy leaves first (in commit order), then
        // all system-deploy leaves.  See `proto_util::hash_block` and
        // the plan at `/Users/stay/.claude/plans/https-github-com-f1r3fly-io-publications-tidy-honey.md`
        // for the recipe.
        let mut block_hash_leaves: Vec<[u8; 32]> =
            Vec::with_capacity(terms.len() + system_deploys.len());

        // Time user deploys phase
        tracing::debug!(target: "f1r3fly.casper.replay_rho_runtime", n_user = terms.len(), "replay.replay_deploys: USER-deploy phase");
        let user_deploys_start = Instant::now();
        let mut deploy_results = Vec::new();
        for term in terms {
            let result = self.replay_deploy_e(with_cost_accounting, &term).await?;
            self.capture_deploy_report(&term);
            // Hash the leaf while `term` is still hot and we have proved
            // replay succeeded for it.  A bad deploy would have errored
            // out above and the loop would have aborted — fail-fast.
            block_hash_leaves.push(crate::rust::util::proto_util::hash_processed_deploy_leaf(
                &term,
            ));
            deploy_results.push(result);
        }
        metrics::histogram!(BLOCK_REPLAY_PHASE_USER_DEPLOYS_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
            .record(user_deploys_start.elapsed().as_secs_f64());

        // Time system deploys phase
        tracing::debug!(target: "f1r3fly.casper.replay_rho_runtime", n_system = system_deploys.len(), "replay.replay_deploys: SYSTEM-deploy phase (closeBlock etc.)");
        let system_deploys_start = Instant::now();
        let mut system_deploy_results = Vec::new();
        for system_deploy in system_deploys {
            let result = self
                .replay_block_system_deploy(block_data, &system_deploy)
                .await?;
            self.capture_system_deploy_report(&system_deploy);
            block_hash_leaves.push(
                crate::rust::util::proto_util::hash_processed_system_deploy_leaf(&system_deploy),
            );
            system_deploy_results.push(result);
        }
        metrics::histogram!(BLOCK_REPLAY_PHASE_SYSTEM_DEPLOYS_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
            .record(system_deploys_start.elapsed().as_secs_f64());

        let mut all_mergeable = Vec::new();
        all_mergeable.extend(deploy_results);
        all_mergeable.extend(system_deploy_results);

        // Time create-checkpoint phase - Span[F].traceI("create-checkpoint") from Scala
        let checkpoint_start = Instant::now();
        tracing::debug!(target: "f1r3fly.casper.replay_rho_runtime", "create-checkpoint-started");
        let checkpoint = self.runtime_ops.runtime.create_checkpoint().await;
        tracing::debug!(target: "f1r3fly.casper.replay_rho_runtime", "create-checkpoint-finished");
        metrics::counter!(BLOCK_REPLAY_PHASE_CREATE_CHECKPOINT_CALLS_METRIC, "source" => CASPER_METRICS_SOURCE)
            .increment(1);
        metrics::histogram!(BLOCK_REPLAY_PHASE_CREATE_CHECKPOINT_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
            .record(checkpoint_start.elapsed().as_secs_f64());

        tracing::debug!(target: "f1r3fly.casper.replay_rho_runtime", computed_root = %hex::encode(&checkpoint.root.bytes()[..8.min(checkpoint.root.bytes().len())]), "replay.replay_deploys DONE (computed final replay root)");
        Ok((checkpoint.root, all_mergeable, block_hash_leaves))
    }

    /**
     * REPLAY Evaluates deploy
     */
    pub async fn replay_deploy(
        &mut self,
        with_cost_accounting: bool,
        processed_deploy: &ProcessedDeploy,
    ) -> Option<CasperError> {
        self.replay_deploy_e(with_cost_accounting, processed_deploy)
            .await
            .err()
    }

    #[tracing::instrument(
        name = "replay-deploy",
        target = "f1r3fly.casper.replay-rho-runtime",
        skip_all
    )]
    pub async fn replay_deploy_e(
        &mut self,
        with_cost_accounting: bool,
        processed_deploy: &ProcessedDeploy,
    ) -> Result<NumberChannelsEndVal, CasperError> {
        // Per-deploy filesystem RAII guard mirrors the play-side
        // `process_deploy` bracket.  Replay must sweep the same per-
        // deploy state so a mid-replay failure doesn't leak locks,
        // fds, or trailing WAL entries into subsequent deploys.
        // The constructor derives a per-execution unique scope from
        // the deploy sig + an internal 128-bit nonce, so concurrent
        // play+replay of the same signature against a manager-shared
        // `SharedLockRegistry` never share scopes.
        let mut wal_scope =
            crate::rust::rholang::wal_deploy_scope::WalDeployScope::new_with_lock_sweep(
                self.runtime_ops.runtime.fs_handles.wal.clone(),
                self.runtime_ops.runtime.fs_handles.lock_registry.clone(),
                &processed_deploy.deploy.sig,
                processed_deploy.deploy.sig.to_vec(),
                self.runtime_ops.runtime.fs_handles.clone(),
            );

        let mut mergeable_channels: HashMap<Par, MergeType> = HashMap::new();

        let dsig = if tracing::enabled!(target: "f1r3fly.casper.replay_rho_runtime", tracing::Level::DEBUG)
        {
            hex::encode(&processed_deploy.deploy.sig[..8.min(processed_deploy.deploy.sig.len())])
        } else {
            String::new()
        };
        tracing::debug!(
            target: "f1r3fly.casper.replay_rho_runtime",
            deploy = %dsig,
            "replay.deploy ENTER (rig recorded COMMs)"
        );
        let rig_start = Instant::now();
        // Set the initial reporting phase before rig so the recorded
        // (rigged) events are tagged with the deploy's first phase,
        // matching the old positional batch shape where rig and
        // precharge shared the first segment. Cost-accounted deploys
        // start in Precharge, so the rig segment is tagged PRECHARGE
        // and dropped wholesale by the marked path in
        // `extract_transfers_from_report`. Genesis (no cost accounting)
        // starts in User. The trait default is a no-op on plain replay
        // spaces.
        let initial_phase = if with_cost_accounting {
            ReportPhase::Precharge
        } else {
            ReportPhase::User
        };
        self.runtime_ops
            .runtime
            .set_report_phase(initial_phase)
            .await;
        self.rig(processed_deploy).await?;
        metrics::histogram!(BLOCK_REPLAY_DEPLOY_RIG_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
            .record(rig_start.elapsed().as_secs_f64());

        let eval_successful = if with_cost_accounting {
            self.process_deploy_with_cost_accounting(processed_deploy, &mut mergeable_channels)
                .await?
        } else {
            self.process_deploy_without_cost_accounting(processed_deploy, &mut mergeable_channels)
                .await?
        };
        tracing::debug!(target: "f1r3fly.casper.replay_rho_runtime", deploy = %dsig, eval_successful, "replay.deploy eval done");

        let check_start = Instant::now();
        if let Err(e) = self.check_replay_data_with_fix(eval_successful).await {
            tracing::debug!(target: "f1r3fly.casper.replay_rho_runtime", deploy = %dsig, "replay.deploy check_replay_data FAILED -> {}", e);
            return Err(e.into());
        }
        metrics::histogram!(BLOCK_REPLAY_DEPLOY_CHECK_REPLAY_DATA_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
            .record(check_start.elapsed().as_secs_f64());

        // Time checkpoint-mergeable operation (matches Scala RuntimeReplaySyntax.scala:L322)
        let checkpoint_mergeable_start = Instant::now();
        let channels_data = self
            .runtime_ops
            .get_number_channels_data(&mergeable_channels)
            .await?;
        metrics::histogram!(BLOCK_REPLAY_SYSDEPLOY_CHECKPOINT_MERGEABLE_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
            .record(checkpoint_mergeable_start.elapsed().as_secs_f64());

        // Preserve this deploy's WAL contributions for the block
        // snapshot — replay must reproduce the same WAL state as
        // play, which committed on `eval_succeeded`.  Lock + handle
        // sweeps still fire on Drop.
        wal_scope.commit();
        Ok(channels_data)
    }

    async fn process_deploy_with_cost_accounting(
        &mut self,
        processed_deploy: &ProcessedDeploy,
        mergeable_channels: &mut HashMap<Par, MergeType>,
    ) -> Result<bool, CasperError> {
        processed_deploy
            .deploy
            .data
            .validate_amounts()
            .map_err(CasperError::RuntimeError)?;
        if processed_deploy.system_deploy_error.is_some() {
            if !processed_deploy.is_failed {
                return Err(CasperError::ReplayFailure(
                    ReplayFailure::replay_status_mismatch(false, true),
                ));
            }
            if processed_deploy.cost.cost != 0 {
                return Err(CasperError::ReplayFailure(
                    ReplayFailure::replay_cost_mismatch(processed_deploy.cost.cost, 0),
                ));
            }
        }
        let mut pre_charge_deploy = PreChargeDeploy {
            charge_amount: processed_deploy.deploy.data.total_phlo_charge(),
            pk: processed_deploy.deploy.pk.clone(),
            rand: system_deploy_util::generate_pre_charge_deploy_random_seed(
                &processed_deploy.deploy,
            ),
        };

        tracing::debug!(target: "f1r3fly.casper.replay_rho_runtime", "precharge-started");
        let precharge_start = Instant::now();
        // The precharge phase was set before rig in `replay_deploy_e`.
        // No marker call is needed here.
        let precharge_result = self
            .replay_system_deploy_internal(
                &mut pre_charge_deploy,
                &processed_deploy.system_deploy_error,
            )
            .await;

        match precharge_result {
            Ok((_, mut system_eval_result)) => {
                let discard_start = Instant::now();
                self.discard_event_log("precharge", false).await;
                metrics::histogram!(BLOCK_REPLAY_DEPLOY_DISCARD_EVENT_LOG_TIME_METRIC, "source" => CASPER_METRICS_SOURCE, "phase" => "precharge")
                    .record(discard_start.elapsed().as_secs_f64());
                if system_eval_result.errors.is_empty() {
                    mergeable_channels.extend(system_eval_result.mergeable.drain());
                }
                tracing::debug!(target: "f1r3fly.casper.replay_rho_runtime", "precharge-done");
            }
            Err(err) => {
                self.discard_event_log("precharge", true).await;
                return Err(err);
            }
        };
        metrics::histogram!(BLOCK_REPLAY_DEPLOY_PRECHARGE_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
            .record(precharge_start.elapsed().as_secs_f64());

        let eval_successful = if processed_deploy.system_deploy_error.is_none() {
            // Mark the user phase. This flushes the precharge segment
            // (tagging it `Precharge`) and sets the phase for the user
            // deploy's events.
            self.runtime_ops
                .runtime
                .set_report_phase(ReportPhase::User)
                .await;
            // Run the user deploy in a transaction
            let evaluate_start = Instant::now();
            let (_, successful) = self
                .run_user_deploy(processed_deploy, mergeable_channels)
                .await?;
            metrics::histogram!(BLOCK_REPLAY_DEPLOY_EVALUATE_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
                .record(evaluate_start.elapsed().as_secs_f64());
            tracing::debug!(target: "f1r3fly.casper.replay_rho_runtime", "deploy-eval-done");

            tracing::debug!(target: "f1r3fly.casper.replay_rho_runtime", "refund-started");
            let refund_start = Instant::now();
            let mut refund_deploy = RefundDeploy {
                refund_amount: processed_deploy.refund_amount(),
                rand: system_deploy_util::generate_refund_deploy_random_seed(
                    &processed_deploy.deploy,
                ),
            };

            // Mark the refund phase. This flushes the user segment
            // (tagging it `User`) and sets the phase for the refund's
            // events.
            self.runtime_ops
                .runtime
                .set_report_phase(ReportPhase::Refund)
                .await;
            let refund_result = self
                .replay_system_deploy_internal(&mut refund_deploy, &None)
                .await;

            match refund_result {
                Ok((_, mut system_eval_result)) => {
                    let discard_start = Instant::now();
                    self.discard_event_log("refund", false).await;
                    metrics::histogram!(BLOCK_REPLAY_DEPLOY_DISCARD_EVENT_LOG_TIME_METRIC, "source" => CASPER_METRICS_SOURCE, "phase" => "refund")
                        .record(discard_start.elapsed().as_secs_f64());
                    if system_eval_result.errors.is_empty() {
                        mergeable_channels.extend(system_eval_result.mergeable.drain());
                    }
                    tracing::debug!(target: "f1r3fly.casper.replay_rho_runtime", "refund-done");
                }
                Err(err) => {
                    self.discard_event_log("refund", true).await;
                    return Err(err);
                }
            }
            metrics::histogram!(BLOCK_REPLAY_DEPLOY_REFUND_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
                .record(refund_start.elapsed().as_secs_f64());

            successful
        } else {
            // If there was an expected failure in the system deploy, skip user deploy execution
            true
        };

        tracing::debug!(target: "f1r3fly.casper.replay_rho_runtime", "deploy-done");
        Ok(eval_successful)
    }

    async fn process_deploy_without_cost_accounting(
        &mut self,
        processed_deploy: &ProcessedDeploy,
        mergeable_channels: &mut HashMap<Par, MergeType>,
    ) -> Result<bool, CasperError> {
        // Genesis deploys run without cost accounting, so there is no
        // precharge or refund phase. The user phase was set before rig
        // in `replay_deploy_e`. No marker call is needed here.
        self.run_user_deploy(processed_deploy, mergeable_channels)
            .await
            .map(|(_, eval_successful)| eval_successful)
    }

    pub async fn run_user_deploy(
        &mut self,
        processed_deploy: &ProcessedDeploy,
        mergeable_channels: &mut HashMap<Par, MergeType>,
    ) -> Result<(EvaluateResult, bool), CasperError> {
        // Mirror RuntimeOps behavior: rollback failed user deploy via soft checkpoint
        // so pre-charge context remains available for refund replay.
        let fallback = self.runtime_ops.runtime.create_soft_checkpoint().await;

        let deploy_data = SystemProcessDeployData::from_deploy(&processed_deploy.deploy);
        self.runtime_ops.runtime.set_deploy_data(deploy_data).await;

        let mut user_eval_result = self.runtime_ops.evaluate(&processed_deploy.deploy).await?;
        self.runtime_ops
            .reject_bitmask_clears(&fallback, &mut user_eval_result)
            .await;
        let discard_start = Instant::now();
        self.discard_event_log("user-deploy", false).await;
        metrics::histogram!(BLOCK_REPLAY_DEPLOY_DISCARD_EVENT_LOG_TIME_METRIC, "source" => CASPER_METRICS_SOURCE, "phase" => "user-deploy")
            .record(discard_start.elapsed().as_secs_f64());

        // Replay follows the recorded COMMs instead of searching, so what the
        // searches cost comes from play's log.
        self.runtime_ops
            .runtime
            .guard_replay(&fallback, processed_deploy.user_log.clone())
            .await
            .map_err(|error| match error {
                InterpreterError::RSpaceError(RSpaceError::SearchMismatch(detail)) => {
                    CasperError::ReplayFailure(ReplayFailure::search_mismatch(detail))
                }
                error => CasperError::InterpreterError(error),
            })?;
        if user_eval_result.pays_for_search() && !self.runtime_ops.runtime.cost.searches_are_free()
        {
            let work = self
                .runtime_ops
                .runtime
                .search_work(&fallback, processed_deploy.user_log.clone())
                .await
                .map_err(|error| match error {
                    InterpreterError::RSpaceError(RSpaceError::SearchMismatch(detail)) => {
                        CasperError::ReplayFailure(ReplayFailure::search_mismatch(detail))
                    }
                    error => CasperError::InterpreterError(error),
                })?;
            user_eval_result.charge_search(
                searches_cost(&work),
                processed_deploy.deploy.data.phlo_limit,
                self.runtime_ops.runtime.cost().credits(),
            );
        }

        let eval_successful = user_eval_result.errors.is_empty();

        if !eval_successful {
            interpreter_util::print_deploy_errors(
                &processed_deploy.deploy.sig,
                &user_eval_result.errors,
            );
            self.runtime_ops
                .runtime
                .revert_to_soft_checkpoint(fallback)
                .await;
        } else {
            mergeable_channels.extend(user_eval_result.mergeable.drain());
        }

        // Verify that our execution matches the expected result
        if processed_deploy.is_failed != !eval_successful {
            return Err(CasperError::ReplayFailure(
                ReplayFailure::replay_status_mismatch(processed_deploy.is_failed, !eval_successful),
            ));
        }

        if processed_deploy.cost.cost != user_eval_result.cost.value as u64 {
            return Err(CasperError::ReplayFailure(
                ReplayFailure::replay_cost_mismatch(
                    processed_deploy.cost.cost,
                    user_eval_result.cost.value as u64,
                ),
            ));
        }

        Ok((user_eval_result, eval_successful))
    }

    /* REPLAY System deploy evaluators */

    /**
     * Evaluates System deploy with checkpoint to get final state hash
     */
    #[tracing::instrument(
        name = "replay-sys-deploy",
        target = "f1r3fly.casper.replay-rho-runtime",
        skip_all
    )]
    pub async fn replay_block_system_deploy(
        &mut self,
        block_data: &BlockData,
        processed_system_deploy: &ProcessedSystemDeploy,
    ) -> Result<NumberChannelsEndVal, CasperError> {
        if let ProcessedSystemDeploy::Failed { error_msg, .. } = processed_system_deploy {
            if self.runtime_ops.trace_close_failure
                && error_msg.starts_with(crate::rust::rholang::runtime::CLOSE_FAILED_PREFIX)
            {
                return Err(self
                    .replay_failed_close(block_data, processed_system_deploy, error_msg)
                    .await);
            }
        }
        let system_deploy = match processed_system_deploy {
            ProcessedSystemDeploy::Succeeded {
                ref system_deploy, ..
            } => system_deploy,
            ProcessedSystemDeploy::Failed { .. } => &SystemDeployData::Empty,
        };

        // Per-system-deploy RAII guard mirrors
        // `play_system_deploy`'s bracket.  System deploys have no
        // primary-signer sig, so the scope seed combines a
        // replay-system-deploy marker + the block-identifying
        // `BlockData` fields.  The constructor mixes in a 128-bit
        // nonce, so even two system deploys in the same block
        // (slash + close) derive distinct scopes and don't risk
        // sweeping each other's holders on Drop.  Not committed:
        // system deploys don't contribute to the block-level WAL on
        // triage.
        let mut scope_seed = b"replay-system-deploy:".to_vec();
        scope_seed.extend_from_slice(&block_data.sender.bytes);
        scope_seed.extend_from_slice(&block_data.seq_num.to_be_bytes());
        scope_seed.extend_from_slice(&block_data.block_number.to_be_bytes());
        scope_seed.extend_from_slice(&block_data.time_stamp.to_be_bytes());
        let _wal_scope =
            crate::rust::rholang::wal_deploy_scope::WalDeployScope::new_with_lock_sweep(
                self.runtime_ops.runtime.fs_handles.wal.clone(),
                self.runtime_ops.runtime.fs_handles.lock_registry.clone(),
                &scope_seed,
                Vec::new(),
                self.runtime_ops.runtime.fs_handles.clone(),
            );

        match system_deploy {
            SystemDeployData::Slash {
                evidence,
                issuer_public_key,
            } => {
                let mut slash_deploy = SlashDeploy::new(
                    (**evidence).clone(),
                    issuer_public_key.clone(),
                    block_data.seq_num,
                );

                self.rig_system_deploy(processed_system_deploy).await?;
                let (_, eval_result) = self
                    .replay_system_deploy_internal(&mut slash_deploy, &None)
                    .await?;

                self.discard_event_log("slash-system-deploy", false).await;

                // Time checkpoint-mergeable operation for slash deploy
                let checkpoint_mergeable_start = Instant::now();
                let map = self
                    .runtime_ops
                    .get_number_channels_data(&eval_result.mergeable)
                    .await?;
                metrics::histogram!(BLOCK_REPLAY_SYSDEPLOY_CHECKPOINT_MERGEABLE_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
                    .record(checkpoint_mergeable_start.elapsed().as_secs_f64());

                self.check_replay_data_with_fix(eval_result.errors.is_empty())
                    .await?;
                Ok(map)
            }

            SystemDeployData::CloseBlockSystemDeployData => {
                let mut close_block_deploy = CloseBlockDeploy {
                    initial_rand:
                        system_deploy_util::generate_close_deploy_random_seed_from_validator(
                            block_data.sender.bytes.clone(),
                            block_data.seq_num,
                        ),
                };

                self.rig_system_deploy(processed_system_deploy).await?;

                let (_, eval_result) = self
                    .replay_system_deploy_internal(&mut close_block_deploy, &None)
                    .await?;

                self.discard_event_log("close-block-system-deploy", false)
                    .await;

                // Time checkpoint-mergeable operation for close block deploy
                let checkpoint_mergeable_start = Instant::now();
                let map = self
                    .runtime_ops
                    .get_number_channels_data(&eval_result.mergeable)
                    .await?;
                metrics::histogram!(BLOCK_REPLAY_SYSDEPLOY_CHECKPOINT_MERGEABLE_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
                    .record(checkpoint_mergeable_start.elapsed().as_secs_f64());

                self.check_replay_data_with_fix(eval_result.errors.is_empty())
                    .await?;
                Ok(map)
            }

            SystemDeployData::Empty => Err(CasperError::ReplayFailure(
                ReplayFailure::internal_error("Expected system deploy".to_string()),
            )),
        }
    }

    async fn replay_failed_close(
        &mut self,
        block_data: &BlockData,
        processed_system_deploy: &ProcessedSystemDeploy,
        recorded: &str,
    ) -> CasperError {
        let mut close = CloseBlockDeploy {
            initial_rand: system_deploy_util::generate_close_deploy_random_seed_from_validator(
                block_data.sender.bytes.clone(),
                block_data.seq_num,
            ),
        };
        if let Err(error) = self.rig_system_deploy(processed_system_deploy).await {
            return error;
        }
        let failure = match self.runtime_ops.eval_system_deploy(&mut close).await {
            Err(CasperError::SystemRuntimeError(failure)) => failure,
            Err(other) => return other,
            Ok(_) => {
                return CasperError::ReplayFailure(ReplayFailure::replay_status_mismatch(
                    true, false,
                ))
            }
        };
        let replayed = crate::rust::rholang::runtime::close_failure_message(&failure);
        if replayed != recorded {
            return CasperError::ReplayFailure(ReplayFailure::system_deploy_error_mismatch(
                recorded.to_string(),
                replayed,
            ));
        }
        if let Err(error) = self.runtime_ops.runtime.check_replay_data().await {
            return CasperError::RuntimeError(format!(
                "the failed close does not consume its recorded trace: {error}"
            ));
        }
        CasperError::SystemRuntimeError(failure)
    }

    #[tracing::instrument(
        name = "replay-system-deploy",
        target = "f1r3fly.casper.replay-rho-runtime",
        skip_all
    )]
    pub async fn replay_system_deploy_internal<S: SystemDeployTrait>(
        &mut self,
        system_deploy: &mut S,
        expected_failure_msg: &Option<String>,
    ) -> Result<SysEvalResult<S>, CasperError> {
        // Time system deploy evaluation
        let eval_start = Instant::now();
        let evaluated = self.runtime_ops.eval_system_deploy(system_deploy).await;
        metrics::histogram!(BLOCK_REPLAY_SYSDEPLOY_EVAL_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
            .record(eval_start.elapsed().as_secs_f64());
        if let Err(CasperError::SystemRuntimeError(SystemDeployPlatformFailure::ConsumeFailed)) =
            &evaluated
        {
            if let Err(error) = self.runtime_ops.runtime.check_replay_data().await {
                let kind = system_deploy_kind(system_deploy);
                tracing::error!(
                    target: "f1r3fly.casper.replay_block",
                    kind,
                    "System deploy returned no result and replay data was left over: {}", error
                );
                return Err(CasperError::ReplayFailure(ReplayFailure::internal_error(
                    format!(
                        "System deploy {kind} returned no result and replay data was left over: {error}"
                    ),
                )));
            }
        }
        let (result, eval_res) = evaluated?;

        // Compare evaluation from play and replay, successful or failed
        match (expected_failure_msg, &result) {
            // Valid replay
            (None, Either::Right(_)) => {
                // Replayed successful execution
                Ok((result, eval_res))
            }
            (Some(expected_error), Either::Left(error)) => {
                let actual_error = &error.error_message;
                if expected_error == actual_error {
                    // Replayed failed execution - error messages match
                    Ok((result, eval_res))
                } else {
                    // Error messages different
                    Err(CasperError::ReplayFailure(
                        ReplayFailure::system_deploy_error_mismatch(
                            expected_error.clone(),
                            actual_error.clone(),
                        ),
                    ))
                }
            }
            // Invalid replay
            (Some(_), Either::Right(_)) => {
                // Error expected, replay successful
                Err(CasperError::ReplayFailure(
                    ReplayFailure::replay_status_mismatch(true, false),
                ))
            }
            (None, Either::Left(_)) => {
                // No error expected, replay failed
                Err(CasperError::ReplayFailure(
                    ReplayFailure::replay_status_mismatch(false, true),
                ))
            }
        }
    }

    /* Helper functions */

    pub async fn rig_with_check<A, F, Fut>(
        &self,
        processed_deploy: &ProcessedDeploy,
        action: F,
    ) -> Result<(A, bool), CasperError>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<(A, bool), CasperError>>,
    {
        // Rig the events first
        self.rig(processed_deploy).await?;

        // Execute the provided async action
        let action_result = action().await;

        match action_result {
            Ok((value, eval_successful)) => {
                match self.check_replay_data_with_fix(eval_successful).await {
                    Ok(_) => Ok((value, eval_successful)),
                    Err(replay_failure) => Err(CasperError::ReplayFailure(replay_failure)),
                }
            }
            Err(e) => Err(e),
        }
    }

    pub async fn rig_with_check_system_deploy<A, F, Fut>(
        &self,
        processed_system_deploy: &ProcessedSystemDeploy,
        action: F,
    ) -> Result<(A, EvaluateResult), CasperError>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<(A, EvaluateResult), CasperError>>,
    {
        self.rig_system_deploy(processed_system_deploy).await?;
        let (value, eval_res) = action().await?;
        self.check_replay_data_with_fix(eval_res.errors.is_empty())
            .await?;
        Ok((value, eval_res))
    }

    pub async fn rig(&self, processed_deploy: &ProcessedDeploy) -> Result<(), CasperError> {
        let rig_start = Instant::now();
        self.runtime_ops
            .runtime
            .rig(
                processed_deploy
                    .deploy_log
                    .iter()
                    .map(event_converter::to_rspace_event)
                    .collect(),
            )
            .await?;
        metrics::histogram!(BLOCK_REPLAY_SYSDEPLOY_RIG_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
            .record(rig_start.elapsed().as_secs_f64());
        Ok(())
    }

    pub async fn rig_system_deploy(
        &self,
        processed_system_deploy: &ProcessedSystemDeploy,
    ) -> Result<(), CasperError> {
        let event_list = match processed_system_deploy {
            ProcessedSystemDeploy::Succeeded { event_list, .. } => event_list,
            ProcessedSystemDeploy::Failed { event_list, .. } => event_list,
        };

        Ok(self
            .runtime_ops
            .runtime
            .rig(
                event_list
                    .iter()
                    .map(|event: &Event| event_converter::to_rspace_event(event))
                    .collect(),
            )
            .await?)
    }

    pub async fn check_replay_data_with_fix(
        &self,
        eval_successful: bool,
    ) -> Result<(), ReplayFailure> {
        let check_start = Instant::now();
        let result = match self.runtime_ops.runtime.check_replay_data().await {
            Ok(()) => Ok(()),
            // A deploy whose evaluation failed is allowed to leave recorded COMM events
            // unconsumed: the rollback restores the hot store, event log and produce counter, but
            // not the replay-data multimap, so leftover entries are expected rather than a
            // divergence. They belong to the rolled-back deploy, so they are discarded here rather
            // than left for the block's checkpoint to find. Matched on the variant — an earlier
            // form compared rendered text and never fired, because the message renders "Unused
            // COMM event" while the guard tested for a lowercase "unused".
            Err(InterpreterError::RSpaceError(RSpaceError::UnusedCommEvent { .. }))
                if !eval_successful =>
            {
                self.runtime_ops
                    .runtime
                    .rig(Vec::new())
                    .await
                    .map_err(|err| {
                        ReplayFailure::internal_error(format!(
                            "Discarding a failed deploy's unused COMM events failed: {err}"
                        ))
                    })
            }
            Err(err @ InterpreterError::RSpaceError(RSpaceError::UnusedCommEvent { .. })) => {
                Err(ReplayFailure::unused_comm_event(err.to_string()))
            }
            Err(err) => Err(ReplayFailure::internal_error(format!(
                "Replay check failed: {}",
                err
            ))),
        };
        metrics::histogram!(BLOCK_REPLAY_SYSDEPLOY_CHECK_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
            .record(check_start.elapsed().as_secs_f64());
        result
    }
}
